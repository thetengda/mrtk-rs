//! fidelity: mrtk_rcv_ss2.c — Superstar II receiver protocol

use crate::sbf::Raw;
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_rtcm::msm::SYS_GPS;
pub const SYS_SBS: i32 = 2;

pub const SS2SOH: u8 = 0x01;
pub const MAXRAWLEN: usize = 16384;
const CLIGHT: f64 = 299792458.0;
const FREQ1: f64 = 1.57542e9;
const SNR_UNIT: f64 = 0.001;
const NFREQ: usize = 5;

fn u1(p: &[u8]) -> u32 {
    p[0] as u32
}
fn u2(p: &[u8]) -> u16 {
    u16::from_le_bytes([p[0], p[1]])
}
fn u4(p: &[u8]) -> u32 {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
}
fn r8(p: &[u8]) -> f64 {
    f64::from_le_bytes(p[..8].try_into().unwrap())
}

/// fidelity: chksum — byte-sum high byte last, low byte second-to-last
fn chksum(buff: &[u8], len: usize) -> bool {
    let mut sum: u16 = 0;
    for b in buff.iter().take(len - 2) {
        sum = sum.wrapping_add(*b as u16);
    }
    (sum >> 8) as u8 == buff[len - 1] && (sum & 0xFF) as u8 == buff[len - 2]
}

/// fidelity: adjweek — tow±half-week against the current time
fn adjweek(raw: &mut Raw, sec: f64) -> bool {
    if raw.time.sec == 0 {
        return false;
    }
    let (mut week, tow) = {
        let (w, t) = time2gpst2(raw.time);
        (w, t)
    };
    let mut sec = sec;
    if sec < tow - 302400.0 {
        sec += 604800.0;
    } else if sec > tow + 302400.0 {
        sec -= 604800.0;
    }
    let _ = &mut week;
    raw.time = Gtime::gpst(week, sec);
    true
}

fn time2gpst2(t: Gtime) -> (i32, f64) {
    t.time2gpst()
}

/// fidelity: utc2gpst — core leap-second table lane.
fn utc2gpst_t(t: Gtime) -> Gtime {
    t.utc2gpst()
}

fn satno_ss2(sys: i32, prn: i32) -> i32 {
    /* canonical bands — GPS 1-32, SBS 183-221 for prn 120-158 */
    if sys == SYS_GPS && (1..=32).contains(&prn) {
        prn
    } else if sys == SYS_SBS && (120..=158).contains(&prn) {
        prn - 120 + 183
    } else {
        0
    }
}

/// fidelity: decode_ss2llh — id#20
fn decode_ss2llh(raw: &mut Raw) -> i32 {
    if raw.len != 77 {
        return -1;
    }
    let p = 4usize;
    let b = &raw.buff[p..];
    let ep = [
        u2(&b[12..]) as f64,
        u1(&b[11..]) as f64,
        u1(&b[10..]) as f64,
        u1(&b[0..]) as f64,
        u1(&b[1..]) as f64,
        r8(&b[2..]),
    ];
    raw.time = utc2gpst_t(epoch2time(&ep));
    0
}

/// fidelity: decode_ss2ecef — id#21
fn decode_ss2ecef(raw: &mut Raw) -> i32 {
    if raw.len != 85 {
        return -1;
    }
    let b = &raw.buff[4..];
    raw.time = Gtime::gpst(u2(&b[8..]) as i32, r8(&b[0..]));
    0
}

/// fidelity: decode_ss2meas — id#23 measurement block
fn decode_ss2meas(raw: &mut Raw) -> i32 {
    let freqif = 1.405396825e6;
    let tslew = 1.75e-7;
    let p0 = 4usize;
    let nobs = raw.buff[p0 + 2] as usize;
    if 17 + nobs * 11 != raw.len {
        return -1;
    }
    let tow = (r8(&raw.buff[p0 + 3..]) * 1000.0 + 0.5).floor() / 1000.0;
    if !adjweek(raw, tow) {
        return -1;
    }
    let slew = (raw.buff[p0] as i8) as f64 * tslew;
    raw.icpc += 4.5803 - freqif * slew - FREQ1 * (slew - 1e-6);
    let mut n = 0usize;
    for i in 0..nobs {
        let p = p0 + 11 + i * 11;
        if p + 11 > raw.buff.len() {
            break;
        }
        let b = raw.buff[p..].to_vec();
        let prn = ((b[0] & 0x1F) + 1) as i32;
        let sys = if b[0] & 0x20 != 0 { SYS_SBS } else { SYS_GPS };
        let sat = satno_ss2(sys, prn);
        if sat == 0 {
            continue;
        }
        let code = (tow - tow.floor()) - u4(&b[2..]) as f64 / 2095104000.0;
        let mut icp = (u4(&b[6..]) >> 2) as f64 / 1024.0 + raw.off[(sat - 1) as usize];
        if (icp - raw.icpp[(sat - 1) as usize]).abs() > 524288.0 {
            let d = if icp > raw.icpp[(sat - 1) as usize] {
                -1048576.0
            } else {
                1048576.0
            };
            raw.off[(sat - 1) as usize] += d;
            icp += d;
        }
        raw.icpp[(sat - 1) as usize] = icp;
        let sc = b[10];
        let lli = sc as i32 - (raw.lockt[(sat - 1) as usize][0] as u8) as i32 > 0;
        raw.lockt[(sat - 1) as usize][0] = sc as f64;
        if n < raw.obs.data.len() {
            let e = &mut raw.obs.data[n];
            e.time = raw.time;
            e.sat = sat;
            e.p[0] = CLIGHT * (code + if code < 0.0 { 1.0 } else { 0.0 });
            e.l[0] = icp + raw.icpc;
            e.d[0] = 0.0;
            e.snr[0] = (b[1] as f64 * 0.25 / SNR_UNIT + 0.5) as u16;
            e.lli[0] = (lli as u8) | if b[6] & 1 != 0 { 2 } else { 0 };
            e.code[0] = 1; /* CODE_L1C */
            for j in 1..NFREQ {
                e.l[j] = 0.0;
                e.p[j] = 0.0;
                e.d[j] = 0.0;
                e.snr[j] = 0;
                e.lli[j] = 0;
                e.code[j] = 0;
            }
            n += 1;
        }
    }
    raw.obs.n = n;
    1
}

/// fidelity: decode_ss2sbas — id#67
fn decode_ss2sbas(raw: &mut Raw) -> i32 {
    if raw.len != 54 {
        return -1;
    }
    let b = raw.buff[4..].to_vec();
    let prn = u4(&b[12..]) as i32;
    if !(120..=158).contains(&prn) {
        return 0;
    }
    raw.sbs_week = u4(&b[0..]) as i32;
    raw.sbs_tow = r8(&b[4..]) as i32;
    raw.sbs_prn = prn;
    raw.sbs_msg[..29].copy_from_slice(&b[16..45]);
    3
}

/// fidelity: decode_ss2 — checksum gate then dispatch
pub fn decode_ss2(raw: &mut Raw) -> i32 {
    let type_ = raw.buff[1];
    if raw.len < 6 || !chksum(&raw.buff, raw.len) {
        return -1;
    }
    match type_ {
        20 => decode_ss2llh(raw),
        21 => decode_ss2ecef(raw),
        23 => decode_ss2meas(raw),
        22 => decode_ss2eph(raw),
        67 => decode_ss2sbas(raw),
        _ => 0,
    }
}

/// fidelity: decode_ss2eph — id#22: repack 3 subframes with tow and decode
fn decode_ss2eph(raw: &mut Raw) -> i32 {
    if raw.len != 79 {
        return -1;
    }
    let p = 4usize;
    let prn = (u4(&raw.buff[p..]) & 0x1F) as i32 + 1;
    let sat = satno_ss2(SYS_GPS, prn);
    if sat == 0 {
        return -1;
    }
    if raw.time.sec == 0 {
        return -1;
    }
    let (_, tow0) = raw.time.time2gpst();
    let tow = (tow0 / 6.0) as u32;
    let mut buff = [0u8; 90];
    for i in 0..3 {
        buff[30 * i + 3] = (tow >> 9) as u8;
        buff[30 * i + 4] = (tow >> 1) as u8;
        buff[30 * i + 5] = (((tow & 1) << 7) + (((i + 1) as u32) << 2)) as u8;
        for j in 0..24 {
            buff[30 * i + 6 + j] = raw.buff[p + 1 + 24 * i + j];
        }
    }
    let eph = mrtk_nav::lnav::decode_frame_eph(&buff, |week| {
        mrtk_rtcm::ephdec::adjgpsweek(week, mrtk_rtcm::ephdec::timeget())
    });
    let mut eph = match eph {
        Some(e) => e,
        None => return -1,
    };
    if !raw.opt.contains("-EPHALL")
        && raw.nav_eph.len() >= sat as usize
        && eph.iode == raw.nav_eph[(sat - 1) as usize].iode
    {
        return 0;
    }
    eph.sat = sat;
    eph.ttr = raw.time;
    if raw.nav_eph.len() < sat as usize {
        raw.nav_eph
            .resize(sat as usize, mrtk_nav::eph::Eph::default());
    }
    raw.nav_eph[(sat - 1) as usize] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: sync_ss2 — SOH followed by complemented id bytes
fn sync_ss2(win: &mut [u8; 3], data: u8) -> bool {
    win[0] = win[1];
    win[1] = win[2];
    win[2] = data;
    win[0] == SS2SOH && (win[1] ^ win[2]) == 0xFF
}

/// fidelity: input_ss2f — frame-oriented file input with upstream's 4096-byte
/// sync scan limit and block reads. EOF or a short frame read returns -2.
pub fn input_ss2f<R: std::io::Read>(raw: &mut Raw, reader: &mut R) -> i32 {
    if raw.nbyte == 0 {
        let mut i = 0usize;
        loop {
            let mut data = [0u8; 1];
            if reader.read_exact(&mut data).is_err() {
                return -2;
            }
            let mut win = [raw.buff[0], raw.buff[1], raw.buff[2]];
            let hit = sync_ss2(&mut win, data[0]);
            raw.buff[..3].copy_from_slice(&win);
            if hit {
                break;
            }
            if i >= 4096 {
                return 0;
            }
            i += 1;
        }
    }
    if reader.read_exact(&mut raw.buff[3..4]).is_err() {
        return -2;
    }
    raw.nbyte = 4;
    raw.len = raw.buff[3] as usize + 6;
    if raw.len > MAXRAWLEN {
        raw.nbyte = 0;
        return -1;
    }
    if reader.read_exact(&mut raw.buff[4..raw.len]).is_err() {
        return -2;
    }
    raw.nbyte = 0;
    decode_ss2(raw)
}

/// fidelity: input_ss2 — byte-level frame machine
pub fn input_ss2(raw: &mut Raw, data: u8) -> i32 {
    if raw.nbyte == 0 {
        /* the sync window borrows the head of the frame buffer upstream;
        here a dedicated triple tracked in cres_win's spare bytes is wrong —
        use the first three buffer bytes exactly like upstream */
        let mut win = [raw.buff[0], raw.buff[1], raw.buff[2]];
        let hit = sync_ss2(&mut win, data);
        raw.buff[0] = win[0];
        raw.buff[1] = win[1];
        raw.buff[2] = win[2];
        if !hit {
            return 0;
        }
        raw.nbyte = 3;
        return 0;
    }
    if raw.nbyte < raw.buff.len() {
        raw.buff[raw.nbyte] = data;
    }
    raw.nbyte += 1;
    if raw.nbyte == 4 {
        raw.len = raw.buff[3] as usize + 6;
        if raw.len > MAXRAWLEN {
            raw.nbyte = 0;
            return -1;
        }
    }
    if raw.nbyte < 4 || raw.nbyte < raw.len {
        return 0;
    }
    raw.nbyte = 0;
    decode_ss2(raw)
}
