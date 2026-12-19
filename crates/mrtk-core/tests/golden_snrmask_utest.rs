//! fidelity: tests/utest/t_snrmask.c — exact testsnr vectors.
use mrtk_core::misc::{testsnr, SnrMask};
use std::f64::consts::PI;

const D2R: f64 = PI / 180.0;

#[test]
fn snrmask_vectors() {
    let el = 30.0 * D2R;
    let mut mask = SnrMask::default();
    for f in 0..5 {
        for k in 0..9 {
            mask.mask[f][k] = 35.0;
        }
    }
    assert!(
        !testsnr(0, 0, el, 20.0, &mask),
        "disabled mask must not mask"
    );
    mask.ena[0] = true;
    assert!(testsnr(0, 0, el, 20.0, &mask));
    assert!(!testsnr(0, 0, el, 45.0, &mask));
    assert!(!testsnr(0, 0, el, 0.0, &mask), "unknown C/N0 not masked");
    assert!(!testsnr(0, 1, el, 0.0, &mask));
    assert!(!testsnr(0, 0, 3.0 * D2R, 0.0, &mask));
    assert!(!testsnr(1, 0, el, 20.0, &mask), "base mask disabled");
    mask.ena[1] = true;
    assert!(testsnr(1, 0, el, 20.0, &mask));
    assert!(!testsnr(1, 0, el, 0.0, &mask));
}
