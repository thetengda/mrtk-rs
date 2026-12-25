//! red-green seam for the minimal realtime PMODE_PPP persistent shell.

use mrtk_opt::types::PrcOpt;
use mrtk_rcv::STRFMT_SEPT;
use mrtk_rtksvr::position::{PMODE_PPP_KINEMA, SOLQ_NONE, SOLQ_PPP, SOLQ_SINGLE};
use mrtk_rtksvr::ppp_realtime::ppp_options_from_prcopt;
use mrtk_rtksvr::svr::RtkSvr;

fn fixture() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/malib_sbf_posseed.sbf")
}

fn madoca_shell_prcopt() -> PrcOpt {
    let mut prcopt = PrcOpt::default();
    prcopt.mode = PMODE_PPP_KINEMA;
    prcopt.navsys = 0x1d;
    prcopt.correction = 3;
    prcopt.sateph = 3;
    prcopt.ionoopt = 4;
    prcopt.tropopt = 3;
    prcopt.nf = 2;
    prcopt.elmin = 10.0f64.to_radians();
    let (sigcfg, _) = mrtk_io::sigplan::sigcfg_from_signals(&[
        "G1C", "G2W", "R1C", "R2C", "E1C", "E5Q", "J1C", "J5Q",
    ])
    .unwrap();
    prcopt.sigcfg = sigcfg;
    prcopt.sigcfg_set = 1;
    mrtk_opt::legacy::apply_obsdef(&mut prcopt, 0);
    prcopt
}

fn decode_fixture(prcopt: PrcOpt) -> (Box<RtkSvr>, mrtk_rtcm::msm::Obs) {
    let bytes = std::fs::read(fixture()).unwrap();
    let mut svr = RtkSvr::new();
    svr.prcopt = prcopt;
    svr.configure_raw_signal_options(0);
    svr.format = [STRFMT_SEPT, 0, 0];
    svr.cycle = 1000;
    svr.buff[0] = vec![0u8; bytes.len()];
    svr.buff[0][..bytes.len()].copy_from_slice(&bytes);
    svr.nb[0] = bytes.len() as i32;
    assert_eq!(svr.decoderaw(0), 8);
    let epoch = svr.merged_epoch(0);
    (svr, epoch)
}

#[test]
fn invalid_ssr_geometry_row_still_enters_temporal_bias_scan() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            /* fidelity: upstream pppos passes every rover observation into
            udstate_ppp before residual satellite-position exclusion. A row
            whose SSR orbit/clock is invalid still receives udbias process
            noise and can initialize phase-bias states from valid SSR bias
            corrections; dropping it before ppp_epoch loses that temporal
            ownership and later convergence continuity. */
            let (mut svr, epoch) = decode_fixture(madoca_shell_prcopt());
            inject_valid_zero_ssr(&mut svr, &epoch);
            let victim = epoch
                .data
                .iter()
                .take(epoch.n)
                .filter(|d| d.rcv == 1)
                .find(|d| {
                    d.p[0] != 0.0
                        && d.p[1] != 0.0
                        && d.l[0] != 0.0
                        && d.l[1] != 0.0
                        && svr.nav_ssr_ch[(d.sat - 1) as usize]
                            .vcbias
                            .iter()
                            .any(|v| *v != 0)
                })
                .unwrap()
                .sat;
            let victim_idx = (victim - 1) as usize;
            svr.nav_ssr_ch[victim_idx].t0[0] = mrtk_core::time::Gtime::default();
            svr.nav_ssr_ch[victim_idx].t0[1] = mrtk_core::time::Gtime::default();
            svr.ppp_engine = Some(mrtk_ppp::ppp::Ppp::new(ppp_options_from_prcopt(
                &svr.prcopt,
            )));
            assert!(svr.rtkpos_ppp(&epoch));
            let ppp = svr.ppp_engine.as_ref().unwrap();
            let j = mrtk_ppp::ppp::ib(victim, 0);
            assert!(
                ppp.x[j] != 0.0 && ppp.p[j + j * mrtk_ppp::ppp::NX] > 0.0,
                "the invalid-geometry observation row must still initialize/age its bias state: sat={victim} x={} p={}",
                ppp.x[j],
                ppp.p[j + j * mrtk_ppp::ppp::NX]
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn rtksvrstart_allocates_persistent_ppp_engine_for_ppp_modes() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let strs = [0i32; 8];
            let paths: [String; 8] = std::array::from_fn(|_| String::new());
            let formats = [0, 0, 0];
            let prcopt = madoca_shell_prcopt();
            let mut svr = RtkSvr::new();
            svr.start(
                10, 4096, &strs, &paths, &formats, 0, 0, 0, &[0.0; 3], &prcopt,
            )
            .expect("start");
            assert!(
                svr.with_worker(|w| w.ppp_engine.is_some()).expect("worker"),
                "PMODE_PPP_KINEMA owns a persistent PPP filter"
            );
            svr.stop();
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn ppp_shell_suppresses_spp_fallback_by_default_when_ppp_measurements_drop() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let (mut svr, epoch) = decode_fixture(madoca_shell_prcopt());
            inject_orbit_clock_only_ssr(&mut svr, &epoch);
            svr.ppp_engine = Some(mrtk_ppp::ppp::Ppp::new(ppp_options_from_prcopt(
                &svr.prcopt,
            )));
            let solved = svr.rtkpos_ppp(&epoch);
            assert!(solved, "rtkpos still returns the completed rover epoch");
            assert_eq!(svr.sol.stat, SOLQ_NONE);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn ppp_shell_keeps_spp_fallback_when_outsingle_is_enabled() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let mut prcopt = madoca_shell_prcopt();
            prcopt.outsingle = 1;
            let (mut svr, epoch) = decode_fixture(prcopt);
            inject_orbit_clock_only_ssr(&mut svr, &epoch);
            svr.ppp_engine = Some(mrtk_ppp::ppp::Ppp::new(ppp_options_from_prcopt(
                &svr.prcopt,
            )));
            let solved = svr.rtkpos_ppp(&epoch);
            assert!(solved, "rtkpos returns the rover SPP fallback solution");
            assert_eq!(svr.sol.stat, SOLQ_SINGLE);
            assert!(svr.sol.ns >= 14);
        })
        .unwrap()
        .join()
        .unwrap();
}

fn inject_ssr(svr: &mut RtkSvr, epoch: &mrtk_rtcm::msm::Obs, valid_biases: bool, dclk: f64) {
    let time = epoch.data[0].time;
    for d in epoch.data.iter().take(epoch.n).filter(|d| d.rcv == 1) {
        let idx = (d.sat - 1) as usize;
        if idx >= mrtk_rtksvr::svr::MAXSAT {
            continue;
        }
        let iode = if let Some(eph) = svr.nav.seleph(time, d.sat, -1) {
            eph.iode
        } else if let Some(geph) = svr.nav.geph_for(d.sat, time) {
            geph.iode
        } else {
            continue;
        };
        let mut c = mrtk_nav::has::Ssr::default();
        c.t0[0] = time.timeadd(-20.0);
        c.t0[1] = time.timeadd(-10.0);
        c.t0[2] = time.timeadd(-1.0);
        c.udi[0] = 30.0;
        c.udi[1] = 2.0;
        c.udi[2] = 1.0;
        c.iod[0] = 1;
        c.iod[1] = 1;
        c.iod[2] = 1;
        c.iode = iode;
        if valid_biases {
            /* zero-bias+valid is a genuine no-op MADOCA correction upstream.
            mark every code valid so each sigplan-selected measurement remains usable */
            c.vcbias.fill(1);
            c.vpbias.fill(1);
        }
        c.dclk[0] = dclk;
        svr.nav_ssr_ch[idx] = c;
    }
}

fn inject_valid_zero_ssr(svr: &mut RtkSvr, epoch: &mrtk_rtcm::msm::Obs) {
    inject_ssr(svr, epoch, true, 0.0);
}

fn inject_orbit_clock_only_ssr(svr: &mut RtkSvr, epoch: &mrtk_rtcm::msm::Obs) {
    inject_ssr(svr, epoch, false, 0.0);
}

#[test]
fn ppp_shell_consumes_valid_zero_ssr_and_outputs_persistent_ppp_solution() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let (mut svr, epoch) = decode_fixture(madoca_shell_prcopt());
            inject_valid_zero_ssr(&mut svr, &epoch);
            svr.ppp_engine = Some(mrtk_ppp::ppp::Ppp::new(ppp_options_from_prcopt(
                &svr.prcopt,
            )));
            let mut positions = Vec::new();
            let mut variances = Vec::new();
            for i in 0..8 {
                let epoch = svr.merged_epoch(i);
                let solved = svr.rtkpos_ppp(&epoch);
                assert!(solved, "epoch {i}");
                assert_eq!(
                    svr.sol.stat, SOLQ_PPP,
                    "epoch {i}: valid zero SSR orbit/clock plus valid zero biases enters PPP: ns={} qr={:?}",
                    svr.sol.ns, svr.sol.qr
                );
                assert!(svr.sol.ns >= 4, "epoch {i}");
                assert!(
                    svr.sol.qr[0] > 0.0 && svr.sol.qr[1] > 0.0 && svr.sol.qr[2] > 0.0,
                    "epoch {i}"
                );
                positions.push(svr.sol.rr);
                variances.push(svr.sol.qr[0] + svr.sol.qr[1] + svr.sol.qr[2]);
            }
            let ppp = svr.ppp_engine.as_ref().unwrap();
            assert!(ppp.prev_time.is_some(), "persistent engine epoch memory");
            assert!(
                positions.windows(2).any(|w| w[0] != w[1]),
                "eight independent epochs are not one frozen copy"
            );
            assert!(
                variances.last().unwrap() < variances.first().unwrap(),
                "persistent ambiguity/ionosphere states tighten the covariance: {:?}",
                variances
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

fn inject_valid_clock_ssr(svr: &mut RtkSvr, epoch: &mrtk_rtcm::msm::Obs, dclk: f64) {
    inject_ssr(svr, epoch, true, dclk);
}

#[test]
fn ppp_spp_seed_uses_ssr_positions_when_ephemeris_option_is_ssrapc() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let mut broadcast_only_prc = madoca_shell_prcopt();
            broadcast_only_prc.outsingle = 1;
            let (mut zero_ssr, epoch_zero) = decode_fixture(broadcast_only_prc);
            inject_valid_zero_ssr(&mut zero_ssr, &epoch_zero);
            assert!(zero_ssr.rtkpos_ppp(&epoch_zero));
            let clock_without = zero_ssr.spp_dtr;
            let rr_without = zero_ssr.sol.rr;

            let mut ssr_prc = madoca_shell_prcopt();
            ssr_prc.outsingle = 1;
            let (mut with_ssr, epoch_with) = decode_fixture(ssr_prc);
            inject_valid_clock_ssr(&mut with_ssr, &epoch_with, 30.0);
            assert!(with_ssr.rtkpos_ppp(&epoch_with));

            let clock_delta = clock_without
                .iter()
                .zip(with_ssr.spp_dtr.iter())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f64, f64::max);
            let rr_delta = rr_without
                .iter()
                .zip(with_ssr.sol.rr.iter())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f64, f64::max);
            assert!(
                clock_delta > 1.0 || rr_delta > 1.0,
                "upstream pntpos keeps sateph=SSRAPC for the PPP seed; a valid 30 m SSR clock must change the seed, clock_delta={clock_delta} rr_delta={rr_delta}"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

fn iono_covariance_with_stale_azel(stale_el: f64) -> f64 {
    let (mut svr, epoch) = decode_fixture(madoca_shell_prcopt());
    inject_valid_zero_ssr(&mut svr, &epoch);
    let sat = epoch
        .data
        .iter()
        .take(epoch.n)
        .find(|d| d.rcv == 1 && d.sat == 26)
        .unwrap()
        .sat;
    let idx = mrtk_ppp::ppp::ii(sat);
    let mut ppp = mrtk_ppp::ppp::Ppp::new(ppp_options_from_prcopt(&svr.prcopt));
    ppp.x[idx] = 0.5;
    ppp.p[idx + idx * mrtk_ppp::ppp::NX] = 0.01;
    svr.ppp_engine = Some(ppp);
    assert!(svr.rtkpos_ppp(&epoch));
    /* process noise is inactive on the first epoch (tt=0), so seed the stale
    elevation only after that epoch and measure the second. Upstream overwrites
    it with the current SPP azel before udstate. */
    svr.ppp_engine.as_mut().unwrap().ssat[(sat - 1) as usize].azel_el = stale_el;
    let epoch2 = svr.merged_epoch(1);
    assert!(svr.rtkpos_ppp(&epoch2));
    let ppp = svr.ppp_engine.as_ref().unwrap();
    let azel = ppp.ssat[(sat - 1) as usize].azel;
    assert!(
        azel[0].abs() > 1e-12 && azel[1] > 0.0,
        "SPP geometry must propagate both azimuth and elevation for pppoutstat: sat={sat} azel={azel:?}"
    );
    ppp.p[idx + idx * mrtk_ppp::ppp::NX]
}

#[test]
fn spp_seed_refreshes_ppp_ssat_elevation_before_udiono() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            /* fidelity: upstream pntpos rewrites rtk->ssat azel for the current
            epoch before pppos/udstate. udiono therefore never consumes a stale
            previous-epoch elevation for ionospheric process noise. */
            let low = iono_covariance_with_stale_azel(5.0f64.to_radians());
            let high = iono_covariance_with_stale_azel(80.0f64.to_radians());
            assert!(
                (low - high).abs() < 1e-15,
                "current-epoch SPP azel must overwrite the stale seed: low={low:.15e} high={high:.15e}"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn process_positioning_routes_ppp_modes_to_persistent_shell() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let (mut svr, epoch) = decode_fixture(madoca_shell_prcopt());
            inject_valid_zero_ssr(&mut svr, &epoch);
            svr.cycle = 10000;
            svr.ppp_engine = Some(mrtk_ppp::ppp::Ppp::new(ppp_options_from_prcopt(
                &svr.prcopt,
            )));
            let outage = svr.process_positioning([8, 0, 0], mrtk_stream::stream::tickget());
            assert_eq!(outage, 0);
            assert_eq!(svr.nsol, 8);
            assert!(
                (0..svr.nsol as usize).all(|i| svr.solbuf[i].stat == SOLQ_PPP),
                "all eight deterministic epochs are PPP solutions: {:?}",
                (0..svr.nsol as usize)
                    .map(|i| svr.solbuf[i].stat)
                    .collect::<Vec<_>>()
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn realtime_ppp_process_positioning_populates_sat_residual_status_rows() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let (mut svr, epoch) = decode_fixture(madoca_shell_prcopt());
            inject_valid_zero_ssr(&mut svr, &epoch);
            svr.cycle = 10000;
            svr.ppp_engine = Some(mrtk_ppp::ppp::Ppp::new(ppp_options_from_prcopt(
                &svr.prcopt,
            )));
            let path = std::env::temp_dir().join(format!(
                "mrtk-rs-ppp-shell-stat-{}.stat",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&path);
            assert!(svr.open_solution_stat(path.to_str().unwrap(), 2));
            let outage = svr.process_positioning([8, 0, 0], mrtk_stream::stream::tickget());
            assert_eq!(outage, 0);
            svr.close_solution_stat();
            let text = std::fs::read_to_string(&path).unwrap();
            let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("$SAT,")).collect();
            assert!(
                rows.len() >= 8 * 4,
                "real fixture must write per-frequency rows over all eight epochs: rows={}",
                rows.len()
            );
            assert!(
                rows.iter().any(|row| {
                    let f: Vec<&str> = row.split(',').collect();
                    f.len() == 18
                        && f[7].parse::<f64>().unwrap_or(0.0) != 0.0
                        && f[8].parse::<f64>().unwrap_or(0.0) != 0.0
                        && f[9] == "1"
                        && f[10].parse::<f64>().unwrap_or(0.0) > 0.0
                        && !f[17].is_empty()
                }),
                "at least one real residual row must carry nonzero resp/resc, vsat, SNR and observation code"
            );
            let _ = std::fs::remove_file(&path);
        })
        .unwrap()
        .join()
        .unwrap();
}
