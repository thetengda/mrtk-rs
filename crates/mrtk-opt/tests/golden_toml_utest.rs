//! utest parity: t_toml — TOML options load/save semantics: deprecated aliases,
//! shadowing, string-list special keys, warnings, round-trip, .conf interplay.
//! assertions replicate the upstream test verbatim (warnings collected in-memory
//! instead of stderr capture).

use mrtk_opt::conf::{loadopts_str, saveopts_str};
use mrtk_opt::legacy::{finalize, satid2no, SysOpts};
use mrtk_opt::toml::loadopts_toml_str;

fn load(text: &str) -> (SysOpts, Vec<String>) {
    let mut sys = SysOpts::default();
    let mut sweep = None;
    let out = loadopts_toml_str(text, &mut sys, &mut sweep);
    finalize(&mut sys);
    (sys, out.warnings)
}

fn load_rejection(body: &str) -> mrtk_opt::PrcOpt {
    let text = format!("[rejection]\n{}", body);
    let (sys, _) = load(&text);
    sys.prcopt
}

fn has(warnings: &[String], needle: &str) -> bool {
    warnings.iter().any(|w| w.contains(needle))
}

fn count(warnings: &[String], needle: &str) -> usize {
    warnings.iter().filter(|w| w.contains(needle)).count()
}

#[test]
fn golden_toml_aliases_and_special_keys() {
    let fixture = concat!(
        "[receiver]\n",
        "phase_shift = \"table\"\n",
        "max_age = 99.0\n",
        "uncorr_bias = true\n",
        "iono_correction = \"maybe\"\n",
        "[server]\n",
        "regularly = 600\n",
        "[adaptive_filter]\n",
        "enabled = true\n",
        "[positioning.relative]\n",
        "max_age = 5.0\n",
        "[positioning]\n",
        "elevaton_mask = 15.0\n",
        "systems = [\"GPS\", \"GAL\"]\n",
        "excluded_sats = [\"G05\"]\n",
        "bds2_sats = [\"C09\", \"C10\"]\n",
        "bds_geo_sats = \"C59-C62\"\n",
        "[output]\n",
        "geoid_model = \"egm96\"\n",
        "[ambiguity_resolution]\n",
        "bds3_igso_sats = [\"C38-C40\"]\n",
        "[positioning.corrections]\n",
        "snr_fixed = 45\n",
    );
    let mut sys = SysOpts::default();
    let mut sweep = None;
    let out = loadopts_toml_str(fixture, &mut sys, &mut sweep);
    finalize(&mut sys);
    let w = &out.warnings;
    let p = &sys.prcopt;

    // aliases applied their values
    assert_eq!(
        p.phasshft, 1,
        "[receiver].phase_shift alias sets phasshft=1"
    );
    assert_eq!(
        p.regularly, 600,
        "[server].regularly alias sets regularly=600"
    );
    assert_eq!(
        p.prnadpt, 1,
        "[adaptive_filter].enabled alias sets prnadpt=1"
    );
    assert_eq!(p.unbias, 1, "[receiver].uncorr_bias alias sets unbias=1");
    // new location wins over the deprecated one
    assert_eq!(
        p.maxtdiff, 5.0,
        "[positioning.relative].max_age wins over [receiver].max_age"
    );

    // keys whose types changed parse into the right options
    assert_eq!(
        p.navsys,
        0x01 | 0x08,
        "systems string list sets the navsys mask"
    );
    let g05 = satid2no("G05").unwrap();
    assert_eq!(
        p.exsats[(g05 - 1) as usize],
        1,
        "excluded_sats marks the satellite excluded"
    );
    assert_eq!(p.posopt[11], 45, "snr_fixed integer parses into posopt[11]");
    assert_eq!(p.bds2prn, "C09,C10", "bds2_sats joins into bds2prn");
    assert_eq!(p.bds2prn_set, 1, "bds2prn marked set");
    assert_eq!(p.bds3igso, "C38-C40", "bds3_igso_sats joins into bds3igso");
    assert_eq!(p.bdsgeo, "C59-C62", "bds_geo_sats parses into bdsgeo");
    assert_eq!(
        sys.solopt.geoid, 1,
        "geoid_model = egm96 sets solopt.geoid=1"
    );

    // warnings emitted
    assert!(
        has(w, "[receiver].phase_shift is deprecated; move it to"),
        "deprecation warning phase_shift"
    );
    assert!(
        has(w, "[server].regularly is deprecated; move it to"),
        "deprecation warning regularly"
    );
    assert!(
        has(w, "[adaptive_filter].enabled is deprecated; move it to"),
        "deprecation warning adaptive_filter"
    );
    assert!(
        has(w, "[receiver].max_age is deprecated and ignored"),
        "shadowed-alias warning max_age"
    );
    assert!(
        has(w, "[receiver].uncorr_bias is deprecated; move it to"),
        "deprecation warning uncorr_bias"
    );
    assert!(
        has(w, "unknown key [positioning].elevaton_mask"),
        "unknown-key warning for typo"
    );
    assert!(
        has(w, "invalid value for receiver.iono_correction"),
        "invalid-value warning deprecated key"
    );
    assert!(
        !has(w, "invalid value for output.geoid_model"),
        "geoid_model egm96 valid"
    );
    assert_eq!(
        count(w, "unknown key [positioning].systems"),
        0,
        "systems not unknown"
    );
    assert_eq!(
        count(w, "unknown key [positioning].excluded_sats"),
        0,
        "excluded_sats not unknown"
    );
    assert_eq!(
        count(w, "unknown key [positioning].bds2_sats"),
        0,
        "bds2_sats not unknown"
    );
    assert_eq!(
        count(w, "unknown key [ambiguity_resolution].bds3_igso_sats"),
        0,
        "bds3_igso_sats not unknown"
    );

    // double load of an unchanged file: sweep runs once
    let out2 = loadopts_toml_str(fixture, &mut sys, &mut sweep);
    assert_eq!(
        count(&out2.warnings, "unknown key [positioning].elevaton_mask"),
        0,
        "second load of unchanged file does not re-sweep"
    );
}

#[test]
fn golden_toml_save_roundtrip() {
    let fixture = concat!(
        "[positioning]\n",
        "bds2_sats = [\"C09\", \"C10\"]\n",
        "[ambiguity_resolution]\n",
        "bds3_igso_sats = [\"C38-C40\"]\n",
    );
    let (sys, _) = load(fixture);
    // saveopts: overwrite succeeds, append reports error
    assert!(
        saveopts_str(&sys, true, false, None).is_some(),
        "saveopts .toml overwrite succeeds"
    );
    assert!(
        saveopts_str(&sys, true, true, None).is_none(),
        "saveopts .toml append reports an error"
    );
    // saved file reloads the same values
    let text = saveopts_str(&sys, true, false, None).unwrap();
    let (sys2, _) = load(&text);
    assert_eq!(sys2.prcopt.bds2prn, "C09,C10", "saved bds2_sats reloads");
    assert_eq!(sys2.prcopt.bds2prn_set, 1);
    assert_eq!(
        sys2.prcopt.bds3igso, "C38-C40",
        "saved bds3_igso_sats reloads"
    );
}

#[test]
fn golden_toml_bds2_absent_empty_oversized() {
    // absent: not set
    let (sys, _) = load("[positioning]\nsystems = [\"GPS\", \"BDS\"]\n");
    assert!(
        sys.prcopt.bds2prn.is_empty() && sys.prcopt.bds2prn_set == 0,
        "absent bds2_sats leaves empty+unset"
    );
    // explicit []: empty but set
    let (sys2, _) = load("[positioning]\nsystems = [\"GPS\", \"BDS\"]\nbds2_sats = []\n");
    assert!(
        sys2.prcopt.bds2prn.is_empty() && sys2.prcopt.bds2prn_set == 1,
        "bds2_sats = [] empty but set"
    );
    // oversized: rejected, defaults kept, invalid warnings
    let mut long = String::from("[positioning]\nsystems = [\"GPS\", \"BDS\"]\nbds2_sats = \"C09");
    for _ in 0..100 {
        long.push_str(",C10");
    }
    long.push_str("\"\n[ambiguity_resolution]\nbds3_igso_sats = [\"C06\"");
    for _ in 0..100 {
        long.push_str(", \"C07\"");
    }
    long.push_str("]\n");
    let (sys3, w3) = load(&long);
    assert!(
        sys3.prcopt.bds2prn.is_empty() && sys3.prcopt.bds2prn_set == 0,
        "oversized bds2_sats rejected"
    );
    assert!(
        sys3.prcopt.bds3igso.is_empty(),
        "oversized bds3_igso rejected"
    );
    assert!(
        has(&w3, "invalid value for positioning.bds2_sats"),
        "oversized bds2_sats invalid warning"
    );
    assert!(
        has(&w3, "invalid value for ambiguity_resolution.bds3_igso_sats"),
        "oversized bds3 invalid warning"
    );
}

#[test]
fn golden_toml_rejection_thresholds() {
    // #563: code_innovation unset inherits, explicit 0 kept
    let p = load_rejection("innovation = 1.0\n");
    assert!(
        p.maxinno == 1.0 && p.maxinno_code < 0.0,
        "code_innovation unset stays < 0"
    );
    let p = load_rejection("innovation = 1.0\ncode_innovation = 0.0\n");
    assert!(
        p.maxinno == 1.0 && p.maxinno_code == 0.0,
        "code_innovation = 0 kept"
    );
    let p = load_rejection("innovation = 1.0\ncode_innovation = 10.0\n");
    assert!(p.maxinno_code == 10.0, "code_innovation = 10 applied");
    // alpha: default 5% (index 3); "0.1%" is index 0
    assert_eq!(load_rejection("").alphaar, 3, "alpha defaults to 5%");
    let (sys, _) = load("[ambiguity_resolution.thresholds]\nalpha = \"0.1%\"\n");
    assert_eq!(sys.prcopt.alphaar, 0, "alpha = 0.1% is index 0");
}

#[test]
fn golden_conf_interop() {
    // legacy .conf: pos2-rejphase aliases to rejionno, pos2-rejcode=0 kept
    let conf = "pos2-rejionno =30\npos2-rejphase =1\npos2-rejcode =0\n";
    let mut sys = SysOpts::default();
    let mut sweep = None;
    let out = loadopts_str(conf, false, &mut sys, &mut sweep);
    finalize(&mut sys);
    let _ = out;
    assert!(sys.prcopt.maxinno == 1.0, "phase threshold sets maxinno");
    assert!(sys.prcopt.maxinno_code == 0.0, "rejcode 0 kept");
    // saved .conf: no pos2-rejphase line, pos2-rejcode present
    let saved = saveopts_str(&sys, false, false, None).unwrap();
    let has_rejphase = saved.lines().any(|l| l.starts_with("pos2-rejphase"));
    let has_rejcode = saved.lines().any(|l| l.starts_with("pos2-rejcode"));
    assert!(
        !has_rejphase && has_rejcode,
        "saved .conf has pos2-rejcode and no pos2-rejphase"
    );
    // defaults: code threshold unset, hold variance 0.001
    let d = SysOpts::default();
    assert!(d.prcopt.maxinno_code < 0.0, "default code threshold unset");
    assert!(d.prcopt.varholdamb == 0.001, "default hold variance 0.001");
    // explicit hold variance 0 kept
    let (sys2, _) = load("[ambiguity_resolution.hold]\nvariance = 0.0\n");
    assert!(sys2.prcopt.varholdamb == 0.0, "hold variance = 0 kept");
}

#[test]
fn golden_toml_rtkrcv_combined_save() {
    // rtkrcv "save x.toml" (#342): own options merged with sysopts — sections once
    use mrtk_opt::toml::saveopts_toml_ext;
    let sys = SysOpts::default();
    let extra: &[(&str, i32, String)] = &[
        ("console-passwd", 2, "pw".to_string()),
        ("file-cmdfile1", 2, "start.cmd".to_string()),
    ];
    let text = saveopts_toml_ext(&sys, Some("t_toml"), extra);
    let count = |needle: &str| text.lines().filter(|l| l.trim() == needle).count();
    assert_eq!(
        count("[files]"),
        1,
        "[files] written once for keys of both tables"
    );
    assert_eq!(count("[console]"), 1, "[console] written");
    assert_eq!(count("[positioning]"), 1, "[positioning] written");
    // the extra keys appear with their values
    assert!(text.contains("passwd"), "console-passwd key present");
    assert!(text.contains("start.cmd"), "cmdfile1 value present");
}

#[test]
fn set_bdsopt_applies_all_tables_and_resets_only_invalid_entries() {
    let mut p = mrtk_opt::PrcOpt::default();
    p.bds2prn = "C09,C10".to_string();
    p.bds3igso = "C38-C40".to_string();
    p.bdsgeo = "C59-C62".to_string();
    assert!(mrtk_opt::bdsopt::set_bdsopt(&p, false));
    assert!(mrtk_nav::bds::is_bds2prn(9) && mrtk_nav::bds::is_bds2prn(10));
    assert!(mrtk_nav::bds::is_bds3igso(38) && mrtk_nav::bds::is_bds3igso(40));
    assert!(!mrtk_nav::bds::is_bds3igso(6));
    assert!(mrtk_nav::bds::is_bdsgeo(59) && mrtk_nav::bds::is_bdsgeo(62));
    assert!(!mrtk_nav::bds::is_bdsgeo(1));

    p.bds3igso = "X1".to_string();
    p.bdsgeo = "C01,C03".to_string();
    assert!(
        !mrtk_opt::bdsopt::set_bdsopt(&p, false),
        "one invalid entry fails the composite operation"
    );
    assert!(
        mrtk_nav::bds::is_bds3igso(6) && !mrtk_nav::bds::is_bds3igso(38),
        "the invalid IGSO entry resets to upstream C06-C08 defaults"
    );
    assert!(
        mrtk_nav::bds::is_bdsgeo(1) && mrtk_nav::bds::is_bdsgeo(3) && !mrtk_nav::bds::is_bdsgeo(2),
        "later valid tables are still applied after an invalid entry"
    );
    assert!(
        mrtk_nav::bds::is_bds2prn(9),
        "the valid generation table is retained"
    );

    mrtk_nav::bds::set_bds2prn(None);
    mrtk_nav::bds::set_bds3igso(None);
    mrtk_nav::bds::set_bdsgeo(None);
}
