#![allow(unused_assignments)] // bit-position counters mirror upstream encoder layout
//! fidelity: utest_has_mt1.c — HAS MT1 decode gates: mask structure, duplicate
//! GNSS, orbit/clock gate pairing, TOH/latency plausibility, NA bias clearing,
//! MS-change restart, bias signal selection, mask-departure clearing

use mrtk_core::time::Gtime;
use mrtk_nav::has::*;

const PAGE_OCT: usize = 53;
const HAS_GNSS_GAL: i32 = 2;

fn setbitu(buff: &mut [u8], pos: usize, len: usize, data: u32) {
    for i in 0..len {
        let sh = len - 1 - i;
        let bit = if sh >= 32 { 0 } else { (data >> sh) & 1 }; /* len>32 lanes: high bits zero */
        let idx = pos + i;
        if bit != 0 {
            buff[idx / 8] |= 1 << (7 - idx % 8);
        } else {
            buff[idx / 8] &= !(1 << (7 - idx % 8));
        }
    }
}

fn feed_message(has: &mut Has, msgbits: &[u8], ms: usize, time: Gtime) -> i32 {
    let mut ret = 0;
    for p in 1..=ms {
        let mut page56 = [0u8; 56];
        setbitu(&mut page56, 0, 2, 1);
        setbitu(&mut page56, 2, 2, 0);
        setbitu(&mut page56, 4, 2, 1);
        setbitu(&mut page56, 6, 5, 0);
        setbitu(&mut page56, 11, 5, ms as u32 - 1);
        setbitu(&mut page56, 16, 8, p as u32);
        page56[3..3 + PAGE_OCT].copy_from_slice(&msgbits[(p - 1) * PAGE_OCT..p * PAGE_OCT]);
        ret = has_input_page(has, 1, &page56, time);
    }
    ret
}

fn put_mt1_header(msg: &mut [u8], toh: u32, flags6: u32, mid: u32, iodset: u32) {
    setbitu(msg, 0, 12, toh);
    setbitu(msg, 12, 6, flags6);
    setbitu(msg, 18, 4, 0);
    setbitu(msg, 22, 5, mid);
    setbitu(msg, 27, 5, iodset);
}

fn count_gate_pass(has: &Has) -> usize {
    let mut n = 0;
    for s in has.ssr.iter() {
        if s.t0[0].sec != 0 && s.t0[1].sec != 0 && s.iod[0] == s.iod[1] {
            n += 1;
        }
    }
    n
}

fn gal1() -> i32 {
    satno_of(SYS_GAL, 1)
}

fn time() -> Gtime {
    Gtime::gpst(2300, 3601.0)
}

#[test]
fn golden_has_mt1() {
    /* (A) mask claims more bits than the buffer holds */
    {
        let mut has = Has::default();
        let mut msg = [0u8; PAGE_OCT];
        put_mt1_header(&mut msg, 0, 0x20, 0, 0);
        let mut bp = 32;
        setbitu(&mut msg, bp, 4, 1);
        bp += 4;
        setbitu(&mut msg, bp, 4, 0); /* GPS */
        bp += 4;
        setbitu(&mut msg, bp, 40, 0xFFFFFFFF); /* uint32 truncation as in C */
        bp += 40;
        setbitu(&mut msg, bp, 16, 0xFFFF);
        bp += 16;
        setbitu(&mut msg, bp, 1, 1);
        let ret = feed_message(&mut has, &msg, 1, time());
        assert!(ret != 10, "A: over-long mask rejected");
        assert_eq!(count_gate_pass(&has), 0, "A: no satellite state applied");
    }
    /* (B) duplicate GNSS ID in the mask */
    {
        let mut has = Has::default();
        let mut msg = [0u8; 2 * PAGE_OCT];
        put_mt1_header(&mut msg, 0, 0x20, 0, 0);
        let mut bp = 32;
        setbitu(&mut msg, bp, 4, 2);
        bp += 4;
        for _ in 0..2 {
            setbitu(&mut msg, bp, 4, HAS_GNSS_GAL as u32);
            bp += 4;
            setbitu(&mut msg, bp, 1, 1);
            bp += 40;
            setbitu(&mut msg, bp, 1, 1);
            bp += 16;
            setbitu(&mut msg, bp, 1, 0);
            bp += 1;
            setbitu(&mut msg, bp, 3, 0);
            bp += 3;
        }
        let ret = feed_message(&mut has, &msg, 2, time());
        assert!(ret != 10, "B: duplicate GNSS mask rejected");
        assert_eq!(count_gate_pass(&has), 0, "B: no satellite state applied");
    }
    /* (C) orbit-only then clock: the gate opens when both arrive */
    {
        let mut has = Has::default();
        let g1 = gal1();
        assert!(g1 > 0, "C: GAL PRN1 satno");
        let mut m1 = [0u8; 2 * PAGE_OCT];
        put_mt1_header(&mut m1, 0, 0x30, 0, 5);
        let mut bp = 32;
        setbitu(&mut m1, bp, 4, 1);
        bp += 4;
        setbitu(&mut m1, bp, 4, HAS_GNSS_GAL as u32);
        bp += 4;
        setbitu(&mut m1, bp, 1, 1);
        bp += 40;
        setbitu(&mut m1, bp, 1, 1);
        bp += 16;
        setbitu(&mut m1, bp, 1, 0);
        bp += 1;
        setbitu(&mut m1, bp, 3, 0);
        bp += 3;
        bp += 6;
        setbitu(&mut m1, bp, 4, 0);
        bp += 4;
        setbitu(&mut m1, bp, 10, 42);
        bp += 10;
        setbitu(&mut m1, bp, 13, 100);
        bp += 13;
        setbitu(&mut m1, bp, 12, 50);
        bp += 12;
        setbitu(&mut m1, bp, 12, 25);
        bp += 12;
        let ret = feed_message(&mut has, &m1, 2, time());
        assert_eq!(ret, 10, "C: orbit-only message decoded");
        assert!(
            has.ssr[(g1 - 1) as usize].t0[0].sec != 0,
            "C: orbit t0[0] set"
        );
        assert!(
            has.ssr[(g1 - 1) as usize].t0[1].sec == 0,
            "C: clock t0[1] absent"
        );
        assert_eq!(
            count_gate_pass(&has),
            0,
            "C: gate excludes sat with no clock"
        );
        let mut m2 = [0u8; PAGE_OCT];
        put_mt1_header(&mut m2, 0, 0x08, 0, 5);
        bp = 32;
        setbitu(&mut m2, bp, 4, 0);
        bp += 4;
        setbitu(&mut m2, bp, 2, 0);
        bp += 2;
        setbitu(&mut m2, bp, 13, 80);
        bp += 13;
        let ret = feed_message(&mut has, &m2, 1, time());
        assert_eq!(ret, 10, "C: clock message decoded");
        assert!(
            has.ssr[(g1 - 1) as usize].t0[1].sec != 0,
            "C: clock t0[1] now set"
        );
        assert_eq!(
            has.ssr[(g1 - 1) as usize].iod[0],
            has.ssr[(g1 - 1) as usize].iod[1],
            "C: iod[0]==iod[1]"
        );
        assert_eq!(
            count_gate_pass(&has),
            1,
            "C: gate passes once both blocks arrive"
        );
        assert!(
            has.ssr[(g1 - 1) as usize].t0[2].sec == 0,
            "C: hrclk t0[2] stays 0"
        );
    }
    /* (D) plausibility gates */
    {
        let mut has = Has::default();
        let mut msg = [0u8; PAGE_OCT];
        put_mt1_header(&mut msg, 4000, 0x20, 0, 0);
        let ret = feed_message(&mut has, &msg, 1, time());
        assert!(ret != 10, "D: TOH>=3600 rejected");
        let late = Gtime::gpst(2300, 1200.0);
        msg = [0u8; PAGE_OCT];
        put_mt1_header(&mut msg, 0, 0x20, 0, 0);
        let ret = feed_message(&mut has, &msg, 1, late);
        assert!(ret != 10, "D: implausible latency rejected");
    }
    /* (E) phase-bias NA clears a previously valid bias */
    {
        let mut has = Has::default();
        let g1 = gal1();
        let mut m1 = [0u8; 2 * PAGE_OCT];
        put_mt1_header(&mut m1, 0, 0x21, 0, 5);
        let mut bp = 32;
        setbitu(&mut m1, bp, 4, 1);
        bp += 4;
        setbitu(&mut m1, bp, 4, HAS_GNSS_GAL as u32);
        bp += 4;
        setbitu(&mut m1, bp, 1, 1);
        bp += 40;
        setbitu(&mut m1, bp, 1, 1);
        bp += 16;
        setbitu(&mut m1, bp, 1, 1);
        bp += 1;
        setbitu(&mut m1, bp, 1, 1);
        bp += 1;
        setbitu(&mut m1, bp, 3, 0);
        bp += 3;
        bp += 6;
        setbitu(&mut m1, bp, 4, 0);
        bp += 4;
        setbitu(&mut m1, bp, 11, 50);
        bp += 11;
        setbitu(&mut m1, bp, 2, 1);
        bp += 2;
        let ret = feed_message(&mut has, &m1, 2, time());
        assert_eq!(ret, 10, "E: mask+pbias decoded");
        assert_eq!(
            has.ssr[(g1 - 1) as usize].vpbias[(CODE_L1B - 1) as usize],
            1,
            "E: vpbias set"
        );
        assert!(
            has.ssr[(g1 - 1) as usize].pbias[(CODE_L1B - 1) as usize] != 0.0,
            "E: pbias non-zero"
        );
        let mut m2 = [0u8; PAGE_OCT];
        put_mt1_header(&mut m2, 0, 0x01, 0, 5);
        bp = 32;
        setbitu(&mut m2, bp, 4, 0);
        bp += 4;
        setbitu(&mut m2, bp, 11, (-1024i32) as u32 & 0x7FF);
        bp += 11;
        setbitu(&mut m2, bp, 2, 0);
        bp += 2;
        let ret = feed_message(&mut has, &m2, 1, time());
        assert_eq!(ret, 10, "E: pbias-NA decoded");
        assert_eq!(
            has.ssr[(g1 - 1) as usize].vpbias[(CODE_L1B - 1) as usize],
            0,
            "E: vpbias cleared"
        );
        assert_eq!(
            has.ssr[(g1 - 1) as usize].pbias[(CODE_L1B - 1) as usize],
            0.0,
            "E: pbias cleared to 0"
        );
        assert_eq!(has.ssr[(g1 - 1) as usize].update, 1, "E: update flag set");
    }
    /* (F) code-bias NA clearing */
    {
        let mut has = Has::default();
        let g1 = gal1();
        let mut m1 = [0u8; 2 * PAGE_OCT];
        put_mt1_header(&mut m1, 0, 0x22, 0, 5);
        let mut bp = 32;
        setbitu(&mut m1, bp, 4, 1);
        bp += 4;
        setbitu(&mut m1, bp, 4, HAS_GNSS_GAL as u32);
        bp += 4;
        setbitu(&mut m1, bp, 1, 1);
        bp += 40;
        setbitu(&mut m1, bp, 1, 1);
        bp += 16;
        setbitu(&mut m1, bp, 1, 1);
        bp += 1;
        setbitu(&mut m1, bp, 1, 1);
        bp += 1;
        setbitu(&mut m1, bp, 3, 0);
        bp += 3;
        bp += 6;
        setbitu(&mut m1, bp, 4, 0);
        bp += 4;
        setbitu(&mut m1, bp, 11, 40);
        bp += 11;
        let ret = feed_message(&mut has, &m1, 2, time());
        assert_eq!(ret, 10, "F: mask+cbias decoded");
        assert_eq!(
            has.ssr[(g1 - 1) as usize].vcbias[(CODE_L1B - 1) as usize],
            1,
            "F: vcbias set"
        );
        assert!(
            has.ssr[(g1 - 1) as usize].cbias[(CODE_L1B - 1) as usize] != 0.0,
            "F: cbias non-zero"
        );
        let mut m2 = [0u8; PAGE_OCT];
        put_mt1_header(&mut m2, 0, 0x02, 0, 5);
        bp = 32;
        setbitu(&mut m2, bp, 4, 0);
        bp += 4;
        setbitu(&mut m2, bp, 11, (-1024i32) as u32 & 0x7FF);
        bp += 11;
        let ret = feed_message(&mut has, &m2, 1, time());
        assert_eq!(ret, 10, "F: cbias-NA decoded");
        assert_eq!(
            has.ssr[(g1 - 1) as usize].vcbias[(CODE_L1B - 1) as usize],
            0,
            "F: vcbias cleared"
        );
        assert_eq!(
            has.ssr[(g1 - 1) as usize].cbias[(CODE_L1B - 1) as usize],
            0.0,
            "F: cbias cleared to 0"
        );
        assert_eq!(has.ssr[(g1 - 1) as usize].update, 1, "F: update flag set");
    }
    /* (G) MS-change restart */
    {
        let mut has = Has::default();
        let g1 = gal1();
        let mut big = [0u8; 2 * PAGE_OCT];
        put_mt1_header(&mut big, 0, 0x30, 0, 5);
        let mut bp = 32;
        setbitu(&mut big, bp, 4, 1);
        bp += 4;
        setbitu(&mut big, bp, 4, HAS_GNSS_GAL as u32);
        bp += 4;
        setbitu(&mut big, bp, 1, 1);
        bp += 40;
        setbitu(&mut big, bp, 1, 1);
        bp += 16;
        setbitu(&mut big, bp, 1, 0);
        bp += 1;
        setbitu(&mut big, bp, 3, 0);
        bp += 3;
        bp += 6;
        setbitu(&mut big, bp, 4, 0);
        bp += 4;
        setbitu(&mut big, bp, 10, 42);
        bp += 10;
        setbitu(&mut big, bp, 13, 100);
        bp += 13;
        setbitu(&mut big, bp, 12, 50);
        bp += 12;
        setbitu(&mut big, bp, 12, 25);
        bp += 12;
        let mut page56 = [0u8; 56];
        setbitu(&mut page56, 0, 2, 1);
        setbitu(&mut page56, 4, 2, 1);
        setbitu(&mut page56, 6, 5, 0);
        setbitu(&mut page56, 11, 5, 1);
        setbitu(&mut page56, 16, 8, 1);
        page56[3..3 + PAGE_OCT].copy_from_slice(&big[..PAGE_OCT]);
        let ret = has_input_page(&mut has, 1, &page56, time());
        assert!(ret != 10, "G: first page of MS=2 does not complete");
        page56 = [0u8; 56];
        setbitu(&mut page56, 0, 2, 1);
        setbitu(&mut page56, 4, 2, 1);
        setbitu(&mut page56, 6, 5, 0);
        setbitu(&mut page56, 11, 5, 0);
        setbitu(&mut page56, 16, 8, 1);
        page56[3..3 + PAGE_OCT].copy_from_slice(&big[PAGE_OCT..2 * PAGE_OCT]);
        let ret = has_input_page(&mut has, 1, &page56, time());
        assert!(ret != 10, "G: MS-change restarts collection");
        assert_eq!(count_gate_pass(&has), 0, "G: no state from mixed pages");
        let ret = feed_message(&mut has, &big, 2, time());
        assert_eq!(ret, 10, "G: clean MS=2 completes after restart");
        assert!(
            has.ssr[(g1 - 1) as usize].t0[0].sec != 0,
            "G: orbit state applied"
        );
    }
    /* (H) bias signal selection */
    {
        let mut ssr = Ssr::default();
        ssr.vcbias[(CODE_L1C - 1) as usize] = 1;
        ssr.vcbias[(CODE_L5Q - 1) as usize] = 1;
        assert_eq!(
            has_sel_bias(&ssr, SYS_GAL, CODE_L1C, false),
            CODE_L1C,
            "H: C1C exact"
        );
        assert_eq!(
            has_sel_bias(&ssr, SYS_GAL, CODE_L5Q, false),
            CODE_L5Q,
            "H: C5Q exact"
        );
        assert_eq!(
            has_sel_bias(&ssr, SYS_GAL, CODE_L1X, false),
            CODE_L1C,
            "H: C1X -> C1C"
        );
        assert_eq!(
            has_sel_bias(&ssr, SYS_GAL, CODE_L5I, false),
            CODE_L5Q,
            "H: C5I -> C5Q"
        );
        assert_eq!(
            has_sel_bias(&ssr, SYS_GAL, CODE_L7Q, false),
            CODE_L7X,
            "H: C7Q absent -> C7X"
        );
        assert_eq!(
            has_sel_bias(&ssr, SYS_GAL, CODE_L1C, true),
            CODE_L1X,
            "H: phase none -> C1X absent"
        );
        ssr = Ssr::default();
        ssr.vcbias[(CODE_L1X - 1) as usize] = 1;
        ssr.vpbias[(CODE_L1C - 1) as usize] = 1;
        assert_eq!(
            has_sel_bias(&ssr, SYS_GAL, CODE_L1C, false),
            CODE_L1X,
            "H: C1C -> C1X"
        );
        assert_eq!(
            has_sel_bias(&ssr, SYS_GAL, CODE_L1C, true),
            CODE_L1C,
            "H: phase L1C -> L1C"
        );
        ssr = Ssr::default();
        ssr.vcbias[(CODE_L1C - 1) as usize] = 1;
        ssr.vcbias[(CODE_L2W - 1) as usize] = 1;
        ssr.vcbias[(CODE_L2L - 1) as usize] = 1;
        assert_eq!(
            has_sel_bias(&ssr, SYS_GPS, CODE_L2L, false),
            CODE_L2L,
            "H: C2L exact"
        );
        assert_eq!(
            has_sel_bias(&ssr, SYS_GPS, CODE_L2W, false),
            CODE_L2W,
            "H: C2W exact"
        );
        assert_eq!(
            has_sel_bias(&ssr, SYS_GPS, CODE_L2S, false),
            CODE_L2L,
            "H: C2S -> C2L"
        );
        assert_eq!(
            has_sel_bias(&ssr, SYS_GPS, CODE_L1L, false),
            CODE_L1X,
            "H: L1C(P) -> C1X absent"
        );
        ssr = Ssr::default();
        ssr.vcbias[(CODE_L2W - 1) as usize] = 1;
        assert_eq!(
            has_sel_bias(&ssr, SYS_GPS, CODE_L2L, false),
            CODE_L2X,
            "H: C2L -> C2X absent"
        );
        assert_eq!(
            has_sel_bias(&ssr, SYS_GAL, CODE_NONE, false),
            CODE_NONE,
            "H: NONE -> NONE"
        );
        assert_eq!(
            has_sel_bias(&ssr, 4, CODE_L1C, false),
            CODE_NONE,
            "H: GLO -> NONE"
        );
    }
    /* (I) a signal leaving the mask keeps no bias; discnt kept */
    {
        let mut has = Has::default();
        let g1 = gal1();
        for k in 0..2 {
            let mut m = [0u8; 2 * PAGE_OCT];
            let mut bp = 32;
            let sig = if k == 0 { 1 } else { 2 };
            put_mt1_header(&mut m, 0, 0x23, 0, 5);
            setbitu(&mut m, bp, 4, 1);
            bp += 4;
            setbitu(&mut m, bp, 4, HAS_GNSS_GAL as u32);
            bp += 4;
            setbitu(&mut m, bp, 1, 1);
            bp += 40;
            setbitu(&mut m, bp + sig, 1, 1);
            bp += 16;
            setbitu(&mut m, bp, 1, 0);
            bp += 1;
            setbitu(&mut m, bp, 3, 0);
            bp += 3;
            bp += 6;
            setbitu(&mut m, bp, 4, 0);
            bp += 4;
            setbitu(&mut m, bp, 11, 40 + k as u32);
            bp += 11;
            setbitu(&mut m, bp, 4, 0);
            bp += 4;
            setbitu(&mut m, bp, 11, 30 + k as u32);
            bp += 11;
            setbitu(&mut m, bp, 2, 1);
            bp += 2;
            assert_eq!(
                feed_message(&mut has, &m, 2, time()),
                10,
                "I: mask decoded k={k}"
            );
        }
        let s = &has.ssr[(g1 - 1) as usize];
        assert!(
            s.vcbias[(CODE_L1C - 1) as usize] == 0 && s.cbias[(CODE_L1C - 1) as usize] == 0.0,
            "I: C1C code cleared"
        );
        assert!(
            s.vpbias[(CODE_L1C - 1) as usize] == 0 && s.pbias[(CODE_L1C - 1) as usize] == 0.0,
            "I: L1C phase cleared"
        );
        assert!(
            s.vcbias[(CODE_L1X - 1) as usize] == 1 && s.vpbias[(CODE_L1X - 1) as usize] == 1,
            "I: C1X valid"
        );
        assert_eq!(
            has_sel_bias(s, SYS_GAL, CODE_L1C, false),
            CODE_L1X,
            "I: obs C1C -> fresh C1X code bias"
        );
        assert_eq!(
            has_sel_bias(s, SYS_GAL, CODE_L1C, true),
            CODE_L1X,
            "I: obs L1C -> fresh L1X phase bias"
        );
        assert_eq!(
            s.discnt[(CODE_L1C - 1) as usize],
            1,
            "I: discnt of removed signal kept"
        );
    }
    /* (J) has_input_msg direct path */
    {
        let mut hp = Has::default();
        let mut hm = Has::default();
        let mut m1 = [0u8; 2 * PAGE_OCT];
        put_mt1_header(&mut m1, 0, 0x30, 0, 5);
        let mut bp = 32;
        setbitu(&mut m1, bp, 4, 1);
        bp += 4;
        setbitu(&mut m1, bp, 4, HAS_GNSS_GAL as u32);
        bp += 4;
        setbitu(&mut m1, bp, 1, 1);
        bp += 40;
        setbitu(&mut m1, bp, 1, 1);
        bp += 16 + 1 + 3 + 6;
        bp += 4;
        setbitu(&mut m1, bp, 10, 42);
        bp += 10;
        setbitu(&mut m1, bp, 13, 100);
        bp += 13;
        setbitu(&mut m1, bp, 12, 50);
        bp += 12;
        setbitu(&mut m1, bp, 12, 25);
        let mut m2 = [0u8; PAGE_OCT];
        put_mt1_header(&mut m2, 0, 0x08, 0, 5);
        setbitu(&mut m2, 32 + 4 + 2, 13, 80);
        assert!(
            feed_message(&mut hp, &m1, 2, time()) == 10
                && feed_message(&mut hp, &m2, 1, time()) == 10,
            "J: page path"
        );
        assert_eq!(
            has_input_msg(&mut hm, 1, &m1, time()),
            10,
            "J: input_msg mask+orbit"
        );
    }
}
