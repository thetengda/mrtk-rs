//! fidelity: mrtk_rcv_skytraq.c — SkyTraq big-endian frame machine, checksum,
//! measurement epoch/raw/rawx lanes, GLONASS frequency response, ACK/NACK,
//! and navigation subframe dispatch surface. Almanac storage depth remains a
//! ledgered coverage gap.

use crate::sbf::Raw;
use mrtk_core::time::Gtime;
use mrtk_rtcm::msm::{
    satno_of, CODE_L1C, CODE_L1X, CODE_L2C, CODE_L2I, CODE_L2X, CODE_L3X, CODE_L5X, CODE_L6I,
    CODE_L6X, CODE_L7I, CODE_L7X, NEXOBS, NFREQ, SNR_UNIT,
};

const STQSYNC1: u8 = 0xA0;
const STQSYNC2: u8 = 0xA1;
const MAXRAWLEN: usize = 16384;
const SYS_GPS: i32 = 1;
const SYS_SBS: i32 = 2;
const SYS_GLO: i32 = 4;
const SYS_GAL: i32 = 8;
const SYS_QZS: i32 = 16;
const SYS_CMP: i32 = 32;

fn u1(b: &[u8], off: usize) -> u8 {
    b[off]
}
fn i1(b: &[u8], off: usize) -> i32 {
    b[off] as i8 as i32
}
fn u2(b: &[u8], off: usize) -> u16 {
    u16::from_be_bytes([b[off], b[off + 1]])
}
fn u4(b: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn r4(b: &[u8], off: usize) -> f64 {
    f32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]]) as f64
}
fn r8(b: &[u8], off: usize) -> f64 {
    f64::from_be_bytes([
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
        b[off + 4],
        b[off + 5],
        b[off + 6],
        b[off + 7],
    ])
}
fn checksum(buff: &[u8], len: usize) -> u8 {
    let mut cs = 0u8;
    for i in 4..len.saturating_sub(3) {
        cs ^= buff[i];
    }
    cs
}
fn adjgpsweek(week: i32) -> i32 {
    mrtk_rtcm::ephdec::adjgpsweek(week, mrtk_rtcm::ephdec::timeget())
}

/// fidelity: decode_stqtime — measurement epoch time and IOD primer
fn decode_stqtime(raw: &mut Raw) -> i32 {
    let p = 4usize;
    raw.stq_iod = u1(&raw.buff, p + 1) as i32;
    let week = adjgpsweek(u2(&raw.buff, p + 2) as i32);
    let tow = u4(&raw.buff, p + 4) as f64 * 0.001;
    raw.time = Gtime::gpst(week, tow);
    0
}

/// fidelity: decode_stqraw — legacy single-frequency raw measurement block
fn decode_stqraw(raw: &mut Raw) -> i32 {
    let mut p = 4usize;
    let iod = u1(&raw.buff, p + 1) as i32;
    if iod != raw.stq_iod {
        return -1;
    }
    let nsat = u1(&raw.buff, p + 2) as usize;
    if raw.len < 8 + 23 * nsat {
        return -1;
    }
    let mut n = 0usize;
    p += 3;
    for _ in 0..nsat {
        if n >= raw.obs.data.len() {
            break;
        }
        let mut prn = u1(&raw.buff, p) as i32;
        let sys = if (1..=37).contains(&prn) {
            SYS_GPS
        } else if (1..=27).contains(&(prn - 64)) {
            prn -= 64;
            SYS_GLO
        } else if (193..=199).contains(&prn) {
            SYS_QZS
        } else if (1..=63).contains(&(prn - 200)) {
            prn -= 200;
            SYS_CMP
        } else {
            p += 23;
            continue;
        };
        let sat = satno_of(sys, prn);
        if sat == 0 {
            p += 23;
            continue;
        }
        let ind = u1(&raw.buff, p + 22);
        let pr1 = if ind & 1 == 0 {
            0.0
        } else {
            r8(&raw.buff, p + 2)
        };
        let mut cp1 = if ind & 4 == 0 {
            0.0
        } else {
            r8(&raw.buff, p + 10)
        };
        cp1 -= ((cp1 + 1e9) / 2e9).floor() * 2e9;
        let d = &mut raw.obs.data[n];
        d.p[0] = pr1;
        d.l[0] = cp1;
        d.d[0] = if ind & 2 == 0 {
            0.0
        } else {
            r4(&raw.buff, p + 18) as f32 as f64
        };
        d.snr[0] = (u1(&raw.buff, p + 1) as f64 / SNR_UNIT + 0.5) as u16;
        d.lli[0] = 0;
        d.code[0] = if sys == SYS_CMP { CODE_L2I } else { CODE_L1C };
        raw.lockt[(sat - 1) as usize][0] = if ind & 8 != 0 { 1.0 } else { 0.0 };
        if d.l[0] != 0.0 {
            d.lli[0] = raw.lockt[(sat - 1) as usize][0] as u8;
            raw.lockt[(sat - 1) as usize][0] = 0.0;
        }
        if raw.opt.contains("-INVCP") {
            d.l[0] *= -1.0;
        }
        d.time = raw.time;
        d.sat = sat;
        for j in 1..NFREQ + NEXOBS {
            d.l[j] = 0.0;
            d.p[j] = 0.0;
            d.d[j] = 0.0;
            d.snr[j] = 0;
            d.lli[j] = 0;
            d.code[j] = 0;
        }
        n += 1;
        p += 23;
    }
    raw.obs.n = n;
    if n > 0 {
        1
    } else {
        0
    }
}

fn rawx_sig(gnss_type: u8, signal_type: u8) -> (i32, u8) {
    match gnss_type {
        0 => (
            SYS_GPS,
            match signal_type {
                1 => CODE_L1X,
                2 => CODE_L2X,
                4 => CODE_L5X,
                _ => CODE_L1C,
            },
        ),
        1 => (SYS_SBS, CODE_L1C),
        2 => (
            SYS_GLO,
            match signal_type {
                2 => CODE_L2C,
                4 => CODE_L3X,
                _ => CODE_L1C,
            },
        ),
        3 => (
            SYS_GAL,
            match signal_type {
                4 => CODE_L5X,
                5 => CODE_L7X,
                6 => CODE_L6X,
                _ => CODE_L1C,
            },
        ),
        4 => (
            SYS_QZS,
            match signal_type {
                1 => CODE_L1X,
                2 => CODE_L2X,
                4 => CODE_L5X,
                6 => CODE_L6X,
                _ => CODE_L1C,
            },
        ),
        5 => (
            SYS_CMP,
            match signal_type {
                4 => CODE_L7I,
                6 => CODE_L6I,
                _ => CODE_L2I,
            },
        ),
        _ => (0, 0),
    }
}

/// fidelity: decode_stqrawx — extended raw measurement v1. Upstream computes
/// `sig` but then always writes CODE_L1C/CODE_L2I into code[0]; that quirk is
/// mirrored rather than repaired.
fn decode_stqrawx(raw: &mut Raw) -> i32 {
    let mut p = 4usize;
    raw.stq_iod = u1(&raw.buff, p + 2) as i32;
    let week = adjgpsweek(u2(&raw.buff, p + 3) as i32);
    let tow = u4(&raw.buff, p + 5) as f64 * 0.001;
    raw.time = Gtime::gpst(week, tow);
    let nsat = u1(&raw.buff, p + 13) as usize;
    if raw.len < 19 + 31 * nsat {
        return -1;
    }
    let mut n = 0usize;
    p += 14;
    for _ in 0..nsat {
        if n >= raw.obs.data.len() {
            break;
        }
        let gnss_type = u1(&raw.buff, p) & 0x0f;
        let signal_type = (u1(&raw.buff, p) >> 4) & 0x0f;
        let (sys, _sig) = rawx_sig(gnss_type, signal_type);
        let prn = u1(&raw.buff, p + 1) as i32;
        let sat = if sys == 0 { 0 } else { satno_of(sys, prn) };
        if sat == 0 {
            p += 31;
            continue;
        }
        if gnss_type == 2 {
            raw.nav_geph[(prn - 1) as usize].frq = (u1(&raw.buff, p + 2) & 0x0f) as i32 - 7;
        }
        let ind = u2(&raw.buff, p + 27);
        let pr1 = if ind & 1 == 0 {
            0.0
        } else {
            r8(&raw.buff, p + 4)
        };
        let mut cp1 = if ind & 4 == 0 {
            0.0
        } else {
            r8(&raw.buff, p + 12)
        };
        cp1 -= ((cp1 + 1e9) / 2e9).floor() * 2e9;
        let d = &mut raw.obs.data[n];
        d.p[0] = pr1;
        d.l[0] = cp1;
        d.d[0] = if ind & 2 == 0 {
            0.0
        } else {
            r4(&raw.buff, p + 20) as f32 as f64
        };
        d.snr[0] = (u1(&raw.buff, p + 3) as f64 / SNR_UNIT + 0.5) as u16;
        d.lli[0] = 0;
        d.code[0] = if sys == SYS_CMP { CODE_L2I } else { CODE_L1C };
        raw.lockt[(sat - 1) as usize][0] = if ind & 8 != 0 { 1.0 } else { 0.0 };
        if d.l[0] != 0.0 {
            d.lli[0] = raw.lockt[(sat - 1) as usize][0] as u8;
            raw.lockt[(sat - 1) as usize][0] = 0.0;
        }
        if raw.opt.contains("-INVCP") {
            d.l[0] *= -1.0;
        }
        d.time = raw.time;
        d.sat = sat;
        for j in 1..NFREQ + NEXOBS {
            d.l[j] = 0.0;
            d.p[j] = 0.0;
            d.d[j] = 0.0;
            d.snr[j] = 0;
            d.lli[j] = 0;
            d.code[j] = 0;
        }
        n += 1;
        p += 31;
    }
    raw.obs.n = n;
    if n > 0 {
        1
    } else {
        0
    }
}

fn save_subfrm(sat: i32, raw: &mut Raw) -> usize {
    /* fidelity: save_subfrm — validate the LNAV preamble/id and store each
    30-byte subframe in its id-addressed slot. */
    if raw.buff[7] != 0x8b {
        return 0;
    }
    let id = ((raw.buff[12] >> 2) & 0x7) as usize;
    if !(1..=5).contains(&id) {
        return 0;
    }
    let start = (id - 1) * 30;
    raw.subfrm[(sat - 1) as usize][start..start + 30].copy_from_slice(&raw.buff[7..37]);
    id
}

fn decode_ephem(sat: i32, raw: &mut Raw) -> i32 {
    let Some(mut eph) =
        mrtk_nav::lnav::decode_frame_eph(&raw.subfrm[(sat - 1) as usize], adjgpsweek)
    else {
        return 0;
    };
    if !raw.opt.contains("-EPHALL")
        && eph.iode == raw.nav_eph[(sat - 1) as usize].iode
        && eph.iodc == raw.nav_eph[(sat - 1) as usize].iodc
    {
        return 0;
    }
    eph.sat = sat;
    raw.nav_eph[(sat - 1) as usize] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

fn adj_utcweek_stq(time: Gtime, utc: &mut [f64; 8]) {
    /* fidelity: mrtk_rcv_skytraq.c adj_utcweek — unlike the UBX/NovAtel/Javad
    helper, SkyTraq expands only utc[3] and leaves WN_LSF (utc[5]) untouched. */
    if utc[3] >= 256.0 {
        return;
    }
    let week = time.gpst_week();
    utc[3] += ((week / 256) * 256) as f64;
    if utc[3] < week as f64 - 128.0 {
        utc[3] += 256.0;
    } else if utc[3] > week as f64 + 128.0 {
        utc[3] -= 256.0;
    }
}

fn decode_alm1_stq(sat: i32, raw: &mut Raw, sys: i32) -> i32 {
    /* fidelity: decode_alm1 event gate for the ion/UTC subset. LNAV almanac
    storage is not yet represented in shared Raw, a ledgered depth gap. */
    let Some((ion, mut utc)) = mrtk_nav::lnav::decode_frame_ionutc(&raw.subfrm[(sat - 1) as usize])
    else {
        return 0;
    };
    adj_utcweek_stq(raw.time, &mut utc);
    if sys == SYS_QZS {
        raw.ion_qzs = ion;
        raw.utc_qzs = utc;
    } else {
        raw.ion_gps = ion;
        raw.utc_gps = utc;
    }
    9
}

/// fidelity: decode_stqgps — GPS/QZSS LNAV subframe block
fn decode_stqgps(raw: &mut Raw) -> i32 {
    if raw.len < 40 {
        return -1;
    }
    let prn = u1(&raw.buff, 5) as i32;
    let sys = if (193..=202).contains(&prn) {
        SYS_QZS
    } else {
        SYS_GPS
    };
    let sat = satno_of(sys, prn);
    if sat == 0 {
        return -1;
    }
    let id = save_subfrm(sat, raw);
    if id == 3 {
        decode_ephem(sat, raw)
    } else if id == 4 {
        decode_alm1_stq(sat, raw, sys)
    } else {
        0
    }
}

/// fidelity: decode_stqglo — GLONASS immediate strings 1-4 assembled into the
/// canonical 10-byte-per-string bit layout
fn decode_stqglo(raw: &mut Raw) -> i32 {
    if raw.len < 19 {
        return -1;
    }
    let prn = u1(&raw.buff, 5) as i32 - 64;
    let sat = satno_of(SYS_GLO, prn);
    if sat == 0 {
        return -1;
    }
    let m = u1(&raw.buff, 6) as usize;
    if !(1..=4).contains(&m) {
        return 0;
    }
    let idx = (sat - 1) as usize;
    let base = (m - 1) * 10;
    mrtk_rtcm::frame::setbitu(&mut raw.subfrm[idx][base..base + 10], 1, 4, m as u64);
    for i in 0..9 {
        let v = u1(&raw.buff, 7 + i) as u64;
        mrtk_rtcm::frame::setbitu(&mut raw.subfrm[idx][base..base + 10], 5 + i * 8, 8, v);
    }
    if m != 4 {
        return 0;
    }
    let Some(mut geph) = mrtk_nav::glostr::decode_glostr_eph(&raw.subfrm[idx], raw.time) else {
        return 0;
    };
    if geph.sat != sat {
        return 0;
    }
    if !raw.opt.contains("-EPHALL") && geph.iode == raw.nav_geph[(prn - 1) as usize].iode {
        return 0;
    }
    geph.frq = raw.nav_geph[(prn - 1) as usize].frq;
    raw.nav_geph[(prn - 1) as usize] = geph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_stqbds — parity-stripped BDS D1/D2 subframe blocks,
/// re-expanded into the canonical 30-bit-word subframe layout
fn decode_stqbds(raw: &mut Raw) -> i32 {
    if raw.len < 38 {
        return -1;
    }
    let prn = u1(&raw.buff, 5) as i32 - 200;
    let sat = satno_of(SYS_CMP, prn);
    if sat == 0 {
        return -1;
    }
    let id = u1(&raw.buff, 6) as usize;
    if !(1..=5).contains(&id) {
        return -1;
    }
    let idx = (sat - 1) as usize;
    let p = 7usize;
    let mut eph = if prn > 5 {
        let mut j = 0usize;
        let word = mrtk_rtcm::frame::getbitu(&raw.buff[p..], j, 26) << 4;
        j += 26;
        mrtk_rtcm::frame::setbitu(&mut raw.subfrm[idx][(id - 1) * 38..id * 38], 0, 30, word);
        for i in 1..10 {
            let word = mrtk_rtcm::frame::getbitu(&raw.buff[p..], j, 22) << 8;
            j += 22;
            mrtk_rtcm::frame::setbitu(
                &mut raw.subfrm[idx][(id - 1) * 38..id * 38],
                i * 30,
                30,
                word,
            );
        }
        if id != 3 {
            return 0;
        }
        let Some(eph) = mrtk_nav::bdsraw::decode_bds_d1_eph(&raw.subfrm[idx]) else {
            return 0;
        };
        eph
    } else {
        if id != 1 {
            return 0;
        }
        let pgn = mrtk_rtcm::frame::getbitu(&raw.buff[p..], 26 + 12, 4) as usize;
        if !(1..=10).contains(&pgn) {
            return -1;
        }
        let mut j = 0usize;
        let word = mrtk_rtcm::frame::getbitu(&raw.buff[p..], j, 26) << 4;
        j += 26;
        mrtk_rtcm::frame::setbitu(&mut raw.subfrm[idx][(pgn - 1) * 38..pgn * 38], 0, 30, word);
        for i in 1..10 {
            let word = mrtk_rtcm::frame::getbitu(&raw.buff[p..], j, 22) << 8;
            j += 22;
            mrtk_rtcm::frame::setbitu(
                &mut raw.subfrm[idx][(pgn - 1) * 38..pgn * 38],
                i * 30,
                30,
                word,
            );
        }
        if pgn != 10 {
            return 0;
        }
        let Some(eph) = mrtk_nav::bdsraw::decode_bds_d2_eph(&raw.subfrm[idx]) else {
            return 0;
        };
        eph
    };
    if !raw.opt.contains("-EPHALL") && raw.nav_eph[idx].toe.timediff(&eph.toe) == 0.0 {
        return 0;
    }
    eph.sat = sat;
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

fn decode_stqgloe(raw: &mut Raw) -> i32 {
    if raw.len < 50 {
        return -1;
    }
    let prn = u1(&raw.buff, 5) as i32;
    if satno_of(SYS_GLO, prn) == 0 {
        return -1;
    }
    raw.nav_geph[(prn - 1) as usize].frq = i1(&raw.buff, 6);
    0
}

fn decode_stqack(raw: &mut Raw) -> i32 {
    if raw.len < 9 {
        -1
    } else {
        0
    }
}
fn decode_stqnack(raw: &mut Raw) -> i32 {
    if raw.len < 9 {
        -1
    } else {
        0
    }
}

/// fidelity: decode_stq — checksum then upstream type switch. Navigation
/// subframe families are present in the switch but land in the next slice.
fn decode_stq(raw: &mut Raw) -> i32 {
    let type_ = u1(&raw.buff, 4);
    let p = raw.len - 3;
    if checksum(&raw.buff, raw.len) != raw.buff[p]
        || raw.buff[p + 1] != 0x0d
        || raw.buff[p + 2] != 0x0a
    {
        return -1;
    }
    match type_ {
        0xdc => decode_stqtime(raw),
        0xdd => decode_stqraw(raw),
        0xe5 => decode_stqrawx(raw),
        0x5c => decode_stqgloe(raw),
        0x83 => decode_stqack(raw),
        0x84 => decode_stqnack(raw),
        0xe0 => decode_stqgps(raw),
        0xe1 => decode_stqglo(raw),
        0xe2 | 0xe3 => decode_stqbds(raw),
        _ => 0,
    }
}

fn sync_stq(buff: &mut [u8], data: u8) -> bool {
    buff[0] = buff[1];
    buff[1] = data;
    buff[0] == STQSYNC1 && buff[1] == STQSYNC2
}

/// fidelity: input_stqf — frame-oriented file input with upstream's
/// 4096-byte sync scan limit and block reads. EOF or a short frame read
/// returns -2.
pub fn input_stqf<R: std::io::Read>(raw: &mut Raw, reader: &mut R) -> i32 {
    if raw.nbyte == 0 {
        let mut i = 0usize;
        loop {
            let mut data = [0u8; 1];
            if reader.read_exact(&mut data).is_err() {
                return -2;
            }
            if sync_stq(&mut raw.buff[..2], data[0]) {
                break;
            }
            if i >= 4096 {
                return 0;
            }
            i += 1;
        }
    }
    if reader.read_exact(&mut raw.buff[2..4]).is_err() {
        return -2;
    }
    raw.nbyte = 4;
    raw.len = u2(&raw.buff, 2) as usize + 7;
    if raw.len > MAXRAWLEN {
        raw.nbyte = 0;
        return -1;
    }
    if reader.read_exact(&mut raw.buff[4..raw.len]).is_err() {
        return -2;
    }
    raw.nbyte = 0;
    decode_stq(raw)
}

/// fidelity: input_stq — sync a0 a1, big-endian payload length + 7, checksum
/// and CRLF tail validation inside decode_stq.
pub fn input_stq(raw: &mut Raw, data: u8) -> i32 {
    if raw.nbyte == 0 {
        if !sync_stq(&mut raw.buff[..2], data) {
            return 0;
        }
        raw.nbyte = 2;
        return 0;
    }
    if raw.nbyte < raw.buff.len() {
        raw.buff[raw.nbyte] = data;
    }
    raw.nbyte += 1;
    if raw.nbyte == 4 {
        raw.len = u2(&raw.buff, 2) as usize + 7;
        if raw.len > MAXRAWLEN {
            raw.nbyte = 0;
            return -1;
        }
    }
    if raw.nbyte < 4 || raw.nbyte < raw.len {
        return 0;
    }
    raw.nbyte = 0;
    decode_stq(raw)
}

fn atoi_c(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0usize;
    let mut sign = 1i32;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        if b[i] == b'-' {
            sign = -1;
        }
        i += 1;
    }
    let mut v = 0i32;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v.wrapping_mul(10).wrapping_add((b[i] - b'0') as i32);
        i += 1;
    }
    v.wrapping_mul(sign)
}

fn rate_arg(arg: &str) -> u8 {
    match arg {
        "1Hz" => 0,
        "2Hz" => 1,
        "4Hz" => 2,
        "5Hz" => 3,
        "10Hz" => 4,
        "20Hz" => 5,
        _ => atoi_c(arg) as u8,
    }
}

/// fidelity: gen_stq — generate a SkyTraq binary configuration message. The
/// argument-count conditions intentionally mirror upstream, including cases
/// where a sole value argument is ignored.
pub fn gen_stq(msg: &str, buff: &mut [u8]) -> usize {
    const ID_RESTART: u8 = 0x01;
    const ID_CFGSERI: u8 = 0x05;
    const ID_CFGFMT: u8 = 0x09;
    const ID_CFGRATE: u8 = 0x12;
    const ID_CFGBIN: u8 = 0x1E;
    const ID_GETGLOEPH: u8 = 0x5B;
    let args: Vec<&str> = msg.split(' ').filter(|s| !s.is_empty()).take(32).collect();
    if args.is_empty() {
        return 0;
    }
    let narg = args.len();
    let mut out = vec![STQSYNC1, STQSYNC2];
    match args[0] {
        "RESTART" => {
            out.extend_from_slice(&[0, 15, ID_RESTART]);
            out.push(if narg > 2 { atoi_c(args[1]) as u8 } else { 0 });
            out.extend_from_slice(&[0; 14]);
        }
        "CFG-SERI" => {
            out.extend_from_slice(&[0, 4, ID_CFGSERI]);
            for i in 1..4 {
                out.push(if narg > i + 1 {
                    atoi_c(args[i]) as u8
                } else {
                    0
                });
            }
        }
        "CFG-FMT" => {
            out.extend_from_slice(&[0, 3, ID_CFGFMT]);
            for i in 1..3 {
                out.push(if narg > i + 1 {
                    atoi_c(args[i]) as u8
                } else {
                    0
                });
            }
        }
        "CFG-RATE" => {
            out.extend_from_slice(&[0, 8, ID_CFGRATE]);
            out.push(if narg > 2 { rate_arg(args[1]) } else { 0 });
            for i in 2..8 {
                out.push(if narg > i + 1 {
                    atoi_c(args[i]) as u8
                } else {
                    0
                });
            }
        }
        "CFG-BIN" => {
            out.extend_from_slice(&[0, 9, ID_CFGBIN]);
            out.push(if narg > 2 { rate_arg(args[1]) } else { 0 });
            for i in 2..9 {
                out.push(if narg > i + 1 {
                    atoi_c(args[i]) as u8
                } else {
                    0
                });
            }
        }
        "GET-GLOEPH" => {
            out.extend_from_slice(&[0, 2, ID_GETGLOEPH]);
            out.push(if narg >= 2 { atoi_c(args[1]) as u8 } else { 0 });
        }
        _ => return 0,
    }
    let n = out.len();
    let cs = checksum(&out, n + 3);
    out.push(cs);
    out.push(0x0D);
    out.push(0x0A);
    let copy = out.len().min(buff.len());
    buff[..copy].copy_from_slice(&out[..copy]);
    if copy < out.len() {
        0
    } else {
        n + 3
    }
}
