fn main() {
    let obs = mrtk_io::rinex_obs::read_rinex_obs(std::path::Path::new(
        "/tmp/rnxtest/ECJ02_26050100_01H.obs",
    ))
    .unwrap();
    let gps: Vec<_> = obs.iter().filter(|o| o.sat >= 1 && o.sat <= 32).collect();
    let mut cnt = [0; 8];
    for o in &gps {
        for f in 0..2 {
            cnt[(o.lli[f] & 7) as usize] += 1;
        }
    }
    println!("lli value distribution (0-7): {:?}", cnt);
    println!(
        "sample lli: {:?}",
        gps.iter().take(6).map(|o| o.lli).collect::<Vec<_>>()
    );
}
