//! Conventional RTK solution-status records.
//!
//! fidelity: rtkoutstat plus the conventional-RTK `$SAT` portion of
//! outsolstat in mrtk_rtkpos.c. The supported lane is the non-PPP dual-frequency
//! engine; optional `$ION`/`$TROP`/`$HWBIAS` rows remain tied to the missing
//! conventional-RTK ionosphere/troposphere/GLO hardware-bias state layouts.

use crate::rtk::{Rtk, NFREQ};
use mrtk_core::coord::{ecef2enu, ecef2pos};
use mrtk_core::time::Gtime;
use mrtk_io::sig::satno2sysprn;
use mrtk_nav::satpos::NavSys;

pub const SOLQ_NONE: i32 = 0;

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

/// fidelity: conventional-mode rtkoutstat state rows. `sol_rr` is the full
/// six-element solution vector after the SPP seed velocity has been preserved;
/// `dtr` is the SPP-seeded receiver clock vector in seconds.
pub fn rtk_outstat(rtk: &Rtk, time: Gtime, stat: i32, sol_rr: [f64; 6], dtr: [f64; 7]) -> String {
    if stat <= SOLQ_NONE {
        return String::new();
    }
    let (week, tow) = time.time2gpst();
    let est = rtk.opt.mode >= 1;
    let mut out = String::new();
    if est {
        out.push_str(&format!(
            "$POS,{},{:.3},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4}\n",
            week, tow, stat, rtk.x[0], rtk.x[1], rtk.x[2], rtk.xa[0], rtk.xa[1], rtk.xa[2]
        ));
    } else {
        out.push_str(&format!(
            "$POS,{},{:.3},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4}\n",
            week, tow, stat, sol_rr[0], sol_rr[1], sol_rr[2], 0.0, 0.0, 0.0
        ));
    }

    let pos = ecef2pos(&[sol_rr[0], sol_rr[1], sol_rr[2]]);
    let (vel, acc, vela, acca) = if est && rtk.opt.dynamics {
        (
            ecef2enu(&pos, &[rtk.x[3], rtk.x[4], rtk.x[5]]),
            ecef2enu(&pos, &[rtk.x[6], rtk.x[7], rtk.x[8]]),
            ecef2enu(&pos, &[rtk.xa[3], rtk.xa[4], rtk.xa[5]]),
            ecef2enu(&pos, &[rtk.xa[6], rtk.xa[7], rtk.xa[8]]),
        )
    } else {
        (
            ecef2enu(&pos, &[sol_rr[3], sol_rr[4], sol_rr[5]]),
            [0.0; 3],
            [0.0; 3],
            [0.0; 3],
        )
    };
    out.push_str(&format!(
        "$VELACC,{},{:.3},{},{:.4},{:.4},{:.4},{:.5},{:.5},{:.5},{:.4},{:.4},{:.4},{:.5},{:.5},{:.5}\n",
        week,
        tow,
        stat,
        vel[0],
        vel[1],
        vel[2],
        acc[0],
        acc[1],
        acc[2],
        vela[0],
        vela[1],
        vela[2],
        acca[0],
        acca[1],
        acca[2]
    ));
    out.push_str(&format!(
        "$CLK,{},{:.3},{},{},{:.3},{:.3},{:.3},{:.3}\n",
        week,
        tow,
        stat,
        1,
        dtr[0] * 1e9,
        dtr[1] * 1e9,
        dtr[2] * 1e9,
        dtr[3] * 1e9
    ));
    out
}

/// fidelity: conventional-RTK statlevel>1 satellite rows. The trailing code
/// is empty because the conventional engine does not record ssat_t.code.
pub fn rtk_satstat(rtk: &Rtk, time: Gtime, nfreq: usize) -> String {
    const SNR_UNIT: f64 = 0.001;
    let (week, tow) = time.time2gpst();
    let mut out = String::new();
    for (sat0, ssat) in rtk.ssat.iter().enumerate() {
        if !ssat.vs {
            continue;
        }
        let id = satno2id(sat0 + 1);
        if id.is_empty() {
            continue;
        }
        for j in 0..nfreq.min(NFREQ) {
            out.push_str(&format!(
                "$SAT,{},{:.3},{},{},{:.1},{:.1},{:.4},{:.4},{},{:.1},{},{},{},{},{},{},{}\n",
                week,
                tow,
                id,
                j + 1,
                ssat.azel[0].to_degrees(),
                ssat.azel[1].to_degrees(),
                ssat.resp[j],
                ssat.resc[j],
                ssat.vsat[j],
                ssat.snr[j] as f64 * SNR_UNIT,
                ssat.fix[j],
                ssat.slip[j] & 3,
                ssat.lock[j],
                ssat.outc[j],
                ssat.slipc[j],
                ssat.rejc[j],
                ""
            ));
        }
    }
    out
}
