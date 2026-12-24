//! upstream-oracle ephemeris decode regression for the multisystem RTCM lanes
//! carried by the LG290P embedded RTCM stream.

use mrtk_core::time::Gtime;
use mrtk_rtcm::rtcm::{input_rtcm3, Rtcm};

fn close(a: f64, b: f64, tol: f64, label: &str) {
    assert!((a - b).abs() <= tol, "{label}: {a} vs {b}");
}

#[test]
fn golden_lg290p_bds_qzss_galileo_ephemeris_frames() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/lg290p_eph_frames.rtcm3"
    ))
    .unwrap();
    assert_eq!(bytes.len(), 206);
    let mut rtcm = Rtcm::default();
    rtcm.time = Gtime {
        sec: 1796365200,
        frac: 0.0,
    };
    let mut events = Vec::new();
    for (i, &b) in bytes.iter().enumerate() {
        let ret = input_rtcm3(&mut rtcm, b);
        if ret != 0 {
            events.push((i + 1, ret, rtcm.ephsat, rtcm.ephset));
        }
    }
    assert_eq!(
        events,
        vec![(70, 2, 106, 0), (137, 2, 97, 0), (206, 2, 62, 0)]
    );

    let bds = rtcm.nav_eph[105];
    assert_eq!(bds.sat, 106);
    assert_eq!(bds.type_, 1);
    assert_eq!(bds.iode, 1);
    assert_eq!(bds.iodc, 1);
    assert_eq!(bds.week, 1091);
    assert_eq!(bds.toes, 453600.0);
    assert_eq!(bds.toe.sec, 1796364014);
    assert_eq!(bds.toc.sec, 1796364014);
    assert_eq!(bds.ttr.sec, 1796365200);
    close(bds.a, 42164467.949992448, 1e-6, "BDS A");
    close(bds.f0, -8.86968336999e-7, 1e-15, "BDS f0");
    close(bds.f1, -3.99680288865e-14, 1e-20, "BDS f1");
    close(bds.tgd[0], 4.5e-9, 1e-15, "BDS tgd0");
    close(bds.tgd[1], 4.5e-9, 1e-15, "BDS tgd1");

    let qzs = rtcm.nav_eph[96];
    assert_eq!(qzs.sat, 97);
    assert_eq!(qzs.type_, 0);
    assert_eq!(qzs.iode, 57);
    assert_eq!(qzs.iodc, 825);
    assert_eq!(qzs.week, 2447);
    assert_eq!(qzs.toes, 457200.0);
    assert_eq!(qzs.toe.sec, 1796367600);
    assert_eq!(qzs.toc.sec, 1796367600);
    assert_eq!(qzs.code, 3);
    close(qzs.a, 42159258.495018862, 1e-6, "QZS A");
    close(qzs.f0, -3.29222530127e-7, 1e-15, "QZS f0");
    close(qzs.f1, -1.13686837722e-13, 1e-20, "QZS f1");
    close(qzs.tgd[0], 9.31322574615e-10, 1e-16, "QZS tgd0");

    let gal = rtcm.nav_eph[61];
    assert_eq!(gal.sat, 62);
    assert_eq!(gal.type_, 0);
    assert_eq!(gal.iode, 39);
    assert_eq!(gal.iodc, 39);
    assert_eq!(gal.week, 2447);
    assert_eq!(gal.toes, 252000.0);
    assert_eq!(gal.toe.sec, 1796162400);
    assert_eq!(gal.toc.sec, 1796162400);
    assert_eq!(gal.svh, 0);
    assert_eq!(gal.code, 517);
    close(gal.a, 29600236.950444289, 1e-6, "GAL A");
    close(gal.f0, -5.28594828211e-5, 1e-13, "GAL f0");
    close(gal.f1, -2.00373051484e-12, 1e-19, "GAL f1");
    close(gal.tgd[0], -4.65661287308e-10, 1e-16, "GAL tgd0");
}
