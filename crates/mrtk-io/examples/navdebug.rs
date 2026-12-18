use mrtk_core::time::Gtime;
use mrtk_io::rinex_nav::read_rinex_nav;

fn main() {
    let nav = read_rinex_nav(std::path::Path::new(
        "/tmp/rnxtest/BRDM00DLR_S_20261210000_01D_MN.rnx",
    ))
    .unwrap();
    // first epoch obs time approx 2026-05-01 00:00:00 GPS
    let epoch = Gtime::from_epoch(&[2026.0, 5.0, 1.0, 0.0, 0.0, 0.0])
        .unwrap()
        .utc2gpst();
    for sat in [1i32, 60, 61, 106, 107] {
        match nav.eph_for(sat, epoch) {
            Some(e) => {
                let dt = epoch.timediff(&e.toe);
                println!(
                    "sat {sat}: FOUND toe week={} toes={} dt={dt:.0} a={:.3e}",
                    e.week, e.toes, e.a
                );
            }
            None => println!("sat {sat}: NOT FOUND"),
        }
    }
    // sample: print first GAL record raw
    for e in nav
        .eph
        .iter()
        .filter(|e| (60..=95).contains(&e.sat))
        .take(1)
    {
        println!(
            "sample GAL sat={} week={} toes={} a={:.4e} toe_epoch={:?}",
            e.sat,
            e.week,
            e.toes,
            e.a,
            e.toe.epoch()
        );
    }
    println!("epoch {:?}", epoch.epoch());
}
