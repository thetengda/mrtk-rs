//! fidelity: utest_legacy_l2_slot.c — legacy 1004/1012 place each band at its
//! slot in the decoder's own signal plan (P-20, #649): default / L2 moved to
//! slot 2 / L2 dropped. The crescent bin-76 segment of the upstream test is
//! deferred to the rcv-parser campaign (dependency noted in ledger).

use mrtk_core::time::Gtime;
use mrtk_rtcm::legacy::{CODE_L1P, CODE_L2P};
use mrtk_rtcm::msm::CLIGHT;
use mrtk_rtcm::msm::{
    code2freq, satno_of, set_obsdef, sigplan_default, CODE_L1C, CODE_L2W, MAXFREQ, NEXOBS, NFREQ,
    SNR_UNIT, SYS_CMP, SYS_GLO, SYS_GPS,
};
use mrtk_rtcm::rtcm::{gen_rtcm3, init_rtcm, input_rtcm3, Rtcm};

const TOL_P: f64 = 0.011;
const TOL_L: f64 = 0.01;
const FCN: i32 = 3;
const NSLOT: usize = NFREQ + NEXOBS;

const PLAN_DEFAULT: i32 = 0;
const PLAN_MOVED: i32 = 1;
const PLAN_DROPPED: i32 = 2;

struct Case {
    sys: i32,
    prn: i32,
    type_: i32,
    codes: [u8; 2],
    p: [f64; 2],
}

fn cases() -> [Case; 2] {
    [
        Case {
            sys: SYS_GPS,
            prn: 5,
            type_: 1004,
            codes: [CODE_L1C, CODE_L2W],
            p: [22000000.000, 22000004.240],
        },
        Case {
            sys: SYS_GLO,
            prn: 7,
            type_: 1012,
            codes: [CODE_L1C, CODE_L2P],
            p: [21000000.000, 21000003.180],
        },
    ]
}

fn set_plan(plan: &mut mrtk_rtcm::msm::SigPlan, which: i32) {
    let gps_moved: [i32; MAXFREQ] = [1, 5, 2, 0, 0, 0, 0];
    let glo_moved: [i32; MAXFREQ] = [1, 0, 2, 0, 0, 0, 0];
    let gps_dropped: [i32; MAXFREQ] = [1, 5, 0, 0, 0, 0, 0];
    let glo_dropped: [i32; MAXFREQ] = [1, 0, 0, 0, 0, 0, 0];
    *plan = sigplan_default();
    if which == PLAN_MOVED {
        set_obsdef(plan, SYS_GPS, &gps_moved);
        set_obsdef(plan, SYS_GLO, &glo_moved);
    } else if which == PLAN_DROPPED {
        set_obsdef(plan, SYS_GPS, &gps_dropped);
        set_obsdef(plan, SYS_GLO, &glo_dropped);
    }
}

fn run(c: &Case, which: i32, want: &[i32; 2], label: &str) {
    let t0 = Gtime::from_epoch(&[2026.0, 12.0, 6.0, 12.0, 0.0, 0.0]).unwrap();
    let mut enc = Rtcm::default();
    let mut dec = Rtcm::default();
    assert!(init_rtcm(&mut enc) && init_rtcm(&mut dec), "init");
    let sat = satno_of(c.sys, c.prn);
    enc.time = t0;
    enc.staid = 1;
    enc.obs.n = 1;
    enc.glo_fcn[(c.prn - 1) as usize] = (FCN + 8) as u8; /* fcn+8 */
    let mut e_l = [0.0; 2];
    {
        let e = &mut enc.obs.data[0];
        e.time = t0;
        e.sat = sat;
        for i in 0..2 {
            let f = code2freq(c.sys, c.codes[i], if c.sys == SYS_GLO { FCN } else { 0 });
            e.code[i] = c.codes[i];
            e.p[i] = c.p[i];
            e.l[i] = c.p[i] * f / CLIGHT - 3.25;
            e.snr[i] = (40.0 / SNR_UNIT + 0.5) as u16;
            e_l[i] = e.l[i];
        }
    }
    assert_eq!(
        gen_rtcm3(&mut enc, c.type_),
        1,
        "{}: gen type {}",
        label,
        c.type_
    );
    set_plan(&mut dec.sigplan, which);
    dec.time = t0;
    let mut ret = 0;
    for i in 0..enc.nbyte {
        ret = input_rtcm3(&mut dec, enc.buff[i]);
    }
    assert_eq!(ret, 1, "{label}: obs message complete");
    let d = (0..dec.obs.n)
        .map(|i| dec.obs.data[i])
        .find(|d| d.sat == sat)
        .unwrap_or_else(|| panic!("{label}: sat present"));
    for i in 0..2 {
        let k = want[i];
        if k < 0 {
            continue;
        }
        let k = k as usize;
        assert_eq!(d.code[k], c.codes[i], "{label}: code {i} in slot {k}");
        assert!(
            (d.p[k] - c.p[i]).abs() < TOL_P,
            "{label}: P round-trips (|dP|={:.3e})",
            (d.p[k] - c.p[i]).abs()
        );
        assert!(
            (d.l[k] - e_l[i]).abs() < TOL_L,
            "{label}: L round-trips (|dL|={:.4e} cyc)",
            (d.l[k] - e_l[i]).abs()
        );
    }
    for k in 0..NSLOT {
        if k as i32 == want[0] || k as i32 == want[1] {
            continue;
        }
        let nonempty = d.code[k] != 0 || d.p[k] != 0.0 || d.l[k] != 0.0 || d.snr[k] != 0;
        assert!(
            !nonempty,
            "{label}: slot {k} empty (code {} P {:.3} L {:.3})",
            d.code[k], d.p[k], d.l[k]
        );
    }
}

#[test]
fn golden_legacy_l2_slot() {
    let _ = (SYS_CMP, CODE_L1P, sigplan_default());
    for c in cases().iter() {
        run(c, PLAN_DEFAULT, &[0, 1], "default plan: L2 in slot 1");
        run(c, PLAN_MOVED, &[0, 2], "L2 moved to slot 2: slot 1 empty");
        run(c, PLAN_DROPPED, &[0, -1], "L2 not in the plan: dropped");
    }
}
