//! MADOCA-PPP L6D ionospheric correction constraints.
//! fidelity: src/pos/mrtk_ppp_iono.c const_iono_corr

use mrtk_core::coord::{covenu, ecef2pos};
use mrtk_core::time::Gtime;
use mrtk_io::rinex_obs::Obs;
use mrtk_nav::pppiono::PppIonoCorr;
use mrtk_nav::satpos::{satsys, NavSys};

use crate::ppp::{ii, NX};

pub const MIONO_MAX_AGE: f64 = 300.0;
pub const IONO_REJ_STD: f64 = 1.0;
pub const IONO_COV_RATIO: f64 = 1.0;
pub const IONO_THRE_H: f64 = 2.0;
pub const IONO_THRE_V: f64 = 3.0;

/// virtual measurement rows produced by upstream const_iono_corr. `h` uses the
/// same row-major `row * NX + state` layout as the upstream H pointer segment.
#[derive(Clone, Debug, Default)]
pub struct IonoConstraintRows {
    pub v: Vec<f64>,
    pub h: Vec<f64>,
    pub var: Vec<f64>,
    /// per-system mean correction/state offset in upstream loop order GPS/GLO/GAL/QZS
    pub bsys: [f64; 4],
}

impl IonoConstraintRows {
    pub fn nv(&self) -> usize {
        self.v.len()
    }
}

fn sqrt_or_zero(x: f64) -> f64 {
    if x <= 0.0 || x.is_nan() {
        0.0
    } else {
        x.sqrt()
    }
}

fn pppopt_value(pppopt: &str, key: &str) -> Option<f64> {
    let start = pppopt.find(key)? + key.len();
    let bytes = pppopt.as_bytes();
    let mut i = start;
    // scanf %lf skips whitespace between '=' and the numeric conversion
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let num_start = i;
    if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
        i += 1;
    }
    let digits_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let mut digits = i - digits_start;
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let frac_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        digits += i - frac_start;
    }
    if digits == 0 {
        return None;
    }
    let mantissa_end = i;
    if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
        let mut j = i + 1;
        if j < bytes.len() && matches!(bytes[j], b'+' | b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        } else {
            i = mantissa_end;
        }
    }
    pppopt[num_start..i].parse().ok()
}

fn correction_age(time: Gtime, t0_sec: i64) -> f64 {
    ((time.sec - t0_sec) as f64 + time.frac).abs()
}

/// fidelity: const_iono_corr. `azel` is trace-only upstream and therefore not
/// part of this behavioral seam. Invalid/excluded/stale corrections are skipped;
/// BDS/IRN/SBAS do not participate in the system-bias systems.
pub fn const_iono_corr(
    obs: &[&Obs],
    corr: Option<&PppIonoCorr>,
    exc: &[bool],
    rr: &[f64; 3],
    x: &[f64],
    prev_qr: &[f64; 6],
    pppopt: &str,
) -> IonoConstraintRows {
    let mut out = IonoConstraintRows::default();
    let Some(corr) = corr else {
        return out;
    };
    if obs.is_empty() {
        return out;
    }
    let rejstd = pppopt_value(pppopt, "-IONOCORR_REJ_STD=").unwrap_or(IONO_REJ_STD);
    let covratio = pppopt_value(pppopt, "-IONOCORR_COV_RATIO=").unwrap_or(IONO_COV_RATIO);
    let thre_h = pppopt_value(pppopt, "-IONOCORR_THRE_H=").unwrap_or(IONO_THRE_H);
    let thre_v = pppopt_value(pppopt, "-IONOCORR_THRE_V=").unwrap_or(IONO_THRE_V);

    let pos = ecef2pos(rr);
    let mut p = [0.0; 9];
    p[0] = prev_qr[0];
    p[4] = prev_qr[1];
    p[8] = prev_qr[2];
    p[1] = prev_qr[3];
    p[3] = prev_qr[3];
    p[5] = prev_qr[4];
    p[7] = prev_qr[4];
    p[2] = prev_qr[5];
    p[6] = prev_qr[5];
    let q = covenu(&pos, &p);
    let sd_h = sqrt_or_zero(q[0] + q[4]);
    let sd_v = sqrt_or_zero(q[8]);
    if sd_h != 0.0 && sd_v != 0.0 && sd_h < thre_h && sd_v < thre_v {
        return out;
    }

    let time = obs[0].time;
    let sys_order = [NavSys::Gps, NavSys::Glo, NavSys::Gal, NavSys::Qzs];
    for (s, wanted) in sys_order.iter().enumerate() {
        let mut ave = 0.0;
        let mut ns = 0usize;
        for (i, o) in obs.iter().enumerate() {
            let sat = o.sat;
            if satsys(sat).0 != *wanted {
                continue;
            }
            if sat <= 0 {
                continue;
            }
            let idx = (sat - 1) as usize;
            if idx >= corr.t0.len()
                || idx >= corr.dly.len()
                || idx >= corr.std.len()
                || corr.t0[idx] == 0
            {
                continue;
            }
            if exc.get(i).copied().unwrap_or(true) {
                continue;
            }
            if correction_age(time, corr.t0[idx]) > MIONO_MAX_AGE {
                continue;
            }
            if corr.std[idx] > rejstd {
                continue;
            }
            ave += corr.dly[idx] - x[ii(sat)];
            ns += 1;
        }
        if ns > 0 {
            out.bsys[s] = ave / ns as f64;
        }
    }

    for (i, o) in obs.iter().enumerate() {
        let sat = o.sat;
        if sat <= 0 {
            continue;
        }
        let idx = (sat - 1) as usize;
        if idx >= corr.t0.len()
            || idx >= corr.dly.len()
            || idx >= corr.std.len()
            || corr.t0[idx] == 0
        {
            continue;
        }
        let s = match satsys(sat).0 {
            NavSys::Gps => 0,
            NavSys::Glo => 1,
            NavSys::Gal => 2,
            NavSys::Qzs => 3,
            _ => continue,
        };
        if exc.get(i).copied().unwrap_or(true) {
            continue;
        }
        if correction_age(time, corr.t0[idx]) > MIONO_MAX_AGE {
            continue;
        }
        let std = corr.std[idx];
        if std > rejstd {
            continue;
        }
        let j = ii(sat);
        let row = out.v.len();
        out.v.push(corr.dly[idx] - x[j] - out.bsys[s]);
        out.h.resize((row + 1) * NX, 0.0);
        out.h[j + row * NX] = 1.0;
        out.var.push(std * std * covratio);
    }
    out
}
