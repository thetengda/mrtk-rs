//! utest parity: t_clas_route — L6 frame routing state machine: lock/handover/
//! degradation/silence semantics, exact scenario sequence from the upstream test.

use mrtk_clas::route::{clas_l6_silent, clas_route_l6frame, ClasRouter};
use mrtk_core::time::Gtime;

fn at(t: i64) -> Gtime {
    Gtime {
        sec: 1000000000 + t,
        frac: 0.0,
    }
}

fn route(
    ctx: &mut ClasRouter,
    prn: i32,
    ptn: i32,
    sf_ind: i32,
    tag: f64,
    l6mrg: i32,
    now: Gtime,
) -> i32 {
    clas_route_l6frame(ctx, prn, ptn, sf_ind, tag, l6mrg, now)
}

#[test]
fn test_single() {
    let mut ctx = ClasRouter::new();
    assert_eq!(
        route(&mut ctx, 194, 2, 0, 0.0, 0, at(0)),
        0,
        "first PRN locks ch0"
    );
    assert_eq!(
        route(&mut ctx, 194, 2, 0, 0.0, 0, at(1)),
        0,
        "active PRN stays on ch0"
    );
    assert_eq!(
        route(&mut ctx, 199, 1, 0, 0.0, 0, at(1)),
        -1,
        "interleaved 2nd PRN dropped"
    );
    assert_eq!(
        route(&mut ctx, 194, 2, 0, 0.0, 0, at(5)),
        0,
        "active PRN refreshes lock"
    );
    assert_eq!(
        route(&mut ctx, 199, 1, 0, 0.0, 0, at(8)),
        -1,
        "2nd PRN still dropped within timeout"
    );
    assert_eq!(
        route(&mut ctx, 199, 1, 0, 0.0, 0, at(16)),
        0,
        "re-lock to new PRN after timeout"
    );
    assert_eq!(
        route(&mut ctx, 199, 1, 0, 0.0, 0, at(17)),
        0,
        "new active PRN stays on ch0"
    );
    assert_eq!(
        route(&mut ctx, 194, 2, 0, 0.0, 0, at(17)),
        -1,
        "old PRN now dropped"
    );
}

#[test]
fn test_dual() {
    let mut ctx = ClasRouter::new();
    assert_eq!(
        route(&mut ctx, 194, 2, 0, 0.0, 1, at(0)),
        0,
        "pattern 2 → ch0"
    );
    assert_eq!(
        route(&mut ctx, 199, 1, 0, 0.0, 1, at(0)),
        1,
        "pattern 1 → ch1"
    );
    assert_eq!(
        route(&mut ctx, 194, 2, 0, 0.0, 1, at(0)),
        0,
        "pattern 2 PRN stays ch0"
    );
    assert_eq!(
        route(&mut ctx, 195, 1, 0, 0.0, 1, at(1)),
        -1,
        "2nd same-pattern PRN dropped"
    );
    assert_eq!(
        route(&mut ctx, 195, 1, 0, 0.0, 1, at(12)),
        1,
        "same-pattern handover re-locks ch1"
    );
    assert_eq!(
        route(&mut ctx, 195, 1, 0, 0.0, 1, at(13)),
        1,
        "new active PRN stays ch1"
    );
    assert_eq!(
        route(&mut ctx, 199, 1, 0, 0.0, 1, at(13)),
        -1,
        "replaced PRN now dropped"
    );
    assert_eq!(
        route(&mut ctx, 194, 2, 0, 0.0, 1, at(13)),
        0,
        "active PRN short-circuits regardless of pattern"
    );
}

fn every3(t: i64) -> bool {
    t % 3 != 0
}

/// fidelity: the upstream feed() — prn a with pattern 1 masked, prn b pattern 0 every tick
#[allow(clippy::too_many_arguments)]
fn feed(
    ctx: &mut ClasRouter,
    a: i32,
    b: i32,
    t0: i64,
    t1: i64,
    mask_a: fn(i64) -> bool,
    l6mrg: i32,
    cha: &mut i32,
    chb: &mut i32,
) {
    for t in t0..t1 {
        if mask_a(t) {
            *cha = route(
                ctx,
                a,
                1,
                if t % 5 == 0 { 1 } else { 0 },
                1000.0 + t as f64,
                l6mrg,
                at(t),
            );
        }
        *chb = route(
            ctx,
            b,
            0,
            if t % 5 == 0 { 1 } else { 0 },
            1000.0 + t as f64,
            l6mrg,
            at(t),
        );
    }
}

fn all(_t: i64) -> bool {
    true
}
fn none(_t: i64) -> bool {
    false
}

#[test]
fn test_degraded() {
    let mut ctx = ClasRouter::new();
    let mut cha = -9;
    let mut chb = -9;
    feed(&mut ctx, 194, 195, 0, 30, all, 0, &mut cha, &mut chb);
    assert!(cha == 0 && chb == -1, "both clean, first PRN keeps ch0");
    let mut t_end = 0i64;
    for t in 30..60 {
        if every3(t) {
            cha = route(
                &mut ctx,
                194,
                1,
                if t % 5 == 0 { 1 } else { 0 },
                1000.0 + t as f64,
                0,
                at(t),
            );
        }
        chb = route(
            &mut ctx,
            195,
            0,
            if t % 5 == 0 { 1 } else { 0 },
            1000.0 + t as f64,
            0,
            at(t),
        );
        t_end = t;
        if chb == 0 {
            break;
        }
    }
    assert_eq!(chb, 0, "clean PRN takes over ch0");
    assert_eq!(
        t_end, 40,
        "re-lock on the first subframe start after the degrade timeout"
    );
    assert_eq!(
        route(
            &mut ctx,
            194,
            1,
            0,
            1000.0 + t_end as f64 + 1.0,
            0,
            at(t_end + 1)
        ),
        -1,
        "old PRN now dropped"
    );
    feed(
        &mut ctx,
        194,
        195,
        t_end + 1,
        t_end + 60,
        all,
        0,
        &mut cha,
        &mut chb,
    );
    assert!(
        chb == 0 && cha == -1,
        "recovered old PRN does not take the lock back"
    );
}

#[test]
fn test_both_degraded() {
    let mut ctx = ClasRouter::new();
    let mut cha = -9;
    let mut chb = -9;
    feed(&mut ctx, 194, 195, 0, 10, all, 0, &mut cha, &mut chb);
    let mut moved = 0;
    for t in 10..120 {
        if every3(t) {
            cha = route(
                &mut ctx,
                194,
                1,
                if t % 5 == 0 { 1 } else { 0 },
                1000.0 + t as f64,
                0,
                at(t),
            );
        }
        if (t + 1) % 3 != 0 {
            chb = route(
                &mut ctx,
                195,
                0,
                if t % 5 == 0 { 1 } else { 0 },
                1000.0 + t as f64,
                0,
                at(t),
            );
            if chb == 0 {
                moved = 1;
            }
        }
    }
    assert!(moved == 0 && cha == 0, "lock kept on the original PRN");
}

#[test]
fn test_degraded_edges() {
    let mut ctx = ClasRouter::new();
    let mut cha = -9;
    let mut chb = -9;
    feed(&mut ctx, 194, 195, 0, 10, all, 0, &mut cha, &mut chb);
    feed(&mut ctx, 194, 195, 10, 40, none, 0, &mut cha, &mut chb);
    assert_eq!(chb, 0, "silence: handover re-lock still applies");

    // no time tag: degraded source is kept (silence timeout only)
    let mut ctx = ClasRouter::new();
    let mut moved = 0;
    for t in 0..120 {
        if t < 10 || every3(t) {
            route(
                &mut ctx,
                194,
                1,
                if t % 5 == 0 { 1 } else { 0 },
                0.0,
                0,
                at(t),
            );
        }
        if route(
            &mut ctx,
            195,
            0,
            if t % 5 == 0 { 1 } else { 0 },
            0.0,
            0,
            at(t),
        ) == 0
        {
            moved = 1;
        }
    }
    assert_eq!(moved, 0, "no time tag: degraded source is kept");

    // dual degraded: same-pattern clean PRN takes over its channel at t=20
    let mut ctx = ClasRouter::new();
    for t in 0..10 {
        route(
            &mut ctx,
            194,
            1,
            if t % 5 == 0 { 1 } else { 0 },
            1000.0 + t as f64,
            1,
            at(t),
        );
        route(
            &mut ctx,
            199,
            0,
            if t % 5 == 0 { 1 } else { 0 },
            1000.0 + t as f64,
            1,
            at(t),
        );
    }
    let mut moved = -1i64;
    let mut cha = 1;
    for t in 10..60 {
        if moved >= 0 {
            break;
        }
        if every3(t) {
            route(
                &mut ctx,
                194,
                1,
                if t % 5 == 0 { 1 } else { 0 },
                1000.0 + t as f64,
                1,
                at(t),
            );
        }
        cha &= if route(
            &mut ctx,
            199,
            0,
            if t % 5 == 0 { 1 } else { 0 },
            1000.0 + t as f64,
            1,
            at(t),
        ) == 1
        {
            1
        } else {
            0
        };
        if route(
            &mut ctx,
            195,
            1,
            if t % 5 == 0 { 1 } else { 0 },
            1000.0 + t as f64,
            1,
            at(t),
        ) >= 0
        {
            moved = t;
        }
    }
    assert!(
        moved == 20 && ctx.l6delivery[0] == 195,
        "dual degraded: clean PRN takes over its channel"
    );
    assert!(
        cha == 1 && ctx.l6delivery[1] == 199,
        "dual degraded: other pattern's channel unaffected"
    );
}

#[test]
fn test_silent() {
    let mut ctx = ClasRouter::new();
    assert!(
        !clas_l6_silent(&ctx, 0, at(100)),
        "never-locked channel is not silent"
    );
    for t in 0..20 {
        route(
            &mut ctx,
            194,
            1,
            if t % 5 == 0 { 1 } else { 0 },
            1000.0 + t as f64,
            1,
            at(t),
        );
        route(
            &mut ctx,
            199,
            0,
            if t % 5 == 0 { 1 } else { 0 },
            1000.0 + t as f64,
            1,
            at(t),
        );
    }
    assert!(
        !clas_l6_silent(&ctx, 0, at(20)) && !clas_l6_silent(&ctx, 1, at(20)),
        "both live"
    );
    for t in 20..40 {
        route(
            &mut ctx,
            199,
            0,
            if t % 5 == 0 { 1 } else { 0 },
            1000.0 + t as f64,
            1,
            at(t),
        );
    }
    assert!(
        !clas_l6_silent(&ctx, 0, at(29)),
        "not before the re-lock timeout"
    );
    assert!(clas_l6_silent(&ctx, 0, at(30)), "silent past the timeout");
    assert!(
        !clas_l6_silent(&ctx, 1, at(39)),
        "other pattern's channel still live"
    );
    route(&mut ctx, 196, 1, 1, 1040.0, 1, at(40));
    assert!(
        ctx.l6delivery[0] == 196 && !clas_l6_silent(&ctx, 0, at(40)),
        "a new PRN of the pattern revives it"
    );
}
