//! Partial Rust port of upstream `apps/rtkrcv/rcvevent.c`: sequence-numbered
//! event ring used by the rcvcmd layer. Coverage is incomplete; see the
//! companion utest lane and COVERAGE.md before treating it as parity.

use mrtk_post::sol::Sol;

pub const RCVEVENT_TEXT: usize = 160;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EventKind {
    Status,
    Solution,
    Log,
}

/// fidelity: rcvevent_status_t
#[derive(Clone, Copy, Default, Debug)]
pub struct EventStatus {
    pub state: i32,
    pub stop_reason: i32,
    pub last_error: i32,
}

/// fidelity: rcvevent_solution_t
#[derive(Clone, Copy, Default)]
pub struct EventSolution {
    pub sol: Sol,
    pub rb: [f64; 3],
    pub geoid_model: i32,
    pub height_type: i32,
    pub separation: f64,
    pub has_separation: bool,
}

/// fidelity: rcvevent_t
#[derive(Clone, Copy)]
pub struct RcvEvent {
    pub seq: u64,
    pub kind: i32,
    pub status: EventStatus,
    pub solution: EventSolution,
    pub log_text: [u8; RCVEVENT_TEXT],
}

impl Default for RcvEvent {
    fn default() -> Self {
        RcvEvent {
            seq: 0,
            kind: 0,
            status: EventStatus::default(),
            solution: EventSolution::default(),
            log_text: [0; RCVEVENT_TEXT],
        }
    }
}

pub const KIND_STATUS: i32 = 0;
pub const KIND_SOLUTION: i32 = 1;
pub const KIND_LOG: i32 = 2;

/// fidelity: rcvevent_ring_t
pub struct EventRing {
    pub buf: Vec<RcvEvent>,
    pub cap: usize,
    pub last: u64,
}

impl EventRing {
    pub fn new(cap: usize) -> Self {
        EventRing {
            buf: vec![RcvEvent::default(); cap],
            cap,
            last: 0,
        }
    }
    fn slot(&self, seq: u64) -> usize {
        ((seq - 1) % self.cap as u64) as usize
    }
    /// fidelity: rcvevent_publish — copy into the slot, stamp the sequence
    pub fn publish(&mut self, ev: &RcvEvent) -> u64 {
        self.last += 1;
        let idx = self.slot(self.last);
        self.buf[idx] = *ev;
        self.buf[idx].seq = self.last;
        self.last
    }
    /// fidelity: rcvevent_oldest
    pub fn oldest(&self) -> u64 {
        if self.last == 0 {
            return 0;
        }
        if self.last > self.cap as u64 {
            self.last - self.cap as u64 + 1
        } else {
            1
        }
    }
    /// fidelity: rcvevent_get
    pub fn get(&self, seq: u64) -> Option<&RcvEvent> {
        if seq == 0 || seq > self.last || seq < self.oldest() {
            return None;
        }
        Some(&self.buf[self.slot(seq)])
    }
    /// fidelity: rcvevent_read_newest — newest-first scan for the contiguous
    /// run of `kind`, returned oldest-first
    pub fn read_newest(
        &self,
        after: u64,
        kind: i32,
        out: &mut Vec<RcvEvent>,
        limit: usize,
    ) -> usize {
        let mut low = self.oldest();
        if low < after + 1 {
            low = after + 1;
        }
        if self.last == 0 || low == 0 || low > self.last {
            return 0;
        }
        let mut first = self.last + 1;
        let mut n = 0usize;
        let mut seq = self.last;
        loop {
            if self.buf[self.slot(seq)].kind == kind {
                first = seq;
                n += 1;
            }
            if seq <= low || n >= limit {
                break;
            }
            seq -= 1;
        }
        n = 0;
        for s in first..=self.last {
            if self.buf[self.slot(s)].kind == kind {
                out.push(self.buf[self.slot(s)]);
                n += 1;
            }
        }
        n
    }
}

/// fidelity: rcvevent_solution_finite
pub fn solution_finite(s: &EventSolution) -> bool {
    if !s.sol.time.frac.is_finite() || !s.sol.age.is_finite() || !s.sol.ratio.is_finite() {
        return false;
    }
    for i in 0..3 {
        if !s.sol.rr[i].is_finite() || !s.rb[i].is_finite() {
            return false;
        }
    }
    for q in s.sol.qr.iter() {
        if !q.is_finite() {
            return false;
        }
    }
    !s.has_separation || s.separation.is_finite()
}
