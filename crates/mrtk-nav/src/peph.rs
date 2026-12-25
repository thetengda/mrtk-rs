//! Precise ephemeris/clock data types. fidelity: mrtklib peph_t/pclk_t semantics.

use mrtk_core::time::Gtime;

/// Precise satellite position+clock at one epoch.
/// Positions in metres (SP3 files carry km; converted at parse time).
#[derive(Debug, Clone, Copy)]
pub struct Peph {
    pub time: Gtime,
    pub sat: i32,
    pub pos: [f64; 3],
    /// clock offset (s); None when the file carries the 999999.999999 sentinel
    pub clock: Option<f64>,
    pub std: [f32; 4],
    /// velocity in m/s for components 0-2 and clock rate in s/s at index 3;
    /// zero when the SP3 file has no velocity row
    pub vel: [f64; 4],
    /// velocity standard deviations in upstream SP3 units after conversion
    pub vst: [f32; 4],
}

use mrtk_core::coord::CLIGHT;

pub const NMAX: usize = 10; // polynomial order (fidelity: mrtk_peph.c NMAX)
const MAXDTE: f64 = 900.0;
const EXTERR_EPH: f64 = 5e-7;
const EXTERR_CLK: f64 = 1e-3;

/// Neville polynomial interpolation. fidelity: interppol (mrtk_peph.c)
fn interppol(x: &[f64], y: &mut [f64], n: usize) -> f64 {
    for j in 1..n {
        for i in 0..n - j {
            y[i] = (x[i + j] * y[i] - x[i] * y[i + 1]) / (x[i + j] - x[i]);
        }
    }
    y[0]
}

fn tdiff(a: Gtime, b: Gtime) -> f64 {
    (a.sec - b.sec) as f64 + (a.frac - b.frac)
}

/// satellite position by precise ephemeris with earth-rotation correction.
/// fidelity: pephpos (mrtk_peph.c). ephems: all Peph records for this satellite sorted by time.
/// returns (rs m, dts s, vare m^2, varc m^2) or None
pub fn pephpos(time: Gtime, ephems: &[Peph]) -> Option<([f64; 3], f64, f64, f64)> {
    if ephems.len() < NMAX + 1 {
        return None;
    }
    if tdiff(time, ephems[0].time) < -MAXDTE || tdiff(time, ephems[ephems.len() - 1].time) > MAXDTE
    {
        return None;
    }
    // binary search
    let (mut i, mut j) = (0usize, ephems.len() - 1);
    while i < j {
        let k = (i + j) / 2;
        if tdiff(ephems[k].time, time) < 0.0 {
            i = k + 1;
        } else {
            j = k;
        }
    }
    let index = if i == 0 { 0 } else { i - 1 };
    let mut i0 = index as isize - (NMAX as isize + 1) / 2;
    if i0 < 0 {
        i0 = 0;
    } else if i0 as usize + NMAX >= ephems.len() {
        i0 = (ephems.len() - NMAX - 1) as isize;
    }
    let i0 = i0 as usize;
    let mut t = [0.0; NMAX + 1];
    let mut p = [[0.0; NMAX + 1]; 3];
    for j in 0..=NMAX {
        t[j] = tdiff(ephems[i0 + j].time, time);
        let pos = ephems[i0 + j].pos;
        if pos[0] * pos[0] + pos[1] * pos[1] + pos[2] * pos[2] <= 0.0 {
            return None;
        }
    }
    // earth rotation correction (fidelity: sinl/cosl transform)
    for j in 0..=NMAX {
        let pos = ephems[i0 + j].pos;
        let sinl = (mrtk_core::coord::OMGE * t[j]).sin();
        let cosl = (mrtk_core::coord::OMGE * t[j]).cos();
        p[0][j] = cosl * pos[0] - sinl * pos[1];
        p[1][j] = sinl * pos[0] + cosl * pos[1];
        p[2][j] = pos[2];
    }
    let mut rs = [0.0; 3];
    for c in 0..3 {
        let mut y = p[c];
        rs[c] = interppol(&t, &mut y, NMAX + 1);
    }
    // variance
    let std0 = ephems[index].std;
    let mut s3 = (std0[0] as f64).powi(2) + (std0[1] as f64).powi(2) + (std0[2] as f64).powi(2);
    s3 = s3.sqrt();
    if t[0] > 0.0 {
        s3 += EXTERR_EPH * t[0] * t[0] / 2.0;
    } else if t[NMAX] < 0.0 {
        s3 += EXTERR_EPH * t[NMAX] * t[NMAX] / 2.0;
    }
    let vare = s3 * s3;
    // clock interpolation linear (fidelity: embedded clock branch in pephpos)
    let mut varc = 0.0;
    let dts = pephclk_lin(time, ephems, index, &mut varc);
    dts.map(|d| (rs, d, vare, varc))
}

/// linear clock interpolation from SP3 embedded clocks. fidelity: pephclk linear part
fn pephclk_lin(time: Gtime, ephems: &[Peph], index: usize, varc: &mut f64) -> Option<f64> {
    let t0 = tdiff(time, ephems[index].time);
    let t1 = if index + 1 < ephems.len() {
        tdiff(time, ephems[index + 1].time)
    } else {
        return None;
    };
    let c0 = ephems[index].clock;
    let c1 = ephems[index + 1].clock;
    if t0 <= 0.0 {
        let c = c0?;
        *varc = (ephems[index].std[3] as f64).powi(2);
        Some(c)
    } else if t1 >= 0.0 {
        let c = c1?;
        Some(c)
    } else if let (Some(cc0), Some(cc1)) = (c0, c1) {
        Some((t1 * cc0 - t0 * cc1) / (t1 - t0))
    } else {
        None
    }
}

/// precise clock from RINEX CLK records (takes priority over SP3 clocks upstream).
/// fidelity: pephclk. pclks: records for this satellite sorted by time.
pub fn pephclk(
    time: Gtime,
    pclks: &[crate::peph::Peph],
    clk_std_fallback: f64,
) -> Option<(f64, f64)> {
    let _ = clk_std_fallback;
    // same linear scheme on Peph.clock embedded — caller merges CLK file records as Peph-like
    if pclks.len() < 2 {
        return None;
    }
    if tdiff(time, pclks[0].time) < -MAXDTE || tdiff(time, pclks[pclks.len() - 1].time) > MAXDTE {
        return None;
    }
    let (mut i, mut j) = (0usize, pclks.len() - 1);
    while i < j {
        let k = (i + j) / 2;
        if tdiff(pclks[k].time, time) < 0.0 {
            i = k + 1;
        } else {
            j = k;
        }
    }
    let index = if i == 0 { 0 } else { i - 1 };
    let t0 = tdiff(time, pclks[index].time);
    if index + 1 >= pclks.len() {
        return None;
    }
    let t1 = tdiff(time, pclks[index + 1].time);
    let c0 = pclks[index].clock;
    let c1 = pclks[index + 1].clock;
    let std;
    let dts;
    if t0 <= 0.0 {
        dts = c0?;
        std = pclks[index].std[3] as f64 * CLIGHT - EXTERR_CLK * t0;
    } else if t1 >= 0.0 {
        dts = c1?;
        std = pclks[index + 1].std[3] as f64 * CLIGHT + EXTERR_CLK * t1;
    } else {
        match (c0, c1) {
            (Some(cc0), Some(cc1)) => {
                dts = (t1 * cc0 - t0 * cc1) / (t1 - t0);
                std = pclks[index].std[3] as f64 * CLIGHT;
            }
            _ => return None,
        }
    }
    Some((dts, std * std))
}
