//! Embedded and file-based geoid heights. fidelity: mrtk_geoid.c — embedded EGM96
//! 1x1 deg grid, EGM96 15x15' binary grid, EGM2008 zero-inserted little-endian
//! float grids, and the fixed-width GSI Japan text grid.
static GEOID: &[u8] = include_bytes!("data/geoid_emb.bin");

fn grid(i: usize, j: usize) -> f64 {
    let off = (i * 181 + j) * 4;
    f32::from_le_bytes([GEOID[off], GEOID[off + 1], GEOID[off + 2], GEOID[off + 3]]) as f64
}

fn interpb(y: &[f64; 4], a: f64, b: f64) -> f64 {
    y[0] * (1.0 - a) * (1.0 - b) + y[1] * a * (1.0 - b) + y[2] * (1.0 - a) * b + y[3] * a * b
}

/// fidelity: geoidh_emb — embedded model at pos {lat,lon} DEGREES;
/// range {W,E,S,N} = {0,360,-90,90}, 1 deg cells, edge rows clamped (i2/j2 cap)
fn geoidh_emb_d(posd: &[f64; 2]) -> f64 {
    let lon = posd[1];
    let lat = posd[0];
    const RANGE: [f64; 4] = [0.0, 360.0, -90.0, 90.0];
    let mut a = (lon - RANGE[0]) / 1.0;
    let mut b = (lat - RANGE[2]) / 1.0;
    let i1 = a as usize;
    a -= i1 as f64;
    let i2 = if i1 < 360 { i1 + 1 } else { i1 };
    let j1 = b as usize;
    b -= j1 as f64;
    let j2 = if j1 < 180 { j1 + 1 } else { j1 };
    let y = [grid(i1, j1), grid(i2, j1), grid(i1, j2), grid(i2, j2)];
    interpb(&y, a, b)
}

/* ---- file models + model cycling (fidelity: opengeoid/closegeoid/geoidh) ---- */

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::{Mutex, OnceLock};

pub const GEOID_EMBEDDED: i32 = 0;
pub const GEOID_EGM96_M150: i32 = 1;
pub const GEOID_EGM2008_M25: i32 = 2;
pub const GEOID_EGM2008_M10: i32 = 3;
pub const GEOID_GSI2000_M15: i32 = 4;

struct GeoidState {
    fp: Option<File>,
    model: i32,
}

fn state() -> &'static Mutex<GeoidState> {
    static S: OnceLock<Mutex<GeoidState>> = OnceLock::new();
    S.get_or_init(|| {
        Mutex::new(GeoidState {
            fp: None,
            model: GEOID_EMBEDDED,
        })
    })
}

/// fidelity: closegeoid_locked — embedded fallback is the default state
fn close_locked(s: &mut GeoidState) {
    s.fp = None;
    s.model = GEOID_EMBEDDED;
}

/// fidelity: opengeoid — close any current model first; unknown models and
/// open failures leave the embedded model active
pub fn opengeoid(model: i32, file: &str) -> bool {
    let mut s = state().lock().unwrap();
    close_locked(&mut s);
    if model == GEOID_EMBEDDED {
        return true;
    }
    if ![
        GEOID_EGM96_M150,
        GEOID_EGM2008_M25,
        GEOID_EGM2008_M10,
        GEOID_GSI2000_M15,
    ]
    .contains(&model)
    {
        return false;
    }
    match File::open(file) {
        Ok(f) => {
            s.fp = Some(f);
            s.model = model;
            true
        }
        Err(_) => false,
    }
}

/// fidelity: closegeoid
pub fn closegeoid() {
    let mut s = state().lock().unwrap();
    close_locked(&mut s);
}

/// fidelity: fget2b — big-endian signed centimetres at byte offset
fn fget2b(fp: &mut File, off: u64) -> Option<f64> {
    let mut v = [0u8; 2];
    fp.seek(SeekFrom::Start(off)).ok()?;
    fp.read_exact(&mut v).ok()?;
    Some(i16::from_be_bytes(v) as f64)
}

/// fidelity: geoidh_egm96 — 15x15' grid, pos in degrees, bilinear on file nodes
fn geoidh_egm96(fp: &mut File, posd: &[f64; 2]) -> f64 {
    let lon0 = 0.0f64;
    let lat0 = 90.0f64;
    let dlon = 15.0 / 60.0;
    let dlat = -15.0 / 60.0;
    let nlon = 1440u64;
    let nlat = 721u64;
    let a_full = (posd[1] - lon0) / dlon;
    let b_full = (posd[0] - lat0) / dlat;
    let i1 = a_full as u64;
    let a = a_full - i1 as f64;
    let i2 = if i1 < nlon - 1 { i1 + 1 } else { 0 };
    let j1 = b_full as u64;
    let b = b_full - j1 as f64;
    let j2 = if j1 < nlat - 1 { j1 + 1 } else { j1 };
    let mut y = [0.0; 4];
    let offs = [
        2 * (i1 + j1 * nlon),
        2 * (i2 + j1 * nlon),
        2 * (i1 + j2 * nlon),
        2 * (i2 + j2 * nlon),
    ];
    for k in 0..4 {
        match fget2b(fp, offs[k]) {
            Some(h) => y[k] = h * 0.01,
            None => return 0.0,
        }
    }
    interpb(&y, a, b)
}

/// fidelity: fget4f — little-endian float at byte offset. upstream reads the
/// host-native float representation; the published grids and supported CI hosts
/// are little-endian.
fn fget4f(fp: &mut File, off: u64) -> Option<f64> {
    let mut v = [0u8; 4];
    fp.seek(SeekFrom::Start(off)).ok()?;
    fp.read_exact(&mut v).ok()?;
    Some(f32::from_le_bytes(v) as f64)
}

/// fidelity: geoidh_egm08 — zero-inserted EGM2008 records, bilinear file nodes.
fn geoidh_egm08(fp: &mut File, posd: &[f64; 2], model: i32) -> f64 {
    let (dlon, dlat, nlon, nlat) = if model == GEOID_EGM2008_M25 {
        (2.5 / 60.0, -2.5 / 60.0, 8640u64, 4321u64)
    } else {
        (1.0 / 60.0, -1.0 / 60.0, 21600u64, 10801u64)
    };
    let a_full = posd[1] / dlon;
    let b_full = (posd[0] - 90.0) / dlat;
    let i1 = a_full as u64;
    let a = a_full - i1 as f64;
    let i2 = if i1 < nlon - 1 { i1 + 1 } else { 0 };
    let j1 = b_full as u64;
    let b = b_full - j1 as f64;
    let j2 = if j1 < nlat - 1 { j1 + 1 } else { j1 };
    let width = nlon + 2;
    let offs = [
        4 * (i1 + j1 * width + 1),
        4 * (i2 + j1 * width + 1),
        4 * (i1 + j2 * width + 1),
        4 * (i2 + j2 * width + 1),
    ];
    let mut y = [0.0; 4];
    for k in 0..4 {
        match fget4f(fp, offs[k]) {
            Some(h) => y[k] = h,
            None => return 0.0,
        }
    }
    interpb(&y, a, b)
}

/// fidelity: fgetgsi — fixed-width 9-byte ASCII fields in 254-byte lines;
/// missing or unparsable fields are the upstream 999.0 outage sentinel.
fn fgetgsi(fp: &mut File, i: u64, j: u64) -> f64 {
    const NF: u64 = 28;
    const WF: u64 = 9;
    const NL: u64 = NF * WF + 2;
    const NR: u64 = (1201 - 1) / NF + 1;
    let off = NL + j * NR * NL + (i / NF) * NL + (i % NF) * WF;
    let mut buff = [0u8; WF as usize];
    if fp.seek(SeekFrom::Start(off)).is_err() || fp.read_exact(&mut buff).is_err() {
        return 999.0;
    }
    std::str::from_utf8(&buff)
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .unwrap_or(999.0)
}

/// fidelity: geoidh_gsi — GSI geoid 2000 1.0x1.5' Japan-area model.
fn geoidh_gsi(fp: &mut File, posd: &[f64; 2]) -> f64 {
    const LON0: f64 = 120.0;
    const LON1: f64 = 150.0;
    const LAT0: f64 = 20.0;
    const LAT1: f64 = 50.0;
    const DLON: f64 = 1.5 / 60.0;
    const DLAT: f64 = 1.0 / 60.0;
    const NLON: u64 = 1201;
    const NLAT: u64 = 1801;
    if posd[1] < LON0 || LON1 < posd[1] || posd[0] < LAT0 || LAT1 < posd[0] {
        return 0.0;
    }
    let a_full = (posd[1] - LON0) / DLON;
    let b_full = (posd[0] - LAT0) / DLAT;
    let i1 = a_full as u64;
    let a = a_full - i1 as f64;
    let i2 = if i1 < NLON - 1 { i1 + 1 } else { i1 };
    let j1 = b_full as u64;
    let b = b_full - j1 as f64;
    let j2 = if j1 < NLAT - 1 { j1 + 1 } else { j1 };
    let y = [
        fgetgsi(fp, i1, j1),
        fgetgsi(fp, i2, j1),
        fgetgsi(fp, i1, j2),
        fgetgsi(fp, i2, j2),
    ];
    if y.contains(&999.0) {
        return 0.0;
    }
    interpb(&y, a, b)
}

/// fidelity: geoidh — radians in, range gate, mutex-guarded model dispatch,
/// with the upstream |h|>200 validity rejection.
pub fn geoidh(pos: &[f64; 2]) -> f64 {
    let mut lon = pos[1].to_degrees();
    let lat = pos[0].to_degrees();
    if lon < 0.0 {
        lon += 360.0;
    }
    if lon < 0.0 || 360.0 - 1e-12 < lon || lat < -90.0 || 90.0 < lat {
        return 0.0;
    }
    let posd = [lat, lon];
    let mut s = state().lock().unwrap();
    let model = s.model;
    let h = match model {
        GEOID_EGM96_M150 => {
            if let Some(fp) = s.fp.as_mut() {
                geoidh_egm96(fp, &posd)
            } else {
                0.0
            }
        }
        GEOID_EGM2008_M25 | GEOID_EGM2008_M10 => {
            if let Some(fp) = s.fp.as_mut() {
                geoidh_egm08(fp, &posd, model)
            } else {
                0.0
            }
        }
        GEOID_GSI2000_M15 => {
            if let Some(fp) = s.fp.as_mut() {
                geoidh_gsi(fp, &posd)
            } else {
                0.0
            }
        }
        _ => geoidh_emb_d(&posd),
    };
    if h.abs() > 200.0 {
        0.0
    } else {
        h
    }
}
