use mrtk_core::coord::{ecef2pos, CLIGHT};
use mrtk_io::clk::read_clk;
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_io::sp3::read_sp3;
use mrtk_nav::peph::{pephclk, pephpos, Peph};
use mrtk_ppp::ppp::{ppp_epoch, Ppp, PppOptions};
use mrtk_spp::{pntpos, pntpos_ext, SatData, SppObs, SppOptions};
use std::collections::BTreeMap;
use std::path::Path;

/// minimal iterative weighted-LSQ position+clock solution on precise orbits/clocks.
/// fidelity: upstream uses full pntpos with precise ephemeris for the PPP seed — this is the
/// same chain minus atmospheric corrections (decimetre-level, absorbed by the filter seed anyway)
#[allow(dead_code)]
fn lsq_seed(
    obs: &[&mrtk_io::rinex_obs::Obs],
    rs: &[[f64; 3]],
    dts: &[f64],
    rr0: &[f64; 3],
) -> Option<([f64; 3], f64)> {
    use mrtk_core::coord::CLIGHT;
    let mut x = [rr0[0], rr0[1], rr0[2], 0.0];
    for _ in 0..8 {
        let mut ata = [[0.0f64; 4]; 4];
        let mut atv = [0.0f64; 4];
        let mut nused = 0;
        for (i, o) in obs.iter().enumerate() {
            if o.p[0] == 0.0 {
                continue;
            }
            let dx = [rs[i][0] - x[0], rs[i][1] - x[1], rs[i][2] - x[2]];
            let rng = (dx[0] * dx[0] + dx[1] * dx[1] + dx[2] * dx[2]).sqrt();
            if rng == 0.0 {
                continue;
            }
            let e = [dx[0] / rng, dx[1] / rng, dx[2] / rng];
            let v = o.p[0] - (rng + x[3] - CLIGHT * dts[i]);
            let h = [-e[0], -e[1], -e[2], 1.0];
            // simple elevation weighting
            let up = dx[2] / rng;
            let w = 1.0f64 / ((0.3f64 * 0.3) / (up.abs() + 0.3)).max(0.09);
            for a in 0..4 {
                for b in 0..4 {
                    ata[a][b] += h[a] * h[b] * w;
                }
                atv[a] += h[a] * v * w;
            }
            nused += 1;
        }
        if nused < 4 {
            return None;
        }
        // solve 4x4 by gaussian elimination
        let mut a = ata;
        let mut b = atv;
        for c in 0..4 {
            let mut piv = c;
            for r2 in (c + 1)..4 {
                if a[r2][c].abs() > a[piv][c].abs() {
                    piv = r2;
                }
            }
            if a[piv][c].abs() < 1e-12 {
                return None;
            }
            a.swap(c, piv);
            b.swap(c, piv);
            for r2 in (c + 1)..4 {
                let f = a[r2][c] / a[c][c];
                for c2 in c..4 {
                    a[r2][c2] -= f * a[c][c2];
                }
                b[r2] -= f * b[c];
            }
        }
        let mut dx = [0.0f64; 4];
        for c in (0..4).rev() {
            let mut acc = b[c];
            for c2 in (c + 1)..4 {
                acc -= a[c][c2] * dx[c2];
            }
            dx[c] = acc / a[c][c];
        }
        for i in 0..4 {
            x[i] += dx[i];
        }
        if dx.iter().map(|d| d.abs()).fold(0.0, f64::max) < 1e-4 {
            break;
        }
    }
    Some(([x[0], x[1], x[2]], x[3]))
}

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
    let mut clk_epochs: Vec<_> = clk.iter().map(|c| c.time).collect();
    clk_epochs.sort_by(|a, b| a.sec.cmp(&b.sec).then_with(|| a.frac.total_cmp(&b.frac)));
    clk_epochs.dedup();
    let mut pclks: BTreeMap<i32, Vec<Peph>> = BTreeMap::new();
    for c in &clk {
        pclks.entry(c.sat).or_default().push(Peph {
            time: c.time,
            sat: c.sat,
            pos: [0.0; 3],
            clock: Some(c.clock),
            std: [0.0, 0.0, 0.0, c.std as f32],
            vel: [0.0; 4],
            vst: [0.0; 4],
        });
    }
    for rows in pclks.values_mut() {
        mrtk_nav::peph::complete_clk_grid(rows, &clk_epochs);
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
    // fidelity: udsatcb/udsatpb — OSB values negated at load and converted ns->m so the
    // correction is a plain add in corr_meas
    let bia = mrtk_io::bias_sinex::read_bias_sinex(std::path::Path::new(
        "/home/ubuntu/pppwork/COD0MGXFIN_20261210000_01D_01D_OSB.BIA",
    ))
    .unwrap_or_default();
    // diagnostic: PPP_NOOSB disables OSB application entirely — required for the
    // float-vs-float comparison lane against the no-OSB upstream reference
    if std::env::var("PPP_NOOSB").is_err() {
        for b in &bia {
            let bm = -b.bias * mrtk_core::coord::CLIGHT / 1e9;
            if b.code1[0] == b'C' {
                ppp.osb_code.push((b.sat, b.code1, bm));
            } else if b.code1[0] == b'L' {
                ppp.osb_phase.push((b.sat, b.code1, bm));
            }
        }
    }
    eprintln!(
        "osb loaded: code={} phase={}",
        ppp.osb_code.len(),
        ppp.osb_phase.len()
    );
    let opt = SppOptions::default();
    let mut last_time: Option<mrtk_core::time::Gtime> = None;
    let mut prev_sol: Option<([f64; 3], f64)> = None;
    println!("# tow lat lon h q nsat");
    let mut _cnt = 0;
    let mut _n = 0;
    for ep in epochs.values() {
        _n += 1;
        if std::env::var("PPP_DEBUG_V").is_ok() && _n > 2 {
            break;
        }
        _cnt += 1;
        if std::env::var("PPP_DEBUG").is_ok() && _cnt > 2 {
            break;
        }
        // gps-only
        // multi-GNSS admission: every satellite in the numbering space — fidelity:
        // upstream navsys mask; the ECJ02 rinex carries G/R/E/C/J
        let gps: Vec<_> = ep
            .iter()
            .filter(|o| {
                if let Ok(mask) = std::env::var("PPP_SYSMASK") {
                    // ablation probe: system letters e.g. "G" "GR" "GE" — keeps GPS
                    // plus the listed non-GPS systems
                    let s = mrtk_nav::satpos::satsys(o.sat).0;
                    use mrtk_nav::satpos::NavSys;
                    (matches!(s, NavSys::Gps) && mask.contains('G'))
                        || (matches!(s, NavSys::Glo) && mask.contains('R'))
                        || (matches!(s, NavSys::Gal) && mask.contains('E'))
                        || (matches!(s, NavSys::Cmp) && mask.contains('C'))
                        || (matches!(s, NavSys::Qzs) && mask.contains('J'))
                } else if std::env::var("PPP_GPSONLY").is_ok() {
                    (1..=32).contains(&o.sat)
                } else {
                    o.sat >= 1 && o.sat as usize <= mrtk_ppp::ppp::MAXSAT
                }
            })
            .copied()
            .collect();
        if gps.len() < 4 {
            continue;
        }
        // precise positions/clocks per satellite
        let mut rs = Vec::new();
        let mut vels: Vec<[f64; 3]> = Vec::new();
        let mut dts = Vec::new();
        let mut var_rs = Vec::new();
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
            if std::env::var("PPP_PROBE").is_ok() && o.sat == 8 && _n == 1 {
                eprintln!("probe sat8 enter eval pe_len={}", pe.len());
            }
            // fidelity: upstream ephclk selects by teph (the OBSERVATION epoch), not
            // t_tx — at boundary epochs the 0.1s difference decides the 7200s MAXDTOE
            // gate (G08 epoch0 evidence: 7199.96 passes vs 7200.06 fails)
            let bdt = if let Some(eph) = nav.eph_for(o.sat, o.time) {
                let Some(b) = mrtk_nav::ephclk::ephclk_with(t_tx, eph) else {
                    continue;
                };
                b
            } else if let Some(g) = nav.geph_for(o.sat, t_tx) {
                // fidelity: gephclk — iterative dts = -taun + gamn*(t-toc)
                let mut t = t_tx.timediff(&g.toe);
                for _ in 0..2 {
                    t = t_tx.timediff(&g.toe) - (-g.taun + g.gamn * t);
                }
                -g.taun + g.gamn * t
            } else {
                if std::env::var("PPP_PROBE").is_ok() && o.sat == 8 && _n == 1 {
                    eprintln!("probe sat8 drop: no broadcast eph");
                }
                continue;
            };
            t_tx = t_tx.timeadd(-bdt);
            let probe8 = std::env::var("PPP_PROBE").is_ok() && o.sat == 8 && _n == 1;
            let Some((r, d, vare, varc_embed)) = pephpos(t_tx, pe) else {
                if probe8 {
                    eprintln!(
                        "probe sat8 drop at pephpos t_tx={:.3}",
                        t_tx.timediff(&o.time)
                    );
                }
                continue;
            };
            if probe8 {
                eprintln!("probe sat8 OK rs0={:.1}", r[0]);
            }
            // fidelity: an active CLK product makes a missing/uninterpolable
            // satellite clock an outage; embedded SP3 fallback exists only when
            // no CLK product was input at all.
            let (dclk, varc) = if clk.is_empty() {
                (d, varc_embed)
            } else if let Some(pc) = pclks.get(&o.sat) {
                let Some(v) = pephclk(t_tx, pc, 0.0) else {
                    continue;
                };
                v
            } else {
                continue;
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
            var_rs.push(vare + varc);
            vels.push(vel);
            used.push(*o);
        }
        if std::env::var("PPP_PROBE").is_ok() && (_n == 1 || _n == 5 || _n == 20) {
            eprintln!(
                "probe epoch1 used sats: {:?}",
                used.iter().map(|o| o.sat).collect::<Vec<_>>()
            );
        }
        if used.len() < 4 {
            continue;
        }
        // spp for initial position
        let mut spobs: Vec<SppObs> = Vec::new();
        let mut sd: Vec<SatData> = Vec::new();
        for (i, o) in used.iter().enumerate() {
            if o.p[0] == 0.0 {
                continue;
            }
            // fidelity: dual-frequency gate — iono-free seed requires both frequencies
            // (upstream excludes L2-less satellites; ledger 2026-12-19)
            if o.p[1] == 0.0 {
                continue;
            }
            spobs.push(SppObs {
                time: o.time,
                sat: o.sat,
                sys: mrtk_nav::satpos::satsys(o.sat).0,
                p: o.p[0],
                snr: o.snr[0],
                snr2: 0.0,
                freq2_idx: 1,
                code: 0,
                code2: 0,
                p2: o.p[1],
                l: o.l[0],
                d: o.d[0],
                lli: o.lli[0],
            });
            sd.push(SatData {
                rs: rs[i],
                rsv: [0.0; 3],
                dts: dts[i],
                ddts: 0.0,
                var: 0.0,
                ok: true,
            });
        }
        let Some(spp) = pntpos(&spobs, &nav, &opt, &nav.ion_gps) else {
            continue;
        };
        if std::env::var("PPP_PROBE").is_ok() && _n == 1 {
            let spos = mrtk_core::coord::ecef2pos(&spp.rr);
            eprintln!(
                "probe seed spp latlonh {:.6} {:.6} {:.3}",
                spos[0].to_degrees(),
                spos[1].to_degrees(),
                spos[2]
            );
        }
        // fidelity: upstream udpos_ppp reads rtk->sol.rr — the previous epoch's converged PPP
        // solution once available, not a fresh noisy broadcast-SPP each epoch
        // fidelity: upstream seeds from pntpos with PRECISE ephemeris (sateph=precise for PPP),
        // giving cm-dm accurate position and drift-accurate clock — broadcast-SPP seeds are
        // metres off and poison cold-start convergence
        // fidelity: upstream seeds position+clock EVERY epoch from a fresh pntpos
        // solution using PRECISE ephemeris (mrtk_rtkpos.c:2849 — pntpos overwrites
        // rtk->sol before pppos runs), statistically independent of the filter history
        let mut xseed = [
            spp.rr[0], spp.rr[1], spp.rr[2], spp.dtr[0], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        let pspp = pntpos_ext(&spobs, &sd, &nav, &opt, &nav.ion_gps, &mut xseed);
        if _n < 3 {
            if let Some(s) = &pspp {
                eprintln!(
                    "SEED n={} rr={:.3} {:.3} {:.3} dtr={:.2}",
                    _n, s.rr[0], s.rr[1], s.rr[2], s.dtr[0]
                );
            }
        }
        // diagnostic: PPP_TRUTHSEED pins the position seed at the truth coordinate every
        // epoch — if output noise vanishes the noise enters via seeds, else filter-internal
        let (mut rr0, dtr) = match pspp {
            Some(s) => {
                // fidelity: pntpos clears/rewrites ssat vs/azel before pppos.
                for ss in &mut ppp.ssat {
                    ss.vs = false;
                    ss.azel_el = 0.0;
                }
                for (row, o) in spobs.iter().enumerate() {
                    if !(1..=mrtk_ppp::ppp::MAXSAT as i32).contains(&o.sat) {
                        continue;
                    }
                    let ss = &mut ppp.ssat[(o.sat - 1) as usize];
                    ss.azel_el = s.azels.get(row).map(|a| a[1]).unwrap_or(0.0);
                    ss.vs = s.vsat.get(row).copied().unwrap_or(false);
                }
                (s.rr, s.dtr)
            }
            None => match prev_sol {
                Some((pr, _pd)) => (pr, spp.dtr),
                None => (spp.rr, spp.dtr),
            },
        };
        let mut dtr = dtr;
        if std::env::var("PPP_TRUTHSEED").is_ok() {
            rr0 = [-3961912.6242, 3349002.1820, 3698221.9955];
        }
        if std::env::var("PPP_TRUTHCLK").is_ok() {
            dtr = [0.0; 7];
        }
        let time = used[0].time;
        if let Some(lt) = last_time {
            ppp.tt = (time.sec - lt.sec) as f64 + (time.frac - lt.frac);
        }
        // GLONASS FDMA channels per satellite — fidelity: sat2freq geph.frq lookup
        for o in &used {
            if let Some(g) = nav.geph_for(o.sat, o.time) {
                ppp.glo_fcn[(o.sat - 1) as usize] = g.frq + 8;
            }
        }
        if let Some((rr, qfix)) = ppp_epoch(
            &mut ppp, time, &used, &rs, &vels, &dts, &var_rs, &rr0, &dtr, None, None,
        ) {
            last_time = Some(time);
            prev_sol = Some((rr, ppp.x[mrtk_ppp::ppp::ic(0)]));
            if let Ok(target) = std::env::var("PPP_DUMP_AT") {
                if _n == target.parse::<usize>().unwrap_or(0) {
                    for o in &used {
                        let s = o.sat as usize;
                        let nx = mrtk_ppp::ppp::NX;
                        let ii = mrtk_ppp::ppp::ii(o.sat);
                        let i1 = mrtk_ppp::ppp::ib(o.sat, 0);
                        let i2 = mrtk_ppp::ppp::ib(o.sat, 1);
                        eprintln!(
                            "st sat{:2} ztd={:.4} ion={:+.4}({:.3}) b1={:+.4}({:.3}) b2={:+.4}({:.3})",
                            o.sat,
                            ppp.x[mrtk_ppp::ppp::it()],
                            ppp.x[ii],
                            ppp.p[ii + ii * nx].sqrt(),
                            ppp.x[i1],
                            ppp.p[i1 + i1 * nx].sqrt(),
                            ppp.x[i2],
                            ppp.p[i2 + i2 * nx].sqrt()
                        );
                        let _ = s;
                    }
                    eprintln!(
                        "st pos={:.4} {:.4} {:.4} clk={:.3}",
                        ppp.x[0],
                        ppp.x[1],
                        ppp.x[2],
                        ppp.x[mrtk_ppp::ppp::ic(0)]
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
                qfix,
                used.len()
            );
        }
    }
}
