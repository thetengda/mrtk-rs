//! diagnostic: does geph_for find GLONASS ephemerides for observed R-sats?
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_io::sig::satno2sysprn;
use mrtk_nav::satpos::NavSys;
use std::path::Path;

fn main() {
    let dir = std::env::var("MRTK_TEST_DATA").unwrap_or_else(|_| "/tmp/rnxtest".into());
    let nav = read_rinex_nav(&Path::new(&dir).join("BRDM00DLR_S_20261210000_01D_MN.rnx")).unwrap();
    let obs = read_rinex_obs(&Path::new(&dir).join("ECJ02_26050100_01H.obs")).unwrap();
    println!("nav geph count: {}", nav.geph.len());
    if let Some(g) = nav.geph.first() {
        println!(
            "first geph: sat{} toe w{} tow{:.1} pos{:.0}",
            g.sat,
            g.toe.gpst_week(),
            g.toe.time2gpst().1,
            g.pos[0]
        );
    }
    for o in obs.iter().take(60) {
        let Some((sys, _)) = satno2sysprn(o.sat) else {
            continue;
        };
        if sys != NavSys::Glo {
            continue;
        }
        match nav.geph_for(o.sat, o.time) {
            Some(g) => println!(
                "sat{} obs tow{:.1} -> geph toe tow{:.1} dt{:.0}s",
                o.sat,
                o.time.time2gpst().1,
                g.toe.time2gpst().1,
                o.time.timediff(&g.toe)
            ),
            None => println!("sat{} tow{:.1} NO GEPH", o.sat, o.time.time2gpst().1),
        }
    }
}
