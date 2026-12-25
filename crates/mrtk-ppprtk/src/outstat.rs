//! PPP-RTK solution-status state records.
//!
//! fidelity: mrtk_ppp_rtk.c ppprtk_outstat. This module formats only the
//! `$POS/$VELACC/$TROP/$TRPG/$ION` state records. Detailed `$SAT` residual
//! rows and file rotation are separate lanes.

use crate::engine::{PppRtkEngine, SOLQ_FIX, SOLQ_NONE};
use mrtk_core::coord::{ecef2enu, ecef2pos};
use mrtk_core::time::Gtime;
use mrtk_io::sig::satno2sysprn;
use mrtk_io::sigplan::code2obs;
use mrtk_nav::satpos::NavSys;

fn sqrt_up(v: f64) -> f64 {
    if v <= 0.0 || v.is_nan() {
        0.0
    } else {
        v.sqrt()
    }
}

fn satno2id(sat: usize) -> String {
    let Some((sys, prn)) = satno2sysprn(sat as i32) else {
        return String::new();
    };
    match sys {
        NavSys::Gps => format!("G{:02}", prn),
        NavSys::Glo => format!("R{:02}", prn),
        NavSys::Gal => format!("E{:02}", prn),
        NavSys::Qzs => format!("J{:02}", prn - 193 + 1),
        NavSys::Cmp => format!("C{:02}", prn),
        NavSys::Irn => format!("I{:02}", prn),
        NavSys::Sbs => format!("{:03}", prn),
    }
}

/// fidelity: ppprtk_outstat. `sol_stat` and `sol_rr` are the public rtk.sol
/// fields because upstream PPP-RTK can expose the pre-reset filter position or
/// an SPP fallback while the persistent engine state remains authoritative for
/// x/P. PPP-RTK has no clock states (they are absorbed by double differences).
pub fn ppprtk_outstat(
    engine: &PppRtkEngine,
    time: Gtime,
    sol_stat: i32,
    sol_rr: [f64; 6],
) -> String {
    if sol_stat <= SOLQ_NONE {
        return String::new();
    }
    let (week, tow) = time.time2gpst();
    let x = if sol_stat == SOLQ_FIX {
        &engine.xa
    } else {
        &engine.x
    };
    let nx = engine.layout.nx();
    let mut out = format!(
        "$POS,{},{:.3},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4}\n",
        week,
        tow,
        sol_stat,
        x[0],
        x[1],
        x[2],
        sqrt_up(engine.p[0]),
        sqrt_up(engine.p[1 + nx]),
        sqrt_up(engine.p[2 + 2 * nx])
    );
    if engine.layout.np >= 9 {
        let pos = ecef2pos(&[sol_rr[0], sol_rr[1], sol_rr[2]]);
        let vel = ecef2enu(&pos, &[engine.x[3], engine.x[4], engine.x[5]]);
        let acc = ecef2enu(&pos, &[engine.x[6], engine.x[7], engine.x[8]]);
        out.push_str(&format!(
            "$VELACC,{},{:.3},{},{:.4},{:.4},{:.4},{:.5},{:.5},{:.5},{:.4},{:.4},{:.4},{:.5},{:.5},{:.5}\n",
            week,
            tow,
            sol_stat,
            vel[0],
            vel[1],
            vel[2],
            acc[0],
            acc[1],
            acc[2],
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0
        ));
    }
    if engine.layout.nt >= 1 {
        let i = engine.layout.it();
        if i < nx {
            out.push_str(&format!(
                "$TROP,{},{:.3},{},{},{:.4},{:.4}\n",
                week,
                tow,
                sol_stat,
                1,
                x[i],
                sqrt_up(engine.p[i + i * nx])
            ));
        }
    }
    if engine.layout.nt >= 3 {
        let i = engine.layout.it();
        if i + 2 < nx {
            out.push_str(&format!(
                "$TRPG,{},{:.3},{},{},{:.5},{:.5},{:.5},{:.5}\n",
                week,
                tow,
                sol_stat,
                1,
                x[i + 1],
                x[i + 2],
                sqrt_up(engine.p[(i + 1) + (i + 1) * nx]),
                sqrt_up(engine.p[(i + 2) + (i + 2) * nx])
            ));
        }
    }
    if engine.layout.ni > 0 {
        for (i, ssat) in engine.ssat.iter().enumerate().take(engine.layout.ni) {
            if !ssat.vs {
                continue;
            }
            let j = engine.layout.ii(i + 1);
            if j >= nx || engine.x[j] == 0.0 {
                continue;
            }
            let id = satno2id(i + 1);
            if id.is_empty() {
                continue;
            }
            out.push_str(&format!(
                "$ION,{},{:.3},{},{},{:.1},{:.1},{:.4},{:.4}\n",
                week,
                tow,
                sol_stat,
                id,
                ssat.az.to_degrees(),
                ssat.el.to_degrees(),
                x[j],
                sqrt_up(engine.p[j + j * nx])
            ));
        }
    }
    out
}

/// fidelity: the statlevel>1 `$SAT` portion of upstream outsolstat for the
/// PPP-RTK lane. The trailing field is the zdres-recorded receiver
/// observation code; it is empty only when no code was recorded.
pub fn ppprtk_satstat(engine: &PppRtkEngine, time: Gtime, nfreq: usize) -> String {
    const SNR_UNIT: f64 = 0.001;
    let (week, tow) = time.time2gpst();
    let mut out = String::new();
    for (i, ssat) in engine.ssat.iter().enumerate() {
        if !ssat.vs {
            continue;
        }
        let id = satno2id(i + 1);
        if id.is_empty() {
            continue;
        }
        for j in 0..nfreq {
            let resp = ssat.resp.get(j).copied().unwrap_or(0.0);
            let resc = ssat.resc.get(j).copied().unwrap_or(0.0);
            let vsat = ssat.vsat.get(j).copied().unwrap_or(false) as i32;
            let snr = ssat.snr.get(j).copied().unwrap_or(0) as f64 * SNR_UNIT;
            let fix = ssat.fix.get(j).copied().unwrap_or(0);
            let slip = ssat.slip.get(j).copied().unwrap_or(0) & 3;
            let lock = ssat.lock.get(j).copied().unwrap_or(0);
            let outc = ssat.outc.get(j).copied().unwrap_or(0);
            let slipc = ssat.slipc.get(j).copied().unwrap_or(0);
            let rejc = ssat.rejc.get(j).copied().unwrap_or(0);
            let code = code2obs(ssat.code.get(j).copied().unwrap_or(0));
            out.push_str(&format!(
                "$SAT,{},{:.3},{},{},{:.1},{:.1},{:.4},{:.4},{},{:.1},{},{},{},{},{},{},{}\n",
                week,
                tow,
                id,
                j + 1,
                ssat.az.to_degrees(),
                ssat.el.to_degrees(),
                resp,
                resc,
                vsat,
                snr,
                fix,
                slip,
                lock,
                outc,
                slipc,
                rejc,
                code
            ));
        }
    }
    out
}
