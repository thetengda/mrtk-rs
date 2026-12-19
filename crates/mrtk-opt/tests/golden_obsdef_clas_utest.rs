//! utest parity: t_obsdef_clas — observation slot set-up for a run, apply_obsdef (#535).
//! claslib layout belongs to the CLAS engines (mode selects it), nf follows the
//! highest slot 0-2, auto frequency pairs resolve from the list.

use mrtk_io::sigplan::{freq_idx2freq_num, SYS_GAL, SYS_GPS, SYS_QZS};
use mrtk_opt::legacy::{apply_obsdef, finalize, SysOpts, MRTK_OBSDEF_NF_SET, MRTK_OBSDEF_PPPSIG};
use mrtk_opt::toml::loadopts_toml_str;
use mrtk_opt::PrcOpt;

fn slot(opt: &PrcOpt, sys: u32, idx: usize) -> i32 {
    freq_idx2freq_num(sys, idx, Some(&opt.sigplan))
}

/// load a TOML body for a mode; correction not resolved (CORR_AUTO)
fn load_mode(mode: &str, body: &str) -> PrcOpt {
    let text = format!("[positioning]\nmode = \"{}\"\n{}", mode, body);
    let mut sys = SysOpts::default();
    let mut sweep = None;
    loadopts_toml_str(&text, &mut sys, &mut sweep);
    finalize(&mut sys);
    sys.prcopt
}

/// PPP-RTK options, correction resolved to qzs-clas as resolve_correction() would
fn load(body: &str) -> PrcOpt {
    let mut opt = load_mode("ppp-rtk", body);
    opt.correction = 4; // CORR_QZS_CLAS
    opt
}

#[test]
fn golden_obsdef_clas() {
    let flags = MRTK_OBSDEF_PPPSIG;

    // L1 + L5 receiver (DATAGNSS MA-10P, #585)
    let mut opt = load("signals = [\"G1C\", \"G5Q\", \"E1X\", \"E5Q\", \"J1C\", \"J5Q\"]\n");
    assert!(
        opt.sigcfg_set != 0 && opt.nf == 2,
        "L1+L5 list: nf 2 from the signal count"
    );
    apply_obsdef(&mut opt, flags);
    assert!(
        slot(&opt, SYS_GPS, 1) == 2 && slot(&opt, SYS_GPS, 2) == 5,
        "L1+L5 list: GPS L5 in slot 2 (claslib layout)"
    );
    assert!(
        slot(&opt, SYS_QZS, 2) == 5 && slot(&opt, SYS_GAL, 2) == 5,
        "L1+L5 list: QZS L5 / GAL E5a in slot 2"
    );
    assert_eq!(opt.nf, 3, "L1+L5 list: nf 3 without a placeholder");
    assert!(
        opt.posopt[10] == 3 && opt.posopt[12] == 3,
        "L1+L5 list: gps/qzs_frequency auto -> l1+l5"
    );

    // bundled CLAS list: L2 listed, E5b at slot 4
    let mut opt = load(
        "signals = [\"G1C\", \"G2W\", \"E1C\", \"E5Q\", \"E7Q\", \"J1C\", \"J5Q\", \"J2X\"]\n",
    );
    apply_obsdef(&mut opt, flags);
    assert_eq!(opt.nf, 3, "bundled list: nf 3 (E5b in slot 4 ignored)");
    assert!(
        opt.posopt[10] == 0 && opt.posopt[12] == 0,
        "bundled list: L2 listed, frequency pair left at the default"
    );

    // F9P list: L1 + L2, Galileo E1 + E5b
    let mut opt = load("signals = [\"G1C\", \"G2L\", \"E1C\", \"E7Q\", \"J1C\", \"J2L\"]\n");
    apply_obsdef(&mut opt, flags);
    assert_eq!(opt.nf, 2, "F9P list: nf 2");

    // single frequency
    let mut opt = load("signals = [\"G1C\", \"E1C\", \"J1C\"]\n");
    apply_obsdef(&mut opt, flags);
    assert!(
        opt.nf == 1 && opt.posopt[10] == 1 && opt.posopt[12] == 1,
        "L1 list: nf 1, frequency pair l1"
    );

    // explicit values are kept
    let mut opt = load(
        "signals = [\"G1C\", \"G5Q\", \"J1C\", \"J5Q\"]\n[positioning.corrections]\ngps_frequency = \"l1+l2\"\nqzs_frequency = \"auto\"\n",
    );
    assert!(
        opt.posopt[10] == 2 && opt.posopt[12] == 0,
        "gps_frequency l1+l2 and qzs_frequency auto parse"
    );
    opt.nf = 1; // as mrtk post -f 1
    apply_obsdef(&mut opt, flags);
    assert!(
        opt.posopt[10] == 2 && opt.posopt[12] == 3,
        "explicit gps_frequency kept, auto qzs_frequency resolved"
    );
    assert_eq!(opt.nf, 1, "nf given apart from the signals list kept");

    // explicit nf equal to the signal count (mrtk post -f 2 on an L1+L5 list)
    let mut opt = load("signals = [\"G1C\", \"G5Q\", \"E1X\", \"E5Q\", \"J1C\", \"J5Q\"]\n");
    opt.nf = 2;
    apply_obsdef(&mut opt, flags | MRTK_OBSDEF_NF_SET);
    assert_eq!(
        opt.nf, 2,
        "explicit nf equal to the signal count kept (MRTK_OBSDEF_NF_SET)"
    );

    // loading options does not build a plan, and leaves a built plan alone (#600)
    let mut opt = load("signals = [\"G1C\", \"G5Q\", \"E1X\", \"E5Q\", \"J1C\", \"J5Q\"]\n");
    apply_obsdef(&mut opt, flags);
    let prev = opt.clone();
    let opt = load("signals = [\"G1C\", \"G2W\", \"E1C\", \"E7Q\", \"J1C\", \"J2X\"]\n");
    assert!(!opt.sigplan.set, "getsysopts does not build a plan");
    assert!(
        slot(&prev, SYS_GPS, 2) == 5 && slot(&prev, SYS_GAL, 2) == 5,
        "getsysopts leaves a running plan alone"
    );

    // VRS-RTK is the other CLAS engine: same layout
    let mut opt = load_mode(
        "vrs-rtk",
        "signals = [\"G1C\", \"G5Q\", \"E1X\", \"E5Q\", \"J1C\", \"J5Q\"]\n",
    );
    opt.correction = 4;
    apply_obsdef(&mut opt, flags);
    assert!(
        slot(&opt, SYS_GPS, 2) == 5 && slot(&opt, SYS_GAL, 1) == 0 && slot(&opt, SYS_GAL, 2) == 5,
        "vrs-rtk: claslib layout (L5 / E5a in slot 2, Galileo slot 1 empty)"
    );
    assert!(
        opt.sigplan.qzs_l1_claslib && opt.nf == 3,
        "vrs-rtk: claslib QZSS L1 code order, nf 3"
    );

    // SSR2OSR mode: list order, nf and frequency pair untouched
    let mut opt =
        load_mode("ssr2osr", "signals = [\"G1C\", \"G2W\", \"G5X\", \"E1C\", \"E5Q\", \"E7Q\", \"J1C\", \"J5Q\", \"J2X\"]\n");
    assert!(
        opt.correction == -1 && opt.nf == 3,
        "ssr2osr: correction not resolved, nf 3 from the signal count"
    );
    apply_obsdef(&mut opt, 0);
    assert!(
        slot(&opt, SYS_GAL, 1) == 5 && slot(&opt, SYS_GAL, 2) == 7,
        "ssr2osr: list order (Galileo E5a slot 1, E5b slot 2)"
    );
    assert!(
        slot(&opt, SYS_QZS, 1) == 5 && slot(&opt, SYS_QZS, 2) == 2,
        "ssr2osr: list order (QZSS L5 slot 1, L2 slot 2)"
    );
    assert!(
        !opt.sigplan.qzs_l1_claslib,
        "ssr2osr: default QZSS L1 code order"
    );
    assert!(
        opt.nf == 3 && opt.posopt[10] == 0 && opt.posopt[12] == 0,
        "ssr2osr: nf and frequency pair unchanged"
    );

    // the mode decides, not the correction
    let mut opt = load_mode(
        "ssr2osr",
        "signals = [\"G1C\", \"G5Q\", \"E1X\", \"E5Q\", \"J1C\", \"J5Q\"]\n",
    );
    opt.correction = 4;
    apply_obsdef(&mut opt, MRTK_OBSDEF_PPPSIG);
    assert!(
        slot(&opt, SYS_GPS, 1) == 5 && slot(&opt, SYS_GAL, 1) == 5,
        "ssr2osr + qzs-clas: list order (L5 / E5a in slot 1)"
    );
    assert!(
        opt.nf == 2 && opt.posopt[10] == 0,
        "ssr2osr + qzs-clas: nf and frequency pair unchanged"
    );

    // CLAS run followed by a PPP run with another correction and no signals list
    let mut opt = load("signals = [\"G1C\", \"G5Q\", \"E1X\", \"E5Q\", \"J1C\", \"J5Q\"]\n");
    apply_obsdef(&mut opt, flags);
    let mut opt = load_mode("ppp-kine", "");
    opt.correction = 1; // CORR_IGS
    apply_obsdef(&mut opt, flags);
    assert!(
        slot(&opt, SYS_GAL, 1) == 5 && slot(&opt, SYS_GAL, 2) == 7,
        "CLAS then igs: default layout restored"
    );
    assert!(
        !opt.sigplan.qzs_l1_claslib,
        "CLAS then igs: default QZSS L1 code order"
    );
}
