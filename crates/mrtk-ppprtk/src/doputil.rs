//! satellite ordering + dop computations.
//!
//! fidelity: mrtk_ppp_rtk.c elsort/sddop/zddop/calpdop

/// insertion-sort satellites ascending by elevation
/// fidelity: elsort — first-elevation ordering used by partial-AR selection
pub fn elsort(azels: &[(i32, f64)]) -> Vec<(i32, f64)> {
    // azels: (sat, elevation) pairs; upstream sorts ascending el into fixed cap
    let mut out: Vec<(i32, f64)> = Vec::with_capacity(azels.len());
    for &(sat, el) in azels {
        let j = out.iter().position(|&(_, e)| el < e).unwrap_or(out.len());
        out.insert(j, (sat, el));
    }
    out
}

/// single-difference dop from the design matrix rows of the first frequency,
/// phase type, satellites above the mask
/// fidelity: sddop — vflg bit layout: sat bits 8-15, type bits 4-7, freq bits 0-3
pub fn sddop(
    h: &[Vec<f64>],
    vflg: &[u32],
    ssat_vsat: &[bool],
    ssat_el: &[f64],
    elmask: f64,
) -> f64 {
    let mut rows: Vec<[f64; 3]> = Vec::new();
    for (i, &fl) in vflg.iter().enumerate() {
        let sat = ((fl >> 8) & 0xFF) as usize;
        let typ = (fl >> 4) & 0xF;
        let freq = fl & 0xF;
        if freq > 0
            || typ > 0
            || sat == 0
            || !ssat_vsat.get(sat - 1).copied().unwrap_or(false)
            || ssat_el.get(sat - 1).copied().unwrap_or(0.0) <= elmask
        {
            continue;
        }
        if let Some(row) = h.get(i) {
            if row.len() >= 3 {
                rows.push([row[0], row[1], row[2]]);
            }
        }
    }
    if rows.is_empty() {
        return 1000.0;
    }
    // Q = H H^T (3x3), dop = sqrt(trace(Q^-1)) — upstream inverts Q in place
    let mut q = [[0.0f64; 3]; 3];
    for r in &rows {
        for a in 0..3 {
            for b in 0..3 {
                q[a][b] += r[a] * r[b];
            }
        }
    }
    // invert 3x3
    let det = q[0][0] * (q[1][1] * q[2][2] - q[1][2] * q[2][1])
        - q[0][1] * (q[1][0] * q[2][2] - q[1][2] * q[2][0])
        + q[0][2] * (q[1][0] * q[2][1] - q[1][1] * q[2][0]);
    if det.abs() < 1e-30 {
        return 1000.0;
    }
    let inv = [
        [
            (q[1][1] * q[2][2] - q[1][2] * q[2][1]) / det,
            (q[0][2] * q[2][1] - q[0][1] * q[2][2]) / det,
            (q[0][1] * q[1][2] - q[0][2] * q[1][1]) / det,
        ],
        [
            (q[1][2] * q[2][0] - q[1][0] * q[2][2]) / det,
            (q[0][0] * q[2][2] - q[0][2] * q[2][0]) / det,
            (q[0][2] * q[1][0] - q[0][0] * q[1][2]) / det,
        ],
        [
            (q[1][0] * q[2][1] - q[1][1] * q[2][0]) / det,
            (q[0][1] * q[2][0] - q[0][0] * q[2][1]) / det,
            (q[0][0] * q[1][1] - q[0][1] * q[1][0]) / det,
        ],
    ];
    (inv[0][0] + inv[1][1] + inv[2][2]).sqrt()
}



// ---------------------------------------------------------------------------
// measurement noise variance
// fidelity: mrtk_ppp_rtk.c varerr — elevation-dependent a+b/sin²(el) form with
// system/eratio/iono-trop-estimation factoring. type 0=code? upstream uses
// type 1=phase(eratio), 2/3 iono/trop virtual rows (zero variance here)

pub const EFACT_GPS: f64 = 1.0;
pub const EFACT_GLO: f64 = 2.0;
pub const EFACT_GAL: f64 = 1.0;
pub const EFACT_QZS: f64 = 1.0;
pub const EFACT_CMP: f64 = 2.0;
pub const EFACT_SBS: f64 = 1.0;
pub const EFACT_IRN: f64 = 1.0;

pub struct VarerrOpt {
    pub eratio1: f64,
    pub err1: f64,
    pub err2: f64,
    pub ionoopt_iflc: bool,
    pub ionoopt_est: bool,
    pub tropopt_est: bool,
    pub stats_erriono: f64,
    pub stats_errtrop: f64,
}

// fidelity: varerr — type 0/1 measurements; iono/trop virtual rows carry zero
pub fn varerr(sys_efact: f64, el: f64, typ: i32, opt: &VarerrOpt) -> f64 {
    if typ == 2 || typ == 3 {
        return 0.0;
    }
    let mut fact = 1.0f64;
    if typ == 1 {
        fact *= opt.eratio1;
    }
    fact *= sys_efact;
    if opt.ionoopt_iflc {
        fact *= 3.0;
    }
    let a = fact * opt.err1;
    let b = fact * opt.err2;
    let mut c = 0.0f64;
    if opt.ionoopt_est {
        c = opt.stats_erriono;
    }
    let mut d = 0.0f64;
    if opt.tropopt_est {
        d = opt.stats_errtrop;
    }
    let sinel = el.sin();
    a * a + b * b / sinel / sinel + c * c + d * d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elsort_orders_ascending() {
        let out = elsort(&[(5, 0.5), (2, 0.9), (7, 0.1)]);
        assert_eq!(
            out.iter().map(|&(s, _)| s).collect::<Vec<_>>(),
            vec![7, 5, 2]
        );
    }

    #[test]
    fn sddop_clean_geometry() {
        // four satellites, unit-ish geometry rows, all visible high-el
        let h = vec![
            vec![1.0, 0.0, 0.0],
            vec![0.0, 1.0, 0.0],
            vec![0.0, 0.0, 1.0],
            vec![0.5, 0.5, 0.7],
        ];
        let vflg: Vec<u32> = vec![1 << 8, 2 << 8, 3 << 8, 4 << 8]; // freq 0 type 0
        let vsat = vec![true, true, true, true];
        let el = vec![1.0, 1.0, 1.0, 1.0];
        let d = sddop(&h, &vflg, &vsat, &el, 0.0);
        assert!(d < 5.0, "reasonable dop {d}");
    }
}