//! fidelity: mrtk_rcv_nvs.c — NVS byte-stuffed frame machine and upstream
//! message switch: xf5 measurements, xf7 GPS/GLONASS ephemeris, xe5 SBAS
//! subframe words, x4a ionosphere, and x4b UTC.

use crate::sbf::Raw;
use mrtk_core::time::Gtime;
use mrtk_io::sigplan::{DFRQ1_GLO, FREQ1, FREQ1_GLO};
use mrtk_rtcm::msm::{satno_of, CLIGHT, CODE_L1C, NEXOBS, NFREQ, SNR_UNIT};

const NVSSYNC: u8 = 0x10;
const NVSENDMSG: u8 = 0x03;
const MAXRAWLEN: usize = 16384;
const SYS_GPS: i32 = 1;
const SYS_GLO: i32 = 4;
const SYS_SBS: i32 = 2;

fn u1(b: &[u8], off: usize) -> u8 {
    b[off]
}
fn i1(b: &[u8], off: usize) -> i32 {
    b[off] as i8 as i32
}
fn u2(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}
fn i2(b: &[u8], off: usize) -> i32 {
    i16::from_le_bytes([b[off], b[off + 1]]) as i32
}
fn u4(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn i4(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn r4(b: &[u8], off: usize) -> f64 {
    f32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]]) as f64
}
fn r8(b: &[u8], off: usize) -> f64 {
    f64::from_le_bytes([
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

fn adjgpsweek(week: i32) -> i32 {
    mrtk_rtcm::ephdec::adjgpsweek(week, mrtk_rtcm::ephdec::timeget())
}

fn uraindex(value: f64) -> i32 {
    const URA_EPH: [f64; 15] = [
        2.4, 3.4, 4.85, 6.85, 9.65, 13.65, 24.0, 48.0, 96.0, 192.0, 384.0, 768.0, 1536.0, 3072.0,
        6144.0,
    ];
    for (i, v) in URA_EPH.iter().enumerate() {
        if *v >= value {
            return i as i32;
        }
    }
    15
}

/// fidelity: decode_xf5raw — NVS raw measurement block. Upstream's `-tadj`
/// gate searches lowercase but parses uppercase, so the advertised adjustment
/// is dead upstream; Rust mirrors that effective no-adjustment semantics.
fn decode_xf5raw(raw: &mut Raw) -> i32 {
    let mut p = 2usize;
    let dtow_utc = r8(&raw.buff, p);
    let week0 = u2(&raw.buff, p + 8) as i32;
    let gpsutc_timescale = r8(&raw.buff, p + 10);
    if week0 >= 4096 {
        return -1;
    }
    let week = adjgpsweek(week0);
    if (raw.len as i32 - 31) % 30 != 0 {
        return -1;
    }
    let nsat = (raw.len - 31) / 30;
    let dtow_gps = dtow_utc + gpsutc_timescale;
    let dtow_int = (10.0 * ((dtow_gps / 10.0) + 0.5).floor()) as i32;
    let dtow_frac = dtow_gps - dtow_int as f64;
    let time = Gtime::gpst(week, dtow_int as f64 * 0.001);
    let toff = 0.0;
    if raw.time.sec != 0 && (time.timediff(&raw.time)).abs() <= 1e-3 {
        return 0;
    }

    let mut n = 0usize;
    p += 27;
    for _ in 0..nsat {
        if n >= raw.obs.data.len() {
            break;
        }
        let sys = match u1(&raw.buff, p) {
            1 => SYS_GLO,
            2 => SYS_GPS,
            4 => SYS_SBS,
            _ => 0,
        };
        let mut prn = u1(&raw.buff, p + 1) as i32;
        if sys == SYS_SBS {
            prn += 120;
        }
        let sat = if sys == 0 { 0 } else { satno_of(sys, prn) };
        if sat == 0 {
            p += 30;
            continue;
        }
        let carr_no = i1(&raw.buff, p + 2);
        let l1 = r8(&raw.buff, p + 4);
        let p1 = r8(&raw.buff, p + 12);
        let d1 = r8(&raw.buff, p + 20);
        if !(-1e10..=1e10).contains(&l1)
            || !(-1e10..=1e10).contains(&p1)
            || !(-1e5..=1e5).contains(&d1)
        {
            p += 30;
            continue;
        }
        let d = &mut raw.obs.data[n];
        d.time = time;
        d.sat = sat;
        d.snr[0] = (i1(&raw.buff, p + 3) as f64 / SNR_UNIT + 0.5) as u16;
        d.l[0] = if sys == SYS_GLO {
            l1 - toff * (FREQ1_GLO + DFRQ1_GLO * carr_no as f64)
        } else {
            l1 - toff * FREQ1
        };
        d.p[0] = (p1 - dtow_frac) * CLIGHT * 0.001 - toff * CLIGHT;
        d.d[0] = d1 as f32 as f64;
        let flag = u1(&raw.buff, p + 28);
        d.lli[0] = if flag & 0x08 != 0 && raw.halfc[(sat - 1) as usize][0] & 0x08 == 0 {
            1
        } else {
            0
        };
        raw.halfc[(sat - 1) as usize][0] = flag;
        d.code[0] = CODE_L1C;
        for j in 1..NFREQ + NEXOBS {
            d.l[j] = 0.0;
            d.p[j] = 0.0;
            d.d[j] = 0.0;
            d.snr[j] = 0;
            d.lli[j] = 0;
            d.code[j] = 0;
        }
        n += 1;
        p += 30;
    }
    raw.time = time;
    raw.obs.n = n;
    1
}

fn decode_gpsephem(sat: i32, raw: &mut Raw) -> i32 {
    let mut eph = mrtk_nav::eph::Eph::default();
    let p = 2usize;
    eph.crs = r4(&raw.buff, p + 2);
    eph.deln = r4(&raw.buff, p + 6) * 1e3;
    eph.m0 = r8(&raw.buff, p + 10);
    eph.cuc = r4(&raw.buff, p + 18);
    eph.e = r8(&raw.buff, p + 22);
    eph.cus = r4(&raw.buff, p + 30);
    let sqrt_a = r8(&raw.buff, p + 34);
    eph.a = sqrt_a * sqrt_a;
    eph.toes = r8(&raw.buff, p + 42) * 1e-3;
    eph.cic = r4(&raw.buff, p + 50);
    eph.omg0 = r8(&raw.buff, p + 54);
    eph.cis = r4(&raw.buff, p + 62);
    eph.i0 = r8(&raw.buff, p + 66);
    eph.crc = r4(&raw.buff, p + 74);
    eph.omg = r8(&raw.buff, p + 78);
    eph.omgd = r8(&raw.buff, p + 86) * 1e3;
    eph.idot = r8(&raw.buff, p + 94) * 1e3;
    eph.tgd[0] = r4(&raw.buff, p + 102) * 1e-3;
    let toc = r8(&raw.buff, p + 106) * 1e-3;
    eph.f2 = r4(&raw.buff, p + 114) * 1e3;
    eph.f1 = r4(&raw.buff, p + 118);
    eph.f0 = r4(&raw.buff, p + 122) * 1e-3;
    eph.sva = uraindex(i2(&raw.buff, p + 126) as f64);
    eph.iode = i2(&raw.buff, p + 128);
    eph.iodc = i2(&raw.buff, p + 130);
    eph.code = i2(&raw.buff, p + 132);
    eph.flag = i2(&raw.buff, p + 134);
    let week = i2(&raw.buff, p + 136);
    eph.fit = 0.0;
    if week >= 4096 {
        return -1;
    }
    eph.week = adjgpsweek(week);
    eph.toe = Gtime::gpst(eph.week, eph.toes);
    eph.toc = Gtime::gpst(eph.week, toc);
    eph.ttr = raw.time;
    if !raw.opt.contains("-EPHALL") && eph.iode == raw.nav_eph[(sat - 1) as usize].iode {
        return 0;
    }
    eph.sat = sat;
    eph.type_ = 0;
    raw.nav_eph[(sat - 1) as usize] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

fn adjday(time: Gtime, tod: f64) -> Gtime {
    let mut ep = time.epoch();
    let tod_p = ep[3] * 3600.0 + ep[4] * 60.0 + ep[5];
    let mut tod = tod;
    if tod < tod_p - 43200.0 {
        tod += 86400.0;
    } else if tod > tod_p + 43200.0 {
        tod -= 86400.0;
    }
    ep[3] = 0.0;
    ep[4] = 0.0;
    ep[5] = 0.0;
    mrtk_core::time::epoch2time(&ep).timeadd(tod)
}

fn decode_gloephem(_sat: i32, raw: &mut Raw) -> i32 {
    if raw.len < 93 {
        return -1;
    }
    let p = 2usize;
    let prn = i1(&raw.buff, p + 1);
    let mut geph = mrtk_nav::eph::Geph {
        frq: i1(&raw.buff, p + 2),
        ..Default::default()
    };
    geph.pos[0] = r8(&raw.buff, p + 3);
    geph.pos[1] = r8(&raw.buff, p + 11);
    geph.pos[2] = r8(&raw.buff, p + 19);
    geph.vel[0] = r8(&raw.buff, p + 27) * 1e3;
    geph.vel[1] = r8(&raw.buff, p + 35) * 1e3;
    geph.vel[2] = r8(&raw.buff, p + 43) * 1e3;
    geph.acc[0] = r8(&raw.buff, p + 51) * 1e6;
    geph.acc[1] = r8(&raw.buff, p + 59) * 1e6;
    geph.acc[2] = r8(&raw.buff, p + 67) * 1e6;
    let tb = (r8(&raw.buff, p + 75) * 1e-3) as i32;
    let tk = tb;
    geph.gamn = r4(&raw.buff, p + 83);
    geph.taun = r4(&raw.buff, p + 87) * 1e-3;
    geph.age = i2(&raw.buff, p + 91);
    geph.sat = satno_of(SYS_GLO, prn);
    if geph.sat == 0 {
        return -1;
    }
    if raw.time.sec == 0 {
        return 0;
    }
    geph.iode = (tb / 900) & 0x7f;
    geph.toe = adjday(raw.time, tb as f64 - 10800.0).utc2gpst();
    geph.tof = adjday(raw.time, tk as f64 - 10800.0).utc2gpst();
    raw.nav_geph[(prn - 1) as usize] = geph;
    raw.ephsat = geph.sat;
    raw.ephset = 0;
    2
}

fn decode_xf7eph(raw: &mut Raw) -> i32 {
    if raw.len < 93 {
        return -1;
    }
    let sys = match u1(&raw.buff, 2) {
        1 => SYS_GPS,
        2 => SYS_GLO,
        _ => 0,
    };
    let prn = u1(&raw.buff, 3) as i32;
    let sat = if sys == SYS_GPS || sys == SYS_GLO {
        satno_of(sys, prn)
    } else {
        0
    };
    if sat == 0 {
        return -1;
    }
    if sys == SYS_GPS {
        decode_gpsephem(sat, raw)
    } else if sys == SYS_GLO {
        decode_gloephem(sat, raw)
    } else {
        0
    }
}

fn decode_xe5bit(raw: &mut Raw) -> i32 {
    let p = 2usize;
    let blocks = u1(&raw.buff, p) as usize;
    if blocks >= 16 {
        return -1;
    }
    let mut start = 1usize;
    for _ in 0..blocks {
        if raw.len < start + 10 {
            return -1;
        }
        match u1(&raw.buff, p + start + 1) {
            1 => start += 19,
            2 => start += 47,
            4 => {
                let prn = u1(&raw.buff, p + start + 2) as i32 + 120;
                start += 7;
                let mut words = [0u32; 10];
                for w in &mut words {
                    *w = u4(&raw.buff, p + start);
                    start += 4;
                }
                words[7] >>= 6;
                let Some(msg) = mrtk_nav::sbas::sbsdecodemsg(raw.time, prn, &words) else {
                    return 0;
                };
                raw.sbs_week = msg.week;
                raw.sbs_tow = msg.tow;
                raw.sbs_prn = msg.prn;
                raw.sbs_band = msg.band as i32;
                raw.sbs_msg = msg.msg;
                return 3;
            }
            _ => return -1,
        }
    }
    0
}

fn decode_x4aiono(raw: &mut Raw) -> i32 {
    for i in 0..8 {
        raw.ion_gps[i] = r4(&raw.buff, 2 + i * 4);
    }
    9
}

fn decode_x4btime(raw: &mut Raw) -> i32 {
    raw.utc_gps[1] = r8(&raw.buff, 2);
    raw.utc_gps[0] = r8(&raw.buff, 10);
    raw.utc_gps[2] = i4(&raw.buff, 18) as f64;
    raw.utc_gps[3] = i2(&raw.buff, 22) as f64;
    raw.utc_gps[4] = i1(&raw.buff, 24) as f64;
    9
}

/// fidelity: decode_nvs — upstream type switch
fn decode_nvs(raw: &mut Raw) -> i32 {
    match u1(&raw.buff, 1) {
        0xf5 => decode_xf5raw(raw),
        0xf7 => decode_xf7eph(raw),
        0xe5 => decode_xe5bit(raw),
        0x4a => decode_x4aiono(raw),
        0x4b => decode_x4btime(raw),
        _ => 0,
    }
}

/// fidelity: input_nvsf — frame-oriented file input. The scan discards doubled
/// DLE and DLE/ETX candidates at frame start, honors the upstream 4096-count
/// scan limit, then reads one byte-stuffed frame with a local odd-DLE state.
pub fn input_nvsf<R: std::io::Read>(raw: &mut Raw, reader: &mut R) -> i32 {
    let mut i = 0usize;
    loop {
        let mut data = [0u8; 1];
        if reader.read_exact(&mut data).is_err() {
            return -2;
        }
        if data[0] == NVSSYNC {
            raw.buff[0] = data[0];
            if reader.read_exact(&mut data).is_err() {
                return -2;
            }
            if data[0] != NVSSYNC && data[0] != NVSENDMSG {
                raw.buff[1] = data[0];
                break;
            }
        }
        if i >= 4096 {
            return 0;
        }
        i += 1;
    }
    raw.nbyte = 2;
    let mut odd = 0usize;
    let mut i = 0usize;
    loop {
        let mut data = [0u8; 1];
        if reader.read_exact(&mut data).is_err() {
            return -2;
        }
        if data[0] == NVSSYNC {
            odd = (odd + 1) % 2;
        }
        if (data[0] != NVSSYNC) || odd != 0 {
            if raw.nbyte < raw.buff.len() {
                raw.buff[raw.nbyte] = data[0];
            }
            raw.nbyte += 1;
        }
        if data[0] == NVSENDMSG && odd != 0 {
            break;
        }
        if i >= 4096 {
            return 0;
        }
        i += 1;
    }
    raw.len = raw.nbyte;
    if raw.len > MAXRAWLEN {
        return -1;
    }
    decode_nvs(raw)
}

/// fidelity: input_nvs — DLE-sync byte-stuffed frame machine. End sequence
/// 0x10 0x03 remains in the buffered message length, as upstream.
pub fn input_nvs(raw: &mut Raw, data: u8) -> i32 {
    if raw.nbyte == 0 && data == NVSSYNC {
        raw.buff[0] = data;
        raw.nbyte = 1;
        return 0;
    }
    if raw.nbyte == 1 && data != NVSSYNC && data != NVSENDMSG {
        raw.buff[1] = data;
        raw.nbyte = 2;
        raw.nvs_flag = 0;
        return 0;
    }
    if raw.nbyte == 0 {
        return 0;
    }
    if data == NVSSYNC {
        raw.nvs_flag = (raw.nvs_flag + 1) % 2;
    }
    if data != NVSSYNC || raw.nvs_flag != 0 {
        if raw.nbyte < raw.buff.len() {
            raw.buff[raw.nbyte] = data;
        }
        raw.nbyte += 1;
    }
    if data == NVSENDMSG && raw.nvs_flag != 0 {
        raw.len = raw.nbyte;
        raw.nbyte = 0;
        return decode_nvs(raw);
    }
    if raw.nbyte == MAXRAWLEN {
        raw.nbyte = 0;
        return -1;
    }
    0
}

fn atoi_c(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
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

fn scan_hex2(s: &str) -> Option<u8> {
    /* fidelity: sscanf("%2x") — at most two characters of the optional sign
    plus hexadecimal digits, then conversion to the low byte. */
    let b = s.as_bytes();
    let mut i = 0usize;
    let mut width = 0usize;
    let mut neg = false;
    if i < b.len() && width < 2 && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
        width += 1;
    }
    let mut v = 0u32;
    let mut ndig = 0usize;
    while i < b.len() && width < 2 {
        let d = match b[i] {
            b'0'..=b'9' => (b[i] - b'0') as u32,
            b'a'..=b'f' => (b[i] - b'a') as u32 + 10,
            b'A'..=b'F' => (b[i] - b'A') as u32 + 10,
            _ => break,
        };
        v = v * 16 + d;
        ndig += 1;
        i += 1;
        width += 1;
    }
    if ndig == 0 {
        return None;
    }
    let signed = if neg {
        (v as i32).wrapping_neg()
    } else {
        v as i32
    };
    Some(signed as u8)
}

/// fidelity: gen_nvs — generate an NVS binary configuration message. The
/// upstream generator appends raw DLE/ETX bytes and does not byte-stuff payload
/// copies in this path.
pub fn gen_nvs(msg: &str, buff: &mut [u8]) -> usize {
    let args: Vec<&str> = msg.split(' ').filter(|s| !s.is_empty()).take(32).collect();
    if args.is_empty() {
        return 0;
    }
    let mut out = Vec::with_capacity(64);
    out.push(NVSSYNC);
    match args[0] {
        "CFG-PVTRATE" => {
            out.push(0xD7);
            out.push(0x02);
            if args.len() > 1 {
                out.push(atoi_c(args[1]) as u8);
            }
        }
        "CFG-RAWRATE" => {
            out.push(0xF4);
            if args.len() > 1 {
                let rate = atoi_c(args[1]);
                out.push(match rate {
                    2 => 5,
                    5 => 2,
                    10 => 1,
                    _ => 10,
                });
            }
        }
        "CFG-SMOOTH" => {
            out.extend_from_slice(&[0xD7, 0x03, 0x01, 0x00]);
        }
        "CFG-BINR" => {
            for arg in &args[1..] {
                if let Some(byte) = scan_hex2(arg) {
                    out.push(byte);
                }
            }
        }
        _ => return 0,
    }
    let n = out.len();
    out.push(0x10);
    out.push(0x03);
    let copy = out.len().min(buff.len());
    buff[..copy].copy_from_slice(&out[..copy]);
    if copy < out.len() {
        0
    } else {
        n + 2
    }
}
