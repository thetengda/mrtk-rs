//! rtksvr P1 — file-stream replay → engine → pos output (SPP proof-of-concept).
//! upstream rtkrcv semantics: frames consumed in stream order, paced by
//! playback speed; the engine sees epochs as they "arrive" — not pre-loaded.
//! usage: rtkrun  (env: DATA_DIR/BNX_FILE/NAV_FILE/SPEED/OUTPOS — SPEED=0 unpaced)

use mrtk_stream::replay::{BnxReplay, ReplayFrame};

fn main() {
    let dir = std::env::var("DATA_DIR").unwrap_or_else(|_| ".".into());
    let bnx = std::env::var("BNX_FILE").unwrap_or_else(|_| "0627239Q.bnx".into());
    let navf = std::env::var("NAV_FILE").unwrap_or_else(|_| "sept_2019239.nav".into());
    let speed: f64 = std::env::var("SPEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0);
    let outpos = std::env::var("OUTPOS").unwrap_or_else(|_| "/tmp/rtkrun.pos".into());

    let buf = std::fs::read(format!("{dir}/{bnx}")).expect("bnx read");
    let nav = mrtk_io::rinex_nav::read_rinex_nav(std::path::Path::new(&format!("{dir}/{navf}")))
        .expect("nav read");

    let mut replay = BnxReplay::new(&buf, if speed > 0.0 { speed } else { 1.0 });
    replay.paced = speed > 0.0;

    let mut out = String::new();
    let mut epochs: std::collections::BTreeMap<i64, Vec<mrtk_io::rinex_obs::Obs>> =
        std::collections::BTreeMap::new();
    let mut cur_sec: i64 = -1;
    let mut nsolve = 0usize;
    let mut nep = 0usize;

    let solve_epoch =
        |sec: i64, ep: &Vec<mrtk_io::rinex_obs::Obs>, out: &mut String, nsolve: &mut usize| {
            let spobs: Vec<mrtk_spp::SppObs> = ep
                .iter()
                .filter(|o| o.p[0] != 0.0)
                .filter_map(|o| {
                    mrtk_io::sig::satno2sysprn(o.sat).map(|(sys, _)| mrtk_spp::SppObs {
                        time: o.time,
                        sat: o.sat,
                        sys,
                        p: o.p[0],
                        code: 0,
                        code2: 0,
                        p2: 0.0,
                        snr: o.snr[0],
                        snr2: o.snr[1],
                        freq2_idx: 1,
                        l: o.l[0],
                        d: o.d[0],
                        lli: o.lli[0],
                    })
                })
                .collect();
            if spobs.len() < 4 {
                return;
            }
            if let Some(sol) =
                mrtk_spp::pntpos(&spobs, &nav, &mrtk_spp::SppOptions::default(), &nav.ion_gps)
            {
                *nsolve += 1;
                out.push_str(&format!(
                    "{} {:14.4} {:14.4} {:14.4} 5 {:2}\n",
                    sec,
                    sol.rr[0],
                    sol.rr[1],
                    sol.rr[2],
                    spobs.len()
                ));
            }
        };

    for frame in &mut replay {
        if let ReplayFrame::Obs { epoch, .. } = frame {
            for o in mrtk_rcv::binex::bnx_epoch_to_obs(&epoch) {
                let sec = o.time.sec;
                if cur_sec >= 0 && sec != cur_sec {
                    if let Some(ep) = epochs.remove(&cur_sec) {
                        nep += 1;
                        solve_epoch(cur_sec, &ep, &mut out, &mut nsolve);
                    }
                    epochs.clear();
                }
                cur_sec = sec;
                epochs.entry(sec).or_default().push(o);
            }
        }
    }
    if let Some((&sec, ep)) = epochs.iter().next() {
        solve_epoch(sec, ep, &mut out, &mut nsolve);
    }
    std::fs::write(&outpos, &out).expect("pos write");
    eprintln!("rtkrun: epochs={nep} solved={nsolve} → {outpos}");
}
