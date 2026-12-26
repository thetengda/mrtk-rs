//! fidelity: upstream SBF BDSRAW(4047) D1 subframe assembly and ephemeris
//! decode. The fixture is the real PRN25 and GEO PRN1 sequences extracted from
//! MALIB_OSS_data_obsnav_240822-1100.sbf.

use mrtk_core::time::Gtime;
use mrtk_rcv::sbf::{input_sbf, Raw};

fn c_e15(v: f64) -> String {
    let s = format!("{v:.15e}");
    let (mantissa, exp) = s.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    format!(
        "{}e{}{:02}",
        mantissa,
        if exp < 0 { "-" } else { "+" },
        exp.abs()
    )
}

fn gpst(t: Gtime) -> f64 {
    t.sec as f64 + t.frac
}

fn oracle_lines(bytes: &[u8]) -> String {
    let mut raw = Raw::default();
    let mut lines = String::new();
    let mut bc = 0usize;
    for &byte in bytes {
        bc += 1;
        let ret = input_sbf(&mut raw, byte);
        if ret == 9 {
            lines.push_str(&format!("bc={bc} ret=9 ion="));
            for (i, v) in raw.ion_cmp.iter().enumerate() {
                lines.push_str(&format!("{}{}", if i == 0 { "" } else { " " }, c_e15(*v)));
            }
            lines.push_str(" utc=");
            for (i, v) in raw.utc_cmp.iter().enumerate() {
                lines.push_str(&format!("{}{}", if i == 0 { "" } else { " " }, c_e15(*v)));
            }
            lines.push('\n');
        }
        if ret == 2 {
            let e = raw.nav_eph[(raw.ephsat - 1) as usize];
            lines.push_str(&format!(
                "bc={bc} ret=2 sat={} set={} iode={} iodc={} svh={} sva={} week={} toe={:.12} toc={:.12} ttr={:.12} A={:.12} e={} i0={} OMG0={} omg={} M0={} deln={} OMGd={} idot={} crc={} crs={} cuc={} cus={} cic={} cis={} af0={} af1={} af2={} tgd0={} tgd1={} flag={} code={} fit={:.1} type={}\n",
                e.sat,
                raw.ephset,
                e.iode,
                e.iodc,
                e.svh,
                e.sva,
                e.week,
                gpst(e.toe),
                gpst(e.toc),
                gpst(e.ttr),
                e.a,
                c_e15(e.e),
                c_e15(e.i0),
                c_e15(e.omg0),
                c_e15(e.omg),
                c_e15(e.m0),
                c_e15(e.deln),
                c_e15(e.omgd),
                c_e15(e.idot),
                c_e15(e.crc),
                c_e15(e.crs),
                c_e15(e.cuc),
                c_e15(e.cus),
                c_e15(e.cic),
                c_e15(e.cis),
                c_e15(e.f0),
                c_e15(e.f1),
                c_e15(e.f2),
                c_e15(e.tgd[0]),
                c_e15(e.tgd[1]),
                e.flag,
                e.code,
                e.fit,
                e.type_
            ));
        }
    }
    lines
}

#[test]
fn sbf_bdsraw_d1_ephemeris_matches_b9bf_oracle() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/sbf_bdsraw165_frames.sbf"
    ))
    .unwrap();
    let oracle = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/sbf_bdsraw165_b9bf_oracle.txt"
    ))
    .unwrap();
    assert_eq!(oracle_lines(&bytes), oracle);
}

#[test]
fn sbf_bdsraw_d2_geo_ephemeris_matches_b9bf_oracle() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/sbf_bdsraw141_frames.sbf"
    ))
    .unwrap();
    let oracle = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/sbf_bdsraw141_b9bf_oracle.txt"
    ))
    .unwrap();
    assert_eq!(oracle_lines(&bytes), oracle);
}

#[test]
fn input_rawf_sbf_honors_upstream_scan_limit_and_frame_boundaries() {
    /* upstream input_sbff returns 0 after the 4097th non-sync byte and also
    returns decode_sbf's 0 at each non-output frame boundary; it is not a
    transparent byte pump to the first ephemeris event. */
    let valid = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/sbf_bdsraw141_frames.sbf"
    ))
    .unwrap();
    let mut bytes = vec![0u8; 4097];
    bytes.extend_from_slice(&valid);
    let mut cur = std::io::Cursor::new(bytes);
    let mut raw = Raw::default();
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_SEPT, &mut cur),
        0
    );
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_SEPT, &mut cur),
        0
    );
    let mut first = 0;
    for _ in 0..300 {
        first = mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_SEPT, &mut cur);
        if first != 0 {
            break;
        }
    }
    assert_eq!(first, 2);
}
