//! fidelity: mrtk_rcv_qgc.c — QGC (Quectel LG290P) stream demux: QGC frames and
//! an embedded RTCM3 stream in one byte stream. NAV-TIME gated staging of
//! PPP-B2b / HAS / QZSSL6 raw messages

use crate::mcssr::{satno, Mcssr, Ssr, MAXSAT, SYS_CMP, SYS_QZS};
use mrtk_core::time::Gtime;

pub const QGC_SYNC1: u8 = 0x51;
pub const QGC_SYNC2: u8 = 0x47;
pub const QGC_HDR_LEN: usize = 6;
pub const QGC_HAS_MAXMSG: usize = 53 * 32;
pub const RAW_WRAP_LEN: usize = 24;
pub const HAS_PAGE_LEN: usize = 53;
pub const QGC_MAX_PAYLOAD: usize = RAW_WRAP_LEN + QGC_HAS_MAXMSG;
pub const RTCM3_PREAMBLE: u8 = 0xD3;

pub const fn qgc_id(grp: u8, num: u8) -> u16 {
    ((grp as u16) << 8) | num as u16
}
pub const ID_RAW_PPPB2B: u16 = qgc_id(0x0A, 0xB2);
pub const ID_RAW_QZSSL6: u16 = qgc_id(0x0A, 0xB6);
pub const ID_RAW_HASE6: u16 = qgc_id(0x0A, 0xE6);
pub const ID_NAV_TIME: u16 = qgc_id(0x08, 0x21);

const LEN_RAW_PPPB2B: usize = 85;
const LEN_RAW_QZSSL6: usize = 274;
const LEN_NAV_TIME: usize = 48;

fn u2(p: &[u8]) -> u16 {
    p[0] as u16 | ((p[1] as u16) << 8)
}
fn u4(p: &[u8]) -> u32 {
    p[0] as u32 | ((p[1] as u32) << 8) | ((p[2] as u32) << 16) | ((p[3] as u32) << 24)
}

/// fidelity: qgc_t — receiver dependent data
#[derive(Default)]
pub struct QgcState {
    pub has_msg: Vec<u8>,
    pub has_nbyte: usize,
    pub time_ok: bool,
    pub time: Gtime,
    pub dt_nav: f64,
    pub l6seen: [u32; 2],
}

impl QgcState {
    pub fn new() -> Self {
        QgcState {
            has_msg: vec![0u8; QGC_HAS_MAXMSG],
            ..Default::default()
        }
    }
}

/// streaming control — raw_t lane analogue
pub struct QgcInput {
    pub nbyte: usize,
    pub len: usize,
    pub buff: Vec<u8>,
    pub q: QgcState,
    /// caller-visible outputs (raw_t fields upstream)
    pub time: Gtime,
    pub l6tag: f64,
    pub ephsat: i32,
    pub b2b_msg: [u8; 61],
    pub b2b_prn: i32,
    pub b2b_time: Gtime,
    pub has_prn: i32,
    pub has_time: Gtime,
    /// L6 frame data of the last routed frame + decoder state
    pub l6frame: [u8; 250],
    pub mcssr: Mcssr,
    pub ssr: Vec<Ssr>,
    /// embedded RTCM3 stream state
    pub rtcm: mrtk_rtcm::rtcm::Rtcm,
    /// rtcm-side outputs mirrored for rtcm_to_raw (obs copies etc.)
    pub obs_copied: bool,
    pub rtcm_ephsat: i32,
    pub rtcm_ephset: i32,
    pub ephset: i32,
}

impl Default for QgcInput {
    fn default() -> Self {
        QgcInput {
            nbyte: 0,
            len: 0,
            buff: vec![0u8; 16384],
            q: QgcState::new(),
            time: Gtime::default(),
            l6tag: 0.0,
            ephsat: 0,
            b2b_msg: [0; 61],
            b2b_prn: 0,
            b2b_time: Gtime::default(),
            has_prn: 0,
            has_time: Gtime::default(),
            l6frame: [0; 250],
            mcssr: Mcssr::default(),
            ssr: vec![Ssr::default(); MAXSAT],
            rtcm: mrtk_rtcm::rtcm::Rtcm::default(),
            obs_copied: false,
            rtcm_ephsat: 0,
            rtcm_ephset: 0,
            ephset: 0,
        }
    }
}

/// fidelity: qgc_known — known group/number pairs
fn qgc_known(grp: u8, num: u8) -> bool {
    match grp {
        0x0A => num == 0xB2 || num == 0xB6 || num == 0xE6,
        0x08 => matches!(num, 0x01 | 0x11 | 0x21 | 0x31 | 0x41 | 0x51 | 0x52),
        0x09 => num == 0x01 || num == 0x11,
        _ => false,
    }
}

/// fidelity: qgc_len_ok — payload length check
fn qgc_len_ok(id: u16, len: usize) -> bool {
    match id {
        ID_RAW_PPPB2B => len == LEN_RAW_PPPB2B,
        ID_RAW_QZSSL6 => len == LEN_RAW_QZSSL6,
        ID_NAV_TIME => len == LEN_NAV_TIME,
        ID_RAW_HASE6 => {
            len > RAW_WRAP_LEN && (len - RAW_WRAP_LEN) % HAS_PAGE_LEN == 0 && len <= QGC_MAX_PAYLOAD
        }
        _ => len <= QGC_MAX_PAYLOAD,
    }
}

/// fidelity: qgc_frame_len — header check; -1 protocol error, 0 need more
pub fn qgc_frame_len(buff: &[u8], nbyte: usize) -> i32 {
    if nbyte >= 1 && buff[0] != QGC_SYNC1 {
        return -1;
    }
    if nbyte >= 2 && buff[1] != QGC_SYNC2 {
        return -1;
    }
    if nbyte >= 3 && buff[2] != 0x08 && buff[2] != 0x09 && buff[2] != 0x0A {
        return -1;
    }
    if nbyte >= 4 && !qgc_known(buff[2], buff[3]) {
        return -1;
    }
    if nbyte < QGC_HDR_LEN {
        return 0;
    }
    let len = u2(&buff[4..]) as usize;
    if !qgc_len_ok(qgc_id(buff[2], buff[3]), len) {
        return -1;
    }
    (QGC_HDR_LEN + len + 2) as i32
}

/// fidelity: qgc_frame_ok — Fletcher-8 checksum
pub fn qgc_frame_ok(frame: &[u8], len: usize) -> bool {
    let mut c1 = 0u8;
    let mut c2 = 0u8;
    for i in 2..len - 2 {
        c1 = c1.wrapping_add(frame[i]);
        c2 = c2.wrapping_add(c1);
    }
    c1 == frame[len - 2] && c2 == frame[len - 1]
}

/// fidelity: qgc_navtime — payload status byte 0x02 = synchronized
pub fn qgc_navtime(payload: &[u8]) -> bool {
    payload[1] == 0x02
}

/// fidelity: qgc_has_msg — staged HAS message access
pub fn qgc_has_msg(inp: &QgcInput) -> Option<&[u8]> {
    if inp.q.has_nbyte == 0 {
        return None;
    }
    Some(&inp.q.has_msg[..inp.q.has_nbyte])
}

/// fidelity: qgc_tag — frame time valid only with a 1 Hz-or-faster NAV-TIME
/// stream; a PRN is tagged once per NAV-TIME interval
fn qgc_tag(q: &mut QgcState, prn: i32, is_l6d: bool) -> f64 {
    let bit = 1u32 << (prn & 31);
    let repeated = (q.l6seen[is_l6d as usize] & bit) != 0;
    q.l6seen[is_l6d as usize] |= bit;
    if !q.time_ok || q.dt_nav <= 0.0 || q.dt_nav > 1.001 || repeated {
        return 0.0;
    }
    let (tow, week) = crate::l6time::time2gpst(q.time);
    week as f64 * 604800.0 + tow
}

fn decode_navtime(inp: &mut QgcInput, p: &[u8]) -> i32 {
    if !qgc_navtime(p) {
        inp.q.time_ok = false;
        return 0;
    }
    let week = u2(&p[10..]) as i32;
    let tow = u4(&p[12..]) as f64 * 1e-3;
    let time = Gtime::gpst(week, tow);
    inp.q.dt_nav = if inp.q.time_ok {
        time.timediff(&inp.q.time)
    } else {
        0.0
    };
    inp.q.l6seen[0] = 0;
    inp.q.l6seen[1] = 0;
    inp.time = time;
    inp.q.time = time;
    inp.q.time_ok = true;
    inp.rtcm.time = time; /* week of the RTCM3 MSM time of week */
    0
}

fn decode_qzssl6(inp: &mut QgcInput, p: &[u8]) -> i32 {
    let prn = p[5] as i32;
    let rs = p[6] & 3;
    let is_l6d = (p[6] >> 7) & 1 != 0;
    if rs != 1 && rs != 2 {
        return -1;
    }
    inp.l6frame
        .copy_from_slice(&p[RAW_WRAP_LEN..RAW_WRAP_LEN + 250]);
    inp.l6tag = qgc_tag(&mut inp.q, prn, is_l6d);
    inp.mcssr.ftag = inp.l6tag;
    let frame = inp.l6frame;
    let mut mc = std::mem::take(&mut inp.mcssr);
    let mut ssr_store = std::mem::take(&mut inp.ssr);
    let mut l6e =
        |fr: &[u8]| -> i32 { crate::mcssr::decode_qzss_l6emsg(&mut mc, fr, &mut ssr_store) };
    let ret = crate::l6route::decode_qzss_l6frame(&frame, is_l6d, inp.l6tag, Some(&mut l6e));
    inp.mcssr = mc;
    inp.ssr = ssr_store;
    if ret == 10 || ret == 16 {
        inp.ephsat = satno(SYS_QZS, if prn < 193 { 193 - 1 + prn } else { prn });
    }
    ret
}

fn decode_pppb2b(inp: &mut QgcInput, p: &[u8]) -> i32 {
    let prn = p[5] as i32;
    if !inp.q.time_ok || satno(SYS_CMP, prn) == 0 {
        return 0;
    }
    if p[6] & 0x20 != 0 {
        return 0; /* service abnormal */
    }
    inp.b2b_msg[..60].copy_from_slice(&p[RAW_WRAP_LEN..RAW_WRAP_LEN + 60]);
    inp.b2b_msg[60] = p[RAW_WRAP_LEN + 60] & 0xFC; /* 486 bits */
    inp.b2b_prn = prn;
    inp.b2b_time = inp.q.time;
    14
}

fn decode_hase6(inp: &mut QgcInput, p: &[u8], payload_len: usize) -> i32 {
    let prn = p[4] as i32;
    let mt = p[6];
    let pages = p[8] as usize;
    let nbyte = payload_len - RAW_WRAP_LEN;
    inp.q.has_nbyte = 0;
    if !inp.q.time_ok || mt != 1 || pages * HAS_PAGE_LEN != nbyte {
        return 0;
    }
    inp.q.has_msg[..nbyte].copy_from_slice(&p[RAW_WRAP_LEN..RAW_WRAP_LEN + nbyte]);
    inp.q.has_nbyte = nbyte;
    inp.has_prn = prn;
    inp.has_time = inp.q.time;
    18
}

/// fidelity: decode_qgc — checksum gate + dispatch
pub fn decode_qgc(inp: &mut QgcInput) -> i32 {
    let id = qgc_id(inp.buff[2], inp.buff[3]);
    if !qgc_frame_ok(&inp.buff, inp.len) {
        return -1;
    }
    let payload_len = inp.len - QGC_HDR_LEN - 2;
    let p: Vec<u8> = inp.buff[QGC_HDR_LEN..QGC_HDR_LEN + payload_len].to_vec();
    match id {
        ID_NAV_TIME => decode_navtime(inp, &p),
        ID_RAW_QZSSL6 => decode_qzssl6(inp, &p),
        ID_RAW_PPPB2B => decode_pppb2b(inp, &p),
        ID_RAW_HASE6 => decode_hase6(inp, &p, payload_len),
        _ => 0,
    }
}

/// fidelity: rtcm_to_raw — RTCM3 results handed to the raw caller; ephemeris
/// and station copies are indexed exactly as upstream (raw mirrors rtcm here)
fn rtcm_to_raw(inp: &mut QgcInput, ret: i32) -> i32 {
    match ret {
        1 => {
            /* fidelity: obs/time copy — the rtcm obs store is the single store
            in this port, so copying is identity; time mirrors upstream */
            inp.time = inp.rtcm.time;
            1
        }
        2 => {
            inp.ephsat = inp.rtcm.ephsat;
            inp.ephset = inp.rtcm.ephset;
            2
        }
        5 => 5,
        -1 => -1,
        _ => 0,
    }
}

/// fidelity: input_qgc — demux of QGC frames and the embedded RTCM3 stream;
/// a byte failing the QGC header check is reprocessed as a potential sync
pub fn input_qgc(inp: &mut QgcInput, data: u8) -> i32 {
    if inp.nbyte > 0 {
        inp.buff[inp.nbyte] = data;
        inp.nbyte += 1;
        let len = qgc_frame_len(&inp.buff, inp.nbyte);
        if len < 0 {
            inp.nbyte = 0;
            if data == QGC_SYNC1 || data == RTCM3_PREAMBLE {
                return input_qgc(inp, data);
            }
            return 0;
        }
        if len == 0 || inp.nbyte < len as usize {
            return 0;
        }
        inp.len = len as usize;
        inp.nbyte = 0;
        return decode_qgc(inp);
    }
    if inp.rtcm.nbyte > 0 {
        if inp.rtcm.nbyte > 1 || (data & 0xFC) == 0 {
            let ret = mrtk_rtcm::rtcm::input_rtcm3(&mut inp.rtcm, data);
            return rtcm_to_raw(inp, ret);
        }
        inp.rtcm.nbyte = 0; /* 0xD3 not followed by the 6 reserved zero bits */
    }
    if data == QGC_SYNC1 {
        inp.buff[0] = data;
        inp.nbyte = 1;
    } else if data == RTCM3_PREAMBLE {
        mrtk_rtcm::rtcm::input_rtcm3(&mut inp.rtcm, data);
    }
    0
}
