//! fidelity: upstream SBF decoded-navigation blocks GPSNav 5891, GLONav 4004,
//! GALNav 4002, BDSNav 4081 and QZSNav 4095. The fixture contains the first
//! real occurrence of each block in MALIB_OSS_data_obsnav_240822-1100.sbf
//! (672 bytes total), so receiver endianness, week expansion and per-system
//! time bases are exercised without depending on the external data cache.

use mrtk_core::time::{timereset, timeset, Gtime};
use mrtk_rcv::sbf::{input_sbf, Raw};

fn decode_all(raw: &mut Raw, bytes: &[u8]) -> Vec<(i32, i32, i32)> {
    let mut events = Vec::new();
    for &byte in bytes {
        let ret = input_sbf(raw, byte);
        if ret != 0 {
            events.push((ret, raw.ephsat, raw.ephset));
        }
    }
    events
}

#[test]
fn golden_sbf_decoded_nav_blocks() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/sbf_decoded_nav_frames.sbf"
    ))
    .expect("sbf decoded nav fixture");

    /* GPSNav uses adjgpsweek(), which reads upstream's process-global replay
    clock. Seed that clock with the fixture epoch; the 18 s GPST/UTC offset is
    immaterial to week expansion but keeps the conversion faithful. */
    timeset(Gtime::gpst(2328, 386268.0).gpst2utc());

    let mut raw = Raw::default();
    let events = decode_all(&mut raw, &bytes);
    assert_eq!(
        events,
        vec![(2, 26, 0), (2, 40, 0), (2, 61, 0), (2, 130, 0), (2, 99, 0)]
    );

    let gps = raw.nav_eph[25];
    assert_eq!((gps.sat, gps.iode, gps.iodc), (26, 7, 7));
    assert!((gps.a - 26_560_456.491_483).abs() < 1e-3);
    assert_eq!(gps.toe.gpst_week(), 2328);
    assert!((gps.toe.tow() - 388_784.0).abs() < 1e-6);

    let glo = raw.nav_geph[7];
    assert_eq!((glo.sat, glo.frq, glo.iode), (40, 6, 855));
    assert!(glo.pos.iter().any(|v| v.abs() > 1.0e6));
    assert_eq!(glo.toe.gpst_week(), 2328);
    assert!((glo.toe.tow() - 386_118.0).abs() < 1e-6);
    assert_eq!(raw.glo_fcn[7], 14);

    let gal = raw.nav_eph[60];
    assert_eq!((gal.sat, gal.iode), (61, 6));
    assert_eq!(gal.toe.gpst_week(), 2328);
    assert!((gal.toe.tow() - 384_600.0).abs() < 1e-6);
    assert!(gal.tgd[0] != 0.0 && gal.tgd[1] != 0.0);

    let bds = raw.nav_eph[129];
    assert_eq!((bds.sat, bds.iode), (130, 1));
    /* The SBF payload carries BDS week/tow; upstream converts through the BDT
    epoch (2006-01-01) and then adds the fixed 14 s BDT-GPST offset. */
    assert_eq!(bds.toe.gpst_week(), 2328);
    assert!((bds.toe.tow() - 385_214.0).abs() < 1e-6);

    let qzs = raw.nav_eph[98];
    assert_eq!((qzs.sat, qzs.iode), (99, 205));
    assert_eq!(qzs.toe.gpst_week(), 2328);
    assert!((qzs.toe.tow() - 388_800.0).abs() < 1e-6);

    /* A repeated broadcast for the same issue is consumed but not reported. */
    let repeated = decode_all(&mut raw, &bytes);
    assert!(repeated.iter().all(|&(ret, _, _)| ret != 2));

    timereset();
}
