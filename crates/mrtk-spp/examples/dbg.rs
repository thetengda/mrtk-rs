use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_io::sig::satno2sysprn;
use mrtk_nav::satpos::NavSys;
use mrtk_spp::{pntpos, SppObs, SppOptions};
use std::collections::BTreeMap;
use std::path::Path;
fn main() {
    let dir = std::env::var("MRTK_TEST_DATA").unwrap_or_else(|_| "/tmp/rnxtest".into());
    let nav = read_rinex_nav(&Path::new(&dir).join("BRDM00DLR_S_20261210000_01D_MN.rnx")).unwrap();
    let obs = read_rinex_obs(&Path::new(&dir).join("ECJ02_26050100_01H.obs")).unwrap();
    let mut epochs: BTreeMap<i64, Vec<SppObs>> = BTreeMap::new();
    for o in &obs {
        let Some((sys, _)) = satno2sysprn(o.sat) else {
            continue;
        };
        if sys == NavSys::Irn || sys == NavSys::Sbs || sys == NavSys::Glo {
            continue;
        }
        if o.p[0] == 0.0 {
            continue;
        }
        epochs.entry(o.time.sec).or_default().push(SppObs {
            time: o.time,
            sat: o.sat,
            sys,
            p: o.p[0],
            snr: o.snr[0],
        });
    }
    let (_, epobs) = epochs.iter().next().unwrap();
    let sol = pntpos(epobs, &nav, &SppOptions::default(), &nav.ion_gps).unwrap();
    println!("ns={} rr={:?}", sol.ns, sol.rr);
}
