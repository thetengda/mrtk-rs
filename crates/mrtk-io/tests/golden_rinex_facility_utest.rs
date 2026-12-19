//! utest parity: t_rinex_facility — facility id read from the RINEX 3 epoch line.
//! fixture byte-identical to the upstream test's write_input; assertions verbatim.

use mrtk_io::rinex_obs::read_rinex_obs_rcv;
use std::io::Write;

fn write_input(path: &std::path::Path) {
    let fac = [3, 3, 2, -1]; // -1: blank field
    let mut fp = std::fs::File::create(path).unwrap();
    let hdr = |fp: &mut std::fs::File, body: &str, label: &str| {
        writeln!(fp, "{:<60}{:<20}", body, label).unwrap();
    };
    hdr(
        &mut fp,
        "     3.04           OBSERVATION DATA    M",
        "RINEX VERSION / TYPE",
    );
    hdr(&mut fp, "VRS", "MARKER NAME");
    hdr(
        &mut fp,
        "  -3957000.0000  3310000.0000  3737000.0000",
        "APPROX POSITION XYZ",
    );
    hdr(&mut fp, "G    2 C1C L1C", "SYS / # / OBS TYPES");
    hdr(
        &mut fp,
        "  2025     6     6    20     0    1.0000000     GPS",
        "TIME OF FIRST OBS",
    );
    hdr(&mut fp, "", "END OF HEADER");
    for (i, &f) in fac.iter().enumerate() {
        if f < 0 {
            writeln!(fp, "> 2025 06 06 20 00 {:10.7}  0  2", 1.0 + i as f64).unwrap();
        } else {
            writeln!(fp, "> 2025 06 06 20 00 {:10.7}  0  2 {}", 1.0 + i as f64, f).unwrap();
        }
        writeln!(
            fp,
            "G01{:14.3}  {:14.3}  ",
            21000000.0 + i as f64,
            110000000.0 + i as f64
        )
        .unwrap();
        writeln!(
            fp,
            "G02{:14.3}  {:14.3}  ",
            22000000.0 + i as f64,
            115000000.0 + i as f64
        )
        .unwrap();
    }
}

#[test]
fn golden_rinex_facility_utest() {
    let dir = std::env::temp_dir();
    let path = dir.join("t_rinex_facility.obs");
    write_input(&path);
    let obs = read_rinex_obs_rcv(&path, 2).unwrap();
    assert_eq!(obs.len(), 8, "readrnx: 8 observation records");
    let expect = [3u8, 3, 2, 0];
    for (i, o) in obs.iter().enumerate().take(8) {
        assert_eq!(
            o.facility,
            expect[i / 2],
            "record {} (epoch {}): facility {}, expected {}",
            i,
            i / 2,
            o.facility,
            expect[i / 2]
        );
        assert_eq!(o.rcv, 2, "receiver number kept");
    }
    std::fs::remove_file(&path).ok();
}
