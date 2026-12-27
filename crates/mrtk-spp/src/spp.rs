use mrtk_core::coord::{ecef2pos, geodist, satazel, xyz2enu, CLIGHT, OMGE};
use mrtk_core::linalg::Mat;
use mrtk_core::misc::{testsnr, SnrMask};
use mrtk_core::time::Gtime;
use mrtk_models::atmos::{ionmodel, tropmodel};

use mrtk_io::sigplan::{code2freq, SYS_CMP, SYS_GAL, SYS_GLO, SYS_GPS, SYS_IRN, SYS_QZS, SYS_SBS};
use mrtk_nav::satpos::{satpos_eph, NavSys};
use mrtk_nav::Nav;

pub const NT: usize = 7; // gps,glo,gal,bds3,irn,qzs,bds2
pub const NX: usize = 3 + NT;
pub const ERR_BRDCI: f64 = 0.5;
pub const ERR_SAAS: f64 = 0.3;
pub const REL_HUMI: f64 = 0.7;
pub const STD_BRDCCLK: f64 = 30.0;
const ERR_TDCP: f64 = 0.03;
const DTTOL: f64 = 0.025;

#[derive(Debug, Clone)]
pub struct SppOptions {
    pub elmin: f64,      // elevation mask (rad)
    pub iono_brdc: bool, // Klobuchar on/off
    pub trop_saas: bool, // Saastamoinen on/off
    /// upstream ionoopt==IONOOPT_IFLC gate; kept independent from nf so realtime
    /// PMODE_SINGLE does not accidentally become dual-frequency merely because
    /// two frequency slots were decoded
    pub use_iflc: bool,
    /// upstream IONOOPT_OFF/TROPOPT_OFF still carry fixed 5m/3m a-priori
    /// variances even though the deterministic correction is zero
    pub iono_off_error: bool,
    pub trop_off_error: bool,
    pub err: [f64; 8], // upstream prcopt err: [0..2] elevation, [4] doppler, [5]/[6] C/N0
    /// upstream prcopt.snrmask rover profile, applied from the second
    /// Gauss-Newton iteration to the primary and actually-used IFLC frequency
    pub snrmask: SnrMask,
    /// upstream prcopt.tdcp==1: phase-rate velocity with Doppler fallback
    pub tdcp: bool,
    /// reject a seed epoch when code displacement disagrees with TDCP velocity (m)
    pub tdcpjump: f64,
    /// Doppler phase-rate cycle-slip threshold (cyc/s)
    pub thresdop: f64,
    /// upstream rejethres/rejeminsat iterative large-residual seed rejection
    pub rejethres: f64,
    pub rejeminsat: usize,
    /// upstream posopt[4] (raim_fde): validate the converged solution and,
    /// when validation/estimation fails with at least six input satellites,
    /// retry by excluding one satellite at a time
    pub raim_fde: bool,
    /// upstream maxgdop/ign_chierr validation controls
    pub maxgdop: f64,
    pub ign_chierr: bool,
    /// upstream prcopt.robust/robustk IGG-III pseudorange reweighting;
    /// zero keeps the default lane bit-identical
    pub robust: i32,
    pub robustk: [f64; 2],
    /// signal-plan secondary frequency overrides (Hz); <=0 uses the upstream
    /// default-layout frequencies. realtime sigcfg can place QZSS L2 in slot1
    /// while the default layout has L5 there.
    pub freq2_qzs: f64,
    pub max_iter: usize,
}

impl Default for SppOptions {
    fn default() -> Self {
        SppOptions {
            elmin: 15.0f64.to_radians(),
            iono_brdc: true,
            trop_saas: true,
            use_iflc: true,
            iono_off_error: false,
            trop_off_error: false,
            err: [100.0, 0.003, 0.003, 0.0, 1.0, 0.0, 0.0, 0.0],
            snrmask: SnrMask::default(),
            tdcp: false,
            tdcpjump: 0.0,
            thresdop: 0.0,
            rejethres: 0.0,
            rejeminsat: 7,
            raim_fde: false,
            maxgdop: 30.0,
            ign_chierr: false,
            robust: 0,
            robustk: [1.5, 4.0],
            freq2_qzs: 0.0,
            max_iter: 10,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SppSolution {
    pub time: Gtime,
    pub rr: [f64; 3],
    /// receiver clock biases in seconds. fidelity: upstream sol_t::dtr
    pub dtr: [f64; NT],
    /// receiver clock states in metres as solved by estpos. PPP/rtksvr seed
    /// lanes consume solver states; they are not the public sol_t::dtr units.
    pub xclk: [f64; NT],
    /// ECEF position covariance in upstream sol_t::qr order:
    /// xx, yy, zz, xy, yz, zx
    pub qr: [f64; 6],
    pub ns: usize,
    pub dops: [f64; 4],
    /// TDCP/Doppler receiver velocity and covariance when estvel converges
    pub vel: [f64; 3],
    pub qv: [f64; 6],
    pub converged: bool,
    /// upstream pntpos return status failure after the solution state was
    /// already written (currently TDCP jump rejection)
    pub rejected: bool,
    /// final-iteration azimuth/elevation rows in input observation order.
    /// fidelity: upstream estpos copies these into rtk->ssat before the
    /// positioning engine's temporal updates.
    pub azels: Vec<[f64; 2]>,
    /// final accepted-input flags in input observation order.
    /// fidelity: upstream pntpos copies estpos vsat into rtk->ssat.vs.
    pub vsat: Vec<bool>,
    /// final-iteration pseudorange residuals in input observation order.
    /// fidelity: upstream pntpos writes these to ssat_t.resp[0] only for
    /// accepted rows; rejected/missing rows remain zero.
    pub resp: Vec<f64>,
}

/// observation input item: one satellite at one epoch
#[derive(Debug, Clone, Copy)]
pub struct SppObs {
    pub time: Gtime,
    pub sat: i32,
    pub sys: NavSys,
    pub p: f64,   // pseudorange on the primary frequency slot (m)
    pub snr: f64, // C/N0 dB-Hz (0 if unknown)
    /// C/N0 dB-Hz of the actually-used secondary frequency slot (0 if unknown)
    pub snr2: f64,
    /// upstream frequency index used for the secondary pseudorange/SNR mask
    pub freq2_idx: usize,
    /// upstream OBSCODES indexes of the primary/secondary pseudoranges.
    /// Zero is only the synthetic-data fallback; production receiver lanes carry
    /// the actual code so prange can use its own carrier frequency and TGD lane.
    pub code: u8,
    pub code2: u8,
    /// pseudorange on the secondary frequency slot (m); 0 = absent.
    /// fidelity: upstream pntpos uses nf=2 — the ionosphere-free combination of both
    /// frequencies is what makes precise-orbit SPP seeds sub-metre accurate
    pub p2: f64,
    /// primary-frequency carrier phase (cycles), Doppler (Hz), and LLI flags;
    /// zero/absent values preserve the legacy pseudorange-only lane
    pub l: f64,
    pub d: f64,
    pub lli: u8,
}

impl Default for SppObs {
    fn default() -> Self {
        Self {
            time: Gtime::default(),
            sat: 0,
            sys: NavSys::Gps,
            p: 0.0,
            snr: 0.0,
            snr2: 0.0,
            freq2_idx: 1,
            code: 0,
            code2: 0,
            p2: 0.0,
            l: 0.0,
            d: 0.0,
            lli: 0,
        }
    }
}

/// pntpos-private previous-phase memory used only by the realtime enhanced
/// seed. fidelity: upstream ssat_t sph/spt slots; deliberately separate from
/// engine slip-detection state.
pub struct SppTdcpState {
    pub sph: [f64; 300],
    pub spt: [Gtime; 300],
}

impl Default for SppTdcpState {
    fn default() -> Self {
        Self {
            sph: [0.0; 300],
            spt: [Gtime::default(); 300],
        }
    }
}

const ERR_CBIAS: f64 = 0.3; // fidelity: prange single-freq measurement error std (m)

fn varerr(opt: &SppOptions, el: f64, snr: f64, sys: NavSys) -> f64 {
    let fact = match sys {
        NavSys::Glo => 1.5,
        NavSys::Sbs => 3.0,
        _ => 1.0,
    };
    let el = el.max(5.0f64.to_radians());
    // fidelity: varerr clamps the elevation-dependent term at MIN_EL=5deg,
    // including the undefined azimuth/elevation of the first iteration
    let a = opt.err[0];
    let mut varr = a * a * (opt.err[1] * opt.err[1] + opt.err[2] * opt.err[2] / el.sin());
    // fidelity: varerr — the ionosphere-free combination inflates code noise by 3x
    if opt.use_iflc {
        varr *= 9.0;
    }
    varr *= fact * fact;

    // fidelity: upstream #116 P1 Sigma-epsilon C/N0 term. Disabled when
    // err[6]<=0 and skipped when the receiver reports no C/N0.
    if opt.err[6] > 0.0 && snr > 0.0 {
        let e = fact * opt.err[6];
        let d = (opt.err[5] - snr).max(0.0);
        varr += e * e * 10.0f64.powf(0.1 * d);
    }
    varr
}

/// transmission-time satellite position/clock bundle. Public so precise-orbit
/// callers (PPP seeding) can inject externally computed positions — the solver
/// core is agnostic to the ephemeris source, mirroring upstream satposs dispatch.
pub struct SatData {
    pub rs: [f64; 3],
    /// satellite velocity (m/s); zero means unavailable, as in upstream rs[3..5]
    pub rsv: [f64; 3],
    pub dts: f64,
    /// satellite clock drift (s/s), upstream dts[1]
    pub ddts: f64,
    pub var: f64,
    pub ok: bool,
}

/// fidelity: ephpos satellite velocity/clock drift — forward 1ms finite
/// difference of the same broadcast position/clock evaluation.
fn finite_diff_pos6(
    time: Gtime,
    eval: impl Fn(Gtime) -> mrtk_nav::satpos::SatPos,
) -> ([f64; 3], [f64; 3], f64, f64, f64) {
    let tt = 1e-3;
    let sp0 = eval(time);
    let sp1 = eval(time.timeadd(tt));
    let mut rsv = [0.0; 3];
    for i in 0..3 {
        rsv[i] = (sp1.rs[i] - sp0.rs[i]) / tt;
    }
    (sp0.rs, rsv, sp0.dts, (sp1.dts - sp0.dts) / tt, sp0.var)
}

/// transmission-time satellite positions/clocks. fidelity: satposs chain
fn satposs(obs: &[SppObs], nav: &Nav) -> Vec<SatData> {
    obs.iter()
        .map(|o| {
            let mut out = SatData {
                rs: [0.0; 3],
                rsv: [0.0; 3],
                dts: 0.0,
                ddts: 0.0,
                var: 0.0,
                ok: false,
            };
            // fidelity: upstream satposs scans pseudorange slots only for the
            // transmission-time geometry. SppObs is a two-slot representation, so
            // the secondary slot is the farthest this representation can fall back.
            let pr = if o.p != 0.0 { o.p } else { o.p2 };
            if pr == 0.0 {
                return out;
            }
            // fidelity: satposs — ephemeris selection at the EPOCH time (teph),
            // shared by clock iteration and position evaluation
            if o.sys == NavSys::Sbs {
                let Some(seph) = nav.seph_for(o.sat, o.time) else {
                    return out;
                };
                let mut t = o.time.timeadd(-pr / CLIGHT);
                let dt = mrtk_nav::satpos::seph2clk(t, seph);
                t = t.timeadd(-dt);
                let (rs, rsv, dts, ddts, var) =
                    finite_diff_pos6(t, |tx| mrtk_nav::satpos::seph2pos(tx, seph));
                out.rs = rs;
                out.rsv = rsv;
                out.dts = dts;
                out.ddts = ddts;
                out.var = var;
                out.ok = true;
                return out;
            }
            if o.sys == NavSys::Glo {
                // fidelity: satposs — selgeph at teph, corrupted-clock rejection
                // (|taun|>1), then the same broadcast-clock transmission-time
                // iteration as the other constellations before geph2pos
                let Some(geph) = nav.geph_for(o.sat, o.time) else {
                    return out;
                };
                if geph.taun.abs() > 1.0 {
                    return out;
                }
                let mut t = o.time.timeadd(-pr / CLIGHT);
                let dt = mrtk_nav::satpos::geph2clk(t, geph);
                t = t.timeadd(-dt);
                let (rs, rsv, dts, ddts, var) =
                    finite_diff_pos6(t, |tx| mrtk_nav::satpos::geph2pos(tx, geph));
                out.rs = rs;
                out.rsv = rsv;
                out.dts = dts;
                out.ddts = ddts;
                out.var = var;
                out.ok = true;
                return out;
            }
            let Some(eph) = nav.eph_for(o.sat, o.time) else {
                return out;
            };
            let mut t = o.time.timeadd(-pr / CLIGHT);
            let Some(dt) = mrtk_nav::ephclk::ephclk_with(t, eph) else {
                return out;
            };
            t = t.timeadd(-dt);
            let sp = satpos_eph(t, eph);
            if sp.rs == [0.0; 3] {
                if std::env::var("SPP_DEBUG").is_ok() {
                    eprintln!(
                        "satposs sat {}: kepler zero t-toc={:.1} a={:.3e}",
                        o.sat,
                        t.timediff(&eph.toc),
                        eph.a
                    );
                }
                return out;
            }
            let (rs, rsv, dts, ddts, var) = finite_diff_pos6(t, |tx| satpos_eph(tx, eph));
            out.rs = rs;
            out.rsv = rsv;
            out.dts = dts;
            out.ddts = ddts;
            out.var = var;
            out.ok = true;
            out
        })
        .collect()
}

fn sqr(x: f64) -> f64 {
    x * x
}

fn spp_sysbit(sys: NavSys) -> u32 {
    match sys {
        NavSys::Gps => SYS_GPS,
        NavSys::Sbs => SYS_SBS,
        NavSys::Glo => SYS_GLO,
        NavSys::Gal => SYS_GAL,
        NavSys::Qzs => SYS_QZS,
        NavSys::Cmp => SYS_CMP,
        NavSys::Irn => SYS_IRN,
    }
}

fn iflc_code_freq(obs: &SppObs, nav: &Nav, secondary: bool) -> f64 {
    let code = if secondary { obs.code2 } else { obs.code };
    let fcn = if obs.sys == NavSys::Glo {
        nav.geph_for(obs.sat, obs.time).map(|g| g.frq).unwrap_or(0)
    } else {
        0
    };
    let f = if code != 0 {
        code2freq(spp_sysbit(obs.sys), code, fcn, None)
    } else {
        0.0
    };
    if f != 0.0 {
        return f;
    }
    // Synthetic and legacy call sites may not carry OBSCODES metadata. Keep the
    // historical nominal-frequency fallback there; production receiver lanes
    // populate code/code2 and therefore take the upstream sat2freq path above.
    if secondary {
        if obs.sys == NavSys::Glo {
            1.246e9 + fcn as f64 * 0.4375e6
        } else {
            freq2_of(obs.sys)
        }
    } else if obs.sys == NavSys::Glo {
        1.602e9 + fcn as f64 * 0.5625e6
    } else {
        freq1_of(obs.sys)
    }
}

fn first_eph_tgd_m(nav: &Nav, sat: i32, idx: usize) -> f64 {
    // fidelity: gettgd — a storage-order scan for the first ephemeris of the
    // satellite, deliberately not seleph/closest-toe selection.
    nav.eph
        .iter()
        .find(|e| e.sat == sat)
        .map(|e| e.tgd[idx] * CLIGHT)
        .unwrap_or(0.0)
}

fn dcb_corrected_p(obs: &SppObs, nav: &Nav, p: f64, secondary: bool) -> f64 {
    // fidelity: prange P1-C1/P2-C2 correction — GPS/GLONASS C/A observations
    // only; cbias slots 1/2 are C1->P1 and C2->P2 respectively.
    if !matches!(obs.sys, NavSys::Gps | NavSys::Glo)
        || !(1..=mrtk_nav::eph::MAXSAT as i32).contains(&obs.sat)
    {
        return p;
    }
    const CODE_L1C: u8 = 1;
    const CODE_L2C: u8 = 14;
    let cb = nav.cbias[(obs.sat - 1) as usize];
    if !secondary && obs.code == CODE_L1C {
        p + cb[1]
    } else if secondary && obs.code2 == CODE_L2C {
        p + cb[2]
    } else {
        p
    }
}

/// ionosphere-free pseudorange. fidelity: the IONOOPT_IFLC branch of upstream
/// prange; extracted as one seam so frequency/TGD oracle behavior is directly
/// testable instead of being inferred through a full least-squares solution.
fn iflc_pseudorange(obs: &SppObs, nav: &Nav, opt: &SppOptions) -> f64 {
    let f1s = iflc_code_freq(obs, nav, false);
    let mut f2s = iflc_code_freq(obs, nav, true);
    if obs.sys == NavSys::Qzs && opt.freq2_qzs > 0.0 && obs.code2 == 0 {
        // Legacy metadata-less fallback only. When the receiver lane carries the
        // observed code, upstream sat2freq uses that code's own band rather than
        // the nominal slot frequency.
        f2s = opt.freq2_qzs;
    }
    if f1s <= 0.0 || f2s <= 0.0 {
        return 0.0;
    }
    let p1 = dcb_corrected_p(obs, nav, obs.p, false);
    let mut p2 = dcb_corrected_p(obs, nav, obs.p2, true);
    let gamma = (f1s / f2s).powi(2);
    if obs.sys == NavSys::Gal {
        // fidelity: prange — F/NAV clocks use BGD(E1,E5a); I/NAV uses
        // BGD(E1,E5b), so only the F/NAV lane needs the differential TGD.
        if nav.getseleph(2) != 0 {
            let tgd0 = first_eph_tgd_m(nav, obs.sat, 0);
            let tgd1 = first_eph_tgd_m(nav, obs.sat, 1);
            p2 -= tgd0 - tgd1;
        }
        return (p2 - gamma * p1) / (1.0 - gamma);
    }
    if obs.sys == NavSys::Cmp {
        // fidelity: prange — BDS broadcast clocks are referred to B3I, so the
        // ionosphere-free combination carries the frequency-weighted B1I/B3I
        // group-delay correction. CODE_L2I is B1I; CODE_L1P is B1Cp; other B1
        // pilot/data lanes use TGD_B1Cp+ISC_B1Cd exactly as upstream.
        const CODE_L2I: u8 = 40;
        const CODE_L1P: u8 = 2;
        let tgd = |idx: usize| first_eph_tgd_m(nav, obs.sat, idx);
        let b1 = if obs.code == CODE_L2I || obs.code == 0 {
            tgd(0)
        } else if obs.code == CODE_L1P {
            tgd(2)
        } else {
            tgd(2) + tgd(4)
        };
        let b2 = tgd(1);
        return ((p2 - gamma * p1) - (b2 - gamma * b1)) / (1.0 - gamma);
    }
    (p2 - gamma * p1) / (1.0 - gamma)
}

/// one LSQ iteration assembling v/H/var. fidelity: rescode
#[allow(
    clippy::too_many_arguments,
    clippy::needless_range_loop,
    clippy::type_complexity,
    clippy::let_and_return,
    clippy::question_mark
)]
fn rescode(
    iter: usize,
    obs: &[SppObs],
    sd: &[SatData],
    x: &[f64],
    opt: &SppOptions,
    ion_gps: &[f64; 8],
    nav: &Nav,
    outp: &[bool],
) -> (
    Vec<f64>,
    Vec<f64>,
    Vec<f64>,
    Vec<[f64; 2]>,
    Vec<bool>,
    Vec<f64>,
    usize,
) {
    let n = obs.len();
    let rr = [x[0], x[1], x[2]];
    let dtr = x[3];
    let pos = ecef2pos(&rr);
    let mut v = Vec::with_capacity(n + NT);
    let mut h = Vec::with_capacity((n + NT) * NX);
    let mut var = Vec::with_capacity(n + NT);
    let mut azels = vec![[0.0; 2]; n];
    let mut vsat = vec![false; n];
    let mut resp = vec![0.0; n];
    let mut mask = [false; NT];
    mask[0] = false;
    let mut ns = 0usize;

    let mut drop_stat = [0usize; 8];
    for i in 0..n {
        let si_out = obs[i].sat.saturating_sub(1).max(0) as usize;
        if si_out < outp.len() && outp[si_out] {
            continue;
        }
        if !sd[i].ok {
            drop_stat[0] += 1;
            continue;
        }
        let Some(si) = sys_index_or_base(obs[i].sys, obs[i].sat) else {
            drop_stat[1] += 1;
            continue;
        };
        let (r, e) = geodist(&sd[i].rs, &rr);
        if r <= 0.0 {
            continue;
        }
        // fidelity: upstream leaves azel zeroed on iteration 0; the first
        // elevation-dependent error therefore uses the MIN_EL clamp rather
        // than the true elevation, and the elevation/SNR masks are not tested
        let mut azel = [0.0; 2];
        let mut dion = 0.0;
        let mut vion = 0.0;
        let mut dtrp = 0.0;
        let mut vtrp = 0.0;
        if iter > 0 {
            let (el, azel0) = satazel(&pos, &e);
            azel = azel0;
            azels[i] = azel;
            if el < opt.elmin {
                continue;
            }
            // fidelity: snrmask in rescode — test the primary slot and, for
            // IFLC, the actually-used second frequency rather than a fixed slot.
            if testsnr(0, 0, azel[1], obs[i].snr, &opt.snrmask)
                || (opt.use_iflc
                    && testsnr(0, obs[i].freq2_idx, azel[1], obs[i].snr2, &opt.snrmask))
            {
                continue;
            }
            if opt.iono_brdc {
                dion = ionmodel(obs[i].time, ion_gps, &pos, &azel);
                vion = sqr(dion * ERR_BRDCI);
                // fidelity: scale by (FREQ1/freq)^2 of the used frequency
                let f1 = freq1_of(obs[i].sys);
                let fact = (1.57542e9 / f1).powi(2);
                dion *= fact;
                vion *= fact * fact;
            } else if opt.iono_off_error {
                vion = 5.0f64.powi(2);
            }
            if opt.trop_saas {
                dtrp = tropmodel(&pos, &azel, REL_HUMI);
                vtrp = sqr(ERR_SAAS / (azel[1].sin() + 0.1));
            } else if opt.trop_off_error {
                vtrp = 3.0f64.powi(2);
            }
        }
        let p_raw = dcb_corrected_p(&obs[i], nav, obs[i].p, false);
        if obs[i].p == 0.0 {
            continue;
        }
        // fidelity: prange — TGD correction for BDS/GAL single-frequency
        let eph = nav.eph_for(obs[i].sat, obs[i].time);
        // fidelity: satexclude — QZSS LNAV health bits cleared per IS-QZSS-PNT-006,
        // BDS reserved bits masked; nonzero remainder => excluded
        if let Some(e) = eph {
            let mut svh = e.svh;
            match obs[i].sys {
                NavSys::Qzs => {
                    if (svh & 0x11) == 0x01 {
                        svh &= !0x01;
                    } else if (svh & 0x11) == 0x10 {
                        svh &= !0x10;
                    }
                }
                NavSys::Cmp => svh &= !0x1D,
                NavSys::Glo => {
                    // fidelity: GLONASS ICD health — only bit0/bit3/bits1-2=01
                    // exclude; other bits benign (upstream satexclude)
                    if (svh & 9) != 0 || (svh & 6) == 4 {
                        continue;
                    }
                    svh = 0;
                }
                _ => {}
            }
            if svh != 0 {
                continue;
            }
        }
        // fidelity: satexclude — reject excessive URA variance (MAX_VAR_EPH = 300² m²)
        if sd[i].var > 300.0 * 300.0 {
            continue;
        }
        // fidelity: dual-frequency ionosphere-free combination when both frequencies
        // are present (upstream nf=2 default); the IF combination eliminates the
        // first-order ionosphere so the broadcast-iono correction is skipped.
        // Constellation/code-specific TGD handling lives in prange.
        // fidelity: prange — when IFLC is selected a missing second frequency
        // rejects the satellite rather than silently downgrading to single-frequency
        if opt.use_iflc && obs[i].p2 == 0.0 {
            continue;
        }
        let (p, iono_free, vmeas) = if opt.use_iflc {
            (iflc_pseudorange(&obs[i], nav, opt), true, 0.0)
        } else {
            (
                p_raw - tgd_corr(obs[i].sys, nav, obs[i].sat),
                false,
                ERR_CBIAS * ERR_CBIAS,
            )
        };
        if p == 0.0 {
            continue;
        }
        if iono_free {
            dion = 0.0;
            vion = 0.0;
        }
        let mut vi = p - (r + dtr - CLIGHT * sd[i].dts + dion + dtrp);
        let mut row = [0.0f64; NX];
        row[0] = -e[0];
        row[1] = -e[1];
        row[2] = -e[2];
        row[3] = 1.0;
        if si > 0 {
            vi -= x[3 + si];
            row[3 + si] = 1.0;
            mask[si - 1 + 1] = true; // mask indexed by system slot 1..NT-1
        } else {
            mask[0] = true;
        }
        v.push(vi);
        h.extend_from_slice(&row);
        vsat[i] = true;
        resp[i] = vi;
        ns += 1;
        let vari = varerr(opt, azel[1], obs[i].snr, obs[i].sys) + sd[i].var + vmeas + vion + vtrp;
        var.push(vari);
    }
    if std::env::var("SPP_DROP").is_ok() {
        eprintln!(
            "drop: sd_bad={} sysidx={} total_in={} ns={}",
            drop_stat[0], drop_stat[1], n, ns
        );
    }
    // constraint rows to avoid rank deficiency. fidelity: rescode tail
    for i in 0..NT {
        if mask[i] {
            continue;
        }
        v.push(0.0);
        let mut row = [0.0f64; NX];
        row[3 + i] = 1.0;
        h.extend_from_slice(&row);
        var.push(0.01);
    }
    (v, h, var, azels, vsat, resp, ns)
}

/// primary-frequency (slot-0) carrier per system. fidelity: code2freq for the
/// current signal plan (L1 C/A-family and B1I)
fn freq2_of(sys: NavSys) -> f64 {
    match sys {
        NavSys::Gps => 1.22760e9, // L2
        // fidelity: default QZSS obsdef slot1 is L5; L2 occupies slot2
        NavSys::Qzs => 1.17645e9,
        NavSys::Glo => 1.24600e9, // G2 (base, channel-dependent in reality)
        NavSys::Gal => 1.17645e9, // E5a
        NavSys::Cmp => 1.26852e9, // B3I (default obsdef second slot)
        _ => 0.0,
    }
}

fn freq1_of(sys: NavSys) -> f64 {
    const FREQ1: f64 = 1.57542e9;
    const FREQ1_CMP: f64 = 1.561098e9;
    match sys {
        NavSys::Cmp => FREQ1_CMP,
        _ => FREQ1,
    }
}

/// TGD correction term (m) for single-frequency pseudorange.
/// fidelity: upstream gettgd deliberately scans the sorted nav table for the
/// first ephemeris with the satellite number, not the time-selected ephemeris
/// used for satellite position. That ordering quirk is observable when a
/// Galileo IODnav update changes BGD.
fn tgd_corr(sys: NavSys, nav: &Nav, sat: i32) -> f64 {
    // fidelity: prange single-frequency branches —
    // GPS/QZS L1: tgd[0] (TGD); BDS B1I: tgd[0] (TGD_B1I);
    // Galileo default I/NAV: tgd[1] (BGD E1E5b)
    match sys {
        NavSys::Gps | NavSys::Qzs | NavSys::Cmp => first_eph_tgd_m(nav, sat, 0),
        NavSys::Gal => first_eph_tgd_m(nav, sat, 1),
        _ => 0.0,
    }
}

fn sys_index_or_base(sys: NavSys, sat: i32) -> Option<usize> {
    // returns 0 for base (GPS/SBS), or 1..NT-1 offset index into x[3+i]
    match sys {
        NavSys::Gps | NavSys::Sbs => Some(0),
        NavSys::Glo => Some(1),
        NavSys::Gal => Some(2),
        NavSys::Cmp => {
            let (_, prn) = mrtk_nav::satpos::satsys(sat);
            if mrtk_nav::bds::is_bds2prn(prn) {
                Some(6) // configured BDS-2
            } else {
                Some(3) // BDS-3
            }
        }
        NavSys::Irn => Some(4),
        NavSys::Qzs => Some(5),
    }
}

/// IGG-III three-segment equivalent-weight factor. fidelity: upstream #116 P2
fn igg3_weight(rt: f64, k0: f64, k1: f64) -> f64 {
    let a = rt.abs();
    if a <= k0 {
        return 1.0;
    }
    if a <= k1 {
        let t = (k1 - a) / (k1 - k0);
        return (k0 / a) * t * t;
    }
    0.0
}

/// median of absolute values. fidelity: upstream median_abs scratch semantics
fn median_abs(x: &[f64]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    let mut work: Vec<f64> = x.iter().map(|v| v.abs()).collect();
    work.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = work.len();
    if n % 2 == 1 {
        work[n / 2]
    } else {
        0.5 * (work[n / 2 - 1] + work[n / 2])
    }
}

#[cfg(feature = "lapack-ffi")]
fn solve_weighted(hc: &[f64], v: &[f64], nx: usize, nv: usize) -> Option<(Vec<f64>, Mat)> {
    // fidelity: upstream lsq — BLAS normal-equation formation and LAPACK inverse.
    let (dx, q) = mrtk_core::lapack::lsq(hc, v, nx, nv)?;
    Some((dx, Mat::from_col_major(nx, nx, q)))
}

#[cfg(not(feature = "lapack-ffi"))]
fn solve_weighted(hc: &[f64], v: &[f64], nx: usize, nv: usize) -> Option<(Vec<f64>, Mat)> {
    // fallback for minimal builds: same normal equations, upstream embedded-matrix arithmetic
    let mut a = Mat::zeros(nx, nx);
    let mut b = vec![0.0; nx];
    for i in 0..nv {
        let vi = v[i];
        for c in 0..nx {
            let hci = hc[c + i * nx];
            b[c] += hci * vi;
            for d in 0..nx {
                let cur = a.get(c, d) + hci * hc[d + i * nx];
                a.set(c, d, cur);
            }
        }
    }
    if mrtk_core::linalg::matinv(&mut a).is_err() {
        return None;
    }
    let mut dx = vec![0.0; nx];
    for c in 0..nx {
        let mut acc = 0.0;
        for d in 0..nx {
            acc += a.get(c, d) * b[d];
        }
        dx[c] = acc;
    }
    Some((dx, a))
}

/// weighted least squares solve. fidelity: estpos core — rows are sigma-standardized,
/// then upstream lsq solves the unweighted weighted-row system
#[allow(clippy::needless_range_loop)]
fn lsq(h: &[f64], v: &[f64], var: &[f64], nx: usize) -> Option<(Vec<f64>, Mat)> {
    let nv = v.len();
    // fidelity: rescode already stores H in upstream layout — the transpose of
    // the design matrix, column-major nx x nv (parameter index first in each row)
    let mut hc = h.to_vec();
    let mut vw = v.to_vec();
    for i in 0..nv {
        let sig = var[i].sqrt();
        vw[i] /= sig;
        for c in 0..nx {
            hc[c + i * nx] /= sig;
        }
    }
    solve_weighted(&hc, &vw, nx, nv)
}

/// loss-of-lock / Doppler-consistent phase-rate slip detection for the
/// pntpos-private TDCP lane. fidelity: spp_detslp (#116 P4)
fn spp_detslp(obs: &[SppObs], state: &SppTdcpState, thresdop: f64) -> Vec<bool> {
    let n = obs.len();
    let mut slip = vec![false; n];
    let mut dif = vec![0.0; n];
    let mut valid = vec![false; n];
    let mut mean = 0.0;
    let mut ndop = 0usize;

    for (i, o) in obs.iter().enumerate() {
        slip[i] = (o.lli & 1) != 0;
        let si = (o.sat - 1) as usize;
        if o.sat < 1 || si >= state.sph.len() {
            continue;
        }
        if thresdop <= 0.0 || o.l == 0.0 || o.d == 0.0 || state.sph[si] == 0.0 {
            continue;
        }
        let tt = o.time.timediff(&state.spt[si]);
        if tt.abs() < DTTOL || tt.abs() > 3.0 {
            continue;
        }
        let dph = (o.l - state.sph[si]) / tt;
        let dpt = -upstream_obsd(o.d);
        dif[i] = dph - dpt;
        valid[i] = true;
        if dif[i].abs() < 3.0 * thresdop {
            mean += dif[i];
            ndop += 1;
        }
    }
    if ndop == 0 {
        return slip;
    }
    mean /= ndop as f64;
    for i in 0..n {
        if valid[i] && (dif[i] - mean).abs() > thresdop {
            slip[i] = true;
        }
    }
    slip
}

fn upstream_obsd(d: f64) -> f64 {
    // fidelity: upstream obsd_t stores Doppler as float; every obsD() consumer
    // sees that quantization even though surrounding arithmetic is double.
    (d as f32) as f64
}

#[allow(clippy::too_many_arguments)]
fn resdop(
    obs: &[SppObs],
    sd: &[SatData],
    nav: &Nav,
    rr: &[f64; 3],
    x: &[f64; 4],
    azel: &[[f64; 2]],
    vsat: &[bool],
    err: f64,
    state: &SppTdcpState,
    slip: &[bool],
    tdcp: bool,
) -> (Vec<f64>, Vec<f64>) {
    let pos = ecef2pos(rr);
    let em = xyz2enu(&pos);
    let mut v = Vec::new();
    let mut h = Vec::new();

    for (i, o) in obs.iter().enumerate() {
        // fidelity: upstream resdop resolves the primary signal through sigplan
        // and passes its OBSCODES entry to sat2freq. iflc_code_freq is the same
        // production code-aware path with the legacy metadata-less fallback.
        let freq = iflc_code_freq(o, nav, false);
        if freq == 0.0
            || i >= sd.len()
            || !vsat.get(i).copied().unwrap_or(false)
            || sd[i].rsv.iter().map(|x| x * x).sum::<f64>().sqrt() <= 0.0
        {
            continue;
        }
        let lam = CLIGHT / freq;
        let si = (o.sat - 1) as usize;

        let mut meas = 0.0;
        let mut sig = 0.0;
        let mut use_meas = false;
        if tdcp
            && o.sat >= 1
            && si < state.sph.len()
            && !slip.get(i).copied().unwrap_or(false)
            && o.l != 0.0
            && state.sph[si] != 0.0
        {
            let tt = o.time.timediff(&state.spt[si]);
            if tt.abs() >= DTTOL && tt.abs() <= 3.0 {
                meas = (o.l - state.sph[si]) / tt;
                sig = ERR_TDCP;
                use_meas = true;
            }
        }
        if !use_meas && o.d != 0.0 {
            meas = -upstream_obsd(o.d);
            sig = if err <= 0.0 { 1.0 } else { err * lam };
            use_meas = true;
        }
        if !use_meas {
            continue;
        }

        // ENU LOS from az/el, rotated back into ECEF as upstream matmul("TN")
        let az = azel.get(i).copied().unwrap_or([0.0; 2]);
        let cosel = az[1].cos();
        let a = [az[0].sin() * cosel, az[0].cos() * cosel, az[1].sin()];
        let mut e = [0.0; 3];
        for j in 0..3 {
            e[j] = em[j] * a[0] + em[3 + j] * a[1] + em[6 + j] * a[2];
        }

        let vs = [
            sd[i].rsv[0] - x[0],
            sd[i].rsv[1] - x[1],
            sd[i].rsv[2] - x[2],
        ];
        let rate = vs[0] * e[0]
            + vs[1] * e[1]
            + vs[2] * e[2]
            + OMGE / CLIGHT
                * (sd[i].rsv[1] * rr[0] + sd[i].rs[1] * x[0]
                    - sd[i].rsv[0] * rr[1]
                    - sd[i].rs[0] * x[1]);
        v.push((meas * lam - (rate + x[3] - CLIGHT * sd[i].ddts)) / sig);
        h.extend_from_slice(&[-e[0] / sig, -e[1] / sig, -e[2] / sig, 1.0 / sig]);
    }
    (v, h)
}

/// TDCP-primary/Doppler-fallback receiver velocity. fidelity: estvel
#[allow(clippy::too_many_arguments)]
fn estvel(
    obs: &[SppObs],
    sd: &[SatData],
    nav: &Nav,
    opt: &SppOptions,
    rr: &[f64; 3],
    azel: &[[f64; 2]],
    vsat: &[bool],
    state: &SppTdcpState,
    slip: &[bool],
) -> Option<([f64; 3], [f64; 6])> {
    let mut x = [0.0f64; 4];
    for _ in 0..10 {
        let (v, h) = resdop(
            obs, sd, nav, rr, &x, azel, vsat, opt.err[4], state, slip, opt.tdcp,
        );
        let nv = v.len();
        if nv < 4 {
            return None;
        }
        let ones = vec![1.0; nv];
        let (dx, q) = lsq(&h, &v, &ones, 4)?;
        for i in 0..4 {
            x[i] += dx[i];
        }
        if dx.iter().map(|v| v * v).sum::<f64>().sqrt() < 1e-6 {
            return Some((
                [x[0], x[1], x[2]],
                [
                    // upstream sol_t::qv is float, like qr
                    q.get(0, 0) as f32 as f64,
                    q.get(1, 1) as f32 as f64,
                    q.get(2, 2) as f32 as f64,
                    q.get(1, 0) as f32 as f64,
                    q.get(2, 1) as f32 as f64,
                    q.get(2, 0) as f32 as f64,
                ],
            ));
        }
    }
    None
}

fn update_tdcp_state(obs: &[SppObs], state: &mut SppTdcpState) {
    for o in obs {
        if o.sat < 1 || o.sat as usize > state.sph.len() {
            continue;
        }
        let si = (o.sat - 1) as usize;
        state.sph[si] = o.l;
        state.spt[si] = o.time;
    }
}

/// previous realtime SPP solution snapshot used by upstream TDCP jump rejection
#[derive(Clone, Copy, Default)]
pub struct SppPrevSolution {
    pub time: Gtime,
    pub rr: [f64; 3],
    pub valid: bool,
}

/// iterative single point positioning. fidelity: estpos iteration + pntpos driver
pub fn pntpos(
    obs: &[SppObs],
    nav: &Nav,
    opt: &SppOptions,
    ion_gps: &[f64; 8],
) -> Option<SppSolution> {
    let mut x = [0.0f64; NX];
    pntpos_with_init(obs, nav, opt, ion_gps, &mut x)
}

fn attach_doppler_velocity(
    mut solution: SppSolution,
    obs: &[SppObs],
    sd: &[SatData],
    nav: &Nav,
    opt: &SppOptions,
    azels: &[[f64; 2]],
    vsat: &[bool],
) -> SppSolution {
    if !solution.converged {
        return solution;
    }
    /* upstream post-processing pntpos passes ssat=NULL. estvel therefore does
    not use TDCP carrier memory, but still converges from Doppler observables. */
    let mut velopt = opt.clone();
    velopt.tdcp = false;
    let state = SppTdcpState::default();
    let slip = vec![false; obs.len()];
    if let Some((vel, qv)) = estvel(
        obs,
        sd,
        nav,
        &velopt,
        &solution.rr,
        azels,
        vsat,
        &state,
        &slip,
    ) {
        solution.vel = vel;
        solution.qv = qv;
    }
    solution
}

/// fidelity: postpos warm-start — upstream carries the solution state across
/// epochs and seeds the first epoch from the RINEX approximate position.
/// x0 is the in/out solver state: seed it with the initial receiver position
/// (and optionally prior clock states); it is updated in place.
pub fn pntpos_with_init(
    obs: &[SppObs],
    nav: &Nav,
    opt: &SppOptions,
    ion_gps: &[f64; 8],
    x0: &mut [f64; NX],
) -> Option<SppSolution> {
    if obs.is_empty() {
        return None;
    }
    let sd = satposs(obs, nav);
    pntpos_core(obs, &sd, nav, opt, ion_gps, x0)
        .map(|out| attach_doppler_velocity(out.solution, obs, &sd, nav, opt, &out.azels, &out.vsat))
}

/// realtime enhanced-seed positioning with upstream TDCP velocity and jump
/// rejection. `state` is the pntpos-private carrier memory; `prev` is the
/// previous solution snapshot before this epoch overwrote it.
pub fn pntpos_with_init_tdcp(
    obs: &[SppObs],
    nav: &Nav,
    opt: &SppOptions,
    ion_gps: &[f64; 8],
    x0: &mut [f64; NX],
    state: &mut SppTdcpState,
    prev: &SppPrevSolution,
) -> Option<SppSolution> {
    if obs.is_empty() {
        return None;
    }
    let sd = satposs(obs, nav);
    // slip detection must use the previous-epoch carrier memory before it is
    // unconditionally refreshed at the end of pntpos
    let slip = if opt.tdcp {
        spp_detslp(obs, state, opt.thresdop)
    } else {
        vec![false; obs.len()]
    };
    let Some(out) = pntpos_core(obs, &sd, nav, opt, ion_gps, x0) else {
        update_tdcp_state(obs, state);
        return None;
    };
    let mut solution = out.solution;
    let mut reject = false;
    if solution.converged {
        if let Some((vel, qv)) = estvel(
            obs,
            &sd,
            nav,
            opt,
            &solution.rr,
            &out.azels,
            &out.vsat,
            state,
            &slip,
        ) {
            if opt.tdcp && prev.valid {
                let tt = obs[0].time.timediff(&prev.time);
                if tt.abs() > DTTOL && tt.abs() <= 3.0 {
                    let d = [
                        (solution.rr[0] - prev.rr[0]) - vel[0] * tt,
                        (solution.rr[1] - prev.rr[1]) - vel[1] * tt,
                        (solution.rr[2] - prev.rr[2]) - vel[2] * tt,
                    ];
                    let dn = d.iter().map(|v| v * v).sum::<f64>().sqrt();
                    let thr = if opt.tdcpjump > 0.0 {
                        opt.tdcpjump
                    } else {
                        5.0
                    };
                    if dn > thr {
                        reject = true;
                    }
                }
            }
            solution.vel = vel;
            solution.qv = qv;
        }
    }
    solution.rejected = reject;
    update_tdcp_state(obs, state);
    Some(solution)
}

/// positioning with externally supplied satellite positions/clocks (e.g. precise
/// ephemeris). fidelity: upstream pntpos is ephemeris-source agnostic — satposs
/// dispatches broadcast/precise/SSR before the identical LSQ core.
pub fn pntpos_ext(
    obs: &[SppObs],
    sd: &[SatData],
    nav: &Nav,
    opt: &SppOptions,
    ion_gps: &[f64; 8],
    x0: &mut [f64; NX],
) -> Option<SppSolution> {
    if obs.is_empty() {
        return None;
    }
    pntpos_core(obs, sd, nav, opt, ion_gps, x0)
        .map(|out| attach_doppler_velocity(out.solution, obs, sd, nav, opt, &out.azels, &out.vsat))
}

/// iterative large-residual satellite exclusion. fidelity: exclsat —
/// the decision uses the previous iteration's resp/vsat, persists exclusions
/// for the rest of the epoch, and is intentionally not re-run once any
/// satellite has been excluded.
fn exclsat(resp: &[f64], vsat: &[bool], obs: &[SppObs], thres: f64, outp: &mut [bool]) {
    if outp.iter().any(|v| *v) {
        return;
    }
    let mut v2 = 0.0;
    let mut j = 0usize;
    for (i, valid) in vsat.iter().enumerate() {
        if *valid {
            v2 += resp[i] * resp[i];
            j += 1;
        }
    }
    if j == 0 || v2 / j as f64 > thres * thres {
        return;
    }
    for (i, valid) in vsat.iter().enumerate() {
        if !*valid || resp[i] * resp[i] <= thres * thres {
            continue;
        }
        let si = obs[i].sat.saturating_sub(1).max(0) as usize;
        if si < outp.len() {
            outp[si] = true;
        }
    }
}

struct CoreOut {
    solution: SppSolution,
    azels: Vec<[f64; 2]>,
    vsat: Vec<bool>,
    resp: Vec<f64>,
}

/// chi-square(n) table at alpha=0.001. fidelity: mrtk_spp.c chisqr
const CHISQR: [f64; 100] = [
    10.8, 13.8, 16.3, 18.5, 20.5, 22.5, 24.3, 26.1, 27.9, 29.6, 31.3, 32.9, 34.5, 36.1, 37.7, 39.3,
    40.8, 42.3, 43.8, 45.3, 46.8, 48.3, 49.7, 51.2, 52.6, 54.1, 55.5, 56.9, 58.3, 59.7, 61.1, 62.5,
    63.9, 65.2, 66.6, 68.0, 69.3, 70.7, 72.1, 73.4, 74.7, 76.0, 77.3, 78.6, 80.0, 81.3, 82.6, 84.0,
    85.4, 86.7, 88.0, 89.3, 90.6, 91.9, 93.3, 94.7, 96.0, 97.4, 98.7, 100.0, 101.0, 102.0, 103.0,
    104.0, 105.0, 107.0, 108.0, 109.0, 110.0, 112.0, 113.0, 114.0, 115.0, 116.0, 118.0, 119.0,
    120.0, 122.0, 123.0, 125.0, 126.0, 127.0, 128.0, 129.0, 131.0, 132.0, 133.0, 134.0, 135.0,
    137.0, 138.0, 139.0, 140.0, 142.0, 143.0, 144.0, 145.0, 147.0, 148.0, 149.0,
];

/// validate a converged solution. fidelity: upstream valsol — chi-square over
/// the standardized residual vector (including rank constraints), then GDOP
/// over satellites surviving rescode.
fn valsol(azels: &[[f64; 2]], vsat: &[bool], opt: &SppOptions, v: &[f64]) -> bool {
    let nv = v.len();
    let vv: f64 = v.iter().map(|x| x * x).sum();
    if nv > NX {
        if let Some(cs) = CHISQR.get(nv - NX - 1) {
            if vv > *cs && !opt.ign_chierr {
                return false;
            }
        }
    }
    let mut valid_azels = Vec::new();
    for (i, valid) in vsat.iter().enumerate() {
        if *valid {
            valid_azels.push(azels[i]);
        }
    }
    let dop = mrtk_core::coord::dops(&valid_azels, opt.elmin);
    dop[0] > 0.0 && dop[0] <= opt.maxgdop
}

/// upstream estpos without the outer RAIM retry. Returns Some only for a
/// converged and (when enabled) validated solution.
fn estpos_core(
    obs: &[SppObs],
    sd: &[SatData],
    nav: &Nav,
    opt: &SppOptions,
    ion_gps: &[f64; 8],
    x0: &mut [f64; NX],
) -> Option<CoreOut> {
    let time = obs[0].time;
    let mut x = *x0;
    let mut azels = vec![[0.0; 2]; obs.len()];
    let mut vsat = vec![false; obs.len()];
    let mut resp = vec![0.0; obs.len()];
    let mut outp = vec![false; 300];
    let mut nv_prev = 0usize;

    for iter in 0..opt.max_iter {
        if iter > 0 && nv_prev > opt.rejeminsat && opt.rejethres > 0.0 {
            exclsat(&resp, &vsat, obs, opt.rejethres, &mut outp);
        }
        let (v, h, var, az, vs, rs, n) = rescode(iter, obs, sd, &x, opt, ion_gps, nav, &outp);
        azels = az;
        vsat = vs;
        resp = rs;
        let ns = n;
        nv_prev = v.len();
        // fidelity: upstream tests the residual row count including the
        // rank-deficiency constraints, not only the satellite count
        if nv_prev < NX {
            return None;
        }

        // fidelity: upstream standardizes rows before robust weighting and
        // validates the pre-robust standardized residuals.
        let vstd: Vec<f64> = v
            .iter()
            .zip(var.iter())
            .map(|(vi, vari)| vi / vari.sqrt())
            .collect();

        // fidelity: upstream #116 P2 — IGG-III robust re-weighting applies
        // from the second Gauss-Newton step to the pseudorange rows only,
        // after sigma standardization.
        let gated = opt.robust == 1 && iter >= 1 && ns >= 5;
        let ls = if gated {
            let k0 = if opt.robustk[0] > 0.0 {
                opt.robustk[0]
            } else {
                1.5
            };
            let k1 = if opt.robustk[1] > 0.0 {
                opt.robustk[1]
            } else {
                4.0
            };
            let mut s0 = 1.4826 * median_abs(&vstd[..ns]);
            if s0 < 1.0 {
                s0 = 1.0;
            }
            let mut vlsq = vstd.clone();
            let mut hlsq = vec![0.0; h.len()];
            for (j, row) in h.chunks(NX).enumerate() {
                let sig = var[j].sqrt();
                for (k, value) in row.iter().enumerate() {
                    hlsq[j * NX + k] = value / sig;
                }
            }
            for j in 0..ns {
                let w = igg3_weight(vstd[j] / s0, k0, k1).sqrt();
                vlsq[j] *= w;
                for k in 0..NX {
                    hlsq[j * NX + k] *= w;
                }
            }
            let ones = vec![1.0; vlsq.len()];
            lsq(&hlsq, &vlsq, &ones, NX)
        } else {
            lsq(&h, &v, &var, NX)
        };
        let Some((dx, q)) = ls else {
            return None;
        };
        for i in 0..NX {
            x[i] += dx[i];
        }
        // fidelity: upstream convergence norm spans all NX states, including
        // receiver clock/system offsets — not only receiver position
        if dx.iter().map(|v| v * v).sum::<f64>().sqrt() < 1e-4 {
            // upstream writes the converged state to sol before validation;
            // even a rejected solution therefore becomes the next warm start
            // when no RAIM retry succeeds.
            *x0 = x;
            if opt.raim_fde && !valsol(&azels, &vsat, opt, &vstd) {
                return None;
            }
            let dop = mrtk_core::coord::dops(&azels, opt.elmin);
            return Some(CoreOut {
                solution: SppSolution {
                    // fidelity: estpos solution time is receiver-clock-corrected;
                    // sol_t::dtr is seconds while the solver clock states are metres
                    time: time.timeadd(-x[3] / CLIGHT),
                    rr: [x[0], x[1], x[2]],
                    dtr: x[3..3 + NT]
                        .iter()
                        .map(|v| v / CLIGHT)
                        .collect::<Vec<_>>()
                        .try_into()
                        .unwrap(),
                    xclk: x[3..3 + NT].try_into().unwrap(),
                    // fidelity: upstream sol_t::qr is float, so the covariance
                    // quantum is fixed before soltocov/covenu output rotation
                    qr: [
                        q.get(0, 0) as f32 as f64,
                        q.get(1, 1) as f32 as f64,
                        q.get(2, 2) as f32 as f64,
                        q.get(1, 0) as f32 as f64,
                        q.get(2, 1) as f32 as f64,
                        q.get(2, 0) as f32 as f64,
                    ],
                    ns,
                    dops: dop,
                    vel: [0.0; 3],
                    qv: [0.0; 6],
                    converged: true,
                    rejected: false,
                    azels: azels.clone(),
                    vsat: vsat.clone(),
                    resp: resp.clone(),
                },
                azels,
                vsat,
                resp,
            });
        }
    }
    // fidelity: upstream estpos returns failure when MAXITR is exhausted; it
    // does not expose the non-converged partial state as a solution
    None
}

/// upstream raim_fde — retry estimation with one input satellite excluded at
/// a time and keep the lowest post-exclusion pseudorange RMS.
fn raim_fde(
    obs: &[SppObs],
    sd: &[SatData],
    nav: &Nav,
    opt: &SppOptions,
    ion_gps: &[f64; 8],
    x0: &mut [f64; NX],
) -> Option<CoreOut> {
    let n = obs.len();
    let mut best_rms = 100.0;
    let mut best: Option<(CoreOut, [f64; NX])> = None;

    for excluded in 0..n {
        let mut obs_e = Vec::with_capacity(n - 1);
        let mut sd_e = Vec::with_capacity(n - 1);
        for j in 0..n {
            if j == excluded {
                continue;
            }
            obs_e.push(obs[j]);
            sd_e.push(SatData {
                rs: sd[j].rs,
                rsv: sd[j].rsv,
                dts: sd[j].dts,
                ddts: sd[j].ddts,
                var: sd[j].var,
                ok: sd[j].ok,
            });
        }
        // fidelity: upstream sol_e is zero-initialized for every exclusion
        // retry; the fallback does not warm-start from the failed solution
        let mut xe = [0.0; NX];
        let Some(out) = estpos_core(&obs_e, &sd_e, nav, opt, ion_gps, &mut xe) else {
            continue;
        };
        let mut rms_e = 0.0;
        let mut nvsat = 0usize;
        for (valid, residual) in out.vsat.iter().zip(out.resp.iter()) {
            if *valid {
                rms_e += residual * residual;
                nvsat += 1;
            }
        }
        if nvsat < 5 {
            continue;
        }
        rms_e = (rms_e / nvsat as f64).sqrt();
        if rms_e > best_rms {
            continue;
        }

        // map the reduced-row outputs back to the original observation rows
        let mut azels = vec![[0.0; 2]; n];
        let mut vsat = vec![false; n];
        let mut resp = vec![0.0; n];
        let mut k = 0usize;
        for j in 0..n {
            if j == excluded {
                continue;
            }
            azels[j] = out.azels[k];
            vsat[j] = out.vsat[k];
            resp[j] = out.resp[k];
            k += 1;
        }
        let mut solution = out.solution;
        solution.azels = azels.clone();
        solution.vsat = vsat.clone();
        best = Some((
            CoreOut {
                solution,
                azels,
                vsat,
                resp,
            },
            xe,
        ));
        best_rms = rms_e;
    }

    let (out, xe) = best?;
    *x0 = xe;
    Some(out)
}

/// upstream estpos plus the optional outer RAIM FDE retry.
fn pntpos_core(
    obs: &[SppObs],
    sd: &[SatData],
    nav: &Nav,
    opt: &SppOptions,
    ion_gps: &[f64; 8],
    x0: &mut [f64; NX],
) -> Option<CoreOut> {
    if let Some(out) = estpos_core(obs, sd, nav, opt, ion_gps, x0) {
        return Some(out);
    }
    if opt.raim_fde && obs.len() >= 6 {
        return raim_fde(obs, sd, nav, opt, ion_gps, x0);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn satposs_searches_secondary_pseudorange_when_primary_is_absent() {
        // fidelity: upstream satposs scans all pseudorange slots only to compute
        // transmission-time satellite geometry; measurement selection still uses
        // the resolver-selected primary slot. The two-slot SppObs representation
        // can exactly cover the common L1-missing/L2-present case.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../mrtk-io/tests/data/07590920.05n");
        let nav = mrtk_io::rinex2_nav::read_rinex2_nav(&path).expect("rinex2 nav");
        let eph = nav.eph.iter().find(|e| e.sat == 1).expect("G01 ephemeris");
        let obs = SppObs {
            time: eph.toe,
            sat: 1,
            sys: NavSys::Gps,
            p: 0.0,
            p2: 21_000_000.0,
            ..Default::default()
        };
        let sd = satposs(&[obs], &nav);
        assert!(
            sd[0].ok,
            "upstream satposs searches any pseudorange for satellite geometry"
        );
    }

    #[test]
    fn iflc_prange_matches_upstream_galileo_fnnav_tgd_oracle() {
        // Direct upstream prange probe with arbitrary geometry-independent
        // pseudoranges: TGD(E1,E5a)=4ns and BGD(E1,E5b)=6ns. I/NAV leaves the
        // combination unadjusted; F/NAV shifts P2 by their difference.
        let mut nav = Nav::default();
        nav.eph.push(mrtk_nav::eph::Eph {
            sat: 201,
            tgd: [4e-9, 6e-9, 0.0, 0.0, 0.0, 0.0],
            ..Default::default()
        });
        let obs = SppObs {
            sat: 201,
            sys: NavSys::Gal,
            p: 23959858.0,
            p2: 23959862.0,
            code: 1,
            code2: 25,
            ..Default::default()
        };
        let opt = SppOptions::default();
        let inav = iflc_pseudorange(&obs, &nav, &opt);
        nav.setseleph(2, 1);
        let fnav = iflc_pseudorange(&obs, &nav, &opt);
        assert!((inav - 23959852.957582689822).abs() < 1e-9, "{inav:.12}");
        assert!((fnav - 23959852.201743349433).abs() < 1e-9, "{fnav:.12}");
    }

    #[test]
    fn iflc_prange_uses_first_matching_ephemeris_tgd_like_upstream_gettgd() {
        // upstream gettgd does not run seleph/time-of-ephemeris selection: it
        // scans nav.eph in storage order and uses the first entry for the sat.
        let mut nav = Nav::default();
        nav.eph.push(mrtk_nav::eph::Eph {
            sat: 131,
            toe: Gtime { sec: 0, frac: 0.0 },
            tgd: [5e-9, 7e-9, 0.0, 0.0, 0.0, 0.0],
            ..Default::default()
        });
        nav.eph.push(mrtk_nav::eph::Eph {
            sat: 131,
            toe: Gtime {
                sec: 1000,
                frac: 0.0,
            },
            tgd: [15e-9, 17e-9, 0.0, 0.0, 0.0, 0.0],
            ..Default::default()
        });
        let obs = SppObs {
            time: Gtime {
                sec: 1000,
                frac: 0.0,
            },
            sat: 131,
            sys: NavSys::Cmp,
            p: 22927236.390934065,
            p2: 22927234.01770445,
            code: 40,
            code2: 42,
            ..Default::default()
        };
        let actual = iflc_pseudorange(&obs, &nav, &SppOptions::default());
        let first_entry_oracle = 22927240.670177180320;
        assert!(
            (actual - first_entry_oracle).abs() < 1e-9,
            "actual {actual:.12} oracle {first_entry_oracle:.12} diff {:.3e}",
            actual - first_entry_oracle
        );
    }

    #[test]
    fn iflc_prange_uses_observed_bds_frequency_and_tgd_oracle() {
        // Direct upstream prange probe: C26 B1I/B3I, TGD_B1I=5ns,
        // TGD_B3I=7ns. The Rust regression that this catches used the
        // unrelated B2a frequency and omitted the BDS IF TGD correction.
        let mut nav = Nav::default();
        nav.eph.push(mrtk_nav::eph::Eph {
            sat: 131,
            tgd: [5e-9, 7e-9, 0.0, 0.0, 0.0, 0.0],
            ..Default::default()
        });
        let obs = SppObs {
            sat: 131,
            sys: NavSys::Cmp,
            p: 22927236.390934065,
            p2: 22927234.01770445,
            code: 40,  // CODE_L2I (B1I)
            code2: 42, // CODE_L6I (B3I)
            ..Default::default()
        };
        let actual = iflc_pseudorange(&obs, &nav, &SppOptions::default());
        let oracle = 22927240.670177180320;
        assert!(
            (actual - oracle).abs() < 1e-9,
            "actual {actual:.12} oracle {oracle:.12} diff {:.3e}",
            actual - oracle
        );
    }

    #[test]
    fn varerr_cn0_sigma_epsilon_matches_upstream_formula() {
        let mut opt = SppOptions::default();
        // isolate the C/N0 term from the elevation-only part
        opt.err[0] = 0.0;
        opt.err[5] = 50.0;
        opt.err[6] = 0.5;
        let el = 30.0f64.to_radians();
        let at_ref = varerr(&opt, el, 50.0, NavSys::Gps);
        let low = varerr(&opt, el, 40.0, NavSys::Gps);
        let absent = varerr(&opt, el, 0.0, NavSys::Gps);
        assert!((at_ref - 0.25).abs() < 1e-12, "{at_ref}");
        assert!((low - 2.5).abs() < 1e-12, "{low}");
        assert_eq!(absent, 0.0);

        opt.err[6] = 0.0;
        assert_eq!(varerr(&opt, el, 40.0, NavSys::Gps), 0.0);
    }

    fn synthetic_upstream_geometry(outlier: f64) -> (Vec<SppObs>, Vec<SatData>, [f64; 3]) {
        // Same ten-satellite geometry and +100 m sat-3 outlier as the temporary
        // upstream mrtk_spp.c probe used to harvest the oracle values below.
        let pos = [35.0f64.to_radians(), 139.0f64.to_radians(), 50.0];
        let truth = mrtk_core::coord::pos2ecef(&pos);
        let azel = [
            [0.0f64, 70.0],
            [90.0, 55.0],
            [180.0, 60.0],
            [270.0, 50.0],
            [45.0, 35.0],
            [225.0, 40.0],
            [30.0, 65.0],
            [135.0, 45.0],
            [240.0, 62.0],
            [315.0, 52.0],
        ];
        let mut obs = Vec::new();
        let mut sd = Vec::new();
        for (i, [az_deg, el_deg]) in azel.iter().enumerate() {
            let az = az_deg.to_radians();
            let el = el_deg.to_radians();
            let enu = [el.cos() * az.sin(), el.cos() * az.cos(), el.sin()];
            let ecef = mrtk_core::coord::enu2ecef(&pos, &enu);
            let rs = [
                truth[0] + 20.0e6 * ecef[0],
                truth[1] + 20.0e6 * ecef[1],
                truth[2] + 20.0e6 * ecef[2],
            ];
            let (r, _) = geodist(&rs, &truth);
            obs.push(SppObs {
                time: Gtime {
                    sec: 1000,
                    ..Default::default()
                },
                sat: (i + 1) as i32,
                sys: NavSys::Gps,
                p: r + if i == 2 { outlier } else { 0.0 },
                snr: 45.0,
                snr2: 0.0,
                freq2_idx: 1,
                ..Default::default()
            });
            sd.push(SatData {
                rs,
                rsv: [0.0; 3],
                dts: 0.0,
                ddts: 0.0,
                var: 0.0,
                ok: true,
            });
        }
        (obs, sd, truth)
    }

    fn synthetic_options(robust: i32, raim_fde: bool) -> SppOptions {
        SppOptions {
            elmin: 10.0f64.to_radians(),
            iono_brdc: false,
            trop_saas: false,
            use_iflc: false,
            iono_off_error: true,
            trop_off_error: true,
            robust,
            raim_fde,
            ..Default::default()
        }
    }

    fn solve_synthetic(outlier: f64, robust: i32, raim_fde: bool) -> (SppSolution, f64) {
        let (obs, sd, truth) = synthetic_upstream_geometry(outlier);
        let nav = Nav::default();
        let ion = [0.0; 8];
        let opt = synthetic_options(robust, raim_fde);
        let mut x0 = [0.0; NX];
        x0[0] = truth[0] + 5.0;
        x0[1] = truth[1] - 4.0;
        x0[2] = truth[2] + 3.0;
        let sol = pntpos_ext(&obs, &sd, &nav, &opt, &ion, &mut x0).expect("synthetic solution");
        let err = ((sol.rr[0] - truth[0]).powi(2)
            + (sol.rr[1] - truth[1]).powi(2)
            + (sol.rr[2] - truth[2]).powi(2))
        .sqrt();
        (sol, err)
    }

    #[test]
    fn solution_exposes_upstream_vsat_bits() {
        /* fidelity: pntpos copies estpos vsat into rtk->ssat.vs. realtime PPP
        consumes that ownership bit to distinguish satellites merely present in
        the observation batch from satellites accepted by the SPP seed. */
        let (sol, _) = solve_synthetic(100.0, 0, true);
        assert_eq!(sol.vsat.len(), 10);
        assert!(
            !sol.vsat[2],
            "the RAIM-excluded outlier row must be invalid"
        );
        assert!(
            sol.vsat.iter().filter(|v| **v).count() == 9,
            "the recovered nine-satellite solution must expose nine valid rows"
        );
    }

    #[test]
    fn valsol_raim_match_upstream_synthetic_outlier_oracle() {
        // upstream direct-estpos probe: clean err=8e-9/ns=10; +100 m outlier
        // fails validation (vv=198.0>22.5), then RAIM exclusion recovers
        // err=1e-9/ns=9. The recovered solution is the public observable.
        let (clean, clean_err) = solve_synthetic(0.0, 0, true);
        assert_eq!(clean.ns, 10);
        assert!(clean_err < 5e-8, "clean err {clean_err}");

        let (sol, err) = solve_synthetic(100.0, 0, true);
        assert_eq!(sol.ns, 9, "RAIM should exclude the corrupted satellite");
        assert!(err < 5e-8, "RAIM-recovered err {err}");
    }

    #[test]
    fn valsol_honors_upstream_ignore_chi_and_gdop_oracles() {
        // upstream direct-estpos probe: ign_chierr accepts the +100 m outlier
        // epoch with err=81.035561823/ns=10 even though vv=198.0>22.5.
        let (obs, sd, truth) = synthetic_upstream_geometry(100.0);
        let nav = Nav::default();
        let ion = [0.0; 8];
        let mut opt = synthetic_options(0, true);
        opt.ign_chierr = true;
        let mut x0 = [0.0; NX];
        x0[0] = truth[0] + 5.0;
        x0[1] = truth[1] - 4.0;
        x0[2] = truth[2] + 3.0;
        let sol = pntpos_ext(&obs, &sd, &nav, &opt, &ion, &mut x0).expect("ign-chi solution");
        assert_eq!(sol.ns, 10);
        let err = ((sol.rr[0] - truth[0]).powi(2)
            + (sol.rr[1] - truth[1]).powi(2)
            + (sol.rr[2] - truth[2]).powi(2))
        .sqrt();
        assert!(err > 10.0, "ign-chi accepts corrupted solution err {err}");

        // upstream clean/low-gdop probe: gdop=3.8 exceeds maxgdop=1 and the
        // solution is rejected; one-at-a-time exclusion cannot repair GDOP.
        let (obs, sd, truth) = synthetic_upstream_geometry(0.0);
        let mut opt = synthetic_options(0, true);
        opt.maxgdop = 1.0;
        let mut x0 = [0.0; NX];
        x0[0] = truth[0] + 5.0;
        x0[1] = truth[1] - 4.0;
        x0[2] = truth[2] + 3.0;
        assert!(pntpos_ext(&obs, &sd, &nav, &opt, &ion, &mut x0).is_none());
    }

    #[test]
    fn igg3_robust_matches_upstream_synthetic_outlier_oracle() {
        // upstream direct-estpos probe with validation disabled: ordinary LSQ
        // leaves err=81.035561823 m, while robust=1 recovers err=5e-9 m.
        let (_, plain_err) = solve_synthetic(100.0, 0, false);
        assert!(
            plain_err > 10.0,
            "corrupted ordinary solution err {plain_err}"
        );
        let (robust, robust_err) = solve_synthetic(100.0, 1, false);
        assert_eq!(robust.ns, 10);
        assert!(robust_err < 5e-8, "robust recovered err {robust_err}");
    }

    #[test]
    fn bds_clock_offset_index_uses_configured_generation() {
        /* upstream satsys_bd2: after the 2026 PRN reassignment C07 is BDS-3
        unless configured otherwise; only configured C09/C10 use the separate
        BDS2 receiver-clock column. */
        mrtk_nav::bds::set_bds2prn(None);
        assert_eq!(sys_index_or_base(NavSys::Cmp, 112), Some(3));
        mrtk_nav::bds::set_bds2prn(Some("C09,C10"));
        assert_eq!(sys_index_or_base(NavSys::Cmp, 112), Some(3));
        assert_eq!(sys_index_or_base(NavSys::Cmp, 114), Some(6));
        mrtk_nav::bds::set_bds2prn(None);
    }

    #[test]
    fn iflc_pseudorange_applies_gps_dcb_like_upstream() {
        // upstream prange: P1-C1 and P2-C2 corrections apply before the
        // ionosphere-free combination whenever nav->cbias is populated.
        let mut nav = Nav::default();
        let obs = SppObs {
            sat: 1,
            sys: NavSys::Gps,
            p: 20_000_000.0,
            p2: 20_001_000.0,
            code: 1,   // CODE_L1C
            code2: 14, // CODE_L2C
            ..Default::default()
        };
        let opt = SppOptions::default();
        nav.cbias[0][1] = 0.3;
        nav.cbias[0][2] = 0.7;
        let got = iflc_pseudorange(&obs, &nav, &opt);
        let gamma = (1_575_420_000.0 / 1_227_600_000.0f64).powi(2);
        let want = ((20_001_000.0 + 0.7) - gamma * (20_000_000.0 + 0.3)) / (1.0 - gamma);
        assert!((got - want).abs() < 1e-9, "got {got} want {want}");
    }

    #[test]
    fn tgd_corr_uses_first_sorted_ephemeris_like_upstream_gettgd() {
        // upstream gettgd scans nav->eph for the first matching satellite,
        // while satpos/prange use the time-selected ephemeris. This is visible
        // when an IODnav update changes Galileo BGD.
        let first = mrtk_nav::Eph {
            sat: 89,
            tgd: [0.0, -0.069800870959 / CLIGHT, 0.0, 0.0, 0.0, 0.0],
            toe: Gtime::gpst(2068, 200000.0),
            ..Default::default()
        };
        let mut later = first;
        later.tgd[1] = -0.139601741917 / CLIGHT;
        later.toe = Gtime::gpst(2068, 230000.0);
        let nav = Nav {
            eph: vec![first, later],
            ..Default::default()
        };
        let got = tgd_corr(NavSys::Gal, &nav, 89);
        assert!(
            (got - -0.069800870959).abs() < 1e-9,
            "upstream gettgd uses the first sorted record, got {got}"
        );
    }

    #[test]
    fn lsq_identity_system() {
        // H = I (4x4 subset), v known => dx = v
        let nx = 4;
        let nv = 4;
        let mut h = vec![0.0; nv * nx];
        for i in 0..nv {
            h[i * nx + i] = 1.0;
        }
        let v = vec![1.0, 2.0, 3.0, 4.0];
        let var = vec![1.0; nv];
        let (dx, _) = lsq(&h, &v, &var, nx).unwrap();
        for i in 0..4 {
            assert!((dx[i] - v[i]).abs() < 1e-12);
        }
    }

    #[test]
    fn lsq_overdetermined_weighted() {
        // two measurements of same parameter with different weights
        let nx = 1;
        let h = vec![1.0, 1.0];
        let v = vec![10.0, 12.0];
        let var = vec![1.0, 3.0]; // first 3x weight of second
        let (dx, _) = lsq(&h, &v, &var, nx).unwrap();
        // weighted mean: (10/1 + 12/3) / (1/1 + 1/3) = 14 / 1.3333 = 10.5
        assert!((dx[0] - 10.5).abs() < 1e-9, "{}", dx[0]);
    }
}
