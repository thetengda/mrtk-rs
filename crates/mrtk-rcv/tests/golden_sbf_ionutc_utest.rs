//! Source-derived SBF GPS/QZSS raw-C/A LNAV page-18 behavioral lane for
//! upstream `develop @ b9bf8206` `decode_frame_ion/decode_frame_utc` and
//! `mrtk_rcv_septentrio.c` `decode_ionutc`. Oracles are single-block fixtures
//! extracted from the in-repo MALIB OSS capture and verified with upstream C.

use mrtk_rcv::sbf::{input_sbf, Raw};

fn feed_file(path: &str) -> (i32, Raw) {
    let bytes = std::fs::read(format!("{}/tests/data/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut raw = Raw::default();
    let mut ret = 0;
    for &b in &bytes {
        ret = input_sbf(&mut raw, b);
    }
    (ret, raw)
}

#[test]
fn gpsrawca_page18_decodes_ionosphere_and_utc() {
    let (ret, raw) = feed_file("sbf_gpsrawca_page18.sbf");
    assert_eq!(ret, 9);
    assert_eq!(
        raw.ion_gps,
        [
            2.421438694000244e-8,
            1.4901161193847656e-8,
            -1.1920928955078125e-7,
            -5.960464477539063e-8,
            1.3312e5,
            4.9152e4,
            -2.62144e5,
            4.58752e5,
        ]
    );
    assert_eq!(raw.utc_gps[0], 3.725290298461914e-9);
    assert_eq!(raw.utc_gps[1], 9.769962616701378e-15);
    assert_eq!(raw.utc_gps[2], 5.89824e5);
    assert_eq!(raw.utc_gps[3], 2328.0);
    assert_eq!(raw.utc_gps[4], 18.0);
    assert_eq!(raw.utc_gps[5], 2209.0);
    assert_eq!(raw.utc_gps[6], 7.0);
    assert_eq!(raw.utc_gps[7], 18.0);
}

#[test]
fn qzsrawca_page18_decodes_qzss_ionosphere_and_utc() {
    let (ret, raw) = feed_file("sbf_qzsrawca_page18.sbf");
    assert_eq!(ret, 9);
    assert_eq!(
        raw.ion_qzs,
        [
            2.2351741790771484e-8,
            -5.21540641784668e-8,
            -2.980232238769531e-7,
            5.960464477539063e-8,
            1.536e5,
            3.76832e5,
            1.507328e6,
            2.752512e6,
        ]
    );
    assert_eq!(raw.utc_qzs[0], -4.6566128730773926e-9);
    assert_eq!(raw.utc_qzs[1], 0.0);
    assert_eq!(raw.utc_qzs[2], 8192.0);
    assert_eq!(raw.utc_qzs[3], 2329.0);
    assert_eq!(raw.utc_qzs[4], 18.0);
    assert_eq!(raw.utc_qzs[5], 2210.0);
    assert_eq!(raw.utc_qzs[6], 7.0);
    assert_eq!(raw.utc_qzs[7], 18.0);
}
