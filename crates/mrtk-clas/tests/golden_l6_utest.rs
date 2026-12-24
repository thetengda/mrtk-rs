//! golden reproduction of upstream utest_clas_l6.c — batch 1: subframe assembly
//! continuity scenarios (#363). masks + 32 clock messages; clock 31 straddles
//! frames 1-2, so a frame-2 gap costs exactly the clocks from frame 2 on.
//! scenarios 5-8 (week rollover) and 12-16 (multi-channel week anchoring)
//! exercise the production week_ref/time_gps wiring through the byte-feed seam.
use mrtk_clas::bytestream::{getbitu, setbitu};
use mrtk_clas::dispatch::{
    feed_byte, feed_byte_with_anchor, set_l6tag, set_week_ref, week_ref_anchor, ChannelState,
};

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

fn input_frame_week(ch: &mut ChannelState, sb: &[u8], n: usize, tag: f64, week: i32) -> usize {
    input_frame_week_anchor(ch, sb, n, tag, week, None)
}

fn input_frame_week_anchor(
    ch: &mut ChannelState,
    sb: &[u8],
    n: usize,
    tag: f64,
    week: i32,
    anchor: Option<mrtk_clas::decode::WeekRefAnchor>,
) -> usize {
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
        feed_byte_with_anchor(ch, b, week, anchor);
    }
    nmsg += ch.nmsg[3];
    nmsg
}

fn input_frame(ch: &mut ChannelState, sb: &[u8], n: usize, tag: f64) -> usize {
    input_frame_week(ch, sb, n, tag, WEEK)
}

fn input_subframe_week(
    ch: &mut ChannelState,
    sb: &[u8],
    tags: Option<&[f64; 5]>,
    week: i32,
) -> usize {
    input_subframe_week_anchor(ch, sb, tags, week, None)
}

fn input_subframe_week_anchor(
    ch: &mut ChannelState,
    sb: &[u8],
    tags: Option<&[f64; 5]>,
    week: i32,
    anchor: Option<mrtk_clas::decode::WeekRefAnchor>,
) -> usize {
    let before = ch.nmsg[3];
    for n in 0..5 {
        let tag = tags.map(|t| t[n]).unwrap_or(0.0);
        input_frame_week_anchor(ch, sb, n, tag, week, anchor);
    }
    ch.nmsg[3] - before
}

fn input_subframe(ch: &mut ChannelState, sb: &[u8], tags: Option<&[f64; 5]>) -> usize {
    input_subframe_week(ch, sb, tags, WEEK)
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

#[test]
fn golden_l6_week_base_once_init_rollover() {
    // upstream initializes the GPS week reference once from rover time. Feeding
    // the post-rollover stream with rover week+1 must not add that week again
    // on top of the rollover delta already carried by week_ref.
    let mut ch = ChannelState::default();
    let mut w = W::new();
    put_mask(&mut w, 604770);
    put_clock(&mut w, 3575);
    input_subframe_week(&mut ch, &w.sb, None, WEEK);
    let mut w = W::new();
    put_clock(&mut w, 5);
    input_subframe_week(&mut ch, &w.sb, None, WEEK + 1);
    let (tow, week) = clock_time(&ch);
    assert_eq!(
        (tow, week),
        (5, WEEK as i64 + 1),
        "post-rollover feed week must not double-count the initialized week base"
    );
}

fn put_dense_mask(w: &mut W, tow: u64) {
    // GPS 20, Galileo 20, QZSS 7 satellites x 16 signals, every cell set
    w.put(12, 4073);
    w.put(4, 1);
    w.put(20, tow);
    w.put(4, 0);
    w.put(1, 1);
    w.put(4, IOD);
    w.put(4, 3);
    for (id, nsat, hi, lo) in [
        (0u64, 20, 0xFFu64, 0xFFF00000u64),
        (2, 20, 0xFF, 0xFFF00000),
        (4, 7, 0xFE, 0),
    ] {
        w.put(4, id);
        w.put(8, hi);
        w.put(32, lo);
        w.put(16, 0xFFFF);
        w.put(1, 1); // cell mask follows
        for _ in 0..nsat {
            w.put(16, 0xFFFF);
        }
    }
}

#[test]
fn golden_l6_dense_mask_frame1() {
    // (10) mask with cell masks decoded from frame 1 alone — satellite/signal
    // masks read inside each GNSS block, not from the cell-mask bits after it
    let mut ch = ChannelState::default();
    let mut w = W::new();
    put_dense_mask(&mut w, 7170);
    while w.n < 1695 {
        w.put(1, 1);
    }
    input_frame(&mut ch, &w.sb, 0, 100.0);
    assert_eq!(ch.iod, IOD as i32, "(10) dense mask decoded from frame 1");
    assert_eq!(ch.l6.tow_last, 7170, "(10) mask tow");
}

#[test]
fn golden_l6_clock_prn() {
    // (11) clock bank sets record the delivering L6 PRN and keep it
    let mut ch = ChannelState::default();
    let mut w = W::new();
    ch.l6.ftag = 0.0;
    put_mask(&mut w, 7170);
    put_clock(&mut w, 3570);
    input_subframe_prn(&mut ch, &w.sb, 194);
    let mut w = W::new();
    put_mask(&mut w, 7200);
    put_clock(&mut w, 5);
    input_subframe_prn(&mut ch, &w.sb, 195);
    let find = |tow: f64, ch: &ChannelState| {
        ch.bank
            .clocks
            .iter()
            .find(|c| {
                c.in_use && (c.time_gps_s - 315964800.0 - 2068.0 * 604800.0 - tow).abs() < 0.5
            })
            .map(|c| c.l6prn)
            .unwrap_or(-1)
    };
    assert_eq!(find(7170.0, &ch), 194, "(11) clock 7170 from PRN 194");
    assert_eq!(find(7205.0, &ch), 195, "(11) clock 7205 from PRN 195");
}

fn input_subframe_prn(ch: &mut ChannelState, sb: &[u8], prn: u8) {
    for n in 0..5usize {
        let mut fr = [0u8; 250];
        fr[0] = 0x1A;
        fr[1] = 0xCF;
        fr[2] = 0xFC;
        fr[3] = 0x1D;
        fr[4] = prn;
        fr[5] = if n == 0 { 0xA1 } else { 0xA0 };
        fr[6] = getbitu(sb, 1695 * n, 7) as u8;
        for i in 0..211 {
            fr[7 + i] = getbitu(sb, 1695 * n + 7 + 8 * i, 8) as u8;
        }
        for &b in fr.iter() {
            feed_byte(ch, b, WEEK);
        }
    }
}

fn put_pbias(w: &mut W, hourly: u64, disc: u64) {
    // ST5 global phase bias of the G01 signal
    w.put(12, 4073);
    w.put(4, 5);
    w.put(12, hourly);
    w.put(4, 0);
    w.put(1, 1);
    w.put(4, IOD);
    w.put(15, 100);
    w.put(2, disc);
}

fn put_net_pbias(w: &mut W, hourly: u64, network: u64, disc: u64) {
    // ST6 network phase bias (no code bias) of the G01 signal
    w.put(12, 4073);
    w.put(4, 6);
    w.put(12, hourly);
    w.put(4, 0);
    w.put(1, 0); // last message
    w.put(4, IOD);
    w.put(1, 0); // code bias
    w.put(1, 1); // phase bias
    w.put(1, 1); // network bias
    w.put(5, network);
    w.put(1, 1); // network SV mask: G01
    w.put(15, 200);
    w.put(2, disc);
}

#[test]
fn golden_l6_discontinuity() {
    // (14) ST5 indicator 2 and ST6 network-7 indicator 1 reach the bias bank
    let mut ch = ChannelState::default();
    let mut w = W::new();
    put_mask(&mut w, 7170);
    put_pbias(&mut w, 3570, 2);
    input_subframe(&mut ch, &w.sb, None);
    let mut w = W::new();
    put_mask(&mut w, 7170);
    put_net_pbias(&mut w, 3570, 7, 1);
    input_subframe(&mut ch, &w.sb, None);
    let global = ch
        .bank
        .bias
        .iter()
        .find(|b| b.in_use && b.network == 0 && b.pbias[0][0] > -9999.0);
    let net7 = ch
        .bank
        .bias
        .iter()
        .find(|b| b.in_use && b.network == 7 && b.pbias[0][0] > -9999.0);
    assert!(
        global.is_some_and(|b| b.discnt[0][0] == (2 | 0x04) << 4),
        "(14) ST5 disc indicator 2 packed at global shift with valid bit: {:?}",
        global.map(|b| b.discnt[0][0])
    );
    assert!(
        net7.is_some_and(|b| b.discnt[0][0] == 1 | 0x04),
        "(14) ST6 network-7 disc indicator 1 packed at network shift with valid bit: {:?}",
        net7.map(|b| b.discnt[0][0])
    );
}
const LIVE_SF1_HEAD: [u8; 250] = [
    0x1A, 0xCF, 0xFC, 0x1D, 0xC3, 0xA1, 0x7F, 0x48, 0xBD, 0xA9, 0xA2, 0x88, 0xC0, 0x3A, 0x88, 0x60,
    0x30, 0x02, 0x02, 0x93, 0xDF, 0xDF, 0xFD, 0xFF, 0xDE, 0x40, 0x61, 0x40, 0x09, 0x00, 0x04, 0x80,
    0x04, 0x60, 0x00, 0x00, 0x00, 0x00, 0x82, 0x40, 0x7F, 0x49, 0xA3, 0xA1, 0x0B, 0xFF, 0x07, 0xD6,
    0x2F, 0xFD, 0x1F, 0x98, 0x81, 0x1A, 0x00, 0x1B, 0x03, 0x70, 0x0B, 0xDB, 0xFA, 0x57, 0xCC, 0xBF,
    0xE0, 0x40, 0x63, 0xFF, 0x9C, 0x80, 0xFC, 0x01, 0x30, 0x02, 0x3B, 0xF9, 0x88, 0x02, 0xCF, 0xE9,
    0x24, 0x74, 0x51, 0x1C, 0x7E, 0x5E, 0x02, 0xC0, 0x04, 0x1F, 0x7E, 0x10, 0x00, 0x14, 0x0D, 0x17,
    0x5F, 0x77, 0x82, 0xAC, 0x04, 0xE2, 0xBF, 0x86, 0xC0, 0x50, 0xFC, 0xC3, 0x07, 0xB7, 0x50, 0x20,
    0x7F, 0x99, 0x6B, 0xF5, 0x80, 0x31, 0x3F, 0xDA, 0xBF, 0xEE, 0xD0, 0x0F, 0xC0, 0x21, 0x0F, 0xF7,
    0xD4, 0x01, 0xA0, 0x2B, 0xA8, 0x7E, 0x69, 0x03, 0xA0, 0x09, 0x18, 0x3E, 0x1B, 0x02, 0x23, 0xF8,
    0x62, 0x77, 0xE6, 0x6F, 0xE7, 0x80, 0xDC, 0x4E, 0xFB, 0xC3, 0xFD, 0x90, 0x0B, 0x89, 0x7F, 0x69,
    0xC0, 0x48, 0x01, 0x71, 0x3B, 0xEF, 0xF8, 0x03, 0x40, 0x20, 0x25, 0xFE, 0x56, 0x00, 0x2F, 0xFD,
    0xC4, 0xEF, 0xCD, 0xBF, 0xEC, 0x00, 0xFB, 0x8F, 0xDB, 0xFF, 0xF9, 0x7F, 0x95, 0xC7, 0xEC, 0xE7,
    0xFD, 0xBF, 0xA3, 0xFD, 0x28, 0x8E, 0x8A, 0x20, 0x01, 0xFC, 0xBF, 0xD0, 0x00, 0x05, 0x40, 0x87,
    0xE3, 0x00, 0x0F, 0xB5, 0xFA, 0x80, 0x07, 0xF3, 0x00, 0x9E, 0xB5, 0xCA, 0x73, 0xDD, 0x61, 0x58,
    0x30, 0xBB, 0x7B, 0xBF, 0xAB, 0x4B, 0x8A, 0x29, 0xD2, 0x0B, 0x70, 0xD9, 0x82, 0xE6, 0x8E, 0x08,
    0xC9, 0xE8, 0x40, 0xDE, 0x47, 0xFF, 0xF0, 0xBD, 0x7F, 0x3F,
];

const LIVE_SF1_AFTER_GAP: [u8; 250] = [
    0x1A, 0xCF, 0xFC, 0x1D, 0xC3, 0xA0, 0x03, 0x82, 0x20, 0x1C, 0x74, 0x40, 0x34, 0x44, 0x44, 0x3F,
    0xE1, 0x40, 0x83, 0x00, 0x5F, 0xF3, 0x38, 0x00, 0x44, 0xC8, 0x47, 0x42, 0x2F, 0xFF, 0x6F, 0xDD,
    0x01, 0x90, 0x28, 0x37, 0xB4, 0x1E, 0x07, 0x1E, 0x1E, 0x24, 0x18, 0x40, 0x08, 0xC1, 0xF1, 0xA3,
    0x24, 0x30, 0xDC, 0x8A, 0x01, 0x67, 0xFA, 0x80, 0x0C, 0x0A, 0x3B, 0xFD, 0xC3, 0xC3, 0x80, 0x7E,
    0x2C, 0x00, 0x8F, 0xD6, 0x01, 0x30, 0x2C, 0x47, 0xD0, 0x0D, 0x06, 0x0D, 0x0D, 0x12, 0xE8, 0x50,
    0x0F, 0x00, 0x1B, 0xFE, 0xC7, 0x0D, 0xAD, 0x3D, 0x5D, 0x29, 0x84, 0x06, 0x44, 0x10, 0x11, 0x32,
    0x43, 0x0D, 0x94, 0xD0, 0x48, 0xBF, 0xC4, 0x01, 0x40, 0x01, 0x00, 0x00, 0x00, 0x21, 0x48, 0x01,
    0x10, 0x26, 0x11, 0xE1, 0xBE, 0xAC, 0x54, 0x50, 0x4E, 0xFF, 0xC4, 0x00, 0x41, 0x00, 0xDF, 0x0F,
    0x00, 0x00, 0x4D, 0xFF, 0xEB, 0xFB, 0x40, 0x28, 0x31, 0x1E, 0xEE, 0xEF, 0x13, 0x04, 0x90, 0x18,
    0xBF, 0xDC, 0x00, 0x05, 0x11, 0xCF, 0xF0, 0x12, 0x42, 0x8D, 0x04, 0xFB, 0xF6, 0x3F, 0xDC, 0x21,
    0x2C, 0xEC, 0xE0, 0x15, 0x19, 0x50, 0x3E, 0xBF, 0x4B, 0xFE, 0x4F, 0x3F, 0x4F, 0x0E, 0xF0, 0x3F,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x2C, 0x62, 0xF4, 0x4D, 0xEB, 0xF2,
    0x9B, 0xFD, 0x2A, 0x74, 0x57, 0x83, 0x09, 0xAC, 0x01, 0xA6, 0x46, 0x09, 0x32, 0x8F, 0x25, 0xEF,
    0x00, 0xFA, 0x55, 0xAD, 0xFB, 0xFA, 0xBC, 0x45, 0x6C, 0xC0,
];

fn input_live(ch: &mut ChannelState, fr: &[u8; 250], tag: f64) {
    set_l6tag(ch, tag);
    for &b in fr.iter() {
        feed_byte(ch, b, 2441);
    }
}

#[test]
fn golden_l6_live_frame1_mask() {
    // (9) live capture (mosaic-G5, 2026-10-23): subframe 1 of frame 505140 — the
    // mask (272 bits), ST3 and ST2 fit in frame 1; mask decodes before frame 2,
    // rest discarded after the gap but the mask is kept
    let mut ch = ChannelState::default();
    input_live(&mut ch, &LIVE_SF1_HEAD, 505141.0);
    assert_eq!(ch.l6.tow_last, 505140, "(9) live frame mask tow");
    assert!(
        ch.l6.nbit > 272,
        "(9) mask decoded from frame 1 alone, nbit {}",
        ch.l6.nbit
    );
    input_live(&mut ch, &LIVE_SF1_AFTER_GAP, 505144.0);
    assert_eq!(ch.iod, 2, "(9) live frame mask kept");
    assert_eq!(ch.l6.nbit, -1, "(9) rest discarded after gap");
}

/* ---- scenarios 12/13/15/16: multi-channel week_ref anchoring --------------
fidelity: input_subframe_ch passes the sibling snapshot into the production
byte-feed seam. decode_cssr_mask consumes it at upstream's in-decode anchor
point, when the channel's first ST1 is decoded */
fn input_subframe_ch_week(states: &mut [ChannelState; 2], ch: usize, sb: &[u8], week: i32) {
    let other = 1 - ch;
    let anchor = week_ref_anchor(&states[other]);
    let (a, b) = states.split_at_mut(ch.max(other));
    let target = if ch == 0 { &mut a[0] } else { &mut b[0] };
    input_subframe_week_anchor(target, sb, None, week, anchor);
}

fn input_subframe_ch(states: &mut [ChannelState; 2], ch: usize, sb: &[u8]) {
    input_subframe_ch_week(states, ch, sb, WEEK);
}

fn week_tow(time: f64) -> (i32, f64) {
    let wk = ((time - 315964800.0) / 604800.0).floor() as i32;
    (wk, time - 315964800.0 - wk as f64 * 604800.0)
}

#[test]
fn golden_l6_week_ref_channels_12_13() {
    let mut st: [ChannelState; 2] = [ChannelState::default(), ChannelState::default()];
    /* ch1: last subframe of the week before it goes silent (tow0 597600) */
    let mut w = W::new();
    put_mask(&mut w, 601050);
    put_clock(&mut w, 3455);
    input_subframe_ch(&mut st, 1, &w.sb);
    /* ch0: end of the week, then the week-top subframe */
    let mut w = W::new();
    put_mask(&mut w, 604770);
    put_clock(&mut w, 3575);
    input_subframe_ch(&mut st, 0, &w.sb);
    let mut w = W::new();
    put_mask(&mut w, 30);
    put_clock(&mut w, 35);
    input_subframe_ch(&mut st, 0, &w.sb);
    /* ch1 resumes in week+1 with a clock before any ST1 */
    let mut w = W::new();
    put_clock(&mut w, 2755);
    input_subframe_ch(&mut st, 1, &w.sb);
    /* ch0's next clock */
    let mut w = W::new();
    put_clock(&mut w, 65);
    input_subframe_ch(&mut st, 0, &w.sb);
    let (wk, tow) = week_tow(st[0].l6.time);
    assert!(wk == WEEK + 1 && tow == 65.0, "(12) ch1 resuming with a stale tow0: ch0 clock stays week+1 TOW 65 (got week {} TOW {tow})", wk - WEEK);
    /* ch1's next ST1 */
    let mut w = W::new();
    put_mask(&mut w, 90);
    put_clock(&mut w, 95);
    input_subframe_ch(&mut st, 1, &w.sb);
    let (wk, tow) = week_tow(st[1].l6.time);
    assert!(
        wk == WEEK + 1 && tow == 95.0,
        "(13) ch1 next ST1: clock dated week+1 TOW 95 (got week {} TOW {tow})",
        wk - WEEK
    );
}

#[test]
fn golden_l6_week_ref_context_once_init_late_channel() {
    // upstream initializes both channels once from rover time. A channel first
    // received after rollover must anchor to the sibling rollover delta without
    // reinitializing its base to the newer rover week.
    let mut st: [ChannelState; 2] = [ChannelState::default(), ChannelState::default()];
    set_week_ref(&mut st, WEEK);
    let mut w = W::new();
    put_mask(&mut w, 604770);
    put_clock(&mut w, 3575);
    input_subframe_ch_week(&mut st, 0, &w.sb, WEEK);
    let mut w = W::new();
    put_mask(&mut w, 30);
    put_clock(&mut w, 35);
    input_subframe_ch_week(&mut st, 0, &w.sb, WEEK + 1);
    let mut w = W::new();
    put_mask(&mut w, 90);
    put_clock(&mut w, 95);
    input_subframe_ch_week(&mut st, 1, &w.sb, WEEK + 1);
    let (wk, tow) = week_tow(st[1].l6.time);
    assert!(
        wk == WEEK + 1 && tow == 95.0,
        "late channel anchored to sibling rollover without base reinit (got week {} TOW {tow})",
        wk - WEEK
    );
}

#[test]
fn golden_l6_week_ref_late_channel_15_16() {
    /* (15) ch1 first ST1 after ch0's rollover: borrows week+1 */
    let mut st: [ChannelState; 2] = [ChannelState::default(), ChannelState::default()];
    let mut w = W::new();
    put_mask(&mut w, 604770);
    put_clock(&mut w, 3575);
    input_subframe_ch(&mut st, 0, &w.sb);
    let mut w = W::new();
    put_mask(&mut w, 30);
    put_clock(&mut w, 35);
    input_subframe_ch(&mut st, 0, &w.sb);
    let mut w = W::new();
    put_mask(&mut w, 90);
    put_clock(&mut w, 95);
    input_subframe_ch(&mut st, 1, &w.sb);
    let (wk, tow) = week_tow(st[1].l6.time);
    assert!(wk == WEEK + 1 && tow == 95.0, "(15) ch1 first ST1 after ch0's rollover: clock dated week+1 TOW 95 (got week {} TOW {tow})", wk - WEEK);
    /* (16) ch1 first ST1 at the end of the week: half-week adjustment back */
    let mut st: [ChannelState; 2] = [ChannelState::default(), ChannelState::default()];
    let mut w = W::new();
    put_mask(&mut w, 604770);
    put_clock(&mut w, 3575);
    input_subframe_ch(&mut st, 0, &w.sb);
    let mut w = W::new();
    put_mask(&mut w, 30);
    put_clock(&mut w, 35);
    input_subframe_ch(&mut st, 0, &w.sb);
    let mut w = W::new();
    put_mask(&mut w, 604790);
    put_clock(&mut w, 3595);
    input_subframe_ch(&mut st, 1, &w.sb);
    let (wk, tow) = week_tow(st[1].l6.time);
    assert!(wk == WEEK && tow == 604795.0, "(16) ch1 first ST1 at the end of the week: clock dated week TOW 604795 (got week {} TOW {tow})", wk - WEEK);
}
