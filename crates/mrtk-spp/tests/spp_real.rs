//! End-to-end SPP validation on real IGS data (env-gated MRTK_TEST_DATA).
//! Parses ECJ02 obs + BRDM nav, runs pntpos on first epochs, sanity-checks the solution.

use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_io::sig::satno2sysprn;
use mrtk_nav::satpos::NavSys;
use mrtk_spp::{pntpos, SppObs, SppOptions};
use std::collections::BTreeMap;
use std::path::Path;

#[ignore = "requires external IGS dataset; set MRTK_TEST_DATA and run cargo test -- --ignored"]
#[test]
fn spp_first_epochs_real() {
    let dir = std::env::var("MRTK_TEST_DATA")
        .expect("MRTK_TEST_DATA must be set for ignored real-data tests");
    let obs_path = Path::new(&dir).join("ECJ02_26050100_01H.obs");
    let nav_path = Path::new(&dir).join("BRDM00DLR_S_20261210000_01D_MN.rnx");
    assert!(
        obs_path.exists() && nav_path.exists(),
        "required SPP real-data inputs missing"
    );
    let nav = read_rinex_nav(&nav_path).unwrap();
    let obs = read_rinex_obs(&obs_path).unwrap();
    assert!(!obs.is_empty());

    // group by epoch
    let mut epochs: BTreeMap<i64, Vec<SppObs>> = BTreeMap::new();
    for o in &obs {
        let Some((sys, _prn)) = satno2sysprn(o.sat) else {
            continue;
        };
        if sys != NavSys::Gps {
            continue; // this fixture sanity lane intentionally uses GPS only
        }
        let p = o.p[0];
        if p == 0.0 {
            continue;
        }
        epochs.entry(o.time.sec).or_default().push(SppObs {
            time: o.time,
            sat: o.sat,
            sys,
            p,
            snr: o.snr[0],
            snr2: 0.0,
            freq2_idx: 1,
            code: 0,
            code2: 0,
            p2: 0.0,
            l: o.l[0],
            d: o.d[0],
            lli: o.lli[0],
        });
    }
    let opt = SppOptions {
        use_iflc: false,
        ..SppOptions::default()
    };
    let ion = [0.0f64; 8]; // default Klobuchar params
    let mut solutions = 0;
    let mut first_pos: Option<[f64; 3]> = None;
    let mut max_drift = 0.0f64;
    for (_sec, epobs) in epochs.iter().take(20) {
        if epobs.len() < 5 {
            continue;
        }
        if let Some(sol) = pntpos(epobs, &nav, &opt, &ion) {
            assert!(sol.converged, "did not converge");
            assert!(sol.ns >= 4);
            let r = (sol.rr[0].powi(2) + sol.rr[1].powi(2) + sol.rr[2].powi(2)).sqrt();
            assert!(r > 6300e3 && r < 6500e3, "earth radius scale r={r}");
            if let Some(fp) = first_pos {
                let d = ((sol.rr[0] - fp[0]).powi(2)
                    + (sol.rr[1] - fp[1]).powi(2)
                    + (sol.rr[2] - fp[2]).powi(2))
                .sqrt();
                max_drift = max_drift.max(d);
            } else {
                first_pos = Some(sol.rr);
            }
            solutions += 1;
        }
    }
    assert!(solutions >= 3, "solutions={solutions}");
    // static receiver: epoch-to-epoch drift must be small
    assert!(max_drift < 50.0, "drift={max_drift}");
}
