//! golden: upstream PPP-RTK solution-status state records.
//!
//! Direct oracle: temporary C probes linked against upstream MRTKLIB commit
//! 62f07aa printed the exact `$POS/$VELACC/$TROP/$TRPG/$ION` strings asserted
//! here for the same synthetic filter state. The probes were diagnostic-only
//! and are intentionally not committed. `$SAT` residual rows are separate.

use mrtk_core::time::Gtime;
use mrtk_ppprtk::engine::{PppRtkEngine, SOLQ_FIX, SOLQ_FLOAT};
use mrtk_ppprtk::outstat::{ppprtk_outstat, ppprtk_satstat};

#[test]
fn ppprtk_outstat_matches_upstream_state_records() {
    let mut eng = PppRtkEngine::new_dyn(2, true, true, 0);
    let nx = eng.layout.nx();
    eng.sol.stat = SOLQ_FLOAT;
    eng.x[0] = -3957235.1234;
    eng.x[1] = 3310368.5678;
    eng.x[2] = 3737529.9876;
    eng.x[3] = 0.11;
    eng.x[4] = -0.22;
    eng.x[5] = 0.33;
    eng.x[6] = 0.001;
    eng.x[7] = -0.002;
    eng.x[8] = 0.003;
    for i in 0..9 {
        let s = 0.01 * (i + 1) as f64;
        eng.p[i + i * nx] = s * s;
    }
    let j = eng.layout.ii(7);
    eng.x[j] = 0.1234;
    eng.p[j + j * nx] = 0.0025;
    eng.ssat[6].vs = true;
    eng.ssat[6].az = 0.5;
    eng.ssat[6].el = 0.6;
    let time = Gtime::from_epoch(&[2019.0, 8.0, 27.0, 16.0, 2.0, 3.25]).unwrap();
    let rr = [eng.x[0], eng.x[1], eng.x[2], 0.0, 0.0, 0.0];
    assert_eq!(
        ppprtk_outstat(&eng, time, SOLQ_FLOAT, rr),
        concat!(
            "$POS,2068,230523.250,2,-3957235.1234,3310368.5678,3737529.9876,0.0100,0.0200,0.0300\n",
            "$VELACC,2068,230523.250,2,0.0982,0.3995,0.0122,0.00089,0.00363,0.00011,0.0000,0.0000,0.0000,0.00000,0.00000,0.00000\n",
            "$ION,2068,230523.250,2,G07,28.6,34.4,0.1234,0.0500\n"
        )
    );
}

#[test]
fn ppprtk_outstat_matches_upstream_trop_state_records() {
    let mut eng = PppRtkEngine::new_dyn(2, true, true, 2);
    let nx = eng.layout.nx();
    eng.sol.stat = SOLQ_FLOAT;
    eng.x[0] = -3957235.1234;
    eng.x[1] = 3310368.5678;
    eng.x[2] = 3737529.9876;
    eng.x[3] = 0.11;
    eng.x[4] = -0.22;
    eng.x[5] = 0.33;
    eng.x[6] = 0.001;
    eng.x[7] = -0.002;
    eng.x[8] = 0.003;
    for i in 0..9 {
        let s = 0.01 * (i + 1) as f64;
        eng.p[i + i * nx] = s * s;
    }
    let it = eng.layout.it();
    eng.x[it] = 0.4567;
    eng.x[it + 1] = 0.0012;
    eng.x[it + 2] = -0.0023;
    eng.p[it + it * nx] = 0.04;
    eng.p[(it + 1) + (it + 1) * nx] = 0.000001;
    eng.p[(it + 2) + (it + 2) * nx] = 0.000004;
    let j = eng.layout.ii(7);
    eng.x[j] = 0.1234;
    eng.p[j + j * nx] = 0.0025;
    eng.ssat[6].vs = true;
    eng.ssat[6].az = 0.5;
    eng.ssat[6].el = 0.6;
    let time = Gtime::from_epoch(&[2019.0, 8.0, 27.0, 16.0, 2.0, 3.25]).unwrap();
    let rr = [eng.x[0], eng.x[1], eng.x[2], 0.0, 0.0, 0.0];
    assert_eq!(
        ppprtk_outstat(&eng, time, SOLQ_FLOAT, rr),
        concat!(
            "$POS,2068,230523.250,2,-3957235.1234,3310368.5678,3737529.9876,0.0100,0.0200,0.0300\n",
            "$VELACC,2068,230523.250,2,0.0982,0.3995,0.0122,0.00089,0.00363,0.00011,0.0000,0.0000,0.0000,0.00000,0.00000,0.00000\n",
            "$TROP,2068,230523.250,2,1,0.4567,0.2000\n",
            "$TRPG,2068,230523.250,2,1,0.00120,-0.00230,0.00100,0.00200\n",
            "$ION,2068,230523.250,2,G07,28.6,34.4,0.1234,0.0500\n"
        )
    );
}

#[test]
fn ppprtk_outstat_fixed_position_uses_xa_like_upstream() {
    let mut eng = PppRtkEngine::new_dyn(2, true, true, 0);
    let nx = eng.layout.nx();
    eng.sol.stat = SOLQ_FIX;
    eng.x[0] = -3957235.1234;
    eng.x[1] = 3310368.5678;
    eng.x[2] = 3737529.9876;
    eng.xa[0] = -3957235.4321;
    eng.xa[1] = 3310368.8765;
    eng.xa[2] = 3737529.1234;
    eng.x[3] = 0.11;
    eng.x[4] = -0.22;
    eng.x[5] = 0.33;
    eng.x[6] = 0.001;
    eng.x[7] = -0.002;
    eng.x[8] = 0.003;
    for i in 0..9 {
        let s = 0.01 * (i + 1) as f64;
        eng.p[i + i * nx] = s * s;
    }
    let j = eng.layout.ii(7);
    eng.x[j] = 0.1234;
    eng.p[j + j * nx] = 0.0025;
    eng.ssat[6].vs = true;
    eng.ssat[6].az = 0.5;
    eng.ssat[6].el = 0.6;
    let time = Gtime::from_epoch(&[2019.0, 8.0, 27.0, 16.0, 2.0, 3.25]).unwrap();
    let rr = [eng.x[0], eng.x[1], eng.x[2], 0.0, 0.0, 0.0];
    assert_eq!(
        ppprtk_outstat(&eng, time, SOLQ_FIX, rr),
        concat!(
            "$POS,2068,230523.250,1,-3957235.4321,3310368.8765,3737529.1234,0.0100,0.0200,0.0300\n",
            "$VELACC,2068,230523.250,1,0.0982,0.3995,0.0122,0.00089,0.00363,0.00011,0.0000,0.0000,0.0000,0.00000,0.00000,0.00000\n",
            "$ION,2068,230523.250,1,G07,28.6,34.4,0.0000,0.0500\n"
        )
    );
}

#[test]
fn ppprtk_satstat_matches_upstream_residual_status_records() {
    /* Direct upstream oracle: /tmp/statprobe_sat.c embeds upstream
    mrtk_rtkpos.c, seeds these ssat fields, and calls the real static
    outsolstat at statlevel 2. The probe is diagnostic-only and not committed. */
    let mut eng = PppRtkEngine::new_dyn(2, true, true, 0);
    let time = Gtime::from_epoch(&[2019.0, 8.0, 27.0, 16.0, 2.0, 3.25]).unwrap();
    let ss = &mut eng.ssat[6];
    ss.vs = true;
    ss.az = 0.5;
    ss.el = 0.6;
    ss.code[0] = 1;
    ss.resp[0] = 1.2345;
    ss.resc[0] = -0.0567;
    ss.vsat[0] = true;
    ss.snr[0] = 456;
    ss.fix[0] = 2;
    ss.slip[0] = 3;
    ss.lock[0] = 123;
    ss.outc[0] = 4;
    ss.slipc[0] = 1;
    ss.rejc[0] = 2;
    ss.code[1] = 20;
    ss.resp[1] = 2.3456;
    ss.resc[1] = -0.0678;
    ss.vsat[1] = false;
    ss.snr[1] = 345;
    ss.fix[1] = 1;
    ss.slip[1] = 1;
    ss.lock[1] = 23;
    ss.outc[1] = 5;
    ss.slipc[1] = 0;
    ss.rejc[1] = 1;
    assert_eq!(
        ppprtk_satstat(&eng, time, 2),
        concat!(
            "$SAT,2068,230523.250,G07,1,28.6,34.4,1.2345,-0.0567,1,0.5,2,3,123,4,1,2,1C\n",
            "$SAT,2068,230523.250,G07,2,28.6,34.4,2.3456,-0.0678,0,0.3,1,1,23,5,0,1,2W\n"
        )
    );
}
