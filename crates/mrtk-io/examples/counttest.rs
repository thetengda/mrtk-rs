// quick count check
use mrtk_io::rinex_nav::read_rinex_nav;
use std::collections::BTreeMap;
fn main() {
    let nav = read_rinex_nav(std::path::Path::new(
        "/tmp/rnxtest/BRDM00DLR_S_20261210000_01D_MN.rnx",
    ))
    .unwrap();
    let mut band: BTreeMap<i32, usize> = BTreeMap::new();
    for e in &nav.eph {
        let b = match e.sat {
            1..=32 => 1,
            33..=59 => 2,
            60..=95 => 3,
            96..=105 => 4,
            106..=168 => 5,
            _ => 9,
        };
        *band.entry(b).or_insert(0) += 1;
    }
    println!("total {} bands {:?}", nav.eph.len(), band);
}
