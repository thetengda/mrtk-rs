// diagnostic: decode a binex stream and print G31 observations at the first
// epochs — measurement-stream forensics vs the RINEX conversion
fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| {
        "/home/ubuntu/repos/mrtk-rs/upstream_replay/work157/0627157U.bnx".into()
    });
    let data = std::fs::read(&path).expect("bnx file");
    let mut raw = mrtk_rcv::sbf::Raw::default();
    let mut printed = 0;
    for &b in data.iter() {
        let r = mrtk_rcv::binex::input_bnx(&mut raw, b);
        if r != 0 && printed < 3 {
            eprintln!("ret={} n={}", r, raw.obs.n);
        }
        if r == 1 {
            for i in 0..raw.obs.n {
                let o = &raw.obs.data[i];
                if printed < 8 {
                    let gpst = o.time.time2gpst();
                    println!(
                        "tow={:.0} sat{} code={:?} p0={:.3} p1={:.3} p2={:.3} l0={:.5}",
                        gpst.1,
                        o.sat,
                        &o.code[..3],
                        o.p[0],
                        o.p[1],
                        o.p[2],
                        o.l[0]
                    );
                    printed += 1;
                }
            }
        }
        if printed >= 8 {
            break;
        }
    }
    println!("done printed={printed}");
}
