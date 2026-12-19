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
