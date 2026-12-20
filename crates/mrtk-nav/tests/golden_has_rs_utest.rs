//! fidelity: utest_has_rs.c — RS(255,32) erasure decoder: generator poly spot
//! values (ICD Table 42), synthetic round-trips, Annex C vector, input rejects

include!("annexc_tables.rs");

use mrtk_nav::has_rs::{has_rs_decode, PAGE_OCT, RS_K, RS_N, RS_NPAR};

/* test-side reference encoder — independent reimplementation as upstream */
mod reference {
    use super::{PAGE_OCT, RS_K, RS_N, RS_NPAR};

    pub struct Gf {
        pub exp: [u8; 2 * RS_N],
        pub log: [u8; 256],
    }
    pub fn build_gf() -> Gf {
        let mut gf = Gf {
            exp: [0; 2 * RS_N],
            log: [0; 256],
        };
        let mut x: i32 = 1;
        for i in 0..RS_N {
            gf.exp[i] = x as u8;
            gf.log[x as usize] = i as u8;
            x <<= 1;
            if x & 0x100 != 0 {
                x ^= 0x11D;
            }
        }
        for i in RS_N..2 * RS_N {
            gf.exp[i] = gf.exp[i - RS_N];
        }
        gf
    }
    pub fn mul(gf: &Gf, a: u8, b: u8) -> u8 {
        if a == 0 || b == 0 {
            return 0;
        }
        gf.exp[gf.log[a as usize] as usize + gf.log[b as usize] as usize]
    }
    pub fn build_genpoly(gf: &Gf) -> [u8; RS_NPAR + 1] {
        let mut g = [0u8; RS_NPAR + 1];
        g[0] = 1;
        let mut deg = 0usize;
        for i in 1..=RS_NPAR {
            let root = gf.exp[i];
            for j in (1..=deg + 1).rev() {
                g[j] = mul(gf, g[j], root) ^ g[j - 1];
            }
            g[0] = mul(gf, g[0], root);
            deg += 1;
        }
        g
    }
    pub fn encode_message(gf: &Gf, msg: &[[u8; PAGE_OCT]], k: usize) -> [[u8; PAGE_OCT]; RS_N] {
        let g = build_genpoly(gf);
        let mut enc = [[0u8; PAGE_OCT]; RS_N];
        for oct in 0..PAGE_OCT {
            let mut c = [0u8; RS_K];
            for i in 0..k {
                c[(RS_K - 1) - i] = msg[i][oct];
            }
            let mut rem = [0u8; RS_N];
            for j in 0..RS_K {
                rem[j + RS_NPAR] = c[j];
            }
            for d in (RS_NPAR..RS_N).rev() {
                let lead = rem[d];
                if lead == 0 {
                    continue;
                }
                for j in 0..=RS_NPAR {
                    rem[d - RS_NPAR + j] ^= mul(gf, lead, g[j]);
                }
            }
            for r in 0..RS_N {
                let sym = if r >= RS_NPAR { c[r - RS_NPAR] } else { rem[r] };
                enc[RS_N - 1 - r][oct] = sym;
            }
        }
        enc
    }
}

use reference::*;

#[test]
fn golden_has_rs() {
    let gf = build_gf();
    /* (a) generator poly coefficients vs ICD Table 42 */
    {
        let g = build_genpoly(&gf);
        let tbl: [(usize, u8); 26] = [
            (0, 88),
            (1, 216),
            (2, 195),
            (3, 23),
            (4, 111),
            (5, 82),
            (6, 79),
            (7, 81),
            (8, 62),
            (9, 120),
            (10, 249),
            (11, 250),
            (12, 11),
            (21, 223),
            (31, 34),
            (32, 118),
            (63, 68),
            (95, 115),
            (96, 255),
            (127, 45),
            (128, 39),
            (159, 201),
            (160, 224),
            (191, 99),
            (192, 241),
            (223, 1),
        ];
        for &(j, v) in tbl.iter() {
            assert_eq!(g[j], v, "(a) g[{j}] mismatch");
        }
        assert_eq!(g[RS_NPAR], 1, "(a) monic");
    }
    /* (b) synthetic round-trips */
    fn run_roundtrip(gf: &Gf, k: usize, pids: &[u8], label: &str, seed: u32) {
        let mut s = seed;
        let mut msg = vec![[0u8; PAGE_OCT]; RS_K];
        for i in 0..k {
            for j in 0..PAGE_OCT {
                /* upstream prng reads bits 16..24 of an unadvanced state — the
                state never advances in the upstream listing (fidelity: the
                effective stream is constant per seed). Reproduce exactly. */
                msg[i][j] = ((s >> 16) & 0xFF) as u8;
            }
        }
        let enc = encode_message(gf, &msg, k);
        let mut pages = vec![[0u8; PAGE_OCT]; RS_K];
        for i in 0..k {
            pages[i] = enc[pids[i] as usize - 1];
        }
        let mut out = Vec::new();
        let rc = has_rs_decode(&pages, pids, &mut out);
        assert_eq!(rc, 0, "{label} decode rc");
        for i in 0..k {
            assert_eq!(
                &out[i * PAGE_OCT..(i + 1) * PAGE_OCT],
                &msg[i][..],
                "{label} page {i}"
            );
        }
    }
    run_roundtrip(&gf, 1, &[1], "(b) k=1 systematic", 0xABCD0001);
    run_roundtrip(&gf, 1, &[99], "(b) k=1 parity-only", 0xABCD0002);
    run_roundtrip(
        &gf,
        10,
        &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
        "(b) k=10 systematic",
        0x1010A0,
    );
    run_roundtrip(
        &gf,
        10,
        &[200, 201, 202, 210, 220, 230, 240, 250, 253, 255],
        "(b) k=10 parity-only",
        0x1010B0,
    );
    run_roundtrip(
        &gf,
        10,
        &[1, 5, 40, 70, 100, 130, 160, 190, 230, 255],
        "(b) k=10 mixed",
        0x1010C0,
    );
    let sys32: Vec<u8> = (1..=32u8).collect();
    run_roundtrip(&gf, 32, &sys32, "(b) k=32 systematic", 0x320001);
    let par32: Vec<u8> = (0..32u8).map(|i| (RS_N - RS_K + 1) as u8 + i).collect();
    run_roundtrip(&gf, 32, &par32, "(b) k=32 parity-only", 0x320002);
    let mix32: Vec<u8> = (0..32u8)
        .map(|i| 7u8.wrapping_mul(i).wrapping_add(1))
        .collect();
    run_roundtrip(&gf, 32, &mix32, "(b) k=32 strided-mix", 0x320003);
    /* (c) Annex C vector */
    {
        for (i, p) in ANNEXC_PAGES.iter().enumerate() {
            assert_eq!(p[0], ANNEXC_WPRIME1[i], "(c) wprime1 sanity page {i}");
        }
        let mut out = Vec::new();
        let rc = has_rs_decode(&ANNEXC_PAGES.to_vec(), &ANNEXC_PIDS.to_vec(), &mut out);
        assert_eq!(rc, 0, "(c) annex decode rc");
        for i in 0..15 {
            assert_eq!(out[i * PAGE_OCT], ANNEXC_MPRIME1[i], "(c) mprime1 page {i}");
        }
        let page1_head: [u8; 10] = [0, 12, 192, 11, 32, 255, 223, 255, 255, 0];
        for j in 0..10 {
            assert_eq!(out[j], page1_head[j], "(c) decoded page1 head octet {j}");
        }
        /* re-encode decoded message reproduces all 15 pages */
        let mut msg = vec![[0u8; PAGE_OCT]; RS_K];
        for i in 0..15 {
            msg[i].copy_from_slice(&out[i * PAGE_OCT..(i + 1) * PAGE_OCT]);
        }
        let enc = encode_message(&gf, &msg, 15);
        for i in 0..15 {
            assert_eq!(
                enc[ANNEXC_PIDS[i] as usize - 1],
                ANNEXC_PAGES[i],
                "(c) re-encoded page pid {}",
                ANNEXC_PIDS[i]
            );
        }
    }
    /* (d) invalid inputs */
    {
        let pages = vec![[0u8; PAGE_OCT]; RS_K];
        let mut out = Vec::new();
        assert_eq!(
            has_rs_decode(&pages, &[5, 5], &mut out),
            -1,
            "(d) duplicate PID"
        );
        assert_eq!(has_rs_decode(&pages, &[0, 7], &mut out), -1, "(d) PID 0");
        assert_eq!(has_rs_decode(&pages, &[], &mut out), -1, "(d) k=0");
    }
}
