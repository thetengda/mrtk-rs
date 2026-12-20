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
