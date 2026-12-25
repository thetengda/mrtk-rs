//! red-green seam for realtime receiver observations entering the PPP engine.
//! upstream realtime obsd_t stores OBSCODES indices; the postprocessing PPP
//! lane consumes the RINEX-facing two-character packed representation.

use mrtk_io::sigplan::obs2code;
use mrtk_rtcm::msm::{Obsd, SNR_UNIT};
use mrtk_rtksvr::ppp_realtime::{obsd_to_ppp_obs, ppp_options_from_prcopt};
use mrtk_rtksvr::svr::RtkSvr;

fn packed(s: &str) -> u16 {
    let b = s.as_bytes();
    (b[0] as u16) << 8 | b[1] as u16
}

#[test]
fn realtime_obscode_indexes_convert_to_ppp_packed_rinex_codes() {
    let mut d = Obsd::default();
    d.sat = 1;
    d.rcv = 1;
    d.code[0] = obs2code("1C");
    d.code[1] = obs2code("5X");
    d.code[2] = obs2code("2W");
    d.l = [101.0, 202.0, 303.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    d.p = [201.0, 302.0, 403.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    d.d = [11.0, 22.0, 33.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    d.snr[0] = (45.0 / SNR_UNIT + 0.5) as u16;
    d.snr[1] = (42.0 / SNR_UNIT + 0.5) as u16;
    d.lli[0] = 1;
    d.lli[1] = 2;

    let out = obsd_to_ppp_obs(&d, 2);
    assert_eq!(out.sat, 1);
    assert_eq!(out.rcv, 1);
    assert_eq!(out.code[0], packed("1C"));
    assert_eq!(out.code[1], packed("5X"));
    assert_eq!(out.code[2], 0, "nf=2 consumes the first two engine slots");
    assert_eq!((out.l[0], out.l[1]), (101.0, 202.0));
    assert_eq!((out.p[0], out.p[1]), (201.0, 302.0));
    assert_eq!((out.d[0], out.d[1]), (11.0, 22.0));
    assert!((out.snr[0] - 45.0).abs() < 1e-9);
    assert!((out.snr[1] - 42.0).abs() < 1e-9);
    assert_eq!((out.lli[0], out.lli[1]), (1, 2));
}

#[test]
fn real_sbf_sigplan_rows_convert_without_slot_remapping() {
    let bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/malib_sbf_posseed.sbf"),
    )
    .unwrap();
    let mut svr = RtkSvr::new();
    svr.prcopt.navsys = 0x1d;
    let (sigcfg, _) = mrtk_io::sigplan::sigcfg_from_signals(&[
        "G1C", "G2W", "R1C", "R2C", "E1C", "E5Q", "J1C", "J5Q",
    ])
    .unwrap();
    svr.prcopt.sigcfg = sigcfg;
    svr.prcopt.sigcfg_set = 1;
    svr.configure_raw_signal_options(0);
    svr.format = [mrtk_rcv::STRFMT_SEPT, 0, 0];
    svr.buff[0] = vec![0u8; bytes.len()];
    svr.buff[0][..bytes.len()].copy_from_slice(&bytes);
    svr.nb[0] = bytes.len() as i32;
    assert_eq!(svr.decoderaw(0), 8);
    let epoch = svr.merged_epoch(0);

    let check = |sat: i32, want: &str| {
        let d = epoch
            .data
            .iter()
            .take(epoch.n)
            .find(|d| d.sat == sat)
            .expect("satellite in first real epoch");
        let out = obsd_to_ppp_obs(d, 2);
        assert_eq!(out.code[1], packed(want), "sat{sat} second slot");
    };
    check(26, "2W");
    check(40, "2C");
    check(61, "5Q");
    check(97, "5Q");
}

#[test]
fn prcopt_maps_into_realtime_ppp_options_without_defaults_drift() {
    let mut prc = mrtk_opt::types::PrcOpt::default();
    prc.elmin = 10.0f64.to_radians();
    prc.err[1] = 0.004;
    prc.err[2] = 0.005;
    prc.eratio = [300.0, 250.0, 100.0];
    prc.uraratio = 0.1;
    prc.prn[0] = 2e-4;
    prc.prn[1] = 2e-2;
    prc.prn[2] = 3e-4;
    prc.prn[4] = 4e-2;
    prc.maxinno = 50.0;
    prc.thresslip = 0.15;
    prc.thresdop = 0.35;
    prc.sateph = 3;
    prc.correction = 3;
    prc.ionocorr = 0;
    prc.pppopt = "-IONOCORR_REJ_STD=0.5".to_string();
    prc.thresar[0] = 1.5;
    prc.thresar[1] = 0.2;
    prc.armaxiter = 10;
    prc.elmaskar = 15.0f64.to_radians();
    prc.modear = 0;
    prc.tidecorr = 1;
    prc.posopt[2] = 1;
    prc.sigplan.set = true;

    let opt = ppp_options_from_prcopt(&prc);
    assert_eq!(opt.elmin, prc.elmin);
    assert_eq!(opt.err[1], 0.004);
    assert_eq!(opt.eratio[0], 300.0);
    assert_eq!(opt.uraratio, 0.1);
    assert_eq!(opt.prn[0], 2e-4);
    assert_eq!(opt.prn[4], 4e-2);
    assert_eq!(opt.maxinno, 50.0);
    assert_eq!(opt.thresslip, 0.15);
    assert_eq!(opt.thresdop, 0.35);
    assert_eq!(opt.sateph, 3);
    assert_eq!(opt.correction, 3);
    assert!(!opt.ionocorr);
    assert_eq!(opt.pppopt, prc.pppopt);
    assert_eq!(opt.thresar, [1.5, 0.2]);
    assert_eq!(opt.armaxiter, 10);
    assert_eq!(opt.elmaskar, prc.elmaskar);
    assert!(!opt.ar, "modear=off disables PPP-AR");
    assert!(opt.tidecorr);
    assert!(opt.phase_windup);
    assert!(opt.sigplan.set);
}
