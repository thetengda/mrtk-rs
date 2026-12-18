use mrtk_core::coord::{ecef2pos, geodist, satazel, CLIGHT};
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
    // approximate receiver pos from header truth
    let rr = [-3961912.6242, 3349002.1820, 3698221.9955];
    let pos = ecef2pos(&rr);
    println!("epoch sats: {}", epobs.len());
    for o in epobs.iter() {
        let (sys, _) = satno2sysprn(o.sat).unwrap();
        let p = o.p[0];
        if p == 0.0 {
            println!("sat {} {:?}: no pseudorange", o.sat, sys);
            continue;
        }
        let Some(eph) = nav.eph_for(o.sat, o.time) else {
            println!("sat {} {:?}: NO EPH FOUND", o.sat, sys);
            continue;
        };
        let Some(dt) = ephclk_with(o.time.timeadd(-p / CLIGHT), eph) else {
            println!("sat {} {:?}: NO EPHCLK", o.sat, sys);
            continue;
        };
        let t = o.time.timeadd(-p / CLIGHT).timeadd(-dt);
        let sp = satpos_eph(t, eph);
        if sp.rs == [0.0; 3] {
            println!("sat {} {:?}: kepler fail", o.sat, sys);
            continue;
        }
        let (r, e) = geodist(&sp.rs, &rr);
        let (el, _az) = satazel(&pos, &e);
        let dt_hours = o.time.timediff(&eph.toe) / 3600.0;
        println!(
            "sat {} {:?}: el={:5.1} dt_toe={:+.1}h svh={} {}",
            o.sat,
            sys,
            el.to_degrees(),
            dt_hours,
            eph.svh,
            if el.to_degrees() < 15.0 {
                "BELOW-MASK"
            } else {
                "ok"
            }
        );
        let _ = r;
    }
}
