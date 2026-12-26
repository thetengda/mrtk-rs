use mrtk_core::coord::ecef2pos;
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_io::sig::satno2sysprn;
use mrtk_nav::satpos::NavSys;
use mrtk_spp::{pntpos, SppObs, SppOptions};
use std::collections::BTreeMap;
use std::path::Path;
fn main() {
    let dir = "/home/ubuntu/pppwork";
    let nav = read_rinex_nav(&Path::new(dir).join("BRDM00DLR_S_20261210000_01D_MN.rnx")).unwrap();
    let obs = read_rinex_obs(&Path::new(dir).join("ECJ02_26050100_01H.obs")).unwrap();
    let mut epochs: BTreeMap<(i64, i64), Vec<SppObs>> = BTreeMap::new();
    for o in &obs {
        let Some((sys, _)) = satno2sysprn(o.sat) else {
            continue;
        };
        if matches!(sys, NavSys::Irn | NavSys::Sbs | NavSys::Glo) {
            continue;
        }
        if o.p[0] == 0.0 {
            continue;
        }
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
    let epobs = epochs.values().next().unwrap();
    let mut sats: Vec<_> = epobs
        .iter()
        .map(|o| (o.sat, format!("{:?}", o.sys)))
        .collect();
    sats.sort();
    println!(
        "harness epoch0 sats: {:?}",
        sats.iter().map(|s| s.0).collect::<Vec<_>>()
    );
    if let Some(sol) = pntpos(epobs, &nav, &opt, &nav.ion_gps) {
        let pos = ecef2pos(&sol.rr);
        println!("harness epoch0 h={:.4} ns={}", pos[2], sol.ns);
    }
}
