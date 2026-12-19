//! fidelity: tests/utest/t_sigcfg_decode.c — sigcfg-driven code selection.
use mrtk_io::sigplan::*;

#[test]
fn sigcfg_decode_vectors() {
    let sigs = ["G1C", "G2W", "R1C", "R2C", "E1C", "E7Q", "J1C", "J2L"];
    let mut plan = SigPlan::default_layout();
    let (cfg, nf) = sigcfg_from_signals(&sigs).expect("parse");
    assert_eq!(nf, 2, "derived nf");
    sigcfg_to_obsdef(&cfg, &mut plan).expect("apply");
    let l1c = obs2code("1C");
    let l2c = obs2code("2C");
    let l2p = obs2code("2P");
    let l2w = obs2code("2W");
    let l2l = obs2code("2L");
    let l2i = obs2code("2I");
    assert_eq!(
        sigcfg_freq_idx(SYS_GLO, l1c, &cfg, Some(&plan)),
        0,
        "GLO L1C -> 0"
    );
    assert_eq!(
        sigcfg_freq_idx(SYS_GLO, l2c, &cfg, Some(&plan)),
        1,
        "GLO L2C -> 1"
    );
    assert_eq!(
        sigcfg_freq_idx(SYS_GLO, l2p, &cfg, Some(&plan)),
        -1,
        "GLO L2P dropped"
    );
    assert_eq!(
        sigcfg_freq_idx(SYS_GPS, l2w, &cfg, Some(&plan)),
        1,
        "GPS L2W -> 1"
    );
    assert_eq!(
        sigcfg_freq_idx(SYS_GPS, l2l, &cfg, Some(&plan)),
        -1,
        "GPS L2L dropped"
    );
    assert_eq!(
        sigcfg_freq_idx(SYS_CMP, l2i, &cfg, Some(&plan)),
        SIGCFG_NOOPINION,
        "BDS unconfigured"
    );
}
