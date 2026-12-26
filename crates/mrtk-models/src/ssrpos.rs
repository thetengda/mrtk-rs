//! Generic broadcast+SSR satellite position/clock correction.
//! fidelity: src/data/mrtk_eph.c satpos_ssr/ephpos (MRTKLIB).

use crate::antenna::Pcv;
use crate::satant::satantoff;
use mrtk_core::time::Gtime;
use mrtk_io::sigplan::{SigPlan, SYS_CMP, SYS_GAL, SYS_GLO, SYS_GPS, SYS_IRN, SYS_QZS, SYS_SBS};
use mrtk_nav::b2b::SSR_VENDOR_B2B;
use mrtk_nav::eph::{Geph, Nav};
use mrtk_nav::ephclk::ephclk_with;
use mrtk_nav::has::Ssr;
use mrtk_nav::satpos::{geph2clk, geph2pos, satpos_eph, satsys, NavSys, CLIGHT};
use mrtk_nav::sbas::SSR_VENDOR_PVS;

const MAXAGESSR: f64 = 60.0;
const MAXAGESSR_UDI: f64 = 120.0;
const MAXAGESSR_HRCLK: f64 = 10.0;
const MAXAGESSR_B2BCLK: f64 = 30.0;
const MAXAGESSR_PVS: f64 = 100.0;
const DEFURASSR: f64 = 0.15;
const MAXECORSSR: f64 = 10.0;
const MAXCCORSSR: f64 = 1e-6 * CLIGHT;
const MAXDTOE_GLO: f64 = 1800.0;
const STD_BRDCCLK: f64 = 30.0;

/// SSR orbit correction reference frame — fidelity: EPHOPT_SSRAPC/SSRCOM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SsrReference {
    /// correction already refers to the antenna phase center (satpos_ssr opt=0)
    Apc,
    /// correction refers to center of mass; add the satellite antenna offset
    /// (satpos_ssr opt=1)
    Com,
}

/// output mirror of upstream satpos_ssr. `ok=false` still carries the upstream
/// svh convention so correction gates can be distinguished in tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct SsrPosition {
    pub ok: bool,
    pub rs: [f64; 6],
    pub dts: [f64; 2],
    pub var: f64,
    pub svh: i32,
}

fn norm3(v: &[f64; 3]) -> f64 {
    // fidelity: upstream norm() delegates to dot(), which accumulates backwards.
    dot3(v, v).sqrt()
}

fn normv3(v: &[f64; 3]) -> Option<[f64; 3]> {
    let n = norm3(v);
    if n <= 0.0 {
        return None;
    }
    Some([v[0] / n, v[1] / n, v[2] / n])
}

fn cross3(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot3(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    // fidelity: upstream dot() accumulates from the last element backwards.
    a[2] * b[2] + a[1] * b[1] + a[0] * b[0]
}

/// fidelity: var_urassr
pub fn var_urassr(ura: i32) -> f64 {
    if ura <= 0 {
        return DEFURASSR * DEFURASSR;
    }
    if ura >= 63 {
        return 5.4665 * 5.4665;
    }
    let std = (3.0f64.powi((ura >> 3) & 7) * (1.0 + (ura & 7) as f64 / 4.0) - 1.0) * 1e-3;
    std * std
}

fn selgeph(nav: &Nav, time: Gtime, sat: i32, iode: i32) -> Option<&Geph> {
    let mut best: Option<&Geph> = None;
    let mut tmin = MAXDTOE_GLO + 1.0;
    for g in &nav.geph {
        if g.sat != sat {
            continue;
        }
        if iode >= 0 && g.iode != iode {
            continue;
        }
        let t = g.toe.timediff(&time).abs();
        if t > MAXDTOE_GLO {
            continue;
        }
        if iode >= 0 {
            return Some(g);
        }
        if t <= tmin {
            best = Some(g);
            tmin = t;
        }
    }
    best
}

/// broadcast ephemeris position/velocity/clock with upstream ephpos's 1 ms
/// finite-difference velocity and clock drift lane.
fn broadcast_pos(time: Gtime, teph: Gtime, sat: i32, nav: &Nav, iode: i32) -> SsrPosition {
    let mut out = SsrPosition {
        svh: -1,
        ..SsrPosition::default()
    };
    let (sys, _) = satsys(sat);
    let tt = 1e-3;
    match sys {
        NavSys::Gps | NavSys::Gal | NavSys::Qzs | NavSys::Cmp | NavSys::Irn => {
            let Some(eph) = nav.seleph(teph, sat, iode) else {
                return out;
            };
            let sp0 = satpos_eph(time, eph);
            let sp1 = satpos_eph(time.timeadd(tt), eph);
            out.rs[..3].copy_from_slice(&sp0.rs);
            for i in 0..3 {
                out.rs[3 + i] = (sp1.rs[i] - sp0.rs[i]) / tt;
            }
            out.dts[0] = sp0.dts;
            out.dts[1] = (sp1.dts - sp0.dts) / tt;
            out.var = sp1.var;
            out.svh = eph.svh;
            out.ok = true;
        }
        NavSys::Glo => {
            let Some(geph) = selgeph(nav, teph, sat, iode) else {
                return out;
            };
            if geph.taun.abs() > 1.0 {
                return out;
            }
            let sp0 = geph2pos(time, geph);
            let sp1 = geph2pos(time.timeadd(tt), geph);
            out.rs[..3].copy_from_slice(&sp0.rs);
            for i in 0..3 {
                out.rs[3 + i] = (sp1.rs[i] - sp0.rs[i]) / tt;
            }
            out.dts[0] = sp0.dts;
            out.dts[1] = (sp1.dts - sp0.dts) / tt;
            out.var = sp1.var;
            out.svh = geph.svh;
            out.ok = true;
        }
        NavSys::Sbs => {}
    }
    out
}

fn sys_bits(sys: NavSys) -> u32 {
    match sys {
        NavSys::Gps => SYS_GPS,
        NavSys::Gal => SYS_GAL,
        NavSys::Qzs => SYS_QZS,
        NavSys::Cmp => SYS_CMP,
        NavSys::Irn => SYS_IRN,
        NavSys::Glo => SYS_GLO,
        NavSys::Sbs => SYS_SBS,
    }
}

/// fidelity: satpos_ssr. `ssr` is the correction record of `sat` from the
/// selected upstream SSR channel; channel ownership/realtime copying is the
/// caller's responsibility. Age and iod gates precede interpolation exactly as
/// upstream; the high-rate clock is added only when iod and freshness agree.
#[allow(clippy::too_many_arguments)] // deliberate mirror of upstream satpos_ssr's output-parameter seam
pub fn satpos_ssr(
    time: Gtime,
    teph: Gtime,
    sat: i32,
    nav: &Nav,
    ssr: &Ssr,
    reference: SsrReference,
    pcv: Option<&Pcv>,
    plan: Option<&SigPlan>,
) -> SsrPosition {
    let mut out = SsrPosition::default();
    if ssr.t0[0].sec == 0 || ssr.t0[1].sec == 0 {
        return out;
    }
    if ssr.iod[0] != ssr.iod[1] {
        out.svh = -1;
        return out;
    }
    let mut t1 = time.timediff(&ssr.t0[0]);
    let mut t2 = time.timediff(&ssr.t0[1]);
    let t3 = time.timediff(&ssr.t0[2]);

    let mut maxage1 = if ssr.udi[0] > MAXAGESSR {
        if ssr.udi[0] < MAXAGESSR_UDI {
            ssr.udi[0]
        } else {
            MAXAGESSR_UDI
        }
    } else {
        MAXAGESSR
    };
    let mut maxage2 = if ssr.vendor == SSR_VENDOR_B2B {
        MAXAGESSR_B2BCLK
    } else {
        MAXAGESSR
    };
    if ssr.vendor == SSR_VENDOR_PVS {
        maxage1 = MAXAGESSR_PVS;
        maxage2 = MAXAGESSR_PVS;
    }
    if t1.abs() > maxage1 || t2.abs() > maxage2 {
        out.svh = -1;
        return out;
    }
    if ssr.udi[0] >= 1.0 {
        t1 -= ssr.udi[0] / 2.0;
    }
    if ssr.udi[1] >= 1.0 {
        t2 -= ssr.udi[1] / 2.0;
    }

    let mut deph = [0.0; 3];
    for i in 0..3 {
        deph[i] = ssr.deph[i] + ssr.ddeph[i] * t1;
    }
    let mut dclk = ssr.dclk[0] + ssr.dclk[1] * t2 + ssr.dclk[2] * t2 * t2;
    if ssr.iod[0] == ssr.iod[2] && ssr.t0[2].sec != 0 && t3.abs() < MAXAGESSR_HRCLK {
        dclk += ssr.hrclk;
    }
    if norm3(&deph) > MAXECORSSR || dclk.abs() > MAXCCORSSR {
        out.svh = -1;
        return out;
    }

    out = broadcast_pos(time, teph, sat, nav, ssr.iode);
    if !out.ok {
        return out;
    }

    let (sys, _) = satsys(sat);
    if matches!(sys, NavSys::Gps | NavSys::Gal | NavSys::Qzs | NavSys::Cmp) {
        let Some(eph) = nav.seleph(teph, sat, ssr.iode) else {
            out.ok = false;
            return out;
        };
        let tk = time.timediff(&eph.toc);
        out.dts[0] = eph.f0 + eph.f1 * tk + eph.f2 * tk * tk;
        out.dts[1] = eph.f1 + 2.0 * eph.f2 * tk;
        let rs = [out.rs[0], out.rs[1], out.rs[2]];
        let vel = [out.rs[3], out.rs[4], out.rs[5]];
        out.dts[0] -= 2.0 * dot3(&rs, &vel) / CLIGHT / CLIGHT;
        if ssr.vendor == SSR_VENDOR_PVS && sys == NavSys::Gps {
            out.dts[0] -= eph.tgd[0];
        }
    }

    if ssr.vendor == SSR_VENDOR_PVS {
        for i in 0..3 {
            out.rs[i] += deph[i];
        }
        out.dts[0] += dclk / CLIGHT;
        out.var = var_urassr(ssr.ura);
        out.ok = true;
        return out;
    }

    let pos0 = [out.rs[0], out.rs[1], out.rs[2]];
    let vel0 = [out.rs[3], out.rs[4], out.rs[5]];
    let Some(ea) = normv3(&vel0) else {
        out.ok = false;
        return out;
    };
    let rc = cross3(&pos0, &vel0);
    let Some(ec) = normv3(&rc) else {
        out.ok = false;
        out.svh = -1;
        return out;
    };
    let er = cross3(&ea, &ec);

    let mut dant = [0.0; 3];
    if reference == SsrReference::Com {
        if let Some(pcv) = pcv {
            dant = satantoff(time, &pos0, sys_bits(sys), pcv, plan);
        }
    }
    for i in 0..3 {
        out.rs[i] += -(er[i] * deph[0] + ea[i] * deph[1] + ec[i] * deph[2]) + dant[i];
    }
    out.dts[0] += dclk / CLIGHT;
    out.var = var_urassr(ssr.ura);
    out.ok = true;
    out
}

/// satellite clock by broadcast ephemeris with upstream ephclk's teph-based
/// ephemeris selection. SBAS clock selection is outside the current realtime
/// MADOCA lane; GPS/GAL/QZS/BDS/IRN and GLONASS are covered.
fn ephclk_rt(time: Gtime, teph: Gtime, sat: i32, nav: &Nav) -> Option<f64> {
    let (sys, _) = satsys(sat);
    match sys {
        NavSys::Gps | NavSys::Gal | NavSys::Qzs | NavSys::Cmp | NavSys::Irn => {
            let eph = nav.seleph(teph, sat, -1)?;
            ephclk_with(time, eph)
        }
        NavSys::Glo => {
            let geph = selgeph(nav, teph, sat, -1)?;
            if geph.taun.abs() > 1.0 {
                return None;
            }
            Some(geph2clk(time, geph))
        }
        NavSys::Sbs => None,
    }
}

/// fidelity: upstream satposs for the plain broadcast ephemeris lane
/// (EPHOPT_BRDC). The first nonzero pseudorange estimates transmission time;
/// the broadcast clock at that estimate shifts the evaluation epoch once more.
pub fn satposs_brdc(
    teph: Gtime,
    obs_time: Gtime,
    sat: i32,
    pseudoranges: &[f64],
    nav: &Nav,
) -> SsrPosition {
    let Some(pr) = pseudoranges.iter().take(5).copied().find(|p| *p != 0.0) else {
        return SsrPosition::default();
    };
    let t0 = obs_time.timeadd(-pr / CLIGHT);
    let Some(dt) = ephclk_rt(t0, teph, sat, nav) else {
        return SsrPosition::default();
    };
    broadcast_pos(t0.timeadd(-dt), teph, sat, nav, -1)
}

/// fidelity: upstream satposs for the SSR ephemeris lane. The first nonzero
/// pseudorange in the five engine slots estimates transmission time; the
/// broadcast clock at that estimate shifts the evaluation epoch once more.
/// If the service clock is zero, the final broadcast clock and upstream
/// STD_BRDCCLK variance are substituted.
#[allow(clippy::too_many_arguments)]
pub fn satposs_ssr(
    teph: Gtime,
    obs_time: Gtime,
    sat: i32,
    pseudoranges: &[f64],
    nav: &Nav,
    ssr: &Ssr,
    reference: SsrReference,
    pcv: Option<&Pcv>,
    plan: Option<&SigPlan>,
) -> SsrPosition {
    let Some(pr) = pseudoranges.iter().take(5).copied().find(|p| *p != 0.0) else {
        return SsrPosition::default();
    };
    let t0 = obs_time.timeadd(-pr / CLIGHT);
    let Some(dt) = ephclk_rt(t0, teph, sat, nav) else {
        return SsrPosition::default();
    };
    let time = t0.timeadd(-dt);
    let mut out = satpos_ssr(time, teph, sat, nav, ssr, reference, pcv, plan);
    if !out.ok {
        return out;
    }
    if out.dts[0] == 0.0 {
        let Some(dt) = ephclk_rt(time, teph, sat, nav) else {
            return SsrPosition::default();
        };
        out.dts[0] = dt;
        out.dts[1] = 0.0;
        out.var = STD_BRDCCLK * STD_BRDCCLK;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::dot3;

    #[test]
    fn dot3_accumulates_upstream_reverse_order() {
        let forward_sensitive = [1e16, -1e16, 1.0];
        let ones = [1.0, 1.0, 1.0];
        assert_eq!(dot3(&forward_sensitive, &ones), 0.0);
    }

    #[test]
    fn norm3_accumulates_upstream_reverse_order() {
        let forward_sensitive = [
            1.1833118381669018e16,
            831655345547.8058,
            1.1876493732888615e19,
        ];
        assert_eq!(super::norm3(&forward_sensitive), 1.18764996278379049e19);
    }
}
