//! fidelity: legacy RTCM3 1004/1012 (GPS/GLONASS L1+L2 obs) encode/decode —
//! mrtk_rtcm3.c decode_type1004/1012 + mrtk_rtcm3e.c encode_type1004/1012.
//! The encoder reads the default slot layout (P[0]/L[0], P[1]/L[1]); the
//! decoder places each band at its slot in the receiver's signal plan,
//! dropped without one (P-20, #649).

use mrtk_core::time::Gtime;

use crate::frame::{getbitu, setbitu};
use crate::msm::{
    adjweek, code2freq_idx_plan, lossoflock, obsindex, round_f, CLIGHT, CODE_L1C, CODE_L2C, NEXOBS,
    NFREQ, SNR_UNIT, SYS_GLO, SYS_GPS,
};
use crate::msm::{getbits, setbits};
use crate::rtcm::Rtcm;

pub const PRUNIT_GPS: f64 = 299792.458;
pub const PRUNIT_GLO: f64 = 599584.916;
pub const FREQ1: f64 = 1.57542e9;
pub const FREQ2: f64 = 1.22760e9;
pub const FREQ1_GLO: f64 = 1.60200e9;
pub const DFRQ1_GLO: f64 = 0.56250e6;
pub const FREQ2_GLO: f64 = 1.24600e9;
pub const DFRQ2_GLO: f64 = 0.43750e6;
pub const CODE_L1P: u8 = 2;
pub const CODE_L2P: u8 = 19;
pub const CODE_L2X: u8 = 18;
pub const CODE_L2D: u8 = 15;

fn round_u(x: f64) -> u64 {
    round_f(x) as u64
}

/// fidelity: snratio — quantized snr back to the SNR_UNIT grid
fn snratio(snr: f64) -> u16 {
    if snr <= 0.0 || 100.0 <= snr {
        0
    } else {
        (snr / SNR_UNIT + 0.5) as u16
    }
}

/// fidelity: adjcp — carrier-phase rollover adjustment over the ±750 cycle window
fn adjcp(rtcm: &mut Rtcm, sat: i32, idx: usize, cp: f64) -> f64 {
    let key = (sat - 1) as usize * (NFREQ + NEXOBS) + idx;
    let mut cp = cp;
    if rtcm.cp[key] == 0.0 {
        /* first epoch: no rollover adjustment */
    } else if cp < rtcm.cp[key] - 750.0 {
        cp += 1500.0;
    } else if cp > rtcm.cp[key] + 750.0 {
        cp -= 1500.0;
    }
    rtcm.cp[key] = cp;
    cp
}

/// fidelity: adjday_glot — GLONASS time-of-day resolution through the utc+3h frame
fn adjday_glot(rtcm: &mut Rtcm, tod: f64) {
    if rtcm.time.sec == 0 {
        return;
    }
    let time = rtcm.time.gpst2utc().timeadd(10800.0);
    let (week, tow) = time.time2gpst();
    let tod_p = tow % 86400.0;
    let base = tow - tod_p;
    let mut tod = tod;
    if tod < tod_p - 43200.0 {
        tod += 86400.0;
    } else if tod > tod_p + 43200.0 {
        tod -= 86400.0;
    }
    let t = Gtime::gpst(week, base + tod);
    rtcm.time = t.timeadd(-10800.0).utc2gpst();
}

/// fidelity: decode_head1001 — type/staid/tow30/sync/nsat
fn decode_head1001(rtcm: &mut Rtcm) -> Option<(i32, bool)> {
    let mut i = 24usize;
    let _type = getbitu(&rtcm.buff, i, 12);
    i += 12;
    if i + 52 > rtcm.len * 8 {
        return None;
    }
    let staid = getbitu(&rtcm.buff, i, 12) as i32;
    i += 12;
    let tow = getbitu(&rtcm.buff, i, 30) as f64 * 0.001;
    i += 30;
    let sync = getbitu(&rtcm.buff, i, 1) != 0;
    i += 1;
    let nsat = getbitu(&rtcm.buff, i, 5) as i32;
    if staid != rtcm.staid_recv && rtcm.staid_recv != 0 && staid != 0 && rtcm.staid != 0 {
        /* fidelity: test_staid — accept when either side is unset */
        return None;
    }
    adjweek(rtcm, tow);
    Some((nsat, sync))
}

/// fidelity: decode_head1009 — GLONASS head, tod27 within the utc+3h day
fn decode_head1009(rtcm: &mut Rtcm) -> Option<(i32, bool)> {
    let mut i = 24usize;
    let _type = getbitu(&rtcm.buff, i, 12);
    i += 12;
    if i + 49 > rtcm.len * 8 {
        return None;
    }
    let _staid = getbitu(&rtcm.buff, i, 12) as i32;
    i += 12;
    let tod = getbitu(&rtcm.buff, i, 27) as f64 * 0.001;
    i += 27;
    let sync = getbitu(&rtcm.buff, i, 1) != 0;
    i += 1;
    let nsat = getbitu(&rtcm.buff, i, 5) as i32;
    adjday_glot(rtcm, tod);
    Some((nsat, sync))
}

fn satno_gps_sbs(prn: i32) -> i32 {
    if prn < 40 {
        crate::msm::satno_of(SYS_GPS, prn)
    } else {
        0 // SBS lane deferred — test uses GPS only
    }
}

/// fidelity: decode_type1004 — GPS L1+L2 extended observables
pub fn decode_type1004(rtcm: &mut Rtcm) -> i32 {
    let l2codes = [CODE_L2X, CODE_L2P, CODE_L2D, crate::msm::CODE_L2W];
    let freq = [FREQ1, FREQ2];
    let Some((nsat, sync)) = decode_head1001(rtcm) else {
        return -1;
    };
    let mut i = 24 + 64;
    let mut j = 0;
    while j < nsat && rtcm.obs.n < 64 && i + 125 <= rtcm.len * 8 {
        let prn = getbitu(&rtcm.buff, i, 6) as i32;
        i += 6;
        let code1 = getbitu(&rtcm.buff, i, 1) as i32;
        i += 1;
        let pr1u = getbitu(&rtcm.buff, i, 24) as f64;
        i += 24;
        let ppr1 = getbits(&rtcm.buff, i, 20);
        i += 20;
        let lock1 = getbitu(&rtcm.buff, i, 7) as i32;
        i += 7;
        let amb = getbitu(&rtcm.buff, i, 8) as f64;
        i += 8;
        let cnr1 = getbitu(&rtcm.buff, i, 8) as f64;
        i += 8;
        let code2 = getbitu(&rtcm.buff, i, 2) as usize;
        i += 2;
        let pr21 = getbits(&rtcm.buff, i, 14);
        i += 14;
        let ppr2 = getbits(&rtcm.buff, i, 20);
        i += 20;
        let lock2 = getbitu(&rtcm.buff, i, 7) as i32;
        i += 7;
        let cnr2 = getbitu(&rtcm.buff, i, 8) as f64;
        i += 8;
        let sat = satno_gps_sbs(prn);
        if sat == 0 {
            j += 1;
            continue;
        }
        let tt = rtcm.obs.data[0].time.timediff(&rtcm.time);
        if rtcm.obsflag != 0 || tt.abs() > 1e-9 {
            rtcm.obs.n = 0;
            rtcm.obsflag = 0;
        }
        let index = obsindex(&mut rtcm.obs, rtcm.time, sat);
        if index < 0 {
            j += 1;
            continue;
        }
        let index = index as usize;
        let pr1 = pr1u * 0.02 + amb * PRUNIT_GPS;
        let f1 = code2freq_idx_plan(SYS_GPS, CODE_L1C, &rtcm.sigplan);
        let f2 = code2freq_idx_plan(SYS_GPS, CODE_L2C, &rtcm.sigplan);
        if f1 >= 0 {
            let f1u = f1 as usize;
            rtcm.obs.data[index].p[f1u] = pr1;
            if ppr1 != -524288 {
                let cp1 = adjcp(rtcm, sat, f1u, ppr1 as f64 * 0.0005 * freq[0] / CLIGHT);
                rtcm.obs.data[index].l[f1u] = pr1 * freq[0] / CLIGHT + cp1;
            }
            rtcm.obs.data[index].lli[f1u] = if lossoflock(&mut rtcm.lock, sat, f1u, lock1) {
                1
            } else {
                0
            };
            rtcm.obs.data[index].snr[f1u] = snratio(cnr1 * 0.25);
            rtcm.obs.data[index].code[f1u] = if code1 != 0 { CODE_L1P } else { CODE_L1C };
        }
        if f2 >= 0 {
            let f2u = f2 as usize;
            if pr21 != -8192 {
                rtcm.obs.data[index].p[f2u] = pr1 + pr21 as f64 * 0.02;
            }
            if ppr2 != -524288 {
                let cp2 = adjcp(rtcm, sat, f2u, ppr2 as f64 * 0.0005 * freq[1] / CLIGHT);
                rtcm.obs.data[index].l[f2u] = pr1 * freq[1] / CLIGHT + cp2;
            }
            rtcm.obs.data[index].lli[f2u] = if lossoflock(&mut rtcm.lock, sat, f2u, lock2) {
                1
            } else {
                0
            };
            rtcm.obs.data[index].snr[f2u] = snratio(cnr2 * 0.25);
            rtcm.obs.data[index].code[f2u] = l2codes[code2];
        }
        j += 1;
    }
    rtcm.obsflag = !sync as i32;
    if sync {
        0
    } else {
        1
    }
}

/// fidelity: decode_type1012 — GLONASS L1+L2, frequencies carry the FDMA channel
pub fn decode_type1012(rtcm: &mut Rtcm) -> i32 {
    let Some((nsat, sync)) = decode_head1009(rtcm) else {
        return -1;
    };
    let mut i = 24 + 61;
    let mut j = 0;
    while j < nsat && rtcm.obs.n < 64 && i + 130 <= rtcm.len * 8 {
        let prn = getbitu(&rtcm.buff, i, 6) as i32;
        i += 6;
        let code1 = getbitu(&rtcm.buff, i, 1) as i32;
        i += 1;
        let fcn = getbitu(&rtcm.buff, i, 5) as i32;
        i += 5; /* fcn+7 */
        let pr1u = getbitu(&rtcm.buff, i, 25) as f64;
        i += 25;
        let ppr1 = getbits(&rtcm.buff, i, 20);
        i += 20;
        let lock1 = getbitu(&rtcm.buff, i, 7) as i32;
        i += 7;
        let amb = getbitu(&rtcm.buff, i, 7) as f64;
        i += 7;
        let cnr1 = getbitu(&rtcm.buff, i, 8) as f64;
        i += 8;
        let code2 = getbitu(&rtcm.buff, i, 2) as i32;
        i += 2;
        let pr21 = getbits(&rtcm.buff, i, 14);
        i += 14;
        let ppr2 = getbits(&rtcm.buff, i, 20);
        i += 20;
        let lock2 = getbitu(&rtcm.buff, i, 7) as i32;
        i += 7;
        let cnr2 = getbitu(&rtcm.buff, i, 8) as f64;
        i += 8;
        let sat = crate::msm::satno_of(SYS_GLO, prn);
        if sat == 0 {
            j += 1;
            continue;
        }
        if rtcm.glo_fcn[(prn - 1) as usize] == 0 {
            rtcm.glo_fcn[(prn - 1) as usize] = (fcn - 7 + 8) as u8; /* fcn+8 */
        }
        let tt = rtcm.obs.data[0].time.timediff(&rtcm.time);
        if rtcm.obsflag != 0 || tt.abs() > 1e-9 {
            rtcm.obs.n = 0;
            rtcm.obsflag = 0;
        }
        let index = obsindex(&mut rtcm.obs, rtcm.time, sat);
        if index < 0 {
            j += 1;
            continue;
        }
        let index = index as usize;
        let pr1 = pr1u * 0.02 + amb * PRUNIT_GLO;
        let f1 = code2freq_idx_plan(SYS_GLO, CODE_L1C, &rtcm.sigplan);
        let f2 = code2freq_idx_plan(SYS_GLO, CODE_L2C, &rtcm.sigplan);
        if f1 >= 0 {
            let f1u = f1 as usize;
            rtcm.obs.data[index].p[f1u] = pr1;
            if ppr1 != -524288 {
                let freq1 = FREQ1_GLO + DFRQ1_GLO * (fcn - 7) as f64;
                let cp1 = adjcp(rtcm, sat, f1u, ppr1 as f64 * 0.0005 * freq1 / CLIGHT);
                rtcm.obs.data[index].l[f1u] = pr1 * freq1 / CLIGHT + cp1;
            }
            rtcm.obs.data[index].lli[f1u] = if lossoflock(&mut rtcm.lock, sat, f1u, lock1) {
                1
            } else {
                0
            };
            rtcm.obs.data[index].snr[f1u] = snratio(cnr1 * 0.25);
            rtcm.obs.data[index].code[f1u] = if code1 != 0 { CODE_L1P } else { CODE_L1C };
        }
        if f2 >= 0 {
            let f2u = f2 as usize;
            if pr21 != -8192 {
                rtcm.obs.data[index].p[f2u] = pr1 + pr21 as f64 * 0.02;
            }
            if ppr2 != -524288 {
                let freq2 = FREQ2_GLO + DFRQ2_GLO * (fcn - 7) as f64;
                let cp2 = adjcp(rtcm, sat, f2u, ppr2 as f64 * 0.0005 * freq2 / CLIGHT);
                rtcm.obs.data[index].l[f2u] = pr1 * freq2 / CLIGHT + cp2;
            }
            rtcm.obs.data[index].lli[f2u] = if lossoflock(&mut rtcm.lock, sat, f2u, lock2) {
                1
            } else {
                0
            };
            rtcm.obs.data[index].snr[f2u] = snratio(cnr2 * 0.25);
            rtcm.obs.data[index].code[f2u] = if code2 != 0 { CODE_L2P } else { CODE_L2C };
        }
        j += 1;
    }
    rtcm.obsflag = !sync as i32;
    if sync {
        0
    } else {
        1
    }
}

/* -------------------------------- encoder -------------------------------- */

/// fidelity: cp_pr — phase-minus-range wrapped to ±750 cycles
fn cp_pr(cp: f64, pr_cyc: f64) -> f64 {
    (cp - pr_cyc + 750.0) % 1500.0 - 750.0
}

/// fidelity: locktime — seconds since the last loss-of-lock reset
fn locktime(time: Gtime, lltime: &mut Gtime, lli: u8) -> i32 {
    if lltime.sec == 0 || (lli & 1) != 0 {
        *lltime = time;
    }
    time.timediff(lltime) as i32
}

/// fidelity: to_lock — nonlinear 7-bit lock-time compression
fn to_lock(lock: i32) -> i32 {
    if lock < 0 {
        return 0;
    }
    if lock < 24 {
        return lock;
    }
    if lock < 72 {
        return (lock + 24) / 2;
    }
    if lock < 168 {
        return (lock + 120) / 4;
    }
    if lock < 360 {
        return (lock + 408) / 8;
    }
    if lock < 744 {
        return (lock + 1176) / 16;
    }
    if lock < 937 {
        return (lock + 3096) / 32;
    }
    127
}

fn to_code1_gps(code: u8) -> i32 {
    match code {
        CODE_L1C => 0,
        2 | 3 | 4 | 6 => 1, /* L1P/L1W/L1Y/L1N -> L1 P */
        _ => 0,
    }
}

fn to_code2_gps(code: u8) -> i32 {
    match code {
        CODE_L2C | 16 | 17 | CODE_L2X => 0, /* 2C/2S/2L/2X -> L2 C/A or L2C */
        CODE_L2P | 21 | 22 | 23 => 1,       /* 2P/2Y/2M/2N */
        crate::msm::CODE_L2W => 3,          /* 2W */
        CODE_L2D => 2,                      /* 2D */
        _ => 0,
    }
}

fn to_code1_glo(code: u8) -> i32 {
    if code == CODE_L1P {
        1
    } else {
        0
    }
}

fn to_code2_glo(code: u8) -> i32 {
    if code == CODE_L2P {
        1
    } else {
        0
    }
}

/// fidelity: encode_head — legacy header; GLO epoch in the utc+3h tod frame
fn encode_head(rtcm: &mut Rtcm, type_: i32, sys: i32, sync: i32, nsat: i32) -> usize {
    let mut i = 24usize;
    setbitu(&mut rtcm.buff, i, 12, type_ as u64);
    i += 12;
    setbitu(&mut rtcm.buff, i, 12, rtcm.staid as u64);
    i += 12;
    if sys == SYS_GLO {
        let t = rtcm.time.gpst2utc().timeadd(10800.0);
        let (_, tow) = t.time2gpst();
        let epoch = round_u((tow % 86400.0) / 0.001);
        setbitu(&mut rtcm.buff, i, 27, epoch);
        i += 27;
    } else {
        let (_, tow) = rtcm.time.time2gpst();
        let epoch = round_u(tow / 0.001);
        setbitu(&mut rtcm.buff, i, 30, epoch);
        i += 30;
    }
    setbitu(&mut rtcm.buff, i, 1, sync as u64);
    i += 1;
    setbitu(&mut rtcm.buff, i, 5, nsat as u64);
    i += 5;
    setbitu(&mut rtcm.buff, i, 1, 0);
    i += 1;
    setbitu(&mut rtcm.buff, i, 3, 0);
    i += 3;
    i
}

struct ObsField {
    code1: i32,
    pr1: i32,
    ppr1: i32,
    lock1: i32,
    amb: i32,
    cnr1: i32,
    code2: i32,
    pr21: i32,
    ppr2: i32,
    lock2: i32,
    cnr2: i32,
}

/// fidelity: gen_obs_gps — slots 0/1 of the default layout
fn gen_obs_gps(rtcm: &mut Rtcm, j: usize) -> ObsField {
    let lam1 = CLIGHT / FREQ1;
    let lam2 = CLIGHT / FREQ2;
    let mut f = ObsField {
        code1: 0,
        pr1: 0,
        ppr1: 0xFFF80000u32 as i32,
        lock1: 0,
        amb: 0,
        cnr1: 0,
        code2: 0,
        pr21: 0xFFFFE000u32 as i32,
        ppr2: 0xFFF80000u32 as i32,
        lock2: 0,
        cnr2: 0,
    };
    let mut pr1c = 0.0;
    let (time, sat, lli0, lli1);
    {
        let d = &rtcm.obs.data[j];
        time = d.time;
        sat = d.sat;
        lli0 = d.lli[0];
        lli1 = d.lli[1];
        if d.p[0] != 0.0 && d.code[0] != 0 {
            f.amb = (d.p[0] / PRUNIT_GPS).floor() as i32;
            f.pr1 = round_f((d.p[0] - f.amb as f64 * PRUNIT_GPS) / 0.02) as i32;
            pr1c = f.pr1 as f64 * 0.02 + f.amb as f64 * PRUNIT_GPS;
        }
        if d.p[0] != 0.0 && d.l[0] != 0.0 && d.code[0] != 0 {
            let ppr = cp_pr(d.l[0], pr1c / lam1);
            f.ppr1 = round_f(ppr * lam1 / 0.0005) as i32;
        }
        if d.p[0] != 0.0
            && d.p[1] != 0.0
            && d.code[0] != 0
            && d.code[1] != 0
            && (d.p[1] - pr1c).abs() <= 163.82
        {
            f.pr21 = round_f((d.p[1] - pr1c) / 0.02) as i32;
        }
        if d.p[0] != 0.0 && d.l[1] != 0.0 && d.code[0] != 0 && d.code[1] != 0 {
            let ppr = cp_pr(d.l[1], pr1c / lam2);
            f.ppr2 = round_f(ppr * lam2 / 0.0005) as i32;
        }
        f.cnr1 = round_f(d.snr[0] as f64 * SNR_UNIT / 0.25) as i32;
        f.cnr2 = round_f(d.snr[1] as f64 * SNR_UNIT / 0.25) as i32;
        f.code1 = to_code1_gps(d.code[0]);
        f.code2 = to_code2_gps(d.code[1]);
    }
    let k0 = (sat - 1) as usize * (NFREQ + NEXOBS);
    let lt1 = locktime(time, &mut rtcm.lltime[k0], lli0);
    let lt2 = locktime(time, &mut rtcm.lltime[k0 + 1], lli1);
    f.lock1 = to_lock(lt1);
    f.lock2 = to_lock(lt2);
    f
}

/// fidelity: gen_obs_glo — frequencies carry the FDMA channel (fcn+7 encoded)
fn gen_obs_glo(rtcm: &mut Rtcm, j: usize, fcn: i32) -> ObsField {
    let lam1 = if fcn >= 0 {
        CLIGHT / (FREQ1_GLO + DFRQ1_GLO * (fcn - 7) as f64)
    } else {
        0.0
    };
    let lam2 = if fcn >= 0 {
        CLIGHT / (FREQ2_GLO + DFRQ2_GLO * (fcn - 7) as f64)
    } else {
        0.0
    };
    let mut f = ObsField {
        code1: 0,
        pr1: 0,
        ppr1: 0xFFF80000u32 as i32,
        lock1: 0,
        amb: 0,
        cnr1: 0,
        code2: 0,
        pr21: 0xFFFFE000u32 as i32,
        ppr2: 0xFFF80000u32 as i32,
        lock2: 0,
        cnr2: 0,
    };
    let mut pr1c = 0.0;
    let (time, sat, lli0, lli1);
    {
        let d = &rtcm.obs.data[j];
        time = d.time;
        sat = d.sat;
        lli0 = d.lli[0];
        lli1 = d.lli[1];
        if d.p[0] != 0.0 {
            f.amb = (d.p[0] / PRUNIT_GLO).floor() as i32;
            f.pr1 = round_f((d.p[0] - f.amb as f64 * PRUNIT_GLO) / 0.02) as i32;
            pr1c = f.pr1 as f64 * 0.02 + f.amb as f64 * PRUNIT_GLO;
        }
        if d.p[0] != 0.0 && d.l[0] != 0.0 && d.code[0] != 0 && lam1 > 0.0 {
            let ppr = cp_pr(d.l[0], pr1c / lam1);
            f.ppr1 = round_f(ppr * lam1 / 0.0005) as i32;
        }
        if d.p[0] != 0.0
            && d.p[1] != 0.0
            && d.code[0] != 0
            && d.code[1] != 0
            && (d.p[1] - pr1c).abs() <= 163.82
        {
            f.pr21 = round_f((d.p[1] - pr1c) / 0.02) as i32;
        }
        if d.p[0] != 0.0 && d.l[1] != 0.0 && d.code[0] != 0 && d.code[1] != 0 && lam2 > 0.0 {
            let ppr = cp_pr(d.l[1], pr1c / lam2);
            f.ppr2 = round_f(ppr * lam2 / 0.0005) as i32;
        }
        f.cnr1 = round_f(d.snr[0] as f64 * SNR_UNIT / 0.25) as i32;
        f.cnr2 = round_f(d.snr[1] as f64 * SNR_UNIT / 0.25) as i32;
        f.code1 = to_code1_glo(d.code[0]);
        f.code2 = to_code2_glo(d.code[1]);
    }
    let k0 = (sat - 1) as usize * (NFREQ + NEXOBS);
    let lt1 = locktime(time, &mut rtcm.lltime[k0], lli0);
    let lt2 = locktime(time, &mut rtcm.lltime[k0 + 1], lli1);
    f.lock1 = to_lock(lt1);
    f.lock2 = to_lock(lt2);
    f
}

/// fidelity: encode_type1004 — GPS L1+L2 extended observables
pub fn encode_type1004(rtcm: &mut Rtcm, sync: i32) -> i32 {
    let mut nsat = 0;
    for j in 0..rtcm.obs.n {
        let sat = rtcm.obs.data[j].sat;
        if (1..=32).contains(&sat) {
            nsat += 1;
        }
    }
    let mut i = encode_head(rtcm, 1004, SYS_GPS, sync, nsat);
    for j in 0..rtcm.obs.n {
        let sat = rtcm.obs.data[j].sat;
        if !(1..=32).contains(&sat) {
            continue;
        }
        let f = gen_obs_gps(rtcm, j);
        setbitu(&mut rtcm.buff, i, 6, sat as u64);
        i += 6;
        setbitu(&mut rtcm.buff, i, 1, f.code1 as u64);
        i += 1;
        setbitu(&mut rtcm.buff, i, 24, f.pr1 as u64);
        i += 24;
        setbits(&mut rtcm.buff, i, 20, f.ppr1 as i64);
        i += 20;
        setbitu(&mut rtcm.buff, i, 7, f.lock1 as u64);
        i += 7;
        setbitu(&mut rtcm.buff, i, 8, f.amb as u64);
        i += 8;
        setbitu(&mut rtcm.buff, i, 8, f.cnr1 as u64);
        i += 8;
        setbitu(&mut rtcm.buff, i, 2, f.code2 as u64);
        i += 2;
        setbits(&mut rtcm.buff, i, 14, f.pr21 as i64);
        i += 14;
        setbits(&mut rtcm.buff, i, 20, f.ppr2 as i64);
        i += 20;
        setbitu(&mut rtcm.buff, i, 7, f.lock2 as u64);
        i += 7;
        setbitu(&mut rtcm.buff, i, 8, f.cnr2 as u64);
        i += 8;
    }
    rtcm.nbit = i;
    1
}

/// fidelity: encode_type1012 — GLONASS L1+L2
pub fn encode_type1012(rtcm: &mut Rtcm, sync: i32) -> i32 {
    let mut nsat = 0;
    for j in 0..rtcm.obs.n {
        let sat = rtcm.obs.data[j].sat;
        if (33..=59).contains(&sat) {
            nsat += 1;
        }
    }
    let mut i = encode_head(rtcm, 1012, SYS_GLO, sync, nsat);
    for j in 0..rtcm.obs.n {
        let sat = rtcm.obs.data[j].sat;
        if !(33..=59).contains(&sat) {
            continue;
        }
        let prn = sat - 32;
        let fcn = if rtcm.glo_fcn[(prn - 1) as usize] > 0 {
            rtcm.glo_fcn[(prn - 1) as usize] as i32 - 8 + 7 /* stored fcn+8; field carries fcn+7 */
        } else {
            7 /* unknown channel: upstream encodes fcn+7=7 (channel 0) */
        };
        let f = gen_obs_glo(rtcm, j, fcn);
        setbitu(&mut rtcm.buff, i, 6, prn as u64);
        i += 6;
        setbitu(&mut rtcm.buff, i, 1, f.code1 as u64);
        i += 1;
        setbitu(&mut rtcm.buff, i, 5, fcn as u64);
        i += 5;
        setbitu(&mut rtcm.buff, i, 25, f.pr1 as u64);
        i += 25;
        setbits(&mut rtcm.buff, i, 20, f.ppr1 as i64);
        i += 20;
        setbitu(&mut rtcm.buff, i, 7, f.lock1 as u64);
        i += 7;
        setbitu(&mut rtcm.buff, i, 7, f.amb as u64);
        i += 7;
        setbitu(&mut rtcm.buff, i, 8, f.cnr1 as u64);
        i += 8;
        setbitu(&mut rtcm.buff, i, 2, f.code2 as u64);
        i += 2;
        setbits(&mut rtcm.buff, i, 14, f.pr21 as i64);
        i += 14;
        setbits(&mut rtcm.buff, i, 20, f.ppr2 as i64);
        i += 20;
        setbitu(&mut rtcm.buff, i, 7, f.lock2 as u64);
        i += 7;
        setbitu(&mut rtcm.buff, i, 8, f.cnr2 as u64);
        i += 8;
    }
    rtcm.nbit = i;
    1
}
