//! zero-differenced corrected-measurement assembly for PPP-RTK.
//!
//! fidelity: mrtklib src/clas/mrtk_clas_osr.c clas_osr_zdres, restricted to
//! the validated single-channel CSSR lane. This module owns the reusable
//! production assembly shared by realtime rtksvr and post-processing probes:
//! correction-grid interpolation, SSR-corrected satellite geometry, signal
//! pair selection, phase windup, antenna correction, displacement compensation
//! and residual formation. Persistent pieces that upstream keeps in
//! `clas_osr_ctx_t` live in [`MeasAssembler`].

use mrtk_clas::compdisp::{compensatedisp, CompState};
use mrtk_clas::corr::ClasCorr;
use mrtk_clas::corrmeas::{corrmeas_assemble, GridCtx, SsrSatState};
use mrtk_clas::gridsel::ClasGrid;
use mrtk_clas::interp::{get_sttv, trop_data_ratio, StecSeries};
use mrtk_clas::isb::IsbTable;
use mrtk_clas::oload::ClasOload;
use mrtk_clas::zdres::{assemble_corrections, model_rows, prectrop_apply, shapiro};
use mrtk_core::coord::{ecef2pos, geodist, satazel};
use mrtk_core::time::{epoch2time, time2epoch, Gtime};
use mrtk_io::sigplan::{freq_idx2freq_num, sat_lambda, SigPlan};
use mrtk_models::antenna::{antmodel, Pcv};
use mrtk_models::geoid::geoidh;
use mrtk_models::tides::{enu2ecef_geocentric, tide_oload, tidedisp};
use mrtk_nav::satpos::NavSys;
use mrtk_nav::{ephclk::ephclk_with, satpos::satpos_eph, Nav};
use mrtk_ppp::ppp::phase_windup;

use crate::ddres::DdresObs;
use crate::detslp::SlipObs;

pub const CLIGHT: f64 = 299_792_458.0;
const NF: usize = 3;
const CSSR_INVALID: f64 = -10000.0;
const MAXSAT: usize = 231;

type StecGridBuild = (
    Vec<StecSeries>,
    Vec<usize>,
    Vec<f64>,
    Option<Vec<Vec<f64>>>,
    Option<Vec<f64>>,
);
pub type BiasObs = Vec<Vec<(i32, f64, f64, f64)>>;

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

/// realtime/post observation representation consumed by the assembler. The
/// arrays use the receiver decoder's semantic signal-plan slots.
#[derive(Clone, Copy)]
pub struct MeasObs {
    pub time: Gtime,
    pub sat: i32,
    pub code: [u8; 10],
    pub l: [f64; 10],
    pub p: [f64; 10],
    pub lli: [u8; 10],
}

impl Default for MeasObs {
    fn default() -> Self {
        Self {
            time: Gtime::default(),
            sat: 0,
            code: [0; 10],
            l: [0.0; 10],
            p: [0.0; 10],
            lli: [0; 10],
        }
    }
}

/// per-satellite geometric state captured during first-pass assembly. The
/// upstream SND pass rebuilds residuals from these terms after the filter
/// position update.
#[derive(Clone)]
pub struct ReasmSat {
    pub sat: i32,
    pub sys: i32,
    pub rs: [f64; 6],
    pub dts: f64,
    pub prc: [f64; NF],
    pub cpc: [f64; NF],
    /// corrected phase/code observation pairs after ISB and frequency pairing
    pub cp_pr: [(f64, f64); NF],
    pub lam: Vec<f64>,
}

/// upstream tidal-correction inputs for one epoch. `mode` keeps the CLAS
/// semantic values: 1 solid, 2 solid+station OTL+pole,
/// 3 solid+CLAS-grid OTL+pole.
#[derive(Default)]
pub struct TideCfg<'a> {
    pub mode: i32,
    pub station_odisp: Option<&'a [f64]>,
    pub oloads: Option<&'a [ClasOload]>,
}

pub struct MeasEpoch {
    pub obs: Vec<DdresObs>,
    /// (sat, cp, pr, wavelength) per frequency slot for `udbias`
    pub bias_obs: Vec<Vec<(i32, f64, f64, f64)>>,
    pub slip_obs: Vec<SlipObs>,
    pub tropmapf_base: Vec<f64>,
    pub reasm: Vec<ReasmSat>,
    /// geometric receiver position after the epoch solid/pole tide displacement
    pub rr_geo: [f64; 3],
    /// tide displacement actually applied to the receiver position
    pub tide_disp: [f64; 3],
    pub time_gps_s: f64,
}

/// persistent zero-difference assembly state.
pub struct MeasAssembler {
    compst: CompState,
    phw: [f64; MAXSAT],
}

impl Default for MeasAssembler {
    fn default() -> Self {
        Self {
            compst: CompState::default(),
            phw: [0.0; MAXSAT],
        }
    }
}

fn doy(time: Gtime) -> f64 {
    let ep = time2epoch(time);
    let jan1 = epoch2time(&[ep[0], 1.0, 1.0, 0.0, 0.0, 0.0]);
    (time.sec - jan1.sec) as f64 / 86400.0 + 1.0
}

fn pairmask(sys: NavSys) -> u32 {
    // fidelity: upstream selfreqpair default — GPS/QZS slot1 (L2), Galileo
    // slot2 (E5a in the CLAS semantic layout)
    match sys {
        NavSys::Gal => 2,
        NavSys::Gps | NavSys::Qzs => 1,
        _ => 0,
    }
}

fn build_stec_grid(corr: &ClasCorr, grid: &ClasGrid) -> Option<StecGridBuild> {
    let n = grid.num;
    if n == 0 || n > 4 {
        return None;
    }
    let mut series = Vec::with_capacity(n);
    let mut index = Vec::with_capacity(n);
    let mut weight = Vec::with_capacity(n);
    for k in 0..n {
        let gp = *grid.index.get(k)?;
        let sg = corr.stec.get(gp)?;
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
        weight.push(grid.weight[k]);
    }
    let gmat = if n == 4 {
        Some(grid.gmat.iter().map(|r| r.to_vec()).collect::<Vec<_>>())
    } else {
        None
    };
    let emat = if n == 4 {
        Some(grid.emat.to_vec())
    } else {
        None
    };
    Some((series, index, weight, gmat, emat))
}

/// troposphere interpolation over the selected correction grid. The returned
/// ratio is converted back to metres by [`prectrop_apply`].
fn trop_grid_ratio(corr: &ClasCorr, grid: &ClasGrid, time: f64) -> Option<(f64, f64)> {
    let n = grid.num;
    if n == 0 || n > 4 {
        return None;
    }
    let mut ztdr = [0.0; 4];
    let mut zwdr = [0.0; 4];
    let mut valid = [false; 4];
    let mut valid_n = 0usize;
    for (k, v) in valid.iter_mut().enumerate().take(n) {
        let gi = grid.index[k];
        let z = corr.zwd.get(gi)?.data?;
        if !matches!(z.valid, 1 | 2) {
            continue;
        }
        let pos = corr.zwd[gi].pos;
        let lat = (pos[0] as f64).to_radians();
        let _hs_grid = pos[2] as f64;
        let hg = geoidh(&[lat, (pos[1] as f64).to_radians()]);
        let (tdvd, twvd) = get_sttv(
            doy(Gtime {
                sec: time.floor() as i64,
                frac: time.fract(),
            }),
            lat,
            0.0,
            hg,
        )?;
        let tt = time - z.time_gps_s;
        if let Some((ztd, zwd)) = trop_data_ratio(z.ztd as f64, z.zwd as f64, tt, tdvd, twvd) {
            ztdr[k] = ztd;
            zwdr[k] = zwd;
            *v = true;
            valid_n += 1;
        }
    }
    if valid_n == 0 {
        return None;
    }
    let (mut ztd, mut zwd) = (0.0, 0.0);
    if n == 4 && valid_n == 4 {
        let mut ztds = [0.0; 4];
        let mut zwds = [0.0; 4];
        for i in 0..4 {
            for j in 0..4 {
                ztds[i] += grid.gmat[i][j] * ztdr[j];
                zwds[i] += grid.gmat[i][j] * zwdr[j];
            }
        }
        for i in 0..4 {
            ztd += grid.emat[i] * ztds[i];
            zwd += grid.emat[i] * zwds[i];
        }
    } else {
        let mut wsum = 0.0;
        for k in 0..n {
            if !valid[k] {
                continue;
            }
            ztd += ztdr[k] * grid.weight[k];
            zwd += zwdr[k] * grid.weight[k];
            wsum += grid.weight[k];
        }
        if wsum == 0.0 {
            return None;
        }
        ztd /= wsum;
        zwd /= wsum;
    }
    Some((ztd, zwd))
}

fn isb_bias(table: Option<&IsbTable>, sys: NavSys, freq_num: i32, typ: char) -> f64 {
    let Some(table) = table else { return 0.0 };
    let ch = match sys {
        NavSys::Gps => 'G',
        NavSys::Qzs => 'J',
        NavSys::Gal => 'E',
        NavSys::Glo => 'R',
        NavSys::Cmp => 'C',
        _ => ' ',
    };
    if ch == ' ' || freq_num <= 0 || freq_num > u8::MAX as i32 {
        0.0
    } else {
        table.bias(ch, freq_num as u8, typ)
    }
}

/// fidelity: ocean_tide_clasgrid — evaluate BLQ harmonics at the selected
/// gridpoints, bilinearly interpolate for four-point cells and otherwise use
/// the upstream grid-weight weighted average, then rotate ENU displacement to ECEF.
pub fn ocean_tide_clasgrid(
    time: Gtime,
    rr: &[f64; 3],
    grid: &ClasGrid,
    oloads: Option<&[ClasOload]>,
) -> Option<[f64; 3]> {
    let oloads = oloads?;
    if grid.network <= 0 || grid.num == 0 || grid.num > 4 {
        return None;
    }
    let oload = oloads.get((grid.network - 1) as usize)?;
    if oload.gridnum == 0 {
        return None;
    }
    let tutc = time.gpst2utc();
    let mut denu_grid = [[0.0; 3]; 4];
    for (i, denu) in denu_grid.iter_mut().enumerate().take(grid.num) {
        let idx = grid.index[i];
        let odisp = oload.odisp.get(idx)?;
        *denu = tide_oload(tutc, odisp);
    }
    let mut denu = [0.0; 3];
    if grid.num == 4 {
        for comp in 0..3 {
            let mut val = [0.0; 4];
            let mut vali = [0.0; 4];
            for j in 0..4 {
                val[j] = denu_grid[j][comp];
            }
            for i in 0..4 {
                for j in 0..4 {
                    vali[i] += grid.gmat[i][j] * val[j];
                }
            }
            for i in 0..4 {
                denu[comp] += grid.emat[i] * vali[i];
            }
        }
    } else {
        for i in 0..grid.num.min(4) {
            for comp in 0..3 {
                denu[comp] += denu_grid[i][comp] * grid.weight[i];
            }
        }
    }
    Some(enu2ecef_geocentric(rr, &denu))
}

/// fidelity: mrtk_clas_osr.c tidecorr switch translation. Nonzero values
/// other than 2/3 deliberately fall through to solid-only, including mode 1.
fn tideopt_mask(mode: i32) -> i32 {
    if mode == 2 {
        7
    } else if mode == 3 {
        5
    } else {
        1
    }
}

impl MeasAssembler {
    /// assemble one rover epoch. `rr_cur` is the current receiver position seed
    /// (the SPP seed upstream uses for `ppp_rtk_pos`). Returns `None` when the
    /// correction grid/troposphere interpolation itself is unavailable.
    #[allow(clippy::too_many_arguments)]
    pub fn assemble_epoch(
        &mut self,
        obs: &[MeasObs],
        corr: &ClasCorr,
        grid: &ClasGrid,
        nav: &Nav,
        plan: &SigPlan,
        rr_cur: [f64; 3],
        elmin: f64,
        tidecorr: &TideCfg,
        posopt: [i32; 13],
        rcv_pcv: Option<&Pcv>,
        isb: Option<&IsbTable>,
    ) -> Option<MeasEpoch> {
        if obs.is_empty() {
            return None;
        }
        let time = obs[0].time;
        let t = time.sec as f64 + time.frac;
        let mut disp = [0.0; 3];
        if tidecorr.mode != 0 {
            let tutc = time.gpst2utc();
            let optmask = tideopt_mask(tidecorr.mode);
            disp = tidedisp(tutc, &rr_cur, optmask, &[0.0; 3], tidecorr.station_odisp);
            if tidecorr.mode == 3 {
                if let Some(grid_otl) = ocean_tide_clasgrid(time, &rr_cur, grid, tidecorr.oloads) {
                    for i in 0..3 {
                        disp[i] += grid_otl[i];
                    }
                }
            }
        }
        let rr_geo = [
            rr_cur[0] + disp[0],
            rr_cur[1] + disp[1],
            rr_cur[2] + disp[2],
        ];
        let tide_disp = [
            rr_geo[0] - rr_cur[0],
            rr_geo[1] - rr_cur[1],
            rr_geo[2] - rr_cur[2],
        ];
        let pos = ecef2pos(&rr_geo);
        let pos_llh = [pos[0], pos[1]];
        let (ztd_ratio, zwd_ratio) = trop_grid_ratio(corr, grid, t)?;
        let hg = geoidh(&pos_llh);
        let (tdv_user, twv_user) = get_sttv(doy(time), pos_llh[0], pos[2], hg)?;
        let (series, index, weight, gmat, emat) = build_stec_grid(corr, grid)?;
        let gridctx = GridCtx {
            stec_series: &series,
            index: &index,
            weight: &weight,
            gmat: gmat.as_ref(),
            emat: emat.as_deref(),
        };

        let mut ddobs = Vec::new();
        let mut bias_obs = vec![Vec::new(); NF];
        let mut slip_obs = Vec::new();
        let mut reasm = Vec::new();

        for o in obs {
            let sat = o.sat;
            if !(1..=MAXSAT as i32).contains(&sat) {
                continue;
            }
            let Some((sys_enum, _)) = mrtk_io::sig::satno2sysprn(sat) else {
                continue;
            };
            let sysc = navsys_code(sys_enum);
            if !matches!(sys_enum, NavSys::Gps | NavSys::Gal | NavSys::Qzs) {
                continue;
            }
            let isat = (sat - 1) as usize;
            if o.p[0] == 0.0 {
                continue;
            }
            let tt = time.timeadd(-o.p[0] / CLIGHT);
            let ciode = corr.iode[isat];
            let Some(eph) = nav.seleph(tt, sat, ciode).or_else(|| nav.eph_for(sat, tt)) else {
                continue;
            };
            let Some(mut dts) = ephclk_with(tt, eph) else {
                continue;
            };
            let sp = satpos_eph(tt, eph);
            let sp1 = satpos_eph(tt.timeadd(1.0), eph);
            let spm1 = satpos_eph(tt.timeadd(-1.0), eph);
            let mut rs6 = [0.0; 6];
            rs6[..3].copy_from_slice(&sp.rs);
            for c in 0..3 {
                rs6[3 + c] = (sp1.rs[c] - spm1.rs[c]) / 2.0;
            }
            let inp = mrtk_clas::satcorr::SsrCorrInput {
                t0: [corr.time[isat][0], corr.time[isat][1], 0.0],
                udi: [corr.udi[isat][0], corr.udi[isat][1]],
                deph: [corr.deph0[isat], corr.deph1[isat], corr.deph2[isat]],
                ddeph: [0.0; 3],
                dclk: [corr.c0[isat], 0.0, 0.0],
                hrclk: 0.0,
                iod: [corr.iod[isat][0], corr.iod[isat][1], 0],
            };
            let Some((_orb_los, clk_m)) =
                mrtk_clas::satcorr::satcorr_compute(&inp, t, &rs6, &rr_geo)
            else {
                continue;
            };
            // fidelity: radial/along/cross frame application. CLAS rates are
            // zero in the validated service stream, so deph is the snapshot value.
            let vel = [rs6[3], rs6[4], rs6[5]];
            let vn = (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]).sqrt();
            if vn == 0.0 {
                continue;
            }
            let ea = [vel[0] / vn, vel[1] / vn, vel[2] / vn];
            let rcross = [
                rs6[1] * vel[2] - rs6[2] * vel[1],
                rs6[2] * vel[0] - rs6[0] * vel[2],
                rs6[0] * vel[1] - rs6[1] * vel[0],
            ];
            let rn = (rcross[0] * rcross[0] + rcross[1] * rcross[1] + rcross[2] * rcross[2]).sqrt();
            if rn == 0.0 {
                continue;
            }
            let ec = [rcross[0] / rn, rcross[1] / rn, rcross[2] / rn];
            let er = [
                ea[1] * ec[2] - ea[2] * ec[1],
                ea[2] * ec[0] - ea[0] * ec[2],
                ea[0] * ec[1] - ea[1] * ec[0],
            ];
            let deph = [corr.deph0[isat], corr.deph1[isat], corr.deph2[isat]];
            for c in 0..3 {
                rs6[c] += -(er[c] * deph[0] + ea[c] * deph[1] + ec[c] * deph[2]);
            }
            dts += clk_m / CLIGHT;

            let rs3 = [rs6[0], rs6[1], rs6[2]];
            let (r, e) = geodist(&rs3, &rr_geo);
            let (_el, azel) = satazel(&pos, &e);
            if azel[1] < elmin {
                continue;
            }

            let mut lam_full = [0.0; NF];
            let mut codes_full = [0i32; NF];
            let mut freqnums = [0i32; NF];
            for f in 0..NF {
                lam_full[f] = sat_lambda(sysc as u32, f, ' ', 0, Some(plan));
                codes_full[f] = o.code[f] as i32;
                freqnums[f] = freq_idx2freq_num(sysc as u32, f, Some(plan));
            }
            // fidelity: upstream SSR arrays are indexed by (code-1), while
            // the correction snapshot is compressed-signal ordered. Expand
            // through the smode row before the corrmeas consistency gates.
            let mut cbias_x = [CSSR_INVALID; 70];
            let mut pbias_x = [CSSR_INVALID; 70];
            for slot in 0..mrtk_clas::ssr::MAXCODE {
                let sm = corr.smode[isat][slot];
                if sm > 0 && (sm as usize) <= mrtk_clas::ssr::MAXCODE {
                    let cb = corr.cbias[isat][slot];
                    if cb > -9000.0 {
                        cbias_x[(sm - 1) as usize] = cb;
                    }
                    let pb = corr.pbias[isat][slot];
                    if pb > -9000.0 {
                        pbias_x[(sm - 1) as usize] = pb;
                    }
                }
            }
            let ssrst = SsrSatState {
                t0: corr.time[isat],
                cbias: cbias_x,
                pbias: pbias_x,
            };
            let Ok(osr) = corrmeas_assemble(corr, &gridctx, &ssrst, sat, t, sysc, &codes_full)
            else {
                continue;
            };

            let mut l3 = [0.0; NF];
            let mut p3 = [0.0; NF];
            let mut lli3 = [0u8; NF];
            let mask = pairmask(sys_enum);
            for f in 0..NF {
                l3[f] = o.l[f];
                p3[f] = o.p[f];
                lli3[f] = o.lli[f];
                let fr = freqnums[f];
                if l3[f] != 0.0 {
                    l3[f] -= isb_bias(isb, sys_enum, fr, 'L') / lam_full[f].max(1e-9);
                }
                if p3[f] != 0.0 {
                    p3[f] -= isb_bias(isb, sys_enum, fr, 'P');
                }
            }
            let pbreset = vec![false; NF];
            let comp = compensatedisp(
                &mut self.compst,
                series
                    .get(index[0])
                    .and_then(|s| s.data.iter().find(|d| d.sat == sat))
                    .map(|d| d.time_gps_s),
                t,
                sat,
                osr.iono,
                &osr.pbias,
                &lam_full,
                &pbreset,
                sysc,
                &corr.smode[isat],
            );
            let mut comp_l = [0.0; NF];
            comp_l.copy_from_slice(&comp);
            let mut antr = [0.0; NF];
            if posopt[1] != 0 {
                if let Some(pcv) = rcv_pcv {
                    let dant = antmodel(pcv, &[0.0; 3], &azel, true);
                    for f in 0..NF {
                        let mut antidx =
                            mrtk_models::antenna::freq_num2ant_idx(sys_enum, freqnums[f]);
                        if antidx == 1 && !pcv.var[4].iter().all(|&v| v == 0.0) {
                            antidx = 4;
                        }
                        antr[f] = if antidx >= 0 {
                            dant.get(antidx as usize).copied().unwrap_or(0.0)
                        } else {
                            0.0
                        };
                    }
                }
            }
            let wup = if posopt[2] != 0 {
                phase_windup(time, &rs6, &rr_geo, &mut self.phw[isat])
            } else {
                0.0
            };
            let mut prc = [0.0; NF];
            let mut cpc = [0.0; NF];
            let mut cp_pr = [(0.0, 0.0); NF];
            let mut yv = vec![0.0; 6];
            for f in 0..NF {
                let active = f == 0 || (mask & (1 << (f - 1))) != 0;
                if !active {
                    continue;
                }
                if osr.pbias[f] == CSSR_INVALID || osr.cbias[f] == CSSR_INVALID {
                    continue;
                }
                let fi = if lam_full[0] > 0.0 && lam_full[f] > 0.0 {
                    lam_full[f] / lam_full[0]
                } else {
                    0.0
                };
                let (m_d, m_w) = mrtk_models::atmos::nmf(time, &pos, &azel);
                let trop_corr = prectrop_apply(ztd_ratio, zwd_ratio, tdv_user, twv_user, m_d, m_w);
                let cb_use = if f == 0 { 0.0 } else { osr.cbias[f] };
                let corrpair = assemble_corrections(
                    trop_corr,
                    if posopt[7] != 0 {
                        shapiro(&rs6, &rr_geo)
                    } else {
                        0.0
                    },
                    antr[f],
                    osr.iono,
                    fi,
                    cb_use,
                    osr.pbias[f],
                    wup * lam_full[f],
                    comp_l[f],
                );
                prc[f] = corrpair.prc;
                cpc[f] = corrpair.cpc;
                let (modl_ph, modl_pr) = model_rows(r, dts, &corrpair);
                cp_pr[f] = (l3[f], p3[f]);
                yv[f] = l3[f] * lam_full[f] - modl_ph;
                yv[3 + f] = p3[f] - modl_pr;
                bias_obs[f].push((sat, l3[f], p3[f], lam_full[f]));
            }
            ddobs.push(DdresObs {
                sat,
                sys: sysc,
                y: yv,
                e,
                azel,
                lam: lam_full.to_vec(),
                lock: vec![0; NF],
                slip: vec![0; NF],
            });
            slip_obs.push(SlipObs {
                sat,
                l: l3.to_vec(),
                lli: lli3.to_vec(),
                lam: lam_full.to_vec(),
            });
            reasm.push(ReasmSat {
                sat,
                sys: sysc,
                rs: rs6,
                dts,
                prc,
                cpc,
                cp_pr,
                lam: lam_full.to_vec(),
            });
        }
        if ddobs.is_empty() {
            return None;
        }
        let tropmapf_base = ddobs
            .iter()
            .map(|o| mrtk_models::atmos::nmf(time, &pos, &[o.azel[0], o.azel[1]]).1)
            .collect();
        Some(MeasEpoch {
            obs: ddobs,
            bias_obs,
            slip_obs,
            tropmapf_base,
            reasm,
            rr_geo,
            tide_disp,
            time_gps_s: t,
        })
    }

    /// upstream SND-pass reassembly: geometric range/los/azel are recomputed
    /// with `rr_new` while the correction terms captured in the first pass are
    /// preserved. The first-pass tide displacement is reapplied, matching the
    /// validated post-processing lane.
    pub fn reassemble(
        reasm: &[ReasmSat],
        rr_cur_new: [f64; 3],
        tide_disp: [f64; 3],
        elmin: f64,
        time: Gtime,
    ) -> (Vec<DdresObs>, BiasObs, Vec<f64>) {
        let rr_geo = [
            rr_cur_new[0] + tide_disp[0],
            rr_cur_new[1] + tide_disp[1],
            rr_cur_new[2] + tide_disp[2],
        ];
        let posll = ecef2pos(&rr_geo);
        let mut out = Vec::new();
        let mut bias = vec![Vec::new(); NF];
        let mut mapfs = Vec::new();
        for sat in reasm {
            let rs3 = [sat.rs[0], sat.rs[1], sat.rs[2]];
            let (r, e) = geodist(&rs3, &rr_geo);
            let (_, azel) = satazel(&posll, &e);
            if azel[1] < elmin {
                continue;
            }
            let mut yv = vec![0.0; 6];
            for f in 0..NF {
                if sat.lam[f] == 0.0 || sat.cp_pr[f].0 == 0.0 {
                    continue;
                }
                let cm = mrtk_clas::zdres::CorrMeas {
                    prc: sat.prc[f],
                    cpc: sat.cpc[f],
                };
                let (modl_ph, modl_pr) = model_rows(r, sat.dts, &cm);
                yv[f] = sat.cp_pr[f].0 * sat.lam[f] - modl_ph;
                yv[3 + f] = sat.cp_pr[f].1 - modl_pr;
                bias[f].push((sat.sat, sat.cp_pr[f].0, sat.cp_pr[f].1, sat.lam[f]));
            }
            out.push(DdresObs {
                sat: sat.sat,
                sys: sat.sys,
                y: yv,
                e,
                azel,
                lam: sat.lam.clone(),
                lock: vec![0; NF],
                slip: vec![0; NF],
            });
            mapfs.push(
                mrtk_models::atmos::nmf(time, &[posll[0], posll[1], posll[2]], &[azel[0], azel[1]])
                    .1,
            );
        }
        (out, bias, mapfs)
    }
}

#[cfg(test)]
mod tests {
    use super::tideopt_mask;

    #[test]
    fn tidecorr_mode_masks_match_upstream_switch() {
        assert_eq!(tideopt_mask(1), 1, "solid only");
        assert_eq!(tideopt_mask(2), 7, "solid+station otl+pole");
        assert_eq!(tideopt_mask(3), 5, "solid+clas-grid otl+pole");
        assert_eq!(tideopt_mask(-1), 1, "upstream else arm is solid only");
        assert_eq!(tideopt_mask(4), 1, "upstream else arm is solid only");
    }
}
