use mrtk_clas::dispatch::{feed_byte, ChannelState};
use mrtk_clas::gridsel::{calc_3points_weight, find_grid_surround, pickup_candidates, ClasGrid};
use mrtk_core::coord::ecef2pos;
use mrtk_core::time::Gtime;
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_io::sigplan::{obs2code, SigPlan};
use mrtk_ppprtk::meas::{MeasAssembler, MeasObs};
use std::collections::HashMap;
use std::path::Path;

fn rinex_meas(o: &mrtk_io::rinex_obs::Obs) -> MeasObs {
    let mut out = MeasObs {
        time: o.time,
        sat: o.sat,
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
        out.snr[dst] = o.snr[slot];
        out.lli[dst] = o.lli[slot];
    }
    out
}

type YProbe = HashMap<(i32, i32, usize), (f64, f64, f64, f64)>;

fn expected_yprobe() -> YProbe {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../upstream_replay/probes/yprobe_239Q.log"
    ))
    .unwrap();
    let mut out = HashMap::new();
    for line in text.lines() {
        if !line.starts_with("yprobe ") {
            continue;
        }
        let mut tow = 0;
        let mut sat = 0;
        let mut f = 0usize;
        let mut yl = 0.0;
        let mut yp = 0.0;
        let mut cpc = 0.0;
        let mut prc = 0.0;
        for tok in line.split_whitespace() {
            if let Some(v) = tok.strip_prefix("tow=") {
                tow = v.parse().unwrap_or(0);
            } else if let Some(v) = tok.strip_prefix("sat=") {
                sat = v.parse().unwrap_or(0);
            } else if let Some(v) = tok.strip_prefix("f=") {
                f = v.parse().unwrap_or(0);
            } else if let Some(v) = tok.strip_prefix("yL=") {
                yl = v.parse().unwrap_or(0.0);
            } else if let Some(v) = tok.strip_prefix("yP=") {
                yp = v.parse().unwrap_or(0.0);
            } else if let Some(v) = tok.strip_prefix("cpc=") {
                cpc = v.parse().unwrap_or(0.0);
            } else if let Some(v) = tok.strip_prefix("prc=") {
                prc = v.parse().unwrap_or(0.0);
            }
        }
        out.entry((tow, sat, f)).or_insert((yl, yp, cpc, prc));
    }
    out
}

#[test]
fn first_valid_epoch_assembles_upstream_shaped_residuals() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests");
    let obs = read_rinex_obs(Path::new(&format!("{dir}/0627239Q.obs"))).unwrap();
    let nav = read_rinex_nav(Path::new(&format!("{dir}/sept_2019239.nav"))).unwrap();
    let l6 = std::fs::read(format!("{dir}/2019239Q.l6")).unwrap();
    let grid_def = mrtk_clas::griddef::read_grid_def(
        &std::fs::read_to_string(format!("{dir}/clas_grid.def")).unwrap(),
    )
    .unwrap();
    let target = Gtime::gpst(2068, 230437.0);
    let ep: Vec<_> = obs
        .iter()
        .filter(|o| o.time.sec == target.sec)
        .map(rinex_meas)
        .collect();
    assert!(!ep.is_empty(), "target epoch observations");
    let week = target.gpst_week();
    let mut ch = ChannelState {
        grid_pos: grid_def.clone(),
        ..Default::default()
    };
    let frames = l6.len() / 250;
    let target_s = target.sec as f64 + target.frac;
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
    let rr = [-3957240.1233, 3310370.8778, 3737527.7041];
    let pos0 = ecef2pos(&rr);
    let pos_llh = [pos0[0], pos0[1]];
    let empty: Vec<Vec<i32>> = Vec::new();
    let cands0 = pickup_candidates(&grid_def.pos, &empty, 0, pos_llh);
    let net = cands0.first().map(|c| c.network).unwrap_or(0);
    assert!(net > 0, "network selected");
    let t = target.sec as f64 + target.frac;
    let corr = mrtk_clas::corr::bank_get_close_realtime(&ch.bank, t, net, true).unwrap_or_else(|| {
        let orb: Vec<_> = ch.bank.orbits.iter().filter(|e| e.in_use).map(|e| (e.time_gps_s, e.network)).collect();
        let clk: Vec<_> = ch.bank.clocks.iter().filter(|e| e.in_use).map(|e| (e.time_gps_s, e.network)).collect();
        let trp: Vec<_> = ch.bank.trop.iter().filter(|e| e.in_use).map(|e| e.time_gps_s).collect();
        panic!("correction snapshot at first valid epoch t={t} net={net} orb={orb:?} clk={clk:?} tropn={} first={:?}", trp.len(), trp.first());
    });
    let cands = pickup_candidates(&grid_def.pos, &empty, net, pos_llh);
    let sel_idx = find_grid_surround(&cands);
    assert!(sel_idx.len() >= 3, "surrounding grid");
    let sel: Vec<_> = sel_idx.iter().map(|&i| cands[i]).collect();
    let weights: Vec<f64> = if sel.len() == 3 {
        calc_3points_weight([pos_llh[0].to_degrees(), pos_llh[1].to_degrees()], &sel).to_vec()
    } else {
        let sum: f64 = sel.iter().map(|g| 1.0 / g.weight).sum();
        sel.iter().map(|g| 1.0 / (g.weight * sum)).collect()
    };
    let bilin = mrtk_clas::gridsel::bilinear_gmat_emat(
        &sel,
        pos_llh[0].to_degrees(),
        pos_llh[1].to_degrees(),
    );
    let mut grid = ClasGrid {
        network: net,
        num: sel.len(),
        ..Default::default()
    };
    for (k, g) in sel.iter().enumerate() {
        grid.index[k] = g.index;
        grid.weight[k] = weights[k];
    }
    if let Some((gmat, emat)) = bilin {
        for r in 0..4 {
            for c in 0..4 {
                grid.gmat[r][c] = gmat[r][c];
            }
        }
        grid.emat = emat;
    }
    let mut plan = SigPlan::default_layout();
    mrtk_io::sigplan::apply_claslib_ppprtk_obsdef(&mut plan);
    let pcvs = mrtk_models::antenna::read_antex(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../upstream_replay/work349/igs14_L5copy.atx"
    )))
    .unwrap_or_default();
    let rcv_pcv = pcvs
        .iter()
        .find(|p| p.atype.starts_with("TRM59800"))
        .or_else(|| pcvs.iter().find(|p| p.atype.starts_with("TRM55971")))
        .or_else(|| pcvs.iter().find(|p| p.atype.starts_with("TRM")));
    let isb = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../upstream_replay/work349/isb.tbl"
    ))
    .ok()
    .map(|text| mrtk_clas::isb::IsbTable::parse(&text, "Trimble NetR9"));
    let oloads = mrtk_clas::oload::read_blq_grid(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../upstream_replay/work349/clas_grid.blq"
        ))
        .unwrap(),
    )
    .unwrap();
    /* The upstream oracle run had no readable ERP rows. nav.erp is still an
    embedded object, so tidedisp receives a non-NULL ERP pointer and evaluates
    the pole-tide branch with zero-filled erpv. */
    let erp = mrtk_io::erp::Erp::default();
    let mut asm = MeasAssembler::default();
    let epoch = asm
        .assemble_epoch(
            &ep,
            &corr,
            &grid,
            &nav,
            &plan,
            rr,
            15.0f64.to_radians(),
            &mrtk_ppprtk::meas::TideCfg {
                mode: 3,
                oloads: Some(oloads.as_slice()),
                erp: Some(&erp),
                ..Default::default()
            },
            {
                let mut posopt = [0; 13];
                posopt[1] = 1;
                posopt[2] = 1;
                posopt[7] = 1;
                posopt
            },
            rcv_pcv,
            isb.as_ref(),
            None,
            3,
        )
        .expect("assembled epoch");
    assert_eq!(grid.network, 7);
    assert_eq!(grid.index, [16, 17, 19, 20]);
    // upstream oracle: mrtklib readblqgrid+tide_oload+Gmat/Emat interpolation
    // plus tidedisp(..., solid+pole) at this receiver/epoch. Values differ from
    // the exact upstream probe only through the printed matrix precision used
    // to seed that probe, so the gate is 3e-10 m rather than bitwise.
    let want_tide = [0.076023259992298, -0.036882984817692, -0.099711854308998];
    for (got, want) in epoch.tide_disp.iter().zip(want_tide) {
        assert!(
            (got - want).abs() < 3e-10,
            "grid OTL+solid/pole tide got={got:.15e} want={want:.15e}"
        );
    }
    assert_eq!(
        epoch.obs.len(),
        11,
        "elevation/correction-valid satellite set"
    );
    for row in &epoch.obs {
        let raw = ep.iter().find(|o| o.sat == row.sat).unwrap();
        for f in 0..3 {
            let want = if raw.l[f] != 0.0 && raw.p[f] != 0.0 {
                raw.code[f]
            } else {
                0
            };
            assert_eq!(
                row.code.get(f).copied().unwrap_or(0),
                want,
                "zdres must record the raw receiver observation code sat={} f={}",
                row.sat,
                f + 1
            );
        }
    }
    assert!(epoch.bias_obs.iter().all(|v| !v.is_empty()));
    assert_eq!(epoch.bias_obs.len(), 3, "frequency-major bias rows");

    /* yprobe_239Q.log is an upstream-instrumented oracle at this epoch. The
    absolute residual comparison is seed-position-sensitive because this test
    uses the documented static seed rather than upstream's hidden warm x; the
    correction terms are the direct oracle and are tight, while the residual
    lane is bounded only as a shape/seed regression check. */
    let exp = expected_yprobe();
    let row = epoch
        .obs
        .iter()
        .find(|o| o.sat == 86)
        .expect("E27 assembled");
    let rs = epoch.reasm.iter().find(|r| r.sat == 86).unwrap();
    for &f in &[0usize, 2] {
        let &(eyl, eyp, ecpc, eprc) = exp.get(&(230437, 86, f)).expect("oracle row");
        assert!(
            (rs.cpc[f] - ecpc).abs() < 0.025,
            "cpc f{f}: {} vs {ecpc}",
            rs.cpc[f]
        );
        assert!(
            (rs.prc[f] - eprc).abs() < 0.005,
            "prc f{f}: {} vs {eprc}",
            rs.prc[f]
        );
        assert!((row.y[f] - eyl).abs() < 0.15, "seed-sensitive yL f{f}");
        assert!((row.y[3 + f] - eyp).abs() < 0.15, "seed-sensitive yP f{f}");
    }
}
