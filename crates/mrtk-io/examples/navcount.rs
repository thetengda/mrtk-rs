use std::path::Path;
fn main() {
    for p in std::env::args().skip(1) {
        let nav = mrtk_io::rinex_nav::read_rinex_nav(Path::new(&p)).unwrap();
        let mut hist = std::collections::BTreeMap::new();
        for e in &nav.eph {
            let band = match e.sat {
                1..=32 => "GPS",
                33..=59 => "GLO",
                60..=95 => "GAL",
                96..=105 => "QZS",
                106..=168 => "CMP",
                _ => "???",
            };
            *hist.entry(band).or_insert(0) += 1;
        }
        println!("{}: total={} {:?}", p, nav.eph.len(), hist);
    }
}
