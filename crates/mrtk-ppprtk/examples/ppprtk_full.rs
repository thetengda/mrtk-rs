//! full end-to-end positioning: rover obs + nav + L6 corrections through the
//! PPP-RTK engine, per-epoch positions written to stdout for comparison with
//! the upstream golden references (tests/data/claslib/960627.*.pos upstream).
//!
//! lane: broadcast orbits + CLAS atmospheric/bias corrections, single-channel,
//! GPS-first. tracked simplifications in ledger.md.

use mrtk_clas::corrmeas::{corrmeas_assemble, GridCtx, SsrSatState};
use mrtk_clas::dispatch::{feed_byte, ChannelState};
use mrtk_clas::gridsel::{calc_3points_weight, find_grid_surround, pickup_candidates, GridInfo};
use mrtk_clas::interp::StecSeries;
use mrtk_clas::zdres::{assemble_corrections, model_rows};
use mrtk_core::coord::{ecef2pos, geodist, satazel};
use mrtk_core::time::Gtime;
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_io::sigplan::{freq_idx2freq_num, sat_lambda, SigPlan};
use mrtk_nav::satpos::NavSys;
use mrtk_ppprtk::ddres::{DdresObs, DdresOpt};
use mrtk_ppprtk::engine::{ppp_rtk_epoch, EpochInput, PppRtkEngine, SOLQ_FIX, SOLQ_FLOAT};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

const CLIGHT: f64 = 299_792_458.0;

// fidelity: the downstream chain (sigplan frequency lookups, ddres system
// tests, antenna indexing) uses the SYS_* bitmask constants (GPS=0x01,
// GLO=0x04, GAL=0x08, QZS=0x10) — NOT sequential numbering. the earlier
// sequential mapping made Galileo look up GLONASS frequencies and QZS hit
// Galileo rows (silently correct only because L1/L2/L5 coincide)
fn navsys_code(sys: NavSys) -> i32 {
    match sys {
        NavSys::Gps => 0x01,
        NavSys::Glo => 0x04,
        NavSys::Gal => 0x08,
        NavSys::Qzs => 0x10,
        NavSys::Cmp => 0x20,
        NavSys::Sbs => 0x40,
        _ => 0,
    }
}

/// per-satellite geometric inputs captured at assembly time — the SND-pass
/// reassembly recomputes range/los/azel with the updated receiver position and
/// rebuilds residuals without re-running the correction chain (corrections are
/// position-independent for a static receiver up to second-order azel effects)
struct ReasmSat {
    sat: i32,
    sys: i32,
    rs: [f64; 6],
    dts: f64,
    prc: [f64; 3],
    cpc: [f64; 3],
    cp_pr: [(f64, f64); 3],
    lam: Vec<f64>,
}

static T0_ANCHOR: std::sync::OnceLock<Mutex<f64>> = std::sync::OnceLock::new();
static ISBTBL: std::sync::OnceLock<Option<mrtk_clas::isb::IsbTable>> = std::sync::OnceLock::new();

fn isb_table() -> &'static Option<mrtk_clas::isb::IsbTable> {
    ISBTBL.get_or_init(|| {
        let path = std::env::var("ISB_FILE").unwrap_or_else(|_| {
            format!(
                "{}/isb.tbl",
                std::env::var("DATA_DIR").unwrap_or_else(|_| "/tmp".into())
            )
        });
        let r = std::fs::read_to_string(&path)
            .ok()
            .map(|text| mrtk_clas::isb::IsbTable::parse(&text, "Trimble NetR9"));
        if let Some(t) = &r {
            eprintln!("isb: loaded {} entries", t.entries.len());
        } else {
            eprintln!("isb: no table at {}", path);
        }
        r
    })
}
static EPHTBL: std::sync::OnceLock<std::collections::HashMap<i32, f64>> =
    std::sync::OnceLock::new();

/// prescan the binex stream: per-satellite ephemeris-record arrival time,
/// keyed in the same continuous scale as the obs lane. fidelity: upstream
/// realtime replay semantics — a satellite is usable only after its ephemeris
/// record has been fed through the stream pump.
fn prescan_eph_arrivals(raw: &[u8]) -> std::collections::HashMap<i32, f64> {
    let mut tbl = std::collections::HashMap::new();
    let mut cur_t = 0.0f64;
    let mut i = 0usize;
    while i + 16 < raw.len() {
        if (raw[i] == 0xC2 || raw[i] == 0xE2) && (raw[i + 1] == 0x01 || raw[i + 1] == 0x7f) {
            let (lenh, rlen) = mrtk_rcv::binex::getbnxi_pub(&raw[i + 2..]);
            let end = i + 2 + lenh + rlen as usize;
            if end < raw.len() {
                let body = &raw[i + 2 + lenh..end];
                if body.len() >= 7 {
                    if raw[i + 1] == 0x7f && body[0] == 0x05 {
                        let minute =
                            u32::from_be_bytes([body[1], body[2], body[3], body[4]]) as f64;
                        let msec = u16::from_be_bytes([body[5], body[6]]) as f64;
                        cur_t = minute * 60.0 + msec / 1000.0;
                    } else if raw[i + 1] == 0x01 {
                        let sub = body[0];
                        // fidelity: binex subrecord system assignment + prn
                        // base — 01-04 is LEGACY Galileo (not QZSS!); 01-06
                        // QZSS uses the raw byte (193+=QZS1..) without +1
                        let (sys, prn) = match sub {
                            0x01 => (Some(NavSys::Gps), body[1] as i32 + 1),
                            0x02 => (Some(NavSys::Glo), body[1] as i32 + 1),
                            0x04 | 0x14 => (Some(NavSys::Gal), body[1] as i32 + 1),
                            0x06 => (Some(NavSys::Qzs), body[1] as i32),
                            _ => (None, 0),
                        };
                        if let Some(sys) = sys {
                            let sat = mrtk_io::sig::satno(sys, prn);
                            if sat > 0 && cur_t > 0.0 {
                                // availability keyed to the NEXT obs epoch after
                                // the record — the pump has fed it by then
                                tbl.entry(sat).or_insert(cur_t + 1.0);
                            }
                        }
                    }
                }
                i = end + 1;
                continue;
            }
        }
        i += 1;
    }
    tbl
}
fn main() {
    let dir = std::env::var("DATA_DIR")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests").to_string());
    let obs_name = std::env::var("OBS_FILE").unwrap_or_else(|_| "0627239Q.obs".to_string());
    // BNX_FILE: binex direct input (fidelity stage-1 — native stream semantics,
    // bypasses convbin conversion loss). slot0=L1/E1 slot1=L5/E5a-or-L2 per the
    // CLAS dual-frequency lane; frequencies from the sigplan default layout.
    let obs: Vec<mrtk_io::rinex_obs::Obs> = if let Ok(bnx_name) = std::env::var("BNX_FILE") {
        let raw = std::fs::read(format!("{dir}/{bnx_name}")).unwrap();
        let mut out = Vec::new();
        let mut i = 0usize;
        while i + 16 < raw.len() {
            if (raw[i] == 0xC2 || raw[i] == 0xE2) && raw[i + 1] == 0x7f {
                let (lenh, rlen) = mrtk_rcv::binex::getbnxi_pub(&raw[i + 2..]);
                let end = i + 2 + lenh + rlen as usize;
                if end < raw.len() {
                    if let Some(ep) = mrtk_rcv::binex::parse_bnx_obs_record(&raw[i + 2 + lenh..end])
                    {
                        // continuous-scale keying identical to the RINEX lane —
                        // cross-correlation verdict: zero leap adjustment (the
                        // Gtime scale is continuous unix-anchored throughout)
                        let sec = (315964800.0 + ep.time_gps_s) as i64;
                        for so in &ep.sats {
                            let sys = match so.sys {
                                0 => NavSys::Gps,
                                1 => NavSys::Glo,
                                3 => NavSys::Gal,
                                5 => NavSys::Qzs,
                                _ => continue,
                            };
                            let sat = mrtk_io::sig::satno(sys, so.prn as i32);
                            if sat == 0 {
                                continue;
                            }
                            let slots = mrtk_rcv::binex::resolve_slots(so);
                            if slots[0].is_none() {
                                continue;
                            }
                            let mut o = mrtk_io::rinex_obs::Obs {
                                time: mrtk_core::time::Gtime { sec, frac: 0.0 },
                                ..Default::default()
                            };
                            o.sat = sat;
                            for (f, sl) in slots.iter().enumerate() {
                                if let Some(c) = sl {
                                    let freq = match (sys, f) {
                                        (NavSys::Gps, 0) => 1575.42e6,
                                        (NavSys::Gps, _) => {
                                            if mrtk_rcv::binex::band_of(so.sys, c.code_idx) == 5 {
                                                1176.45e6
                                            } else {
                                                1227.60e6
                                            }
                                        }
                                        (NavSys::Gal, 0) => 1575.42e6,
                                        (NavSys::Gal, _) => 1176.45e6,
                                        (NavSys::Qzs, 0) => 1575.42e6,
                                        (NavSys::Qzs, _) => {
                                            if mrtk_rcv::binex::band_of(so.sys, c.code_idx) == 5 {
                                                1176.45e6
                                            } else {
                                                1227.60e6
                                            }
                                        }
                                        (NavSys::Glo, 0) => 1602.0e6,
                                        _ => 1246.0e6,
                                    };
                                    let lam = 299792458.0 / freq;
                                    o.p[f] = c.range;
                                    o.l[f] = c.phase / lam; // meters → cycles
                                    o.d[f] = c.doppler as f32 as f64;
                                    o.snr[f] = c.cnr;
                                    o.lli[f] = c.slip;
                                    // binex code index → packed rinex two-char
                                    // code (upstream codes_* tables — harness
                                    // bias/smode matching consumes these)
                                    let cc: &[u8; 2] = match (sys, c.code_idx) {
                                        (NavSys::Gps, 0) | (NavSys::Gps, 1) => b"1C",
                                        (NavSys::Gps, 2) => b"1P",
                                        (NavSys::Gps, 3) => b"1W",
                                        (NavSys::Gps, 9) => b"1X",
                                        (NavSys::Gps, 10)
                                        | (NavSys::Gps, 16)
                                        | (NavSys::Gps, 17) => b"2W",
                                        (NavSys::Gps, 15) => b"2X",
                                        (NavSys::Gps, 12) => b"2P",
                                        (NavSys::Gps, 23) | (NavSys::Gps, 25) => b"5X",
                                        (NavSys::Gal, 0) | (NavSys::Gal, 3) => b"1C",
                                        (NavSys::Gal, 1) => b"1A",
                                        (NavSys::Gal, 2) => b"1B",
                                        (NavSys::Gal, 4) => b"1X",
                                        (NavSys::Gal, 6) | (NavSys::Gal, 9) => b"5X",
                                        (NavSys::Gal, 7) => b"5I",
                                        (NavSys::Gal, 8) => b"5Q",
                                        (NavSys::Gal, 10) | (NavSys::Gal, 13) => b"7X",
                                        (NavSys::Qzs, 0) | (NavSys::Qzs, 1) => b"1C",
                                        (NavSys::Qzs, 2) => b"1S",
                                        (NavSys::Qzs, 3) => b"1L",
                                        (NavSys::Qzs, 4) => b"1X",
                                        (NavSys::Qzs, 7) | (NavSys::Qzs, 10) => b"2X",
                                        (NavSys::Qzs, 8) => b"2S",
                                        (NavSys::Qzs, 9) => b"2L",
                                        (NavSys::Qzs, 13) | (NavSys::Qzs, 16) => b"5X",
                                        (NavSys::Qzs, 14) => b"5I",
                                        (NavSys::Qzs, 15) => b"5Q",
                                        _ => b"  ",
                                    };
                                    o.code[f] = ((cc[0] as u16) << 8) | cc[1] as u16;
                                }
                            }
                            out.push(o);
                        }
                    }
                    i = end + 1;
                    continue;
                }
            }
            i += 1;
        }
        if std::env::var("EPHTIME").is_ok() {
            let tbl = prescan_eph_arrivals(&raw);
            // rebase availability times to the obs-lane key scale
            let rebased: std::collections::HashMap<i32, f64> =
                tbl.into_iter().map(|(k, v)| (k, 315964800.0 + v)).collect();
            eprintln!("ephtime: {} sats gated", rebased.len());
            if std::env::var("EPHDUMP").is_ok() {
                let mut v: Vec<(i32, f64)> = rebased.iter().map(|(k, v)| (*k, *v)).collect();
                v.sort_by_key(|(k, _)| *k);
                for (sat, avail) in v {
                    eprintln!("ephavail sat{} t{:.0}", sat, avail);
                }
            }
            let _ = EPHTBL.set(rebased);
        }
        out.sort_by_key(|o| (o.time.sec, o.sat));
        out
    } else {
        let mut robs = read_rinex_obs(Path::new(&format!("{dir}/{obs_name}"))).unwrap();
        // fidelity: semantic slot remap — the rinex loader assigns slots by the
        // default sigplan layout (QZSS L2 at index 2, per obsdef_qzs), but the
        // engine lane expects pair-semantic positions (0=L1-class, 1=L2-class,
        // 2=L5-class) exactly as the binex resolve_slots lane produces. without
        // this remap QZSS L2 observations carried L5 wavelengths and every
        // phase row was poisoned (f9p SOLQ_NONE root cause, 12-27)
        for o in robs.iter_mut() {
            let mut nl = [0.0f64; mrtk_io::rinex_obs::NOBSSLOT];
            let mut np = [0.0f64; mrtk_io::rinex_obs::NOBSSLOT];
            let mut nd = [0.0f64; mrtk_io::rinex_obs::NOBSSLOT];
            let mut nsnr = [0.0f64; mrtk_io::rinex_obs::NOBSSLOT];
            let mut nlli = [0u8; mrtk_io::rinex_obs::NOBSSLOT];
            let mut ncode = [0u16; mrtk_io::rinex_obs::NOBSSLOT];
            for slot in 0..mrtk_io::rinex_obs::NOBSSLOT {
                let packed = o.code[slot];
                if packed == 0 {
                    continue;
                }
                let two = [(packed >> 8) as u8 as char, (packed & 0xFF) as u8 as char];
                let label: String = two.iter().collect();
                let c = mrtk_io::sigplan::obs2code(label.trim());
                if c == 0 {
                    continue;
                }
                let band = mrtk_io::sigplan::code2freq_num(c);
                // fidelity: band5(E5a/L5)->slot2 ONLY — upstream has no CLAS
                // usage for E5b/E5ab (bands 7/8 dropped, matching the binex
                // resolve_slots lane). the earlier `5|7` merge let E5b
                // overwrite E5a in 2025 data (both present) — Galileo L5
                // corrections never matched the 7X code and the whole E5a
                // frequency died invalid (12-23 l1cl5 root cause)
                let dst = match band {
                    1 => 0usize,
                    2 => 1,
                    5 => 2,
                    _ => continue,
                };
                nl[dst] = o.l[slot];
                np[dst] = o.p[slot];
                nd[dst] = o.d[slot];
                nsnr[dst] = o.snr[slot];
                nlli[dst] = o.lli[slot];
                ncode[dst] = o.code[slot];
            }
            o.l = nl;
            o.p = np;
            o.d = nd;
            o.snr = nsnr;
            o.lli = nlli;
            o.code = ncode;
        }
        robs
    };
    let nav_name = std::env::var("NAV_FILE").unwrap_or_else(|_| "sept_2019239.nav".to_string());
    let nav = read_rinex_nav(Path::new(&format!("{dir}/{nav_name}"))).unwrap();
    let l6_name = std::env::var("L6_FILE").unwrap_or_else(|_| "2019239Q.l6".to_string());
    let l6 = std::fs::read(format!("{dir}/{l6_name}")).unwrap();
    let grid_text = std::fs::read_to_string(format!("{dir}/clas_grid.def")).unwrap();
    let grid_def = mrtk_clas::griddef::read_grid_def(&grid_text).unwrap();
    // receiver antenna pcv — upstream conf receiver_type="Trimble NetR9" whose
    // antenna is the TRM55971 family; antr corrects the elevation-dependent
    // phase center variation that otherwise maps into the vertical position
    // path fallback chain: the harness runs from varying cwds — the data cache
    // copy is the stable resolution (missing file previously degraded to an
    // empty pcv list with only a stderr warning — silent loss of the entire
    // receiver-antenna correction lane, 12-27)
    let antx_path = std::env::var("ATX_PATH").unwrap_or_else(|_| {
        for cand in [
            "upstream_replay/igs14_L5copy.atx".to_string(),
            format!("{}/igs14_L5copy.atx", std::env::var("DATA_DIR").unwrap_or_default()),
            "/home/ubuntu/repos/mrtk-rs/upstream_replay/igs14_L5copy.atx".to_string(),
        ] {
            if std::path::Path::new(&cand).exists() {
                return cand;
            }
        }
        "upstream_replay/igs14_L5copy.atx".to_string()
    });
    let pcvs =
        mrtk_models::antenna::read_antex(std::path::Path::new(&antx_path)).unwrap_or_default();
    // fidelity: upstream tidal_correction solid+otl-clasgrid+pole — the OTL
    // grid amplitudes load once; displacement interpolated per epoch and added
    // to the receiver position before all geometric computation
    let blq = std::env::var("OTL_PATH")
        .map(std::path::PathBuf::from)
        .ok()
        .or_else(|| {
            [
                std::path::PathBuf::from("upstream_replay/clas_grid.blq"),
                std::path::PathBuf::from(format!(
                    "{}/clas_grid.blq",
                    std::env::var("DATA_DIR").unwrap_or_default()
                )),
                std::path::PathBuf::from("/home/ubuntu/repos/mrtk-rs/upstream_replay/clas_grid.blq"),
            ]
            .into_iter()
            .find(|cand| cand.exists())
        })
        .and_then(|p| mrtk_models::tides::read_blq(&p));
    // fidelity: conf157 [antenna.rover] type="TRM59800.80 NONE" — the NetR9's
    // actual antenna. (12-24 root cause: TRM55971 lookup corrected with the
    // wrong antenna entirely — wrong PCV magnitudes and frequency splits,
    // dataset-dependent compensation errors in the evidence matrix)
    let rcv_pcv = pcvs
        .iter()
        .find(|p| p.atype.starts_with("TRM59800"))
        .or_else(|| pcvs.iter().find(|p| p.atype.starts_with("TRM55971")))
        .or_else(|| pcvs.iter().find(|p| p.atype.starts_with("TRM")));
    if rcv_pcv.is_none() {
        eprintln!("warn: no receiver pcv found — antr correction disabled");
    }
    // fidelity: upstream CLAS mode builds the semantic claslib layout
    // (apply_claslib_ppprtk_obsdef) — L5/E5a fixed in slot 2, GAL slot1 empty,
    // QZSS L1/L2/L5. The default physical-band layout misplaces QZSS L2.
    let mut plan = SigPlan::default_layout();
    mrtk_io::sigplan::apply_claslib_ppprtk_obsdef(&mut plan);

    // variant gate SNRMIN: upstream testsnr per-frequency masking (snrmask_45
    // variant — flat 45 dB-Hz on every band). fidelity: the multi-frequency
    // zdres loop masks the single frequency measurement (continue), not the
    // satellite — implemented as load-time slot zeroing, exact for flat masks;
    // elevation-dependent masks would need per-epoch azel (deviation on record,
    // the snrmask_45 test case is flat). snr=0 (unknown) is never masked (#477)
    let mut obs = obs;
    if let Ok(v) = std::env::var("SNRMIN") {
        if let Ok(thr) = v.parse::<f64>() {
            let mut nzero = 0usize;
            for o in obs.iter_mut() {
                for f in 0..o.snr.len().min(3) {
                    let s = o.snr[f];
                    if s > 0.0 && s < thr {
                        if o.p[f] != 0.0 || o.l[f] != 0.0 {
                            nzero += 1;
                        }
                        o.p[f] = 0.0;
                        o.l[f] = 0.0;
                        o.d[f] = 0.0;
                        o.snr[f] = 0.0;
                    }
                }
            }
            eprintln!("snrmask: {} slots zeroed at {:.0} dBHz", nzero, thr);
        }
    }

    let mut epochs: BTreeMap<i64, Vec<_>> = BTreeMap::new();
    for o in &obs {
            if std::env::var("NO_SAT").map(|v| v.parse::<i32>().unwrap_or(0) == o.sat).unwrap_or(false) { continue; }
        if o.p[0] == 0.0 {
            continue;
        }
        epochs.entry(o.time.sec).or_default().push(o);
    }
    eprintln!(
        "loader: obs={} epochs={} first={:?}",
        obs.len(),
        epochs.len(),
        epochs.keys().next()
    );
    // lane comparison probe: sat4 series across first epochs
    for (&sc, ep) in epochs.iter().take(30) {
        if let Some(o) = ep.iter().find(|o| o.sat == 4) {
            eprintln!("laneprobe t={} sat4 P0={:.3} L0={:.3}", sc, o.p[0], o.l[0]);
        }
    }

    let mut compst = mrtk_clas::compdisp::CompState::default();
    let mut ch = ChannelState {
        grid_pos: mrtk_clas::griddef::read_grid_def(&grid_text).unwrap(),
        ..Default::default()
    };
    let frames = l6.len() / 250;
    let mut frame_idx = 0usize;

    // experiment gate: seed at the converged (wrong) fixed point to test basin
    // self-consistency — if residuals are small and position stable there, the
    // measurement model is self-consistent at a wrong position (model defect);
    let rr0 = if let Ok(v) = std::env::var("RR0") {
        let a: Vec<f64> = v.split(',').filter_map(|w| w.trim().parse().ok()).collect();
        if a.len() == 3 {
            [a[0], a[1], a[2]]
        } else {
            [-3957240.1233, 3310370.8778, 3737527.7041]
        }
    } else if std::env::var("BNX_FILE").is_err() {
        // fidelity: the initial receiver position must come from the dataset —
        // the Tsukuba hardcode is 55km off the F9P site, and with the wrong
        // a-priori the correction grid binds the wrong network and every
        // innovation is rejected (SOLQ_NONE every epoch, 12-27). parse the
        // RINEX APPROX POSITION XYZ header of the obs input
        let mut pos = [-3957240.1233, 3310370.8778, 3737527.7041];
        if let Ok(text) = std::fs::read_to_string(format!("{dir}/{obs_name}")) {
            for line in text.lines().take(60) {
                if line.contains("APPROX POSITION XYZ") {
                    let mut it = line.split_whitespace().filter_map(|w| w.parse::<f64>().ok());
                    if let (Some(x), Some(y), Some(z)) = (it.next(), it.next(), it.next()) {
                        pos = [x, y, z];
                    }
                    break;
                }
            }
        }
        pos
    } else {
        [-3957240.1233, 3310370.8778, 3737527.7041]
    };
    let pos0 = ecef2pos(&rr0);

    let iono_flag = std::env::var("NO_IONO_EST").is_err();
    // fidelity: upstream claslib lane is kinematic (dynamics=true) — 9-state
    // position block with velocity/acceleration propagation + accel process noise
    // fidelity: upstream conf157 troposphere="off" (tropopt=0) — NO residual
    // trop state estimation; the tropospheric delay arrives fully corrected
    // through the CLAS grid OSR. TROP_EST=1 re-enables the legacy estimate.
    let trop_est = if std::env::var("TROP_EST").is_ok() { 1 } else { 0 };
    let mut eng = PppRtkEngine::new_dyn(3, false, iono_flag, trop_est);
    let mut phw_map: std::collections::HashMap<i32, f64> = std::collections::HashMap::new();
    // fidelity: upstream claslib rtkrcv.toml [kalman_filter] — iono init std
    // 0.01m (STEC-pinned), process noise 0.001 with max 0.05, iono_time_const
    // in udpos coupling; trop init 0.005; measurement phase 0.01+0.005/sin-el
    let udion_params = mrtk_ppprtk::udstate::UdionParams {
        std1: 0.01,
        prn1: 1e-3,
        prnionomax: 0.05,
        maxout: 1, // fidelity: upstream out_count=1
        adaptive: true,
    };
    let udbias_params = mrtk_ppprtk::udstate::UdbiasParams {
        maxout: 5,
        minlock: 5, // fidelity: upstream lock_count=5
        prn0: 1e-3, // fidelity: upstream conf process_noise bias=0.001
        std0: std::env::var("STD0")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(100.0),
        modear_inst: false,
        ionoopt_iflc: false,
    };
    let ddopt = DdresOpt {
        // variant gate NF: single-frequency sf mode (upstream signals list
        // trimmed to L1-only — claslib_ppp_rtk_sf). nf drives the engine's
        // frequency loops end-to-end; slot-1/2 lanes empty out upstream of it
        nf: std::env::var("NF").ok().and_then(|v| v.parse().ok()).unwrap_or(3),
        iono_est: iono_flag,
        trop_est: false, // fidelity: upstream tropopt=off — zero trop states
        trop_estg: false,
        glomodear: 0,
        qzsmodear: if std::env::var("NO_QZSAR").is_ok() {
            0
        } else {
            1
        },
        lam_carr0: CLIGHT / 1.57542e9,
        elmaskar: 20.0f64.to_radians(),
    };
    // fidelity: upstream varerr — a=fact*err[1] b=fact*err[2] with err phase
    // 0.01/0.005 elev-dependent, code/phase ratio 50 (eratio L1), plus the
    // iono/trop state-error terms c²/d² when estimating (stats_erriono/errtrop)
    let varerr = |sys: i32, el: f64, ty: i32, fidx: i32| -> f64 {
        let sinel = el.sin().max(0.1);
        let fact = if ty == 1 { 50.0 } else { 1.0 };
        let a = fact * 0.01;
        let b = fact * 0.005;
        let mut v = a * a + b * b / (sinel * sinel);
        // fidelity: upstream L2 downweighting — f>0 carrying the L2 band
        // (freq_num 2) scales phase variance by (2.55/1.55)²; the E5a/L5 lane
        // is NOT scaled. sys here is the SYS bitmask code
        if ty == 0 && fidx > 0 {
            let fnum = freq_idx2freq_num(sys as u32, fidx as usize, Some(&plan));
            if fnum == 2 {
                v *= (2.55f64 / 1.55).powi(2);
            }
        }
        // fidelity: upstream state-error terms c²/d² — stats_erriono/
        // stats_errtrop are NOT set by the clas conf and default to zero in
        // mrtklib (no explicit initialization) — the term is upstream-zero
        // for this configuration
        v
    };

    let mut out = String::new();
    let mut statout = String::new();
    let mut last_valid = [rr0[0], rr0[1], rr0[2]];
    let mut n_epochs = 0usize;
    let mut float_count = 0usize;
    let mut n_resets = 0usize;
    let mut succ_map: std::collections::BTreeMap<i32, usize> = std::collections::BTreeMap::new();
    let mut fail_map: std::collections::BTreeMap<(i32, &'static str), usize> =
        std::collections::BTreeMap::new();
    let mut drop_corr = 0usize;
    let mut drop_grid = 0usize;
    let mut drop_series = 0usize;
    let mut drop_biasage = 0usize;
    let mut drop_iono = 0usize;
    let mut drop_consistent = 0usize;
    let mut drop_nsat = 0usize;
    let mut n_fixed = 0usize;
    let mut n_float = 0usize;
    let _tropmapf_base = vec![0.3f64; 64];

    // gps week derived from the first observation epoch — the stream
    // timebase must match the dataset (hardcoding broke cross-year datasets)
    let week = ((epochs.iter().next().map(|(s, _)| *s).unwrap_or(0) as f64 - 315964800.0)
        / 604800.0)
        .floor() as i32;
    let maxep: usize = std::env::var("MAXEP")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);
    let t0_run = std::time::Instant::now();
    let mut x0_spp = [0.0f64; 10];
    x0_spp[0] = rr0[0];
    x0_spp[1] = rr0[1];
    x0_spp[2] = rr0[2];
    let spp_opt = mrtk_spp::SppOptions::default();
    let ion_gps = nav.ion_gps;
    for (idx, (&sec, epobs)) in epochs.iter().enumerate() {
        if std::env::var("TIMEPROBE").is_ok() && idx % 100 == 0 && idx > 0 {
            eprintln!(
                "timeprobe idx={} elapsed={:.1}s nx={}",
                idx,
                t0_run.elapsed().as_secs_f64(),
                eng.layout.nx()
            );
        }
        if idx >= maxep {
            break;
        }
        if idx == 3 && std::env::var("TROPIME_DEBUG").is_ok() {
            for (si, e) in ch.bank.trop.iter().enumerate() {
                if e.in_use {
                    println!(
                        "tropslot{} time={:.0} mod30={:.1} gridnum0={}",
                        si,
                        e.time_gps_s,
                        e.time_gps_s % 30.0,
                        e.gridnum[0]
                    );
                }
            }
            println!("obssec={:.0} mod30={:.1}", sec, (sec as f64) % 30.0);
        }
        // epoch cap — env-overridable: 239Q/157U/022Q are 1h sessions (3600)
        // while 349AB/st12 is a 2h capture whose correction-valid window is
        // the second hour (upstream tests window it explicitly)
        let idxcap: usize = std::env::var("IDXCAP")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3599);
        if idx > idxcap {
            break;
        }
        // experiment gate STRICTFEED: wall-clock-strict stream replay — at obs
        // epoch n consume exactly frames 0..=n+2 (tag ground truth: l6 recording
        // started 2s before bnx — upstream consumes the same schedule). Default
        // remains the catch-up loop (lookahead ledger 12-26) until the fallback
        // path lands.
        // experiment gate FEEDALL: post-mode emulation — decode the entire l6
        // stream before processing any epoch (upstream post reads the file into
        // assembled channel sequences, so correction availability keys on content
        // time alone: no wall-clock pacing, no decode-completion spread). the
        // catch-up/strict realtime artifacts all vanish in this frame
        if std::env::var("FEEDALL").is_ok() {
            while frame_idx < frames {
                for &b in &l6[frame_idx * 250..(frame_idx + 1) * 250] {
                    feed_byte(&mut ch, b, week);
                }
                frame_idx += 1;
            }
        } else if std::env::var("STRICTFEED").is_ok() {
            // frame budget keys on the outer epoch index not n_epochs — correction-less epochs must still advance the stream or the feed deadlocks
            let target = (idx + 3).min(frames); // frames 0..=n+2 inclusive
            while frame_idx < target {
                for &b in &l6[frame_idx * 250..(frame_idx + 1) * 250] {
                    feed_byte(&mut ch, b, week);
                }
                frame_idx += 1;
            }
        } else {
            // experiment gate FEED_DELAY: offset the stream pacing by N seconds
            // of obs time — required when the l6 recording window starts later
            // than the obs window (st12: obs is a 2h capture from 00:00 but the
            // 1h l6 stream covers 01:00-02:00; index-aligned feeding otherwise
            // consumes the whole stream during the correction-less first hour
            // and every bank entry is uselessly future-dated or overwritten)
            let feed_delay: f64 = std::env::var("FEED_DELAY")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            let feed_open = (sec as f64) >= *epochs.keys().next().unwrap_or(&0) as f64 + feed_delay;
            while feed_open && frame_idx < frames {
            let newest = ch
                .bank
                .clocks
                .iter()
                .filter(|e| e.in_use)
                .map(|e| e.time_gps_s)
                .fold(0.0f64, f64::max);
            if newest >= sec as f64 {
                break;
            }
            for &b in &l6[frame_idx * 250..(frame_idx + 1) * 250] {
                feed_byte(&mut ch, b, week);
            }
            frame_idx += 1;
            if std::env::var("MASK_DEBUG").is_ok() && frame_idx % 400 == 300 {
                let sats = mrtk_clas::dispatch::mask_satlist(&ch.mask);
                eprintln!(
                    "mask sats: {:?}",
                    sats.iter().map(|s| s.0).collect::<Vec<i32>>()
                );
            }
            if std::env::var("N7TROP_DEBUG").is_ok() && frame_idx.is_multiple_of(300) {
                let n7: Vec<f64> = ch
                    .bank
                    .trop
                    .iter()
                    .filter(|e| e.in_use && e.gridnum[7] > 0)
                    .map(|e| e.time_gps_s)
                    .collect();
                let all: Vec<f64> = ch
                    .bank
                    .trop
                    .iter()
                    .filter(|e| e.in_use)
                    .map(|e| e.time_gps_s)
                    .collect();
                eprintln!(
                    "n7trop f{} n7count={} allcount={} allfirst={:.0}",
                    frame_idx,
                    n7.len(),
                    all.len(),
                    all.iter().copied().fold(f64::MAX, f64::min).min(0.0)
                );
            }
            if std::env::var("IOD_DEBUG").is_ok() && frame_idx.is_multiple_of(200) {
                eprintln!("iod frame{} ch.iod={}", frame_idx, ch.iod);
            }
            if std::env::var("DISP_STATS").is_ok() && frame_idx.is_multiple_of(400) {
                eprintln!(
                    "disp f{} att8={}/{} att9={}/{} att6={}/{} att2={}/{} att3={}/{}",
                    frame_idx,
                    ch.nmsg[8],
                    ch.attempts[8],
                    ch.nmsg[9],
                    ch.attempts[9],
                    ch.nmsg[6],
                    ch.attempts[6],
                    ch.nmsg[2],
                    ch.attempts[2],
                    ch.nmsg[3],
                    ch.attempts[3]
                );
            }
            if std::env::var("NMSG_DEBUG").is_ok() && frame_idx.is_multiple_of(400) {
                eprintln!(
                    "nmsg frame{} st8={} st9={} st12={} tropbank={} tmin_trop={:.0}",
                    frame_idx,
                    ch.nmsg[8],
                    ch.nmsg[9],
                    ch.nmsg[12],
                    ch.bank.trop.iter().filter(|e| e.in_use).count(),
                    ch.bank
                        .trop
                        .iter()
                        .filter(|e| e.in_use)
                        .map(|e| e.time_gps_s)
                        .fold(f64::MAX, f64::min)
                        .min(0.0)
                );
            }
            }
        }
        // fidelity: rinex epochs carry sub-second sampling offsets (f9p .043s)
        // in Gtime.frac — the computation epoch MUST include the fraction:
        // integer-truncated epochs place every satellite ~4-34m off through the
        // range-rate projection (frequency-independent satellite-dependent
        // systematic — the f9p 19m constant-offset fingerprint, 12-27). all obs
        // in an epoch share the same timestamp; the binex lane's msec field
        // carries the fraction identically.
        let t = sec as f64 + epobs.first().map(|o| o.time.frac).unwrap_or(0.0);
        let tf = ch
            .bank
            .trop
            .iter()
            .filter(|e| e.in_use)
            .map(|e| e.time_gps_s)
            .fold(0.0f64, f64::max);
        // fidelity: clas_get_grid_index order — grid selection by receiver
        // position FIRST determines the serving network, then corrections are
        // retrieved for that network specifically
        // fidelity: the geometric model anchors at the CURRENT filter position
        // estimate (upstream uses rtk->x propagated states and re-linearizes in
        // the refinement iterations) — anchoring at the static approximate
        // position freezes a metre-level position-shaped error into every
        // residual and the estimate can never converge to truth
        let rr_cur: [f64; 3] = if eng.x[0].abs() > 1e-9 {
            [eng.x[0], eng.x[1], eng.x[2]]
        } else {
            rr0
        };
        // fidelity: mrtk_clas_osr.c zdres — earth tides correction: the
        // receiver position used for the geometric model is displaced by the
        // solid earth + pole tide (upstream bitmask 5; erpv zero → IERS mean pole)
        // before any elevation/range computation — missing this leaves cm-level
        // per-satellite line-of-sight errors in every residual
        // fidelity: upstream DOES displace the receiver — tidedisp trace lines
        // with dr values present in the upstream trace and matching ours to
        // 0.1mm (verified 2025-06-06 20:00/20:52 epochs). the NO_TIDE ablation
        // improvement on 157U was coincidental compensation — it regressed 239Q
        // badly (median 0.149→0.260). NO_TIDE remains as a diagnostic gate.
        let rr_geo: [f64; 3] = if std::env::var("NO_TIDE").is_ok() {
            rr_cur
        } else {
            let gt = mrtk_core::time::Gtime {
                sec: t.floor() as i64,
                frac: t.fract(),
            };
            let tutc = gt.gpst2utc();
            let erpv = [0.0f64; 3];
            let mut disp = mrtk_models::tides::tidedisp_solid(tutc, &rr_cur, 5, &erpv);
            // fidelity: otl-clasgrid — inverse-distance weighted average over
            // the nearest 4 grid entries (upstream weighted-average fallback
            // path), ENU displacement rotated to ECEF
            if std::env::var("NO_OTL").is_err() {
                if let Some(blq) = &blq {
                    let pos_llh0 = ecef2pos(&rr_cur);
                    let mut nearest: Vec<(f64, usize)> = blq
                        .entries
                        .iter()
                        .enumerate()
                        .map(|(k, e)| {
                            let dlat = (e.lat - pos_llh0[0].to_degrees()).to_radians();
                            let dlon =
                                (e.lon - pos_llh0[1].to_degrees()).to_radians() * pos_llh0[0].cos();
                            (dlat * dlat + dlon * dlon, k)
                        })
                        .collect();
                    nearest.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                    let mut denu = [0.0f64; 3];
                    let mut wsum = 0.0;
                    for (d2, k) in nearest.iter().take(4) {
                        let w = 1.0 / d2.max(1e-12).sqrt().max(1e-6);
                        let dg = mrtk_models::tides::tide_oload(tutc, &blq.entries[*k].odisp);
                        for c in 0..3 {
                            denu[c] += dg[c] * w;
                        }
                        wsum += w;
                    }
                    if wsum > 0.0 {
                        for v in denu.iter_mut() {
                            *v /= wsum;
                        }
                        // ENU → ECEF rotation
                        let slat = pos_llh0[0].sin();
                        let clat = pos_llh0[0].cos();
                        let slon = pos_llh0[1].sin();
                        let clon = pos_llh0[1].cos();
                        let e_mat = [
                            [-slon, -slat * clon, clat * clon],
                            [clon, -slat * slon, clat * slon],
                            [0.0, clat, slat],
                        ];
                        for c in 0..3 {
                            disp[c] += e_mat[c][0] * denu[0]
                                + e_mat[c][1] * denu[1]
                                + e_mat[c][2] * denu[2];
                        }
                    }
                }
            }
            [
                rr_cur[0] + disp[0],
                rr_cur[1] + disp[1],
                rr_cur[2] + disp[2],
            ]
        };
        // tide displacement captured for the SND-pass reassembly — its
        // dependence on the receiver position within one epoch is negligible
        // (mm-scale), so the first-pass displacement is reused rather than
        // recomputing tidedisp per satellite per pass
        let tide_disp_epoch = [
            rr_geo[0] - rr_cur[0],
            rr_geo[1] - rr_cur[1],
            rr_geo[2] - rr_cur[2],
        ];
        // variant gate TSTEP: upstream -ti N epoch-interval mode — process only
        // epochs on the N-second grid (the covariance-propagation-over-gaps test,
        // claslib_ppp_rtk_30s). off-grid epochs still advance the feed above but
        // produce no filter update and no output — the ambiguity must hold across
        // the propagation gap exactly as upstream's filter2 path requires
        // variant gate TE: upstream -te end-time — epochs past the window end
        // are skipped entirely (correction feed still advances above). value
        // is seconds offset from the first epoch (e.g. TE=600 = 10min window)
        if let Ok(v) = std::env::var("TE") {
            if let Ok(span) = v.parse::<i64>() {
                let first_sec = *epochs.keys().next().unwrap_or(&0);
                if sec - first_sec >= span {
                    continue;
                }
            }
        }
        // variant gate TS: start offset in seconds from the first epoch — the
        // alpha test window (16:38-16:41) starts mid-dataset
        if let Ok(v) = std::env::var("TS") {
            if let Ok(ts) = v.parse::<i64>() {
                let first_sec = *epochs.keys().next().unwrap_or(&0);
                if sec - first_sec < ts {
                    continue;
                }
            }
        }
        let tstep: i64 = std::env::var("TSTEP")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        if tstep > 1 {
            let first_sec = *epochs.keys().next().unwrap_or(&0);
            if (sec - first_sec) % tstep != 0 {
                continue;
            }
        }
        let pos_llh = {
            let p = ecef2pos(&rr_geo);
            [p[0], p[1]]
        };
        let empty_stat: Vec<Vec<i32>> = Vec::new();
        let cands0 = pickup_candidates(&grid_def.pos, &empty_stat, 0, pos_llh);
        let net = cands0.first().map(|c| c.network).unwrap_or(0);
        if net <= 0 {
            drop_corr += 1;
            continue;
        }
        if std::env::var("BANKTIME_DEBUG").is_ok() && n_epochs == 30 {
            let mut rows: Vec<String> = ch
                .bank
                .bias
                .iter()
                .filter(|e| e.in_use)
                .take(12)
                .map(|e| {
                    format!(
                        "t%30={:.0} net{} bflag{} pb25={:.2}",
                        e.time_gps_s % 30.0,
                        e.network,
                        e.bflag,
                        e.pbias[24][0]
                    )
                })
                .collect();
            rows.sort();
            for r in rows {
                eprintln!("banktime {}", r);
            }
        }
        let mut corr = None;
        let snap_age = std::env::var("SNAP_AGE")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        for &tt in &[t - snap_age, tf - snap_age] {
            if tt <= 0.0 {
                continue;
            }
            if let Some(c) = mrtk_clas::corr::bank_get_close(
                &ch.bank,
                tt,
                net,
                std::env::var("NO_FASTFIX").is_err(),
            ) {
                corr = Some(c);
                break;
            }
        }
        let Some(corr) = corr else {
            drop_corr += 1;
            if std::env::var("NMSG_DEBUG").is_ok() && n_epochs % 100 == 1 {
                eprintln!(
                    "nmsg ep{} st6={} st8={} st9={} st12={} tropbank={}",
                    n_epochs,
                    ch.nmsg[6],
                    ch.nmsg[8],
                    ch.nmsg[9],
                    ch.nmsg[12],
                    ch.bank.trop.iter().filter(|e| e.in_use).count()
                );
            }
            if std::env::var("TROPBANK_DEBUG").is_ok() && n_epochs.is_multiple_of(200) {
                let mut tt: Vec<f64> = ch
                    .bank
                    .trop
                    .iter()
                    .filter(|e| e.in_use)
                    .map(|e| e.time_gps_s)
                    .collect();
                tt.sort_by(f64::total_cmp);
                eprintln!(
                    "tropbank ep{} count={} first={:.0} last={:.0}",
                    n_epochs,
                    tt.len(),
                    tt.first().copied().unwrap_or(0.0),
                    tt.last().copied().unwrap_or(0.0)
                );
            }
            if std::env::var("DROP_DEBUG").is_ok() && drop_corr % 100 == 1 {
                eprintln!(
                    "dropcorr ep{} t={} net={} t_trop={:.0} t_orb={:.0}",
                    n_epochs,
                    sec,
                    net,
                    tf,
                    ch.bank
                        .orbits
                        .iter()
                        .filter(|e| e.in_use)
                        .map(|e| e.time_gps_s)
                        .fold(0.0f64, f64::max)
                );
            }
            continue;
        };
        let cands = pickup_candidates(&grid_def.pos, &empty_stat, net, pos_llh);
        let sel_idx = find_grid_surround(&cands);
        if sel_idx.len() < 3 {
            drop_grid += 1;
            continue;
        }
        // fidelity: upstream uses ALL surround points — 4 when the rectangle
        // corner exists (take(3) truncation dropped the 4th grid and skewed the
        // interpolation direction-dependently)
        let sel: Vec<GridInfo> = sel_idx.iter().map(|&i| cands[i]).collect();
        // fidelity: calc_grid_weight dispatch — n==4 (or any non-3) uses
        // inverse-distance normalized weights over gridinfo->weight (the
        // distance); only n==3 uses the barycentric calc_3points_weight
        let weights: Vec<f64> = if sel.len() == 3 {
            calc_3points_weight([pos_llh[0].to_degrees(), pos_llh[1].to_degrees()], &sel).to_vec()
        } else {
            let sum: f64 = sel.iter().map(|g| 1.0 / g.weight).sum();
            sel.iter().map(|g| 1.0 / (g.weight * sum)).collect()
        };
        // fidelity: n==4 upstream interpolates with the bilinear polynomial
        // (Gmat=inverse of the lattice basis, Emat=user-position basis) — NOT
        // the inverse-distance weights; the weighted path is the fallback only
        let bilin = mrtk_clas::gridsel::bilinear_gmat_emat(
            &sel,
            pos_llh[0].to_degrees(),
            pos_llh[1].to_degrees(),
        );
        if std::env::var("GRIDSEL_DEBUG").is_ok() && n_epochs == 100 {
            for (k, g) in sel.iter().enumerate() {
                eprintln!(
                    "oursel grid{}: idx={} pos={:.3} {:.3} w={:.3} dist={:.1}km",
                    k + 1,
                    g.index,
                    g.pos[0],
                    g.pos[1],
                    weights[k],
                    g.weight / 1000.0
                );
            }
        }
        // convert corr.stec grid series into StecSeries vector aligned to sel
        let mut series: Vec<StecSeries> = Vec::new();
        let mut index: Vec<usize> = Vec::new();
        let mut wvec: Vec<f64> = Vec::new();
        for (k, g) in sel.iter().enumerate() {
            if let Some(sg) = corr.stec.get(g.index) {
                series.push(StecSeries {
                    data: sg
                        .data
                        .iter()
                        .map(|d| mrtk_clas::interp::StecEntry {
                            sat: d.sat as i32,
                            time_gps_s: d.time_gps_s,
                            iono: d.iono as f64,
                            rate: d.rate as f64,
                            rms: d.rms as f64,
                            quality: d.quality as f64,
                            slip: d.slip as i32,
                        })
                        .collect(),
                });
                index.push(k);
                wvec.push(weights[k] as f64);
            }
        }
        if series.is_empty() {
            drop_series += 1;
            continue;
        }
        let gridctx = GridCtx {
            stec_series: &series,
            index: &index,
            weight: &wvec,
            gmat: bilin.as_ref().map(|(g, _)| g),
            emat: bilin.as_ref().map(|(_, e)| &e[..]),
        };

        // per-satellite measurement construction — epoch time carries the
        // sub-second sampling fraction exactly like t above (satellite
        // positions derive from this; truncating re-introduces the range-rate
        // projection error)
        let frac = epobs.first().map(|o| o.time.frac).unwrap_or(0.0);
        let time = Gtime { sec, frac };
        let mut ddobs: Vec<DdresObs> = Vec::new();
        let mut reasm: Vec<ReasmSat> = Vec::new();
        let mut bias_obs: Vec<Vec<(i32, f64, f64, f64)>> = vec![Vec::new(); 3];
        let mut slip_obs: Vec<mrtk_ppprtk::detslp::SlipObs> = Vec::new();
        let mut sysrows: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for o in epobs.iter() {
            let Some((sys, _)) = mrtk_io::sig::satno2sysprn(o.sat) else {
                continue;
            };
            // fidelity: upstream navsys for the clas lane is GPS+Galileo+QZSS
            // (conf systems) — Galileo uses the E1/-/E5a slot layout
            if sys != NavSys::Gps && sys != NavSys::Qzs && sys != NavSys::Gal {
                continue;
            }
            // variant gate SNRMIN: upstream snr_mask rover_enabled mode
            // (snrmask_45 test — flat 45 dB-Hz on all bands). observations
            // below the mask are excluded before any processing
            // EPHTIME: native ephemeris-arrival gating — availability table
            // prescanned from the stream (gate key: internal sat no, value:
            // absolute obs-time key when the ephemeris record has been fed)
            if let Some(tbl) = EPHTBL.get() {
                if let Some(&avail) = tbl.get(&o.sat) {
                    if t < avail {
                        continue;
                    }
                }
            }
            if std::env::var("EPHWARM").is_ok() {
                let warm: f64 = std::env::var("EPHWARM").unwrap().parse().unwrap_or(35.0);
                let t0m = T0_ANCHOR.get_or_init(|| Mutex::new(t));
                if t - *t0m.lock().unwrap() < warm {
                    continue;
                }
            }
            if std::env::var("NO_GAL").is_ok() && sys == NavSys::Gal {
                continue;
            }
            if std::env::var("NO_QZS").is_ok() && sys == NavSys::Qzs {
                continue;
            }
            // fidelity: satpos_ssr — when SSR corrections are in use, the
            // broadcast position/clock MUST come from the ephemeris matching
            // the correction's iode; corrections are deltas against that
            // specific ephemeris generation. upstream excludes the satellite
            // when the iode-matched ephemeris is missing (svh=-1).
            // ZERO_BASELINE also disables iode-matched selection: the pure
            // broadcast-chain control uses the time-nearest ephemeris
            let zbl = std::env::var("ZERO_BASELINE").is_ok();
            let ciode = if zbl {
                0
            } else {
                corr.iode.get((o.sat - 1) as usize).copied().unwrap_or(0)
            };
            let eph = if ciode > 0 {
                match nav.seleph(time, o.sat, ciode) {
                    Some(e) => e,
                    None => continue,
                }
            } else {
                match nav.eph_for(o.sat, time) {
                    Some(e) => e,
                    None => continue,
                }
            };
            if std::env::var("IODE_PROBE").is_ok() && sec < 1566923822 {
                let ciode = corr.iode.get((o.sat - 1) as usize).copied().unwrap_or(-1);
                eprintln!(
                    "iodeprobe sat{} bcst_iode={} corr_iode={}",
                    o.sat, eph.iode, ciode
                );
            }
            let mut tt = time.timeadd(-o.p[0] / CLIGHT);
            let Some(dt) = mrtk_nav::ephclk::ephclk_with(tt, eph) else {
                continue;
            };
            tt = tt.timeadd(-dt);
            let sp = mrtk_nav::satpos::satpos_eph(tt, eph);
            if sp.rs == [0.0; 3] {
                continue;
            }
            let sysc_pre = navsys_code(sys);
            let si = (o.sat - 1) as usize;
            // fidelity: SSR orbit/clock corrections — the satellite position
            // and clock must be corrected before forming the geometric model;
            // broadcast errors are metre-level systematic otherwise
            let sp_b = sp;
            let mut rs_c = sp_b.rs;
            let mut dts_c = sp_b.dts;
            {
                // numerical velocity for the RAC frame (±1s)
                let sp_m = mrtk_nav::satpos::satpos_eph(tt.timeadd(-1.0), eph);
                let sp_p = mrtk_nav::satpos::satpos_eph(tt.timeadd(1.0), eph);
                let vel = [
                    (sp_p.rs[0] - sp_m.rs[0]) / 2.0,
                    (sp_p.rs[1] - sp_m.rs[1]) / 2.0,
                    (sp_p.rs[2] - sp_m.rs[2]) / 2.0,
                ];
                let rs6 = [sp_b.rs[0], sp_b.rs[1], sp_b.rs[2], vel[0], vel[1], vel[2]];
                let inp = mrtk_clas::satcorr::SsrCorrInput {
                    t0: [corr.time[si][0], corr.time[si][1], 0.0],
                    udi: [corr.udi[si][0], corr.udi[si][1]],
                    deph: [corr.deph0[si], corr.deph1[si], corr.deph2[si]],
                    ddeph: [0.0; 3],
                    dclk: [corr.c0[si], 0.0, 0.0],
                    hrclk: 0.0,
                    iod: [corr.iod[si][0], corr.iod[si][1], 0],
                };
                if std::env::var("DEPH_DEBUG").is_ok()
                    && (20..40).contains(&n_epochs)
                    && [25, 26, 29].contains(&o.sat)
                {
                    eprintln!(
                        "deph sat{} deph=[{:.3},{:.3},{:.3}] c0={:.3} ciode={}",
                        o.sat, inp.deph[0], inp.deph[1], inp.deph[2], inp.dclk[0], ciode
                    );
                }
                if std::env::var("AGE_DEBUG").is_ok() && o.sat == 26 && n_epochs.is_multiple_of(20)
                {
                    println!(
                        "age ep{} t={:.0} orb_age={:.1} clk_age={:.1}",
                        n_epochs,
                        t,
                        t - inp.t0[0],
                        t - inp.t0[1]
                    );
                }
                // fidelity: upstream satpos_ssr — when the SSR correction is
                // rejected (age/iod/magnitude), the satellite is EXCLUDED from
                // positioning, never used with raw broadcast orbits (metre-level
                // systematic poison otherwise)
                if std::env::var("IODPROBE").is_ok() && inp.iod[0] != inp.iod[1] {
                    eprintln!(
                        "iodmm t={:.0} sat{} iod_orb={} iod_clk={} t0_orb={:.0} t0_clk={:.0}",
                        t, o.sat, inp.iod[0], inp.iod[1], inp.t0[0], inp.t0[1]
                    );
                }
                if mrtk_clas::satcorr::satcorr_compute(&inp, t, &rs6, &rr_geo).is_none() {
                    continue;
                }
                if let Some((_orb_los, clk_m)) =
                    mrtk_clas::satcorr::satcorr_compute(&inp, t, &rs6, &rr_geo)
                {
                    // fidelity: satpos_ssr application — RAC-frame orbit with
                    // negative sign applied to the position, clock ADDED in
                    // seconds (dclk metres / CLIGHT)
                    let vn = (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]).sqrt();
                    if vn > 0.0 && std::env::var("NO_ORB").is_err() {
                        let ea = [vel[0] / vn, vel[1] / vn, vel[2] / vn];
                        let rc = [
                            sp_b.rs[1] * vel[2] - sp_b.rs[2] * vel[1],
                            sp_b.rs[2] * vel[0] - sp_b.rs[0] * vel[2],
                            sp_b.rs[0] * vel[1] - sp_b.rs[1] * vel[0],
                        ];
                        let rn = (rc[0] * rc[0] + rc[1] * rc[1] + rc[2] * rc[2]).sqrt();
                        if rn > 0.0 {
                            let ec = [rc[0] / rn, rc[1] / rn, rc[2] / rn];
                            let er = [
                                ea[1] * ec[2] - ea[2] * ec[1],
                                ea[2] * ec[0] - ea[0] * ec[2],
                                ea[0] * ec[1] - ea[1] * ec[0],
                            ];
                            let deph = inp.deph;
                            for k in 0..3 {
                                rs_c[k] += -(er[k] * deph[0] + ea[k] * deph[1] + ec[k] * deph[2]);
                            }
                        }
                    }
                    if std::env::var("NO_CLK").is_err() {
                        dts_c += clk_m / CLIGHT;
                    }
                }
            }
            let (r, e) = geodist(&rs_c, &rr_geo);
            if r <= 0.0 {
                continue;
            }
            let (el, azel) = satazel(&pos0, &e);
            if std::env::var("EL_DEBUG").is_ok() && n_epochs == 30 {
                eprintln!("el sat{} el={:.1}", o.sat, el.to_degrees());
            }
            if el < 0.26 {
                continue;
            }
            // corrections per satellite
            let sysc = sysc_pre;
            if si >= 300 {
                continue;
            }
            // fidelity: upstream indexes ssr bias arrays by (code-1) — the corr
            // snapshot is compressed-slot ordered, so expand into the
            // code-indexed layout corrmeas expects
            let mut cbias_x = [-10000.0f64; 68];
            let mut pbias_x = [-10000.0f64; 68];
            for slot in 0..68usize {
                let sm = corr.smode[si][slot];
                if sm > 0 && (sm as usize) <= 68 {
                    let v = corr.cbias[si][slot];
                    if v > -9000.0 {
                        cbias_x[(sm - 1) as usize] = v;
                    }
                    let p = corr.pbias[si][slot];
                    if p > -9000.0 {
                        pbias_x[(sm - 1) as usize] = p;
                    }
                }
            }
            let ssr = SsrSatState {
                t0: corr.time[si],
                cbias: cbias_x,
                pbias: pbias_x,
            };
            if std::env::var("T0DBG").is_ok() && n_epochs % 600 == 100 {
                eprintln!(
                    "t0dbg sat{} ep{} obst={:.0} t0={:?}",
                    o.sat, n_epochs, sec as f64, corr.time[si]
                );
            }
            if std::env::var("BIASAGE_DEBUG").is_ok()
                && (o.sat == 71 || o.sat == 75)
                && n_epochs % 300 == 100
            {
                let row: Vec<String> = corr.smode[si]
                    .iter()
                    .enumerate()
                    .filter(|&(_, &v)| v != 0)
                    .map(|(k, &v)| format!("{}:{}", k, v))
                    .collect();
                let pbrow: Vec<String> = corr.pbias[si]
                    .iter()
                    .enumerate()
                    .filter(|&(_, &v)| v > -9000.0)
                    .map(|(k, &v)| format!("{}:{:.2}", k, v))
                    .collect();
                eprintln!(
                    "biasage sat{} ep{} t6={:.0} smode_row={} pbrow={}",
                    o.sat,
                    n_epochs,
                    t - corr.time[si][5],
                    row.join(" "),
                    pbrow.join(" ")
                );
            }
            // signal codes per frequency slot — slot resolution by freq index
            let mut codes = [0i32; 5];
            let mut lams = vec![0.0f64; 3];
            let mut yv = vec![0.0f64; 6];
            let mut cm_prc = [0.0f64; 3];
            let mut cm_cpc = [0.0f64; 3];
            let mut cp_pr = [(0.0f64, 0.0f64); 3];
            // fidelity: the upstream golden lane runs GPS on L1+L2W (conf
            // signals G1C+G2W) — frequency index 1 maps to the L2 slot. the L5
            // lane stays behind L5_LANE for experiment; its bias resolution
            // proved inconsistent on this dataset
            // fidelity: frequency-index layout (obsdef tables) — GAL idx1 IS
            // E5a directly (no skip at the freq-index level; the upstream
            // "Galileo slot 1 unused" note is the ANTEX pcv slot layer, see
            // freq_num2ant_idx). obs slots follow the same freq indexing via
            // code2freq_idx, so one map serves both
            // fidelity: upstream gps_frequency=l1+l2 covers gps AND qzs — QZSS
            // must pair L1+L2 (obsdef_qzs default layout has L5 at index1, L2
            // at index2); Galileo pairs E1+E5a which is already index1 there
            // fidelity: upstream pair-semantic frequency slots — the engine
            // frequency index is a SEMANTIC position (0=L1-class, 1=L2-class,
            // 2=L5-class), not the compacted obsdef index. selfreqpair returns
            // bitmask 2 for Galileo (E5a lives at the L5-semantic slot); slot1
            // is the L2-class position, naturally empty for Galileo (no E5b
            // in the data). obs slots stay obsdef-compacted; this map is the
            // engine-freq -> obs-slot translation per system.
            // fidelity: with the claslib semantic plan (12-26 architecture fix)
            // the input lane places channels directly in semantic slots
            // (0=L1-class, 1=L2-class, 2=L5/E5a) — the translation is identity.
            let slot_map: [usize; 3] = [0, 1, 2];
            // fidelity: clas_osr_selfreqpair (mrtk_clas_osr.c:462) — bitmask of
            // secondary slots: GPS/QZS default 1 (slot1=L2 — the L1+L2 pair),
            // GAL 2 (slot2=E5a). the non-paired slot never enters the filter —
            // upstream drops QZSS/GPS L5 measurements entirely in the default
            // config (12-23 ground truth: upstream $SAT freq3 vsat=0 despite
            // strong SNR). PAIRL2L5=POSL1L2L5 experimental override.
            // variant gates GPS_FREQ/QZS_FREQ: upstream posopt[10]/[12]
            // frequency-pair override (qzs_l1l5.toml qzs_frequency="l1+l5").
            // bitmask: bit0=slot1(L2) bit1=slot2(L5); 0=L1-only
            let pairsel = |name: &str, default: u32| -> u32 {
                match std::env::var(name).as_deref() {
                    Ok("l1+l5") => 2,
                    Ok("l1+l2") => 1,
                    Ok("l1+l2+l5") => 3,
                    Ok("l1") => 0,
                    _ => default,
                }
            };
            let pairmask: u32 = if std::env::var("PAIRL2L5").is_ok() {
                3
            } else {
                match sys {
                    NavSys::Gal => 2,
                    NavSys::Qzs => pairsel("QZS_FREQ", 1),
                    _ => pairsel("GPS_FREQ", 1),
                }
            };
            for f in 0..3usize {
                if f > 0 && pairmask & (1 << (f - 1)) == 0 {
                    continue;
                }
                let slot = slot_map[f];
                let fnum = freq_idx2freq_num(sysc as u32, f, Some(&plan));
                if fnum <= 0 {
                    continue;
                }
                // obs slot mapping: slot index == frequency index in our reader
                let l = o.l.get(slot).copied().unwrap_or(0.0);
                let mut p = if std::env::var("NO_CODE").is_ok() {
                    0.0
                } else {
                    o.p.get(slot).copied().unwrap_or(0.0)
                };
                // fidelity: upstream zdres ISB correction — meas_code -= isb
                // (meters); only nonzero entries exist for QZSS code in the
                // NetR9 table (J1P −4.37ns, J2P −11.34ns); frequency number is
                // the RINEX band of the slot
                if p != 0.0 && std::env::var("NO_ISB").is_err() {
                    if let Some(tbl) = isb_table() {
                        let (syl, fnum) = match (sys, slot) {
                            (NavSys::Qzs, 0) => ('J', 1u8),
                            (NavSys::Qzs, 1) => ('J', 2u8),
                            (NavSys::Gps, 0) => ('G', 1u8),
                            (NavSys::Gps, 1) => ('G', 2u8),
                            (NavSys::Gal, 0) => ('E', 1u8),
                            (NavSys::Gal, 1) => ('E', 5u8),
                            _ => (' ', 0u8),
                        };
                        if fnum > 0 {
                            p -= tbl.bias(syl, fnum, 'P');
                        }
                    }
                }
                if l == 0.0 || p == 0.0 {
                    continue;
                }
                // wavelength follows the OBS SLOT's frequency, not the filter
                // index — per-system lane maps (QZSS slot2=L2) decouple them
                let lam = sat_lambda(sysc as u32, slot, '1', 0, Some(&plan));
                if lam == 0.0 {
                    continue;
                }
                lams[f] = lam;
                cp_pr[f] = (l, p);
                // obs.code slots store packed ASCII pairs — unpack and convert
                // to the OBSCODES index the CSSR smode tables use
                let packed = o.code.get(slot).copied().unwrap_or(0);
                if packed == 0 {
                    continue;
                }
                let two = [(packed >> 8) as u8 as char, (packed & 0xFF) as u8 as char];
                let label: String = two.iter().collect();
                // fidelity: corrmeas iterates codes in obsdef-compacted order
                // (obs-slot positions) — writing at the semantic engine index f
                // misplaced Galileo/QZSS L5-class codes, so bias_smode never
                // matched them and the L5 corrections stayed invalid (12-23
                // root cause of the f2 residual poisoning)
                codes[slot] = mrtk_io::sigplan::obs2code(label.trim()) as i32;
            }
            if std::env::var("ROWDBG").is_ok() && n_epochs % 60 == 30 {
                let nph = lams.iter().zip(cp_pr.iter()).filter(|(&la, &(l, _))| la > 0.0 && l != 0.0).count();
                eprintln!(
                    "rowdbg ep{} sat{} sys{:?} nph={} codes={:?} lams={:?}",
                    n_epochs, o.sat, sys, nph, codes, lams
                );
            }
            if std::env::var("SLOT_DEBUG").is_ok() && n_epochs == 100 {
                eprintln!(
                    "slotprobe sat{} sys{:?} codes={:?} l0={:.2} l1={:.2} p0={:.1} p1={:.1}",
                    o.sat, sys, codes, cp_pr[0].0, cp_pr[1].0, cp_pr[0].1, cp_pr[1].1
                );
            }
            if std::env::var("GAL_DEBUG").is_ok() && n_epochs == 100 && sys == NavSys::Gal {
                eprintln!(
                    "galprobe sat{} lam0={} cp0={:?} codes={:?} ol={:?} oc={:?}",
                    o.sat, lams[0], cp_pr[0], codes, o.l, o.code
                );
            }
            if std::env::var("GALOBS_DEBUG").is_ok() && sys == NavSys::Gal && n_epochs % 200 == 100
            {
                eprintln!(
                    "galobs sat{} ep{} lams={:?} cp0=({:.2},{:.1}) cp1=({:.2},{:.1})",
                    o.sat, n_epochs, lams, cp_pr[0].0, cp_pr[0].1, cp_pr[1].0, cp_pr[1].1
                );
            }
            if lams[0] == 0.0 {
                if std::env::var("GAL_DEBUG").is_ok() && n_epochs == 100 && sys == NavSys::Gal {
                    eprintln!("galprobe sat{} dropped lam0", o.sat);
                }
                continue;
            }
            // fidelity: clas_osr trop correction — zwd/ztd vertical-delay
            // ratios interpolated across the surrounding grid points, scaled
            // by user-location seasonal meteorology, applied through dry/wet
            // mappings at the satellite elevation
            let mut zr_grid = [0.0f64; 4];
            let mut wr_grid = [0.0f64; 4];
            let mut zvalid = [false; 4];
            let mut ztd_r_acc = 0.0;
            let mut zwd_r_acc = 0.0;
            let mut wsum = 0.0;
            for (k, g) in sel.iter().enumerate() {
                if let Some(zg) = corr.zwd.get(g.index) {
                    if let Some(zd) = zg.data {
                        let age = t - zd.time_gps_s;
                        // fidelity: upstream normalizes by the seasonal vertical
                        // delays AT THE GRID POINT (get_stTv), not constants
                        let doy = {
                            let sec_of_year = t - 1546300800.0; // 2019-01-01 unix
                            sec_of_year / 86400.0 + 1.0
                        };
                        let glat = g.pos[0].to_radians();
                        let gh = mrtk_models::geoid::geoidh(&[
                            g.pos[0].to_radians(),
                            g.pos[1].to_radians(),
                        ]);
                        // fidelity: upstream trop_data passes hs=0.0 (NOT the
                        // grid height) to get_stTv — a quirk that shifts tdvd/
                        // twvd by the vertical profile at negative elevation
                        let (tdv_g, twv_g) =
                            mrtk_clas::interp::get_sttv(doy, glat, 0.0, gh).unwrap_or((2.3, 0.15));
                        if let Some((zr, wr)) = mrtk_clas::interp::trop_data_ratio(
                            zd.ztd as f64,
                            zd.zwd as f64,
                            age,
                            tdv_g,
                            twv_g,
                        ) {
                            if n_epochs == 0 && o.sat == 26 {
                                println!("interp g{}: ztd={:.3} zwd={:.3} age={age:.0} zr={zr:.2} wr={wr:.2}", g.index, zd.ztd, zd.zwd);
                            }
                            let w = weights[k] as f64;
                            ztd_r_acc += zr * w;
                            zwd_r_acc += wr * w;
                            wsum += w;
                            if k < 4 {
                                zr_grid[k] = zr;
                                wr_grid[k] = wr;
                                zvalid[k] = true;
                            }
                        }
                    }
                }
            }
            // fidelity: n==4 upstream interpolates the ratios with the bilinear
            // polynomial (Gmat blend then Emat evaluation), not the weighted
            // average — same mechanism as the stec path
            let (ztd_ratio, zwd_ratio) = if let (Some(g), Some(e)) = (gridctx.gmat, gridctx.emat) {
                if zvalid.iter().all(|&v| v) {
                    let mut zr_ = [0.0f64; 4];
                    let mut wr_ = [0.0f64; 4];
                    for i in 0..4 {
                        for j in 0..4 {
                            zr_[i] += g[i][j] * zr_grid[j];
                            wr_[i] += g[i][j] * wr_grid[j];
                        }
                    }
                    let mut ztd = 0.0;
                    let mut zwd = 0.0;
                    for i in 0..4 {
                        ztd += e[i] * zr_[i];
                        zwd += e[i] * wr_[i];
                    }
                    (ztd, zwd)
                } else if wsum > 0.0 {
                    (ztd_r_acc / wsum, zwd_r_acc / wsum)
                } else {
                    (0.0, 0.0)
                }
            } else if wsum > 0.0 {
                (ztd_r_acc / wsum, zwd_r_acc / wsum)
            } else {
                (0.0, 0.0)
            };
            let azel_pair = [azel[0], el];
            // fidelity: separate dry/wet mappings — tropmapf returns the dry
            // component; nmf gives the pair directly
            let (m_d, m_w) = mrtk_models::atmos::nmf(time, &pos0, &azel_pair);
            let _ = mrtk_models::atmos::tropmapf(time, &pos0, &azel_pair);
            // fidelity: user-location seasonal vertical delays (get_stTv)
            let (tdv_u, twv_u) = {
                let sec_of_year = t - 1546300800.0;
                let doy = sec_of_year / 86400.0 + 1.0;
                let gh = mrtk_models::geoid::geoidh(&pos_llh);
                mrtk_clas::interp::get_sttv(doy, pos_llh[0], pos0[2], gh).unwrap_or((2.3, 0.15))
            };
            let trop_corr =
                mrtk_clas::zdres::prectrop_apply(ztd_ratio, zwd_ratio, tdv_u, twv_u, m_d, m_w);
            if std::env::var("TROPDBG").is_ok() && o.sat == 8 {
                println!("tropdbg t={t:.0} corr={trop_corr:.3}");
            }
            if n_epochs == 0 && o.sat == 26 {
                println!("tropprobe: ztdr={ztd_ratio:.3} zwdr={zwd_ratio:.3} md={m_d:.2} mw={m_w:.2} wsum={wsum:.2}");
            }
            let g2 = GridCtx {
                stec_series: gridctx.stec_series,
                index: gridctx.index,
                weight: gridctx.weight,
                gmat: gridctx.gmat,
                emat: gridctx.emat,
            };
            let mut osr = match corrmeas_assemble(&corr, &g2, &ssr, o.sat, t, sysc, &codes) {
                Ok(v) => {
                    *succ_map.entry(o.sat).or_insert(0) += 1;
                    if std::env::var("SYSROWDBG").is_ok() {
                        *sysrows.entry(format!("{:?}", sys)).or_insert(0) += 1;
                    }
                    if std::env::var("GALDBG").is_ok() && sys == NavSys::Gal && n_epochs % 200 == 100 {
                        eprintln!(
                            "galdbg ep{} sat{} codes={:?} pb={:?} cb={:?} iono={:.3}",
                            n_epochs, o.sat, codes, v.pbias, v.cbias, v.iono
                        );
                    }
                    if std::env::var("CORR1ST").is_ok() {
                        use std::collections::HashSet;
                        static mut SEEN: Option<HashSet<i32>> = None;
                        #[allow(static_mut_refs)]
                        unsafe {
                            let st = SEEN.get_or_insert_with(HashSet::new);
                            if st.insert(o.sat) {
                                // FUTURE probe: correction data timestamp vs
                                // retrieval epoch — positive lead = feeding
                                // races ahead of realtime replay semantics
                                let stl = series
                                    .first()
                                    .and_then(|se| se.data.iter().find(|d| d.sat == o.sat))
                                    .map(|d| d.time_gps_s - t)
                                    .unwrap_or(f64::NAN);
                                eprintln!("corr1st sat{} t={:.0} lead={:+.0}", o.sat, t, stl);
                            }
                        }
                    }
                    v
                }
                Err(e) => {
                    if std::env::var("GAL_DEBUG").is_ok()
                        && sys == NavSys::Gal
                        && n_epochs % 100 == 50
                    {
                        eprintln!("gal-drop sat{} ep{} err={:?}", o.sat, n_epochs, e);
                    }
                    match e {
                        mrtk_clas::corrmeas::CorrmeasErr::BiasAge => {
                            drop_biasage += 1;
                            *fail_map.entry((o.sat, "biasage")).or_insert(0) += 1;
                        }
                        mrtk_clas::corrmeas::CorrmeasErr::IonoMissing => {
                            drop_iono += 1;
                            *fail_map.entry((o.sat, "iono")).or_insert(0) += 1;
                            if std::env::var("IONO_DEBUG").is_ok() && drop_iono % 300 == 1 {
                                for (k, se) in series.iter().enumerate() {
                                    let sats: Vec<i32> = se.data.iter().map(|d| d.sat).collect();
                                    eprintln!("iono-miss sat{} series[{}] nsats={} has_sat={} sample={:?}", o.sat, k, sats.len(), sats.contains(&o.sat), &sats[..]);
                                    let times: Vec<String> = se
                                        .data
                                        .iter()
                                        .take(4)
                                        .map(|d| format!("{}@{:.0}", d.sat, t - d.time_gps_s))
                                        .collect();
                                    eprintln!(
                                        "iono-miss-times ep{} t={:.0} series[{}]: {}",
                                        n_epochs,
                                        t,
                                        k,
                                        times.join(" ")
                                    );
                                }
                            }
                        }
                        _ => {
                            drop_consistent += 1;
                            *fail_map.entry((o.sat, "consistent")).or_insert(0) += 1;
                        }
                    }
                    continue;
                }
            };
            // fidelity: clas_osr_compensatedisp — time-variation compensation
            // of signal bias + ionosphere (posopt[5]=1 meas path). comp_l is
            // per-frequency and enters CPC additively downstream
            {
                let stec_time = series
                    .first()
                    .and_then(|se| se.data.iter().find(|d| d.sat == o.sat))
                    .map(|d| d.time_gps_s);
                // fidelity: mrtk_clas_osr.c corrmeas inconsistency check —
                // STEC time must satisfy 0 <= stec_time - pbias_time < 30s,
                // else upstream rejects the satellite outright (return 0) —
                // keeping it with a zeroed iono correction injects the full
                // ionosphere into the filter (the iono states then absorb
                // decimetre-scale systematic error — IONO_DUMP evidence)
                if let Some(st) = stec_time {
                    let pbias_t = corr.time[(o.sat - 1) as usize][5];
                    let dtv = st - pbias_t;
                    if pbias_t > 0.0 && (dtv < 0.0 || dtv >= 30.0) {
                        drop_consistent += 1;
                        *fail_map.entry((o.sat, "pbstec")).or_insert(0) += 1;
                        continue;
                    }
                }
                let pb: Vec<f64> = osr.pbias[..2].to_vec();
                let lamv: Vec<f64> = lams.to_vec();
                let smode_row: Vec<i32> = corr.smode[(o.sat - 1) as usize][..2].to_vec();
                let cl = mrtk_clas::compdisp::compensatedisp(
                    &mut compst,
                    stec_time,
                    t,
                    o.sat,
                    osr.iono,
                    &pb,
                    &lamv,
                    &[false, false],
                    sysc,
                    &smode_row,
                );
                osr.comp_l[..2].copy_from_slice(&cl[..2]);
                if std::env::var("COMP_DUMP").is_ok() && cl.iter().any(|&c| c != 0.0) {
                    eprintln!("compd t={:.0} sat{} cl={:?}", t, o.sat, cl);
                }
                if std::env::var("COMP_DEBUG").is_ok() && n_epochs % 200 == 100 && o.sat == 25 {
                    eprintln!(
                        "comp sat25 ep{} cl={:?} coef={} stec_time={:?} t={}",
                        n_epochs, cl, compst.comp_coef[24], stec_time, t
                    );
                }
            }
            // assemble corrections per freq → y vector (phase m, code m)
            for f in 0..3usize {
                if cp_pr[f].1 == 0.0 {
                    continue;
                }
                // fidelity: clas_osr_zdres — upstream skips the Galileo L2-class
                // slot only because its slot is naturally empty; where E5b data
                // exists (conf carries E7Q) upstream processes it — the 12-23
                // armor created an init/formation mismatch (rows without
                // ambiguity states, millions-scale residuals) and is removed;
                // the bias-validity guard below is the upstream-consistency gate
                // fidelity: correction arrays are obsdef-compacted (obs-slot
                // order) while f is the engine semantic slot — translate via
                // slot_map (12-23: reading them unmapped cross-wired Galileo
                // and QZSS slot1/slot2 corrections, the millions-scale residual
                // chain)
                let fc = slot_map[f];
                if std::env::var("BIASGATE_DEBUG").is_ok() && n_epochs < 130 && f == 0 {
                    eprintln!(
                        "biasgate ep{} sat{} fc{} pb{:.3} frame_idx{}",
                        n_epochs, o.sat, fc, osr.pbias[fc], frame_idx
                    );
                }
                if osr.pbias[fc] <= -9000.0 || osr.cbias[fc] <= -9000.0 {
                    continue;
                }
                let fi = lams[f] / lams[0];
                // fidelity: clas_osr receiver antenna correction — antmodel
                // offset+pcv at the satellite azel, slot = frequency-compacted
                // index (L1/L2/L5 -> 0/1/2 matching the claslib compact layout)
                // antenna correction OFF by default — 12-21 evidence matrix:
                // ANT_ON+flip cures 157U vertical (−6.5cm→+0.1mm) but regresses
                // 239Q horizontal-accuracy (0.052→0.127); both upstream configs
                // enable receiver antenna uniformly, so the flip is compensating
                // dataset-specific errors, not the root cause. suspect: L2
                // compact-slot-4 fallback or PCV projection sign. investigation
                // gates: ANT_ON enables, FLIP_ANT flips (ledger exception).
                // 12-24 verdict: antr values bit-aligned with upstream OSRRES
                // (sat8 f0 -0.0723 vs -0.072) — upstream applies the correction
                // unconditionally, so parity requires default-on. The residual
                // horizontal regression is independent lane-error exposure,
                // not antenna error (evidence matrix in NFREQ3_PLAN.md).
                let antr_f = if std::env::var("ANT_OFF").is_ok() {
                    0.0
                } else {
                    match rcv_pcv {
                        Some(pcv) => {
                            let azel_pair = [azel[0], el];
                            let fnum = freq_idx2freq_num(sysc as u32, f, Some(&plan));
                            let sys_enum = match sysc {
                                0x01 => mrtk_nav::satpos::NavSys::Gps,
                                0x10 => mrtk_nav::satpos::NavSys::Qzs,
                                0x08 => mrtk_nav::satpos::NavSys::Gal,
                                _ => mrtk_nav::satpos::NavSys::Gps,
                            };
                            let mut ai = mrtk_models::antenna::freq_num2ant_idx(sys_enum, fnum);
                            // fidelity: claslib_pcv_slot — the L2 slot falls
                            // back to the compact slot-4 entry when present
                            // (upstream reader ignores constellation prefixes;
                            // multi-GNSS ANTEX entries compact L2 there)
                            // 12-24 verdict: our ANTEX parser stores G02 at
                            // slot1 (verified bit-exact against the file) —
                            // the upstream compact-table fallback misdirects
                            // L2 to slot4, whose content is the multi-GNSS
                            // compaction lane, NOT the G02 row (var5 -0.00140
                            // vs true -0.00178). NO_ANTFB gate isolates the
                            // fallback for the A/B verdict.
                            if std::env::var("NO_ANTFB").is_err()
                                && ai == 1
                                && !pcv.var[4].iter().all(|&v| v == 0.0)
                            {
                                ai = 4;
                            }
                            if std::env::var("ANT_DEBUG").is_ok() && n_epochs == 5 {
                                eprintln!(
                                    "antdbg sat{} ai={} off={:?}",
                                    o.sat,
                                    ai,
                                    pcv.off[ai.max(0) as usize % 5]
                                );
                            }
                            if ai >= 0 {
                                let del = [0.0f64; 3];
                                let dant =
                                    mrtk_models::antenna::antmodel(pcv, &del, &azel_pair, true);
                                dant.get(ai as usize).copied().unwrap_or(0.0)
                                    * if std::env::var("FLIP_ANT").is_ok() {
                                        -1.0
                                    } else {
                                        1.0
                                    }
                            } else {
                                0.0
                            }
                        }
                        None => 0.0,
                    }
                };
                if n_epochs == 0 && f == 0 {
                    println!("corrprobe sat{}: iono={:.2} trop={:.2} cbias={:.2} pbias={:.2} comp={:.2} wup={:.2}", o.sat, osr.iono, trop_corr, osr.cbias[f], osr.pbias[f], osr.comp_l[f], 0.0);
                }
                if std::env::var("CORR_SERIES").is_ok() {
                    println!(
                        "corrseries tow={:.0} sat{} f{} iono={:.4} trop={:.4} cbias={:.4} pbias={:.4} comp={:.4}",
                        sec, o.sat, f, osr.iono, trop_corr, osr.cbias[f], osr.pbias[f], osr.comp_l[f]
                    );
                }
                if n_epochs == 0 && f == 0 {
                    println!(
                        "sat{} probe: r={r:.1} dts={:.3e} cdts={:.2}",
                        o.sat,
                        sp_b.dts,
                        CLIGHT * sp_b.dts
                    );
                }
                // fidelity: windupcorr — phase windup continuity per satellite
                let rs6 = [sp.rs[0], sp.rs[1], sp.rs[2], 0.0, 0.0, 0.0];
                let phw = phw_map.entry(o.sat).or_insert(0.0);
                let wup_cyc = mrtk_ppp::ppp::phase_windup(time, &rs6, &rr_geo, phw);
                let wup_l = if std::env::var("NO_WUP").is_ok() {
                    0.0
                } else {
                    wup_cyc * lams[f]
                };
                // ZERO-BASELINE experiment (env-gated): corrections disabled to
                // isolate whether divergence lives in the correction chain or
                // the filter/measurement assembly itself
                let zero_mode = std::env::var("ZERO_BASELINE").is_ok();
                let iono_c = if std::env::var("NO_IONO_CORR").is_ok() {
                    0.0
                } else {
                    osr.iono
                };
                if std::env::var("ANT_DEBUG").is_ok() && n_epochs == 30 && f == 0 {
                    eprintln!(
                        "antr sat{} el={:.1} v={:.4}",
                        o.sat,
                        el.to_degrees(),
                        antr_f
                    );
                }
                if std::env::var("STECRAW_DEBUG").is_ok() && n_epochs % 400 == 150 && o.sat == 8 {
                    for (k2, se) in series.iter().enumerate() {
                        for d in se.data.iter().filter(|d| d.sat == 8 || d.sat == 80).take(3) {
                            eprintln!(
                                "stecraw ser{} sat{} iono={:.2} t={:.0}",
                                k2, d.sat, d.iono, d.time_gps_s
                            );
                        }
                    }
                }
                if std::env::var("BIASVAL_DEBUG").is_ok() && n_epochs % 300 == 77 {
                    eprintln!(
                        "biasval sat{} sys{:?} pbias=[{:.3},{:.3}] cbias=[{:.3},{:.3}]",
                        o.sat, sys, osr.pbias[0], osr.pbias[1], osr.cbias[0], osr.cbias[1]
                    );
                }
                if std::env::var("IONOVAL_DEBUG").is_ok() && n_epochs % 200 == 50 {
                    eprintln!(
                        "ionoval sat{} el{:.0} iono={:.3} trop={:.3}",
                        o.sat,
                        el.to_degrees(),
                        osr.iono,
                        trop_corr
                    );
                }
                // fidelity: upstream applies ZERO code bias on the L1 lane
                // (f0) — L1 is the bias reference signal; probing shows
                // upstream cb=0.000 on f0 across all sats/epochs while nonzero
                // on f1. our smode resolution previously returned metre-level
                // garbage for f0 on the 2025 stream
                let cb_use = if std::env::var("NO_CBIAS").is_ok()
                    || (f == 0 && std::env::var("NO_CB0").is_err())
                {
                    0.0
                } else {
                    osr.cbias[fc]
                };
                // fidelity: shapiro relativistic correction (upstream posopt[7]
                // relativity gate — the clas conf enables it)
                let relatv = if std::env::var("NO_RELATV").is_ok() {
                    0.0
                } else {
                    mrtk_clas::zdres::shapiro(
                        &[sp.rs[0], sp.rs[1], sp.rs[2], 0.0, 0.0, 0.0],
                        &rr_cur,
                    )
                };
                let cm = if zero_mode {
                    assemble_corrections(0.0, 0.0, 0.0, 0.0, fi, 0.0, 0.0, 0.0, 0.0)
                } else {
                    assemble_corrections(
                        trop_corr,
                        relatv,
                        antr_f,
                        iono_c,
                        fi,
                        cb_use,
                        osr.pbias[fc],
                        wup_l,
                        osr.comp_l[fc],
                    )
                };
                if std::env::var("IONODBG").is_ok() && o.sat == 8 {
                    println!("ionodbg t={t:.0} iono={:.4}", osr.iono);
                }
                if std::env::var("ANTRDBG").is_ok() && o.sat == 8 {
                    println!(
                        "antrdbg t={t:.0} antr=({:.4},{:.4},{:.4})",
                        osr.antr[0],
                        osr.antr[1],
                        osr.antr.get(2).copied().unwrap_or(0.0)
                    );
                }
                if std::env::var("CPCSERIES_DEBUG").is_ok() && o.sat == 29 {
                    eprintln!(
                        "cpcseries t={:.0} pb0={:.3} pb1={:.3} cb0={:.3} iono={:.3}",
                        t, osr.pbias[0], osr.pbias[1], osr.cbias[0], osr.iono
                    );
                }
                if std::env::var("PBDBG").is_ok() {
                    eprintln!(
                        "pb t{:.0} sat{} pb=({:.3},{:.3},{:.3}) cb=({:.3},{:.3},{:.3})",
                        t,
                        o.sat,
                        osr.pbias[0],
                        osr.pbias[1],
                        osr.pbias.get(2).copied().unwrap_or(-99999.0),
                        osr.cbias[0],
                        osr.cbias[1],
                        osr.cbias.get(2).copied().unwrap_or(-99999.0)
                    );
                }
                if std::env::var("YCOMP_DEBUG").is_ok() && (n_epochs % 300 == 100) {
                    eprintln!(
                        "ycomp sat{} f{} cpc={:.3} prc={:.3} iono={:.3}",
                        o.sat, f, cm.cpc, cm.prc, iono_c
                    );
                    eprintln!(
                        "ycomp-det t{:.0} sat{} f{} trop={:.3} antr={:.4} cbias={:.3} pbias={:.3} wup={:.4} comp={:.4} pbt={:.0} cpc={:.3} prc={:.3} iono={:.3}",
                        t, o.sat, f, trop_corr, antr_f, osr.cbias[f], osr.pbias[f], wup_l, osr.comp_l[f],
                        corr.time[(o.sat - 1) as usize][5], cm.cpc, cm.prc, iono_c
                    );
                    // yP终审探针: code residual without ambiguity — the complete
                    // measurement+model chain exposed (meas identical both sides,
                    // so differences isolate the model: geometry/clock/corrections)
                    {
                        let meas_p = cp_pr[f].1;
                        let modl_p = r - CLIGHT * dts_c + cm.prc;
                        let yp = meas_p - modl_p;
                        eprintln!("ypcmp t{:.0} sat{} f{} yP={:.4}", t, o.sat, f, yp);
                    }
                    eprintln!(
                        "ycomp-code sat{} f{} code={} smode0={} smode1={}",
                        o.sat,
                        f,
                        codes[f],
                        corr.smode[(o.sat - 1) as usize][0],
                        corr.smode[(o.sat - 1) as usize][1]
                    );
                    if f == 0 {
                        for (k, se) in series.iter().enumerate().take(2) {
                            if let Some(e) = se.data.iter().find(|d| d.sat == o.sat) {
                                eprintln!(
                                    "ycomp-series sat{} ser{} iono={:.3} rate={:.4} t={:.0}",
                                    o.sat, k, e.iono, e.rate, e.time_gps_s
                                );
                            }
                        }
                    }
                }
                let (modl_ph, modl_pr) = model_rows(r, dts_c, &cm);
                // fidelity: clas_osr_zdres — y = meas − modl RESIDUALS (not
                // corrected measurements); ddres differences them and the
                // filter states carry the post-correction residual iono/trop/amb
                yv[f] = cp_pr[f].0 * lams[f] - modl_ph;
                yv[3 + f] = cp_pr[f].1 - modl_pr;
                cm_prc[f] = cm.prc;
                cm_cpc[f] = cm.cpc;
                if std::env::var("ZDY_SERIES").is_ok() {
                    println!(
                        "zdyseries tow={:.0} sat{} f{} yL={:.4} yP={:.4}",
                        t,
                        o.sat,
                        f,
                        yv[f],
                        yv[3 + f]
                    );
                }
                if std::env::var("ZDY_DEBUG").is_ok() && (1566922200.0 - t).abs() < 0.5 {
                    eprintln!(
                        "zdy sat{} f{} yL={:.3} yP={:.3}",
                        o.sat,
                        f,
                        yv[f],
                        yv[3 + f]
                    );
                }
                if std::env::var("CODE_ONLY").is_ok() {
                    yv[f] = 0.0;
                }
                bias_obs[f].push((o.sat, cp_pr[f].0, cp_pr[f].1, lams[f]));
            }
            slip_obs.push(mrtk_ppprtk::detslp::SlipObs {
                sat: o.sat,
                l: vec![cp_pr[0].0, cp_pr[1].0, cp_pr[2].0],
                lli: vec![
                    o.lli.first().copied().unwrap_or(0),
                    o.lli.get(1).copied().unwrap_or(0),
                    o.lli.get(2).copied().unwrap_or(0),
                ],
                lam: lams.clone(),
            });
            ddobs.push(DdresObs {
                sat: o.sat,
                sys: sysc,
                y: yv,
                e,
                azel: [azel[0], azel[1]],
                lam: lams,
                lock: vec![0; 3],
                slip: vec![0; 3],
            });
            // reassembly capture: per-satellite geometric inputs for the
            // upstream SND-pass re-linearization (reassemble with updated rr)
            reasm.push(ReasmSat {
                sat: o.sat,
                sys: sysc,
                rs: [
                    rs_c[0],
                    rs_c[1],
                    rs_c[2],
                    rs_c.get(3).copied().unwrap_or(0.0),
                    rs_c.get(4).copied().unwrap_or(0.0),
                    rs_c.get(5).copied().unwrap_or(0.0),
                ],
                dts: dts_c,
                prc: cm_prc,
                cpc: cm_cpc,
                cp_pr,
                lam: ddobs.last().unwrap().lam.clone(),
            });
        }
        if ddobs.len() < 5 {
            drop_nsat += 1;
            continue;
        }
        if n_epochs == 0 {
            for o in epobs.iter().take(3) {
                let codes_unpacked: Vec<String> = (0..4)
                    .map(|sl| {
                        let pk = o.code.get(sl).copied().unwrap_or(0);
                        if pk == 0 {
                            "--".to_string()
                        } else {
                            format!(
                                "{}{}{}",
                                (pk >> 8) as u8 as char,
                                (pk & 0xFF) as u8 as char,
                                if o.l.get(sl).copied().unwrap_or(0.0) != 0.0 {
                                    "L"
                                } else {
                                    "-"
                                }
                            )
                        }
                    })
                    .collect();
                println!("slotprobe sat{}: {:?}", o.sat, codes_unpacked);
            }
            for d in ddobs.iter() {
                println!(
                    "ddobs sat={} sys={} y={:?} lam={:?}",
                    d.sat, d.sys, d.y, d.lam
                );
            }
        }
        // fidelity: per-satellite wet mapping at the actual elevation — the
        // constant placeholder left the trop state invisible to measurements
        let tropmapf_epoch: Vec<f64> = {
            let mut v = Vec::new();
            for d in ddobs.iter() {
                let (_, mw) = mrtk_models::atmos::nmf(time, &pos0, &[d.azel[0], d.azel[1]]);
                v.push(mw);
            }
            v
        };
        // fidelity: per-epoch SPP seed chain — upstream kinematic lane
        // re-anchors positions to the single-point solution each epoch via
        // the large-variance reset (sol.rr/sol.qr semantics)
        let spp_rr = {
            let spobs: Vec<mrtk_spp::SppObs> = epobs
                .iter()
                .filter(|o| o.p[0] != 0.0)
                .filter_map(|o| {
                    mrtk_io::sig::satno2sysprn(o.sat).map(|(sys, _)| mrtk_spp::SppObs {
                        time: o.time,
                        sat: o.sat,
                        sys,
                        p: o.p[0],
                        p2: 0.0,
                        snr: o.snr[0],
                    })
                })
                .collect();
            mrtk_spp::pntpos(&spobs, &nav, &mrtk_spp::SppOptions::default(), &nav.ion_gps)
                .map(|s| s.rr)
        };
        if std::env::var("SERIES_DEBUG").is_ok() && n_epochs % 300 == 100 {
            for probe_sat in [66i32, 80, 86, 89] {
                let n_member = series
                    .iter()
                    .filter(|se| se.data.iter().any(|d| d.sat == probe_sat))
                    .count();
                let fresh = series
                    .iter()
                    .filter_map(|se| se.data.iter().find(|d| d.sat == probe_sat))
                    .map(|d| (t - d.time_gps_s) as i64)
                    .min();
                eprintln!(
                    "series ep{} sat{} member_of={} freshest_age={:?}",
                    n_epochs, probe_sat, n_member, fresh
                );
            }
        }
        if std::env::var("BISOBS_DEBUG").is_ok() {
            eprintln!(
                "bisobs f0={} f1={} f2={}",
                bias_obs[0].len(),
                bias_obs.get(1).map(|v| v.len()).unwrap_or(0),
                bias_obs.get(2).map(|v| v.len()).unwrap_or(0)
            );
        }
        // upstream SND-pass reassembly closure: rebuild residuals with the
        // post-update position — geometric terms exact (geodist/satazel),
        // corrections held at captured values (position-independent for a
        // static receiver up to second-order azel effects)
        let reasm_closure = |rr_new: &[f64; 3]| -> Vec<DdresObs> {
            let mut out = Vec::new();
            for rsat in reasm.iter() {
                let rr_use = if std::env::var("NO_TIDE").is_ok() {
                    *rr_new
                } else {
                    [
                        rr_new[0] + tide_disp_epoch[0],
                        rr_new[1] + tide_disp_epoch[1],
                        rr_new[2] + tide_disp_epoch[2],
                    ]
                };
                let rs3 = [rsat.rs[0], rsat.rs[1], rsat.rs[2]];
                let (r2, e2) = geodist(&rs3, &rr_use);
                let pos2 = ecef2pos(&rr_use);
                let az2 = satazel(&pos2, &e2);
                if az2.1[1] <= 0.0 {
                    continue;
                }
                // fidelity: reassembly must preserve first-pass validity — a
                // slot whose measurement never entered the residual chain
                // (cp_pr zero) must stay zero in yv2; writing the bare
                // geometric base there produced nonzero ~20M-meter rows that
                // validobs then accepted, forming the millions-scale residual
                // chain that poisoned chi and stalled ratio convergence
                // (12-23). width widened to the 3-slot layout.
                if std::env::var("REASMDBG").is_ok() {
                    eprintln!(
                        "reasm sat{} cp=({:.1},{:.1})|({:.1},{:.1})|({:.1},{:.1})",
                        rsat.sat,
                        rsat.cp_pr[0].0,
                        rsat.cp_pr[0].1,
                        rsat.cp_pr[1].0,
                        rsat.cp_pr[1].1,
                        rsat.cp_pr[2].0,
                        rsat.cp_pr[2].1
                    );
                }
                let mut yv2 = vec![0.0f64; 6];
                for f in 0..3usize {
                    if rsat.cp_pr[f].0 == 0.0 && rsat.cp_pr[f].1 == 0.0 {
                        continue;
                    }
                    let base = r2 - mrtk_clas::zdres::CLIGHT * rsat.dts;
                    yv2[f] = rsat.cp_pr[f].0 * rsat.lam[f] - (base + rsat.cpc[f]);
                    yv2[3 + f] = rsat.cp_pr[f].1 - (base + rsat.prc[f]);
                }
                out.push(DdresObs {
                    sat: rsat.sat,
                    sys: rsat.sys,
                    y: yv2,
                    e: e2,
                    azel: [az2.1[0], az2.1[1]],
                    lam: rsat.lam.clone(),
                    lock: vec![0; 3],
                    slip: vec![0; 3],
                });
            }
            out
        };
        let inp = EpochInput {
            // fidelity: upstream partial_ar=true — exclusion retry breaks the
            // first-fix deadlock in marginal windows
            partial_ar: std::env::var("NO_PAR").is_err(),
            // fidelity: upstream hold_elevation=30° IS effective — verified behaviorally: every
            // first fix=3 transition in golden_239Q.stat occurs above el30 (min 30.6); sub-30 fix3
            // rows are held satellites descending, not low-elevation hold transitions.
            elmaskhold: 30.0f64.to_radians(),
            // fidelity: upstream ionosphere=est-adaptive, conf iono_forgetting=0.3
            // iono_gain=3.0
            // upstream conf adaptive_filter.enabled=false — constant off
            adaptive_iono: false,
            forgetion: 0.3,
            afgainion: 3.0,
            varholdamb: 0.001,
            dynamics: true,
            time_gps_s: t,
            // fidelity: upstream passes rtk->sol.rr — the CURRENT best position
            // which tracks the converged solution; a static seed would teleport
            // the position back to the (metres-off) approximate position every
            // time the large-variance reset fires
            // fidelity: upstream passes rtk->sol.rr — the filter's own
            // previous output (which carries fixed-position accuracy once
            // converged), NOT the noisy per-epoch SPP seed. the seed is only
            // the cold-start fallback
            sol_rr: if eng.x[0].abs() > 1e-9 {
                [eng.x[0], eng.x[1], eng.x[2], 0.0, 0.0, 0.0]
            } else if let Some(rr) = spp_rr {
                [rr[0], rr[1], rr[2], 0.0, 0.0, 0.0]
            } else {
                [rr0[0], rr0[1], rr0[2], 0.0, 0.0, 0.0]
            },
            obs: ddobs,
            bias_obs,
            slip_obs,
            tropmapf_base: tropmapf_epoch,
            ddopt: DdresOpt {
                ..ddopt_copy(&ddopt)
            },
            varerr: &varerr,
            udion_params,
            udbias_params,
            std2_trop: std::env::var("STD2TROP")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.005),
            prn2_trop: 1e-4,
            trop_estg: false,
            // fidelity: upstream conf157 iono_time_const=10.0 — the fast decay
            // keeps iono-state covariance self-refreshing (the mechanism that
            // makes upstream's zero-reset operation possible); the former 1800
            // default masked systematic error via slow absorption (ledger)
            stats_tconstiono: std::env::var("TCONST")
                .ok()
                .and_then(|v| v.parse().ok())
                // deviation-in-force: upstream iono_time_const=10.0 but the
                // fast decay regresses our dual-frequency lane (RMS 0.172 vs
                // 0.069 at 100, both 3515/3599 fixed — 12-23 control) while
                // upstream tolerates 10 at cm level. The gap convicts our
                // decay/iono-weighting implementation, not the config value —
                // 100 until the implementation divergence is resolved (ledger)
                .unwrap_or(100.0),
            thresslip: if std::env::var("NO_SLIP").is_ok() {
                1e9
            } else {
                0.05
            },
            elmaskar: 20.0f64.to_radians(), // fidelity: upstream elevation_mask=20deg
            glomodear: 0,
            qzsmodear: if std::env::var("NO_QZSAR").is_ok() {
                0
            } else {
                1
            },
            thresar: 3.0,
            // variant gate ALPHAAR: upstream opt.alphaar — qf-table row index
            // (base conf alpha="10%" → 4; alpha_0p1 variant → 0)
            alphaar: std::env::var("ALPHAAR").ok().and_then(|v| v.parse().ok()).unwrap_or(4),
            thres_fix: 5.0,
            posvar_ar_gate: 0.0,
            maxinno: 30.0,
            minamb: 4,
            reassemble: if std::env::var("NO_SNDPASS").is_ok() {
                None
            } else {
                Some(&reasm_closure)
            },
        };
        let nx_dbg = eng.layout.nx();
        let pre_x0 = eng.x.first().copied().unwrap_or(0.0);
        let pre_p0 = eng.p.first().copied().unwrap_or(0.0);
        let nobs = inp.obs.len();
        // variant gate REGULARLY: upstream opt->regularly periodic filter reset
        // (#264 — rnx2rtkp_regularly.toml reset_interval=600). fidelity: zero
        // all states, emit a Single-quality epoch, skip the measurement update;
        // the re-init paths (x==0 detection) rebuild the filter which must
        // re-converge — check_regularly_reset.py verifies >=4 resets/hour
        if let Ok(v) = std::env::var("REGULARLY") {
            if let Ok(interval) = v.parse::<i64>() {
                if interval > 0 {
                    let first_sec = *epochs.keys().next().unwrap_or(&0);
                    let elapsed = sec - first_sec;
                    if elapsed > 0 && elapsed % interval == 0 {
                        for x in eng.x.iter_mut() {
                            *x = 0.0;
                        }
                        for p in eng.p.iter_mut() {
                            *p = 0.0;
                        }
                        eprintln!("regularly reset filter, sec={}", sec);
                        out.push_str(&format!("{} {:.4} {:.4} {:.4} {} {:.2} {}\n", sec, last_valid[0], last_valid[1], last_valid[2], 5, 0.0, 0));
                        continue;
                    }
                }
            }
        }
        // fidelity: upstream iterative rejection ring — when the residual test
        // rejects rows AND chi-square is poor, restore the pre-epoch snapshot
        // and retry without the worst offender (one net update per epoch)
        if std::env::var("RETRY_RING").is_ok() {
            let snapshot = eng.clone();
            ppp_rtk_epoch(&mut eng, &inp);
            let rej = eng.last_rejected.clone();
            if !rej.is_empty() && eng.chisq > 1.0 {
                let mut counts: std::collections::HashMap<usize, usize> =
                    std::collections::HashMap::new();
                for (si, _fr) in &rej {
                    *counts.entry(*si).or_insert(0) += 1;
                }
                if let Some((&worst, _)) = counts.iter().max_by_key(|(_, c)| *c) {
                    // REF_RETRY: exclude the reference satellite instead —
                    // upstream MAXREF semantics retry with a new reference
                    let worst_sat = if std::env::var("REF_RETRY").is_ok() {
                        14usize
                    } else {
                        worst + 1
                    };
                    let saved_vsat: Vec<[bool; 2]> =
                        eng.ssat.iter().map(|ss| [ss.vsat[0], ss.vsat[1]]).collect();
                    eng = snapshot;
                    for (k, ss) in eng.ssat.iter_mut().enumerate() {
                        ss.vsat[0] = saved_vsat[k][0];
                        ss.vsat[1] = saved_vsat[k][1];
                    }
                    let inp2 = mrtk_ppprtk::engine::EpochInput {
                        adaptive_iono: inp.adaptive_iono,
                        forgetion: inp.forgetion,
                        afgainion: inp.afgainion,
                        elmaskhold: inp.elmaskhold,
                        varholdamb: inp.varholdamb,
                        partial_ar: inp.partial_ar,
                        dynamics: inp.dynamics,
                        time_gps_s: inp.time_gps_s,
                        sol_rr: inp.sol_rr,
                        obs: inp
                            .obs
                            .iter()
                            .filter(|o| o.sat as usize != worst_sat)
                            .cloned()
                            .collect(),
                        bias_obs: inp.bias_obs.clone(),
                        slip_obs: inp.slip_obs.clone(),
                        tropmapf_base: inp.tropmapf_base.clone(),
                        ddopt: inp.ddopt,
                        varerr: inp.varerr,
                        udion_params: inp.udion_params,
                        udbias_params: inp.udbias_params,
                        std2_trop: inp.std2_trop,
                        prn2_trop: inp.prn2_trop,
                        trop_estg: inp.trop_estg,
                        stats_tconstiono: inp.stats_tconstiono,
                        thresslip: inp.thresslip,
                        elmaskar: inp.elmaskar,
                        glomodear: inp.glomodear,
                        qzsmodear: inp.qzsmodear,
                        thresar: inp.thresar,
                        alphaar: inp.alphaar,
                        thres_fix: 5.0,
                        posvar_ar_gate: inp.posvar_ar_gate,
                        maxinno: inp.maxinno,
                        minamb: inp.minamb,
                        reassemble: None,
                    };
                    ppp_rtk_epoch(&mut eng, &inp2);
                }
            }
        } else {
            ppp_rtk_epoch(&mut eng, &inp);
        }
        if n_epochs < 3 {
            println!(
                "epoch dbg t={sec} nobs={nobs} pre_x0={pre_x0:.2} pre_p0={pre_p0:.3e} stat={} ns={} nx={nx_dbg}",
                eng.sol.stat, eng.sol.ns
            );
        }
        // IONO_T=<unix>: dump slant iono estimation states per satellite at the
        // target epoch for the upstream $ION comparison (12-24 vertical audit)
        if let Ok(w) = std::env::var("IONO_T") {
            let scan_mode = w == "scan";
            let t0 = w.parse::<f64>().unwrap_or(f64::NAN);
            if (scan_mode || t0.is_finite())
                && ((sec as f64 - t0).abs() < 0.5 || (scan_mode && sec % 300 == 0))
            {
                    let layout = &eng.layout;
                    let mut rows: Vec<(usize, f64)> = Vec::new();
                    for si in 0..eng.ssat.len() {
                        if eng.ssat[si].vsat.iter().any(|&v| v) || eng.ssat[si].el > 0.0 {
                            let ii = layout.ii(si + 1);
                            if ii < eng.x.len() {
                                rows.push((si + 1, eng.x[ii]));
                            }
                        }
                    }
                    rows.sort_by_key(|(sat, _)| *sat);
                    for (sat, val) in rows {
                        eprintln!("ionoest t{sec} sat{} {:.6}", sat, val);
                    }
                    // fix-flag spectrum — upstream $SAT fix column comparison
                    for (si, ss) in eng.ssat.iter().enumerate() {
                        if ss.vsat.iter().any(|&v| v) {
                            eprintln!(
                                "fixflags t{sec} sat{} f{}",
                                si + 1,
                                ss.fix.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("")
                            );
                        }
                    }
            }
        }
        if std::env::var("COV_DEBUG").is_ok() && n_epochs.is_multiple_of(20) {
            let layout = &eng.layout;
            let ib = layout.ib(25, 0); // sat26 f0
            let ii = layout.ii(25); // sat26 iono slot
            let nx = layout.nx();
            println!(
                "cov ep{} x0={:.2} p00={:.3e} p_bias26={:.3e} p_iono0={:.3e} x_bias26={:.2}",
                n_epochs,
                eng.x[0],
                eng.p[0],
                eng.p[ib + ib * nx],
                eng.p[ii + ii * nx],
                eng.x[ib]
            );
        }
        if n_epochs == 5 {
            let layout = &eng.layout;
            let nr = layout.nr();
            let nb_nonzero = (nr..eng.layout.nx()).filter(|&i| eng.x[i] != 0.0).count();
            let ni_nonzero = (layout.np..layout.np + layout.ni)
                .filter(|&i| eng.x[i] != 0.0)
                .count();
            println!("probe ep5: bias states nonzero {nb_nonzero} iono nonzero {ni_nonzero} trop zwd {:.4}", eng.x[layout.it()]);
            for &sat in &[26i32, 29] {
                let si = (sat - 1) as usize;
                for f in 0..2usize {
                    let ib = eng.layout.ib(si, f);
                    println!(
                        "  sat{sat} f{f} ib={ib} x={:.4}",
                        eng.x.get(ib).copied().unwrap_or(0.0)
                    );
                }
            }
        }
        // fidelity: upstream resilience watchdogs (positioning.clas.resilience):
        // float_count=15 — consecutive FLOAT epochs beyond the threshold reset
        // the filter; kinematic mode zeroes ALL states (they re-initialize from
        // the measurement chain next epoch). this is the structural mechanism
        // that prevents pre-convergence divergence — without it estimation
        // errors compound unbounded (ledger: 6->247m drift). SOLQ_NONE also
        // resets (upstream resets states on failure).
        if eng.sol.stat == SOLQ_FLOAT {
            float_count += 1;
        } else if eng.sol.stat == SOLQ_FIX {
            float_count = 0;
        }
        // fidelity: upstream's floatcnt option never loads (trace: unknown
        // legacy key misc-floatcnt) — opt->floatcnt stays 0 and the 15-float
        // reset never fires upstream. default therefore OFF; WATCHDOG=1
        // re-enables the cascade for ablation only. SOLQ_NONE failure reset
        // remains upstream-faithful below
        let no_reset = std::env::var("WATCHDOG").is_err();
        // fidelity split: SOLQ_NONE failure reset is upstream-real (dynamics
        // zeroes x on failed epochs); float_count>=15 is the non-existent
        // upstream cascade — gated off by default
        if (!no_reset && float_count >= 15) || eng.sol.stat == 0 {
            // fidelity: upstream zeroes x only — the covariance stays; states
            // re-initialize through the x==0 detection paths (udpos/udbias/
            // udiono) which set both value and variance
            for v in eng.x.iter_mut() {
                *v = 0.0;
            }
            float_count = 0;
            n_resets += 1;
        }
        if std::env::var("ARTL_DEBUG").is_ok() {
            eprintln!(
                "artl t={:.0} stat={} ratio={:.2} fc={} resets={}",
                t, eng.sol.stat, eng.sol.ratio, float_count, n_resets
            );
        }
        if std::env::var("SYSROWDBG").is_ok() && n_epochs % 100 == 50 {
            eprintln!("sysrow ep{} {:?}", n_epochs, sysrows);
        }
        n_epochs += 1;
        match eng.sol.stat {
            SOLQ_FIX => n_fixed += 1,
            SOLQ_FLOAT => n_float += 1,
            _ => {}
        }
        if eng.sol.stat == SOLQ_FIX || eng.sol.stat == SOLQ_FLOAT {
            let x = &eng.x;
            // fidelity: upstream writes sol.rr which persists across reset
            // epochs — a zeroed filter state must not reach the output as an
            // earth-centre garbage position (hold the last valid coordinate)
            let norm = (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt();
            if norm > 6.0e6 && norm < 7.0e6 {
                last_valid = [x[0], x[1], x[2]];
            }
            let (ox, oy, oz) = if norm > 6.0e6 && norm < 7.0e6 {
                (x[0], x[1], x[2])
            } else {
                (last_valid[0], last_valid[1], last_valid[2])
            };
            // column 7: satellite count — upstream GGA nsat semantics for the
            // snrmask check family (additive: cmp_upstream/pos2nmea ignore or
            // consume it optionally)
            out.push_str(&format!(
                "{} {:.4} {:.4} {:.4} {} {:.2} {}\n",
                sec, ox, oy, oz, eng.sol.stat, eng.sol.ratio, eng.sol.ns
            ));
            // fidelity: upstream $SAT solution-status records (mrtk_rtkpos.c
            // fp_stat) — the check_vrs_qzs_freq.py family reads id/freq/vsat/fix
            // (fields 3/4/9/11). deviations on record: az and resp/resc are not
            // tracked per-satellite in the engine (0.0 written — the checks do
            // not read them); week/tow use the continuous harness time scale.
            {
                let week = ((sec - 315964800) / 604800) as i32;
                let tow = (sec - 315964800) as f64 - week as f64 * 604800.0;
                for o in epobs.iter() {
                    let si = (o.sat - 1) as usize;
                    if si >= eng.ssat.len() {
                        continue;
                    }
                    let ss = &eng.ssat[si];
                    let Some((osys, oprn)) = mrtk_io::sig::satno2sysprn(o.sat) else {
                        continue;
                    };
                    let sysch = match osys {
                        mrtk_io::NavSys::Gps => 'G',
                        mrtk_io::NavSys::Glo => 'R',
                        mrtk_io::NavSys::Gal => 'E',
                        mrtk_io::NavSys::Cmp => 'C',
                        mrtk_io::NavSys::Qzs => 'J',
                        _ => '?',
                    };
                    let id = format!("{}{:02}", sysch, oprn);
                    for f in 0..3usize {
                        if o.p.get(f).copied().unwrap_or(0.0) == 0.0
                            && o.l.get(f).copied().unwrap_or(0.0) == 0.0
                        {
                            continue;
                        }
                        let vsat = if f < ss.vsat.len() && ss.vsat[f] { 1 } else { 0 };
                        let fix = if f < ss.fix.len() { ss.fix[f] } else { 0 };
                        let snr = o.snr.get(f).copied().unwrap_or(0.0);
                        let lock = if f < ss.lock.len() { ss.lock[f] } else { 0 };
                        let slip = if f < ss.slip.len() { ss.slip[f] & 3 } else { 0 };
                        let outc = if f < ss.outc.len() { ss.outc[f] } else { 0 };
                        let cc = o.code.get(f).copied().unwrap_or(0);
                        let c1 = ((cc >> 8) & 0xff) as u8 as char;
                        let c2 = (cc & 0xff) as u8 as char;
                        statout.push_str(&format!(
                            "$SAT,{},{:.3},{},{},{:.1},{:.1},{:.4},{:.4},{},{:.1},{},{},{},{},{},{},{}{}\n",
                            week, tow, id, f + 1, 0.0, ss.el.to_degrees(), 0.0, 0.0,
                            vsat, snr, fix, slip, lock, outc, 0, 0, c1, c2
                        ));
                    }
                }
            }
            if std::env::var("IONO_DUMP").is_ok() {
                // iono state trajectory per satellite — unified-theory test:
                // upstream residuals stay within ±0.01m all run
                for sat in [2usize, 4, 8, 16, 27] {
                    let ii = eng.layout.ii(sat);
                    if ii < eng.x.len() && eng.x[ii] != 0.0 {
                        let var = eng.p[ii + ii * eng.x.len()];
                        eprintln!(
                            "ionst t={} sat{} iono={:+.4} std={:.4}",
                            sec,
                            sat,
                            eng.x[ii],
                            var.sqrt()
                        );
                    }
                }
            }
        }
    }
    println!("epochs run: {n_epochs} fixed: {n_fixed} float: {n_float} resets: {n_resets}");
    println!("corrmeas success per sat: {:?}", succ_map);
    println!("drops: corr={drop_corr} grid={drop_grid} series={drop_series} biasage={drop_biasage} iono={drop_iono} consistent={drop_consistent} nsat={drop_nsat}");
    println!("fail per sat: {:?}", fail_map);
    // A3 type5/SPP fallback (12-27): epochs where the PPP-RTK filter produced
    // no FIX/FLOAT row — startup before corrections mature, plus any chain-skip
    // path — emit an SPP single-point position (quality marker 5) instead of
    // nothing. closes the missing-epochs startup coverage gap and mirrors the
    // upstream warmup output shape (type5x60). post-pass merge keeps the rows
    // time-ordered regardless of which loop path skipped the epoch
    {
        let mut have: std::collections::HashSet<i64> = std::collections::HashSet::new();
        for line in out.lines() {
            if let Some(ws) = line.split_whitespace().next() {
                if let Ok(v) = ws.parse::<i64>() {
                    have.insert(v);
                }
            }
        }
        let mut rows: Vec<(i64, String)> = out
            .lines()
            .map(|l| (l.split_whitespace().next().and_then(|w| w.parse().ok()).unwrap_or(0), l.to_string()))
            .collect();
        let mut n_fb = 0usize;
        for (&sec, epobs) in epochs.iter() {
            if have.contains(&sec) {
                continue;
            }
            // TSTEP fidelity: off-grid epochs produce no output at all in
            // upstream -ti mode — the fallback must not resurrect them
            // TE fidelity: off-window epochs produce no output either — the
            // fallback must respect the same window as the main loop
            if let Ok(v) = std::env::var("TE") {
                if let Ok(span) = v.parse::<i64>() {
                    let first_sec = *epochs.keys().next().unwrap_or(&0);
                    if sec - first_sec >= span {
                        continue;
                    }
                }
            }
            let tstep: i64 = std::env::var("TSTEP")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(1);
            if tstep > 1 {
                let first_sec = *epochs.keys().next().unwrap_or(&0);
                if (sec - first_sec) % tstep != 0 {
                    continue;
                }
            }
            let mut spobs: Vec<mrtk_spp::SppObs> = Vec::new();
            for o in epobs.iter() {
                if o.p[0] == 0.0 {
                    continue;
                }
                let Some((osys, _)) = mrtk_io::sig::satno2sysprn(o.sat) else {
                    continue;
                };
                let nsys = match osys {
                    mrtk_io::NavSys::Gps => NavSys::Gps,
                    mrtk_io::NavSys::Glo => NavSys::Glo,
                    mrtk_io::NavSys::Gal => NavSys::Gal,
                    mrtk_io::NavSys::Qzs => NavSys::Qzs,
                    mrtk_io::NavSys::Cmp => NavSys::Cmp,
                    _ => continue,
                };
                spobs.push(mrtk_spp::SppObs {
                    time: o.time,
                    sat: o.sat,
                    sys: nsys,
                    p: o.p[0],
                    snr: o.snr[0],
                    p2: o.p.get(1).copied().unwrap_or(0.0),
                });
            }
            if spobs.len() >= 5 {
                if let Some(sol) =
                    mrtk_spp::pntpos_with_init(&spobs, &nav, &spp_opt, &ion_gps, &mut x0_spp)
                {
                    rows.push((
                        sec,
                        format!("{} {:.4} {:.4} {:.4} {} {:.2}", sec, sol.rr[0], sol.rr[1], sol.rr[2], 5, 0.0),
                    ));
                    n_fb += 1;
                }
            }
        }
        rows.sort_by_key(|(k, _)| *k);
        out = rows.into_iter().map(|(_, l)| l).collect::<Vec<_>>().join("\n") + "\n";
        eprintln!("spp-fallback rows: {}", n_fb);
    }
    println!("--- positions (first 10):");
    for line in out.lines().take(10) {
        println!("{line}");
    }
    // OUTPOS/OUTSTAT: per-run output paths — concurrent variant measurements
    // must not clobber the shared default
    let pospath = std::env::var("OUTPOS").unwrap_or_else(|_| "/tmp/ppprtk_full.pos".to_string());
    let statpath = std::env::var("OUTSTAT").unwrap_or_else(|_| "/tmp/ppprtk_full.stat".to_string());
    std::fs::write(&pospath, &out).unwrap();
    std::fs::write(&statpath, &statout).unwrap();
    println!("positions written: {} epochs", out.lines().count());
    if std::env::var("NMSGDUMP").is_ok() {
        eprintln!(
            "nmsg: {:?} frame_idx={} newest_clock={:.0}",
            ch.nmsg,
            frame_idx,
            ch.bank
                .clocks
                .iter()
                .filter(|e| e.in_use)
                .map(|e| e.time_gps_s)
                .fold(0.0f64, f64::max)
        );
    }
}

fn ddopt_copy(d: &DdresOpt) -> DdresOpt {
    DdresOpt {
        nf: d.nf,
        iono_est: d.iono_est,
        trop_est: d.trop_est,
        trop_estg: d.trop_estg,
        glomodear: d.glomodear,
        qzsmodear: d.qzsmodear,
        lam_carr0: d.lam_carr0,
        elmaskar: d.elmaskar,
    }
}
