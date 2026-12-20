//! fidelity: utest_navic_l5_tgd.c — NavIC L5-only group delay uses the nominal
//! S/L5 frequency ratio regardless of tracked bands (ISRO SPS ICD 6.2.1.5)

use mrtk_spp::prange::{prange, PrangeObs, PrangeOpt, CLIGHT, FREQ5, FREQ9, SYS_IRN};

const CODE_L5A: u8 = 49;
const CODE_L9A: u8 = 52;
const CODE_NONE: u8 = 0;

fn freq_resolver(code: u8) -> f64 {
    match code {
        CODE_L5A => FREQ5,
        CODE_L9A => FREQ9,
        _ => 0.0,
    }
}

fn run(code1_extra: u8, tgd0_sec: f64) -> f64 {
    let mut code = [0u8; 10];
    let mut p = [0.0f64; 10];
    code[0] = CODE_L5A;
    p[0] = 24000000.0;
    if code1_extra != CODE_NONE {
        code[1] = code1_extra;
    }
    let obs = PrangeObs {
        sat: 200,
        sys: SYS_IRN,
        code: &code,
        p: &p,
    };
    let opt = PrangeOpt {
        ionoopt_iflc: false,
        correction_qzs_clas: false,
        correction_igs: false,
    };
    let tgd = [tgd0_sec * CLIGHT, 0.0, 0.0, 0.0, 0.0]; /* upstream gettgd returns metres */
    let mut var = 0.0;
    prange(&obs, &tgd, &opt, &freq_resolver, &freq_resolver, &mut var)
}

#[test]
fn golden_navic_l5_tgd() {
    let expected = 24000000.0 - (FREQ9 / FREQ5).powi(2) * CLIGHT * 1e-8;
    let actual = run(CODE_NONE, 1e-8);
    assert!(
        actual.is_finite() && (actual - expected).abs() <= 1e-8,
        "L5 only: |d|={:.3e}",
        (actual - expected).abs()
    );
    /* an L9 presence does not change the nominal-ratio correction */
    let actual2 = run(CODE_L9A, 1e-8);
    assert!(
        actual2.is_finite() && (actual2 - expected).abs() <= 1e-8,
        "L5+L9: |d|={:.3e}",
        (actual2 - expected).abs()
    );
    /* zero tgd: the raw pseudorange passes through */
    let actual3 = run(CODE_NONE, 0.0);
    assert!(
        actual3.is_finite() && actual3 == 24000000.0,
        "zero tgd passthrough"
    );
}
