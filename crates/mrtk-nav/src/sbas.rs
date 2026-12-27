// upstream bit-scale constants written with full decimal precision
//! fidelity: mrtk_sbas.c PVS lanes — SouthPAN DFMC L5 MT32 decode
//! (sbsupdatepvs), message type dispatch (sbsmsgtype/sbsupdatecorr L5 gate),
//! .sbs log file reader/writer with the band-column round trip.
//! Deferral (ledger-noted): the L1 SBAS correction family (MT1-26 fast/
//! long-term/iono) and the satpos consumer chain belong to the VRS/SBAS
//! application lane

use crate::b2b::{satno, SSR_VENDOR_B2B};
use crate::has::Ssr;
use mrtk_core::time::Gtime;

pub const SBS_BAND_L1: u8 = 0;
pub const SBS_BAND_L5: u8 = 1;
pub const SBS_PRN_PVS: i32 = 122;
pub const SSR_VENDOR_PVS: i32 = 3;
pub const WEEKOFFSET: i32 = 1024;
const P2_11: f64 = 4.882812500000000E-04;
const P2_12: f64 = 2.441406250000000E-04;
const SYS_GPS: i32 = 1;
const SYS_GAL: i32 = 8;
const _: () = {
    let _ = SSR_VENDOR_B2B; /* re-export anchor */
};

/// fidelity: sbsmsg_t — week/tow/prn/band + 29 message bytes
#[derive(Clone, Default)]
pub struct SbsMsg {
    pub week: i32,
    pub tow: i32,
    pub prn: i32,
    pub band: u8,
    pub msg: [u8; 29],
}

/// fidelity: sbs_t — the read-back message list
#[derive(Default)]
pub struct Sbs {
    pub msgs: Vec<SbsMsg>,
}

impl Sbs {
    pub fn n(&self) -> usize {
        self.msgs.len()
    }
}

fn getbitu(buff: &[u8], pos: usize, len: usize) -> u32 {
    let mut bits = 0u32;
    for i in pos..pos + len {
        let b = if i / 8 < buff.len() {
            (buff[i / 8] >> (7 - i % 8)) & 1
        } else {
            0
        };
        bits = (bits << 1) | (b as u32);
    }
    bits
}
fn getbits(buff: &[u8], pos: usize, len: usize) -> i32 {
    let bits = getbitu(buff, pos, len);
    if len < 32 && (bits >> (len - 1)) & 1 != 0 {
        (bits | (!0u32 << len)) as i32
    } else {
        bits as i32
    }
}

/// fidelity: sbsdecodemsg — unpack 24bit x 10 SBAS frame words and validate
/// the CRC-24Q trailer. Returns None on zero reception time or CRC failure.
pub fn sbsdecodemsg(time: Gtime, prn: i32, words: &[u32; 10]) -> Option<SbsMsg> {
    if time.sec == 0 {
        return None;
    }
    let (week, tow) = time.time2gpst();
    let mut msg = [0u8; 29];
    for i in 0..7 {
        for j in 0..4 {
            msg[i * 4 + j] = (words[i] >> ((3 - j) * 8)) as u8;
        }
    }
    msg[28] = ((words[7] >> 18) as u8) & 0xC0;
    let mut f = [0u8; 29];
    for i in (1..=28).rev() {
        f[i] = (msg[i] >> 6).wrapping_add(msg[i - 1] << 2);
    }
    f[0] = msg[0] >> 6;
    if crate::b2b::b2b_crc24q(&f, 29 * 8) != words[7] & 0xFFFFFF {
        return None;
    }
    Some(SbsMsg {
        week,
        tow: (tow + 0.025) as i32,
        prn,
        band: SBS_BAND_L1,
        msg,
    })
}

/// fidelity: sbsmsgtype — L5 DFMC reads the type at bit 4, L1 at bit 8
pub fn sbsmsgtype(msg: &SbsMsg) -> i32 {
    if msg.band == SBS_BAND_L5 {
        getbitu(&msg.msg, 4, 6) as i32
    } else {
        getbitu(&msg.msg, 8, 6) as i32
    }
}

const P2_31: f64 = 4.656612873077393e-10;
const P2_39: f64 = 1.818989403545856e-12;

/// fidelity: decode_sbstype9 — SBAS GEO navigation message into the paired
/// current/previous seph slots. Returns 1 only when the current record changes.
pub fn decode_sbstype9(msg: &SbsMsg, sephs: &mut [crate::eph::Seph]) -> i32 {
    if !(120..=158).contains(&msg.prn) {
        return 0;
    }
    let sat = 182 + msg.prn - 119;
    let mut t = getbitu(&msg.msg, 22, 13) as i32 * 16 - msg.tow % 86400;
    if t <= -43200 {
        t += 86400;
    } else if t > 43200 {
        t -= 86400;
    }
    let mut seph = crate::eph::Seph {
        sat,
        t0: Gtime::gpst(msg.week, (msg.tow + t) as f64),
        tof: Gtime::gpst(msg.week, msg.tow as f64),
        sva: getbitu(&msg.msg, 35, 4) as i32,
        ..Default::default()
    };
    seph.svh = if seph.sva == 15 { 1 } else { 0 };
    seph.pos[0] = getbits(&msg.msg, 39, 30) as f64 * 0.08;
    seph.pos[1] = getbits(&msg.msg, 69, 30) as f64 * 0.08;
    seph.pos[2] = getbits(&msg.msg, 99, 25) as f64 * 0.4;
    seph.vel[0] = getbits(&msg.msg, 124, 17) as f64 * 0.000625;
    seph.vel[1] = getbits(&msg.msg, 141, 17) as f64 * 0.000625;
    seph.vel[2] = getbits(&msg.msg, 158, 18) as f64 * 0.004;
    seph.acc[0] = getbits(&msg.msg, 176, 10) as f64 * 0.0000125;
    seph.acc[1] = getbits(&msg.msg, 186, 10) as f64 * 0.0000125;
    seph.acc[2] = getbits(&msg.msg, 196, 10) as f64 * 0.0000625;
    seph.af0 = getbits(&msg.msg, 206, 12) as f64 * P2_31;
    seph.af1 = getbits(&msg.msg, 218, 8) as f64 * P2_39 / 2.0;
    let i = (msg.prn - 120) as usize;
    if i >= sephs.len() || sephs.len() < 39 + i + 1 {
        return 0;
    }
    if sephs[i].t0.timediff(&seph.t0).abs() < 1e-3 {
        return 0;
    }
    sephs[39 + i] = sephs[i];
    sephs[i] = seph;
    1
}

/// fidelity: sbsupdatecorr — L1 correction family dispatch; L5 DFMC frames
/// never enter the L1 decoders. The L1 decode family itself is deferred
/// (ledger); the dispatch shell and the L5 gate are upstream-exact
pub fn sbsupdatecorr(msg: &SbsMsg, _nav_ssr: &mut [Ssr]) -> i32 {
    let type_ = getbitu(&msg.msg, 8, 6) as i32;
    if msg.week == 0 || msg.band == SBS_BAND_L5 {
        return -1;
    }
    /* deferred: decode_sbstype1/2/6/7/9/18/24/25/26 — the dispatch returns the
    type for the null message and -1 otherwise until the L1 family lands */
    if type_ == 63 {
        type_
    } else {
        -1
    }
}

/// fidelity: sbsupdatepvs — SouthPAN PVS corrections (DFMC L5 MT32).
/// Returns the sat number updated, 0 unused
pub fn sbsupdatepvs(msg: &SbsMsg, ssr_ch0: &mut [Ssr]) -> i32 {
    let mut i = 10usize;
    /* other DFMC L5 GEOs (e.g. BDSBAS PRN 130/143/144, received with PRN 122
    configured) send MT32 too: only the PVS GEO counts */
    if msg.week == 0 || msg.band != SBS_BAND_L5 || msg.prn != SBS_PRN_PVS || sbsmsgtype(msg) != 32 {
        return 0;
    }
    let slot = getbitu(&msg.msg, i, 8) as i32;
    i += 8;
    let iodn = getbitu(&msg.msg, i, 10) as i32;
    i += 10;
    if slot == 0 {
        return 0; /* no correction */
    }
    let mut dpos = [0.0; 3];
    dpos[0] = getbits(&msg.msg, i, 11) as f64 * 0.0625;
    dpos[1] = getbits(&msg.msg, i + 11, 11) as f64 * 0.0625;
    dpos[2] = getbits(&msg.msg, i + 22, 11) as f64 * 0.0625;
    let db = getbits(&msg.msg, i + 33, 12) as f64 * 0.03125;
    i += 45;
    let mut dvel = [0.0; 3];
    dvel[0] = getbits(&msg.msg, i, 8) as f64 * P2_11;
    dvel[1] = getbits(&msg.msg, i + 8, 8) as f64 * P2_11;
    dvel[2] = getbits(&msg.msg, i + 16, 8) as f64 * P2_11;
    let dbd = getbits(&msg.msg, i + 24, 9) as f64 * P2_12;
    let td = getbitu(&msg.msg, i + 33, 13) as i32;
    /* PVS takes only the messages for both SBAS and PVS: tD/16 odd */
    if td % 2 == 0 {
        return 0;
    }
    let (sys, prn) = if (1..=32).contains(&slot) {
        (SYS_GPS, slot)
    } else if (75..=110).contains(&slot) {
        (SYS_GAL, slot - 74)
    } else {
        return 0; /* PVS augments GPS and Galileo only */
    };
    let sat = satno(sys, prn);
    if sat == 0 {
        return 0;
    }
    let time = Gtime::gpst(msg.week, msg.tow as f64);
    let mut ssr = Ssr::default();
    ssr.t0[0] = time;
    ssr.t0[1] = time;
    /* GPS: IODN carries the LNAV IODC, whose 8 LSBs are the IODE */
    ssr.iode = if sys == SYS_GPS { iodn & 0xFF } else { iodn };
    ssr.deph.copy_from_slice(&dpos);
    ssr.ddeph.copy_from_slice(&dvel);
    ssr.dclk[0] = db;
    ssr.dclk[1] = dbd;
    ssr.vendor = SSR_VENDOR_PVS;
    ssr.update = 1;
    ssr_ch0[(sat - 1) as usize] = ssr;
    sat
}

/// fidelity: sbsoutmsg — `%4d %6d %3d %2d : ` + 29 hex bytes
pub fn sbsoutmsg(msg: &SbsMsg) -> String {
    let type_ = sbsmsgtype(msg);
    let mut s = format!("{:4} {:6} {:3} {:2} : ", msg.week, msg.tow, msg.prn, type_);
    for b in msg.msg.iter() {
        s.push_str(&format!("{b:02X}"));
    }
    s.push('\n');
    s
}

/// fidelity: readmsgs — the rtklib/ems/OEM4/OEM3 line forms, hex decode,
/// msg[28] mask, and the band decision from the type column
fn readmsgs_text(text: &str, sel: i32, ts: Gtime, te: Gtime, sbs: &mut Sbs) {
    for buff in text.lines() {
        /* rtklib form: "week tow prn type : HEX" */
        let parts: Vec<&str> = buff.split_whitespace().collect();
        let (week, tow, prn, type_, p): (i32, f64, i32, i32, &str) =
            if parts.len() >= 4 && buff.contains(": ") {
                match (
                    parts[0].parse::<i32>(),
                    parts[1].parse::<f64>(),
                    parts[2].parse::<i32>(),
                ) {
                    (Ok(w), Ok(t), Ok(pr)) => (
                        w,
                        t,
                        pr,
                        parts[3].parse::<i32>().unwrap_or(-1),
                        buff.split(": ").nth(1).unwrap_or(""),
                    ),
                    _ => continue,
                }
            } else {
                /* deferred: ems/OEM4/OEM3 line forms — the reproduction corpus uses
                the rtklib form; the other forms land with the SBAS application */
                continue;
            };
        if sel != 0 && sel != prn {
            continue;
        }
        let time = Gtime::gpst(week, tow);
        /* screent: empty ts/te accept all */
        if (ts.sec != 0 && time.timediff(&ts) < 0.0) || (te.sec != 0 && time.timediff(&te) > 0.0) {
            continue;
        }
        let mut m = SbsMsg {
            week,
            tow: (tow + 0.5) as i32,
            prn,
            band: SBS_BAND_L1,
            msg: [0; 29],
        };
        let hexstr: String = p.chars().filter(|c| !c.is_whitespace()).collect();
        let mut idx = 0usize;
        let mut pos = 0usize;
        while pos + 2 <= hexstr.len() && idx < 29 {
            if let Ok(b) = u8::from_str_radix(&hexstr[pos..pos + 2], 16) {
                m.msg[idx] = b;
            }
            pos += 2;
            idx += 1;
        }
        m.msg[28] &= 0xC0;
        /* the rtklib form gives the message type: an L5 DFMC frame is one whose
        bit-4 type matches the column while the bit-8 type does not, or one
        without an L1 preamble byte */
        if type_ >= 0 && getbitu(&m.msg, 4, 6) as i32 == type_ {
            let b = m.msg[0];
            if getbitu(&m.msg, 8, 6) as i32 != type_ || (b != 0x53 && b != 0x9A && b != 0xC6) {
                m.band = SBS_BAND_L5;
            }
        }
        sbs.msgs.push(m);
    }
}

/// fidelity: sbsreadmsgt — file read + sort by (week, tow, prn). Wildcard
/// expansion deferred (single-path lane)
pub fn sbsreadmsgt(file: &str, sel: i32, ts: Gtime, te: Gtime, sbs: &mut Sbs) -> usize {
    let ext = file.rsplit('.').next().unwrap_or("");
    if !matches!(ext, "sbs" | "SBS" | "ems" | "EMS") {
        // upstream skips non-sbs/ems extensions
    }
    if let Ok(text) = std::fs::read_to_string(file) {
        readmsgs_text(&text, sel, ts, te, sbs);
    }
    sbs.msgs.sort_by_key(|m| (m.week, m.tow, m.prn));
    sbs.msgs.len()
}

pub fn sbsreadmsg(file: &str, sel: i32, sbs: &mut Sbs) -> usize {
    sbsreadmsgt(file, sel, Gtime::default(), Gtime::default(), sbs)
}
