//! Golden SPP comparison: Rust pntpos vs MRTKLIB C pntpos on the same epoch.
//! C reference (gen3.c, multi-GNSS ns=56, and GPS-only semantics differ slightly —
//! so tolerance is metres-level for the cross-config comparison and we document it).

use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_io::sig::satno2sysprn;
use mrtk_spp::{pntpos, SppObs, SppOptions};
use std::collections::BTreeMap;
use std::path::Path;

#[ignore = "requires external IGS dataset; set MRTK_TEST_DATA and run cargo test -- --ignored"]
#[test]
fn compare_first_epoch_vs_c_reference() {
    let dir = std::env::var("MRTK_TEST_DATA")
        .expect("MRTK_TEST_DATA must be set for ignored real-data tests");
    let nav = read_rinex_nav(&Path::new(&dir).join("BRDM00DLR_S_20261210000_01D_MN.rnx")).unwrap();
    let obs = read_rinex_obs(&Path::new(&dir).join("ECJ02_26050100_01H.obs")).unwrap();

    let mut epochs: BTreeMap<i64, Vec<SppObs>> = BTreeMap::new();
    for o in &obs {
        let Some((sys, _)) = satno2sysprn(o.sat) else {
            continue;
        };
        if o.p[0] == 0.0 {
            continue;
        }
        epochs.entry(o.time.sec).or_default().push(SppObs {
            time: o.time,
            sat: o.sat,
            sys,
            p: o.p[0],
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
    let (_sec, epobs) = epochs.iter().next().unwrap();
    let sol = pntpos(
        epobs,
        &nav,
        &SppOptions {
            use_iflc: false,
            ..SppOptions::default()
        },
        &[0.0; 8],
    )
    .expect("no solution");
    println!(
        "rust rr={:.4},{:.4},{:.4} ns={}",
        sol.rr[0], sol.rr[1], sol.rr[2], sol.ns
    );
    // C reference multi-GNSS: rr=(-3961914.2616, 3349000.2226, 3698219.7309)
    let cref = [-3961914.2616, 3349000.2226, 3698219.7309];
    let d = ((sol.rr[0] - cref[0]).powi(2)
        + (sol.rr[1] - cref[1]).powi(2)
        + (sol.rr[2] - cref[2]).powi(2))
    .sqrt();
    println!("distance vs C multi-gnss ref: {d:.3} m");
    // cross-config comparison: the archived C reference is full multi-GNSS
    // (ns=56), while this lane builds its own observation subset. GLONASS
    // ephemeris parsing and GLO clocks do exist in the current crate; the loose
    // bound remains only because the reference was generated under a different
    // configuration. It catches gross frame/sign/km-scale errors, but must not
    // be cited as display-precision fidelity. Tightening requires regenerating
    // a same-config reference rather than merely widening assertions here.
    assert!(d < 30.0, "d={d}");
}
