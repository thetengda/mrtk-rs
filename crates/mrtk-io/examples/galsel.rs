use std::path::Path;
fn main() {
    let p = std::env::args().nth(1).unwrap();
    let nav = mrtk_io::rinex_nav::read_rinex_nav(Path::new(&p)).unwrap();
    // pick epochs across the dataset; for sat E09/E31 probe which ephemeris is selected
    for sat in [69i32, 91] {
        // find first eph for this sat to derive a valid epoch
        let Some(e0) = nav.eph.iter().find(|e| e.sat == sat) else {
            println!("sat{} none", sat);
            continue;
        };
        let t = e0.toe.timeadd(3600.0);
        match nav.eph_for(sat, t) {
            Some(e) => println!(
                "sat{} selected code={} toe_tow={:.0} af0={:.6e}",
                sat,
                e.code,
                e.toe.tow(),
                e.f0
            ),
            None => println!("sat{} selected NONE at toe+3600", sat),
        }
    }
}
