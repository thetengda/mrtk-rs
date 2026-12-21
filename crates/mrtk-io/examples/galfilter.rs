use std::path::Path;
fn main() {
    // verify: per satellite+toe, are both types present and what does seleph pick in SSR path
    let p = std::env::args().nth(1).unwrap();
    let nav = mrtk_io::rinex_nav::read_rinex_nav(Path::new(&p)).unwrap();
    let mut n_inav = 0;
    let mut n_fnav = 0;
    for e in &nav.eph {
        if (60..=95).contains(&e.sat) {
            if e.code & (1 << 9) != 0 {
                n_inav += 1;
            }
            if e.code & (1 << 8) != 0 {
                n_fnav += 1;
            }
        }
    }
    println!("inav={} fnav={}", n_inav, n_fnav);
    // iode distribution per type — the SSR reference matching depends on iode
    use std::collections::BTreeMap;
    let mut m: BTreeMap<(i32, bool), Vec<i32>> = BTreeMap::new();
    for e in &nav.eph {
        if (60..=95).contains(&e.sat) {
            m.entry((e.sat, e.code & (1 << 9) != 0))
                .or_default()
                .push(e.iode);
        }
    }
    for ((sat, inav), v) in m.iter().take(3) {
        println!(
            "sat{} {} iodes={:?}",
            sat,
            if *inav { "INAV" } else { "FNAV" },
            v
        );
    }
}
