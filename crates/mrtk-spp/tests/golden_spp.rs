//! Golden SPP comparison: Rust pntpos vs MRTKLIB C pntpos on the same epoch.
//! C reference (gen3.c, multi-GNSS ns=56, and GPS-only semantics differ slightly —
//! so tolerance is metres-level for the cross-config comparison and we document it).

use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_io::sig::satno2sysprn;
use mrtk_spp::{pntpos, SppObs, SppOptions};
use std::collections::BTreeMap;
use std::path::Path;

#[test]
fn compare_first_epoch_vs_c_reference() {
    let Ok(dir) = std::env::var("MRTK_TEST_DATA") else {
        return;
    };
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
    // cross-config comparison: C reference is full multi-GNSS incl. GLONASS (ns=56),
    // Rust v1 lacks GLONASS ephemeris (geph) parsing, so the satellite sets differ and
    // a few metres of solution difference is EXPECTED, not a fidelity failure.
    // The hard bound catches gross errors (wrong frame, sign flips, km-scale bugs).
    // TODO(M2 completion): implement geph parsing + GLO clocks, then tighten to <1.0 m
    // with same-config comparison.
    assert!(d < 30.0, "d={d}");
}
