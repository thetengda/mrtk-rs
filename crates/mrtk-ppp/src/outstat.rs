//! PPP solution-status state and satellite residual/status records.
//!
//! fidelity: mrtk_ppp.c pppoutstat plus the PPP-mode `$SAT` portion of
//! mrtk_rtkpos.c outsolstat. The current Rust realtime PPP engine owns the
//! upstream no-dynamics NP=3/NC=7 layout, with NT=1 or NT=3 selected by
//! tropopt. `$POS`, `$CLK`, `$TROP`, `$TRPG`, `$ION`,
//! and EST/uncombined `$SAT` formatting are anchored to direct upstream oracle
//! strings for that supported layout; real-data residual-value parity still
//! requires a full-hour oracle before it can be claimed.
//! Upstream dynamics `$VELACC` remains separate layout work. The IFLC
//! combined-code trailing-field formatter and the ppp_res pair-code generation
//! feeding it are implemented for the supported slot layout; the wider exact
//! upstream multi-frequency state layout remains separate work.

use crate::ppp::{clk_index, ic, igrad_e, igrad_n, ii, it, Ppp, NFREQ, PMODE_PPP_FIXED};
use mrtk_core::coord::CLIGHT;
use mrtk_core::time::Gtime;
use mrtk_io::sig::satno2sysprn;
use mrtk_io::sigplan::code2obs;
use mrtk_nav::satpos::NavSys;

pub const SOLQ_NONE: i32 = 0;
pub const SOLQ_FIX: i32 = 1;
pub const IONOOPT_IFLC: i32 = 3;
pub const IONOOPT_EST: i32 = 4;
pub const TROPOPT_EST: i32 = 3;
pub const TROPOPT_ESTG: i32 = 4;

fn sqrt_up(v: f64) -> f64 {
    if v <= 0.0 || v.is_nan() {
        0.0
    } else {
        v.sqrt()
    }
}

fn std_state(ppp: &Ppp, stat: i32, i: usize) -> f64 {
    let p = if stat == SOLQ_FIX { &ppp.pa } else { &ppp.p };
    let n = (p.len() as f64).sqrt() as usize;
    sqrt_up(p.get(i + i * n).copied().unwrap_or(0.0))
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

/// fidelity: pppoutstat for the supported no-dynamics realtime PPP layout.
/// `sol_rr` is accepted to mirror the upstream interface, but is unused while
/// the unsupported dynamics `$VELACC` lane is absent.
pub fn ppp_outstat(
    ppp: &Ppp,
    time: Gtime,
    sol_stat: i32,
    _sol_rr: [f64; 6],
    dynamics: bool,
    tropopt: i32,
    ionoopt: i32,
) -> String {
    if sol_stat <= SOLQ_NONE {
        return String::new();
    }
    let (week, tow) = time.time2gpst();
    let x = if sol_stat == SOLQ_FIX {
        &ppp.xa
    } else {
        &ppp.x
    };
    let mut out = format!(
        "$POS,{},{:.3},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4}\n",
        week,
        tow,
        sol_stat,
        x[0],
        x[1],
        x[2],
        std_state(ppp, sol_stat, 0),
        std_state(ppp, sol_stat, 1),
        std_state(ppp, sol_stat, 2)
    );
    /* fidelity: pppoutstat emits receiver velocity/acceleration only when
    opt.dynamics is set. Rust's current PPP engine is the upstream no-dynamics
    layout, so there are no x[3..9] velocity/acceleration states to format. */
    let _ = dynamics;

    let c0 = ic(0);
    if ppp.opt.mode > PMODE_PPP_FIXED {
        /* SSR2OSR/VRS-style layouts have no per-system PPP clock block; upstream
        keeps the historical two-clock record in that branch. */
        out.push_str(&format!(
            "$CLK,{},{:.3},{},{},{:.3},{:.3},{:.3},{:.3}\n",
            week,
            tow,
            sol_stat,
            1,
            x[c0] * 1e9 / CLIGHT,
            x[c0 + 1] * 1e9 / CLIGHT,
            std_state(ppp, sol_stat, c0) * 1e9 / CLIGHT,
            std_state(ppp, sol_stat, c0 + 1) * 1e9 / CLIGHT
        ));
    } else {
        let mut clk_used = [false; 7];
        for (sat0, ssat) in ppp.ssat.iter().enumerate() {
            if ssat.vsat.iter().take(NFREQ).any(|&v| v != 0) {
                clk_used[clk_index(sat0 as i32 + 1)] = true;
            }
        }
        out.push_str(&format!("$CLK,{},{:.3},{},{}", week, tow, sol_stat, 1));
        for (k, used) in clk_used.iter().enumerate() {
            let v = if *used { x[ic(k)] * 1e9 / CLIGHT } else { 0.0 };
            out.push_str(&format!(",{v:.3}"));
        }
        for (k, used) in clk_used.iter().enumerate() {
            let v = if *used {
                std_state(ppp, sol_stat, ic(k)) * 1e9 / CLIGHT
            } else {
                0.0
            };
            out.push_str(&format!(",{v:.3}"));
        }
        out.push('\n');
    }

    if tropopt == TROPOPT_EST || tropopt == TROPOPT_ESTG {
        let i = it();
        out.push_str(&format!(
            "$TROP,{},{:.3},{},{},{:.4},{:.4}\n",
            week,
            tow,
            sol_stat,
            1,
            x[i],
            std_state(ppp, sol_stat, i)
        ));
    }
    if tropopt == TROPOPT_ESTG {
        /* fidelity: upstream stores gradient states immediately after ztd during
        filtering. Rust owns them at the ambiguity-tail slots instead; the
        permanent indices are the observable semantic, not their ordinal. */
        let gn = igrad_n();
        let ge = igrad_e();
        out.push_str(&format!(
            "$TRPG,{},{:.3},{},{},{:.5},{:.5},{:.5},{:.5}\n",
            week,
            tow,
            sol_stat,
            1,
            x.get(gn).copied().unwrap_or(0.0),
            x.get(ge).copied().unwrap_or(0.0),
            std_state(ppp, sol_stat, gn),
            std_state(ppp, sol_stat, ge)
        ));
    }

    if ionoopt == IONOOPT_EST {
        for (sat0, ssat) in ppp.ssat.iter().enumerate() {
            if !ssat.vs {
                continue;
            }
            let sat = sat0 + 1;
            let j = ii(sat as i32);
            if ppp.x.get(j).copied().unwrap_or(0.0) == 0.0 {
                continue;
            }
            let id = satno2id(sat);
            if id.is_empty() {
                continue;
            }
            out.push_str(&format!(
                "$ION,{},{:.3},{},{},{:.1},{:.1},{:.4},{:.4}\n",
                week,
                tow,
                sol_stat,
                id,
                ssat.azel[0].to_degrees(),
                ssat.azel[1].to_degrees(),
                x[j],
                std_state(ppp, sol_stat, j)
            ));
        }
    }
    out
}

/// fidelity: the statlevel>1 `$SAT` portion of upstream outsolstat for PPP
/// modes. `iflc` selects upstream's single iono-free row and `code0+codepair`
/// trailing-field formatting; callers pass the effective output frequency count.
pub fn ppp_satstat(ppp: &Ppp, time: Gtime, nfreq: usize, iflc: bool) -> String {
    const SNR_UNIT: f64 = 0.001;
    let (week, tow) = time.time2gpst();
    let mut out = String::new();
    for (sat0, ssat) in ppp.ssat.iter().enumerate() {
        if !ssat.vs {
            continue;
        }
        let id = satno2id(sat0 + 1);
        if id.is_empty() {
            continue;
        }
        for j in 0..nfreq.min(crate::ppp::NFREQ) {
            let mut code = code2obs(ssat.code[j]).to_string();
            if iflc && j == 0 && ssat.code[0] != 0 {
                for k in 1..ssat.code.len() {
                    if ssat.code[k] != 0 {
                        code = format!("{}+{}", code2obs(ssat.code[0]), code2obs(ssat.code[k]));
                        break;
                    }
                }
            }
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
                code
            ));
        }
    }
    out
}
