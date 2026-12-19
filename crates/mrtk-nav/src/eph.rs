//! Broadcast ephemeris types mirroring upstream eph_t/geph_t 1:1.

use mrtk_core::time::Gtime;

pub const MAXDTOE: f64 = 7200.0;
pub const MAXDTOE_QZS: f64 = 7200.0;
pub const MAXDTOE_GAL: f64 = 14400.0;
pub const MAXDTOE_CMP: f64 = 21600.0;
pub const MAXDTOE_GLO: f64 = 1800.0;
pub const MAXDTOE_IRN: f64 = 7200.0;

/// GPS/GAL/QZS/BDS/IRN broadcast ephemeris. fidelity: eph_t
#[derive(Debug, Clone, Copy, Default)]
pub struct Eph {
    pub sat: i32,
    pub iode: i32,
    pub iodc: i32,
    pub sva: i32,
    pub svh: i32,
    pub week: i32,
    pub code: i32,
    pub flag: i32,
    pub toe: Gtime,
    pub toc: Gtime,
    pub ttr: Gtime,
    pub a: f64,
    pub e: f64,
    pub i0: f64,
    pub omg0: f64,
    pub omg: f64,
    pub m0: f64,
    pub deln: f64,
    pub omgd: f64,
    pub idot: f64,
    pub crc: f64,
    pub crs: f64,
    pub cuc: f64,
    pub cus: f64,
    pub cic: f64,
    pub cis: f64,
    pub toes: f64,
    pub fit: f64,
    pub f0: f64,
    pub f1: f64,
    pub f2: f64,
    pub tgd: [f64; 6],
    pub adot: f64,
    pub ndot: f64,
}

/// GLONASS broadcast ephemeris. fidelity: geph_t
#[derive(Debug, Clone, Copy, Default)]
pub struct Geph {
    pub sat: i32,
    pub iode: i32,
    pub frq: i32,
    pub svh: i32,
    /// rinex 3.05 BROADCAST ORBIT-4 status flags (fidelity: geph.flags)
    pub flags: i32,
    pub sva: i32,
    pub age: i32,
    pub toe: Gtime,
    pub tof: Gtime,
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub acc: [f64; 3],
    pub taun: f64,
    pub gamn: f64,
    pub dtaun: f64,
}

#[derive(Debug, Default)]
pub struct Nav {
    pub ion_gps: [f64; 8],
    pub eph: Vec<Eph>,
    pub geph: Vec<Geph>,
}

impl Nav {
    /// Max time difference to toe by constellation. fidelity: maxdtoe selection in seleph
    fn maxdtoe_for(sat: i32) -> f64 {
        // simplified system bands of upstream satno(): GPS 1-32, GLO, GAL, QZS, BDS ranges.
        // selection tolerance only; exact satno logic lives in mrtk-io (Task 8).
        match sat {
            41..=71 => MAXDTOE_GLO,   // GLONASS band (approximate upstream numbering)
            201..=236 => MAXDTOE_GAL, // Galileo
            237..=300 => MAXDTOE_CMP, // BDS (rough band, refined with sigplan in io task)
            _ => MAXDTOE,
        }
    }

    /// Ephemeris selection: closest toe within tolerance. fidelity: seleph (mrtk_eph.c)
    pub fn eph_for(&self, sat: i32, time: Gtime) -> Option<&Eph> {
        let tmax = Self::maxdtoe_for(sat);
        let mut best: Option<&Eph> = None;
        let mut best_dt = tmax;
        for e in &self.eph {
            if e.sat != sat {
                continue;
            }
            // fidelity: seleph Galileo branch — I/NAV selection requires data-source
            // bit 9 and ephemeris toe strictly before the epoch (AOD > 0)
            if (60..=95).contains(&sat) {
                if e.code & (1 << 9) == 0 {
                    continue;
                }
                if e.toe.timediff(&time) >= 0.0 {
                    continue;
                }
            }
            let dt = time.timediff(&e.toe).abs();
            if dt > tmax {
                continue;
            }
            if best.is_none() || dt <= best_dt {
                best = Some(e);
                best_dt = dt;
            }
        }
        best
    }

    /// GLONASS ephemeris selection: closest toe within MAXDTOE_GLO. fidelity: selgeph
    pub fn geph_for(&self, sat: i32, time: Gtime) -> Option<&Geph> {
        let mut best: Option<&Geph> = None;
        let mut best_dt = MAXDTOE_GLO + 1.0;
        for g in &self.geph {
            if g.sat != sat {
                continue;
            }
            let dt = g.toe.timediff(&time).abs();
            if dt > MAXDTOE_GLO {
                continue;
            }
            if dt <= best_dt {
                best = Some(g);
                best_dt = dt;
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seleph_picks_closest_toe_within_tolerance() {
        let mut nav = Nav::default();
        let e1 = Eph {
            sat: 1,
            week: 2000,
            toe: Gtime::gpst(2000, 100000.0),
            ..Default::default()
        };
        let mut e2 = e1;
        e2.toe = Gtime::gpst(2000, 104000.0);
        e2.iode = 7;
        nav.eph = vec![e1, e2];
        let t = Gtime::gpst(2000, 103900.0);
        assert_eq!(nav.eph_for(1, t).unwrap().iode, 7);
        // beyond MAXDTOE (7200) of both: latest toe 104000 + 7200 = 111200
        let far = Gtime::gpst(2000, 111201.0);
        assert!(nav.eph_for(1, far).is_none());
    }
}
