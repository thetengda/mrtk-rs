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

/// dense Kalman measurement update — x += K v, P = (I−KH)P with
/// K = P Hᵀ (H P Hᵀ + R)⁻¹ — small-nv gaussian elimination inversion
pub fn kalman_update(
    x: &mut [f64],
    p: &mut [f64],
    h: &[f64],
    v: &[f64],
    r: &[f64],
    nx: usize,
    nv: usize,
) {
    // s = H P Hᵀ + R  (nv×nv)
    let mut s = vec![0.0f64; nv * nv];
    for a in 0..nv {
        for b in 0..nv {
            let mut acc = 0.0;
            for i in 0..nx {
                let hi = h[i + a * nx];
                if hi == 0.0 {
                    continue;
                }
                for j in 0..nx {
                    let hj = h[j + b * nx];
                    if hj != 0.0 {
                        acc += hi * p[i + j * nx] * hj;
                    }
                }
            }
            s[a + b * nv] = acc + r[a + b * nv];
        }
    }
    // invert s — gaussian elimination with partial pivoting
    let mut inv = vec![0.0f64; nv * nv];
    for i in 0..nv {
        inv[i + i * nv] = 1.0;
    }
    let mut a = s.clone();
    for col in 0..nv {
        let mut piv = col;
        for row in col + 1..nv {
            if a[row + col * nv].abs() > a[piv + col * nv].abs() {
                piv = row;
            }
        }
        if piv != col {
            for k in 0..nv {
                a.swap(col + k * nv, piv + k * nv);
                inv.swap(col + k * nv, piv + k * nv);
            }
        }
        let d = a[col + col * nv];
        if d.abs() < 1e-30 {
            return;
        }
        for k in 0..nv {
            a[col + k * nv] /= d;
            inv[col + k * nv] /= d;
        }
        for row in 0..nv {
            if row == col {
                continue;
            }
            let f = a[row + col * nv];
            if f == 0.0 {
                continue;
            }
            for k in 0..nv {
                a[row + k * nv] -= f * a[col + k * nv];
                inv[row + k * nv] -= f * inv[col + k * nv];
            }
        }
    }
    // k = P Hᵀ S⁻¹  (nx×nv)
    let mut kg = vec![0.0f64; nx * nv];
    for i in 0..nx {
        for b in 0..nv {
            let mut acc = 0.0;
            for a in 0..nv {
                let mut pht = 0.0;
                for j in 0..nx {
                    pht += p[i + j * nx] * h[j + a * nx];
                }
                acc += pht * inv[a + b * nv];
            }
            kg[i + b * nx] = acc;
        }
    }
    // x += K v
    for i in 0..nx {
        let mut dx = 0.0;
        for a in 0..nv {
            dx += kg[i + a * nv] * v[a];
        }
        x[i] += dx;
    }
    // fidelity: upstream Joseph form (mrtk #602) — P = (I−KH)P(I−KH)ᵀ + KRKᵀ;
    // the simple form loses symmetry/positive-definiteness within a few epochs
    // and corrupts the filter (vrs fixed collapsed 3460->89 with it, 12-23)
    let mut imkh = vec![0.0f64; nx * nx];
    for i in 0..nx {
        for j in 0..nx {
            let mut acc = if i == j { 1.0 } else { 0.0 };
            for a in 0..nv {
                acc -= kg[i + a * nx] * h[j + a * nx];
            }
            imkh[i + j * nx] = acc;
        }
    }
    // t1 = (I−KH)·P
    let mut t1 = vec![0.0f64; nx * nx];
    for i in 0..nx {
        for j in 0..nx {
            let mut acc = 0.0;
            for k in 0..nx {
                acc += imkh[i + k * nx] * p[k + j * nx];
            }
            t1[i + j * nx] = acc;
        }
    }
    // pnew = t1·(I−KH)ᵀ + K·R·Kᵀ
    let mut pnew = vec![0.0f64; nx * nx];
    for i in 0..nx {
        for j in 0..nx {
            let mut acc = 0.0;
            for k in 0..nx {
                acc += t1[i + k * nx] * imkh[j + k * nx];
            }
            for a in 0..nv {
                for b in 0..nv {
                    acc += kg[i + a * nx] * r[a + b * nv] * kg[j + b * nx];
                }
            }
            pnew[i + j * nx] = acc;
        }
    }
    p.copy_from_slice(&pnew);
}
