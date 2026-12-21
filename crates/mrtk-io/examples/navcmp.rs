use std::path::Path;
fn main() {
    for p in std::env::args().skip(1) {
        let nav = mrtk_io::rinex_nav::read_rinex_nav(Path::new(&p)).unwrap();
        // find E09 (sat 68) first record and dump key fields
        for sat in [68i32, 1] {
            if let Some(e) = nav.eph.iter().find(|e| e.sat == sat) {
                println!(
                    "{}: sat{} toe_tow={:.3} af0={:.6e} sqrta_or_a={:.6e} iode={}",
                    p,
                    sat,
                    e.toe.tow(),
                    e.f0,
                    e.a,
                    e.iode
                );
            } else {
                println!("{}: sat{} MISSING", p, sat);
            }
        }
    }
}
