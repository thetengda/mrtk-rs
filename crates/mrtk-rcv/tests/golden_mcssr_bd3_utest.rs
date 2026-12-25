#![allow(clippy::eq_op)] // upstream fixture writes satellite-mask indexes as PRN-base arithmetic
//! fidelity: utest_mcssr_bd3.c — BDS generation tables and the BD2/BD3 signal
//! table selection of the MADOCA CSSR decoder on a synthetic 5-frame message

use mrtk_nav::bds::*;
use mrtk_rcv::mcssr::*;

const NFRAME: usize = 5;
const TOW: i32 = 36000;
const IOD: u32 = 5;
const WEEK: i32 = 2440;
const L6_DATA_BITS: usize = 1695;
const L6_HEADER_BITS: usize = 49;

fn setbitu(data: &mut [u8], pos: usize, len: usize, v: u32) {
    for i in 0..len {
        let sh = len - 1 - i;
        let bit = if sh >= 32 { 0 } else { (v >> sh) & 1 };
        let idx = pos + i;
        if bit != 0 {
            data[idx / 8] |= 1 << (7 - idx % 8);
        } else {
            data[idx / 8] &= !(1 << (7 - idx % 8));
        }
    }
}

fn getbitu1(data: &[u8], pos: usize) -> u32 {
    ((data[pos / 8] >> (7 - pos % 8)) & 1) as u32
}

struct Msg {
    buf: Vec<u8>,
    pos: usize,
}

impl Msg {
    fn new() -> Self {
        Msg {
            buf: vec![0u8; NFRAME * L6_DATA_BITS / 8 + 8],
            pos: 0,
        }
    }
    fn put(&mut self, len: usize, v: u32) {
        let pos = self.pos;
        setbitu(&mut self.buf, pos, len, v);
        self.pos += len;
    }
    fn put_head(&mut self, st: u32, ep: u32) {
        self.put(12, 4073);
        self.put(4, st);
        self.put(if st == 1 { 20 } else { 12 }, ep);
        self.put(4, 0);
        self.put(1, 0);
        self.put(4, IOD);
    }
    fn put_svmask(&mut self, i: usize) {
        let m: u64 = 1u64 << (39 - i);
        self.put(8, (m >> 32) as u32);
        self.put(32, m as u32);
    }
}

fn sigbits(idx: &[usize]) -> u32 {
    let mut m = 0u32;
    for &k in idx {
        m |= 1u32 << (15 - k);
    }
    m
}

const G33_IDX: [usize; 2] = [0, 1];
const C09_IDX: [usize; 4] = [0, 3, 6, 9];
const C19_IDX: [usize; 4] = [0, 2, 5, 10];
const C19_CELLMASK: u32 = 0xD; /* 1101: idx 5 has no cell */
const C09_CB: [u32; 4] = [1, 2, 3, 4];
const C19_CB_TX: [u32; 3] = [5, 7, 6];
const C09_PB: [u32; 4] = [11, 12, 13, 14];
const C19_PB_TX: [u32; 3] = [15, 17, 16];

fn build_message() -> Msg {
    let mut m = Msg::new();
    m.put_head(1, TOW as u32);
    m.put(4, 3); /* number of GNSS */
    m.put(4, 0); /* GNSS ID 0: GPS */
    m.put_svmask(33 - 1);
    m.put(16, sigbits(&G33_IDX));
    m.put(1, 0);
    m.put(4, 3); /* GNSS ID 3: BDS */
    m.put_svmask(9 - 1);
    m.put(16, sigbits(&C09_IDX));
    m.put(1, 0);
    m.put(4, 7); /* GNSS ID 7: BDS-3 */
    m.put_svmask(19 - 19);
    m.put(16, sigbits(&C19_IDX));
    m.put(1, 1); /* cell mask available */
    m.put(4, C19_CELLMASK);
    m.put_head(4, 0);
    for _ in 0..2 {
        m.put(11, 21);
    }
    for &v in C09_CB.iter() {
        m.put(11, v);
    }
    for &v in C19_CB_TX.iter() {
        m.put(11, v);
    }
    m.put_head(5, 0);
    for _ in 0..2 {
        m.put(15, 31);
        m.put(2, 0);
    }
    for &v in C09_PB.iter() {
        m.put(15, v);
        m.put(2, 0);
    }
    for &v in C19_PB_TX.iter() {
        m.put(15, v);
        m.put(2, 0);
    }
    /* ST7 URA: upstream decode_mcssr_ura consumes six bits per satellite.
    The values below mirror the live LG290P MADOCA oracle range (R07=0x1A)
    rather than a low-three-bit truncation. */
    m.put_head(7, 0);
    for &v in [0x17u32, 0x1a, 0x1c].iter() {
        m.put(6, v);
    }
    m
}

fn make_frame(msg: &Msg, n: usize) -> Vec<u8> {
    let mut frame = vec![0u8; 250];
    setbitu(&mut frame, 0, 32, mrtk_rcv::l6route::L6_PREAMBLE);
    setbitu(&mut frame, 32, 8, 209);
    setbitu(&mut frame, 40, 8, (2 << 5) | (n == 0) as u32); /* vid 2, sf_ind on first */
    setbitu(&mut frame, 48, 1, 0);
    for i in 0..L6_DATA_BITS {
        let b = getbitu1(&msg.buf, n * L6_DATA_BITS + i);
        setbitu(&mut frame, L6_HEADER_BITS + i, 1, b);
    }
    frame
}

fn nvalid(v: &[u8]) -> usize {
    v.iter().filter(|&&x| x != 0).count()
}

fn check_sat(ssr: &[Ssr], id: &str, codes: &[i32], cb: &[u32], pb: &[u32], n: usize) {
    let sat = satid2no(id);
    assert!(sat > 0, "satid2no {id}");
    let s = &ssr[(sat - 1) as usize];
    assert_eq!(
        nvalid(&s.vcbias),
        n,
        "{id}: {n} valid code biases (got {})",
        nvalid(&s.vcbias)
    );
    assert_eq!(
        nvalid(&s.vpbias),
        n,
        "{id}: {n} valid phase biases (got {})",
        nvalid(&s.vpbias)
    );
    for k in 0..n {
        let c = codes[k] as usize - 1;
        assert!(
            s.vcbias[c] != 0
                && (s.cbias[c] as f64 - cb[k] as f64 * 0.02).abs() < 1e-6
                && s.vpbias[c] != 0
                && (s.pbias[c] as f64 - pb[k] as f64 * 0.001).abs() < 1e-6,
            "{id} code {}: cbias {:.2} pbias {:.3}",
            codes[k],
            s.cbias[c],
            s.pbias[c]
        );
    }
}

fn run_pass(msg: &Msg, bds2list: Option<&str>, c09_codes: &[i32], nc09: usize) {
    set_bds2prn(bds2list);
    let mut mc = Mcssr::default();
    init_mcssr(&mut mc, mrtk_core::time::Gtime::gpst(WEEK, TOW as f64));
    let mut ssr = vec![Ssr::default(); MAXSAT];
    let mut ret = 0;
    for n in 0..NFRAME {
        let frame = make_frame(msg, n);
        ret = decode_qzss_l6emsg(&mut mc, &frame, &mut ssr);
    }
    assert_eq!(
        ret, 10,
        "bds2prn {:?}: 5th frame completes the message",
        bds2list
    );
    /* PRN 33 (GPS slot 33 out of range) must leave no trace: checked implicitly
    by exact bias counts below */
    let c19_cb = [5u32, 6];
    let c19_pb = [15u32, 16];
    let c19_codes = [CODE_L2I, CODE_L1P];
    check_sat(&ssr, "C09", c09_codes, &C09_CB, &C09_PB, nc09);
    check_sat(&ssr, "C19", &c19_codes, &c19_cb, &c19_pb, 2);
    let c09 = &ssr[(satid2no("C09") - 1) as usize];
    let c19 = &ssr[(satid2no("C19") - 1) as usize];
    assert_eq!(c09.ura, 0x1a, "C09 six-bit URA oracle");
    assert_eq!(c19.ura, 0x1c, "C19 six-bit URA oracle");
}

#[test]
fn golden_mcssr_bd3() {
    /* bds generation table semantics */
    assert!(
        set_bds2prn(None) == 0
            && satsys_bd2_cmp(9) == mrtk_nav::bds::SYS_CMP
            && satsys_bd2_cmp(1) == mrtk_nav::bds::SYS_CMP,
        "default: no BDS-2, C01/C09 are BDS-3"
    );
    assert!(
        set_bds2prn(Some("C09,C10")) == 2 && is_bds2prn(9) && is_bds2prn(10) && !is_bds2prn(11),
        "C09,C10: only those BDS-2"
    );
    assert!(
        set_bds2prn(Some("C01-C18")) == 18
            && bds_gen(1) == BDSGEN_2
            && bds_gen(18) == BDSGEN_2
            && bds_gen(19) == BDSGEN_3
            && bds_gen(0) == 0
            && bds_gen(64) == 0,
        "legacy rule"
    );
    assert!(
        set_bds2prn(Some("C19")) == -1 && satsys_bd2_cmp(9) == mrtk_nav::bds::SYS_CMP,
        "C19 rejected, leaves no BDS-2"
    );
    assert!(
        set_bds2prn(Some("G09")) == -1 && set_bds2prn(Some("C10-C05")) == -1,
        "non-BeiDou / reversed rejected"
    );
    assert!(
        set_bds2prn(Some("C09x")) == -1
            && set_bds2prn(Some("C09-C10-C11")) == -1
            && set_bds2prn(Some("C09-C10x")) == -1
            && set_bds2prn(Some("C")) == -1
            && set_bds2prn(Some("C09-")) == -1
            && set_bds2prn(Some("C09-C")) == -1,
        "trailing text / incomplete range rejected"
    );
    assert!(
        set_bds2prn(Some("c09 C10")) == 2 && bds_gen(9) == BDSGEN_2 && bds_gen(10) == BDSGEN_2,
        "space sep, lowercase"
    );
    let longlist = format!("{}{}", "C09,".repeat(255), "C10"); /* 1023 chars */
    assert!(
        set_bds2prn(Some(&longlist)) == 2 && bds_gen(10) == BDSGEN_2,
        "1023-char list in full"
    );
    let overlong = format!("{}{}", "C09,".repeat(255), "C09,C10"); /* 1027 chars */
    assert!(
        set_bds2prn(Some(&overlong)) == -1 && bds_gen(9) == BDSGEN_3 && bds_gen(10) == BDSGEN_3,
        "over-long rejected wholesale"
    );
    assert!(
        set_bds3igso(None) == 3 && is_bds3igso(6) && is_bds3igso(8) && !is_bds3igso(38),
        "IGSO default C06-C08"
    );
    assert!(
        set_bds3igso(Some("C38-C40")) == 3 && is_bds3igso(38) && is_bds3igso(40) && !is_bds3igso(6),
        "IGSO replaced"
    );
    assert!(
        set_bds3igso(Some("X1")) == -1 && is_bds3igso(7) && !is_bds3igso(39),
        "invalid IGSO falls back"
    );

    let msg = build_message();
    assert!(
        msg.pos <= NFRAME * L6_DATA_BITS,
        "message fits in 5 data parts"
    );
    /* C09 as BDS-2: BD2 table codes {L2I, L6I, L7I} for idx {0,3,6} — idx 9
    undefined in BD2 table -> only 3 valid */
    run_pass(&msg, Some("C09"), &[CODE_L2I, CODE_L6I, CODE_L7I], 3);
    /* C09 as BDS-3 (default): BD3 table {L2I, L6I, L7D, L1D} — 4 valid */
    run_pass(&msg, Some(""), &[CODE_L2I, CODE_L6I, CODE_L7D, CODE_L1D], 4);
}
