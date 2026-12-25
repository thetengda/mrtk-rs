//! Partial behavioral port of upstream `develop @ b9bf8206`
//! `tests/utest/utest_rcvevent.c`: publication order, sequence lookup,
//! overflow, and newest-solution copying. This file should not be cited as
//! complete upstream coverage until the remaining finite-validation and API
//! edge cases are mapped one-to-one.

use mrtk_rtk::rcvevent::*;

fn publish_log(ring: &mut RcvEventRing, text: &str) -> u64 {
    let mut ev = RcvEvent::default();
    ev.kind = RCVEVENT_LOG;
    ev.log_text = text.to_string();
    rcvevent_publish(ring, &ev)
}

fn publish_solution(ring: &mut RcvEventRing, week_sec: i64, stat: u8) -> u64 {
    let mut ev = RcvEvent::default();
    ev.kind = RCVEVENT_SOLUTION;
    ev.solution.sol.time.sec = week_sec;
    ev.solution.sol.stat = stat;
    ev.solution.rb[0] = 1.0;
    rcvevent_publish(ring, &ev)
}

#[test]
fn golden_rcvevent() {
    /* empty */
    {
        let mut ring = rcvevent_init(4).unwrap();
        assert_eq!(rcvevent_oldest(&ring), 0, "empty: oldest 0");
        assert!(
            rcvevent_get(&ring, 0).is_none() && rcvevent_get(&ring, 1).is_none(),
            "empty: no entries"
        );
        let _ = &mut ring;
    }
    /* publish */
    {
        let mut ring = rcvevent_init(4).unwrap();
        let message: String = std::iter::repeat('a').take(RCVEVENT_TEXT - 1).collect();
        assert!(
            publish_log(&mut ring, &message) == 1
                && publish_solution(&mut ring, 100, SOLQ_FIX) == 2
                && publish_log(&mut ring, "c") == 3,
            "seq starts at 1 across kinds"
        );
        let ev = rcvevent_get(&ring, 1).unwrap();
        assert!(
            ev.seq == 1 && ev.kind == RCVEVENT_LOG && ev.log_text == message,
            "full log payload copied"
        );
        let ev = rcvevent_get(&ring, 2).unwrap();
        assert!(
            ev.seq == 2
                && ev.kind == RCVEVENT_SOLUTION
                && ev.solution.sol.time.sec == 100
                && ev.solution.sol.stat == SOLQ_FIX
                && ev.solution.rb[0] == 1.0,
            "solution payload copied"
        );
    }
    /* overflow */
    {
        let mut ring = rcvevent_init(4).unwrap();
        for i in 1..=10 {
            publish_log(&mut ring, &i.to_string());
        }
        assert!(
            ring.last == 10 && rcvevent_oldest(&ring) == 7,
            "10 into 4: oldest 7"
        );
        assert!(
            rcvevent_get(&ring, 6).is_none() && rcvevent_get(&ring, 11).is_none(),
            "dropped and future absent"
        );
        let ev = rcvevent_get(&ring, 7).unwrap();
        assert!(ev.seq == 7 && ev.log_text == "7", "oldest held entry");
    }
    /* read_newest */
    {
        let mut ring = rcvevent_init(8).unwrap();
        let mut out: Vec<RcvEvent> = Vec::new();
        let mut next = 0u64;
        let n = rcvevent_read_newest(&ring, 0, RCVEVENT_SOLUTION, &mut out, 2, &mut next);
        assert!(n == 0 && next == 0, "empty: nothing, next 0");
        for i in 1..=12i64 {
            if i % 2 == 1 {
                publish_solution(&mut ring, i, SOLQ_FLOAT);
            } else {
                publish_log(&mut ring, "x");
            }
        }
        let n = rcvevent_read_newest(&ring, 0, RCVEVENT_SOLUTION, &mut out, 2, &mut next);
        assert!(
            n == 2 && out[0].seq == 9 && out[1].seq == 11 && next == 12,
            "newest 2 solutions, oldest first"
        );
        let n = rcvevent_read_newest(&ring, 0, RCVEVENT_SOLUTION, &mut out, 8, &mut next);
        assert!(
            n == 4 && out[0].seq == 5 && out[3].seq == 11,
            "dropped skipped: held 5..11"
        );
        let n = rcvevent_read_newest(&ring, 9, RCVEVENT_SOLUTION, &mut out, 8, &mut next);
        assert!(
            n == 1 && out[0].seq == 11 && out[0].solution.sol.time.sec == 11,
            "after 9: only 11"
        );
        let n = rcvevent_read_newest(&ring, 11, RCVEVENT_SOLUTION, &mut out, 8, &mut next);
        assert!(n == 0 && next == 12, "after 11: none, cursor to last");
        let n = rcvevent_read_newest(&ring, 12, RCVEVENT_SOLUTION, &mut out, 8, &mut next);
        assert!(n == 0 && next == 12, "after last: none");
        let n = rcvevent_read_newest(&ring, 0, RCVEVENT_STATUS, &mut out, 8, &mut next);
        assert!(n == 0, "no event of the kind");
    }
    /* solution_finite */
    {
        let mut s = RcvEventSolution::default();
        assert!(rcvevent_solution_finite(&s), "finite solution");
        s.sol.rr[3] = f64::NAN;
        s.sol.qv[0] = f32::NAN;
        s.sol.dtr[0] = f64::INFINITY;
        assert!(
            rcvevent_solution_finite(&s),
            "display does not use velocity or clock bias"
        );
        s.sol.time.frac = f64::NAN;
        assert!(!rcvevent_solution_finite(&s), "non-finite time rejected");
        s.sol.time.frac = 0.5;
        s.sol.qr[5] = f32::INFINITY;
        assert!(
            !rcvevent_solution_finite(&s),
            "non-finite covariance rejected"
        );
        s.sol.qr[5] = 0.0;
        s.rb[1] = f64::NAN;
        assert!(!rcvevent_solution_finite(&s), "non-finite base rejected");
        s.rb[1] = 0.0;
        s.separation = f64::NAN;
        s.has_separation = true;
        assert!(
            !rcvevent_solution_finite(&s),
            "non-finite separation rejected"
        );
    }
}
