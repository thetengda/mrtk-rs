//! golden: utest_clas_mask.c — ST1 mask bounds (#276) and wide-network-mask
//! scenarios, fed as crafted L6 frames through the real byte-stream chain.

use mrtk_clas::dispatch::{feed_byte, ChannelState};

const WEEK: i32 = 2068;
const TOW: u64 = 7170;
const IOD: u64 = 3;
const SFBITS: usize = 1695 * 5;

struct BitWriter {
    buf: Vec<u8>,
    pos: usize,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            buf: vec![0u8; SFBITS.div_ceil(8) + 1],
            pos: 0,
        }
    }
    fn put(&mut self, nbit: usize, v: u64) {
        for k in 0..nbit {
            let bit = ((v >> (nbit - 1 - k)) & 1) as u8;
            let p = self.pos + k;
            self.buf[p / 8] |= bit << (7 - (p % 8));
        }
        self.pos += nbit;
    }
}

fn put_mask(w: &mut BitWriter, blocks: &[(u64, u32, u32)]) {
    w.put(12, 4073);
    w.put(4, 1);
    w.put(20, TOW);
    w.put(4, 0);
    w.put(1, 1);
    w.put(4, IOD);
    w.put(4, blocks.len() as u64);
    for &(id, hi, lo) in blocks {
        w.put(4, id);
        w.put(8, hi as u64);
        w.put(32, lo as u64);
        w.put(16, 0x8000); // sigmask: only the first signal bit
        w.put(1, 0); // cmi 0 — implicit full cellmask
    }
}

fn put_clock(w: &mut BitWriter, nsat: usize) {
    w.put(12, 4073);
    w.put(4, 3);
    w.put(12, TOW % 3600);
    w.put(4, 0);
    w.put(1, 0);
    w.put(4, IOD);
    for _ in 0..nsat {
        w.put(15, 100);
    }
}

/// feed the subframe bit buffer as 5 crafted L6 frames through feed_byte
fn input_subframe(ch: &mut ChannelState, w: &BitWriter) {
    for n in 0..5usize {
        let mut fr = [0u8; 250];
        fr[0] = 0x1A;
        fr[1] = 0xCF;
        fr[2] = 0xFC;
        fr[3] = 0x1D;
        fr[4] = 193; // QZS03
        fr[5] = if n == 0 { 0xA1 } else { 0xA0 };
        // 7 alert bits then 211 bytes of payload, matching input_cssr assembly
        let base = 1695 * n;
        let mut byte_pos = base + 7;
        let mut b6 = 0u8;
        for k in 0..7 {
            let p = base + k;
            b6 |= ((w.buf[p / 8] >> (7 - (p % 8))) & 1) << (6 - k);
        }
        fr[6] = b6;
        for i in 0..211 {
            let mut v = 0u8;
            for k in 0..8 {
                let p = byte_pos + k;
                v |= ((w.buf[p / 8] >> (7 - (p % 8))) & 1) << (7 - k);
            }
            fr[7 + i] = v;
            byte_pos += 8;
        }
        for &b in fr.iter() {
            feed_byte(ch, b, WEEK);
        }
    }
}

fn new_channel() -> ChannelState {
    ChannelState::default()
}

#[test]
fn scenario1_68_satellites_dropped() {
    // GPS 32 + GAL 32 full masks + overflow — over CSSR_MAX_SV (64)
    let mut w = BitWriter::new();
    put_mask(&mut w, &[(0, 0xFF, 0xFFFFFFFF), (2, 0xFF, 0xFFFFFFFF)]);
    put_clock(&mut w, 68);
    let mut ch = new_channel();
    input_subframe(&mut ch, &w);
    assert_eq!(ch.nmsg[3], 0, "clock after dropped mask not decoded");
}

#[test]
fn scenario3_unknown_gnss_id_dropped() {
    let mut w = BitWriter::new();
    put_mask(&mut w, &[(6, 0x80, 0)]);
    put_clock(&mut w, 2);
    let mut ch = new_channel();
    input_subframe(&mut ch, &w);
    assert_eq!(ch.nmsg[3], 0, "unknown gnss id 6 — mask dropped");
}

#[test]
fn scenario4_gnss_twice_dropped() {
    let mut w = BitWriter::new();
    put_mask(&mut w, &[(0, 0x80, 0), (0, 0x40, 0)]);
    put_clock(&mut w, 2);
    let mut ch = new_channel();
    input_subframe(&mut ch, &w);
    assert_eq!(ch.nmsg[3], 0, "same gnss twice — mask dropped");
}

#[test]
fn scenario5_64_satellites_accepted() {
    // GPS first-32 + GAL first-32 = exactly 64 — accepted
    let mut w = BitWriter::new();
    put_mask(&mut w, &[(0, 0xFF, 0xFFFFFF00), (2, 0xFF, 0xFFFFFF00)]);
    put_clock(&mut w, 64);
    let mut ch = new_channel();
    input_subframe(&mut ch, &w);
    assert_eq!(ch.nmsg[1], 1, "mask decoded");
    assert_eq!(ch.nmsg[3], 1, "clock decoded");
}

#[test]
fn scenario6_recovery_after_drop() {
    let mut ch = new_channel();
    // first: dropped mask (68 sats overflow)
    let mut w = BitWriter::new();
    put_mask(&mut w, &[(0, 0xFF, 0xFFFFFFFF), (2, 0xFF, 0xFFFFFFFF)]);
    put_clock(&mut w, 68);
    input_subframe(&mut ch, &w);
    assert_eq!(ch.nmsg[3], 0);
    // then a valid one — chain recovers
    let mut w2 = BitWriter::new();
    put_mask(&mut w2, &[(0, 0x80, 0)]);
    put_clock(&mut w2, 1);
    input_subframe(&mut ch, &w2);
    assert_eq!(
        ch.nmsg[3], 1,
        "valid mask after dropped one — clock decoded"
    );
}
