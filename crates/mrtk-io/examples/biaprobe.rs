use std::path::Path;
fn main() {
    let r = mrtk_io::bias_sinex::readbsnx(Path::new(
        "/home/ubuntu/repos/mrtklib/tests/data/igs/COD0MGXFIN_2026021_01D_OSB_recvbias.BIA",
    ));
    println!("strict n={} why={} skips={:?}", r.n, r.reject_why, r.skips);
}
