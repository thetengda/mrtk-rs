use std::path::Path;
fn main() {
    for p in std::env::args().skip(1) {
        let nav = mrtk_io::rinex_nav::read_rinex_nav(Path::new(&p)).unwrap();
        let mut dist = std::collections::BTreeMap::new();
        let mut n = 0;
        for e in &nav.eph {
            if (60..=95).contains(&e.sat) {
                n += 1;
                *dist.entry(e.code).or_insert(0) += 1;
            }
        }
        println!("{}: gal={} codes={:?}", p, n, dist);
    }
}
