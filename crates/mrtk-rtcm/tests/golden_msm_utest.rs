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
