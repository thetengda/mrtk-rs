fn main() {
    let rover = mrtk_io::rinex2_obs::read_rinex2_obs(std::path::Path::new(
        "/home/ubuntu/repos/mrtklib/tests/data/rtklib/rinex/07590920.05o",
    ))
    .unwrap();
    let base = mrtk_io::rinex2_obs::read_rinex2_obs(std::path::Path::new(
        "/home/ubuntu/repos/mrtklib/tests/data/rtklib/rinex/30400920.05o",
    ))
    .unwrap();
    let re: Vec<(i64, f64)> = {
        let mut v: Vec<(i64, f64)> = Vec::new();
        for o in &rover {
            let k = (o.time.sec, o.time.frac);
            if v.last() != Some(&k) {
                v.push(k);
            }
        }
        v
    };
    let be: Vec<(i64, f64)> = {
        let mut v: Vec<(i64, f64)> = Vec::new();
        for o in &base {
            let k = (o.time.sec, o.time.frac);
            if v.last() != Some(&k) {
                v.push(k);
            }
        }
        v
    };
    println!("rover epochs {} base {}", re.len(), be.len());
    for i in [0usize, 10, 20, 50, 100] {
        if i < re.len() && i < be.len() {
            let dr = re[i].0 as f64 + re[i].1 - (be[i].0 as f64 + be[i].1);
            println!(
                "idx {} rover {}+{:.6} base {}+{:.6} dt {:.6}",
                i, re[i].0, re[i].1, be[i].0, be[i].1, dr
            );
        }
    }
}
