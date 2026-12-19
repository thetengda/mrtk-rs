//! L6 frame routing — fidelity: src/clas/mrtk_clas.c clas_route_l6frame +
//! l6health_update. routes L6D frames onto CLAS_CH_NUM coherent channels with
//! lock/handover/degradation semantics.

use mrtk_core::time::Gtime;

pub const CLAS_CH_NUM: usize = 2;
pub const CLAS_L6_NPRN: usize = 16;
pub const MINPRNQZS: i32 = 193;
pub const CLAS_L6_RELOCK_TIMEOUT: f64 = 10.0;
pub const CLAS_L6_DEGRADE_TIMEOUT: f64 = 10.0;
pub const CLAS_L6_CLEAN_NSF: i32 = 2;

/// per-prn subframe health — fidelity: clas_l6health_t
#[derive(Clone, Copy, Default)]
pub struct L6Health {
    pub nframe: i32, // frames seen in the current subframe run; -1 broken, init -1 upstream
    pub nsfok: i32,  // consecutive complete subframes
    pub tag: f64,    // last frame timestamp (receiver clock tag)
}

/// subframe continuity tracking — fidelity: l6health_update; a complete subframe
/// is 5 contiguous frames (dt <= 1.5s) starting at sf_ind; returns 1 when a
/// subframe completes
pub fn l6health_update(h: &mut L6Health, sf_ind: i32, tag: f64) -> i32 {
    let dt = if h.tag > 0.0 { tag - h.tag } else { -1.0 };
    let cont = dt > 0.0 && dt <= 1.5;
    h.tag = tag;
    if sf_ind != 0 {
        if h.nframe != 5 || !cont {
            h.nsfok = 0;
        }
        h.nframe = 1;
        return 0;
    }
    if (1..5).contains(&h.nframe) && cont {
        h.nframe += 1;
        if h.nframe == 5 {
            h.nsfok += 1;
            return 1;
        }
        return 0;
    }
    h.nframe = -1;
    h.nsfok = 0;
    0
}

/// router context — fidelity: the l6delivery/l6pattern/l6lock_time/l6sfok_time/
/// l6health fields of clas_ctx_t
pub struct ClasRouter {
    pub l6delivery: [i32; CLAS_CH_NUM],
    pub l6pattern: [i32; CLAS_CH_NUM],
    pub l6lock_time: [Gtime; CLAS_CH_NUM],
    pub l6sfok_time: [Gtime; CLAS_CH_NUM],
    pub l6health: [L6Health; CLAS_L6_NPRN],
}

impl ClasRouter {
    /// fidelity: the test's fresh() — delivery/pattern -1, health nframe -1
    pub fn new() -> Self {
        ClasRouter {
            l6delivery: [-1; CLAS_CH_NUM],
            l6pattern: [-1; CLAS_CH_NUM],
            l6lock_time: [Gtime::default(); CLAS_CH_NUM],
            l6sfok_time: [Gtime::default(); CLAS_CH_NUM],
            l6health: [L6Health {
                nframe: -1,
                nsfok: 0,
                tag: 0.0,
            }; CLAS_L6_NPRN],
        }
    }
}

impl Default for ClasRouter {
    fn default() -> Self {
        Self::new()
    }
}

/// route one L6 frame — fidelity: clas_route_l6frame; returns channel index or -1 drop
pub fn clas_route_l6frame(
    ctx: &mut ClasRouter,
    prn: i32,
    ptn: i32,
    sf_ind: i32,
    tag: f64,
    l6mrg: i32,
    now: Gtime,
) -> i32 {
    let nch = if l6mrg != 0 { CLAS_CH_NUM } else { 1 };

    // 0. subframe health of every PRN, routed or not (#414)
    let mut sfok = 0;
    let hidx = if tag > 0.0 && prn >= MINPRNQZS && prn < MINPRNQZS + CLAS_L6_NPRN as i32 {
        Some((prn - MINPRNQZS) as usize)
    } else {
        None
    };
    if let Some(i) = hidx {
        sfok = l6health_update(&mut ctx.l6health[i], sf_ind, tag);
    }

    // 1. already the active source on some channel → accept and refresh
    for ch in 0..nch {
        if ctx.l6delivery[ch] == prn {
            ctx.l6lock_time[ch] = now;
            if sfok != 0 {
                ctx.l6sfok_time[ch] = now;
            }
            return ch as i32;
        }
    }

    // 2. pick target channel — single: ch0; dual: one channel per pattern
    let target = if l6mrg == 0 {
        0
    } else {
        let mut t = usize::MAX;
        for ch in 0..nch {
            if ctx.l6pattern[ch] == ptn {
                t = ch;
                break;
            }
        }
        if t == usize::MAX {
            for ch in 0..nch {
                if ctx.l6pattern[ch] < 0 {
                    t = ch;
                    break;
                }
            }
        }
        if t == usize::MAX {
            return -1; // more patterns than channels — drop
        }
        t
    };

    // 3. (re)lock the target only if free, stale past the handover timeout, or the
    //    incumbent is degraded (frames but no complete subframe) while this PRN is
    //    clean — degraded re-locks only at a subframe start (sf_ind set)
    let locked_prn = ctx.l6delivery[target];
    let stale = ctx.l6lock_time[target].sec == 0 && ctx.l6lock_time[target].frac == 0.0
        || now.timediff(&ctx.l6lock_time[target]) > CLAS_L6_RELOCK_TIMEOUT;
    let mut degraded = false;
    if locked_prn >= 0 && !stale && sf_ind != 0 {
        if let Some(i) = hidx {
            let sfok_set =
                !(ctx.l6sfok_time[target].sec == 0 && ctx.l6sfok_time[target].frac == 0.0);
            if ctx.l6health[i].nsfok >= CLAS_L6_CLEAN_NSF && sfok_set {
                degraded = now.timediff(&ctx.l6sfok_time[target]) > CLAS_L6_DEGRADE_TIMEOUT;
            }
        }
    }

    if locked_prn < 0 || stale || degraded {
        ctx.l6delivery[target] = prn;
        ctx.l6pattern[target] = ptn;
        ctx.l6lock_time[target] = now;
        ctx.l6sfok_time[target] = now;
        return target as i32;
    }
    -1 // channel busy with a different still-active PRN → drop
}

/// channel silence probe — fidelity: clas_l6_silent; true when a locked channel's
/// source has gone silent past the re-lock timeout
pub fn clas_l6_silent(ctx: &ClasRouter, ch: usize, time: Gtime) -> bool {
    if ch >= CLAS_CH_NUM
        || ctx.l6delivery[ch] < 0
        || (ctx.l6lock_time[ch].sec == 0 && ctx.l6lock_time[ch].frac == 0.0)
    {
        return false;
    }
    time.timediff(&ctx.l6lock_time[ch]) > CLAS_L6_RELOCK_TIMEOUT
}
