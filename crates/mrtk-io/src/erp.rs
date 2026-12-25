//! IGS ERP v2 reader and interpolation. fidelity: mrtk_peph.c readerp/geterp.
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_core::MrtkError;
use std::path::Path;

pub const AS2R: f64 = (std::f64::consts::PI / 180.0) / 3600.0;

/// one ERP table row in upstream units after scaling. fidelity: erpd_t
#[derive(Debug, Clone, Copy, Default)]
pub struct Erpd {
    pub mjd: f64,
    pub xp: f64,
    pub yp: f64,
    pub ut1_utc: f64,
    pub lod: f64,
    pub xpr: f64,
    pub ypr: f64,
}

/// ERP table. fidelity: erp_t data vector without C capacity bookkeeping
#[derive(Debug, Clone, Default)]
pub struct Erp {
    pub data: Vec<Erpd>,
}

/// fidelity: readerp — whitespace rows with at least five numeric fields;
/// missing trailing xpr/ypr remain zero, nonnumeric/header rows are skipped
pub fn readerp(path: &Path) -> Result<Erp, MrtkError> {
    let text = std::fs::read_to_string(path)?;
    let mut erp = Erp::default();
    for line in text.lines() {
        let vals: Vec<f64> = line
            .split_whitespace()
            .filter_map(|v| v.parse().ok())
            .collect();
        if vals.len() < 5 {
            continue;
        }
        let mut v = [0.0; 14];
        v[..vals.len().min(14)].copy_from_slice(&vals[..vals.len().min(14)]);
        erp.data.push(Erpd {
            mjd: v[0],
            xp: v[1] * 1e-6 * AS2R,
            yp: v[2] * 1e-6 * AS2R,
            ut1_utc: v[3] * 1e-7,
            lod: v[4] * 1e-7,
            xpr: v[12] * 1e-6 * AS2R,
            ypr: v[13] * 1e-6 * AS2R,
        });
    }
    Ok(erp)
}

/// fidelity: geterp — rate extrapolation outside the table, binary-search
/// bracketing and linear interpolation inside; duplicate epochs use a=0.5
pub fn geterp(erp: &Erp, time: Gtime) -> Option<[f64; 4]> {
    if erp.data.is_empty() {
        return None;
    }
    let ep2000 = epoch2time(&[2000.0, 1.0, 1.0, 12.0, 0.0, 0.0]);
    let mjd = 51544.5 + time.gpst2utc().timediff(&ep2000) / 86400.0;
    let first = erp.data[0];
    if mjd <= first.mjd {
        let day = mjd - first.mjd;
        return Some([
            first.xp + first.xpr * day,
            first.yp + first.ypr * day,
            first.ut1_utc - first.lod * day,
            first.lod,
        ]);
    }
    let last = erp.data[erp.data.len() - 1];
    if mjd >= last.mjd {
        let day = mjd - last.mjd;
        return Some([
            last.xp + last.xpr * day,
            last.yp + last.ypr * day,
            last.ut1_utc - last.lod * day,
            last.lod,
        ]);
    }
    let mut j = 0usize;
    let mut k = erp.data.len() - 1;
    while j < k - 1 {
        let i = (j + k) / 2;
        if mjd < erp.data[i].mjd {
            k = i;
        } else {
            j = i;
        }
    }
    let d0 = erp.data[j];
    let d1 = erp.data[j + 1];
    let a = if d0.mjd == d1.mjd {
        0.5
    } else {
        (mjd - d0.mjd) / (d1.mjd - d0.mjd)
    };
    Some([
        (1.0 - a) * d0.xp + a * d1.xp,
        (1.0 - a) * d0.yp + a * d1.yp,
        (1.0 - a) * d0.ut1_utc + a * d1.ut1_utc,
        (1.0 - a) * d0.lod + a * d1.lod,
    ])
}
