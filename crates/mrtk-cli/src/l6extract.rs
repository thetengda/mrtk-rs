//! fidelity: apps/l6extract/l6extract.c — direct container parsing for QZSS
//! L6 frames, plus SBF Galileo HAS pages and SBF/QGC BeiDou PPP-B2b records.
//! The extraction intentionally bypasses the full receiver decoders, like
//! upstream, so correction decode side effects cannot alter the bytes written.

use mrtk_core::time::Gtime;
use mrtk_rcv::dgs::{
    dgs_decode_l6, DGS_FLAG_UNUSABLE, DGS_FRAME_LEN, DGS_GROUP_RAW, DGS_ID_QZSSL6, DGS_SYNC1,
    DGS_SYNC2,
};
use mrtk_rcv::l6route::{l6_parse_header, L6_FRAME_LEN};
use mrtk_rcv::qgc::{qgc_frame_len, qgc_frame_ok, qgc_navtime, QGC_HDR_LEN};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const SBF_QZSRAWL6: u16 = 4069;
const SBF_QZSRAWL6D: u16 = 4270;
const SBF_QZSRAWL6E: u16 = 4271;
const SBF_GALRAWCNAV: u16 = 4024;
const SBF_BDSRAWB2B: u16 = 4242;
const UBX_RXM_QZSSL6_CLS: u8 = 0x02;
const UBX_RXM_QZSSL6_ID: u8 = 0x73;
const MIN_L6_PRN: u8 = 193;
const MIN_L6E_PRN: u8 = 203;
const MAX_L6_PRN: usize = 20;
const GAL_SVID_OFFSET: i32 = 70;
const MAX_GAL_PRN: usize = 40;
const HAS_PAGE_LEN: usize = 56;
const HAS_RECORD_LEN: usize = 64;
const HAS_DUMMY_HEADER: u32 = 0xAF3BC3;
const TOW_INVALID: u32 = 0xFFFF_FFFF;
const MAX_BDS_PRN: usize = 63;
const B2B_MSG_LEN: usize = 61;
const B2B_RECORD_LEN: usize = 72;
const B2B_MSG_START_BIT: usize = 12;

fn u1(p: &[u8]) -> u8 {
    p[0]
}
fn u2(p: &[u8]) -> u16 {
    p[0] as u16 | ((p[1] as u16) << 8)
}
fn u4(p: &[u8]) -> u32 {
    p[0] as u32 | ((p[1] as u32) << 8) | ((p[2] as u32) << 16) | ((p[3] as u32) << 24)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Sbf,
    Ubx,
    Dgs,
    Qgc,
}

struct L6Output {
    file: File,
    count: usize,
    path: PathBuf,
}

struct Stats {
    total_frames: usize,
    total_skipped: usize,
    total_badhdr: usize,
    has_records: usize,
    has_blocks: usize,
    has_crc_fail: usize,
    has_dummy: usize,
    has_prn_count: [usize; MAX_GAL_PRN],
    b2b_records: usize,
    b2b_blocks: usize,
    b2b_crc_fail: usize,
    b2b_nav_skipped: usize,
    b2b_prn_count: [usize; MAX_BDS_PRN],
    qgc_has_msgs: usize,
    qgc_b2b_dropped: usize,
}

impl Default for Stats {
    fn default() -> Self {
        Stats {
            total_frames: 0,
            total_skipped: 0,
            total_badhdr: 0,
            has_records: 0,
            has_blocks: 0,
            has_crc_fail: 0,
            has_dummy: 0,
            has_prn_count: [0; MAX_GAL_PRN],
            b2b_records: 0,
            b2b_blocks: 0,
            b2b_crc_fail: 0,
            b2b_nav_skipped: 0,
            b2b_prn_count: [0; MAX_BDS_PRN],
            qgc_has_msgs: 0,
            qgc_b2b_dropped: 0,
        }
    }
}

struct Extractor {
    prefix: String,
    filter_l6d: bool,
    filter_l6e: bool,
    has_enable: bool,
    b2b_enable: bool,
    has_path: PathBuf,
    b2b_path: PathBuf,
    has_file: Option<File>,
    b2b_file: Option<File>,
    outputs: BTreeMap<(u8, u8), L6Output>,
    stats: Stats,
}

impl Extractor {
    fn write_frame(&mut self, data: &[u8]) {
        let (ok, h) = l6_parse_header(data);
        if !ok || h.prn < MIN_L6_PRN || h.prn >= MIN_L6_PRN + MAX_L6_PRN as u8 {
            self.stats.total_badhdr += 1;
            return;
        }
        let l6e = h.prn >= MIN_L6E_PRN;
        if (self.filter_l6d && l6e) || (self.filter_l6e && !l6e) {
            return;
        }
        let key = (l6e as u8, h.prn);
        if !self.outputs.contains_key(&key) {
            let path = PathBuf::from(format!(
                "{}.{}.{}",
                self.prefix,
                h.prn,
                if l6e { "l6e" } else { "l6d" }
            ));
            let file = match File::create(&path) {
                Ok(f) => f,
                Err(_) => {
                    eprintln!("Error: cannot open {}", path.display());
                    return;
                }
            };
            self.outputs.insert(
                key,
                L6Output {
                    file,
                    count: 0,
                    path,
                },
            );
        }
        let out = self.outputs.get_mut(&key).unwrap();
        if out.file.write_all(&data[..L6_FRAME_LEN]).is_err() {
            eprintln!("Error: write failed to {}", out.path.display());
            return;
        }
        out.count += 1;
        self.stats.total_frames += 1;
    }

    fn write_b2b_record(&mut self, prn: i32, tow: u32, wnc: u16, msg: &[u8]) {
        if self.b2b_file.is_none() {
            match File::create(&self.b2b_path) {
                Ok(f) => self.b2b_file = Some(f),
                Err(_) => {
                    eprintln!("Error: cannot open {}", self.b2b_path.display());
                    return;
                }
            }
        }
        let mut rec = [0u8; B2B_RECORD_LEN];
        rec[0..4].copy_from_slice(&tow.to_le_bytes());
        rec[4..6].copy_from_slice(&wnc.to_le_bytes());
        rec[6] = prn as u8;
        rec[7] = 0x01;
        rec[8..8 + B2B_MSG_LEN].copy_from_slice(&msg[..B2B_MSG_LEN]);
        let file = self.b2b_file.as_mut().unwrap();
        if file.write_all(&rec).is_err() {
            eprintln!("Error: write failed to {}", self.b2b_path.display());
            return;
        }
        self.stats.b2b_records += 1;
        self.stats.b2b_prn_count[prn as usize - 1] += 1;
    }

    fn sbf_extract_l6_payload(block: &[u8]) -> [u8; L6_FRAME_LEN] {
        let mut payload = [0u8; L6_FRAME_LEN];
        let p = &block[20..];
        for i in 0..62 {
            let w = u4(&p[i * 4..]);
            payload[i * 4] = (w >> 24) as u8;
            payload[i * 4 + 1] = (w >> 16) as u8;
            payload[i * 4 + 2] = (w >> 8) as u8;
            payload[i * 4 + 3] = w as u8;
        }
        let w = u4(&p[62 * 4..]);
        payload[248] = (w >> 24) as u8;
        payload[249] = (w >> 16) as u8;
        payload
    }

    fn sbf_extract_has_page(&mut self, block: &[u8]) {
        self.stats.has_blocks += 1;
        let tow = u4(&block[8..]);
        let wnc = u2(&block[12..]);
        let svid = u1(&block[14..]);
        let crc_ok = u1(&block[15..]);
        if tow == TOW_INVALID {
            return;
        }
        if crc_ok == 0 {
            self.stats.has_crc_fail += 1;
            return;
        }
        let prn = svid as i32 - GAL_SVID_OFFSET;
        if !(1..=MAX_GAL_PRN as i32).contains(&prn) {
            return;
        }
        let mut bits = [0u8; 64];
        for i in 0..16 {
            let w = u4(&block[20 + i * 4..]);
            bits[i * 4] = (w >> 24) as u8;
            bits[i * 4 + 1] = (w >> 16) as u8;
            bits[i * 4 + 2] = (w >> 8) as u8;
            bits[i * 4 + 3] = w as u8;
        }
        let mut page = [0u8; HAS_PAGE_LEN];
        for i in 0..HAS_PAGE_LEN * 8 {
            let srcbit = 14 + i;
            let b = (bits[srcbit >> 3] >> (7 - (srcbit & 7))) & 1;
            if b != 0 {
                page[i >> 3] |= 1 << (7 - (i & 7));
            }
        }
        let hdr24 = ((page[0] as u32) << 16) | ((page[1] as u32) << 8) | page[2] as u32;
        if hdr24 == HAS_DUMMY_HEADER {
            self.stats.has_dummy += 1;
            return;
        }
        if self.has_file.is_none() {
            match File::create(&self.has_path) {
                Ok(f) => self.has_file = Some(f),
                Err(_) => {
                    eprintln!("Error: cannot open {}", self.has_path.display());
                    return;
                }
            }
        }
        let mut rec = [0u8; HAS_RECORD_LEN];
        rec[0..4].copy_from_slice(&tow.to_le_bytes());
        rec[4..6].copy_from_slice(&wnc.to_le_bytes());
        rec[6] = prn as u8;
        rec[8..8 + HAS_PAGE_LEN].copy_from_slice(&page);
        let file = self.has_file.as_mut().unwrap();
        if file.write_all(&rec).is_err() {
            eprintln!("Error: write failed to {}", self.has_path.display());
            return;
        }
        self.stats.has_records += 1;
        self.stats.has_prn_count[prn as usize - 1] += 1;
    }

    fn sbf_extract_b2b_msg(&mut self, block: &[u8]) {
        self.stats.b2b_blocks += 1;
        let tow = u4(&block[8..]);
        let wnc = u2(&block[12..]);
        let svid = u1(&block[14..]);
        let crc_ok = u1(&block[15..]);
        if tow == TOW_INVALID {
            return;
        }
        if crc_ok == 0 {
            self.stats.b2b_crc_fail += 1;
            return;
        }
        let prn = if (141..=180).contains(&svid) {
            svid as i32 - 140
        } else if (223..=245).contains(&svid) {
            svid as i32 - 182
        } else {
            return;
        };
        if !(1..=MAX_BDS_PRN as i32).contains(&prn) {
            return;
        }
        if !mrtk_nav::bds::is_bdsgeo(prn) {
            self.stats.b2b_nav_skipped += 1;
            return;
        }
        let mut bits = [0u8; 64];
        for i in 0..16 {
            let w = u4(&block[20 + i * 4..]);
            bits[i * 4] = (w >> 24) as u8;
            bits[i * 4 + 1] = (w >> 16) as u8;
            bits[i * 4 + 2] = (w >> 8) as u8;
            bits[i * 4 + 3] = w as u8;
        }
        let mut msg = [0u8; B2B_MSG_LEN];
        for i in 0..486 {
            let srcbit = B2B_MSG_START_BIT + i;
            let b = (bits[srcbit >> 3] >> (7 - (srcbit & 7))) & 1;
            if b != 0 {
                msg[i >> 3] |= 1 << (7 - (i & 7));
            }
        }
        self.write_b2b_record(prn, tow, wnc, &msg);
    }

    fn process_sbf(&mut self, data: &[u8]) {
        let mut pos = 0usize;
        while pos + 8 <= data.len() {
            if data[pos] != 0x24 || data[pos + 1] != 0x40 {
                pos += 1;
                continue;
            }
            let id = u2(&data[pos + 4..]) & 0x1FFF;
            let len = u2(&data[pos + 6..]) as usize;
            if !(8..=65535).contains(&len) {
                // fidelity: the upstream streaming reader has already consumed
                // the 8-byte candidate header when it rejects the length.
                pos += 8;
                continue;
            }
            if pos + len > data.len() {
                break;
            }
            let block = &data[pos..pos + len];
            if id == SBF_GALRAWCNAV {
                if self.has_enable && len >= 84 {
                    self.sbf_extract_has_page(block);
                }
            } else if id == SBF_BDSRAWB2B {
                if self.b2b_enable && len >= 84 {
                    self.sbf_extract_b2b_msg(block);
                }
            } else if matches!(id, SBF_QZSRAWL6 | SBF_QZSRAWL6D | SBF_QZSRAWL6E) && len >= 272 {
                if u1(&block[15..]) == 0 {
                    self.stats.total_skipped += 1;
                } else {
                    let payload = Self::sbf_extract_l6_payload(block);
                    self.write_frame(&payload);
                }
            }
            pos += len;
        }
    }

    fn process_ubx(&mut self, data: &[u8]) {
        let mut pos = 0usize;
        while pos + 8 <= data.len() {
            if data[pos] != 0xB5 || data[pos + 1] != 0x62 {
                pos += 1;
                continue;
            }
            let cls = data[pos + 2];
            let id = data[pos + 3];
            let len = u2(&data[pos + 4..]) as usize;
            if len > 8192 {
                // fidelity: sync + class/id/length are already consumed here.
                pos += 6;
                continue;
            }
            let total = 6 + len + 2;
            if pos + total > data.len() {
                break;
            }
            let msg = &data[pos + 6..pos + 6 + len];
            if cls == UBX_RXM_QZSSL6_CLS && id == UBX_RXM_QZSSL6_ID && len >= 264 {
                let stat = (u2(&msg[10..]) >> 12) & 3;
                if stat != 1 {
                    self.stats.total_skipped += 1;
                } else {
                    self.write_frame(&msg[14..14 + L6_FRAME_LEN]);
                }
            }
            pos += total;
        }
    }

    fn process_dgs(&mut self, data: &[u8]) {
        let sync = [DGS_SYNC1, DGS_SYNC2, DGS_GROUP_RAW, DGS_ID_QZSSL6];
        let mut pos = 0usize;
        while pos + 4 <= data.len() {
            if data[pos..pos + 4] != sync {
                pos += 1;
                continue;
            }
            if pos + DGS_FRAME_LEN > data.len() {
                break;
            }
            let frame = &data[pos..pos + DGS_FRAME_LEN];
            let Some(dgs) = dgs_decode_l6(frame) else {
                pos += 4;
                continue;
            };
            if dgs.flag & DGS_FLAG_UNUSABLE != 0 {
                self.stats.total_skipped += 1;
            } else {
                self.write_frame(dgs.l6);
            }
            pos += DGS_FRAME_LEN;
        }
    }

    fn process_qgc(&mut self, data: &[u8]) {
        let mut pos = 0usize;
        let mut tow = 0u32;
        let mut week = 0i32;
        let mut time_ok = false;
        while pos < data.len() {
            let nbyte = data.len() - pos;
            let len = qgc_frame_len(&data[pos..], nbyte);
            if len <= 0 || len as usize > nbyte || !qgc_frame_ok(&data[pos..], len as usize) {
                pos += 1;
                continue;
            }
            let len = len as usize;
            let frame = &data[pos..pos + len];
            match (frame[2], frame[3]) {
                (0x08, 0x21) => {
                    let p = &frame[QGC_HDR_LEN..];
                    time_ok = qgc_navtime(p);
                    if time_ok {
                        // fidelity: qgc_navtime goes through gtime_t and
                        // time2gpst before millisecond rounding; this also
                        // normalizes out-of-week tow fields into later weeks.
                        let time = Gtime::gpst(u2(&p[10..]) as i32, u4(&p[12..]) as f64 * 1e-3);
                        let (w, sec) = time.time2gpst();
                        week = w;
                        tow = (sec * 1000.0 + 0.5) as u32;
                    }
                }
                (0x0A, 0xB6) => {
                    let rs = frame[QGC_HDR_LEN + 6] & 3;
                    if rs == 1 || rs == 2 {
                        self.write_frame(&frame[QGC_HDR_LEN + 24..QGC_HDR_LEN + 24 + L6_FRAME_LEN]);
                    } else {
                        self.stats.total_skipped += 1;
                    }
                }
                (0x0A, 0xB2) => {
                    let prn = frame[QGC_HDR_LEN + 5] as i32;
                    self.stats.b2b_blocks += 1;
                    if self.b2b_enable && (1..=MAX_BDS_PRN as i32).contains(&prn) {
                        if !mrtk_nav::bds::is_bdsgeo(prn) {
                            self.stats.b2b_nav_skipped += 1;
                        } else if !time_ok || frame[QGC_HDR_LEN + 6] & 0x20 != 0 {
                            self.stats.qgc_b2b_dropped += 1;
                        } else {
                            let mut msg = [0u8; B2B_MSG_LEN];
                            msg.copy_from_slice(
                                &frame[QGC_HDR_LEN + 24..QGC_HDR_LEN + 24 + B2B_MSG_LEN],
                            );
                            msg[B2B_MSG_LEN - 1] &= 0xFC;
                            self.write_b2b_record(prn, tow, week as u16, &msg);
                        }
                    }
                }
                (0x0A, 0xE6) => {
                    self.stats.qgc_has_msgs += 1;
                }
                _ => {}
            }
            pos += len;
        }
        if self.stats.qgc_has_msgs > 0 {
            eprintln!(
                "\nGalileo HAS: {} decoded messages in the QGC stream, not written\n  (.has holds encoded pages; use mrtk run with format = \"qgc\")",
                self.stats.qgc_has_msgs
            );
        }
    }

    fn print_stats(&self) {
        eprintln!("\nL6 Frame Extraction Summary:");
        eprintln!(
            "  {:<6} {:<5} {:>8} {:>10}  File",
            "PRN", "Type", "Frames", "Bytes"
        );
        eprintln!(
            "  {:<6} {:<5} {:>8} {:>10}  ----",
            "------", "-----", "--------", "----------"
        );
        let mut any = false;
        for ((l6e, prn), out) in &self.outputs {
            eprintln!(
                "  {:<6} {:<5} {:>8} {:>10}  {}",
                prn,
                if *l6e != 0 { "L6E" } else { "L6D" },
                out.count,
                out.count * L6_FRAME_LEN,
                out.path.display()
            );
            any = true;
        }
        if !any {
            eprintln!("  (no L6 frames found)");
        }
        eprintln!(
            "\n  Total: {} frames extracted, {} skipped (parity/status error), {} skipped (bad L6 header)",
            self.stats.total_frames, self.stats.total_skipped, self.stats.total_badhdr
        );
    }

    fn print_has_stats(&self) {
        if !self.has_enable || self.stats.has_blocks == 0 {
            return;
        }
        eprintln!("\nGalileo HAS Extraction Summary:");
        if self.stats.has_records > 0 {
            eprintln!("  {:<6} {:>8}", "PRN", "Records");
            eprintln!("  {:<6} {:>8}", "------", "--------");
            for (i, count) in self.stats.has_prn_count.iter().enumerate() {
                if *count > 0 {
                    eprintln!("  E{:<5} {:>8}", i + 1, count);
                }
            }
            eprintln!(
                "\n  File: {} ({} records x {} bytes = {} bytes)",
                self.has_path.display(),
                self.stats.has_records,
                HAS_RECORD_LEN,
                self.stats.has_records * HAS_RECORD_LEN
            );
        } else {
            eprintln!("  (no valid HAS pages found)");
        }
        eprintln!(
            "  GALRawCNAV blocks: {}, {} CRC-failed, {} dummy pages, {} valid records",
            self.stats.has_blocks,
            self.stats.has_crc_fail,
            self.stats.has_dummy,
            self.stats.has_records
        );
    }

    fn print_b2b_stats(&self) {
        if !self.b2b_enable || self.stats.b2b_blocks == 0 {
            return;
        }
        eprintln!("\nBeiDou PPP-B2b Extraction Summary:");
        if self.stats.b2b_records > 0 {
            eprintln!("  {:<6} {:>8}", "PRN", "Records");
            eprintln!("  {:<6} {:>8}", "------", "--------");
            for (i, count) in self.stats.b2b_prn_count.iter().enumerate() {
                if *count > 0 {
                    eprintln!("  C{:<5} {:>8}", i + 1, count);
                }
            }
            eprintln!(
                "\n  File: {} ({} records x {} bytes = {} bytes)",
                self.b2b_path.display(),
                self.stats.b2b_records,
                B2B_RECORD_LEN,
                self.stats.b2b_records * B2B_RECORD_LEN
            );
        } else {
            eprintln!(
                "  (no PPP-B2b corrections found: the GEO satellites that broadcast\n   PPP-B2b were not tracked/output in this capture, or are not in -b2b-geo)"
            );
        }
        eprintln!(
            "  PPP-B2b messages read: {}, {} CRC-failed, {} B-CNAV3 nav skipped, {} GEO correction records",
            self.stats.b2b_blocks,
            self.stats.b2b_crc_fail,
            self.stats.b2b_nav_skipped,
            self.stats.b2b_records
        );
        if self.stats.qgc_b2b_dropped > 0 {
            eprintln!(
                "  {} QGC PPP-B2b messages dropped: no synchronized NAV-TIME or service abnormal",
                self.stats.qgc_b2b_dropped
            );
        }
    }
}

fn detect_format(path: &str) -> Option<Format> {
    match Path::new(path)
        .extension()?
        .to_str()?
        .to_ascii_lowercase()
        .as_str()
    {
        "sbf" => Some(Format::Sbf),
        "ubx" => Some(Format::Ubx),
        "dgs" => Some(Format::Dgs),
        "qgc" => Some(Format::Qgc),
        _ => None,
    }
}

fn artifact_path(input: &str, ext: &str) -> PathBuf {
    let base = Path::new(input)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let stem = base
        .rsplit_once('.')
        .map(|(s, _)| s)
        .filter(|s| !s.is_empty())
        .unwrap_or(&base);
    PathBuf::from(format!("{stem}.{ext}"))
}

fn print_usage() {
    for line in [
        "mrtk l6extract: extract QZSS L6 / Galileo HAS / BeiDou PPP-B2b from SBF/UBX/DGS/QGC files",
        "",
        "Usage: mrtk l6extract [OPTIONS] [FILE]",
        "",
        "Options:",
        "  -in, --input  FILE     Input SBF, UBX, DGS or QGC binary file (required)",
        "  -r   FORMAT            Receiver format: sbf, ubx, dgs, qgc (auto-detect",
        "                         from the extension .sbf / .ubx / .dgs / .qgc)",
        "  -o,  --output PREFIX   Output file prefix                  [\"l6\"]",
        "  -l6d                   Extract L6D frames only (CLAS, MADOCA iono)",
        "  -l6e                   Extract L6E frames only (MADOCA, QZNMA)",
        "  -no-has                Disable Galileo HAS extraction",
        "  -no-b2b                Disable BeiDou PPP-B2b extraction",
        "  -b2b-geo, --b2b-geo LIST",
        "                         BeiDou GEO PRNs carrying PPP-B2b    [\"C01-C04\"]",
        "                         (use C59-C62 for data before 2026-04-17)",
        "  -h,  --help            Show this help",
        "",
        "Output files:",
        "  {prefix}.{PRN}.l6d            Concatenated 250-byte QZSS L6 frames,",
        "  {prefix}.{PRN}.l6e            one file per L6 signal. Signal and PRN",
        "                                (L6D 193-202, L6E 203-212) come from",
        "                                the L6 frame header. DGS is the L6",
        "                                output of DATAGNSS QZS-6C / MA-10P.",
        "  {input-basename}.has          Galileo HAS pages from SBF GALRawCNAV",
        "                                (block 4024), 64-byte records per",
        "                                docs/design/gal-has.md §3, all PRNs in",
        "                                one file. SBF input only; on by default.",
        "  {input-basename}.b2b          BeiDou PPP-B2b messages from SBF BDSRawB2b",
        "                                (block 4242), 72-byte records per",
        "                                docs/design/bds-b2b.md §5, all GEO PRNs",
        "                                in one file. SBF (block 4242) or QGC",
        "                                (QGC-RAW-PPPB2B, time from NAV-TIME)",
        "                                input; on by default.",
        "",
        "QGC (Quectel LG290P) input: the port may mix NMEA, RTCM3 and QGC; only",
        "  the QGC frames are read. Enable NAV-TIME (0x08 0x21) for the .b2b times.",
        "",
        "Examples:",
        "  mrtk l6extract --input rover.sbf --output session1",
        "  mrtk l6extract rover.sbf            # L6 + rover.has",
    ] {
        eprintln!("{line}");
    }
}

pub fn run(args: &[String]) -> i32 {
    // fidelity: mrtk_normalize_args rewrites exact long-option tokens before
    // parsing, so even diagnostics name the short alias.
    let normalized: Vec<String> = args
        .iter()
        .map(|arg| {
            match arg.as_str() {
                "--input" => "-in",
                "--output" => "-o",
                "--b2b-geo" => "-b2b-geo",
                _ => arg.as_str(),
            }
            .to_string()
        })
        .collect();
    let args = &normalized[..];
    let mut infile: Option<String> = None;
    let mut fmt: Option<Format> = None;
    let mut prefix = "l6".to_string();
    let mut filter_l6d = false;
    let mut filter_l6e = false;
    let mut has_enable = true;
    let mut b2b_enable = true;
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-in" | "--input" if i + 1 < args.len() => {
                i += 1;
                infile = Some(args[i].clone());
            }
            "-r" if i + 1 < args.len() => {
                i += 1;
                fmt = Some(match args[i].to_ascii_lowercase().as_str() {
                    "sbf" => Format::Sbf,
                    "ubx" => Format::Ubx,
                    "dgs" => Format::Dgs,
                    "qgc" => Format::Qgc,
                    other => {
                        eprintln!("Error: unknown format '{other}'");
                        return 1;
                    }
                });
            }
            "-o" | "--output" if i + 1 < args.len() => {
                i += 1;
                prefix = args[i].clone();
            }
            "-l6d" => filter_l6d = true,
            "-l6e" => filter_l6e = true,
            "-no-has" => has_enable = false,
            "-no-b2b" => b2b_enable = false,
            "-b2b-geo" | "--b2b-geo" if i + 1 < args.len() => {
                i += 1;
                if mrtk_nav::bds::set_bdsgeo(Some(&args[i])) < 0 {
                    eprintln!("Error: invalid -b2b-geo list '{}'", args[i]);
                    return 1;
                }
            }
            "-h" | "--help" => {
                print_usage();
                return 0;
            }
            _ if !arg.starts_with('-') && infile.is_none() => infile = Some(arg.to_string()),
            _ => {
                eprintln!("Error: unknown option '{arg}'");
                print_usage();
                return 1;
            }
        }
        i += 1;
    }
    let Some(infile) = infile else {
        eprintln!("Error: -in FILE is required\n");
        print_usage();
        return 1;
    };
    if filter_l6d && filter_l6e {
        eprintln!(
            "Error: -l6d and -l6e are mutually exclusive\n       (specifying both filters out every frame).\n       Omit both flags to extract L6D and L6E together."
        );
        return 1;
    }
    let Some(fmt) = fmt.or_else(|| detect_format(&infile)) else {
        eprintln!("Error: cannot determine format from '{infile}'. Use -r sbf|ubx|dgs|qgc");
        return 1;
    };
    let mut file = match File::open(&infile) {
        Ok(f) => f,
        Err(_) => {
            eprintln!("Error: cannot open '{infile}'");
            return 1;
        }
    };
    let mut data = Vec::new();
    // fidelity: upstream stops at the first unreported stream read error and
    // still prints the extraction summaries for the bytes already consumed.
    let _ = file.read_to_end(&mut data);
    eprintln!(
        "l6extract: {} ({})",
        infile,
        match fmt {
            Format::Sbf => "SBF",
            Format::Ubx => "UBX",
            Format::Dgs => "DGS",
            Format::Qgc => "QGC",
        }
    );
    if fmt != Format::Sbf {
        has_enable = false;
    }
    if !matches!(fmt, Format::Sbf | Format::Qgc) {
        b2b_enable = false;
    }
    let mut ex = Extractor {
        prefix,
        filter_l6d,
        filter_l6e,
        has_enable,
        b2b_enable,
        has_path: artifact_path(&infile, "has"),
        b2b_path: artifact_path(&infile, "b2b"),
        has_file: None,
        b2b_file: None,
        outputs: BTreeMap::new(),
        stats: Stats::default(),
    };
    match fmt {
        Format::Sbf => ex.process_sbf(&data),
        Format::Ubx => ex.process_ubx(&data),
        Format::Dgs => ex.process_dgs(&data),
        Format::Qgc => ex.process_qgc(&data),
    }
    ex.print_stats();
    ex.print_has_stats();
    ex.print_b2b_stats();
    0
}
