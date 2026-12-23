//! fidelity: src/pos/mrtk_ppp_iono.c — MADOCA-PPP L6D ionospheric correction
//! store and area selection. Regions are lazily allocated on first decode
//! (upstream #331 pointer semantics — here Option<Box>), overwritten in place
//! afterwards, invalid regions kept but never selected.

use mrtk_core::coord::{ecef2pos, pos2ecef};

pub const MIONO_MAX_RID: usize = 256;
pub const MIONO_MAX_ANUM: usize = 32;
/// upstream MAXSAT dimension of the correction tables (all constellations)
pub const MIONO_MAXSAT: usize = 255;

const D2R: f64 = std::f64::consts::PI / 180.0;
const R2D: f64 = 180.0 / std::f64::consts::PI;
const FREQ1: f64 = 1.57542e9;

#[derive(Clone, Copy, Debug, Default)]
pub struct MionoSat {
    pub t0_time: i64, // correction time (gps seconds; 0 = none)
    pub sqi: i32,     // SSR STEC quality indicator
    pub coef: [f64; 6],
}

#[derive(Clone, Debug)]
pub struct MionoArea {
    pub avalid: bool,
    pub sid: i32, // shape id {0 rectangle, else circle}
    pub type_: i32,
    pub ref_: [f64; 2], // reference point lat/lon deg
    pub span: [f64; 2], // rect lat/lon span or circle radius km
    pub sat: Vec<MionoSat>,
}

impl Default for MionoArea {
    fn default() -> Self {
        MionoArea {
            avalid: false,
            sid: 0,
            type_: 0,
            ref_: [0.0; 2],
            span: [0.0; 2],
            sat: vec![MionoSat::default(); MIONO_MAXSAT],
        }
    }
}

#[derive(Clone, Debug)]
pub struct MionoRegion {
    pub rvalid: bool,
    pub ralert: bool,
    pub narea: i32,
    pub area: Vec<MionoArea>,
}

impl Default for MionoRegion {
    fn default() -> Self {
        MionoRegion {
            rvalid: false,
            ralert: false,
            narea: 0,
            area: vec![MionoArea::default(); MIONO_MAX_ANUM],
        }
    }
}

#[derive(Clone, Debug)]
pub struct PppIonoCorr {
    pub t0: Vec<i64>,
    pub dly: Vec<f64>,
    pub std: Vec<f64>,
}

impl Default for PppIonoCorr {
    fn default() -> Self {
        // upstream allocates the MAXSAT correction table with nav_t/pppiono_t;
        // an empty Vec here would not represent a valid correction store
        PppIonoCorr {
            t0: vec![0; MIONO_MAXSAT],
            dly: vec![0.0; MIONO_MAXSAT],
            std: vec![0.0; MIONO_MAXSAT],
        }
    }
}

/// fidelity: pppiono_t — correction + lazily-allocated region table
#[derive(Clone, Debug)]
pub struct PppIono {
    pub corr: PppIonoCorr,
    pub re: Vec<Option<Box<MionoRegion>>>,
    pub rid: i32,
    pub anum: i32,
    pub valid: bool,
}

impl Default for PppIono {
    fn default() -> Self {
        PppIono {
            corr: PppIonoCorr::default(),
            re: std::iter::repeat_with(|| None)
                .take(MIONO_MAX_RID)
                .collect(),
            rid: 0,
            anum: 0,
            valid: false,
        }
    }
}

/// fidelity: pppiono_set_region — first decode allocates, later decodes overwrite
/// the same block in place; out-of-range ids refused. Returns 1 stored / 0 refused.
pub fn pppiono_set_region(p: &mut PppIono, rid: i32, region: &MionoRegion) -> i32 {
    if rid < 0 || rid as usize >= MIONO_MAX_RID {
        return 0;
    }
    let slot = &mut p.re[rid as usize];
    match slot {
        Some(existing) => **existing = region.clone(),
        None => *slot = Some(Box::new(region.clone())),
    }
    1
}

/// fidelity: miono_std_stecura — ref [1] 6.3.2.3 (5)
fn miono_std_stecura(ura: i32) -> f64 {
    if ura <= 0 || ura >= 63 {
        return 5.4665;
    }
    (3.0f64.powi((ura >> 3) & 7) * (1.0 + (ura & 7) as f64 / 4.0) - 1.0) * 1e-3
}

/// fidelity: miono_delay — L1 ionospheric delay from the STEC polynomial
/// (GPS L1 frequency; per-system sat2freq threading when the MADOCA lane activates)
fn miono_delay(sat: i32, a: &MionoArea, ll: [f64; 2]) -> f64 {
    let _ = sat;
    let freq = FREQ1;
    let c = a.sat[(sat - 1) as usize].coef;
    let fact = 40.31e16 / freq / freq;
    let mut stec = c[0];
    if a.type_ >= 1 {
        stec += c[1] * (ll[0] - a.ref_[0]) + c[2] * (ll[1] - a.ref_[1]);
    }
    if a.type_ >= 2 {
        stec += c[3] * (ll[0] - a.ref_[0]) * (ll[1] - a.ref_[1]);
    }
    if a.type_ >= 3 {
        stec += c[4] * (ll[0] - a.ref_[0]).powi(2) + c[2] * (ll[1] - a.ref_[1]).powi(2);
    }
    fact * stec
}

/// fidelity: miono_sel_area — nearest reference-point area containing the user
/// position; rectangle or circle shape test; regions invalid/alert skipped
fn miono_sel_area(p: &mut PppIono, rr: &[f64; 3], ll: [f64; 2]) -> Option<usize> {
    let mut min_dist = 1e5f64;
    let mut sel: Option<(usize, usize)> = None;
    for (i, slot) in p.re.iter().enumerate() {
        let re = match slot {
            Some(r) if r.rvalid && !r.ralert => r,
            _ => continue,
        };
        for (j, area) in re.area.iter().enumerate() {
            if !area.avalid {
                continue;
            }
            let ref_llh = [area.ref_[0] * D2R, area.ref_[1] * D2R, 0.0];
            let ref_ecef = pos2ecef(&ref_llh);
            let diff = [
                rr[0] - ref_ecef[0],
                rr[1] - ref_ecef[1],
                rr[2] - ref_ecef[2],
            ];
            let dist = (diff[0].powi(2) + diff[1].powi(2) + diff[2].powi(2)).sqrt() / 1e3;
            if dist > min_dist {
                continue;
            }
            if area.sid == 0 {
                // rectangle
                if ll[0] < area.ref_[0] - area.span[0]
                    || ll[0] > area.ref_[0] + area.span[0]
                    || ll[1] < area.ref_[1] - area.span[1]
                    || ll[1] > area.ref_[1] + area.span[1]
                {
                    continue;
                }
            } else if dist > area.span[0] {
                continue;
            }
            sel = Some((i, j));
            min_dist = dist;
        }
    }
    let (i, j) = sel?;
    p.rid = i as i32;
    p.anum = j as i32;
    Some(j)
}

/// fidelity: miono_get_corr — select the area and copy per-satellite corrections
/// returns 1 updated / 0 not updated
pub fn miono_get_corr(rr: &[f64; 3], p: &mut PppIono) -> i32 {
    if rr[0] == 0.0 && rr[1] == 0.0 && rr[2] == 0.0 {
        return 0;
    }
    let pos = ecef2pos(rr);
    let ll = [pos[0] * R2D, pos[1] * R2D];
    if miono_sel_area(p, rr, ll).is_none() {
        return 0;
    }
    let area_idx = p.anum as usize;
    let rid = p.rid as usize;
    let area = &p.re[rid].as_ref().unwrap().area[area_idx];
    for i in 0..MIONO_MAXSAT {
        if area.sat[i].t0_time == 0 {
            p.corr.t0[i] = 0;
            continue;
        }
        p.corr.t0[i] = area.sat[i].t0_time;
        p.corr.dly[i] = miono_delay(i as i32 + 1, area, ll);
        p.corr.std[i] = miono_std_stecura(area.sat[i].sqi);
    }
    1
}
