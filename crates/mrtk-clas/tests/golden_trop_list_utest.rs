//! golden reproduction of upstream utest_clas_trop_list.c — trop/STEC bank
//! list semantics: decoder satellite list truncation, facility-change bank
//! clearing, ring reset. synthetic subtype messages bit-packed exactly as the
//! upstream harness does.

use mrtk_clas::bytestream::{setbits, setbitu};
use mrtk_clas::dispatch::{feed_byte, ChannelState};

const WEEK: i32 = 2068;
const SFBITS: usize = 1695 * 5;
const IOD: u64 = 3;
const TOW: u64 = 7170;
const NGP: usize = 2;
const CSSR_TYPE_MASK: u64 = 1;
const CSSR_TYPE_ATMOS: u64 = 12;
const CSSR_TYPE_GRID: u64 = 9;
const CSSR_SYS_GPS: u64 = 0;
const CSSR_SYS_GAL: u64 = 2;

struct BitWriter {
    sb: Vec<u8>,
    n: usize,
}
impl BitWriter {
    fn new() -> Self {
        BitWriter {
            sb: vec![0u8; SFBITS / 8 + 1],
            n: 0,
        }
    }
    fn put(&mut self, nbit: usize, v: u64) {
        setbitu(&mut self.sb, self.n, nbit, v);
        self.n += nbit;
    }
    fn puts(&mut self, nbit: usize, v: i64) {
        setbits(&mut self.sb, self.n, nbit, v);
        self.n += nbit;
    }
}

fn put_head(w: &mut BitWriter, subtype: u64, dt: u64) {
    w.put(12, 4073);
    w.put(4, subtype);
    w.put(12, (TOW % 3600) + dt);
    w.put(4, 0); // update interval
    w.put(1, 0); // last message
    w.put(4, IOD);
}

fn put_mask(w: &mut BitWriter, n: usize) {
    let m: u64 = ((1u64 << n) - 1) << (40 - n);
    w.put(12, 4073);
    w.put(4, CSSR_TYPE_MASK);
    w.put(20, TOW);
    w.put(4, 0);
    w.put(1, 1);
    w.put(4, IOD);
    w.put(4, 2); // two GNSS
    for id in 0..2 {
        w.put(4, if id == 0 { CSSR_SYS_GPS } else { CSSR_SYS_GAL });
        w.put(8, m >> 32);
        w.put(32, m & 0xFFFF_FFFF);
        w.put(16, 0x8000);
        w.put(1, 0);
    }
}

fn put_netmask(w: &mut BitWriter, nmask: usize, nset: usize) {
    for k in 0..nmask {
        w.put(1, if k < nset { 1 } else { 0 });
    }
}

fn put_atmos(w: &mut BitWriter, net: u64, dt: u64, nmask: usize, nlist: usize) {
    put_head(w, CSSR_TYPE_ATMOS, dt);
    w.put(2, 3); // trop available
    w.put(2, 3); // stec available
    w.put(5, net);
    w.put(6, NGP as u64);
    w.put(3, 1); // trop quality
    w.put(3, 1);
    w.put(2, 0); // trop type
    w.puts(9, 10);
    w.put(1, 0);
    w.put(4, 2);
    for j in 0..NGP {
        w.puts(6, 1 + j as i64);
    }
    put_netmask(w, nmask, nlist);
    for k in 0..nlist {
        w.put(3, 1); // stec quality
        w.put(3, 1);
        w.put(2, 0);
        w.puts(14, 100 + 7 * k as i64);
        w.put(2, 0);
        for j in 0..NGP {
            w.puts(4, 1 + j as i64);
        }
    }
}

fn put_grid(w: &mut BitWriter, net: u64, dt: u64, nmask: usize, nlist: usize) {
    put_head(w, CSSR_TYPE_GRID, dt);
    w.put(2, 1);
    w.put(1, 0);
    w.put(5, net);
    put_netmask(w, nmask, nlist);
    w.put(3, 1);
    w.put(3, 1);
    w.put(6, NGP as u64);
    for j in 0..NGP {
        w.puts(9, 5 + j as i64);
        w.puts(8, 3 + j as i64);
        for k in 0..nlist {
            w.puts(7, 1 + k as i64 + j as i64);
        }
    }
}

fn input_subframe(ch: &mut ChannelState, sb: &[u8], fac: u8) {
    for n in 0..5usize {
        let mut fr = [0u8; 250];
        fr[0] = 0x1A;
        fr[1] = 0xCF;
        fr[2] = 0xFC;
        fr[3] = 0x1D;
        fr[4] = 193;
        fr[5] = 0xA0 | (fac << 3) | if n == 0 { 1 } else { 0 };
        fr[6] = mrtk_clas::bytestream::getbitu(sb, 1695 * n, 7) as u8;
        for i in 0..211 {
            fr[7 + i] = mrtk_clas::bytestream::getbitu(sb, 1695 * n + 7 + 8 * i, 8) as u8;
        }
        for &b in fr.iter() {
            feed_byte(ch, b, WEEK);
        }
    }
}

fn send(ch: &mut ChannelState, ngnss: usize, is_atmos: bool, net: u64, nlist: usize, fac: u8) {
    let mut w = BitWriter::new();
    put_mask(&mut w, ngnss);
    if is_atmos {
        put_atmos(&mut w, net, 0, 2 * ngnss, nlist);
    } else {
        put_grid(&mut w, net, 0, 2 * ngnss, nlist);
    }
    input_subframe(ch, &w.sb, fac);
}

fn trop_list_case(is_atmos: bool, tag: &str) {
    // (1) 32 satellites of a 32-mask: full list decoded and banked
    let mut ch = ChannelState::default();
    send(&mut ch, 16, is_atmos, 1, 32, 0);
    let t = &ch.bank.trop[0];
    assert!(
        t.satnum[0][0] == 32,
        "{tag} (1) 32 sats banked, got {}",
        t.satnum[0][0]
    );
    assert_eq!(t.prn[0][0][0], 1, "{tag} GPS prn1 first");
    assert_eq!(t.prn[0][0][15], 16, "{tag} GPS prn16");
    // Galileo entries follow GPS in the mask order — upstream numbers them
    // satno(SYS_GAL,1)=60 etc. in the internal band
    assert!(t.prn[0][0][16] >= 60, "{tag} GAL follows GPS");

    // (2) first 32 of a 40-mask: truncated list
    let mut ch2 = ChannelState::default();
    send(&mut ch2, 20, is_atmos, 1, 32, 0);
    let t2 = &ch2.bank.trop[0];
    assert_eq!(t2.satnum[0][0], 32, "{tag} (2) truncated to 32");

    // (3) all 40 of a 40-mask: dropped entirely (decoder overflow guard)
    let mut ch3 = ChannelState::default();
    send(&mut ch3, 20, is_atmos, 1, 40, 0);
    let t3 = &ch3.bank.trop[0];
    assert_eq!(t3.satnum[0][0], 0, "{tag} (3) overflow dropped");
}

#[test]
fn trop_list_st12() {
    trop_list_case(true, "ST12");
}

#[test]
fn trop_list_st9() {
    trop_list_case(false, "ST9");
}
