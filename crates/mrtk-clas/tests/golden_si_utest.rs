//! golden reproduction of upstream utest_clas_si.c — CSSR ST10 service information
//! block count: the auxiliary frame data is (Data Size + 1) blocks of 40 bits
//! (IS-QZSS-L6 Table 4.1.2-31). A subframe of ST1 (G01), ST10, ST3 for each
//! Data Size 0-3: the ST3 clock must still decode (bit cursor not 40 bits short)
//! and si_data must hold all blocks.
use mrtk_clas::bytestream::{getbitu, setbitu};
use mrtk_clas::dispatch::{feed_byte, ChannelState};

const WEEK: i32 = 2068;
const SFBITS: usize = 1695 * 5;
const IOD: u64 = 3;
const TOW: u64 = 7170;
const COUNTER: u64 = 5;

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

fn block(k: u64) -> u64 {
    ((0xA0 + k) << 32) | (0x11111111u64 * (k + 1))
}

fn put_subframe(w: &mut W, sz: u64) {
    // ST1 mask of G01
    w.put(12, 4073);
    w.put(4, 1);
    w.put(20, TOW);
    w.put(4, 0);
    w.put(1, 1);
    w.put(4, IOD);
    w.put(4, 1);
    w.put(4, 0); // CSSR_SYS_GPS
    w.put(8, 0x80); // G01
    w.put(32, 0);
    w.put(16, 0x8000);
    w.put(1, 0);
    // ST10 service information
    w.put(12, 4073);
    w.put(4, 10);
    w.put(1, 1); // multiple message
    w.put(3, COUNTER);
    w.put(2, sz);
    for k in 0..=sz {
        w.put(8, block(k) >> 32);
        w.put(32, block(k) & 0xFFFF_FFFF);
    }
    // ST3 clock of G01, last message
    w.put(12, 4073);
    w.put(4, 3);
    w.put(12, TOW % 3600);
    w.put(4, 0);
    w.put(1, 0);
    w.put(4, IOD);
    w.put(15, 100);
}

fn input_subframe(ch: &mut ChannelState, sb: &[u8]) {
    for n in 0..5usize {
        let mut fr = [0u8; 250];
        fr[0] = 0x1A;
        fr[1] = 0xCF;
        fr[2] = 0xFC;
        fr[3] = 0x1D;
        fr[4] = 193;
        fr[5] = 0xA0 | if n == 0 { 1 } else { 0 };
        fr[6] = getbitu(sb, 1695 * n, 7) as u8;
        for i in 0..211 {
            fr[7 + i] = getbitu(sb, 1695 * n + 7 + 8 * i, 8) as u8;
        }
        for &b in fr.iter() {
            feed_byte(ch, b, WEEK);
        }
    }
}

#[test]
fn golden_si_utest() {
    for sz in 0..=3u64 {
        let mut ch = ChannelState::default();
        let mut w = W::new();
        put_subframe(&mut w, sz);
        input_subframe(&mut ch, &w.sb);
        assert!(
            ch.dec[0].update_cc,
            "data size {sz}: clock after ST10 decoded"
        );
        assert!(
            (ch.dec[0].dclk[0] - 100.0 * 0.0016).abs() < 1e-12,
            "data size {sz}: dclk {} expected {}",
            ch.dec[0].dclk[0],
            100.0 * 0.0016
        );
        assert_eq!(ch.si_cnt, COUNTER as i32, "data size {sz}: counter");
        assert_eq!(ch.si_sz, sz as i32, "data size {sz}: size field");
        for k in 0..=sz {
            assert_eq!(
                ch.si_data[k as usize],
                block(k),
                "data size {sz}: block {k} stored"
            );
        }
    }
}
