//! fidelity: mrtk_madoca_iono.c — MADOCA-PPP L6D STEC decoder: coverage (MT1)
//! and correction (MT2) messages, multi-frame assembly up to 40 frames with
//! the 8-phase byte-interleave, per-PRN decoder slots (200/201)

use crate::mcssr::{getbits, getbitu, satno, SYS_CMP, SYS_GAL, SYS_GLO, SYS_GPS, SYS_QZS};
use mrtk_core::time::Gtime;

pub const MIONO_MAX_FRAME: usize = 40;
pub const MIONO_MT_COV: u32 = 1;
pub const MIONO_MT_COR: u32 = 2;
pub const MIONO_MAX_SYS: usize = 5;
pub const MIONO_MAX_PRN: usize = 3; /* 2 + 1 reserved */
pub const MIONO_MAX_ANUM: usize = 32;
pub const MAXSAT: usize = 231;

const MIONO_INVALID_14BIT: i32 = -8192;
const MIONO_INVALID_12BIT: i32 = -2048;
const MIONO_INVALID_10BIT: i32 = -512;
const MIONO_INVALID_8BIT: i32 = -128;
const L6DATA_BITS: usize = 1695;
const L6_HEADER_BITS: usize = 49;

#[derive(Clone, Copy, Default)]
pub struct MionoSat {
    pub t0: Gtime,
    pub sqi: i32,
    pub coef: [f64; 6],
}

#[derive(Clone)]
pub struct MionoArea {
    pub avalid: i32,
    pub sid: i32,
    pub type_: i32,
    pub ref_: [f64; 2],
    pub span: [f64; 2],
    pub sat: Vec<MionoSat>,
}

impl Default for MionoArea {
    fn default() -> Self {
        MionoArea {
            avalid: 0,
            sid: 0,
            type_: 0,
            ref_: [0.0; 2],
            span: [0.0; 2],
            sat: vec![MionoSat::default(); MAXSAT],
        }
    }
}

#[derive(Clone, Default)]
pub struct MionoRegion {
    pub rvalid: i32,
    pub ralert: i32,
    pub narea: i32,
    pub area: Vec<MionoArea>,
}

impl MionoRegion {
    pub fn new() -> Self {
        MionoRegion {
            rvalid: 0,
            ralert: 0,
            narea: 0,
            area: vec![MionoArea::default(); MIONO_MAX_ANUM],
        }
    }
}

/// fidelity: miono_t — per-PRN decoder state
pub struct Miono {
    pub gt: Gtime,
    pub mgfid: i32,
    pub buff: Vec<u8>,
    pub ibuff: usize,
    pub maxframe: i32,
    pub frame: i32,
    pub tow0: i32,
    pub ep0: i32,
    pub iod: i32,
    pub ftag_last: f64,
    pub skip: i32,
}

impl Default for Miono {
    fn default() -> Self {
        Miono {
            gt: Gtime::default(),
            mgfid: 0,
            buff: vec![0u8; 218 * MIONO_MAX_FRAME],
            ibuff: 0,
            maxframe: 0,
            frame: 0,
            tow0: 0,
            ep0: 0,
            iod: 0,
            ftag_last: 0.0,
            skip: 0,
        }
    }
}

/// fidelity: mdcl6d_t — L6D stream control
pub struct MdcL6d {
    pub time: Gtime,
    pub rid: i32,
    pub re: MionoRegion,
    pub ftag: f64,
    pub nbyte: usize,
    pub buff: [u8; 218],
    pub opt: String,
    pub miono: Vec<Miono>,
}

impl Default for MdcL6d {
    fn default() -> Self {
        MdcL6d {
            time: Gtime::default(),
            rid: 0,
            re: MionoRegion::new(),
            ftag: 0.0,
            nbyte: 0,
            buff: [0; 218],
            opt: String::new(),
            miono: vec![Miono::default(), Miono::default(), Miono::default()],
        }
    }
}

/// fidelity: init_miono
pub fn init_miono(md: &mut MdcL6d, gt: Gtime) {
    for mi in md.miono.iter_mut() {
        mi.gt = gt;
        mi.mgfid = -1;
        mi.tow0 = -1;
        mi.frame = 0;
        mi.ftag_last = 0.0;
        mi.skip = 0;
    }
}

fn gnssid2sys(gnssid: usize) -> i32 {
    match gnssid as i32 {
        0 => SYS_GPS,
        1 => SYS_GLO,
        2 => SYS_GAL,
        3 => SYS_CMP,
        4 => SYS_QZS,
        _ => -1,
    }
}

fn adjweek(gt: &mut Gtime, tow: f64) {
    let (tow_p, week) = crate::l6time::time2gpst(*gt);
    let mut tow = tow;
    if tow < tow_p - 302400.0 {
        tow += 604800.0;
    } else if tow > tow_p + 302400.0 {
        tow -= 604800.0;
    }
    *gt = Gtime::gpst(week, tow);
}

/// fidelity: decode_miono_coverage — MT1
fn decode_miono_coverage(
    mi: &mut Miono,
    re: &mut MionoRegion,
    mut i: usize,
    imax: &mut usize,
    _rid: &mut i32,
) -> usize {
    let ep = getbitu(&mi.buff, i, 20) as i32;
    i += 20;
    let _udi = getbitu(&mi.buff, i, 4);
    i += 4;
    let _sync = getbitu(&mi.buff, i, 1);
    i += 1;
    let iod = getbitu(&mi.buff, i, 4) as i32;
    i += 4;
    i += 8; /* Region ID (read past — upstream consumes without storing) */
    let ralert = getbitu(&mi.buff, i, 1) as i32;
    i += 1;
    let corlen = getbitu(&mi.buff, i, 16) as usize;
    i += 16;
    let narea = getbitu(&mi.buff, i, 5) as i32;
    i += 5;
    mi.tow0 = ep / 3600 * 3600;
    mi.ep0 = ep % 3600;
    adjweek(&mut mi.gt, ep as f64);
    mi.iod = iod;
    re.ralert = ralert;
    re.narea = narea;
    re.rvalid = 1;
    for _j in 0..narea {
        let anum = getbitu(&mi.buff, i, 5) as usize;
        i += 5;
        if anum >= MIONO_MAX_ANUM {
            break;
        }
        re.area[anum].sid = getbitu(&mi.buff, i, 1) as i32;
        i += 1;
        if re.area[anum].sid == 0 {
            let ref0 = getbits(&mi.buff, i, 11);
            i += 11;
            let ref1 = getbitu(&mi.buff, i, 12) as i32;
            i += 12;
            let span0 = getbitu(&mi.buff, i, 8) as i32;
            i += 8;
            let span1 = getbitu(&mi.buff, i, 8) as i32;
            i += 8;
            re.area[anum].ref_[0] = ref0 as f64 * 0.1;
            re.area[anum].ref_[1] = ref1 as f64 * 0.1;
            re.area[anum].span[0] = span0 as f64 * 0.1;
            re.area[anum].span[1] = span1 as f64 * 0.1;
        } else {
            let ref0 = getbits(&mi.buff, i, 15);
            i += 15;
            let ref1 = getbitu(&mi.buff, i, 16) as i32;
            i += 16;
            let span0 = getbitu(&mi.buff, i, 8) as i32;
            i += 8;
            re.area[anum].ref_[0] = ref0 as f64 * 0.01;
            re.area[anum].ref_[1] = ref1 as f64 * 0.01;
            re.area[anum].span[0] = span0 as f64 * 10.0;
            re.area[anum].span[1] = 0.0;
        }
    }
    *imax = i + corlen;
    i
}

/// fidelity: decode_miono_correction — MT2
fn decode_miono_correction(
    mi: &mut Miono,
    re: &mut MionoRegion,
    mut i: usize,
    apply: bool,
) -> usize {
    let mut apply = apply;
    let mut ep = getbitu(&mi.buff, i, 12) as i32;
    i += 12;
    i += 4; /* udi */
    i += 1; /* sync */
    let iod = getbitu(&mi.buff, i, 4) as i32;
    i += 4;
    i += 8; /* rid */
    let anum = getbitu(&mi.buff, i, 5) as usize;
    i += 5;
    let type_ = getbitu(&mi.buff, i, 2) as i32;
    i += 2;
    if mi.tow0 < 0 {
        apply = false;
    } else {
        if mi.ep0 > ep {
            ep += 3600;
        }
        adjweek(&mut mi.gt, (mi.tow0 + ep) as f64);
        if mi.iod != iod {
            apply = false;
        }
    }
    let mut ns = [0usize; MIONO_MAX_SYS];
    for j in 0..MIONO_MAX_SYS {
        ns[j] = getbitu(&mi.buff, i, 5) as usize;
        i += 5;
    }
    for j in 0..MIONO_MAX_SYS {
        for _k in 0..ns[j] {
            let mut coef = [0i32; 6];
            let id = getbitu(&mi.buff, i, 6) as i32;
            i += 6;
            let sqi = getbitu(&mi.buff, i, 6) as i32;
            i += 6;
            coef[0] = getbits(&mi.buff, i, 14);
            i += 14;
            if type_ > 0 {
                coef[1] = getbits(&mi.buff, i, 12);
                i += 12;
                coef[2] = getbits(&mi.buff, i, 12);
                i += 12;
            }
            if type_ > 1 {
                coef[3] = getbits(&mi.buff, i, 10);
                i += 10;
            }
            if type_ > 2 {
                coef[4] = getbits(&mi.buff, i, 8);
                i += 8;
                coef[5] = getbits(&mi.buff, i, 8);
                i += 8;
            }
            let offp = if j == 4 { 192 } else { 0 };
            let sat = satno(gnssid2sys(j), offp + id);
            if sat == 0 {
                continue;
            }
            if coef[0] == MIONO_INVALID_14BIT
                || coef[1] == MIONO_INVALID_12BIT
                || coef[2] == MIONO_INVALID_12BIT
                || coef[3] == MIONO_INVALID_10BIT
                || coef[4] == MIONO_INVALID_8BIT
                || coef[5] == MIONO_INVALID_8BIT
            {
                continue;
            }
            if apply && anum < MIONO_MAX_ANUM {
                let a = &mut re.area[anum];
                a.type_ = type_;
                let s = &mut a.sat[(sat - 1) as usize];
                s.t0 = mi.gt;
                s.sqi = sqi;
                s.coef[0] = coef[0] as f64 * 0.05;
                s.coef[1] = coef[1] as f64 * 0.02;
                s.coef[2] = coef[2] as f64 * 0.02;
                s.coef[3] = coef[3] as f64 * 0.02;
                s.coef[4] = coef[4] as f64 * 0.005;
                s.coef[5] = coef[5] as f64 * 0.005;
            }
        }
    }
    if apply && anum < MIONO_MAX_ANUM {
        re.area[anum].avalid = 1;
    }
    i
}

/// fidelity: l6_prn_info iono slot — PRN 200 -> 0, 201 -> 1 (+1 reserved)
pub fn iono_slot_of(prn: u8) -> i32 {
    match prn {
        200 => 0,
        201 => 1,
        _ => -1,
    }
}

/// fidelity: decode_qzss_l6dmsg — assembly + dispatch; returns 10 on a decoded
/// correction message, 0 incomplete/unrouted, -1 protocol errors
pub fn decode_qzss_l6dmsg(md: &mut MdcL6d) -> i32 {
    let frame: [u8; 218] = md.buff;
    let (_ok, hdr) = crate::l6route::l6_parse_header(&frame);
    let prn = hdr.prn;
    let mgfid = hdr.fac;
    let si = hdr.sf_ind;
    let alert = hdr.alert;
    let j = iono_slot_of(prn);
    if j < 0 {
        return -1;
    }
    let j = j as usize;
    if hdr.preamble != crate::l6route::L6_PREAMBLE {
        return -1;
    }
    if alert != 0 && !md.opt.contains("-IGNORE_MIONO_ALERT") {
        return -1;
    }
    if hdr.vid != 2 {
        return 0;
    }
    if let Some(pos) = md.opt.find("-MIONO_PRN") {
        if let Some(eq) = md.opt[pos..].find('=') {
            let v: i32 = md.opt[pos + eq + 1..]
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(-1);
            if v != prn as i32 {
                return -1;
            }
        }
    }
    /* frame gap detection */
    if md.ftag > 0.0 {
        let dt = md.ftag - md.miono[j].ftag_last;
        if si == 0
            && md.miono[j].ftag_last > 0.0
            && (dt <= 0.0 || dt > 1.5)
            && md.miono[j].skip == 0
        {
            md.miono[j].maxframe = 0;
            md.miono[j].skip = 1;
        }
        md.miono[j].ftag_last = md.ftag;
        md.ftag = 0.0;
    }
    if si == 1 {
        md.miono[j].maxframe = 0;
        md.miono[j].skip = 0;
    } else if md.miono[j].skip != 0 {
        return 0;
    }
    let mut i = L6_HEADER_BITS;
    if md.miono[j].maxframe <= 0 {
        let mn = getbitu(&frame, i, 12);
        if mn == MIONO_MT_COV {
            let corlen = getbitu(&frame, i + 54, 16) as usize;
            let narea = getbitu(&frame, i + 70, 5) as usize;
            md.miono[j].maxframe = ((75 + narea * 45 + corlen) / L6DATA_BITS + 1) as i32;
            md.miono[j].frame = 0;
            md.miono[j].ibuff = 0;
        } else {
            return 0;
        }
    }
    md.miono[j].frame += 1;
    let (mut ibuff, n, mask): (usize, usize, u8) = match md.miono[j].frame % 8 {
        1 => ((md.miono[j].frame / 8) as usize, 8, 0xFE),
        2 => (211 + (md.miono[j].frame / 8) as usize, 1, 0xFC),
        3 => (423 + (md.miono[j].frame / 8) as usize, 2, 0xF8),
        4 => (635 + (md.miono[j].frame / 8) as usize, 3, 0xF0),
        5 => (847 + (md.miono[j].frame / 8) as usize, 4, 0xE0),
        6 => (1059 + (md.miono[j].frame / 8) as usize, 5, 0xC0),
        7 => (1271 + (md.miono[j].frame / 8) as usize, 6, 0x80),
        _ => (1483 + (md.miono[j].frame / 8) as usize, 7, 0xFF),
    };
    md.miono[j].buff[ibuff] |= getbitu(&frame, i, n) as u8;
    ibuff += 1;
    i += n;
    while i < L6_HEADER_BITS + L6DATA_BITS {
        md.miono[j].buff[ibuff] = getbitu(&frame, i, 8) as u8;
        ibuff += 1;
        i += 8;
    }
    md.miono[j].buff[ibuff - 1] &= mask;
    if md.miono[j].frame != md.miono[j].maxframe {
        return 0;
    }
    let mut ret = 10;
    let mut i2 = 0usize;
    let mut imax = 0usize;
    let bitend = L6DATA_BITS * md.miono[j].maxframe as usize;
    while i2 < bitend {
        let mn = getbitu(&md.miono[j].buff, i2, 12);
        i2 += 12;
        i2 += 4; /* subtype id skipped */
        if mn == MIONO_MT_COV {
            if md.miono[j].mgfid != mgfid {
                md.miono[j].mgfid = mgfid;
            }
            let mut rid = md.rid;
            i2 = decode_miono_coverage(&mut md.miono[j], &mut md.re, i2, &mut imax, &mut rid);
            md.rid = rid;
        } else if mn == MIONO_MT_COR {
            let mut apply = true;
            if (md.miono[j].mgfid & 0x1) != (mgfid & 0x1) {
                apply = false;
            }
            i2 = decode_miono_correction(&mut md.miono[j], &mut md.re, i2, apply);
        } else {
            ret = 0;
            break;
        }
        md.time = md.miono[j].gt;
        if i2 >= imax {
            break;
        }
    }
    md.miono[j].maxframe = 0;
    ret
}

/// fidelity: input_qzssl6d — byte-fed preamble sync + frame assembly
pub fn input_qzssl6d(md: &mut MdcL6d, data: u8) -> i32 {
    if md.nbyte == 0 && data != 0x1A {
        return 0;
    } else if (md.nbyte == 1 && data != 0xCF)
        || (md.nbyte == 2 && data != 0xFC)
        || (md.nbyte == 3 && data != 0x1D)
    {
        md.nbyte = 0;
        if data != 0x1A {
            return 0;
        }
    }
    md.buff[md.nbyte] = data;
    md.nbyte += 1;
    if md.nbyte < 218 {
        return 0;
    }
    md.nbyte = 0;
    decode_qzss_l6dmsg(md)
}
