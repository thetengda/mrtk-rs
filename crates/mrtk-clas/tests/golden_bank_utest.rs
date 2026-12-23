//! golden: utest_clas_bank.c — retrieval-chain temporal alignment scenarios.
//! hand-built bank entries replicate the upstream test vectors exactly.

use mrtk_clas::bank::*;
use mrtk_clas::corr::bank_get_close;

const NET: i32 = 7;
const SAT: usize = 5; // G05
const CODE_L1C: i32 = 1;
const CODE_L2W: i32 = 20;
const CODE_L5Q: i32 = 25;

fn t0() -> f64 {
    2390.0 * 0.0 + 470490.0 // GPS seconds-of-week reference; week irrelevant for diffs
}

fn fill_lost_frame(b: &mut BankCtrl) {
    let t = t0();
    // orbits at T-30 / T+30
    for (k, dt) in [(0usize, -30.0f64), (1, 30.0)] {
        b.orbits[k].in_use = true;
        b.orbits[k].time_gps_s = t + dt;
        b.orbits[k].network = 0;
        b.orbits[k].prn[SAT - 1] = SAT as i32;
        b.orbits[k].iode[SAT - 1] = 10;
    }
    for (k, dt) in [(0usize, -5.0f64), (1, 30.0)] {
        b.clocks[k].in_use = true;
        b.clocks[k].time_gps_s = t + dt;
        b.clocks[k].network = 0;
        b.clocks[k].prn[SAT - 1] = SAT as i32;
    }
    // biases: (idx, dt, network, bflag)
    for (k, dt, net, bf) in [
        (0usize, -30.0f64, 0i32, 0x01i32),
        (1, -30.0, NET, 0x02),
        (2, 0.0, NET, 0x02),
        (3, 30.0, 0, 0x01),
    ] {
        b.bias[k].in_use = true;
        b.bias[k].time_gps_s = t + dt;
        b.bias[k].network = net;
        b.bias[k].bflag = bf;
        b.bias[k].prn[SAT - 1] = SAT as i32;
        b.bias[k].smode[SAT - 1][0] = CODE_L1C;
        b.bias[k].sflag[SAT - 1][0] = bf;
        b.bias[k].cbias[SAT - 1][0] = if bf & 0x01 != 0 { 0.1 } else { 0.0 };
        b.bias[k].pbias[SAT - 1][0] = if bf & 0x02 != 0 { 0.2 } else { 0.0 };
    }
    for (k, dt) in [(0usize, -30.0f64), (1, 0.0)] {
        b.trop[k].in_use = true;
        b.trop[k].time_gps_s = t + dt;
        b.trop[k].gridnum[(NET - 1) as usize] = 1;
    }
}

fn corr_slot(corr: &mrtk_clas::corr::ClasCorr, mode: i32) -> Option<usize> {
    (0..68).find(|&j| corr.smode[SAT - 1][j] == mode)
}

#[test]
fn scenario1_cbias_t_lost() {
    let mut b = BankCtrl::default();
    b.in_use = true;
    fill_lost_frame(&mut b);
    let corr = bank_get_close(&b, t0() + 33.0, NET, false).expect("set assembles at T+33");
    assert_eq!(corr.time[SAT - 1][4], t0() + 30.0, "cbias is T+30");
    assert_eq!(corr.time[SAT - 1][5], t0(), "pbias is T");
    assert_eq!(corr.orbit_time, t0() + 30.0, "orbit is T+30");
}

#[test]
fn scenario2_cbias_t_present() {
    let mut b = BankCtrl::default();
    b.in_use = true;
    fill_lost_frame(&mut b);
    // add global cbias at T (index 4)
    b.bias[4].in_use = true;
    b.bias[4].time_gps_s = t0();
    b.bias[4].network = 0;
    b.bias[4].bflag = 0x01;
    b.bias[4].prn[SAT - 1] = SAT as i32;
    b.bias[4].smode[SAT - 1][0] = CODE_L1C;
    b.bias[4].sflag[SAT - 1][0] = 0x01;
    let corr = bank_get_close(&b, t0() + 33.0, NET, false).expect("assembles");
    assert_eq!(
        corr.time[SAT - 1][4],
        t0(),
        "cbias is T (unchanged pairing)"
    );
}

#[test]
fn scenario3_no_cbias_newer_than_t30() {
    let mut b = BankCtrl::default();
    b.in_use = true;
    fill_lost_frame(&mut b);
    b.bias[3].in_use = false; // remove T+30 cbias
    assert!(
        bank_get_close(&b, t0() + 33.0, NET, false).is_none(),
        "no set with cbias T-30 only"
    );
}

#[test]
fn scenario4_cbias_t30_t_lost() {
    let mut b = BankCtrl::default();
    b.in_use = true;
    fill_lost_frame(&mut b);
    b.bias[0].in_use = false; // remove T-30 cbias
    let corr = bank_get_close(&b, t0() + 33.0, NET, false).expect("assembles");
    assert_eq!(corr.time[SAT - 1][4], t0() + 30.0, "cbias is T+30");
}

#[test]
fn scenario5_multi_signal_slot_ordering() {
    let mut b = BankCtrl::default();
    b.in_use = true;
    fill_lost_frame(&mut b);
    b.bias[0].in_use = false;
    // pbias slots: L1C, L2W
    let pb = &mut b.bias[2];
    for j in 0..68 {
        pb.smode[SAT - 1][j] = 0;
        pb.sflag[SAT - 1][j] = 0;
    }
    pb.smode[SAT - 1][0] = CODE_L1C;
    pb.smode[SAT - 1][1] = CODE_L2W;
    pb.sflag[SAT - 1][0] = 0x02;
    pb.sflag[SAT - 1][1] = 0x02;
    pb.pbias[SAT - 1][0] = 0.2;
    pb.pbias[SAT - 1][1] = 0.3;
    // cbias slots: L2W, L5Q, L1C
    let cb = &mut b.bias[3];
    for j in 0..68 {
        cb.smode[SAT - 1][j] = 0;
        cb.sflag[SAT - 1][j] = 0;
    }
    cb.smode[SAT - 1][0] = CODE_L2W;
    cb.smode[SAT - 1][1] = CODE_L5Q;
    cb.smode[SAT - 1][2] = CODE_L1C;
    cb.sflag[SAT - 1][0] = 0x01;
    cb.sflag[SAT - 1][1] = 0x01;
    cb.sflag[SAT - 1][2] = 0x01;
    cb.cbias[SAT - 1][0] = 1.2;
    cb.cbias[SAT - 1][1] = 1.5;
    cb.cbias[SAT - 1][2] = 1.1;
    let corr = bank_get_close(&b, t0() + 33.0, NET, false).expect("assembles");
    let k1 = corr_slot(&corr, CODE_L1C).expect("L1C present");
    let k2 = corr_slot(&corr, CODE_L2W).expect("L2W present");
    let k5 = corr_slot(&corr, CODE_L5Q).expect("L5Q present");
    assert_eq!(
        (k1, k2, k5),
        (0, 1, 2),
        "slots in phase-bias order, then code-only"
    );
    assert!(
        (corr.cbias[SAT - 1][k1] - 1.1).abs() < 1e-12
            && (corr.pbias[SAT - 1][k1] - 0.2).abs() < 1e-12,
        "L1C code+phase"
    );
    assert!(
        (corr.cbias[SAT - 1][k2] - 1.2).abs() < 1e-12
            && (corr.pbias[SAT - 1][k2] - 0.3).abs() < 1e-12,
        "L2W code+phase"
    );
    assert!(
        (corr.cbias[SAT - 1][k5] - 1.5).abs() < 1e-12 && corr.pbias[SAT - 1][k5] <= -9000.0,
        "L5Q code only — absent phase bias carries the invalid sentinel"
    );
}

#[test]
fn realtime_orbit_lookup_never_selects_future_correction() {
    let mut b = BankCtrl::default();
    b.in_use = true;
    fill_lost_frame(&mut b);
    /* at T the T+30 orbit is closer than T-30, but upstream realtime
    get_close_orbit rejects entries timestamped after the rover epoch */
    let idx = get_close_orbit(&b, t0(), 0, 180.0).expect("past orbit selected");
    assert_eq!(b.orbits[idx].time_gps_s, t0() - 30.0);
}
