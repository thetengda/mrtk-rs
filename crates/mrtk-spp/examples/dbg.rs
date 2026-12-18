use mrtk_core::coord::CLIGHT;
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_io::sig::satno2sysprn;
use mrtk_nav::ephclk::ephclk_with;
use mrtk_nav::satpos::satpos_eph;
use std::collections::BTreeMap;
use std::path::Path;

fn main() {
    let dir = std::env::var("MRTK_TEST_DATA").unwrap_or_else(|_| "/tmp/rnxtest".into());
    let nav = read_rinex_nav(&Path::new(&dir).join("BRDM00DLR_S_20261210000_01D_MN.rnx")).unwrap();
    let obs = read_rinex_obs(&Path::new(&dir).join("ECJ02_26050100_01H.obs")).unwrap();
    let mut epochs: BTreeMap<i64, Vec<_>> = BTreeMap::new();
    for o in &obs {
        epochs.entry(o.time.sec).or_default().push(o);
    }
    let (_, epobs) = epochs.iter().next().unwrap();
    for o in epobs.iter() {
        if satno2sysprn(o.sat).is_none() {
            continue;
        }
        let p = o.p[0];
        if p == 0.0 {
            continue;
        }
        let Some(eph) = nav.eph_for(o.sat, o.time) else {
            continue;
        };
        let mut t = o.time.timeadd(-p / CLIGHT);
        let Some(dt) = ephclk_with(t, eph) else {
            continue;
        };
        t = t.timeadd(-dt);
        let sp = satpos_eph(t, eph);
        let ep = t.epoch();
        println!(
            "{:02.0}/{:02.0} {:02.0}:{:02.0}:{:06.3} sat={:2} rs={:13.3} {:13.3} {:13.3} dts={:11.3} var={:7.3}",
            ep[1], ep[2], ep[3], ep[4], ep[5], o.sat, sp.rs[0], sp.rs[1], sp.rs[2], sp.dts * 1e9, sp.var
        );
    }
}
