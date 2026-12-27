//! fix-and-hold pseudo-measurement constraint — fidelity: mrtk_rtkpos.c
//! holdamb. fixed ambiguities are pinned as DD pseudo-measurements
//! v = (xa[ref]−xa[i]) − (x[ref]−x[i]) with variance varholdamb (<=0/non-finite
//! falls back to 0.001) through a Kalman filter update; fix flags advance 2→3.

/// single-system single-frequency core — grouped iteration is the caller's;
/// index[] are the bias-state indices of the group's fixable satellites
/// (fix[f]==2, elevation gate applied upstream of this core)
#[allow(clippy::too_many_arguments)]
pub fn holdamb_core(
    x: &mut [f64],
    p: &mut [f64],
    nx: usize,
    xa: &[f64],
    index: &[usize],
    varholdamb: f64,
) {
    let n = index.len();
    if n < 2 {
        return;
    }
    let nv = n - 1;
    let mut v = vec![0.0f64; nv];
    let mut h = vec![0.0f64; nx * nv];
    for i in 1..n {
        let row = i - 1;
        v[row] = (xa[index[0]] - xa[index[i]]) - (x[index[0]] - x[index[i]]);
        h[index[0] + row * nx] = 1.0;
        h[index[i] + row * nx] = -1.0;
    }
    let var = if varholdamb > 0.0 && varholdamb.is_finite() {
        varholdamb
    } else {
        0.001
    };
    let mut r = vec![0.0f64; nv * nv];
    for i in 0..nv {
        r[i + i * nv] = var;
    }
    kalman_update(x, p, &h, &v, &r, nx, nv);
}

/// upstream `filter()` measurement update with active-state compaction.
/// fidelity: mrtk_mat.c filter/filter_ — zero-valued or zero-variance states
/// are excluded before the Joseph-form update and committed only on success.
pub fn kalman_update(
    x: &mut [f64],
    p: &mut [f64],
    h: &[f64],
    v: &[f64],
    r: &[f64],
    nx: usize,
    nv: usize,
) {
    let _ = crate::rtk::filter_joseph(x, p, h, v, r, nx, nv);
}
