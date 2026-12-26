//! fidelity: tests/utest/t_antenna.c — antex parse + grid resampling exact values.
use mrtk_models::antenna::{freq_num2ant_idx, read_antex, satid2no};
use mrtk_nav::satpos::NavSys;
use std::path::Path;

#[test]
fn antenna_grid_parity() {
    let pcvs =
        read_antex(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/antenna_grid.atx"))
            .unwrap();
    assert_eq!(pcvs.len(), 2, "two antennas in fixture");
    assert_eq!(pcvs[0].sat, satid2no("G01").unwrap());
    assert_eq!(pcvs[1].sat, 0);
    let slot = freq_num2ant_idx(NavSys::Gps, 1) as usize;
    for i in 0..19usize {
        let zenith = (i as f64 * 5.0).min(80.0);
        assert!(
            (pcvs[0].var[slot][i] - i as f64 * 0.01).abs() < 1e-12,
            "sat var[{i}] {} vs {}",
            pcvs[0].var[slot][i],
            i as f64 * 0.01
        );
        assert!(
            (pcvs[1].var[slot][i] - zenith * 0.01).abs() < 1e-12,
            "rcv var[{i}] {} vs {}",
            pcvs[1].var[slot][i],
            zenith * 0.01
        );
    }
}

#[test]
fn readantex_receiver_frequency_fallbacks() {
    // fidelity/red evidence: upstream readpcv copies receiver G01/G02
    // calibrations into missing compacted ANTEX slots (index2/3/.../10). The
    // IGS 3034 PPP first-epoch oracle requires G02 at slot2 for Galileo E5a;
    // without the copy Rust overcorrected E5a by 0.108-0.124m per satellite.
    let body = r#"                                                            START OF ANTENNA
TEST-RECEIVER                                               TYPE / SERIAL NO
     0.0  90.0   5.0                                        ZEN1 / ZEN2 / DZEN
   G01                                                      START OF FREQUENCY
      1.00      2.00      3.00                              NORTH / EAST / UP
   NOAZI    1.00    1.00    1.00    1.00    1.00    1.00    1.00    1.00    1.00    1.00    1.00    1.00    1.00    1.00    1.00    1.00    1.00    1.00    1.00
   G01                                                      END OF FREQUENCY
   G02                                                      START OF FREQUENCY
      4.00      5.00      6.00                              NORTH / EAST / UP
   NOAZI    2.00    2.00    2.00    2.00    2.00    2.00    2.00    2.00    2.00    2.00    2.00    2.00    2.00    2.00    2.00    2.00    2.00    2.00    2.00
   G02                                                      END OF FREQUENCY
                                                            END OF ANTENNA
"#;
    let path = std::env::temp_dir().join(format!(
        "mrtk_antenna_fallback_{}_{}.atx",
        std::process::id(),
        std::thread::current().name().unwrap_or("t")
    ));
    std::fs::write(&path, body).unwrap();
    let pcvs = read_antex(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(pcvs.len(), 1);
    let pcv = &pcvs[0];
    for idx in [2, 5, 6, 7, 8, 9] {
        assert_eq!(pcv.off[idx], [0.005, 0.004, 0.006], "slot{idx} off");
        assert_eq!(pcv.var[idx][0], 0.002, "slot{idx} var");
    }
    for idx in [3, 4] {
        assert_eq!(pcv.off[idx], [0.002, 0.001, 0.003], "slot{idx} off");
        assert_eq!(pcv.var[idx][0], 0.001, "slot{idx} var");
    }
    assert_eq!(pcv.off[10], [0.005, 0.004, 0.006], "slot10 uses slot2");
    assert_eq!(pcv.var[10][0], 0.002, "slot10 var uses slot2");
}

#[test]
fn satid2no_uses_upstream_prn_offsets() {
    assert_eq!(satid2no("G01"), Some(1));
    assert_eq!(satid2no("R01"), Some(33));
    assert_eq!(satid2no("E01"), Some(60));
    assert_eq!(satid2no("J02"), Some(97), "ANTEX J02 is QZSS PRN 194");
    assert_eq!(satid2no("J10"), Some(105));
    assert_eq!(satid2no("C01"), Some(106));
    assert_eq!(satid2no("I01"), Some(169));
    assert_eq!(satid2no("S20"), Some(183));
    assert_eq!(satid2no("194"), Some(97), "numeric QZSS PRN");
}
