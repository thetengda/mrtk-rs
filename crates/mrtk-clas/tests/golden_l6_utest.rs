//! golden reproduction of upstream utest_clas_l6.c — batch 1: subframe assembly
//! continuity scenarios (#363). masks + 32 clock messages; clock 31 straddles
//! frames 1-2, so a frame-2 gap costs exactly the clocks from frame 2 on.
//! scenarios 5-8 (week rollover) / 12-16 (multi-channel) land with the
//! week_ref/time_gps wiring and the l6mrg ctx layer — split documented in ledger.
use mrtk_clas::bytestream::{getbitu, setbitu};
use mrtk_clas::dispatch::{feed_byte, set_l6tag, ChannelState};

const WEEK: i32 = 2068;
const SFBITS: usize = 1695 * 5;
const IOD: u64 = 3;

struct W {
    sb: Vec<u8>,
    n: usize,
}
impl W {
    fn new() -> Self {
        W {
            sb: vec![0u8; SFBITS / 8 + 1],
            n: 0,
        }
    }
    fn put(&mut self, nbit: usize, v: u64) {
        setbitu(&mut self.sb, self.n, nbit, v);
        self.n += nbit;
    }
}

fn put_mask(w: &mut W, tow: u64) {
    w.put(12, 4073);
    w.put(4, 1);
    w.put(20, tow);
    w.put(4, 0);
    w.put(1, 1);
    w.put(4, IOD);
    w.put(4, 1);
    w.put(4, 0); // GPS
    w.put(8, 0x80); // G01
    w.put(32, 0);
    w.put(16, 0x8000);
    w.put(1, 0);
}

fn put_clock(w: &mut W, hourly: u64) {
    w.put(12, 4073);
    w.put(4, 3);
    w.put(12, hourly);
    w.put(4, 0);
    w.put(1, 0); // last message
    w.put(4, IOD);
    w.put(15, 100);
}

fn build_continuity_subframe() -> W {
    let mut w = W::new();
    put_mask(&mut w, 7170);
    for _ in 0..32 {
        put_clock(&mut w, 3570);
    }
    w
}

fn input_frame(ch: &mut ChannelState, sb: &[u8], n: usize, tag: f64) -> usize {
    let mut fr = [0u8; 250];
    fr[0] = 0x1A;
    fr[1] = 0xCF;
    fr[2] = 0xFC;
    fr[3] = 0x1D;
    fr[4] = 193;
    fr[5] = if n == 0 { 0xA1 } else { 0xA0 };
    fr[6] = getbitu(sb, 1695 * n, 7) as u8;
    for i in 0..211 {
        fr[7 + i] = getbitu(sb, 1695 * n + 7 + 8 * i, 8) as u8;
    }
    if tag > 0.0 {
        set_l6tag(ch, tag);
    }
    let mut nmsg = 0;
    for &b in fr.iter() {
        feed_byte(ch, b, WEEK);
    }
    // count decoded ST3 clocks via the subtype counter delta
    nmsg += ch.nmsg[3];
    nmsg
}

fn input_subframe(ch: &mut ChannelState, sb: &[u8], tags: Option<&[f64; 5]>) -> usize {
    let before = ch.nmsg[3];
    for n in 0..5 {
        let tag = tags.map(|t| t[n]).unwrap_or(0.0);
        input_frame(ch, sb, n, tag);
    }
    ch.nmsg[3] - before
}

#[test]
fn golden_l6_continuity() {
    let w = build_continuity_subframe();

    // (1) consecutive tags: every message decodes
    let mut ch = ChannelState::default();
    let ok = [100.0, 101.0, 102.0, 103.0, 104.0];
    assert_eq!(
        input_subframe(&mut ch, &w.sb, Some(&ok)),
        32,
        "(1) consecutive frames"
    );

    // (2) frame 2 tagged 2 s after frame 1: messages from frame 2 on dropped
    let mut ch = ChannelState::default();
    let gap = [100.0, 102.0, 103.0, 104.0, 105.0];
    assert_eq!(
        input_subframe(&mut ch, &w.sb, Some(&gap)),
        30,
        "(2) frame gap"
    );

    // (3) no tags: unchecked, every message decodes
    let mut ch = ChannelState::default();
    assert_eq!(input_subframe(&mut ch, &w.sb, None), 32, "(3) no tags");

    // (4) tag going backwards: dropped
    let mut ch = ChannelState::default();
    let back = [100.0, 99.0, 100.0, 101.0, 102.0];
    assert_eq!(
        input_subframe(&mut ch, &w.sb, Some(&back)),
        30,
        "(4) backwards tag"
    );

    // (2b) the next subframe decodes again after a discarded one
    let mut ch = ChannelState::default();
    input_subframe(&mut ch, &w.sb, Some(&gap));
    let next = [106.0, 107.0, 108.0, 109.0, 110.0];
    assert_eq!(
        input_subframe(&mut ch, &w.sb, Some(&next)),
        32,
        "(2b) recovery after discard"
    );
}

fn clock_time(ch: &ChannelState) -> (i64, i64) {
    // invert time_gps_s = 315964800 + week*604800 + tow
    let t0 = ch.dec[0].t0[1][0];
    let total = t0 - 315964800;
    (total % 604800, total / 604800)
}

#[test]
fn golden_l6_hour_wrap() {
    // (8) frame 7170: mask + clock in the same subframe — within-hour unchanged
    let mut ch = ChannelState::default();
    let mut w = W::new();
    put_mask(&mut w, 7170);
    put_clock(&mut w, 3570);
    input_subframe(&mut ch, &w.sb, None);
    let (tow, week) = clock_time(&ch);
    assert_eq!(
        (tow, week),
        (7170, WEEK as i64),
        "(8) clock within the hour"
    );

    // (5) hour-top ST1 lost: clock with hourly epoch 5 dated 7205 not 3605
    let mut w = W::new();
    put_clock(&mut w, 5);
    input_subframe(&mut ch, &w.sb, None);
    let (tow, week) = clock_time(&ch);
    assert_eq!((tow, week), (7205, WEEK as i64), "(5) hour-top ST1 lost");

    // (6) next ST1 keeps tow0 consistent
    let mut w = W::new();
    put_mask(&mut w, 7230);
    put_clock(&mut w, 30);
    input_subframe(&mut ch, &w.sb, None);
    let (tow, _) = clock_time(&ch);
    assert_eq!(tow, 7230, "(6) next ST1 consistent");

    // (7) end of week: mask 604770 then week-top mask lost — epoch 5 dated week+1
    let mut ch = ChannelState::default();
    let mut w = W::new();
    put_mask(&mut w, 604770);
    put_clock(&mut w, 3570);
    input_subframe(&mut ch, &w.sb, None);
    let mut w = W::new();
    put_clock(&mut w, 5);
    input_subframe(&mut ch, &w.sb, None);
    let (tow, week) = clock_time(&ch);
    assert_eq!(
        (tow, week),
        (5, WEEK as i64 + 1),
        "(7) week rollover without ST1"
    );
}
