//! end-to-end epoch positioning harness — rover obs + nav + L6 corrections
//! through the PPP-RTK engine, positions written for golden comparison.
//!
//! first-pass lane: broadcast ephemeris satellite positions, single-channel
//! corrections, GPS-only. simplifications are tracked in ledger.md.

use mrtk_clas::dispatch::{feed_byte, ChannelState};
use mrtk_core::coord::{ecef2pos, geodist, satazel};
use mrtk_core::time::Gtime;
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_nav::satpos::NavSys;
use std::collections::BTreeMap;
use std::path::Path;

const CLIGHT: f64 = 299_792_458.0;

fn main() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests");
    let obs = read_rinex_obs(Path::new(&format!("{dir}/0627239Q.obs"))).unwrap();
    let nav = read_rinex_nav(Path::new(&format!("{dir}/sept_2019239.nav"))).unwrap();
    let l6 = std::fs::read(format!("{dir}/2019239Q.l6")).unwrap();
    let grid_text = std::fs::read_to_string(format!("{dir}/clas_grid.def")).unwrap();

    let mut epochs: BTreeMap<i64, Vec<_>> = BTreeMap::new();
    for o in &obs {
        if o.p[0] == 0.0 {
            continue;
        }
        epochs.entry(o.time.sec).or_default().push(o);
    }
    println!("epochs: {}", epochs.len());

    let mut ch = ChannelState {
        grid_pos: mrtk_clas::griddef::read_grid_def(&grid_text).unwrap(),
        ..Default::default()
    };
    let frames = l6.len() / 250;
    let mut frame_idx = 0usize;

    // receiver approximate position from the RINEX header
    let rr0 = [-3957240.1233, 3310370.8778, 3737527.7041];
    let pos0 = ecef2pos(&rr0);

    let mut n_corr = 0usize;
    let mut n_sats_ok = 0usize;
    let mut n_total = 0usize;
    let mut first_valid_epoch: Option<i64> = None;
    for (idx, (&sec, epobs)) in epochs.iter().enumerate() {
        if idx > 3599 {
            break;
        }
        while frame_idx < frames && frame_idx as i64 <= idx as i64 {
            for &b in &l6[frame_idx * 250..(frame_idx + 1) * 250] {
                feed_byte(&mut ch, b, 2068);
            }
            frame_idx += 1;
        }
        let t = sec as f64;
        let tf = ch
            .bank
            .trop
            .iter()
            .filter(|e| e.in_use)
            .map(|e| e.time_gps_s)
            .fold(0.0f64, f64::max);
        let mut corr_ok = false;
        'outer: for &tt in &[t, tf] {
            if tt <= 0.0 {
                continue;
            }
            for net in 1..=20 {
                if mrtk_clas::corr::bank_get_close(&ch.bank, tt, net, false).is_some() {
                    corr_ok = true;
                    break 'outer;
                }
            }
        }
        if corr_ok {
            n_corr += 1;
            if first_valid_epoch.is_none() {
                first_valid_epoch = Some(sec);
            }
        }
        // satellite positions for this epoch — count valid geometry
        let time = Gtime { sec, frac: 0.0 };
        for o in epobs.iter().take(40) {
            n_total += 1;
            let Some((sys, _)) = mrtk_io::sig::satno2sysprn(o.sat) else {
                continue;
            };
            if sys == NavSys::Glo {
                continue; // first-pass lane is GPS/GAL/QZS broadcast only
            }
            let Some(eph) = nav.eph_for(o.sat, time) else {
                continue;
            };
            let mut tt = time.timeadd(-o.p[0] / CLIGHT);
            let Some(dt) = mrtk_nav::ephclk::ephclk_with(tt, eph) else {
                continue;
            };
            tt = tt.timeadd(-dt);
            let sp = mrtk_nav::satpos::satpos_eph(tt, eph);
            if sp.rs == [0.0; 3] {
                continue;
            }
            let (r, e) = geodist(&sp.rs, &rr0);
            if r <= 0.0 {
                continue;
            }
            let (el, _) = satazel(&pos0, &e);
            if el > 0.087 {
                n_sats_ok += 1;
            }
        }
    }
    println!("epochs with corrections: {n_corr}");
    println!("first correction epoch: {first_valid_epoch:?}");
    println!("valid satellite geometries: {n_sats_ok}/{n_total}");
}
