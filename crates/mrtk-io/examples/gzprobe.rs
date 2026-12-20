use std::path::Path;
fn main() {
    let o = mrtk_io::rinex2_obs::read_rinex2_obs(Path::new("/tmp/t.05o.gz"));
    println!("obs2 gz: {:?}", o.map(|v| v.len()));
    let n = mrtk_io::rinex2_nav::read_rinex2_nav(Path::new(
        "/home/ubuntu/repos/mrtklib/tests/data/rtklib/rinex/07590920.05n",
    ));
    println!("nav2: {:?}", n.map(|v| v.eph.len()));
}
