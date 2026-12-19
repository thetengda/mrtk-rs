fn main() {
    let obs = mrtk_io::rinex_obs::read_rinex_obs(std::path::Path::new(
        "/home/ubuntu/pppwork/ECJ02_26050100_01H.obs",
    ))
    .unwrap();
    let mut n = 0;
    for o in &obs {
        if (o.sat == 2 || o.sat == 16) && o.time.sec % 30 == 0 && n < 6 {
            println!("sat{} p={:?} l={:?}", o.sat, o.p, o.l);
            n += 1;
        }
    }
}
