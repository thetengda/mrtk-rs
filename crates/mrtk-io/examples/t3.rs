fn main() {
    let clk = mrtk_io::clk::read_clk(std::path::Path::new(
        "/tmp/rnxtest/COD0MGXFIN_20261210000_01D_30S_CLK.CLK",
    ))
    .unwrap();
    for sat in [1i32, 7, 27, 30, 10, 8] {
        let recs: Vec<_> = clk.iter().filter(|c| c.sat == sat).collect();
        if recs.is_empty() {
            println!("sat{}: no clk", sat);
            continue;
        }
        let first = recs[0];
        let t0 = 1777593600i64;
        let span_ok = first.time.sec <= t0 && recs.last().unwrap().time.sec >= t0;
        println!(
            "sat{}: {} recs first {} clock {:.9} span-ok {}",
            sat,
            recs.len(),
            first.time.sec,
            first.clock,
            span_ok
        );
    }
    // check sp3 for same
    let sp3 = mrtk_io::sp3::read_sp3(std::path::Path::new(
        "/tmp/rnxtest/COD0MGXFIN_20261210000_01D_05M_ORB.SP3",
    ))
    .unwrap();
    for sat in [1i32, 7, 27, 30] {
        let recs: Vec<_> = sp3.iter().filter(|c| c.sat == sat).collect();
        println!(
            "sat{}: {} sp3 recs, first pos {:?}",
            sat,
            recs.len(),
            recs.first().map(|p| p.pos)
        );
    }
}
