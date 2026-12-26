//! dump per-epoch SPP positions in geodetic form for comparison with mrtk post reference
use mrtk_core::coord::ecef2pos;
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_io::sig::satno2sysprn;
use mrtk_nav::satpos::NavSys;
use mrtk_spp::{SppObs, SppOptions};
use std::collections::BTreeMap;
use std::path::Path;

fn main() {
    let dir = std::env::var("MRTK_TEST_DATA").unwrap_or_else(|_| "/tmp/rnxtest".into());
    let nav = read_rinex_nav(&Path::new(&dir).join("BRDM00DLR_S_20261210000_01D_MN.rnx")).unwrap();
    let obs = read_rinex_obs(&Path::new(&dir).join("ECJ02_26050100_01H.obs")).unwrap();
    let mut epochs: BTreeMap<(i64, i64), Vec<SppObs>> = BTreeMap::new();
    for o in &obs {
        let Some((sys, _)) = satno2sysprn(o.sat) else {
            continue;
        };
        if sys == NavSys::Irn || sys == NavSys::Sbs {
            continue;
        }
        if o.p[0] == 0.0 {
            continue;
        }
        // key by sec + nanos to separate sub-second epochs
        let key = (o.time.sec, (o.time.frac * 1e9) as i64);
        epochs.entry(key).or_default().push(SppObs {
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
    let opt = SppOptions::default();
    // fidelity: warm-start — seed with RINEX approx position, carry across epochs
    let mut x0 = [0.0f64; 10];
    x0[0] = -3961912.6242;
    x0[1] = 3349002.1820;
    x0[2] = 3698221.9955;

    let ion = nav.ion_gps;
    for ((sec, nanos), epobs) in &epochs {
        if epobs.len() < 5 {
            continue;
        }
        if let Some(sol) = mrtk_spp::pntpos_with_init(epobs, &nav, &opt, &ion, &mut x0) {
            let pos = ecef2pos(&sol.rr);
            let (week, tow) = sol.time.time2gpst();
            let tow = tow + (*sec as f64 - sol.time.sec as f64) + *nanos as f64 / 1e9;
            let _ = tow;
            println!(
                "{} {:.3} {:.9} {:.9} {:.4} {} {}",
                week,
                sol.time.time2gpst().1,
                pos[0].to_degrees(),
                pos[1].to_degrees(),
                pos[2],
                sol.ns,
                if sol.converged { 5 } else { 0 }
            );
        }
    }
}
