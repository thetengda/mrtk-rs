use std::path::Path;
fn main() {
    let a =
        mrtk_io::rinex_nav::read_rinex_nav(Path::new(&std::env::args().nth(1).unwrap())).unwrap();
    let b =
        mrtk_io::rinex_nav::read_rinex_nav(Path::new(&std::env::args().nth(2).unwrap())).unwrap();
    println!("counts: {} vs {}", a.eph.len(), b.eph.len());
    // order comparison: dump (sat, toe_tow, iode) sequence signature for first 12
    for i in 0..12.min(a.eph.len()).min(b.eph.len()) {
        let (x, y) = (&a.eph[i], &b.eph[i]);
        println!(
            "[{}] A: sat{} toe{:.0} | B: sat{} toe{:.0} {}",
            i,
            x.sat,
            x.toe.tow(),
            y.sat,
            y.toe.tow(),
            if x.sat == y.sat && (x.toe.tow() - y.toe.tow()).abs() < 1.0 {
                "same"
            } else {
                "DIFF"
            }
        );
    }
    // full field diff on first Galileo record
    let ga = a.eph.iter().find(|e| e.sat == 68).unwrap();
    let gb = b.eph.iter().find(|e| e.sat == 68).unwrap();
    println!("sat68 fieldwise:");
    println!("  f0 {:e} vs {:e}", ga.f0, gb.f0);
    println!("  toc tow {:.3} vs {:.3}", ga.toc.tow(), gb.toc.tow());
    println!("  ttr tow {:.3} vs {:.3}", ga.ttr.tow(), gb.ttr.tow());
    println!(
        "  toes {} vs {}  week-inferred? svh {} vs {} code {} vs {}",
        ga.toes, gb.toes, ga.svh, gb.svh, ga.code, gb.code
    );
    println!("  tgd {:?} vs {:?}", ga.tgd, gb.tgd);
}
