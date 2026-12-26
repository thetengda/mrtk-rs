//! fidelity: mrtk_rtcm3.c RTCM SSR correction decoders and rtcm_t.ssr storage.
//! Classical SSR1-7 lanes are implemented; IGS type4076 currently covers
//! subtype-dependent SSR1-7 correction messages.

use crate::frame::getbitu;
use crate::msm::{adjday_glot, adjweek, getbits, satno_of};
use crate::rtcm::Rtcm;
use mrtk_core::time::Gtime;

pub const MAXCODE: usize = 70;
pub const SSR_VENDOR_RTCM: i32 = 1;
const SSRUDINT: [f64; 16] = [
    1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 240.0, 300.0, 600.0, 900.0, 1800.0, 3600.0,
    7200.0, 10800.0,
];

/// fidelity: upstream ssr_t storage layout
pub struct Ssr {
    pub t0: [Gtime; 6],
    pub udi: [f64; 6],
    pub iod: [i32; 6],
    pub iode: i32,
    pub iodcrc: i32,
    pub ura: i32,
    pub refd: i32,
    pub deph: [f64; 3],
    pub ddeph: [f64; 3],
    pub dclk: [f64; 3],
    pub hrclk: f64,
    pub cbias: [f32; MAXCODE],
    pub pbias: [f64; MAXCODE],
    pub stdpb: [f32; MAXCODE],
    pub vcbias: [i32; MAXCODE],
    pub vpbias: [i32; MAXCODE],
    pub discnt: [i32; MAXCODE],
    pub yaw_ang: f64,
    pub yaw_rate: f64,
    pub update: u8,
    pub vendor: i32,
}

impl Default for Ssr {
    fn default() -> Self {
        Self {
            t0: [Gtime::default(); 6],
            udi: [0.0; 6],
            iod: [0; 6],
            iode: 0,
            iodcrc: 0,
            ura: 0,
            refd: 0,
            deph: [0.0; 3],
            ddeph: [0.0; 3],
            dclk: [0.0; 3],
            hrclk: 0.0,
            cbias: [0.0; MAXCODE],
            pbias: [0.0; MAXCODE],
            stdpb: [0.0; MAXCODE],
            vcbias: [0; MAXCODE],
            vpbias: [0; MAXCODE],
            discnt: [0; MAXCODE],
            yaw_ang: 0.0,
            yaw_rate: 0.0,
            update: 0,
            vendor: 0,
        }
    }
}

fn decode_ssr_epoch(rtcm: &mut Rtcm, sys: i32, subtype: i32) -> usize {
    let mut i = 24 + 12;
    if subtype == 0 {
        if sys == crate::ephdec::SYS_GLO {
            let tod = getbitu(&rtcm.buff, i, 17) as f64;
            adjday_glot(rtcm, tod);
            i += 17;
        } else {
            let tow = getbitu(&rtcm.buff, i, 20) as f64;
            adjweek(rtcm, tow);
            i += 20;
        }
    } else {
        i += 3 + 8;
        let tow = getbitu(&rtcm.buff, i, 20) as f64;
        adjweek(rtcm, tow);
        i += 20;
    }
    i
}

/// fidelity: decode_ssr1_head — RTCM/IGS SSR subtype-dependent header
fn decode_ssr1_head(
    rtcm: &mut Rtcm,
    sys: i32,
    subtype: i32,
) -> Option<(usize, i32, i32, f64, i32, i32)> {
    let base = 24 + 12;
    let ns = if subtype == 0 && sys == crate::ephdec::SYS_QZS {
        4
    } else {
        6
    };
    let need = if subtype == 0 {
        if sys == crate::ephdec::SYS_GLO {
            53
        } else {
            50 + ns
        }
    } else {
        3 + 8 + 50 + ns
    };
    if base + need > rtcm.len * 8 {
        return None;
    }
    let mut i = decode_ssr_epoch(rtcm, sys, subtype);
    let udi = getbitu(&rtcm.buff, i, 4) as usize;
    i += 4;
    let sync = getbitu(&rtcm.buff, i, 1) as i32;
    i += 1;
    let mut refd = 0;
    if subtype == 0 {
        refd = getbitu(&rtcm.buff, i, 1) as i32;
        i += 1;
    }
    let iod = getbitu(&rtcm.buff, i, 4) as i32;
    i += 4 + 16 + 4;
    if subtype > 0 {
        refd = getbitu(&rtcm.buff, i, 1) as i32;
        i += 1;
    }
    let nsat = getbitu(&rtcm.buff, i, ns) as i32;
    i += ns;
    Some((i, sync, iod, SSRUDINT[udi], refd, nsat))
}

/// fidelity: decode_ssr2_head — RTCM/IGS SSR subtype-dependent header
fn decode_ssr2_head(
    rtcm: &mut Rtcm,
    sys: i32,
    subtype: i32,
) -> Option<(usize, i32, i32, f64, i32)> {
    let base = 24 + 12;
    let ns = if subtype == 0 && sys == crate::ephdec::SYS_QZS {
        4
    } else {
        6
    };
    let need = if subtype == 0 {
        if sys == crate::ephdec::SYS_GLO {
            52
        } else {
            49 + ns
        }
    } else {
        3 + 8 + 49 + ns
    };
    if base + need > rtcm.len * 8 {
        return None;
    }
    let mut i = decode_ssr_epoch(rtcm, sys, subtype);
    let udi = getbitu(&rtcm.buff, i, 4) as usize;
    i += 4;
    let sync = getbitu(&rtcm.buff, i, 1) as i32;
    i += 1;
    let iod = getbitu(&rtcm.buff, i, 4) as i32;
    i += 4 + 16 + 4;
    let nsat = getbitu(&rtcm.buff, i, ns) as i32;
    i += ns;
    Some((i, sync, iod, SSRUDINT[udi], nsat))
}

fn ssr1_layout(sys: i32) -> Option<(usize, usize, usize, i32)> {
    use crate::ephdec::*;
    match sys {
        SYS_GPS => Some((6, 8, 0, 0)),
        SYS_GLO => Some((5, 8, 0, 0)),
        SYS_GAL => Some((6, 10, 0, 0)),
        SYS_QZS => Some((4, 8, 0, 192)),
        SYS_CMP => Some((6, 10, 24, 1)),
        SYS_SBS => Some((6, 9, 24, 120)),
        _ => None,
    }
}

fn ssr2_layout(sys: i32) -> Option<(usize, i32)> {
    use crate::ephdec::*;
    match sys {
        SYS_GPS => Some((6, 0)),
        SYS_GLO => Some((5, 0)),
        SYS_GAL => Some((6, 0)),
        SYS_QZS => Some((4, 192)),
        SYS_CMP => Some((6, 1)),
        SYS_SBS => Some((6, 120)),
        _ => None,
    }
}

/// fidelity: decode_ssr1 — RTCM SSR orbit corrections
pub fn decode_ssr1(rtcm: &mut Rtcm, sys: i32) -> i32 {
    decode_ssr1_sub(rtcm, sys, 0)
}

fn decode_ssr1_sub(rtcm: &mut Rtcm, sys: i32, subtype: i32) -> i32 {
    let Some((mut i, sync, iod, udint, refd, nsat)) = decode_ssr1_head(rtcm, sys, subtype) else {
        return -1;
    };
    let Some((mut np, mut ni, mut nj, mut offp)) = ssr1_layout(sys) else {
        return if sync != 0 { 0 } else { 10 };
    };
    if subtype > 0 {
        np = 6;
        ni = 8;
        nj = 0;
        if sys == crate::ephdec::SYS_CMP {
            offp = 0;
        } else if sys == crate::ephdec::SYS_SBS {
            offp = 119;
        }
    }
    for _ in 0..nsat {
        if i + 121 + np + ni + nj > rtcm.len * 8 {
            break;
        }
        let prn = getbitu(&rtcm.buff, i, np) as i32 + offp;
        i += np;
        let mut iode = getbitu(&rtcm.buff, i, ni) as i32;
        i += ni;
        if sys == crate::ephdec::SYS_CMP {
            iode *= 8;
        }
        let iodcrc = if nj != 0 {
            let v = getbitu(&rtcm.buff, i, nj) as i32;
            i += nj;
            v
        } else {
            0
        };
        let mut deph = [0.0; 3];
        let mut ddeph = [0.0; 3];
        deph[0] = getbits(&rtcm.buff, i, 22) as f64 * 1E-4;
        i += 22;
        deph[1] = getbits(&rtcm.buff, i, 20) as f64 * 4E-4;
        i += 20;
        deph[2] = getbits(&rtcm.buff, i, 20) as f64 * 4E-4;
        i += 20;
        ddeph[0] = getbits(&rtcm.buff, i, 21) as f64 * 1E-6;
        i += 21;
        ddeph[1] = getbits(&rtcm.buff, i, 19) as f64 * 4E-6;
        i += 19;
        ddeph[2] = getbits(&rtcm.buff, i, 19) as f64 * 4E-6;
        i += 19;
        let sat = satno_of(sys, prn);
        if sat == 0 {
            continue;
        }
        let ssr = &mut rtcm.ssr[(sat - 1) as usize];
        ssr.vendor = SSR_VENDOR_RTCM;
        ssr.t0[0] = rtcm.time;
        ssr.udi[0] = udint;
        ssr.iod[0] = iod;
        ssr.iode = iode;
        ssr.iodcrc = iodcrc;
        ssr.refd = refd;
        ssr.deph = deph;
        ssr.ddeph = ddeph;
        ssr.update = 1;
    }
    if sync != 0 {
        0
    } else {
        10
    }
}

/// fidelity: decode_ssr2 — RTCM SSR clock corrections
pub fn decode_ssr2(rtcm: &mut Rtcm, sys: i32) -> i32 {
    decode_ssr2_sub(rtcm, sys, 0)
}

fn decode_ssr2_sub(rtcm: &mut Rtcm, sys: i32, subtype: i32) -> i32 {
    let Some((mut i, sync, iod, udint, nsat)) = decode_ssr2_head(rtcm, sys, subtype) else {
        return -1;
    };
    let Some((mut np, mut offp)) = ssr2_layout(sys) else {
        return if sync != 0 { 0 } else { 10 };
    };
    if subtype > 0 {
        np = 6;
        if sys == crate::ephdec::SYS_CMP {
            offp = 0;
        } else if sys == crate::ephdec::SYS_SBS {
            offp = 119;
        }
    }
    for _ in 0..nsat {
        if i + 70 + np > rtcm.len * 8 {
            break;
        }
        let prn = getbitu(&rtcm.buff, i, np) as i32 + offp;
        i += np;
        let mut dclk = [0.0; 3];
        dclk[0] = getbits(&rtcm.buff, i, 22) as f64 * 1E-4;
        i += 22;
        dclk[1] = getbits(&rtcm.buff, i, 21) as f64 * 1E-6;
        i += 21;
        dclk[2] = getbits(&rtcm.buff, i, 27) as f64 * 2E-8;
        i += 27;
        let sat = satno_of(sys, prn);
        if sat == 0 {
            continue;
        }
        let ssr = &mut rtcm.ssr[(sat - 1) as usize];
        ssr.vendor = SSR_VENDOR_RTCM;
        ssr.t0[1] = rtcm.time;
        ssr.udi[1] = udint;
        ssr.iod[1] = iod;
        ssr.dclk = dclk;
        ssr.update = 1;
    }
    if sync != 0 {
        0
    } else {
        10
    }
}

static SSR_SIG_GPS: [u8; 32] = [
    1, 2, 3, 4, 5, 14, 15, 16, 17, 18, 19, 20, 21, 22, 24, 25, 26, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0,
];
static SSR_SIG_GLO: [u8; 32] = [
    1, 2, 14, 19, 66, 67, 30, 31, 44, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0,
];
static SSR_SIG_GAL: [u8; 32] = [
    10, 11, 1, 12, 13, 24, 25, 26, 27, 28, 29, 37, 38, 39, 30, 31, 32, 33, 34, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0,
];
static SSR_SIG_QZS: [u8; 32] = [
    1, 7, 8, 16, 17, 18, 24, 25, 26, 35, 36, 33, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0,
];
static SSR_SIG_CMP: [u8; 32] = [
    40, 41, 18, 27, 28, 29, 42, 43, 33, 56, 2, 12, 57, 58, 26, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0,
];
static SSR_SIG_SBS: [u8; 32] = [
    1, 24, 25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0,
];

fn ssr3_layout(sys: i32) -> Option<(usize, i32, &'static [u8; 32])> {
    use crate::ephdec::*;
    match sys {
        SYS_GPS => Some((6, 0, &SSR_SIG_GPS)),
        SYS_GLO => Some((5, 0, &SSR_SIG_GLO)),
        SYS_GAL => Some((6, 0, &SSR_SIG_GAL)),
        SYS_QZS => Some((4, 192, &SSR_SIG_QZS)),
        SYS_CMP => Some((6, 1, &SSR_SIG_CMP)),
        SYS_SBS => Some((6, 120, &SSR_SIG_SBS)),
        _ => None,
    }
}

/// fidelity: decode_ssr3 — RTCM SSR satellite code biases
pub fn decode_ssr3(rtcm: &mut Rtcm, sys: i32) -> i32 {
    decode_ssr3_sub(rtcm, sys, 0)
}

fn decode_ssr3_sub(rtcm: &mut Rtcm, sys: i32, subtype: i32) -> i32 {
    let Some((mut i, sync, iod, udint, nsat)) = decode_ssr2_head(rtcm, sys, subtype) else {
        return -1;
    };
    let Some((mut np, mut offp, sigs)) = ssr3_layout(sys) else {
        return if sync != 0 { 0 } else { 10 };
    };
    if subtype > 0 {
        np = 6;
        if sys == crate::ephdec::SYS_CMP {
            offp = 0;
        } else if sys == crate::ephdec::SYS_SBS {
            offp = 119;
        }
    }
    for _ in 0..nsat {
        if i + 5 + np > rtcm.len * 8 {
            break;
        }
        let prn = getbitu(&rtcm.buff, i, np) as i32 + offp;
        i += np;
        let nbias = getbitu(&rtcm.buff, i, 5) as usize;
        i += 5;
        let mut cbias = [0.0f32; MAXCODE];
        let mut vcbias = [0i32; MAXCODE];
        for _ in 0..nbias {
            if i + 19 > rtcm.len * 8 {
                break;
            }
            let mode = getbitu(&rtcm.buff, i, 5) as usize;
            i += 5;
            let bias = getbits(&rtcm.buff, i, 14) as f64 * 0.01;
            i += 14;
            let code = sigs[mode];
            if code != 0 {
                cbias[(code - 1) as usize] = bias as f32;
                vcbias[(code - 1) as usize] = 1;
            }
        }
        let sat = satno_of(sys, prn);
        if sat == 0 {
            continue;
        }
        let ssr = &mut rtcm.ssr[(sat - 1) as usize];
        ssr.vendor = SSR_VENDOR_RTCM;
        ssr.t0[4] = rtcm.time;
        ssr.udi[4] = udint;
        ssr.iod[4] = iod;
        ssr.cbias = cbias;
        ssr.vcbias = vcbias;
        ssr.update = 1;
    }
    if sync != 0 {
        0
    } else {
        10
    }
}

/// fidelity: decode_ssr4 — RTCM SSR combined orbit+clock corrections
pub fn decode_ssr4(rtcm: &mut Rtcm, sys: i32) -> i32 {
    decode_ssr4_sub(rtcm, sys, 0)
}

fn decode_ssr4_sub(rtcm: &mut Rtcm, sys: i32, subtype: i32) -> i32 {
    let Some((mut i, sync, iod, udint, refd, nsat)) = decode_ssr1_head(rtcm, sys, subtype) else {
        return -1;
    };
    let Some((mut np, mut ni, mut nj, mut offp)) = ssr1_layout(sys) else {
        return if sync != 0 { 0 } else { 10 };
    };
    if subtype > 0 {
        np = 6;
        ni = 8;
        nj = 0;
        if sys == crate::ephdec::SYS_CMP {
            offp = 0;
        } else if sys == crate::ephdec::SYS_SBS {
            offp = 119;
        }
    }
    for _ in 0..nsat {
        if i + 191 + np + ni + nj > rtcm.len * 8 {
            break;
        }
        let prn = getbitu(&rtcm.buff, i, np) as i32 + offp;
        i += np;
        let iode = getbitu(&rtcm.buff, i, ni) as i32;
        i += ni;
        let iodcrc = if nj != 0 {
            let v = getbitu(&rtcm.buff, i, nj) as i32;
            i += nj;
            v
        } else {
            0
        };
        let mut deph = [0.0; 3];
        let mut ddeph = [0.0; 3];
        let mut dclk = [0.0; 3];
        deph[0] = getbits(&rtcm.buff, i, 22) as f64 * 1E-4;
        i += 22;
        deph[1] = getbits(&rtcm.buff, i, 20) as f64 * 4E-4;
        i += 20;
        deph[2] = getbits(&rtcm.buff, i, 20) as f64 * 4E-4;
        i += 20;
        ddeph[0] = getbits(&rtcm.buff, i, 21) as f64 * 1E-6;
        i += 21;
        ddeph[1] = getbits(&rtcm.buff, i, 19) as f64 * 4E-6;
        i += 19;
        ddeph[2] = getbits(&rtcm.buff, i, 19) as f64 * 4E-6;
        i += 19;
        dclk[0] = getbits(&rtcm.buff, i, 22) as f64 * 1E-4;
        i += 22;
        dclk[1] = getbits(&rtcm.buff, i, 21) as f64 * 1E-6;
        i += 21;
        dclk[2] = getbits(&rtcm.buff, i, 27) as f64 * 2E-8;
        i += 27;
        let sat = satno_of(sys, prn);
        if sat == 0 {
            continue;
        }
        let ssr = &mut rtcm.ssr[(sat - 1) as usize];
        ssr.vendor = SSR_VENDOR_RTCM;
        ssr.t0[0] = rtcm.time;
        ssr.t0[1] = rtcm.time;
        ssr.udi[0] = udint;
        ssr.udi[1] = udint;
        ssr.iod[0] = iod;
        ssr.iod[1] = iod;
        ssr.iode = iode;
        ssr.iodcrc = iodcrc;
        ssr.refd = refd;
        ssr.deph = deph;
        ssr.ddeph = ddeph;
        ssr.dclk = dclk;
        ssr.update = 1;
    }
    if sync != 0 {
        0
    } else {
        10
    }
}

/// fidelity: decode_ssr5 — RTCM SSR user-range accuracy
pub fn decode_ssr5(rtcm: &mut Rtcm, sys: i32) -> i32 {
    decode_ssr5_sub(rtcm, sys, 0)
}

fn decode_ssr5_sub(rtcm: &mut Rtcm, sys: i32, subtype: i32) -> i32 {
    let Some((mut i, sync, iod, udint, nsat)) = decode_ssr2_head(rtcm, sys, subtype) else {
        return -1;
    };
    let Some((mut np, mut offp)) = ssr2_layout(sys) else {
        return if sync != 0 { 0 } else { 10 };
    };
    if subtype > 0 {
        np = 6;
        if sys == crate::ephdec::SYS_CMP {
            offp = 0;
        } else if sys == crate::ephdec::SYS_SBS {
            offp = 119;
        }
    }
    for _ in 0..nsat {
        if i + 6 + np > rtcm.len * 8 {
            break;
        }
        let prn = getbitu(&rtcm.buff, i, np) as i32 + offp;
        i += np;
        let ura = getbitu(&rtcm.buff, i, 6) as i32;
        i += 6;
        let sat = satno_of(sys, prn);
        if sat == 0 {
            continue;
        }
        let ssr = &mut rtcm.ssr[(sat - 1) as usize];
        ssr.vendor = SSR_VENDOR_RTCM;
        ssr.t0[3] = rtcm.time;
        ssr.udi[3] = udint;
        ssr.iod[3] = iod;
        ssr.ura = ura;
        ssr.update = 1;
    }
    if sync != 0 {
        0
    } else {
        10
    }
}

/// fidelity: decode_ssr6 — RTCM SSR high-rate clock corrections
pub fn decode_ssr6(rtcm: &mut Rtcm, sys: i32) -> i32 {
    decode_ssr6_sub(rtcm, sys, 0)
}

fn decode_ssr6_sub(rtcm: &mut Rtcm, sys: i32, subtype: i32) -> i32 {
    let Some((mut i, sync, iod, udint, nsat)) = decode_ssr2_head(rtcm, sys, subtype) else {
        return -1;
    };
    let Some((mut np, mut offp)) = ssr2_layout(sys) else {
        return if sync != 0 { 0 } else { 10 };
    };
    if subtype > 0 {
        np = 6;
        if sys == crate::ephdec::SYS_CMP {
            offp = 0;
        } else if sys == crate::ephdec::SYS_SBS {
            offp = 119;
        }
    }
    for _ in 0..nsat {
        if i + 22 + np > rtcm.len * 8 {
            break;
        }
        let prn = getbitu(&rtcm.buff, i, np) as i32 + offp;
        i += np;
        let hrclk = getbits(&rtcm.buff, i, 22) as f64 * 1E-4;
        i += 22;
        let sat = satno_of(sys, prn);
        if sat == 0 {
            continue;
        }
        let ssr = &mut rtcm.ssr[(sat - 1) as usize];
        ssr.vendor = SSR_VENDOR_RTCM;
        ssr.t0[2] = rtcm.time;
        ssr.udi[2] = udint;
        ssr.iod[2] = iod;
        ssr.hrclk = hrclk;
        ssr.update = 1;
    }
    if sync != 0 {
        0
    } else {
        10
    }
}

/// fidelity: decode_ssr7_head for RTCM SSR subtype 0
fn decode_ssr7_head(
    rtcm: &mut Rtcm,
    sys: i32,
    subtype: i32,
) -> Option<(usize, i32, i32, f64, i32)> {
    let base = 24 + 12;
    let ns = if subtype == 0 && sys == crate::ephdec::SYS_QZS {
        4
    } else {
        6
    };
    let need = if subtype == 0 {
        if sys == crate::ephdec::SYS_GLO {
            54
        } else {
            51 + ns
        }
    } else {
        3 + 8 + 51 + ns
    };
    if base + need > rtcm.len * 8 {
        return None;
    }
    let mut i = decode_ssr_epoch(rtcm, sys, subtype);
    let udi = getbitu(&rtcm.buff, i, 4) as usize;
    i += 4;
    let sync = getbitu(&rtcm.buff, i, 1) as i32;
    i += 1;
    let iod = getbitu(&rtcm.buff, i, 4) as i32;
    i += 4 + 16 + 4;
    let _dispe = getbitu(&rtcm.buff, i, 1);
    i += 1;
    let _mw = getbitu(&rtcm.buff, i, 1);
    i += 1;
    let nsat = getbitu(&rtcm.buff, i, ns) as i32;
    i += ns;
    Some((i, sync, iod, SSRUDINT[udi], nsat))
}

fn ssr7_layout(sys: i32) -> Option<(usize, i32, &'static [u8; 32])> {
    use crate::ephdec::*;
    match sys {
        SYS_GPS => Some((6, 0, &SSR_SIG_GPS)),
        SYS_GLO => Some((5, 0, &SSR_SIG_GLO)),
        SYS_GAL => Some((6, 0, &SSR_SIG_GAL)),
        SYS_QZS => Some((4, 192, &SSR_SIG_QZS)),
        SYS_CMP => Some((6, 1, &SSR_SIG_CMP)),
        _ => None,
    }
}

/// fidelity: decode_ssr7 — RTCM SSR phase biases
pub fn decode_ssr7(rtcm: &mut Rtcm, sys: i32) -> i32 {
    decode_ssr7_sub(rtcm, sys, 0)
}

fn decode_ssr7_sub(rtcm: &mut Rtcm, sys: i32, subtype: i32) -> i32 {
    let Some((mut i, sync, iod, udint, nsat)) = decode_ssr7_head(rtcm, sys, subtype) else {
        return -1;
    };
    let Some((mut np, mut offp, sigs)) = ssr7_layout(sys) else {
        return if sync != 0 { 0 } else { 10 };
    };
    if subtype > 0 {
        np = 6;
        if sys == crate::ephdec::SYS_CMP {
            offp = 0;
        } else if sys == crate::ephdec::SYS_SBS {
            offp = 119;
        }
    }
    for _ in 0..nsat {
        if i + 5 + 17 + np > rtcm.len * 8 {
            break;
        }
        let prn = getbitu(&rtcm.buff, i, np) as i32 + offp;
        i += np;
        let nbias = getbitu(&rtcm.buff, i, 5) as usize;
        i += 5;
        let yaw_ang = getbitu(&rtcm.buff, i, 9) as i32;
        i += 9;
        let yaw_rate = getbits(&rtcm.buff, i, 8) as i32;
        i += 8;
        let mut pbias = [0.0f64; MAXCODE];
        let mut stdpb = [0.0f32; MAXCODE];
        let mut vpbias = [0i32; MAXCODE];
        let mut discnt = [0i32; MAXCODE];
        for _ in 0..nbias {
            if i + if subtype == 0 { 49 } else { 32 } > rtcm.len * 8 {
                break;
            }
            let mode = getbitu(&rtcm.buff, i, 5) as usize;
            i += 5;
            let _sii = getbitu(&rtcm.buff, i, 1);
            i += 1;
            let _swl = getbitu(&rtcm.buff, i, 2);
            i += 2;
            let sdc = getbitu(&rtcm.buff, i, 4) as i32;
            i += 4;
            let bias = getbits(&rtcm.buff, i, 20) as f64;
            i += 20;
            let std = if subtype == 0 {
                let v = getbitu(&rtcm.buff, i, 17) as f64;
                i += 17;
                v
            } else {
                0.0
            };
            let code = sigs[mode];
            if code != 0 {
                let idx = (code - 1) as usize;
                pbias[idx] = bias * 0.0001;
                stdpb[idx] = (std * 0.0001) as f32;
                discnt[idx] = sdc;
                vpbias[idx] = 1;
            }
        }
        let sat = satno_of(sys, prn);
        if sat == 0 {
            continue;
        }
        let ssr = &mut rtcm.ssr[(sat - 1) as usize];
        ssr.vendor = SSR_VENDOR_RTCM;
        ssr.t0[5] = rtcm.time;
        ssr.udi[5] = udint;
        ssr.iod[5] = iod;
        ssr.yaw_ang = yaw_ang as f64 / 256.0 * 180.0;
        ssr.yaw_rate = yaw_rate as f64 / 8192.0 * 180.0;
        ssr.pbias = pbias;
        ssr.stdpb = stdpb;
        ssr.vpbias = vpbias;
        ssr.discnt = discnt;
    }
    if sync != 0 {
        0
    } else {
        10
    }
}

/// fidelity: decode_type4076 — proprietary IGS SSR subtype dispatch.
/// All upstream type4076 SSR1-7 subtype mappings are implemented, including the
/// upstream SBS SSR7 no-decode quirk.
pub fn decode_type4076(rtcm: &mut Rtcm) -> i32 {
    let mut i = 24 + 12;
    if i + 3 + 8 >= rtcm.len * 8 {
        return -1;
    }
    let _ver = getbitu(&rtcm.buff, i, 3);
    i += 3;
    let subtype = getbitu(&rtcm.buff, i, 8) as i32;
    use crate::ephdec::*;
    match subtype {
        21 => decode_ssr1_sub(rtcm, SYS_GPS, subtype),
        22 => decode_ssr2_sub(rtcm, SYS_GPS, subtype),
        23 => decode_ssr4_sub(rtcm, SYS_GPS, subtype),
        24 => decode_ssr6_sub(rtcm, SYS_GPS, subtype),
        25 => decode_ssr3_sub(rtcm, SYS_GPS, subtype),
        26 => decode_ssr7_sub(rtcm, SYS_GPS, subtype),
        27 => decode_ssr5_sub(rtcm, SYS_GPS, subtype),
        41 => decode_ssr1_sub(rtcm, SYS_GLO, subtype),
        42 => decode_ssr2_sub(rtcm, SYS_GLO, subtype),
        43 => decode_ssr4_sub(rtcm, SYS_GLO, subtype),
        44 => decode_ssr6_sub(rtcm, SYS_GLO, subtype),
        45 => decode_ssr3_sub(rtcm, SYS_GLO, subtype),
        46 => decode_ssr7_sub(rtcm, SYS_GLO, subtype),
        47 => decode_ssr5_sub(rtcm, SYS_GLO, subtype),
        61 => decode_ssr1_sub(rtcm, SYS_GAL, subtype),
        62 => decode_ssr2_sub(rtcm, SYS_GAL, subtype),
        63 => decode_ssr4_sub(rtcm, SYS_GAL, subtype),
        64 => decode_ssr6_sub(rtcm, SYS_GAL, subtype),
        65 => decode_ssr3_sub(rtcm, SYS_GAL, subtype),
        66 => decode_ssr7_sub(rtcm, SYS_GAL, subtype),
        67 => decode_ssr5_sub(rtcm, SYS_GAL, subtype),
        81 => decode_ssr1_sub(rtcm, SYS_QZS, subtype),
        82 => decode_ssr2_sub(rtcm, SYS_QZS, subtype),
        83 => decode_ssr4_sub(rtcm, SYS_QZS, subtype),
        84 => decode_ssr6_sub(rtcm, SYS_QZS, subtype),
        85 => decode_ssr3_sub(rtcm, SYS_QZS, subtype),
        86 => decode_ssr7_sub(rtcm, SYS_QZS, subtype),
        87 => decode_ssr5_sub(rtcm, SYS_QZS, subtype),
        101 => decode_ssr1_sub(rtcm, SYS_CMP, subtype),
        102 => decode_ssr2_sub(rtcm, SYS_CMP, subtype),
        103 => decode_ssr4_sub(rtcm, SYS_CMP, subtype),
        104 => decode_ssr6_sub(rtcm, SYS_CMP, subtype),
        105 => decode_ssr3_sub(rtcm, SYS_CMP, subtype),
        106 => decode_ssr7_sub(rtcm, SYS_CMP, subtype),
        107 => decode_ssr5_sub(rtcm, SYS_CMP, subtype),
        121 => decode_ssr1_sub(rtcm, SYS_SBS, subtype),
        122 => decode_ssr2_sub(rtcm, SYS_SBS, subtype),
        123 => decode_ssr4_sub(rtcm, SYS_SBS, subtype),
        124 => decode_ssr6_sub(rtcm, SYS_SBS, subtype),
        125 => decode_ssr3_sub(rtcm, SYS_SBS, subtype),
        126 => decode_ssr7_sub(rtcm, SYS_SBS, subtype),
        127 => decode_ssr5_sub(rtcm, SYS_SBS, subtype),
        _ => 0,
    }
}
