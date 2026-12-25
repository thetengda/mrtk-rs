//! fidelity: utest_msm_half_lli.c — half-cycle LLI through MSM4-7 round trips

use mrtk_core::time::Gtime;
use mrtk_rtcm::msm::{code2freq, CODE_L1C, CODE_L2W, NEXOBS, NFREQ, SYS_GPS};
use mrtk_rtcm::rtcm::{gen_rtcm3, init_rtcm, input_rtcm3, Rtcm};

const NEPOCH: usize = 9;
const L1_SEQ: [[u8; 2]; NEPOCH] = [
    [2, 3],
    [0, 0],
    [2, 2],
    [2, 2],
    [3, 3],
    [2, 2],
    [0, 0],
    [1, 1],
    [0, 0],
];
const L2_SEQ: [[u8; 2]; NEPOCH] = [
    [0, 1],
    [2, 2],
    [0, 0],
    [3, 3],
    [0, 0],
    [0, 0],
    [1, 1],
    [2, 2],
    [2, 2],
];

fn run(type_: i32) {
    let mut enc = Rtcm::default();
    let mut dec = Rtcm::default();
    assert!(init_rtcm(&mut enc) && init_rtcm(&mut dec), "init");
    let t0 = Gtime::from_epoch(&[2025.0, 6.0, 3.0, 12.0, 0.0, 0.0]).unwrap();
    let sat = 5; // satno(SYS_GPS, 5)
    let codes = [CODE_L1C, CODE_L2W];
    enc.staid = 1;
    dec.time = t0;

    for n in 0..NEPOCH {
        let t = t0.timeadd(n as f64);
        enc.time = t;
        enc.obs.n = 1;
        {
            let d = &mut enc.obs.data[0];
            d.time = t;
            d.sat = sat;
            for k in 0..2 {
                let freq = code2freq(SYS_GPS, codes[k], 0);
                d.code[k] = codes[k];
                d.p[k] = 22000000.0 + 3.0 * k as f64;
                d.l[k] = d.p[k] * freq / mrtk_rtcm::msm::CLIGHT - 2.0;
                d.snr[k] = (42.0 / mrtk_rtcm::msm::SNR_UNIT + 0.5) as u16;
                d.lli[k] = [L1_SEQ, L2_SEQ][k][n][0];
            }
        }
        assert_eq!(
            gen_rtcm3(&mut enc, type_),
            1,
            "type {type_} epoch {n} gen_rtcm3"
        );
        let mut ret = 0;
        for i in 0..enc.nbyte {
            ret = input_rtcm3(&mut dec, enc.buff[i]);
        }
        assert_eq!(ret, 1, "type {type_} epoch {n} decode ret");
        assert_eq!(dec.obs.n, 1, "type {type_} epoch {n} obs n");
        assert_eq!(dec.obs.data[0].sat, sat);
        for k in 0..2 {
            let mut slot = NFREQ + NEXOBS;
            for s in 0..NFREQ + NEXOBS {
                if dec.obs.data[0].code[s] == codes[k] {
                    slot = s;
                    break;
                }
            }
            assert!(
                slot < NFREQ + NEXOBS,
                "type {type_} epoch {n} signal {k} missing"
            );
            let expect = [L1_SEQ, L2_SEQ][k][n][1];
            assert_eq!(
                dec.obs.data[0].lli[slot], expect,
                "type {type_} epoch {n} signal {k} LLI out={} expected={expect}",
                dec.obs.data[0].lli[slot]
            );
        }
    }
}

#[test]
fn golden_msm_half_lli() {
    for type_ in 1074..=1077 {
        run(type_);
    }
}

/// fidelity: utest_msm_unselected_band.c — the decoder places cells by the
/// signal plan of its own nav (#600); unselected bands are dropped
mod unselected_band {
    use mrtk_core::time::Gtime;
    use mrtk_rtcm::msm::{
        apply_pppsig, code2freq, code2freq_idx_plan, sigplan_default, CODE_L1C, CODE_L2W, CODE_L5Q,
        SYS_GPS,
    };
    use mrtk_rtcm::rtcm::{gen_rtcm3, init_rtcm, input_rtcm3, Rtcm};

    const TOL_P: f64 = 2E-3;
    const CODES: [u8; 3] = [CODE_L1C, CODE_L2W, CODE_L5Q];
    const P: [f64; 3] = [22000000.000, 22000004.250, 22000006.500];

    fn decode_check(enc: &Rtcm, pppsig: &[i32; 5], want: &[i32; 3], label: &str) {
        let mut dec = Rtcm::default();
        assert!(init_rtcm(&mut dec));
        apply_pppsig(&mut dec.sigplan, pppsig);
        for i in 0..3 {
            assert_eq!(
                code2freq_idx_plan(SYS_GPS, CODES[i], &dec.sigplan),
                want[i],
                "{label}: selection {i}"
            );
        }
        dec.time = enc.time;
        let mut ret = 0;
        for i in 0..enc.nbyte {
            ret = input_rtcm3(&mut dec, enc.buff[i]);
        }
        assert_eq!(ret, 1, "{label}: obs message complete");
        let d = &dec.obs.data[0];
        assert_eq!(d.sat, enc.obs.data[0].sat, "{label}: G05 present");
        for i in 0..3 {
            let slot = (0..3)
                .find(|&k| d.code[k] == CODES[i])
                .map(|k| k as i32)
                .unwrap_or(-1);
            if want[i] < 0 {
                assert!(slot < 0, "{label}: code {i} dropped (got slot {slot})");
                continue;
            }
            assert_eq!(slot, want[i], "{label}: code {i} in slot");
            assert!(
                (d.p[slot as usize] - P[i]).abs() < TOL_P,
                "{label}: code {i} P round-trips: {:?}",
                d.p
            );
        }
    }

    #[test]
    fn golden_msm_unselected_band() {
        let t0 = Gtime::from_epoch(&[2026.0, 11.0, 18.0, 12.0, 0.0, 0.0]).unwrap();
        let mut enc = Rtcm::default();
        assert!(init_rtcm(&mut enc));
        enc.time = t0;
        enc.staid = 1;
        enc.obs.n = 1;
        {
            let e = &mut enc.obs.data[0];
            e.time = t0;
            e.sat = 5;
            for i in 0..3 {
                e.code[i] = CODES[i];
                e.p[i] = P[i];
                e.l[i] = P[i] * code2freq(SYS_GPS, CODES[i], 0) / mrtk_rtcm::msm::CLIGHT - 3.0;
                e.snr[i] = (40.0 / mrtk_rtcm::msm::SNR_UNIT + 0.5) as u16;
            }
        }
        assert_eq!(gen_rtcm3(&mut enc, 1077), 1, "gen 1077");
        let _ = sigplan_default;
        decode_check(&enc, &[0, 0, 0, 0, 0], &[0, 1, -1], "L1/L2: L5Q dropped");
        decode_check(&enc, &[1, 0, 0, 0, 0], &[0, -1, 1], "L1/L5: L2W dropped");
    }
}

/// fidelity: utest_msm_bds_b2b.c — BDS MSM7 round trip incl. B2b (7D/7P/7Z)
/// wire IDs 25/26/27 per RTCM 10403.3 Amendment 2 (#333)
mod bds_b2b {
    use mrtk_core::time::Gtime;
    use mrtk_rtcm::frame::getbitu;
    use mrtk_rtcm::msm::{
        code2freq, satno_of, CLIGHT, CODE_L2I, CODE_L7D, CODE_L7I, CODE_L7P, CODE_L7Z, SNR_UNIT,
        SYS_CMP,
    };
    use mrtk_rtcm::rtcm::{free_rtcm, gen_rtcm3, init_rtcm, input_rtcm3, Rtcm};

    const TOL_P: f64 = 2E-3;
    const TOL_L: f64 = 2E-3;
    const TOL_SNR: f64 = 0.1;
    const SATMASK_OFF: usize = 97;
    const SIGMASK_OFF: usize = 161;

    struct Msig {
        sat: i32,
        code: u8,
        p: f64,
        l: f64,
        snr: f64,
        label: &'static str,
    }

    fn mask_bit(buff: &[u8], off: usize, idx1: usize) -> u64 {
        getbitu(buff, off + idx1 - 1, 1)
    }
    fn mask_popcount(buff: &[u8], off: usize, nbits: usize) -> u32 {
        (0..nbits).map(|j| getbitu(buff, off + j, 1) as u32).sum()
    }

    fn epoch() -> Gtime {
        Gtime::from_epoch(&[2025.0, 6.0, 3.0, 12.0, 0.0, 0.0]).unwrap()
    }

    fn fill(enc: &mut Rtcm, sigs: &[Msig]) {
        let c21 = sigs
            .iter()
            .map(|s| s.sat)
            .collect::<std::collections::HashSet<_>>();
        let t0 = epoch();
        enc.time = t0;
        enc.staid = 1;
        enc.obs.n = c21.len();
        let mut sats: Vec<i32> = c21.into_iter().collect();
        sats.sort();
        for (si, sat) in sats.iter().enumerate() {
            let d = &mut enc.obs.data[si];
            d.time = t0;
            d.sat = *sat;
            let mut slot = 0;
            for s in sigs.iter().filter(|s| s.sat == *sat) {
                d.code[slot] = s.code;
                d.p[slot] = s.p;
                d.l[slot] = s.l;
                d.snr[slot] = (s.snr / SNR_UNIT + 0.5) as u16;
                slot += 1;
            }
        }
    }

    fn check_sig(obs: &mrtk_rtcm::msm::Obs, s: &Msig) {
        let d = (0..obs.n)
            .map(|i| &obs.data[i])
            .find(|d| d.sat == s.sat)
            .expect("sat present");
        let slot = (0..8).find(|&k| d.code[k] == s.code).expect("code present");
        let lambda = CLIGHT / code2freq(SYS_CMP, s.code, 0);
        assert!(
            (d.p[slot] - s.p).abs() < TOL_P,
            "{}: P round-trips (|dP|={:.2e})",
            s.label,
            (d.p[slot] - s.p).abs()
        );
        assert!(
            (d.l[slot] - s.l).abs() * lambda < TOL_L,
            "{}: L round-trips (|dL|={:.2e} m)",
            s.label,
            (d.l[slot] - s.l).abs() * lambda
        );
        assert!(
            (d.snr[slot] as f64 * SNR_UNIT - s.snr).abs() < TOL_SNR,
            "{}: SNR round-trips",
            s.label
        );
    }

    fn signal_set() -> Vec<Msig> {
        let c21 = satno_of(SYS_CMP, 21);
        let c06 = satno_of(SYS_CMP, 6);
        let f2 = code2freq(SYS_CMP, CODE_L2I, 0);
        let f7i = code2freq(SYS_CMP, CODE_L7I, 0);
        let f7d = code2freq(SYS_CMP, CODE_L7D, 0);
        let f7p = code2freq(SYS_CMP, CODE_L7P, 0);
        let f7z = code2freq(SYS_CMP, CODE_L7Z, 0);
        vec![
            Msig {
                sat: c21,
                code: CODE_L2I,
                p: 22000000.000,
                l: 22000000.000 * f2 / CLIGHT - 3.0,
                snr: 40.0,
                label: "C21 2I (control)",
            },
            Msig {
                sat: c21,
                code: CODE_L7D,
                p: 22000003.250,
                l: 22000003.250 * f7d / CLIGHT - 4.0,
                snr: 42.0,
                label: "C21 7D (B2b)",
            },
            Msig {
                sat: c21,
                code: CODE_L7P,
                p: 22000006.500,
                l: 22000006.500 * f7p / CLIGHT - 5.0,
                snr: 44.0,
                label: "C21 7P (B2b)",
            },
            Msig {
                sat: c21,
                code: CODE_L7Z,
                p: 22000009.750,
                l: 22000009.750 * f7z / CLIGHT - 6.0,
                snr: 46.0,
                label: "C21 7Z (B2b)",
            },
            Msig {
                sat: c06,
                code: CODE_L2I,
                p: 23500000.125,
                l: 23500000.125 * f2 / CLIGHT - 3.0,
                snr: 38.0,
                label: "C06 2I (control)",
            },
            Msig {
                sat: c06,
                code: CODE_L7I,
                p: 23500004.375,
                l: 23500004.375 * f7i / CLIGHT - 4.0,
                snr: 41.0,
                label: "C06 7I (control)",
            },
        ]
    }

    #[test]
    fn golden_msm7_bds_roundtrip() {
        let t0 = epoch();
        let mut enc = Rtcm::default();
        let mut dec = Rtcm::default();
        assert!(init_rtcm(&mut enc) && init_rtcm(&mut dec));
        let sigs = signal_set();
        fill(&mut enc, &sigs);
        assert_eq!(gen_rtcm3(&mut enc, 1127), 1, "gen 1127");
        assert!(enc.nbyte > 0 && enc.nbyte == enc.len + 3);
        assert_eq!(enc.buff[0], 0xD3);
        assert_eq!(getbitu(&enc.buff, 24, 12), 1127);
        /* wire-ID conformance */
        let wire: [(usize, u8); 5] = [
            (2, CODE_L2I),
            (14, CODE_L7I),
            (25, CODE_L7D),
            (26, CODE_L7P),
            (27, CODE_L7Z),
        ];
        for (id, _) in wire {
            assert_eq!(
                mask_bit(&enc.buff, SIGMASK_OFF, id),
                1,
                "wire: signal mask bit for ID {id} set"
            );
        }
        assert_eq!(
            mask_popcount(&enc.buff, SIGMASK_OFF, 32),
            5,
            "wire: signal mask popcount == 5"
        );
        assert_eq!(mask_bit(&enc.buff, SIGMASK_OFF, 24), 0, "wire: ID 24 clear");
        assert_eq!(mask_bit(&enc.buff, SIGMASK_OFF, 28), 0, "wire: ID 28 clear");
        assert_eq!(mask_bit(&enc.buff, SIGMASK_OFF, 29), 0, "wire: ID 29 clear");
        assert_eq!(
            mask_bit(&enc.buff, SATMASK_OFF, 6),
            1,
            "wire: sat mask PRN 6"
        );
        assert_eq!(
            mask_bit(&enc.buff, SATMASK_OFF, 21),
            1,
            "wire: sat mask PRN 21"
        );
        assert_eq!(
            mask_popcount(&enc.buff, SATMASK_OFF, 64),
            2,
            "wire: sat mask popcount == 2"
        );
        /* byte-by-byte decode */
        dec.time = t0;
        let mut ret = 0;
        let mut ncomplete = 0;
        let mut mid_ok = true;
        for i in 0..enc.nbyte {
            ret = input_rtcm3(&mut dec, enc.buff[i]);
            if ret == 1 {
                ncomplete += 1;
            }
            if i + 1 < enc.nbyte && ret != 0 {
                mid_ok = false;
            }
        }
        assert!(mid_ok, "no decode result before the final byte");
        assert_eq!(ret, 1);
        assert_eq!(ncomplete, 1);
        assert_eq!(dec.obs.n, 2, "decoded epoch has 2 satellites");
        assert!(
            dec.obs.data[0].time.timediff(&t0).abs() < 1E-6,
            "epoch round-trips BDT<->GPST"
        );
        for s in &sigs {
            check_sig(&dec.obs, s);
        }
        free_rtcm(&mut enc);
        free_rtcm(&mut dec);
    }

    #[test]
    fn golden_msm7_bds_wire_ids() {
        /* one-signal frames: each code alone sets exactly its own signal-ID bit */
        let wire: [(usize, u8, &'static str); 5] = [
            (2, CODE_L2I, "2I"),
            (14, CODE_L7I, "7I"),
            (25, CODE_L7D, "7D"),
            (26, CODE_L7P, "7P"),
            (27, CODE_L7Z, "7Z"),
        ];
        for (id, code, name) in wire {
            let mut enc = Rtcm::default();
            assert!(init_rtcm(&mut enc));
            let c21 = satno_of(SYS_CMP, 21);
            let t0 = epoch();
            enc.time = t0;
            enc.staid = 1;
            enc.obs.n = 1;
            let f = code2freq(SYS_CMP, code, 0);
            {
                let d = &mut enc.obs.data[0];
                d.time = t0;
                d.sat = c21;
                d.code[0] = code;
                d.p[0] = 22000000.0;
                d.l[0] = 22000000.0 * f / CLIGHT - 3.0;
                d.snr[0] = (40.0 / SNR_UNIT + 0.5) as u16;
            }
            assert_eq!(gen_rtcm3(&mut enc, 1127), 1, "gen 1127 {name}");
            assert_eq!(
                mask_bit(&enc.buff, SIGMASK_OFF, id),
                1,
                "wire {name}: own ID bit set"
            );
            assert_eq!(
                mask_popcount(&enc.buff, SIGMASK_OFF, 32),
                1,
                "wire {name}: exactly one signal ID"
            );
            free_rtcm(&mut enc);
        }
    }
}

/// fidelity oracle: one real LG290P MSM7 epoch carrying BDS/GPS/GLO/GAL/QZS.
/// Upstream decode_rtcm3 emits the completed epoch only when the final QZSS
/// MSM sync=0 arrives; missing Galileo/QZSS dispatch leaves obs.n nonzero but
/// never returns ret=1.
#[test]
fn golden_lg290p_msm7_multisystem_epoch() {
    let bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/lg290p_msm_epoch.rtcm3"),
    )
    .unwrap();
    let mut rtcm = Rtcm::default();
    rtcm.time = Gtime {
        sec: 1796365200,
        frac: 0.0,
    };
    let mut rets = Vec::new();
    for &b in &bytes {
        let ret = input_rtcm3(&mut rtcm, b);
        if ret != 0 {
            rets.push(ret);
        }
    }
    assert_eq!(rets, vec![1], "upstream returns one completed rover epoch");
    assert_eq!(rtcm.obs.n, 48);

    let row = |sat: i32| {
        (0..rtcm.obs.n)
            .map(|i| rtcm.obs.data[i])
            .find(|d| d.sat == sat)
            .unwrap_or_else(|| panic!("sat {sat}"))
    };
    assert_eq!(&row(106).code[..3], &[40, 42, 61], "BDS B1I/B3I/B2b");
    assert_eq!(&row(4).code[..3], &[1, 18, 25], "GPS L1/L2X/L5");
    assert_eq!(&row(38).code[..2], &[1, 14], "GLO G1/G2C");
    assert_eq!(&row(63).code[..4], &[1, 25, 28, 32], "GAL E1/E5a/E5b/E6");
    assert_eq!(&row(97).code[..3], &[1, 25, 18], "QZS L1/L5/L2X");

    let g4 = row(4);
    assert!((g4.p[0] - 23008004.109).abs() < 1e-3);
    assert!((g4.p[1] - 23008004.633).abs() < 1e-3);
    assert!((g4.l[0] - 120907908.916).abs() < 1e-3);
    assert!((g4.l[1] - 94213994.778).abs() < 1e-3);
    assert!((g4.d[0] + 1913.207).abs() < 1e-3);
    assert!((g4.d[1] + 1490.771).abs() < 1e-3);
    assert!(row(38).l[0] != 0.0 && row(38).l[1] != 0.0);
}

/// fidelity: CLAS qzs_l1_claslib selects QZSS L1C before L1X in sigindex;
/// upstream obsd_t.D is a float, so MSM Doppler storage is f32-quantized even
/// though the Rust container keeps f64 lanes. The wire bytes are the first
/// 1117 MSM7 message of the upstream-generated 0627239Q.rtcm3 artifact.
mod qzs_clas_priority {
    use mrtk_core::time::Gtime;
    use mrtk_rtcm::msm::{CODE_L1C, CODE_L1X, NFREQ, SYS_QZS};
    use mrtk_rtcm::rtcm::{init_rtcm, input_rtcm3, Rtcm};

    const MSM1117_HEX: &str = "d300ca45d00036efb8800000710000000000000020004080ffffbe40bdbe000035dd8513388060019ffc0000847668520485ea8847559b3791c2111cbea9b4470d6740e4bb0efcf8d84c6609ee6c38e771c6600101962f8161ed01778e015e3d07a05c8787e48790fb875325036c850364e70362e20369d6f9c5b079dbf6f9e41579c5bf0000000000000000000000000000000000000000000056d4d5f166e159b6c5985616c63175ce77b67b55794cf291e523ca67a60f4d1e987d3007620ec01d943b174d0e9a1d347a6800108ee6";

    fn message() -> Vec<u8> {
        (0..MSM1117_HEX.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&MSM1117_HEX[i..i + 2], 16).unwrap())
            .collect()
    }

    fn decode(claslib: bool) -> Rtcm {
        let mut dec = Rtcm::default();
        assert!(init_rtcm(&mut dec));
        dec.sigplan.freq_num[3] = [1, 2, 5, 6, 0, 0, 0];
        dec.sigplan.set = true;
        dec.sigplan.qzs_l1_claslib = claslib;
        dec.time = Gtime::from_epoch(&[2019.0, 8.0, 27.0, 16.0, 0.0, 0.0]).unwrap();
        let mut ret = 0;
        for b in message() {
            ret = input_rtcm3(&mut dec, b);
        }
        assert_eq!(ret, 1);
        assert!(dec.obs.n > 0);
        dec
    }

    fn find_qzs193(dec: &Rtcm) -> usize {
        (0..dec.obs.n)
            .find(|&i| dec.obs.data[i].sat == mrtk_rtcm::msm::satno_of(SYS_QZS, 193))
            .unwrap()
    }

    #[test]
    fn claslib_qzss_l1_priority_selects_1c_over_1x() {
        let default = decode(false);
        let di = find_qzs193(&default);
        assert_eq!(default.obs.data[di].code[0], CODE_L1X);
        let clas = decode(true);
        let ci = find_qzs193(&clas);
        assert_eq!(clas.obs.data[ci].code[0], CODE_L1C);
        assert_eq!(clas.obs.data[ci].code[NFREQ], CODE_L1X);
        assert!((clas.obs.data[ci].p[0] - 37_300_174.616758).abs() < 0.002);
        assert!((clas.obs.data[ci].p[NFREQ] - 37_300_174.597772).abs() < 0.002);
    }

    #[test]
    fn msm_doppler_storage_is_upstream_float_quantized() {
        let dec = decode(true);
        let di = find_qzs193(&dec);
        for slot in [0, NFREQ] {
            let d = dec.obs.data[di].d[slot];
            assert_ne!(d, 0.0);
            assert_eq!(
                d,
                f64::from(d as f32),
                "slot {slot} Doppler must carry upstream obsd_t float quantization"
            );
        }
    }
}
