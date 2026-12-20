//! golden reproduction of upstream tests/utest/utest_clas_health.c —
//! satellite/signal health gate: non-QZS excluded wholesale on any nonzero
//! svh; QZS never excluded as a whole — unhealthy BANDS zero their L/P slots
//! (0x20=L1, 0x08=L2, 0x04=L5). critical fidelity point: the exclusion keys
//! on the signal BAND not the slot index — the QZS default layout orders
//! slots L1/L5/L2 so a slot-index implementation fails vectors 0x04/0x08.

use mrtk_clas::health::clas_osr_healthexclude;
use mrtk_io::rinex_obs::Obs;
use mrtk_io::sigplan::obs2code;

const NSLOT: usize = 4;

fn qzs_obs() -> Obs {
    let mut obs = Obs::default();
    // upstream: satno(SYS_QZS, 194) — internal band 96-105
    obs.sat = 99;
    obs.code[0] = obs2code("1C") as u16;
    obs.code[1] = obs2code("5Q") as u16;
    obs.code[2] = obs2code("2L") as u16;
    obs.code[3] = obs2code("1X") as u16;
    for j in 0..NSLOT {
        obs.l[j] = 1.0e8 + j as f64;
        obs.p[j] = 2.0e7 + j as f64;
        obs.d[j] = (100 + j) as f64;
        obs.snr[j] = (40000 + j) as f64;
    }
    obs
}

fn gate(obs: &mut Obs, svh: i32) -> (bool, u32) {
    let mut masked = 0u32;
    let excl = clas_osr_healthexclude(obs, svh, &mut masked);
    (excl, masked)
}

fn check_slots(obs: &Obs, masked: u32, zeroed: u32) {
    assert_eq!(masked, zeroed, "mask mismatch");
    for j in 0..NSLOT {
        if (zeroed & (1u32 << j)) != 0 {
            assert_eq!(obs.l[j], 0.0, "slot {j} L not zeroed");
            assert_eq!(obs.p[j], 0.0, "slot {j} P not zeroed");
        } else {
            assert_eq!(obs.l[j], 1.0e8 + j as f64, "slot {j} L clobbered");
            assert_eq!(obs.p[j], 2.0e7 + j as f64, "slot {j} P clobbered");
        }
        assert_eq!(obs.d[j], (100 + j) as f64, "slot {j} D touched");
    }
}

#[test]
fn health_gate_upstream_vectors() {
    // non-QZS: any nonzero health excludes wholesale
    let mut obs = qzs_obs();
    obs.sat = 5; // GPS
    let (excl, masked) = gate(&mut obs, 0);
    assert!(!excl && masked == 0);
    let (excl, _) = gate(&mut obs, 0x01);
    assert!(excl, "GPS unhealthy must exclude");
    obs.sat = 70; // GAL band 60-95
    let (excl, _) = gate(&mut obs, 0x01);
    assert!(excl);
    let (excl, _) = gate(&mut obs, 0x100);
    assert!(excl);

    // QZS: never excluded as a whole; noop health values
    for noop in [0x01i32, 0x10, 0x02, 0x13] {
        let mut o = qzs_obs();
        let (excl, masked) = gate(&mut o, noop);
        assert!(!excl, "svh {noop:#x} must not exclude QZS");
        check_slots(&o, masked, 0);
    }
    // QZS slot layout L1/L5/L2 — band-driven zeroing:
    // 0x04 = L5 unhealthy -> slot1 zeroed
    let mut o = qzs_obs();
    let (excl, masked) = gate(&mut o, 0x04);
    assert!(!excl);
    check_slots(&o, masked, 0x2);
    // 0x08 = L2 unhealthy -> slot2 zeroed
    let mut o = qzs_obs();
    let (excl, masked) = gate(&mut o, 0x08);
    assert!(!excl);
    check_slots(&o, masked, 0x4);
    // 0x20 = L1 unhealthy -> every L1-band slot (slot0 L1C + slot3 L1X)
    let mut o = qzs_obs();
    let (excl, masked) = gate(&mut o, 0x20);
    assert!(!excl);
    check_slots(&o, masked, 0x1 | 0x8);
    // 0x3F = all unhealthy -> every signal slot
    let mut o = qzs_obs();
    let (excl, masked) = gate(&mut o, 0x3F);
    assert!(!excl);
    check_slots(&o, masked, 0x1 | 0x8 | 0x2 | 0x4);
}
