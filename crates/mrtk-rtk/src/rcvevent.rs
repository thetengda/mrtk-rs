//! Partial Rust port of upstream `apps/rtkrcv/rcvevent.c`: sequence-numbered
//! event ring used by the rtk receiver command layer. Do not treat this as a
//! complete port of upstream rcvevent/rtkrcv console behavior.

use mrtk_core::time::Gtime;

pub const RCVEVENT_TEXT: usize = 256;
pub const RCVEVENT_STATUS: i32 = 0;
pub const RCVEVENT_SOLUTION: i32 = 1;
pub const RCVEVENT_LOG: i32 = 2;

pub const SOLQ_FIX: u8 = 2;
pub const SOLQ_FLOAT: u8 = 3;

/// fidelity: sol_t display subset
#[derive(Clone, Default)]
pub struct Sol {
    pub time: Gtime,
    pub stat: u8,
    pub rr: [f64; 6],
    pub qr: [f32; 6],
    pub qv: [f32; 6],
    pub dtr: [f64; 6],
    pub age: f64,
    pub ratio: f32,
}

#[derive(Clone, Default)]
pub struct RcvEventSolution {
    pub sol: Sol,
    pub rb: [f64; 3],
    pub geoid_model: i32,
    pub height_type: i32,
    pub has_separation: bool,
    pub separation: f64,
}

#[derive(Clone)]
pub struct RcvEvent {
    pub seq: u64,
    pub kind: i32,
    pub status_state: i32,
    pub status_stop_reason: i32,
    pub status_last_error: i32,
    pub solution: RcvEventSolution,
    pub log_text: String,
}

#[allow(clippy::derivable_impls)]
impl Default for RcvEvent {
    fn default() -> Self {
        RcvEvent {
            seq: 0,
            kind: 0,
            status_state: 0,
            status_stop_reason: 0,
            status_last_error: 0,
            solution: RcvEventSolution::default(),
            log_text: String::new(),
        }
    }
}

pub struct RcvEventRing {
    pub buf: Vec<RcvEvent>,
    pub cap: usize,
    pub last: u64,
}

/// fidelity: rcvevent_solution_finite — display fields only (velocity/clock
/// bias excluded)
pub fn rcvevent_solution_finite(s: &RcvEventSolution) -> bool {
    if !(s.sol.time.frac.is_finite() && s.sol.age.is_finite() && s.sol.ratio.is_finite()) {
        return false;
    }
    for i in 0..3 {
        if !s.sol.rr[i].is_finite() || !s.rb[i].is_finite() {
            return false;
        }
    }
    for i in 0..6 {
        if !s.sol.qr[i].is_finite() {
            return false;
        }
    }
    !s.has_separation || s.separation.is_finite()
}

pub fn rcvevent_init(cap: usize) -> Option<RcvEventRing> {
    if cap == 0 {
        return None;
    }
    Some(RcvEventRing {
        buf: vec![RcvEvent::default(); cap],
        cap,
        last: 0,
    })
}

fn slotidx(cap: usize, seq: u64) -> usize {
    ((seq - 1) % cap as u64) as usize
}

/// fidelity: rcvevent_publish — append with next seq, dropping oldest
pub fn rcvevent_publish(ring: &mut RcvEventRing, ev: &RcvEvent) -> u64 {
    ring.last += 1;
    let idx = slotidx(ring.cap, ring.last);
    let mut e = ev.clone();
    e.seq = ring.last;
    ring.buf[idx] = e;
    ring.last
}

pub fn rcvevent_oldest(ring: &RcvEventRing) -> u64 {
    if ring.last == 0 {
        return 0;
    }
    if ring.last > ring.cap as u64 {
        ring.last - ring.cap as u64 + 1
    } else {
        1
    }
}

pub fn rcvevent_get(ring: &RcvEventRing, seq: u64) -> Option<&RcvEvent> {
    if seq == 0 || seq > ring.last || seq < rcvevent_oldest(ring) {
        return None;
    }
    Some(&ring.buf[slotidx(ring.cap, seq)])
}

/// fidelity: rcvevent_read_newest — up to limit newest of kind with seq >
/// after, oldest first; next cursor = last published seq
pub fn rcvevent_read_newest(
    ring: &RcvEventRing,
    after: u64,
    kind: i32,
    out: &mut Vec<RcvEvent>,
    limit: usize,
    next: &mut u64,
) -> usize {
    let mut low = rcvevent_oldest(ring);
    if low < after + 1 {
        low = after + 1;
    }
    let mut first = ring.last + 1;
    let mut n = 0usize;
    let mut seq = ring.last;
    while seq >= low && seq >= 1 && n < limit {
        if ring.buf[slotidx(ring.cap, seq)].kind == kind {
            first = seq;
            n += 1;
        }
        if seq == 0 {
            break;
        }
        seq -= 1;
    }
    out.clear();
    let mut cnt = 0usize;
    if first <= ring.last {
        for s in first..=ring.last {
            if ring.buf[slotidx(ring.cap, s)].kind == kind {
                out.push(ring.buf[slotidx(ring.cap, s)].clone());
                cnt += 1;
            }
        }
    }
    *next = ring.last;
    cnt
}
