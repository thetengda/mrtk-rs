use mrtk_core::coord::{ecef2pos, geodist, satazel, CLIGHT};
use mrtk_core::linalg::Mat;
use mrtk_core::time::Gtime;
use mrtk_models::atmos::{ionmodel, tropmodel};

use mrtk_nav::satpos::{satpos_eph, NavSys};
use mrtk_nav::Nav;

pub const NT: usize = 7; // gps,glo,gal,bds3,irn,qzs,bds2
pub const NX: usize = 3 + NT;
pub const ERR_BRDCI: f64 = 0.5;
pub const ERR_SAAS: f64 = 0.3;
pub const REL_HUMI: f64 = 0.7;
pub const STD_BRDCCLK: f64 = 30.0;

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
            max_iter: 10,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SppSolution {
    pub time: Gtime,
    pub rr: [f64; 3],
    pub dtr: [f64; NT],
    /// ECEF position covariance in upstream sol_t::qr order:
    /// xx, yy, zz, xy, yz, zx
    pub qr: [f64; 6],
    pub ns: usize,
    pub dops: [f64; 4],
    pub converged: bool,
}

/// observation input item: one satellite at one epoch
#[derive(Debug, Clone, Copy)]
pub struct SppObs {
    pub time: Gtime,
    pub sat: i32,
    pub sys: NavSys,
    pub p: f64,   // pseudorange on the primary frequency slot (m)
    pub snr: f64, // C/N0 dB-Hz (0 if unknown)
    /// pseudorange on the secondary frequency slot (m); 0 = absent.
    /// fidelity: upstream pntpos uses nf=2 — the ionosphere-free combination of both
    /// frequencies is what makes precise-orbit SPP seeds sub-metre accurate
    pub p2: f64,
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
    pub dts: f64,
    pub var: f64,
    pub ok: bool,
}

/// transmission-time satellite positions/clocks. fidelity: satposs chain
fn satposs(obs: &[SppObs], nav: &Nav) -> Vec<SatData> {
    obs.iter()
        .map(|o| {
            let mut out = SatData {
                rs: [0.0; 3],
                dts: 0.0,
                var: 0.0,
                ok: false,
            };
            if o.p == 0.0 {
                return out;
            }
            // fidelity: satposs — ephemeris selection at the EPOCH time (teph),
            // shared by clock iteration and position evaluation
            if o.sys == NavSys::Glo {
                // fidelity: ephpos GLO branch — selgeph at teph, corrupted-clock
                // rejection (|taun|>1), no clock iteration (dts linear in t)
                let Some(geph) = nav.geph_for(o.sat, o.time) else {
                    return out;
                };
                if geph.taun.abs() > 1.0 {
                    return out;
                }
                let t = o.time.timeadd(-o.p / CLIGHT);
                let sp = mrtk_nav::satpos::geph2pos(t, geph);
                out.rs = sp.rs;
                out.dts = sp.dts;
                out.var = sp.var;
                out.ok = true;
                return out;
            }
            let Some(eph) = nav.eph_for(o.sat, o.time) else {
                return out;
            };
            let mut t = o.time.timeadd(-o.p / CLIGHT);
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
            out.rs = sp.rs;
            out.dts = sp.dts;
            out.var = sp.var;
            out.ok = true;
            out
        })
        .collect()
}

fn sqr(x: f64) -> f64 {
    x * x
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
) -> (
    Vec<f64>,
    Vec<f64>,
    Vec<f64>,
    Vec<[f64; 2]>,
    Vec<bool>,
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
    let mut mask = [false; NT];
    mask[0] = false;
    let mut ns = 0usize;

    let mut drop_stat = [0usize; 8];
    for i in 0..n {
        if !sd[i].ok {
            drop_stat[0] += 1;
            continue;
        }
        let Some(si) = sys_index_or_base(obs[i].sys) else {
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
        let p_raw = obs[i].p;
        if p_raw == 0.0 {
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
        // first-order ionosphere so the broadcast-iono correction is skipped and
        // the per-frequency TGD cancels against the IF-referenced precise clock
        // fidelity: sat2freq GLONASS FDMA — carrier frequency depends on the
        // satellite's frequency channel number from its ephemeris
        let (f1s, f2s) = if obs[i].sys == NavSys::Glo {
            let frq = nav
                .geph_for(obs[i].sat, obs[i].time)
                .map(|g| g.frq)
                .unwrap_or(0) as f64;
            (1.602e9 + frq * 0.5625e6, 1.246e9 + frq * 0.4375e6)
        } else {
            (freq1_of(obs[i].sys), freq2_of(obs[i].sys))
        };
        // fidelity: prange — when IFLC is selected a missing second frequency
        // rejects the satellite rather than silently downgrading to single-frequency
        if opt.use_iflc && obs[i].p2 == 0.0 {
            continue;
        }
        let (p, iono_free, vmeas) = if opt.use_iflc && f2s > 0.0 {
            let g1 = f1s * f1s;
            let g2 = f2s * f2s;
            ((g1 * p_raw - g2 * obs[i].p2) / (g1 - g2), true, 0.0)
        } else {
            (
                p_raw - tgd_corr(obs[i].sys, eph),
                false,
                ERR_CBIAS * ERR_CBIAS,
            )
        };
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
    (v, h, var, azels, vsat, ns)
}

/// primary-frequency (slot-0) carrier per system. fidelity: code2freq for the
/// v1 signal plan (L1 C/A-family and B1I)
fn freq2_of(sys: NavSys) -> f64 {
    match sys {
        NavSys::Gps => 1.22760e9, // L2
        // fidelity: default QZSS obsdef slot1 is L5; L2 occupies slot2
        NavSys::Qzs => 1.17645e9,
        NavSys::Glo => 1.24600e9, // G2 (base, channel-dependent in reality)
        NavSys::Gal => 1.17645e9, // E5a
        NavSys::Cmp => 1.17645e9, // B2a-ish (approx for seed quality)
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
/// fidelity: prange single-frequency branches — BDS B1I: tgd[0], GAL: tgd[0] (I/NAV E1E5a)
fn tgd_corr(sys: NavSys, eph: Option<&mrtk_nav::Eph>) -> f64 {
    // fidelity: prange single-frequency branches —
    // GPS/QZS L1: tgd[0] (TGD); BDS B1I: tgd[0] (TGD_B1I);
    // Galileo default I/NAV: tgd[1] (BGD E1E5b)
    match sys {
        NavSys::Gps | NavSys::Qzs | NavSys::Cmp => eph.map(|e| e.tgd[0] * CLIGHT).unwrap_or(0.0),
        NavSys::Gal => eph.map(|e| e.tgd[1] * CLIGHT).unwrap_or(0.0),
        _ => 0.0,
    }
}

fn sys_index_or_base(sys: NavSys) -> Option<usize> {
    // returns 0 for base (GPS/SBS), or 1..NT-1 offset index into x[3+i]
    match sys {
        NavSys::Gps | NavSys::Sbs => Some(0),
        NavSys::Glo => Some(1),
        NavSys::Gal => Some(2),
        NavSys::Cmp => Some(3),
        NavSys::Irn => Some(4),
        NavSys::Qzs => Some(5),
    }
}

/// weighted least squares solve. fidelity: estpos core — normal equations H'WH dx = H'Wv
#[allow(clippy::needless_range_loop)]
fn lsq(h: &[f64], v: &[f64], var: &[f64], nx: usize) -> Option<(Vec<f64>, Mat)> {
    let nv = v.len();
    // build H as column-major nv x nx
    let mut hc = vec![0.0; nv * nx];
    for (r, row) in h.chunks(nx).enumerate() {
        for c in 0..nx {
            hc[r + c * nv] = row[c];
        }
    }
    // W diag(1/var): scale rows of H and v by 1/sqrt(var)? upstream uses HtWH with w=1/var
    // normal equations: A = H' W H, b = H' W v
    let mut a = Mat::zeros(nx, nx);
    let mut b = vec![0.0; nx];
    // fidelity: estpos first standardizes each row by its sigma and then
    // solves an unweighted least-squares system; this is algebraically the
    // same as H'WH but intentionally preserves upstream rounding order
    for i in 0..nv {
        let sig = var[i].sqrt();
        let vi = v[i] / sig;
        for c in 0..nx {
            let hci = hc[i + c * nv] / sig;
            b[c] += hci * vi;
            for d in 0..nx {
                let cur = a.get(c, d) + hci * (hc[i + d * nv] / sig);
                a.set(c, d, cur);
            }
        }
    }
    if mrtk_core::linalg::matinv(&mut a).is_err() {
        return None;
    }
    // dx = A^-1 b
    let mut dx = vec![0.0; nx];
    for c in 0..nx {
        let mut s = 0.0;
        for d in 0..nx {
            s += a.get(c, d) * b[d];
        }
        dx[c] = s;
    }
    Some((dx, a))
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
}

fn pntpos_core(
    obs: &[SppObs],
    sd: &[SatData],
    nav: &Nav,
    opt: &SppOptions,
    ion_gps: &[f64; 8],
    x0: &mut [f64; NX],
) -> Option<SppSolution> {
    let time = obs[0].time;
    let mut x = *x0;
    let mut converged = false;
    let mut azels = vec![[0.0; 2]; obs.len()];
    let mut ns = 0;

    for iter in 0..opt.max_iter {
        let (v, h, var, az, _vsat, n) = rescode(iter, obs, sd, &x, opt, ion_gps, nav);
        azels = az;
        ns = n;
        if ns < 4 {
            return None;
        }
        let Some((dx, q)) = lsq(&h, &v, &var, NX) else {
            return None;
        };
        for i in 0..NX {
            x[i] += dx[i];
        }
        // fidelity: upstream convergence norm spans all NX states, including
        // receiver clock/system offsets — not only receiver position
        if dx.iter().map(|v| v * v).sum::<f64>().sqrt() < 1e-4 {
            converged = true;
            *x0 = x;
            let dop = mrtk_core::coord::dops(&azels, opt.elmin);
            return Some(SppSolution {
                time,
                rr: [x[0], x[1], x[2]],
                dtr: x[3..3 + NT].try_into().unwrap(),
                qr: [
                    q.get(0, 0),
                    q.get(1, 1),
                    q.get(2, 2),
                    q.get(1, 0),
                    q.get(2, 1),
                    q.get(2, 0),
                ],
                ns,
                dops: dop,
                converged,
            });
        }
    }
    *x0 = x;
    let dop = mrtk_core::coord::dops(&azels, opt.elmin);
    Some(SppSolution {
        time,
        rr: [x[0], x[1], x[2]],
        dtr: x[3..3 + NT].try_into().unwrap(),
        qr: [0.0; 6],
        ns,
        dops: dop,
        converged,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
