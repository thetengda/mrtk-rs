// quick SPP validation on arbitrary rinex — isolates ephemeris/measurement layer
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use std::path::Path;

fn main() {
    let dir = std::env::var("DATA_DIR").unwrap_or_else(|_| "crates/mrtk-ppprtk/tests".into());
    let obsf = std::env::var("OBS_FILE").unwrap_or_else(|_| "2025157U_ch1.obs".into());
    let navf = std::env::var("NAV_FILE").unwrap_or_else(|_| "0627157U.nav".into());
    let obs = read_rinex_obs(Path::new(&format!("{dir}/{obsf}"))).unwrap();
    let nav = read_rinex_nav(Path::new(&format!("{dir}/{navf}"))).unwrap();
    // group epochs
    let mut epochs: std::collections::BTreeMap<i64, Vec<_>> = std::collections::BTreeMap::new();
    for o in &obs {
        epochs.entry(o.time.sec).or_default().push(*o);
    }
    let refr = [-3957235.4, 3310368.21, 3737529.73];
    for (k, (sec, ep)) in epochs.iter().enumerate().take(5) {
        let spobs: Vec<mrtk_spp::SppObs> = ep
            .iter()
            .filter(|o| o.p[0] != 0.0)
            .filter_map(|o| {
                mrtk_io::sig::satno2sysprn(o.sat).map(|(sys, _)| mrtk_spp::SppObs {
                    time: o.time,
                    sat: o.sat,
                    sys,
                    p: o.p[0],
                    code: 0,
                    code2: 0,
                    p2: 0.0,
                    snr: o.snr[0],
                    snr2: 0.0,
                    freq2_idx: 1,
                    l: o.l[0],
                    d: o.d[0],
                    lli: o.lli[0],
                })
            })
            .collect();
        if let Some(sol) =
            mrtk_spp::pntpos(&spobs, &nav, &mrtk_spp::SppOptions::default(), &nav.ion_gps)
        {
            let d = ((sol.rr[0] - refr[0]).powi(2)
                + (sol.rr[1] - refr[1]).powi(2)
                + (sol.rr[2] - refr[2]).powi(2))
            .sqrt();
            println!("ep{} t{} nsat{} err {:.2}m", k, sec, spobs.len(), d);
        } else {
            println!("ep{} t{} nsat{} no-solution", k, sec, spobs.len());
        }
    }
}
