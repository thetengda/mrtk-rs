//! filter state layout — indexing skeleton.
//!
//! fidelity: mrtk_ppp_rtk.c NF/NP/NI/NT/NR/NB/NX_RTK + II/IT/IB_RTK macros.
//! state order: position(3/9) | iono per-sat | trop(1/3) | bias per-sat-per-freq

pub const MAXSAT: usize = 300;

#[derive(Clone)]
pub struct StateLayout {
    pub nf: usize,
    pub np: usize,
    pub ni: usize,
    pub nt: usize,
}

impl StateLayout {
    /// fidelity: NP=dynamics?9:3, NI=MAXSAT when iono-est, NT=trop-est?1|3
    pub fn new(nf: usize, dynamics: bool, iono_est: bool, trop_est: i32) -> Self {
        Self {
            nf,
            np: if dynamics { 9 } else { 3 },
            ni: if iono_est { MAXSAT } else { 0 },
            nt: if trop_est == 0 {
                0
            } else if trop_est == 1 {
                1
            } else {
                3
            },
        }
    }
    pub fn nr(&self) -> usize {
        self.np + self.ni + self.nt
    }
    pub fn nb(&self) -> usize {
        MAXSAT * self.nf
    }
    pub fn nx(&self) -> usize {
        self.nr() + self.nb()
    }
    /// iono state index of satellite s (1-based)
    pub fn ii(&self, s: usize) -> usize {
        self.np + s - 1
    }
    /// first trop state index
    pub fn it(&self) -> usize {
        self.np + self.ni
    }
    /// bias state index of satellite s frequency f (0-based freq)
    pub fn ib(&self, s: usize, f: usize) -> usize {
        self.nr() + MAXSAT * f + s - 1
    }
}

// fidelity: initx — reset one state with variance, zeroing its covariance row/col
pub fn initx(x: &mut [f64], p: &mut [f64], nx: usize, xi: f64, var: f64, i: usize) {
    x[i] = xi;
    for j in 0..nx {
        p[i + j * nx] = if i == j { var } else { 0.0 };
        p[j + i * nx] = p[i + j * nx];
    }
}

/// chi-square 95% table (1-100 dof) — fidelity: chisqr[]
pub const CHISQR: [f64; 100] = [
    10.8, 13.8, 16.3, 18.5, 20.5, 22.5, 24.3, 26.1, 27.9, 29.6, 31.3, 32.9, 34.5, 36.1, 37.7, 39.3,
    40.8, 42.3, 43.8, 45.3, 46.8, 48.3, 49.7, 51.2, 52.6, 54.1, 55.5, 56.9, 58.3, 59.7, 61.1, 62.5,
    63.9, 65.2, 66.6, 68.0, 69.3, 70.7, 72.1, 73.4, 74.7, 76.0, 77.3, 78.6, 80.0, 81.3, 82.6, 84.0,
    85.4, 86.7, 88.0, 89.3, 90.6, 91.9, 93.3, 94.7, 96.0, 97.4, 98.7, 100.0, 101.0, 102.0, 103.0,
    104.0, 105.0, 107.0, 108.0, 109.0, 110.0, 112.0, 113.0, 114.0, 115.0, 116.0, 118.0, 119.0,
    120.0, 122.0, 123.0, 125.0, 126.0, 127.0, 128.0, 129.0, 131.0, 132.0, 133.0, 134.0, 135.0,
    137.0, 138.0, 139.0, 140.0, 142.0, 143.0, 144.0, 145.0, 147.0, 148.0, 149.0,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_gps_dualfreq() {
        let l = StateLayout::new(2, false, true, 1);
        assert_eq!(l.np, 3);
        assert_eq!(l.ni, 300);
        assert_eq!(l.nt, 1);
        assert_eq!(l.nr(), 304);
        assert_eq!(l.nx(), 304 + 600);
        assert_eq!(l.ii(1), 3);
        assert_eq!(l.it(), 303);
        assert_eq!(l.ib(1, 0), 304);
        assert_eq!(l.ib(1, 1), 304 + 300);
    }

    #[test]
    fn initx_isolates() {
        let mut x = vec![0.0; 4];
        let mut p = vec![1.0; 16];
        initx(&mut x, &mut p, 4, 5.0, 2.0, 1);
        assert_eq!(x[1], 5.0);
        assert_eq!(p[1 + 4], 2.0); // diagonal
        assert_eq!(p[1], 0.0); // row zeroed
        assert_eq!(p[4], 0.0); // col zeroed
    }
}
