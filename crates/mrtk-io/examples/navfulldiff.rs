use std::path::Path;
fn main() {
    let a =
        mrtk_io::rinex_nav::read_rinex_nav(Path::new(&std::env::args().nth(1).unwrap())).unwrap();
    let b =
        mrtk_io::rinex_nav::read_rinex_nav(Path::new(&std::env::args().nth(2).unwrap())).unwrap();
    assert_eq!(a.eph.len(), b.eph.len(), "count mismatch");
    let mut ndiff = 0;
    for i in 0..a.eph.len() {
        let (x, y) = (&a.eph[i], &b.eph[i]);
        let mut bad = vec![];
        if x.sat != y.sat {
            bad.push("sat");
        }
        if (x.toe.tow() - y.toe.tow()).abs() > 0.001 {
            bad.push("toe");
        }
        if (x.toc.tow() - y.toc.tow()).abs() > 0.001 {
            bad.push("toc");
        }
        if (x.ttr.tow() - y.ttr.tow()).abs() > 0.001 {
            bad.push("ttr");
        }
        if (x.f0 - y.f0).abs() > 1e-15 {
            bad.push("f0");
        }
        if (x.f1 - y.f1).abs() > 1e-15 {
            bad.push("f1");
        }
        if (x.f2 - y.f2).abs() > 1e-15 {
            bad.push("f2");
        }
        if (x.a - y.a).abs() > 1e-9 {
            bad.push("a");
        }
        if (x.e - y.e).abs() > 1e-15 {
            bad.push("e");
        }
        if (x.i0 - y.i0).abs() > 1e-15 {
            bad.push("i0");
        }
        if (x.omg0 - y.omg0).abs() > 1e-15 {
            bad.push("omg0");
        }
        if (x.m0 - y.m0).abs() > 1e-15 {
            bad.push("m0");
        }
        if x.iode != y.iode {
            bad.push("iode");
        }
        if x.code != y.code {
            bad.push("code");
        }
        if x.svh != y.svh {
            bad.push("svh");
        }
        if (x.tgd[0] - y.tgd[0]).abs() > 1e-20 {
            bad.push("tgd0");
        }
        if (x.tgd[1] - y.tgd[1]).abs() > 1e-20 {
            bad.push("tgd1");
        }
        if !bad.is_empty() {
            ndiff += 1;
            if ndiff <= 5 {
                println!("[{}] sat{} diffs: {:?}", i, x.sat, bad);
            }
        }
    }
    println!("total differing records: {}/{}", ndiff, a.eph.len());
}
