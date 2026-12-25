//! fidelity adaptation: upstream nav->pclk is a global epoch array with zero
//! values for satellites missing from that epoch. Flat per-satellite rows must
//! be re-expanded on the global CLK epoch grid before consumer evaluation.
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_nav::peph::{complete_clk_grid, pephclk, Peph};

fn time(sec: f64) -> Gtime {
    epoch2time(&[2010.0, 7.0, 1.0, 0.0, 0.0, sec])
}

fn row(sec: f64, clock: Option<f64>) -> Peph {
    Peph {
        time: time(sec),
        sat: 4,
        pos: [0.0; 3],
        clock,
        std: [0.0, 0.0, 0.0, 1e-12],
        vel: [0.0; 4],
        vst: [0.0; 4],
    }
}

#[test]
fn clk_grid_reexpands_missing_epoch_rows() {
    let epochs = [time(0.0), time(30.0), time(60.0)];
    let mut rows = vec![row(0.0, Some(1e-4)), row(60.0, Some(2e-4))];
    complete_clk_grid(&mut rows, &epochs);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1].time.sec, epochs[1].sec);
    assert_eq!(rows[1].clock, None);
    assert!(pephclk(time(30.0), &rows, 0.0).is_none());
    assert!(pephclk(time(45.0), &rows, 0.0).is_none());
}
