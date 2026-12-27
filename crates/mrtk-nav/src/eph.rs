//! Broadcast ephemeris types mirroring upstream eph_t/geph_t 1:1.

use mrtk_core::time::Gtime;

pub const MAXSAT: usize = 221;
pub const MAXRCV: usize = 64;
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
    /// message type: 0=LNAV/D1 legacy, 1=CNAV, 2=CNV2/CNV1, 3=CNV2, 4=CNV3 —
    /// fidelity: eph_t.type; seleph SSR filtering keys on it (ssr_navtype)
    pub type_: i32,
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

/// SBAS ephemeris. fidelity: seph_t
#[derive(Debug, Clone, Copy, Default)]
pub struct Seph {
    pub sat: i32,
    pub t0: Gtime,
    pub tof: Gtime,
    pub sva: i32,
    pub svh: i32,
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub acc: [f64; 3],
    pub af0: f64,
    pub af1: f64,
}

#[derive(Debug)]
pub struct Nav {
    pub ion_gps: [f64; 8],
    pub ion_gal: [f64; 4],
    pub ion_qzs: [f64; 8],
    pub ion_cmp: [f64; 8],
    pub ion_irn: [f64; 8],
    pub utc_gps: [f64; 8],
    pub utc_glo: [f64; 8],
    pub utc_gal: [f64; 8],
    pub utc_qzs: [f64; 8],
    pub utc_cmp: [f64; 8],
    pub utc_irn: [f64; 9],
    pub utc_sbs: [f64; 4],
    /// satellite differential code biases in metres. fidelity: nav_t.cbias
    /// slots 0/1/2 = P1-P2, P1-C1, P2-C2.
    pub cbias: [[f64; 3]; MAXSAT],
    /// receiver differential code biases in metres. fidelity: nav_t.rbias
    /// [receiver][GPS/GLO][bias type]; postpos station-name matching remains
    /// a separate gap because the Rust input chain has no sta_t object yet.
    pub rbias: [[[f64; 3]; 2]; MAXRCV],
    pub eph: Vec<Eph>,
    pub geph: Vec<Geph>,
    /// SBAS ephemerides in upstream paired current/previous slots.
    pub seph: Vec<Seph>,
    /// ephemeris selection mode per system — fidelity: nav->eph_sel (getseleph/setseleph);
    /// for BDS sel==1 selects the PPP-B2b B-CNAV records in seleph
    pub eph_sel: [i32; 6],
    /// previous-epoch ephemerides, 2 slots per satellite — fidelity: nav->eph_prev;
    /// seleph falls back to them for SSR iode matching when current records don't
    pub eph_prev: Vec<Eph>,
    /// MADOCA-PPP ionospheric correction store — fidelity: nav->pppiono.
    /// Upstream allocates it only for realtime MADOCA iono configurations.
    pub pppiono: Option<crate::pppiono::PppIono>,
}

impl Default for Nav {
    fn default() -> Self {
        Self {
            ion_gps: [0.0; 8],
            ion_gal: [0.0; 4],
            ion_qzs: [0.0; 8],
            ion_cmp: [0.0; 8],
            ion_irn: [0.0; 8],
            utc_gps: [0.0; 8],
            utc_glo: [0.0; 8],
            utc_gal: [0.0; 8],
            utc_qzs: [0.0; 8],
            utc_cmp: [0.0; 8],
            utc_irn: [0.0; 9],
            utc_sbs: [0.0; 4],
            cbias: [[0.0; 3]; MAXSAT],
            rbias: [[[0.0; 3]; 2]; MAXRCV],
            eph: Vec::new(),
            geph: Vec::new(),
            seph: Vec::new(),
            eph_sel: [0; 6],
            eph_prev: Vec::new(),
            pppiono: None,
        }
    }
}

/// sort and unique broadcast ephemerides. fidelity: uniqnav/uniqeph/uniqgeph —
/// ephemerides sort by integer ttr/toe/sat seconds; uniqueness keys are
/// sat+iode+type plus the Galileo I/NAV/F/NAV code bits, GLONASS sat+toe+svh.
pub fn uniqnav(nav: &mut Nav) {
    nav.eph.sort_by(|a, b| {
        a.ttr
            .sec
            .cmp(&b.ttr.sec)
            .then_with(|| a.toe.sec.cmp(&b.toe.sec))
            .then_with(|| a.sat.cmp(&b.sat))
    });
    let mut eph: Vec<Eph> = Vec::with_capacity(nav.eph.len());
    for e in nav.eph.drain(..) {
        let duplicate = eph.last().is_some_and(|last| {
            last.sat == e.sat
                && last.iode == e.iode
                && last.type_ == e.type_
                && !(crate::satpos::satsys(e.sat).0 == crate::satpos::NavSys::Gal
                    && (e.code & 0x300) != (last.code & 0x300))
        });
        if !duplicate {
            eph.push(e);
        }
    }
    nav.eph = eph;

    nav.geph.sort_by(|a, b| {
        a.tof
            .sec
            .cmp(&b.tof.sec)
            .then_with(|| a.toe.sec.cmp(&b.toe.sec))
            .then_with(|| a.sat.cmp(&b.sat))
    });
    let mut geph: Vec<Geph> = Vec::with_capacity(nav.geph.len());
    for e in nav.geph.drain(..) {
        let duplicate = eph_last_geph(&geph).is_some_and(|last| {
            last.sat == e.sat && last.toe.sec == e.toe.sec && last.svh == e.svh
        });
        if !duplicate {
            geph.push(e);
        }
    }
    nav.geph = geph;
}

fn eph_last_geph(rows: &[Geph]) -> Option<&Geph> {
    rows.last()
}

impl Nav {
    /// Ephemeris selection for broadcast positioning. fidelity: seleph with
    /// iode=-1 — nearest toe plus the full system/message-selection rules.
    pub fn eph_for(&self, sat: i32, time: Gtime) -> Option<&Eph> {
        self.seleph(time, sat, -1)
    }

    /// GLONASS ephemeris selection: closest toe within MAXDTOE_GLO. fidelity: selgeph
    /// ephemeris selection mode of a system — fidelity: getseleph (index into eph_sel
    /// follows the upstream order gps,glo,gal,qzs,cmp,irn)
    pub fn getseleph(&self, sys_idx: usize) -> i32 {
        self.eph_sel[sys_idx.min(5)]
    }

    pub fn setseleph(&mut self, sys_idx: usize, v: i32) {
        self.eph_sel[sys_idx.min(5)] = v;
    }

    /// fidelity: seleph — SSR-aware ephemeris selection. iode >= 0 restricts to the
    /// SSR-referenced legacy message types (ssr_navtype) and exact IODE matches, with
    /// fallback to eph_prev; iode < 0 is plain broadcast use (nearest toe).
    pub fn seleph(&self, time: Gtime, sat: i32, iode: i32) -> Option<&Eph> {
        use crate::satpos::satsys;
        let (sys, _) = satsys(sat);
        let sys_idx = match sys {
            crate::satpos::NavSys::Gps => 0,
            crate::satpos::NavSys::Gal => 2,
            crate::satpos::NavSys::Qzs => 3,
            crate::satpos::NavSys::Cmp => 4,
            crate::satpos::NavSys::Irn => 5,
            _ => 0,
        };
        let tmax = match sys {
            crate::satpos::NavSys::Gal => MAXDTOE_GAL,
            crate::satpos::NavSys::Qzs => MAXDTOE_QZS + 1.0,
            crate::satpos::NavSys::Cmp => MAXDTOE_CMP + 1.0,
            crate::satpos::NavSys::Irn => MAXDTOE_IRN + 1.0,
            _ => MAXDTOE + 1.0,
        };
        let sel = self.eph_sel[sys_idx];
        let is_cmp = sys == crate::satpos::NavSys::Cmp;
        let is_gal = sys == crate::satpos::NavSys::Gal;
        // fidelity: ssr_navtype — GPS/QZS legacy only, BDS legacy unless PPP-B2b mode
        let navtype_ok = |type_: i32| -> bool {
            if matches!(sys, crate::satpos::NavSys::Gps | crate::satpos::NavSys::Qzs) {
                return type_ == 0;
            }
            if is_cmp && sel != 1 {
                return type_ < 2;
            }
            true
        };
        let iode_match = |e: &Eph| -> bool {
            if iode < 0 {
                return true;
            }
            if is_cmp {
                if sel == 1 {
                    // PPP-B2b: match explicit CNAV1/2 iode (types 2/3)
                    (e.type_ == 2 || e.type_ == 3) && e.iode == iode
                } else {
                    // D1/D2: toes-derived CSSR iode
                    (e.toes as i32).rem_euclid(2048) == (iode * 8).rem_euclid(2048)
                }
            } else {
                e.iode == iode
            }
        };
        let gal_ok = |e: &Eph, time: Gtime| -> bool {
            let gsel = self.eph_sel[2];
            if gsel == 0 && e.code & (1 << 9) == 0 {
                return false; // I/NAV required
            }
            if gsel == 1 && e.code & (1 << 8) == 0 {
                return false; // F/NAV required
            }
            e.toe.timediff(&time) < 0.0 // AOD > 0 required
        };
        let mut best: Option<&Eph> = None;
        let mut tmin = tmax + 1.0;
        for e in &self.eph {
            if e.sat != sat {
                continue;
            }
            if iode >= 0 && !navtype_ok(e.type_) {
                continue;
            }
            if iode >= 0 && !iode_match(e) {
                continue;
            }
            if is_cmp && sel == 1 && !(e.type_ == 2 || e.type_ == 3) {
                continue;
            }
            if is_gal && !gal_ok(e, time) {
                continue;
            }
            let t = e.toe.timediff(&time).abs();
            if t > tmax {
                continue;
            }
            if iode >= 0 {
                return Some(e);
            }
            if t <= tmin {
                best = Some(e);
                tmin = t;
            }
        }
        if iode >= 0 {
            // fidelity: eph_prev fallback — slot_count 2 for GAL/PPP-B2b-BDS else 1
            let slot_count = if is_gal || (is_cmp && sel == 1) { 2 } else { 1 };
            for k in 0..slot_count {
                let slot = (sat - 1) as usize + 221 * k;
                let Some(e) = self.eph_prev.get(slot) else {
                    continue;
                };
                if e.sat != sat || !navtype_ok(e.type_) {
                    continue;
                }
                if !iode_match(e) {
                    continue;
                }
                if is_cmp && sel == 1 && !(e.type_ == 2 || e.type_ == 3) {
                    continue;
                }
                if is_gal && !gal_ok(e, time) {
                    continue;
                }
                if e.toe.timediff(&time).abs() > tmax {
                    continue;
                }
                return Some(e);
            }
            return None;
        }
        best
    }

    /// SBAS ephemeris selection. fidelity: selseph — closest toe within 360 s,
    /// scanning the upstream paired current/previous table in slot order.
    pub fn seph_for(&self, sat: i32, time: Gtime) -> Option<&Seph> {
        let mut best: Option<(usize, f64)> = None;
        for (i, seph) in self.seph.iter().enumerate() {
            if seph.sat != sat {
                continue;
            }
            let t = seph.t0.timediff(&time).abs();
            if t > 360.0 {
                continue;
            }
            if best.is_none_or(|(_, min)| t <= min) {
                best = Some((i, t));
            }
        }
        best.map(|(i, _)| &self.seph[i])
    }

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
        // upstream GPS tmax is MAXDTOE+1: latest toe 104000 + 7201 = 111201
        // is still selectable; 111202 is beyond tolerance.
        assert!(nav.eph_for(1, Gtime::gpst(2000, 111201.0)).is_some());
        let far = Gtime::gpst(2000, 111202.0);
        assert!(nav.eph_for(1, far).is_none());
    }

    #[test]
    fn seleph_uses_system_specific_maxdtoe_like_upstream() {
        let mut nav = Nav::default();
        let gal = Eph {
            sat: 60, // E01 in canonical upstream numbering
            code: 1 << 9,
            toe: Gtime::gpst(2000, 100000.0),
            ..Default::default()
        };
        let bds = Eph {
            sat: 106, // C01
            toe: Gtime::gpst(2000, 100000.0),
            ..Default::default()
        };
        nav.eph = vec![gal, bds];
        assert!(
            nav.eph_for(60, Gtime::gpst(2000, 114400.0)).is_some(),
            "GAL exactly 14400 s"
        );
        assert!(nav.eph_for(60, Gtime::gpst(2000, 114401.0)).is_none());
        assert!(
            nav.eph_for(106, Gtime::gpst(2000, 121600.0)).is_some(),
            "BDS within 21601 s"
        );
        assert!(nav.eph_for(106, Gtime::gpst(2000, 121602.0)).is_none());
    }

    #[test]
    fn eph_for_honors_galileo_inav_fnav_selection_like_upstream() {
        let mut nav = Nav::default();
        let time = Gtime::gpst(2000, 100000.0);
        let fnav = Eph {
            sat: 60,
            code: 1 << 8,
            iode: 8,
            toe: Gtime::gpst(2000, 99000.0),
            ..Default::default()
        };
        let mut inav = fnav;
        inav.code = 1 << 9;
        inav.iode = 9;
        inav.toe = Gtime::gpst(2000, 99500.0);
        nav.eph = vec![fnav, inav];
        assert_eq!(nav.eph_for(60, time).unwrap().iode, 9, "default I/NAV");
        nav.setseleph(2, 1);
        assert_eq!(nav.eph_for(60, time).unwrap().iode, 8, "selected F/NAV");
    }

    #[test]
    fn uniqnav_dedups_like_upstream_but_keeps_galileo_nav_types() {
        let mut nav = Nav::default();
        let e = Eph {
            sat: 1,
            iode: 11,
            toe: Gtime::gpst(2000, 100000.0),
            ttr: Gtime::gpst(2000, 90000.0),
            ..Default::default()
        };
        let mut gal_a = e;
        gal_a.sat = 60;
        gal_a.code = 0x100;
        let mut gal_b = gal_a;
        gal_b.code = 0x200;
        nav.eph = vec![e, e, gal_a, gal_b];
        uniqnav(&mut nav);
        assert_eq!(
            nav.eph.len(),
            3,
            "GPS duplicate removed; GAL I/F-NAV retained"
        );

        let g = Geph {
            sat: 33,
            svh: 0,
            toe: Gtime::gpst(2000, 100000.0),
            tof: Gtime::gpst(2000, 100100.0),
            ..Default::default()
        };
        let mut gh = g;
        gh.svh = 1;
        nav.geph = vec![g, g, gh];
        uniqnav(&mut nav);
        assert_eq!(
            nav.geph.len(),
            2,
            "GLONASS svh participates in upstream key"
        );
    }
}
