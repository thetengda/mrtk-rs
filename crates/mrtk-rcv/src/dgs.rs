//! fidelity: mrtk_rcv_dgs.c — DGS L6 container frames: sync/checksum/fletcher
//! validation, big-endian TOW, status flags reported not applied

use crate::l6route::{decode_qzss_l6frame, l6_parse_header, L6_FRAME_LEN};

pub const DGS_FRAME_LEN: usize = 272;
pub const DGS_SYNC1: u8 = 0xF1;
pub const DGS_SYNC2: u8 = 0xD9;
pub const DGS_GROUP_RAW: u8 = 0x02;
pub const DGS_ID_QZSSL6: u8 = 0x10;
pub const DGS_PAYLOAD_LEN: usize = 264;
pub const DGS_DATA_WORDS: u8 = 65;
pub const DGS_FLAG_RS: u8 = 0x01;
pub const DGS_FLAG_WEEK: u8 = 0x02;
pub const DGS_FLAG_TOW: u8 = 0x04;
pub const DGS_FLAG_UNUSABLE: u8 = 0x07;

#[derive(Default)]
pub struct DgsL6<'a> {
    pub prn: i32,
    pub week: i32,
    pub tow: f64,
    pub snr: u8,
    pub flag: u8,
    pub l6: &'a [u8],
}

/// fidelity: dgs_decode_l6 — container validation and field extraction
pub fn dgs_decode_l6<'a>(frame: &'a [u8]) -> Option<DgsL6<'a>> {
    if frame.len() < DGS_FRAME_LEN {
        return None;
    }
    if frame[0] != DGS_SYNC1
        || frame[1] != DGS_SYNC2
        || frame[2] != DGS_GROUP_RAW
        || frame[3] != DGS_ID_QZSSL6
    {
        return None;
    }
    if (frame[4] as usize | ((frame[5] as usize) << 8)) != DGS_PAYLOAD_LEN
        || frame[9] != DGS_DATA_WORDS
    {
        return None;
    }
    let mut c1 = 0u8;
    let mut c2 = 0u8;
    for i in 2..DGS_FRAME_LEN - 2 {
        c1 = c1.wrapping_add(frame[i]);
        c2 = c2.wrapping_add(c1);
    }
    if c1 != frame[DGS_FRAME_LEN - 2] || c2 != frame[DGS_FRAME_LEN - 1] {
        return None;
    }
    Some(DgsL6 {
        prn: (frame[6] as i32 | ((frame[7] as i32) << 8)) - 700,
        week: ((frame[10] as i32) << 8) | frame[11] as i32,
        tow: (((frame[12] as u32) << 24)
            | ((frame[13] as u32) << 16)
            | ((frame[14] as u32) << 8)
            | frame[15] as u32) as f64
            * 1e-3,
        snr: frame[16],
        flag: frame[17],
        l6: &frame[18..18 + L6_FRAME_LEN],
    })
}

/// streaming input machine — fidelity: input_dgs byte feeding with sync
/// realignment. Returns (ret, l6tag) per completed frame.
pub struct DgsInput {
    pub buff: Vec<u8>,
    pub l6tag: f64,
    pub time_week: i32,
    pub time_tow: f64,
    pub cur_prn: u8,
    /// fidelity: rtcm->buff — data part of the last routed L6 frame (218 bytes)
    pub l6frame: [u8; 250],
    /// fidelity: raw->ephsat — satellite of the last routed frame header PRN
    pub ephsat: i32,
    pub last_flag: u8,
    /// upstream MADOCA L6E decoder state. Upstream shares the global mcssr
    /// channel through rtcm_t; Rust keeps the store with this input owner, as
    /// in the UBX/QGC/SBF container decoders.
    pub mcssr: crate::mcssr::Mcssr,
    pub ssr: Vec<crate::mcssr::Ssr>,
}

impl Default for DgsInput {
    fn default() -> Self {
        DgsInput {
            buff: Vec::new(),
            l6tag: 0.0,
            time_week: 0,
            time_tow: 0.0,
            cur_prn: 0,
            l6frame: [0; 250],
            ephsat: 0,
            last_flag: 0,
            mcssr: crate::mcssr::Mcssr::default(),
            ssr: vec![crate::mcssr::Ssr::default(); crate::mcssr::MAXSAT],
        }
    }
}

const DGS_SYNC: [u8; 4] = [DGS_SYNC1, DGS_SYNC2, DGS_GROUP_RAW, DGS_ID_QZSSL6];

fn align_raw(raw: &mut crate::sbf::Raw, from: usize) {
    let mut i = from;
    while i < raw.nbyte {
        let n = (raw.nbyte - i).min(4);
        if raw.buff[i..i + n] == DGS_SYNC[..n] {
            break;
        }
        i += 1;
    }
    raw.buff.copy_within(i..raw.nbyte, 0);
    raw.nbyte -= i;
}

/// fidelity: decode_dgs_l6 operating directly on the shared raw_t lane.
fn decode_dgs_l6_raw(raw: &mut crate::sbf::Raw, dgs: &DgsL6<'_>) -> i32 {
    if dgs.flag & DGS_FLAG_RS != 0 {
        return -1;
    }
    if dgs.flag & DGS_FLAG_UNUSABLE != 0 {
        return 0;
    }
    raw.l6frame.copy_from_slice(dgs.l6);
    raw.time = mrtk_core::time::Gtime::gpst(dgs.week, dgs.tow);
    raw.l6tag = dgs.week as f64 * 604800.0 + dgs.tow;
    let (_ok, hdr) = l6_parse_header(dgs.l6);
    let is_l6d = hdr.prn <= 202;
    raw.mcssr.ftag = raw.l6tag;
    let mut mc = std::mem::take(&mut raw.mcssr);
    let mut ssr_store = std::mem::take(&mut raw.ssr);
    let ret = {
        let mut l6e =
            |fr: &[u8]| -> i32 { crate::mcssr::decode_qzss_l6emsg(&mut mc, fr, &mut ssr_store) };
        let hook: Option<&mut crate::l6route::L6eHook> = Some(&mut l6e);
        decode_qzss_l6frame(dgs.l6, is_l6d, raw.l6tag, hook)
    };
    raw.mcssr = mc;
    raw.ssr = ssr_store;
    if ret == 10 || ret == 16 {
        raw.ephsat = crate::mcssr::satno(crate::mcssr::SYS_QZS, hdr.prn as i32);
    }
    ret
}

/// fidelity: input_dgs operating directly on shared raw_t state. This is the
/// STRFMT_DGS branch of upstream input_raw; the legacy DgsInput owner remains
/// as a compatibility wrapper for existing callers.
pub fn input_dgs_raw(raw: &mut crate::sbf::Raw, data: u8) -> i32 {
    if raw.nbyte < raw.buff.len() {
        raw.buff[raw.nbyte] = data;
    }
    raw.nbyte += 1;
    align_raw(raw, 0);
    if raw.nbyte < DGS_FRAME_LEN {
        return 0;
    }
    let frame: Vec<u8> = raw.buff[..raw.nbyte].to_vec();
    let Some(dgs) = dgs_decode_l6(&frame) else {
        align_raw(raw, 1);
        return 0;
    };
    raw.len = raw.nbyte;
    raw.nbyte = 0;
    decode_dgs_l6_raw(raw, &dgs)
}

impl DgsInput {
    fn align(&mut self, from: usize) {
        let mut i = from;
        while i < self.buff.len() {
            let n = (self.buff.len() - i).min(4);
            if self.buff[i..i + n] == DGS_SYNC[..n] {
                break;
            }
            i += 1;
        }
        self.buff.drain(..i);
    }

    /// fidelity: input_dgs — byte-fed frame assembly; returns the routing code
    /// of decode_qzss_l6frame for complete frames (0 otherwise/-1 RS failure)
    pub fn input(&mut self, data: u8, l6e_decode: Option<&mut crate::l6route::L6eHook<'_>>) -> i32 {
        self.buff.push(data);
        self.align(0);
        if self.buff.len() < DGS_FRAME_LEN {
            return 0;
        }
        let frame: Vec<u8> = self.buff.clone();
        let dgs = match dgs_decode_l6(&frame) {
            Some(d) => d,
            None => {
                self.align(1);
                return 0;
            }
        };
        self.buff.clear();
        /* decode_dgs_l6 routing */
        self.last_flag = dgs.flag;
        if dgs.flag & DGS_FLAG_RS != 0 {
            return -1;
        }
        if dgs.flag & DGS_FLAG_UNUSABLE != 0 {
            return 0;
        }
        self.time_week = dgs.week;
        self.time_tow = dgs.tow;
        self.l6tag = dgs.week as f64 * 604800.0 + dgs.tow;
        let (_ok, hdr) = l6_parse_header(dgs.l6);
        self.cur_prn = hdr.prn;
        self.l6frame.copy_from_slice(dgs.l6);
        self.ephsat = crate::mcssr::satno(crate::mcssr::SYS_QZS, hdr.prn as i32);
        let is_l6d = hdr.prn <= 202;
        if l6e_decode.is_some() {
            return decode_qzss_l6frame(dgs.l6, is_l6d, self.l6tag, l6e_decode);
        }
        /* production lane: upstream decode_dgs_l6 feeds the completed frame to
        the MADOCA decoder after stamping its receiver time tag. Rust owns that
        decoder in the input object, so move the fields out only for the duration
        of the decode hook call. */
        self.mcssr.ftag = self.l6tag;
        let mut mc = std::mem::take(&mut self.mcssr);
        let mut ssr_store = std::mem::take(&mut self.ssr);
        let ret = {
            let mut l6e = |fr: &[u8]| -> i32 {
                crate::mcssr::decode_qzss_l6emsg(&mut mc, fr, &mut ssr_store)
            };
            let hook: Option<&mut crate::l6route::L6eHook> = Some(&mut l6e);
            decode_qzss_l6frame(dgs.l6, is_l6d, self.l6tag, hook)
        };
        self.mcssr = mc;
        self.ssr = ssr_store;
        ret
    }
}
