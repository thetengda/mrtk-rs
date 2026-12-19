//! Ionosphere/troposphere models — fidelity ports.
//! fidelity: src/models/mrtk_atmos.c (MRTKLIB develop @ b9bf8206)

use mrtk_core::coord::RE_WGS84;
use mrtk_core::time::Gtime;
use std::f64::consts::PI;

pub const CLIGHT: f64 = 299792458.0;
pub const HION: f64 = 350000.0;

fn time2doy(t: Gtime) -> f64 {
    let ep = t.epoch();
    let t0 = mrtk_core::time::epoch2time(&[ep[0], 1.0, 1.0, 0.0, 0.0, 0.0]);
    t.timediff(&t0) / 86400.0 + 1.0
}

/// Klobuchar ionosphere model. fidelity: ionmodel
pub fn ionmodel(t: Gtime, ion: &[f64; 8], pos: &[f64; 3], azel: &[f64; 2]) -> f64 {
    const ION_DEFAULT: [f64; 8] = [
        0.1118e-07,
        -0.7451e-08,
        -0.5961e-07,
        0.1192e-06,
        0.1167e+06,
        -0.2294e+06,
        -0.1311e+06,
        0.1049e+07,
    ];
    if pos[2] < -1e3 || azel[1] <= 0.0 {
        return 0.0;
    }
    let norm: f64 = ion.iter().map(|x| x * x).sum::<f64>().sqrt();
    let ion = if norm <= 0.0 { &ION_DEFAULT } else { ion };

    let psi = 0.0137 / (azel[1] / PI + 0.11) - 0.022;
    let mut phi = pos[0] / PI + psi * azel[0].cos();
    phi = phi.clamp(-0.416, 0.416);
    let lam = pos[1] / PI + psi * azel[0].sin() / (phi * PI).cos();
    phi += 0.064 * ((lam - 1.617) * PI).cos();

    let (_, tow) = t.time2gpst();
    let mut tt = 43200.0 * lam + tow;
    tt -= (tt / 86400.0).floor() * 86400.0;

    let f = 1.0 + 16.0 * (0.53 - azel[1] / PI).powi(3);
    let mut amp = ion[0] + phi * (ion[1] + phi * (ion[2] + phi * ion[3]));
    let mut per = ion[4] + phi * (ion[5] + phi * (ion[6] + phi * ion[7]));
    if amp < 0.0 {
        amp = 0.0;
    }
    if per < 72000.0 {
        per = 72000.0;
    }
    let x = 2.0 * PI * (tt - 50400.0) / per;
    CLIGHT
        * f
        * if x.abs() < 1.57 {
            5e-9 + amp * (1.0 + x * x * (-0.5 + x * x / 24.0))
        } else {
            5e-9
        }
}

/// Ionosphere single-layer mapping function. fidelity: ionmapf
pub fn ionmapf(pos: &[f64; 3], azel: &[f64; 2]) -> f64 {
    if pos[2] >= HION {
        return 1.0;
    }
    1.0 / (((RE_WGS84 + pos[2]) / (RE_WGS84 + HION)) * (PI / 2.0 - azel[1]).sin())
        .asin()
        .cos()
}

/// Saastamoinen troposphere (standard atmosphere). fidelity: tropmodel
pub fn tropmodel(pos: &[f64; 3], azel: &[f64; 2], humi: f64) -> f64 {
    const TEMP0: f64 = 15.0;
    if pos[2] < -100.0 || 1e4 < pos[2] || azel[1] <= 0.0 {
        return 0.0;
    }
    let hgt = if pos[2] < 0.0 { 0.0 } else { pos[2] };
    let pres = 1013.25 * (1.0 - 2.2557e-5 * hgt).powf(5.2568);
    let temp = TEMP0 - 6.5e-3 * hgt + 273.16;
    let e = 6.108 * humi * ((17.15 * temp - 4684.0) / (temp - 38.45)).exp();
    let z = PI / 2.0 - azel[1];
    let trph =
        0.0022768 * pres / (1.0 - 0.00266 * (2.0 * pos[0]).cos() - 0.00028 * hgt / 1e3) / z.cos();
    let trpw = 0.002277 * (1255.0 / temp + 0.05) * e / z.cos();
    trph + trpw
}

fn interpc(coef: &[f64], lat: f64) -> f64 {
    let i = (lat / 15.0) as usize;
    if i < 1 {
        return coef[0];
    }
    if i > 4 {
        return coef[4];
    }
    coef[i - 1] * (1.0 - lat / 15.0 + i as f64) + coef[i] * (lat / 15.0 - i as f64)
}

fn mapf(el: f64, a: f64, b: f64, c: f64) -> f64 {
    let sinel = el.sin();
    (1.0 + a / (1.0 + b / (1.0 + c))) / (sinel + (a / (sinel + b / (sinel + c))))
}

/// Niell mapping function. fidelity: nmf — returns (hydrostatic map, wet map)
pub fn nmf(time: Gtime, pos: &[f64; 3], azel: &[f64; 2]) -> (f64, f64) {
    #[rustfmt::skip]
    const COEF: [[f64; 5]; 9] = [
        [1.2769934e-3, 1.2683230e-3, 1.2465397e-3, 1.2196049e-3, 1.2045996e-3],
        [2.9153695e-3, 2.9152299e-3, 2.9288445e-3, 2.9022565e-3, 2.9024912e-3],
        [62.610505e-3, 62.837393e-3, 63.721774e-3, 63.824265e-3, 64.258455e-3],
        [0.0, 1.2709626e-5, 2.6523662e-5, 3.4000452e-5, 4.1202191e-5],
        [0.0, 2.1414979e-5, 3.0160779e-5, 7.2562722e-5, 11.723375e-5],
        [0.0, 9.0128400e-5, 4.3497037e-5, 84.795348e-5, 170.37206e-5],
        [5.8021897e-4, 5.6794847e-4, 5.8118019e-4, 5.9727542e-4, 6.1641693e-4],
        [1.4275268e-3, 1.5138625e-3, 1.4572752e-3, 1.5007428e-3, 1.7599082e-3],
        [4.3472961e-2, 4.6729510e-2, 4.3908931e-2, 4.4626982e-2, 5.4736038e-2],
    ];
    const AHT: [f64; 3] = [2.53e-5, 5.49e-3, 1.14e-3];

    let el = azel[1];
    if el <= 0.0 {
        return (0.0, 0.0);
    }
    let lat_deg = pos[0].to_degrees();
    let hgt = pos[2];
    let y = (time2doy(time) - 28.0) / 365.25 + if lat_deg < 0.0 { 0.5 } else { 0.0 };
    let cosy = (2.0 * PI * y).cos();
    let lat = lat_deg.abs();
    let mut ah = [0.0; 3];
    let mut aw = [0.0; 3];
    for i in 0..3 {
        ah[i] = interpc(&COEF[i], lat) - interpc(&COEF[i + 3], lat) * cosy;
        aw[i] = interpc(&COEF[i + 6], lat);
    }
    let dm = (1.0 / el.sin() - mapf(el, AHT[0], AHT[1], AHT[2])) * hgt / 1e3;
    (
        mapf(el, ah[0], ah[1], ah[2]) + dm,
        mapf(el, aw[0], aw[1], aw[2]),
    )
}

/// PCV variation interpolation with clamping. fidelity: interpvar (mrtk_antenna.c)
pub fn interpvar(ang: f64, var: &[f64]) -> f64 {
    let a = ang / 5.0;
    let i = a as i32;
    if i < 0 {
        return var[0];
    }
    if i >= 18 {
        return var[18];
    }
    let i = i as usize;
    var[i] * (1.0 - a + i as f64) + var[i + 1] * (a - i as f64)
}

/// tropospheric mapping function (NMF). fidelity: tropmapf (mrtk_atmos.c) non-IERS branch
pub fn tropmapf(time: Gtime, pos: &[f64; 3], azel: &[f64; 2]) -> f64 {
    if pos[2] < -1000.0 || pos[2] > 20000.0 {
        return 0.0;
    }
    nmf(time, pos, azel).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn klobuchar_zenith_reasonable() {
        // at zenith, mid-latitude noon, default params: delay typically a few metres
        let ion = [0.0; 8]; // triggers default
        let pos = [35.0f64.to_radians(), 139.0f64.to_radians(), 0.0];
        let azel = [0.0, 90.0f64.to_radians()];
        let t = Gtime::from_epoch(&[2024.0, 3.0, 15.0, 4.0, 0.0, 0.0]).unwrap(); // ~13h local
        let d = ionmodel(t, &ion, &pos, &azel);
        assert!(d > 0.5 && d < 30.0, "d={d}");
        // below horizon -> 0
        assert_eq!(ionmodel(t, &ion, &pos, &[0.0, -0.1]), 0.0);
    }

    #[test]
    fn nmf_zenith_near_one() {
        let t = Gtime::from_epoch(&[2024.0, 6.0, 15.0, 0.0, 0.0, 0.0]).unwrap();
        let pos = [45.0f64.to_radians(), 0.0, 0.0];
        let (mh, mw) = nmf(t, &pos, &[0.0, 90.0f64.to_radians()]);
        assert!((mh - 1.0).abs() < 0.01, "mh={mh}");
        assert!((mw - 1.0).abs() < 0.01, "mw={mw}");
        // low elevation amplifies
        let (mh15, _) = nmf(t, &pos, &[0.0, 15.0f64.to_radians()]);
        assert!(mh15 > 3.0 && mh15 < 5.0, "mh15={mh15}");
    }

    #[test]
    fn saastamoinen_zenith_about_2m3() {
        let pos = [0.0, 0.0, 0.0];
        let d = tropmodel(&pos, &[0.0, 90.0f64.to_radians()], 0.5);
        assert!(d > 2.0 && d < 2.8, "d={d}");
    }

    #[test]
    fn interpvar_clamps() {
        let var = [1.0; 19];
        assert_eq!(interpvar(-5.0, &var), 1.0);
        assert_eq!(interpvar(95.0, &var), 1.0);
    }
}

/// MOPS met parameter table interpolation. fidelity: getmet mrtk_sbas.c
fn getmet(lat_deg: f64) -> [f64; 10] {
    const METPRM: [[f64; 10]; 5] = [
        [
            1013.25, 299.65, 26.31, 6.30e-3, 2.77, 0.00, 0.00, 0.00, 0.00e-3, 0.00,
        ],
        [
            1017.25, 294.15, 21.79, 6.05e-3, 3.15, -3.75, 7.00, 8.85, 0.25e-3, 0.33,
        ],
        [
            1015.75, 283.15, 11.66, 5.58e-3, 2.57, -2.25, 11.00, 7.24, 0.32e-3, 0.46,
        ],
        [
            1011.75, 272.15, 6.78, 5.39e-3, 1.81, -1.75, 15.00, 5.36, 0.81e-3, 0.74,
        ],
        [
            1013.00, 263.65, 4.11, 4.53e-3, 1.55, -0.50, 14.50, 3.39, 0.62e-3, 0.30,
        ],
    ];
    let lat = lat_deg.abs();
    if lat <= 15.0 {
        METPRM[0]
    } else if lat >= 75.0 {
        METPRM[4]
    } else {
        let j = (lat / 15.0) as usize;
        let a = (lat - j as f64 * 15.0) / 15.0;
        let mut m = [0.0; 10];
        for i in 0..10 {
            m[i] = (1.0 - a) * METPRM[j - 1][i] + a * METPRM[j][i];
        }
        m
    }
}

/// SBAS tropospheric delay correction (MOPS model). fidelity: sbstropcorr
/// mrtk_sbas.c — seasonal met-table hydrostatic+wet zenith delay scaled by the
/// MOPS mapping function. returns (slant delay m, variance m²)
pub fn sbstropcorr(time: Gtime, pos: &[f64; 3], azel: &[f64; 2]) -> (f64, f64) {
    const K1: f64 = 77.604;
    const K2: f64 = 382000.0;
    const RD: f64 = 287.054;
    const GM: f64 = 9.784;
    const G: f64 = 9.80665;
    let sinel = azel[1].sin();
    let h = pos[2];
    if !(-100.0..=10000.0).contains(&h) || azel[1] <= 0.0 {
        return (0.0, 0.0);
    }
    let mut met = getmet(pos[0].to_degrees());
    let c =
        (2.0 * std::f64::consts::PI * (time2doy(time) - if pos[0] >= 0.0 { 28.0 } else { 211.0 })
            / 365.25)
            .cos();
    for i in 0..5 {
        met[i] -= met[i + 5] * c;
    }
    let mut zh = 1e-6 * K1 * RD * met[0] / GM;
    let mut zw = 1e-6 * K2 * RD / (GM * (met[4] + 1.0) - met[3] * RD) * met[2] / met[1];
    zh *= (1.0 - met[3] * h / met[1]).powf(G / (RD * met[3]));
    zw *= (1.0 - met[3] * h / met[1]).powf((met[4] + 1.0) * G / (RD * met[3]) - 1.0);
    let m = 1.001 / (0.002001 + sinel * sinel).sqrt();
    ((zh + zw) * m, 0.12 * 0.12 * m * m)
}
