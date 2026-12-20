//! golden reproduction of upstream utest_rtk_iflc.c — iono-free residuals,
//! second frequency slot of each system (#676). With nf=2 Galileo uses the
//! slot-1 frequency; with nf=3 the E5a in slot 2. The ionosphere cancels in
//! the combination; the 1 m range offset remains in both residuals.
use mrtk_rtk::rtk::{seliflc, zdres_sat_iflc};

const RANGE: f64 = 2.3e7;
const IONO_L1: f64 = 5.0;
const CLIGHT: f64 = 299792458.0;
const FREQ1: f64 = 1.57542e9;
const FREQ2: f64 = 1.22760e9;
const FREQ5: f64 = 1.17645e9;

fn run(name: &str, optnf: usize, sys: u8, f2_expected: usize) {
    // upstream: idx = [0, slot] with slot = seliflc(nf, sys); frequencies from
    // the slot codes (GPS L1C/L2W, GAL L1X/L5X)
    let slot = seliflc(optnf, sys);
    assert_eq!(slot, f2_expected, "{name} slot");
    let freq2 = if sys == 8 { FREQ5 } else { FREQ2 }; // L5X always E5a regardless of slot
    let freq1 = FREQ1;
    let iono1 = IONO_L1 * (FREQ1 / freq1).powi(2);
    let iono2 = IONO_L1 * (FREQ1 / freq2).powi(2);
    let p1 = RANGE + iono1;
    let p2 = RANGE + iono2;
    let l1 = (RANGE - iono1) * freq1 / CLIGHT;
    let l2 = (RANGE - iono2) * freq2 / CLIGHT;
    let y = zdres_sat_iflc(RANGE - 1.0, l1, l2, p1, p2, freq1, freq2, 0.0);
    assert!(
        (y[0] - 1.0).abs() < 1e-5 && (y[1] - 1.0).abs() < 1e-5,
        "{name}: phase {:.6} code {:.6}, expected 1.0",
        y[0],
        y[1]
    );
}

#[test]
fn golden_iflc_utest() {
    run("GPS nf=2", 2, 1, 1);
    run("GAL nf=2", 2, 8, 1);
    run("GPS nf=3", 3, 1, 1);
    run("GAL nf=3", 3, 8, 2);
}
