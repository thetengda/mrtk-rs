use mrtk_core::coord::{ecef2pos, CLIGHT};
use mrtk_io::clk::read_clk;
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_io::sp3::read_sp3;
use mrtk_nav::peph::{pephclk, pephpos, Peph};
use mrtk_ppp::ppp::{ppp_epoch, Ppp, PppOptions};
use mrtk_spp::{pntpos, SppObs, SppOptions};
use std::collections::BTreeMap;
use std::path::Path;

fn main() {
    let obs = read_rinex_obs(Path::new("/home/ubuntu/pppwork/ECJ02_26050100_01H.obs")).unwrap();
    let sp3 = read_sp3(Path::new(
        "/home/ubuntu/pppwork/COD0MGXFIN_20261210000_01D_05M_ORB.SP3",
    ))
    .unwrap();
    let clk = read_clk(Path::new(
        "/home/ubuntu/pppwork/COD0MGXFIN_20261210000_01D_30S_CLK.CLK",
    ))
    .unwrap();
    let nav = read_rinex_nav(Path::new(
        "/home/ubuntu/pppwork/BRDM00DLR_S_20261210000_01D_MN.rnx",
    ))
    .unwrap();
    // group precise ephemeris per satellite
    let mut peps: BTreeMap<i32, Vec<Peph>> = BTreeMap::new();
    for p in &sp3 {
        peps.entry(p.sat).or_default().push(*p);
    }
    // merge CLK records into Peph-like per-sat vectors (clock only)
    let mut pclks: BTreeMap<i32, Vec<Peph>> = BTreeMap::new();
    for c in &clk {
        pclks.entry(c.sat).or_default().push(Peph {
            time: c.time,
            sat: c.sat,
            pos: [0.0; 3],
            clock: Some(c.clock),
            std: [0.0, 0.0, 0.0, (c.std / mrtk_core::coord::CLIGHT) as f32],
        });
    }
    // group obs by epoch
    let mut epochs: BTreeMap<(i64, i64), Vec<_>> = BTreeMap::new();
    for o in &obs {
        epochs
            .entry((o.time.sec, (o.time.frac * 1e6) as i64))
            .or_default()
            .push(o);
    }
    let mut ppp = Ppp::new(PppOptions::default());
    let opt = SppOptions::default();
    let mut last_time: Option<mrtk_core::time::Gtime> = None;
    let mut prev_sol: Option<([f64; 3], f64)> = None;
    println!("# tow lat lon h q nsat");
    let mut _cnt = 0;
    let mut _n = 0;
    for (_k, ep) in epochs.iter() {
        _n += 1;
        if std::env::var("PPP_DEBUG_V").is_ok() && _n > 2 {
            break;
        }
        _cnt += 1;
        if std::env::var("PPP_DEBUG").is_ok() && _cnt > 2 {
            break;
        }
        // gps-only
        let gps: Vec<_> = ep
            .iter()
            .filter(|o| o.sat >= 1 && o.sat <= 32)
            .copied()
            .collect();
        if gps.len() < 4 {
            continue;
        }
        // precise positions/clocks per satellite
        let mut rs = Vec::new();
        let mut dts = Vec::new();
        let mut used: Vec<_> = Vec::new();
        for o in &gps {
            // fidelity: satposs transmission-time chain — broadcast ephemeris
            // clock is required even for precise orbits (mrtk_eph.c:1129-1139)
            let Some(pe) = peps.get(&o.sat) else { continue };
            let pr = if o.p[0] != 0.0 { o.p[0] } else { o.p[1] };
            if pr == 0.0 {
                continue;
            }
            let mut t_tx = o.time.timeadd(-pr / mrtk_core::coord::CLIGHT);
            let Some(eph) = nav.eph_for(o.sat, t_tx) else {
                continue;
            };
            let Some(bdt) = mrtk_nav::ephclk::ephclk_with(t_tx, eph) else {
                continue;
            };
            t_tx = t_tx.timeadd(-bdt);
            let Some((r, d, _vare, _varc)) = pephpos(t_tx, pe) else {
                continue;
            };
            // clock: prefer CLK file, fallback embedded
            let dclk = if let Some(pc) = pclks.get(&o.sat) {
                pephclk(t_tx, pc, 0.0).map(|(d2, _v)| d2).unwrap_or(d)
            } else {
                d
            };
            rs.push(r);
            if std::env::var("PPP_DUMP_AT")
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                == Some(_n)
            {
                eprintln!(
                    "satpos sat{} rs={:.3} {:.3} {:.3} dtsm={:.3}",
                    o.sat,
                    r[0],
                    r[1],
                    r[2],
                    dclk * CLIGHT
                );
            }
            // fidelity: peph2pos relativistic correction — dts -= 2·r·v/c² with satellite
            // velocity from 1ms finite difference of the precise orbit
            let t_tx2 = t_tx.timeadd(1e-3);
            let Some((r2, ..)) = pephpos(t_tx2, pe) else {
                continue;
            };
            let vel = [
                (r2[0] - r[0]) / 1e-3,
                (r2[1] - r[1]) / 1e-3,
                (r2[2] - r[2]) / 1e-3,
            ];
            let relcorr = 2.0 * (r[0] * vel[0] + r[1] * vel[1] + r[2] * vel[2]) / (CLIGHT * CLIGHT);
            dts.push(dclk - relcorr);
            used.push(*o);
        }
        if used.len() < 4 {
            continue;
        }
        // spp for initial position
        let spobs: Vec<SppObs> = used
            .iter()
            .filter(|o| o.p[0] != 0.0)
            .map(|o| SppObs {
                time: o.time,
                sat: o.sat,
                sys: mrtk_nav::satpos::NavSys::Gps,
                p: o.p[0],
                snr: o.snr[0],
            })
            .collect();
        let Some(spp) = pntpos(&spobs, &nav, &opt, &nav.ion_gps) else {
            continue;
        };
        // fidelity: upstream udpos_ppp reads rtk->sol.rr — the previous epoch's converged PPP
        // solution once available, not a fresh noisy broadcast-SPP each epoch
        // position seeds from previous converged PPP epoch (upstream sol.rr semantics);
        // clock from per-epoch broadcast-SPP: it carries the receiver clock drift (~150 m/s here)
        // which a stale seed would leak into every prefit residual and trip the rejection gate
        let (rr0, dtr0) = match prev_sol {
            Some((pr, _pd)) => (pr, spp.dtr[0]),
            None => (spp.rr, spp.dtr[0]),
        };
        let time = used[0].time;
        if let Some(lt) = last_time {
            ppp.tt = (time.sec - lt.sec) as f64 + (time.frac - lt.frac);
        }
        if let Some(rr) = ppp_epoch(&mut ppp, time, &used, &rs, &dts, &rr0, dtr0) {
            last_time = Some(time);
            prev_sol = Some((rr, ppp.x[mrtk_ppp::ppp::ic()]));
            if let Ok(target) = std::env::var("PPP_DUMP_AT") {
                if _n == target.parse::<usize>().unwrap_or(0) {
                    for o in &used {
                        let s = o.sat as usize;
                        eprintln!(
                            "st sat{:2} ztd={:.4} ion={:+.4} b1={:+.4} b2={:+.4}",
                            o.sat,
                            ppp.x[mrtk_ppp::ppp::it()],
                            ppp.x[mrtk_ppp::ppp::ii(o.sat)],
                            ppp.x[mrtk_ppp::ppp::ib(o.sat, 0)],
                            ppp.x[mrtk_ppp::ppp::ib(o.sat, 1)]
                        );
                        let _ = s;
                    }
                    eprintln!(
                        "st pos={:.4} {:.4} {:.4} clk={:.3}",
                        ppp.x[0],
                        ppp.x[1],
                        ppp.x[2],
                        ppp.x[mrtk_ppp::ppp::ic()]
                    );
                }
            }
            let pos = ecef2pos(&rr);
            let (_w, tow) = time.time2gpst();
            println!(
                "{:.1} {:.9} {:.9} {:.4} {} {}",
                tow,
                pos[0].to_degrees(),
                pos[1].to_degrees(),
                pos[2],
                5,
                used.len()
            );
        }
    }
}
