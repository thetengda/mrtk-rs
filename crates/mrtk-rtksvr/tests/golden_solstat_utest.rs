//! golden: realtime detailed solution-status file lifecycle.
//!
//! The state-record strings are anchored by the direct upstream C oracle used
//! in golden_outstat_utest.rs. This lane verifies server-scoped ownership of
//! upstream rtkopenstat/outsolstat/rtkclosestat semantics without a process-global FILE*.

use mrtk_core::time::Gtime;
use mrtk_ppprtk::engine::{PppRtkEngine, SOLQ_FLOAT};
use mrtk_rtksvr::svr::RtkSvr;

#[test]
fn solution_stat_writes_ppprtk_state_records_to_server_owned_file() {
    let path = std::env::temp_dir().join(format!("mrtk-rs-solstat-{}.stat", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut svr = RtkSvr::new();
    svr.prcopt.mode = mrtk_rtksvr::position::PMODE_PPP_RTK;
    assert!(svr.open_solution_stat(path.to_str().unwrap(), 1));

    let mut eng = PppRtkEngine::new_dyn(2, true, true, 0);
    let nx = eng.layout.nx();
    eng.sol.stat = SOLQ_FLOAT;
    eng.x[0] = -3957235.1234;
    eng.x[1] = 3310368.5678;
    eng.x[2] = 3737529.9876;
    eng.x[3] = 0.11;
    eng.x[4] = -0.22;
    eng.x[5] = 0.33;
    eng.x[6] = 0.001;
    eng.x[7] = -0.002;
    eng.x[8] = 0.003;
    for i in 0..9 {
        let s = 0.01 * (i + 1) as f64;
        eng.p[i + i * nx] = s * s;
    }
    let j = eng.layout.ii(7);
    eng.x[j] = 0.1234;
    eng.p[j + j * nx] = 0.0025;
    eng.ssat[6].vs = true;
    eng.ssat[6].az = 0.5;
    eng.ssat[6].el = 0.6;
    let time = Gtime::from_epoch(&[2019.0, 8.0, 27.0, 16.0, 2.0, 3.25]).unwrap();
    svr.sol.time = time;
    svr.sol.stat = SOLQ_FLOAT;
    svr.sol.rr = [eng.x[0], eng.x[1], eng.x[2], 0.0, 0.0, 0.0];
    svr.ppprtk_engine = Some(eng);

    svr.write_solution_stat();
    svr.close_solution_stat();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        concat!(
            "$POS,2068,230523.250,2,-3957235.1234,3310368.5678,3737529.9876,0.0100,0.0200,0.0300\n",
            "$VELACC,2068,230523.250,2,0.0982,0.3995,0.0122,0.00089,0.00363,0.00011,0.0000,0.0000,0.0000,0.00000,0.00000,0.00000\n",
            "$ION,2068,230523.250,2,G07,28.6,34.4,0.1234,0.0500\n"
        )
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn solution_stat_level2_writes_sat_residual_status_rows() {
    let path = std::env::temp_dir().join(format!("mrtk-rs-solstat-l2-{}.stat", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut svr = RtkSvr::new();
    svr.prcopt.mode = mrtk_rtksvr::position::PMODE_PPP_RTK;
    assert!(svr.open_solution_stat(path.to_str().unwrap(), 2));

    let mut eng = PppRtkEngine::new_dyn(2, true, true, 0);
    eng.sol.stat = SOLQ_FLOAT;
    eng.x[0] = -3957235.1234;
    eng.x[1] = 3310368.5678;
    eng.x[2] = 3737529.9876;
    let ss = &mut eng.ssat[6];
    ss.vs = true;
    ss.az = 0.5;
    ss.el = 0.6;
    ss.resp[0] = 1.2345;
    ss.resc[0] = -0.0567;
    ss.vsat[0] = true;
    ss.snr[0] = 456;
    ss.fix[0] = 2;
    ss.slip[0] = 3;
    ss.lock[0] = 123;
    ss.outc[0] = 4;
    ss.slipc[0] = 1;
    ss.rejc[0] = 2;
    let time = Gtime::from_epoch(&[2019.0, 8.0, 27.0, 16.0, 2.0, 3.25]).unwrap();
    svr.sol.time = time;
    svr.sol.stat = SOLQ_FLOAT;
    svr.sol.rr = [eng.x[0], eng.x[1], eng.x[2], 0.0, 0.0, 0.0];
    svr.ppprtk_engine = Some(eng);

    svr.write_solution_stat();
    svr.close_solution_stat();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("$SAT,2068,230523.250,G07,1,28.6,34.4,1.2345,-0.0567,1,0.5,2,3,123,4,1,2,\n"),
        "statlevel 2 appends upstream residual/status rows: {text:?}"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn solution_stat_writes_realtime_ppp_state_records_to_server_owned_file() {
    let path =
        std::env::temp_dir().join(format!("mrtk-rs-solstat-ppp-{}.stat", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut svr = RtkSvr::new();
    svr.prcopt.mode = mrtk_rtksvr::position::PMODE_PPP_KINEMA;
    svr.prcopt.dynamics = 0;
    svr.prcopt.tropopt = mrtk_ppp::outstat::TROPOPT_EST;
    svr.prcopt.ionoopt = mrtk_ppp::outstat::IONOOPT_IFLC;
    assert!(svr.open_solution_stat(path.to_str().unwrap(), 1));

    let mut ppp = mrtk_ppp::ppp::Ppp::new(mrtk_ppp::ppp::PppOptions::default());
    ppp.x[0] = -3957235.1234;
    ppp.x[1] = 3310368.5678;
    ppp.x[2] = 3737529.9876;
    for i in 0..3 {
        let s = 0.01 * (i + 1) as f64;
        ppp.p[i + i * mrtk_ppp::ppp::NX] = s * s;
    }
    let c0 = mrtk_ppp::ppp::ic(0);
    ppp.x[c0] = 0.001;
    ppp.x[c0 + 1] = 0.002;
    ppp.p[c0 + c0 * mrtk_ppp::ppp::NX] = 0.000001;
    ppp.p[(c0 + 1) + (c0 + 1) * mrtk_ppp::ppp::NX] = 0.000002;
    let t = mrtk_ppp::ppp::it();
    ppp.x[t] = 0.2234;
    ppp.p[t + t * mrtk_ppp::ppp::NX] = 0.0025;
    let time = Gtime::from_epoch(&[2019.0, 8.0, 27.0, 16.0, 2.0, 3.25]).unwrap();
    svr.sol.time = time;
    svr.sol.stat = mrtk_rtksvr::position::SOLQ_PPP;
    svr.sol.rr = [ppp.x[0], ppp.x[1], ppp.x[2], 0.0, 0.0, 0.0];
    svr.ppp_engine = Some(ppp);

    svr.write_solution_stat();
    svr.close_solution_stat();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        concat!(
            "$POS,2068,230523.250,6,-3957235.1234,3310368.5678,3737529.9876,0.0100,0.0200,0.0300\n",
            "$CLK,2068,230523.250,6,1,0.003,0.007,0.003,0.005\n",
            "$TROP,2068,230523.250,6,1,0.2234,0.0500\n"
        )
    );
    let _ = std::fs::remove_file(&path);
}
