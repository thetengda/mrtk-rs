//! fidelity: mrtk_peph.c pephclk — exact endpoint clock value zero is an
//! outage (`return 0`), not a valid zero clock.
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_nav::peph::{pephclk, Peph};

fn time(sec: f64) -> Gtime {
    epoch2time(&[2010.0, 7.0, 1.0, 0.0, 0.0, sec])
}

#[test]
fn zero_clock_at_endpoint_is_outage_like_b9bf() {
    let rows: Vec<Peph> = (0..2)
        .map(|i| Peph {
            time: time(i as f64 * 30.0),
            sat: 4,
            pos: [0.0; 3],
            clock: Some(if i == 0 { 0.0 } else { 1e-4 }),
            std: [0.0, 0.0, 0.0, 1e-12],
            vel: [0.0; 4],
            vst: [0.0; 4],
        })
        .collect();
    assert!(
        pephclk(time(0.0), &rows, 0.0).is_none(),
        "upstream rejects exact zero clock at the left endpoint"
    );
    let (dts, _) = pephclk(time(30.0), &rows, 0.0).unwrap();
    assert!((dts - 1e-4).abs() < 1e-15);
}
