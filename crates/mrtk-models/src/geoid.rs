//! Embedded EGM96 geoid heights (1x1 deg grid). fidelity: mrtk_geoid.c geoidh_emb —
//! bilinear interpolation over the 361x181 grid (lon x lat). egm96 file models and the
//! gsi japan grid are not ported; the embedded model matches upstream's default.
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

/// fidelity: geoidh — radians in, range gate, mutex-guarded model dispatch.
/// egm2008/gsi lanes deferred with their grids (upstream models accepted but
/// reading unimplemented grids yields 0.0 — fidelity note in ledger)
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
    match s.model {
        GEOID_EGM96_M150 => {
            if let Some(fp) = s.fp.as_mut() {
                geoidh_egm96(fp, &posd)
            } else {
                0.0
            }
        }
        _ => geoidh_emb_d(&posd),
    }
}
