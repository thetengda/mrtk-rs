use mrtk_clas::dispatch::{feed_byte, ChannelState};
use mrtk_core::time::Gtime;
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_io::sigplan::{obs2code, SigPlan};
use mrtk_rtcm::msm::{Obs, Obsd, MAXOBS};
use mrtk_rtksvr::svr::RtkSvr;
use std::path::{Path, PathBuf};

fn rinex_to_rtcm(o: &mrtk_io::rinex_obs::Obs) -> Obsd {
    let mut out = Obsd {
        time: o.time,
        sat: o.sat,
        rcv: 1,
        ..Default::default()
    };
    for slot in 0..mrtk_io::sig::NFREQ {
        let packed = o.code[slot];
        if packed == 0 {
            continue;
        }
        let label = [(packed >> 8) as u8 as char, (packed & 0xff) as u8 as char]
            .iter()
            .collect::<String>();
        let code = obs2code(label.trim());
        if code == 0 {
            continue;
        }
        let band = mrtk_io::sigplan::code2freq_num(code);
        let dst = match band {
            1 => 0usize,
            2 => 1,
            5 => 2,
            _ => continue,
        };
        out.code[dst] = code;
        out.l[dst] = o.l[slot];
        out.p[dst] = o.p[slot];
        out.d[dst] = o.d[slot];
        out.snr[dst] = (o.snr[slot] / mrtk_rtcm::msm::SNR_UNIT + 0.5) as u16;
        out.lli[dst] = o.lli[slot];
    }
    out
}

fn prepared_server(target: Gtime) -> (Box<RtkSvr>, Obs) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../mrtk-ppprtk/tests");
    let rinex = read_rinex_obs(Path::new(&format!("{dir}/0627239Q.obs"))).unwrap();
    let nav = read_rinex_nav(Path::new(&format!("{dir}/sept_2019239.nav"))).unwrap();
    let l6 = std::fs::read(format!("{dir}/2019239Q.l6")).unwrap();
    let grid_def = mrtk_clas::griddef::read_grid_def(
        &std::fs::read_to_string(format!("{dir}/clas_grid.def")).unwrap(),
    )
    .unwrap();
    let mut ch = ChannelState {
        grid_pos: grid_def,
        ..Default::default()
    };
    let week = target.gpst_week();
    let target_s = target.sec as f64 + target.frac;
    let frames = l6.len() / 250;
    for fi in 0..frames {
        let newest = ch
            .bank
            .clocks
            .iter()
            .filter(|e| e.in_use)
            .map(|e| e.time_gps_s)
            .fold(0.0f64, f64::max);
        if newest >= target_s {
            break;
        }
        for &b in &l6[fi * 250..(fi + 1) * 250] {
            feed_byte(&mut ch, b, week);
        }
    }
    // mirror rtksvr decoderaw's bootstrap correction scan: direct feed_byte
    // fills the bank but does not run the server-side grid-status update hook
    for net in 1..mrtk_clas::griddef::CLAS_MAX_NETWORK as i32 {
        let fastfix = ch.bank.fastfix.get(net as usize).copied().unwrap_or(false);
        if let Some(corr) =
            mrtk_clas::corr::bank_get_close_realtime(&ch.bank, ch.l6.time, net, fastfix)
        {
            mrtk_clas::dispatch::check_grid_status(&mut ch, &corr);
        }
    }
    let mut obs = Obs {
        n: 0,
        data: vec![Obsd::default(); MAXOBS * 2],
    };
    for o in rinex.iter().filter(|o| o.time.sec == target.sec) {
        obs.data[obs.n] = rinex_to_rtcm(o);
        obs.n += 1;
    }
    assert!(obs.n > 8, "target epoch rover satellites");

    let mut svr = RtkSvr::new();
    svr.prcopt.mode = 9;
    svr.prcopt.nf = 3;
    svr.prcopt.dynamics = 1;
    svr.prcopt.elmin = 15.0f64.to_radians();
    svr.prcopt.elmaskar = 20.0f64.to_radians();
    svr.prcopt.elmaskhold = 30.0f64.to_radians();
    svr.prcopt.tidecorr = 3;
    svr.prcopt.posopt[1] = 1;
    svr.prcopt.posopt[2] = 1;
    svr.prcopt.posopt[6] = 1;
    svr.prcopt.posopt[7] = 1;
    svr.prcopt.sigplan = SigPlan::default_layout();
    mrtk_io::sigplan::apply_claslib_ppprtk_obsdef(&mut svr.prcopt.sigplan);
    svr.nav = nav;
    svr.clas = Some(vec![ch]);
    svr.ppprtk_engine = Some(mrtk_ppprtk::engine::PppRtkEngine::new_dyn(3, true, true, 0));
    // consume the same auxiliary inputs rtkrcv loads into the realtime server:
    // a receiver PCV selected by antenna type and a receiver-keyed ISB table
    let pcvs = mrtk_models::antenna::read_antex(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../mrtk-models/tests/antenna_grid.atx"
    )))
    .unwrap();
    svr.rcv_pcv =
        mrtk_models::antenna::searchpcv(0, "TEST-RECEIVER", Gtime::default(), &pcvs).cloned();
    svr.isb = Some(mrtk_clas::isb::IsbTable::parse(
        "Trimble NetR9        CLAS                 J 1 P            -4.369897330
",
        "Trimble NetR9",
    ));
    svr.oloads = mrtk_clas::oload::read_blq_grid(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/clas_grid_small.blq"
        ))
        .unwrap(),
    )
    .unwrap();
    (svr, obs)
}

#[test]
fn rover_epoch_ppprtk_filter_starts_and_persists() {
    let t0 = Gtime::gpst(2068, 230437.0);
    let (mut svr, obs0) = prepared_server(t0);
    let stat_path: PathBuf = std::env::temp_dir().join(format!(
        "mrtk-rs-ppprtk-realdata-{}.stat",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&stat_path);
    assert!(svr.open_solution_stat(stat_path.to_str().unwrap(), 2));
    svr.obs[0] = obs0;
    svr.process_positioning([1, 0, 0], mrtk_stream::stream::tickget());
    svr.close_solution_stat();
    let stat_text = std::fs::read_to_string(&stat_path).unwrap();
    assert!(
        stat_text.starts_with("$POS,2068,230437.000,2,"),
        "real-data PPP-RTK epoch writes its state record at the positioning seam: {stat_text:?}"
    );
    assert!(
        stat_text.contains("\n$ION,2068,230437.000,2,")
            || stat_text.starts_with("$ION,2068,230437.000,2,"),
        "SPP/DD-propagated ssat state produces ionosphere records: {stat_text:?}"
    );
    let sat_rows = stat_text
        .lines()
        .filter(|line| line.starts_with("$SAT,2068,230437.000,"))
        .collect::<Vec<_>>();
    assert!(
        !sat_rows.is_empty(),
        "statlevel 2 emits per-satellite residual/status rows: {stat_text:?}"
    );
    assert!(
        sat_rows.iter().any(|line| {
            let fields = line.split(',').collect::<Vec<_>>();
            fields.len() > 10 && fields[10].parse::<f64>().unwrap_or(0.0) > 0.0
        }),
        "real rover SNR reaches the upstream $SAT epilogue: {sat_rows:?}"
    );
    assert!(
        sat_rows.iter().any(|line| {
            let fields = line.split(',').collect::<Vec<_>>();
            fields.len() > 8
                && (fields[7].parse::<f64>().unwrap_or(0.0).abs() > 0.0
                    || fields[8].parse::<f64>().unwrap_or(0.0).abs() > 0.0)
        }),
        "latest ddres pass writes real resp/resc residuals: {sat_rows:?}"
    );
    assert!(
        sat_rows.iter().any(|line| {
            let fields = line.split(',').collect::<Vec<_>>();
            fields.len() > 17 && fields[9] == "1" && !fields[17].is_empty()
        }),
        "zdres-recorded receiver observation code reaches valid $SAT rows: {sat_rows:?}"
    );
    let _ = std::fs::remove_file(&stat_path);
    let solved = svr.sol.stat == mrtk_ppprtk::engine::SOLQ_FLOAT;
    assert!(
        solved,
        "first correction-valid epoch enters the PPP-RTK filter"
    );
    assert_eq!(
        svr.sol.stat,
        mrtk_ppprtk::engine::SOLQ_FLOAT,
        "first epoch is a converging float solution"
    );
    assert_eq!(svr.sol.ns, 11, "valid L1 satellite count");
    assert!(
        svr.sol.rr.iter().take(3).all(|v| v.abs() > 1.0e6),
        "sol rr {:?} stat {} ns {}",
        svr.sol.rr,
        svr.sol.stat,
        svr.sol.ns
    );
    assert!(svr.clas.as_ref().unwrap()[0].current.in_use);
    let x0 = svr.ppprtk_engine.as_ref().unwrap().x[0];
    assert!(x0.abs() > 1.0e6, "filter position initialized");
    let rinex = read_rinex_obs(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../mrtk-ppprtk/tests/0627239Q.obs"
    )))
    .unwrap();
    let mut obs1 = Obs {
        n: 0,
        data: vec![Obsd::default(); MAXOBS * 2],
    };
    for o in rinex.iter().filter(|o| o.time.sec == t0.sec + 1) {
        obs1.data[obs1.n] = rinex_to_rtcm(o);
        obs1.n += 1;
    }
    assert!(obs1.n > 8, "next rover epoch");
    let _ = svr.rtkpos_ppprtk(&obs1);
    let x1 = svr.ppprtk_engine.as_ref().unwrap().x[0];
    assert!(
        (x1 - x0).abs() < 20.0,
        "kinematic filter remains continuous across the constructed +1s epoch: {x0} {x1}"
    );
}
