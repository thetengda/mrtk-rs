//! fidelity: mrtk_rcv_ublox.c — UBX stream lane (minimal: frame sync, checksum,
//! RXM-RAW legacy observations and RXM-QZSSL6 decode + L6 routing).
//! RXM-RAWX/SFRB/TRK lanes remain explicit coverage gaps.

use crate::mcssr::{Mcssr, Ssr, MAXSAT};
use crate::sbf::Raw;
use mrtk_rtcm::msm::{satno_of, CLIGHT, CODE_L1C, NEXOBS, NFREQ, SNR_UNIT, SYS_GPS, SYS_SBS};

pub const UBXSYNC1: u8 = 0xB5;
pub const UBXSYNC2: u8 = 0x62;
pub const ID_RXMRAW: u16 = 0x0210;
pub const ID_RXMQZSSL6: u16 = 0x0273;
pub const MAXRAWLEN: usize = 16384;
const FREQ1: f64 = 1.57542e9;

pub struct UbxInput {
    pub nbyte: usize,
    pub len: usize,
    pub buff: Vec<u8>,
    /// fidelity: raw->l6tag — receiver time tag of the last L6 frame
    pub l6tag: f64,
    /// fidelity: rtcm->buff — last routed 250-byte L6 frame
    pub l6frame: [u8; 250],
    pub mcssr: Mcssr,
    pub ssr: Vec<Ssr>,
    pub opt: String,
    /// fidelity: raw_t observation/navigation lane state shared with upstream input_ubx
    pub raw: Raw,
}

impl Default for UbxInput {
    fn default() -> Self {
        UbxInput {
            nbyte: 0,
            len: 0,
            buff: vec![0u8; MAXRAWLEN],
            l6tag: 0.0,
            l6frame: [0; 250],
            mcssr: Mcssr::default(),
            ssr: vec![Ssr::default(); MAXSAT],
            opt: String::new(),
            raw: Raw::default(),
        }
    }
}

fn sync_ubx(buff: &mut [u8], data: u8) -> bool {
    buff[0] = buff[1];
    buff[1] = data;
    buff[0] == UBXSYNC1 && buff[1] == UBXSYNC2
}

/// fidelity: checksum — Fletcher-8 over bytes 2..len-2
pub fn checksum(buff: &[u8], len: usize) -> bool {
    let mut cka = 0u8;
    let mut ckb = 0u8;
    for i in 2..len - 2 {
        cka = cka.wrapping_add(buff[i]);
        ckb = ckb.wrapping_add(cka);
    }
    cka == buff[len - 2] && ckb == buff[len - 1]
}

fn u1(p: &[u8]) -> u8 {
    p[0]
}
fn i1(p: &[u8]) -> i8 {
    p[0] as i8
}
fn u2l(p: &[u8]) -> u16 {
    u16::from_le_bytes([p[0], p[1]])
}
fn u4l(p: &[u8]) -> u32 {
    u32::from_le_bytes(p[..4].try_into().unwrap())
}
fn r4l(p: &[u8]) -> f32 {
    f32::from_le_bytes(p[..4].try_into().unwrap())
}
fn r8l(p: &[u8]) -> f64 {
    f64::from_le_bytes(p[..8].try_into().unwrap())
}

fn parse_f64_option(opt: &str, key: &str) -> f64 {
    opt.find(key)
        .and_then(|p| opt[p + key.len()..].split_whitespace().next()?.parse().ok())
        .unwrap_or(0.0)
}

/// fidelity: decode_rxmraw — legacy GPS/SBAS raw measurement block (id 0210)
pub fn decode_rxmraw(inp: &mut UbxInput) -> i32 {
    if inp.len < 12 {
        return -1;
    }
    let base = 6usize;
    let nsat = u1(&inp.buff[base + 6..]) as usize;
    if inp.len < 12 + 24 * nsat {
        return -1;
    }
    let tow = u4l(&inp.buff[base..]) as f64;
    let week = u2l(&inp.buff[base + 4..]) as i32;
    let mut time = mrtk_core::time::Gtime::gpst(week, tow * 0.001);
    if week == 0 {
        return 0;
    }
    let tadj = parse_f64_option(&inp.opt, "-TADJ=");
    let mut toff = 0.0;
    if tadj > 0.0 {
        let tn = time.tow() / tadj;
        toff = (tn - (tn + 0.5).floor()) * tadj;
        time = time.timeadd(-toff);
    }
    let tt = time.timediff(&inp.raw.time);
    let invcp = inp.opt.contains("-INVCP");
    let mut n = 0usize;
    for i in 0..nsat {
        if n >= inp.raw.obs.data.len() {
            break;
        }
        let p = base + 8 + i * 24;
        let mut l = r8l(&inp.buff[p..]) - toff * FREQ1;
        let pr = r8l(&inp.buff[p + 8..]) - toff * CLIGHT;
        let d = r4l(&inp.buff[p + 16..]) as f64;
        let prn = u1(&inp.buff[p + 20..]) as i32;
        let snr = (i1(&inp.buff[p + 22..]) as f64 / SNR_UNIT + 0.5) as u16;
        let lli = u1(&inp.buff[p + 23..]);
        if invcp {
            l = -l;
        }
        let sys = if prn >= 120 { SYS_SBS } else { SYS_GPS };
        let sat = satno_of(sys, prn);
        if sat == 0 {
            continue;
        }
        let si = (sat - 1) as usize;
        if lli & 1 != 0 || tt < 1.0 || 10.0 < tt {
            inp.raw.lockt[si][0] = 0.0;
        } else {
            inp.raw.lockt[si][0] += tt;
        }
        let e = &mut inp.raw.obs.data[n];
        e.time = time;
        e.sat = sat;
        e.rcv = 0;
        e.l[0] = l;
        e.p[0] = pr;
        e.d[0] = d;
        e.snr[0] = snr;
        e.lli[0] = lli;
        e.code[0] = CODE_L1C;
        for j in 1..NFREQ + NEXOBS {
            e.l[j] = 0.0;
            e.p[j] = 0.0;
            e.d[j] = 0.0;
            e.snr[j] = 0;
            e.lli[j] = 0;
            e.code[j] = 0;
        }
        n += 1;
    }
    inp.raw.time = time;
    inp.raw.obs.n = n;
    1
}

/// fidelity: decode_rxmqzssl6 — err-free frames only (stat==1), routed by the
/// L6 header service rather than the L6D/L6E message bit
pub fn decode_rxmqzssl6(inp: &mut UbxInput) -> i32 {
    if inp.len < 272 {
        return -1;
    }
    let p = 6usize;
    let msg = (u16::from_le_bytes([inp.buff[p + 10], inp.buff[p + 11]]) >> 10) & 1;
    let time = u32::from_le_bytes([
        inp.buff[p + 4],
        inp.buff[p + 5],
        inp.buff[p + 6],
        inp.buff[p + 7],
    ]) as f64
        * 1e-3;
    let stat = (u16::from_le_bytes([inp.buff[p + 10], inp.buff[p + 11]]) >> 12) & 3;
    let mut ret = 0;
    if stat == 1 {
        inp.l6frame.copy_from_slice(&inp.buff[p + 14..p + 14 + 250]);
        inp.l6tag = time;
        inp.mcssr.ftag = time;
        let frame = inp.l6frame;
        let mut mc = std::mem::take(&mut inp.mcssr);
        let mut ssr_store = std::mem::take(&mut inp.ssr);
        let mut l6e =
            |fr: &[u8]| -> i32 { crate::mcssr::decode_qzss_l6emsg(&mut mc, fr, &mut ssr_store) };
        ret = crate::l6route::decode_qzss_l6frame(&frame, msg == 0, inp.l6tag, Some(&mut l6e));
        inp.mcssr = mc;
        inp.ssr = ssr_store;
    }
    ret
}

/// fidelity: decode_ubx — checksum gate; only RXM-QZSSL6 is decoded in this lane
fn decode_ubx(inp: &mut UbxInput) -> i32 {
    let type_ = ((inp.buff[2] as u16) << 8) + inp.buff[3] as u16;
    if !checksum(&inp.buff, inp.len) {
        return -1;
    }
    match type_ {
        ID_RXMRAW => decode_rxmraw(inp),
        ID_RXMQZSSL6 => decode_rxmqzssl6(inp),
        _ => 0,
    }
}

/// fidelity: input_ubx — byte-fed frame sync + length + dispatch
pub fn input_ubx(inp: &mut UbxInput, data: u8) -> i32 {
    if inp.nbyte == 0 {
        if !sync_ubx(&mut inp.buff, data) {
            return 0;
        }
        inp.nbyte = 2;
        return 0;
    }
    inp.buff[inp.nbyte] = data;
    inp.nbyte += 1;
    if inp.nbyte == 6 {
        inp.len = u16::from_le_bytes([inp.buff[4], inp.buff[5]]) as usize + 8;
        if inp.len > MAXRAWLEN {
            inp.nbyte = 0;
            return -1;
        }
    }
    if inp.nbyte < 6 || inp.nbyte < inp.len {
        return 0;
    }
    inp.nbyte = 0;
    decode_ubx(inp)
}
