//! epoch-wise integration harness — drives the correction chain with real
//! rover obs epochs synchronized against the L6 stream.

use mrtk_clas::dispatch::{feed_byte, ChannelState};
use mrtk_io::rinex_obs::read_rinex_obs;
use std::collections::BTreeMap;
use std::path::Path;

fn main() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests");
    let obs = read_rinex_obs(Path::new(&format!("{dir}/0627239Q.obs"))).unwrap();
    let l6 = std::fs::read(format!("{dir}/2019239Q.l6")).unwrap();
    let grid_text = std::fs::read_to_string(format!("{dir}/clas_grid.def")).unwrap();

    let mut epochs: BTreeMap<i64, Vec<_>> = BTreeMap::new();
    for o in &obs {
        epochs.entry(o.time.sec).or_default().push(o);
    }
    let first_obs_sec = *epochs.keys().next().unwrap();
    println!("rover epochs: {} first={first_obs_sec}", epochs.len());

    let mut ch = ChannelState {
        grid_pos: mrtk_clas::griddef::read_grid_def(&grid_text).unwrap(),
        ..Default::default()
    };
    let frames = l6.len() / 250;
    let mut frame_idx = 0usize;

    let mut epochs_with_corr = 0usize;
    let mut epochs_total = 0usize;
    let mut net_hist: BTreeMap<i32, usize> = BTreeMap::new();
    for (idx, (&sec, epobs)) in epochs.iter().enumerate() {
        if idx > 3599 {
            break;
        }
        epochs_total += 1;
        if (sec as f64 - 315964800.0 + 18.0) < 1250959705.0 {
            epochs_total -= 1;
            continue;
        } // skip pre-correction era
        while frame_idx < frames && frame_idx as i64 <= idx as i64 {
            for &b in &l6[frame_idx * 250..(frame_idx + 1) * 250] {
                feed_byte(&mut ch, b, 2068);
            }
            frame_idx += 1;
        }
        // bank entries are unix-scale gtime after the timebase fix — direct use
        let t = sec as f64;
        // fidelity: ppp_rtk_pos two-level retrieval — obs time first, then the
        // l6 stream time as fallback when the message flow is slightly ahead
        let t_fallback = ch
            .bank
            .trop
            .iter()
            .filter(|e| e.in_use)
            .map(|e| e.time_gps_s)
            .fold(0.0f64, f64::max);
        let mut hit = false;
        'outer: for &tt in &[t, t_fallback] {
            if tt <= 0.0 {
                continue;
            }
            for net in 1..=20 {
                if mrtk_clas::corr::bank_get_close(&ch.bank, tt, net, false).is_some() {
                    hit = true;
                    *net_hist.entry(net).or_default() += 1;
                    break 'outer;
                }
            }
        }
        if hit {
            epochs_with_corr += 1;
        }
        let _ = epobs;
    }
    println!("epochs with corrections: {epochs_with_corr}/{epochs_total}");
    println!("network coverage: {net_hist:?}");
}
