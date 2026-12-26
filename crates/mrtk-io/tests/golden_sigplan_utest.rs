//! fidelity: tests/utest/t_sigplan.c — the reader places every observation at its
//! plan-band slot: for each stored code, its frequency number equals the slot's band.
//! synthetic file identical to upstream, including both default-plan and
//! clas-layout invariants through the reader's plan injection API.
use mrtk_io::sigplan::*;
use std::sync::{Mutex, MutexGuard};

static BDS_TEST_LOCK: Mutex<()> = Mutex::new(());

fn lock_bds_tests() -> MutexGuard<'static, ()> {
    BDS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

struct Bds2Reset;
impl Drop for Bds2Reset {
    fn drop(&mut self) {
        mrtk_nav::bds::set_bds2prn(None);
    }
}

fn synth_file() -> String {
    let mut s = String::new();
    let hdr = [
        "     3.04           OBSERVATION DATA    M                   RINEX VERSION / TYPE",
        "G    3 C1C C2W C5Q                                          SYS / # / OBS TYPES",
        "R    2 C1C C2C                                              SYS / # / OBS TYPES",
        "E    5 C1C C5Q C7Q C6C C8Q                                  SYS / # / OBS TYPES",
        "J    4 C1C C5Q C2L C6L                                      SYS / # / OBS TYPES",
        "S    2 C1C C5I                                              SYS / # / OBS TYPES",
        "C    6 C2I C6I C7I C1P C5P C8X                              SYS / # / OBS TYPES",
        "I    2 C5A C9A                                              SYS / # / OBS TYPES",
        "  2026     1     1     0     0    0.0000000     GPS         TIME OF FIRST OBS",
        "                                                            END OF HEADER",
    ];
    for h in hdr {
        s.push_str(h);
        s.push('\n');
    }
    s.push_str("> 2026 01 01 00 00  0.0000000  0  8\n");
    // one line per satellite, values all nonzero so every surviving type is stored
    for (id, nval) in [
        ("G01", 3),
        ("R01", 2),
        ("E01", 5),
        ("J01", 4),
        ("S20", 2),
        ("C19", 6),
        ("C09", 3),
        ("I01", 2),
    ] {
        let mut line = String::from(id);
        for k in 0..nval {
            line.push_str(&format!("{:14.3}  ", 2.0e7 + 1000.0 * k as f64));
        }
        line.push('\n');
        s.push_str(&line);
    }
    s
}

fn check_invariant(plan: &SigPlan) -> usize {
    let obs =
        mrtk_io::rinex_obs::read_rinex_obs_opt_plan(&synth_file(), "", None, None, Some(plan))
            .unwrap();
    assert_eq!(obs.len(), 8, "8 satellite records");
    let mut nchk = 0;
    let mut saw_bd2 = false;
    for o in &obs {
        let (_sys, prn) = mrtk_io::sig::satno2sysprn(o.sat).unwrap();
        saw_bd2 |= mrtk_nav::bds::is_bds2prn(prn);
        for f in 0..mrtk_io::sig::NFREQ as i32 {
            let e = sigplan_resolve(Some(plan), o, f);
            assert!(e >= 0, "slot {f} resolves");
            if o.code[e as usize] == 0 {
                continue;
            }
            assert_eq!(
                obs_entry_freq_num(o, e),
                sigplan_freq_num(Some(plan), o.sat, f),
                "sat {} slot {} entry {}",
                o.sat,
                f,
                e
            );
            nchk += 1;
        }
    }
    assert!(saw_bd2, "fixture contains a configured BDS-2 satellite");
    nchk
}

#[test]
fn sigplan_invariant() {
    let _guard = lock_bds_tests();
    mrtk_nav::bds::set_bds2prn(Some("C09"));
    let _reset = Bds2Reset;
    let def = SigPlan::default_layout();
    let n = check_invariant(&def);
    assert!(n >= 2 * 8, "enough invariant checks: {n}");

    // claslib layout: GAL slot 1 empty, E5a at slot 2, QZS L2 at slot 1.
    let mut clas = def;
    apply_claslib_ppprtk_obsdef(&mut clas);
    assert!(check_invariant(&clas) > 0, "clas-layout invariant checks");

    // building one plan does not change another or the null/default plan (#600)
    assert_eq!(
        sigplan_freq_num(Some(&def), mrtk_io::sig::satno(mrtk_io::NavSys::Gal, 1), 1),
        5
    );
    assert_eq!(
        sigplan_freq_num(None, mrtk_io::sig::satno(mrtk_io::NavSys::Gal, 1), 1),
        5
    );
}

#[test]
fn sigplan_freq_num_vectors() {
    let def = SigPlan::default_layout();
    // upstream: gal slot1 = E5a(5); clas layout moves it out
    assert_eq!(freq_idx2freq_num(SYS_GAL, 1, Some(&def)), 5);
    assert_eq!(
        freq_idx2freq_num(SYS_GAL, 1, None),
        5,
        "null plan = default"
    );
    let mut clas = def;
    apply_claslib_ppprtk_obsdef(&mut clas);
    assert_eq!(
        freq_idx2freq_num(SYS_GAL, 1, Some(&clas)),
        0,
        "clas gal slot1 empty"
    );
    assert_eq!(
        freq_idx2freq_num(SYS_QZS, 1, Some(&clas)),
        2,
        "clas qzs slot1 = L2"
    );
    assert_eq!(
        freq_idx2freq_num(SYS_GAL, 2, Some(&clas)),
        5,
        "clas gal slot2 = E5a"
    );
}

#[test]
fn upstream_satellite_lookup_resolver_and_entry_vectors() {
    use mrtk_io::sig::{satno, NEXOBS, NFREQ};
    use mrtk_io::NavSys;

    let _guard = lock_bds_tests();
    mrtk_nav::bds::set_bds2prn(Some("C09"));
    let _reset = Bds2Reset;
    let def = SigPlan::default_layout();
    let gps = satno(NavSys::Gps, 1);
    let gal = satno(NavSys::Gal, 1);
    let qzs = satno(NavSys::Qzs, 193);
    assert_eq!(sigplan_freq_num(Some(&def), gps, 0), 1);
    assert_eq!(sigplan_freq_num(Some(&def), gps, 1), 2);
    assert_eq!(sigplan_freq_num(Some(&def), satno(NavSys::Glo, 1), 1), 2);
    assert_eq!(sigplan_freq_num(Some(&def), gal, 1), 5);
    assert_eq!(sigplan_freq_num(Some(&def), qzs, 1), 5);
    assert_eq!(sigplan_freq_num(Some(&def), satno(NavSys::Sbs, 120), 1), 5);
    assert_eq!(sigplan_freq_num(Some(&def), satno(NavSys::Cmp, 19), 0), 2);
    assert_eq!(sigplan_freq_num(Some(&def), satno(NavSys::Cmp, 19), 1), 6);
    assert_eq!(sigplan_freq_num(Some(&def), satno(NavSys::Irn, 1), 0), 5);
    assert_eq!(sigplan_freq_num(Some(&def), satno(NavSys::Irn, 1), 1), 9);
    assert_eq!(sigplan_freq_num(Some(&def), satno(NavSys::Cmp, 9), 0), 2);
    assert_eq!(sigplan_freq_num(Some(&def), satno(NavSys::Cmp, 19), 3), 1);
    assert_eq!(sigplan_freq_num(Some(&def), satno(NavSys::Cmp, 9), 3), 0);
    assert_eq!(sigplan_freq_num(Some(&def), gps, 2), 5);
    assert_eq!(sigplan_freq_num(Some(&def), gal, 2), 7);
    assert_eq!(sigplan_freq_num(Some(&def), qzs, 2), 2);
    assert_eq!(sigplan_freq_num(Some(&def), gps, -1), 0);
    assert_eq!(sigplan_freq_num(Some(&def), gps, NFREQ as i32), 0);
    assert_eq!(sigplan_freq_num(Some(&def), 0, 0), 0);

    let mut obs = mrtk_io::rinex_obs::Obs::default();
    obs.sat = gal;
    for f in 0..NFREQ as i32 {
        assert_eq!(sigplan_resolve(Some(&def), &obs, f), f);
    }
    assert_eq!(sigplan_resolve(Some(&def), &obs, -1), -1);
    assert_eq!(sigplan_resolve(Some(&def), &obs, NFREQ as i32), -1);

    obs.p[1] = 2.1e7;
    obs.l[1] = 1.1e8;
    obs.d[1] = -1234.5;
    obs.snr[1] = 45.0;
    obs.lli[1] = 3;
    obs.code[1] = ((b'5' as u16) << 8) | b'Q' as u16;
    let e = sigplan_resolve(Some(&def), &obs, 1) as usize;
    assert_eq!(obs_p(&obs, e as i32), 2.1e7);
    assert_eq!(obs_l(&obs, e as i32), 1.1e8);
    assert_eq!(obs_d(&obs, e as i32), -1234.5);
    assert_eq!(obs_snr_units(&obs, e as i32), 45000);
    assert_eq!(obs_lli(&obs, e as i32), 3);
    assert_eq!(obs_code(&obs, e as i32), obs2code("5Q"));
    assert_eq!(obs_entry_freq_num(&obs, e as i32), 5);
    let e = sigplan_resolve(Some(&def), &obs, NFREQ as i32);
    assert_eq!(e, -1);
    assert_eq!(obs_p(&obs, e), 0.0);
    assert_eq!(obs_l(&obs, e), 0.0);
    assert_eq!(obs_d(&obs, e), 0.0);
    assert_eq!(obs_snr_units(&obs, e), 0);
    assert_eq!(obs_lli(&obs, e), 0);
    assert_eq!(obs_code(&obs, e), 0);

    obs.code[0] = ((b'1' as u16) << 8) | b'C' as u16;
    assert_eq!(obs_entry_freq_num(&obs, 0), 1);
    assert_eq!(obs_entry_freq_num(&obs, 1), 5);
    assert_eq!(obs_entry_freq_num(&obs, (NFREQ + NEXOBS - 1) as i32), 0);
    assert_eq!(obs_entry_freq_num(&obs, -1), 0);
    assert_eq!(obs_entry_freq_num(&obs, (NFREQ + NEXOBS) as i32), 0);
}
