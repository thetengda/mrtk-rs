//! Satellite antenna PCO corrections. fidelity: mrtk_peph.c satantoff + mrtk_eph.c satantpco —
//! body-fixed frame (ez earth-nadir, ey from sun cross), iono-free LC offset for the APC
//! reference, per-slot residuals for the PPP measurement chain.
use crate::antenna::Pcv;
use crate::astro::sunmoonpos;
use mrtk_core::time::Gtime;
use mrtk_io::sigplan::{freq_idx2ant_idx, freq_idx2freq_num, freq_num2freq, SigPlan};

fn norm3(v: &[f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn normv3(v: &mut [f64; 3]) -> bool {
    let n = norm3(v);
    if n == 0.0 {
        return false;
    }
    v[0] /= n;
    v[1] /= n;
    v[2] /= n;
    true
}

fn cross3(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// satellite body frame at position rs (ecef). fidelity: the frame construction
/// shared by satantoff/satantpco — ez nadir, ey = ez x sun-dir, ex completes.
/// returns None when degenerate.
pub fn sat_body_frame(time: Gtime, rs: &[f64; 3]) -> Option<([f64; 3], [f64; 3], [f64; 3])> {
    let (rsun, _, _) = sunmoonpos(time.gpst2utc(), &[0.0; 3]);
    let mut ez = [-rs[0], -rs[1], -rs[2]];
    if !normv3(&mut ez) {
        return None;
    }
    let mut es = [rsun[0] - rs[0], rsun[1] - rs[1], rsun[2] - rs[2]];
    if !normv3(&mut es) {
        return None;
    }
    let mut ey = cross3(&ez, &es);
    if !normv3(&mut ey) {
        return None;
    }
    let ex = cross3(&ey, &ez);
    Some((ex, ey, ez))
}

/// iono-free LC satellite PCO correction in ecef. fidelity: satantoff —
/// dant = C1*(off[a1] in frame) + C2*(off[a2] in frame), added to the CoM position
/// by peph2pos when the antenna-phase-center reference is requested.
/// GLO per-satellite FDMA frequencies are not yet threaded; base frequencies are used.
pub fn satantoff(
    time: Gtime,
    rs: &[f64; 3],
    sys: u32,
    pcv: &Pcv,
    plan: Option<&SigPlan>,
) -> [f64; 3] {
    let mut dant = [0.0; 3];
    let Some((ex, ey, ez)) = sat_body_frame(time, rs) else {
        return dant;
    };
    let fn0 = freq_idx2freq_num(sys, 0, plan);
    let fn1 = freq_idx2freq_num(sys, 1, plan);
    let freq0 = freq_num2freq(sys, fn0, 0, plan);
    let freq1 = freq_num2freq(sys, fn1, 0, plan);
    if freq0 == 0.0 || freq1 == 0.0 {
        return dant;
    }
    let c1 = freq0 * freq0 / (freq0 * freq0 - freq1 * freq1);
    let c2 = -freq1 * freq1 / (freq0 * freq0 - freq1 * freq1);
    let a1 = freq_idx2ant_idx(sys, 0, plan);
    let a2 = freq_idx2ant_idx(sys, 1, plan);
    if a1 >= mrtk_io::sigplan::NFREQPCV - 1 || a2 >= mrtk_io::sigplan::NFREQPCV - 1 {
        return dant;
    }
    for i in 0..3 {
        let d1 = pcv.off[a1][0] * ex[i] + pcv.off[a1][1] * ey[i] + pcv.off[a1][2] * ez[i];
        let d2 = pcv.off[a2][0] * ex[i] + pcv.off[a2][1] * ey[i] + pcv.off[a2][2] * ez[i];
        dant[i] = c1 * d1 + c2 * d2;
    }
    dant
}

/// satellite antenna phase-center variation per ANTEX slot. fidelity: ppp_res
/// satantpcv — line-of-sight unit vector dotted with nadir gives the nadir
/// angle, then antmodel_s interpolates the satellite PCV table.
pub fn satantpcv(rs: &[f64; 3], rr: &[f64; 3], pcv: &Pcv) -> [f64; mrtk_io::sigplan::NFREQPCV] {
    let mut ru = [rr[0] - rs[0], rr[1] - rs[1], rr[2] - rs[2]];
    let mut rz = [-rs[0], -rs[1], -rs[2]];
    if !normv3(&mut ru) || !normv3(&mut rz) {
        return [0.0; mrtk_io::sigplan::NFREQPCV];
    }
    let mut cosa = ru[0] * rz[0] + ru[1] * rz[1] + ru[2] * rz[2];
    cosa = cosa.clamp(-1.0, 1.0);
    crate::antenna::antmodel_s(pcv, cosa.acos())
}

/// per-slot satellite PCO residual corrections. fidelity: satantpco —
/// rs is the APC-referenced position (satposs output), xyz the precise CoM position
/// recovered at transmission time; dant[slot] = frame-projected off[slot] - (rs - xyz).
/// slots whose pcv is absent/zero or mismatched with the plan are skipped.
///
/// the ephemeris-recovery half of upstream's function (ephclk + peph2pos at transmit
/// time) is the caller's job here: pass xyz_com precomputed. this keeps the numeric
/// kernel bit-faithful while the data plumbing stays in the driver layer.
#[allow(clippy::too_many_arguments)]
pub fn satantpco(
    time_tx: Gtime,
    rs_apc: &[f64; 3],
    xyz_com: &[f64; 3],
    sys: u32,
    pcv: &Pcv,
    pcv_sat_valid: bool,
    codes: &[u8],
    p: &[f64],
    l: &[f64],
    plan: Option<&SigPlan>,
    dant: &mut [[f64; 3]; mrtk_io::sigplan::NFREQPCV],
) {
    use mrtk_io::sigplan::{code2obs, freq_num2ant_idx, NFREQPCV};
    let a1 = freq_idx2ant_idx(sys, 0, plan);
    let a2 = freq_idx2ant_idx(sys, 1, plan);
    // fidelity: ANTEX has no per-slot presence flag — refuse to guess missing references
    if !pcv_sat_valid
        || a1 >= NFREQPCV - 1
        || a2 >= NFREQPCV - 1
        || a1 == a2
        || norm3(&pcv.off[a1]) == 0.0
        || norm3(&pcv.off[a2]) == 0.0
    {
        return;
    }
    let Some((ex, ey, ez)) = sat_body_frame(time_tx, xyz_com) else {
        return;
    };
    let refv = [
        rs_apc[0] - xyz_com[0],
        rs_apc[1] - xyz_com[1],
        rs_apc[2] - xyz_com[2],
    ];
    for (j, code) in codes.iter().enumerate() {
        if *code == 0
            || p.get(j).copied().unwrap_or(0.0) == 0.0
            || l.get(j).copied().unwrap_or(0.0) == 0.0
        {
            continue;
        }
        let signal = code2obs(*code);
        let digit = signal.as_bytes().first().copied().unwrap_or(0);
        let fnum = if digit.is_ascii_digit() {
            (digit - b'0') as i32
        } else {
            0
        };
        let slot = freq_num2ant_idx(sys, fnum);
        if slot >= NFREQPCV - 1
            || slot != freq_idx2ant_idx(sys, j, plan)
            || norm3(&pcv.off[slot]) == 0.0
        {
            continue;
        }
        for k in 0..3 {
            dant[slot][k] =
                ex[k] * pcv.off[slot][0] + ey[k] * pcv.off[slot][1] + ez[k] * pcv.off[slot][2]
                    - refv[k];
        }
    }
}

/// precise position/clock with satellite antenna phase-center correction.
/// fidelity: peph2pos opt=1; split across crates because nav cannot depend on
/// antenna models. The correction is computed from the base-time CoM position,
/// then nav applies it before the relativistic clock term exactly as upstream.
#[allow(clippy::too_many_arguments)]
pub fn peph2pos_apc(
    time: Gtime,
    ephems: &[mrtk_nav::peph::Peph],
    pclks: Option<&[mrtk_nav::peph::Peph]>,
    sys: u32,
    pcv: &Pcv,
    plan: Option<&SigPlan>,
) -> Option<([f64; 6], [f64; 2], f64)> {
    let (rss, ..) = mrtk_nav::peph::pephpos(time, ephems)?;
    let dant = satantoff(time, &rss, sys, pcv, plan);
    mrtk_nav::peph::peph2pos_dant(time, ephems, pclks, dant)
}
