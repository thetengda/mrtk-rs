//! fidelity: upstream model_phw uses sunmoonpos() in the same ECEF frame as
//! the satellite orbit/velocity vectors. The oracle value is a direct linked
//! upstream probe for this fixed geometry.

use mrtk_core::time::epoch2time;
use mrtk_ppp::ppp::phase_windup;

#[test]
fn phase_windup_uses_ecef_sun_position_oracle() {
    let time = epoch2time(&[2026.0, 12.0, 4.0, 6.0, 22.0, 26.0]);
    let rr = [-3961904.018389627, 3348992.169310430, 3698211.809929391];
    let rs = [10477000.0, 19113000.0, 15373000.0, -1780.0, 980.0, -1720.0];
    let mut phw = 0.0;
    let got = phase_windup(time, &rs, &rr, &mut phw);
    let want = -0.078605147970965; /* direct upstream C model_phw probe */
    assert!(
        (got - want).abs() < 1e-12,
        "phase windup got {got:.15}, upstream oracle {want:.15}"
    );
}
