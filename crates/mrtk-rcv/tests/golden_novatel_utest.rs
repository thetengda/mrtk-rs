//! Source-derived NovAtel OEM3/OEM4 behavioral lanes for upstream
//! `develop @ b9bf8206` `src/data/rcv/mrtk_rcv_novatel.c`: canonical obs-code
//! indices, signal-plan slot placement, measurement decode, OEM3/OEM4
//! navigation messages, and ionosphere/UTC tables. There is no separate upstream utest
//! binary for these decoder slices.

use mrtk_core::time::Gtime;
use mrtk_rcv::novatel::*;
use mrtk_rcv::sbf::Raw;

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB88320
            } else {
                crc >> 1
            };
        }
    }
    crc
}

fn track_stat(satsys: u32, sigtype: u32) -> u32 {
    (1 << 10) | (1 << 11) | (1 << 12) | ((satsys & 7) << 16) | ((sigtype & 0x1F) << 21)
}

fn range_record(prn: u8, satsys: u32, sigtype: u32) -> [u8; 24] {
    let mut r = [0u8; 24];
    r[..4].copy_from_slice(&track_stat(satsys, sigtype).to_le_bytes());
    let psr_field = (1_000_000.0f64 * 2048.0) as u32;
    r[7..11].copy_from_slice(&psr_field.to_le_bytes());
    r[17] = prn;
    r
}

fn rangecmp_frame(week: u16, tow_ms: u32, records: &[[u8; 24]]) -> Vec<u8> {
    let payload_len = 4 + records.len() * 24;
    let len = OEM4HLEN + payload_len;
    let mut frame = vec![0u8; len + 4];
    frame[0] = 0xAA;
    frame[1] = 0x44;
    frame[2] = 0x12;
    frame[4..6].copy_from_slice(&140u16.to_le_bytes());
    frame[8..10].copy_from_slice(&(payload_len as u16).to_le_bytes());
    frame[13] = 0;
    frame[14..16].copy_from_slice(&week.to_le_bytes());
    frame[16..20].copy_from_slice(&tow_ms.to_le_bytes());
    frame[OEM4HLEN..OEM4HLEN + 4].copy_from_slice(&(records.len() as u32).to_le_bytes());
    for (i, rec) in records.iter().enumerate() {
        let p = OEM4HLEN + 4 + i * 24;
        frame[p..p + 24].copy_from_slice(rec);
    }
    let crc = crc32(&frame[..len]);
    frame[len..len + 4].copy_from_slice(&crc.to_le_bytes());
    frame
}

fn feed_oem4(raw: &mut Raw, frame: &[u8]) -> i32 {
    let mut ret = 0;
    for &b in frame {
        ret = input_oem4(raw, b);
    }
    ret
}

fn feed_oem3(raw: &mut Raw, frame: &[u8]) -> i32 {
    let mut ret = 0;
    for &b in frame {
        ret = input_oem3(raw, b);
    }
    ret
}

fn corpus(path: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/data/corpus/{path}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn format_raw_obs(ret: i32, raw: &Raw) -> String {
    let mut out = format!(
        "ret={} n={} time={} {:.12}\n",
        ret, raw.obs.n, raw.time.sec, raw.time.frac
    );
    for obs in &raw.obs.data[..raw.obs.n] {
        out.push_str(&format!("sat={}", obs.sat));
        for slot in 0..mrtk_rtcm::msm::NFREQ + mrtk_rtcm::msm::NEXOBS {
            if obs.code[slot] != 0 || obs.p[slot] != 0.0 || obs.l[slot] != 0.0 {
                out.push_str(&format!(
                    " j{slot}:c{}:P{:.6}:L{:.6}:D{:.6}:S{}:I{}",
                    obs.code[slot],
                    obs.p[slot],
                    obs.l[slot],
                    obs.d[slot],
                    obs.snr[slot],
                    obs.lli[slot]
                ));
            }
        }
        out.push('\n');
    }
    out
}

#[test]
fn canonical_obs_code_indices_match_upstream_foundation_table() {
    assert_eq!(CODE_L1C, 1);
    assert_eq!(CODE_L1P, 2);
    assert_eq!(CODE_L1L, 8);
    assert_eq!(CODE_L1B, 11);
    assert_eq!(CODE_L1Z, 13);
    assert_eq!(CODE_L2C, 14);
    assert_eq!(CODE_L2S, 16);
    assert_eq!(CODE_L2X, 18);
    assert_eq!(CODE_L2P, 19);
    assert_eq!(CODE_L2W, 20);
    assert_eq!(CODE_L5I, 24);
    assert_eq!(CODE_L5Q, 25);
    assert_eq!(CODE_L7I, 27);
    assert_eq!(CODE_L7Q, 28);
    assert_eq!(CODE_L6B, 31);
    assert_eq!(CODE_L6C, 32);
    assert_eq!(CODE_L6L, 36);
    assert_eq!(CODE_L8Q, 38);
    assert_eq!(CODE_L2I, 40);
    assert_eq!(CODE_L6I, 42);
    assert_eq!(CODE_L3Q, 45);
    assert_eq!(CODE_L5A, 49);
    assert_eq!(CODE_L5P, 58);
    assert_eq!(CODE_L7D, 61);
}

#[test]
fn rangecmp_uses_signal_plan_slots_extended_slots_and_header_time() {
    let (week, _) = mrtk_rtcm::ephdec::timeget().utc2gpst().time2gpst();
    let week = week as u16;
    let tow_ms = 345_000_000u32;
    let specs = [
        (1u8, 0u32, 17u32, 6usize, 16u8, 1i32), // GPS L2C(M): extended slot
        (193, 5, 17, 2, 16, 96),                // QZS L2C(M): QZS slot 2
        (1, 3, 6, 5, 31, 60),                   // GAL E6B: extended slot
        (1, 4, 0, 0, 40, 106),                  // BDS B1I: slot 0
    ];
    let records: Vec<_> = specs
        .iter()
        .map(|&(prn, satsys, sigtype, _, _, _)| range_record(prn, satsys, sigtype))
        .collect();
    let frame = rangecmp_frame(week, tow_ms, &records);
    let mut raw = Raw::default();

    assert_eq!(feed_oem4(&mut raw, &frame), 1);
    assert_eq!(raw.obs.n, specs.len());
    let expected_time = Gtime::gpst(week as i32, tow_ms as f64 * 0.001);
    assert!(raw.time.timediff(&expected_time).abs() < 1e-9);

    for &(_, _, _, slot, code, sat) in &specs {
        let obs = raw.obs.data[..raw.obs.n]
            .iter()
            .find(|e| e.sat == sat)
            .unwrap_or_else(|| panic!("missing sat {sat}"));
        assert_eq!(obs.code[slot], code, "sat {sat} slot {slot}");
        assert!(obs.p[slot] > 0.0, "sat {sat} pseudorange missing");
        assert_eq!(obs.snr[slot], 20000, "sat {sat} SNR unit scaling");
    }
}

#[test]
fn corpus_rangecmpb_matches_b9bf_oracle_at_display_precision() {
    let frame = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/corpus/oem4/140"
    ))
    .unwrap();
    let mut raw = Raw::default();
    let mut ret = 0;
    for b in frame {
        ret = input_oem4(&mut raw, b);
    }

    assert_eq!(
        format_raw_obs(ret, &raw),
        include_str!("data/novatel_oem4_140_b9bf_oracle.txt")
    );
}

#[test]
fn corpus_rgeb_matches_b9bf_oracle_at_display_precision() {
    let frame = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/corpus/oem3/32"
    ))
    .unwrap();
    let mut raw = Raw::default();
    let mut ret = 0;
    for b in frame {
        ret = input_oem3(&mut raw, b);
    }

    assert_eq!(
        format_raw_obs(ret, &raw),
        include_str!("data/novatel_oem3_rgeb_32_b9bf_oracle.txt")
    );
}

#[test]
fn corpus_repb_decodes_gps_lnav_ephemeris() {
    let frame = corpus("oem3/14");
    let mut raw = Raw::default();
    assert_eq!(feed_oem3(&mut raw, &frame), 2);
    assert_eq!(raw.ephsat, 14);
    let eph = raw.nav_eph[13];
    assert_eq!(eph.sat, 14);
    assert_eq!(eph.iode, 46);
    assert_eq!(eph.iodc, 46);
    assert_eq!(eph.week, 1526);
    assert_eq!(eph.toes, 482400.0);
    assert_eq!(eph.toe.sec, 1239372000);
    assert_eq!(eph.toc.sec, 1239372000);
    assert_eq!(eph.ttr.sec, 1239369966);
    assert!((eph.a - 26559537.524385616).abs() < 1e-5);
    assert!((eph.e - 0.004358303151).abs() < 1e-12);
    assert!((eph.m0 - 0.035531155352).abs() < 1e-12);
    assert!((eph.omg0 - 2.611025922133).abs() < 1e-12);
    assert!((eph.i0 - 0.988654637891).abs() < 1e-12);
    assert!((eph.crc - 260.875).abs() < 1e-9);
    assert!((eph.crs + 126.8125).abs() < 1e-9);
    assert!((eph.f0 + 1.279269345105e-4).abs() < 1e-15);
    assert!((eph.f1 - 5.684341886081e-12).abs() < 1e-18);
    assert!((eph.tgd[0] + 9.313225746155e-9).abs() < 1e-18);
    assert_eq!(eph.sva, 0);
    assert_eq!(eph.svh, 0);
    assert_eq!(eph.flag, 0);
    assert_eq!(eph.code, 1);
    assert_eq!(eph.fit, 4.0);
}

#[test]
fn corpus_ionb_utcb_decode_gps_ionosphere_and_utc() {
    let mut raw = Raw::default();
    assert_eq!(feed_oem3(&mut raw, &corpus("oem3/16")), 9);
    assert_eq!(
        raw.ion_gps,
        [
            1.1175870895385742e-8,
            1.4901161193847655e-8,
            -5.9604644775390605e-8,
            -5.9604644775390605e-8,
            8.8064e4,
            1.6384e4,
            -1.96608e5,
            -1.31072e5,
        ]
    );

    let mut raw = Raw::default();
    assert_eq!(feed_oem3(&mut raw, &corpus("oem3/17")), 9);
    assert_eq!(raw.utc_gps[0], 9.3132257461547852e-10);
    assert_eq!(raw.utc_gps[1], -3.5527136788005017e-15);
    assert_eq!(raw.utc_gps[2], 49152.0);
    assert_eq!(raw.utc_gps[3], 1527.0);
    assert_eq!(raw.utc_gps[4], 15.0);
}

#[test]
fn frmb_valid_sbas_frame_decodes_after_nbit_prn_repair() {
    let mut frame = corpus("oem3/54");
    frame[12 + 12..12 + 16].copy_from_slice(&120u32.to_le_bytes());
    frame[12 + 20..12 + 24].copy_from_slice(&250u32.to_le_bytes());
    let n = frame.len();
    frame[n - 1] = 0;
    frame[n - 1] = frame.iter().fold(0u8, |acc, b| acc ^ b);

    let mut raw = Raw::default();
    assert_eq!(feed_oem3(&mut raw, &frame), 3);
    assert_eq!(raw.sbs_week, 1526);
    assert_eq!(raw.sbs_tow, 487380);
    assert_eq!(raw.sbs_prn, 120);
    assert_eq!(
        raw.sbs_msg[..8],
        [0x8B, 0x07, 0xD8, 0x4D, 0x85, 0x61, 0x61, 0x07]
    );
    assert_eq!(&raw.sbs_msg[27..], &[0xDD, 0xE2]);
}

#[test]
fn synthetic_rged_matches_b9bf_oracle_at_display_precision() {
    let frame = corpus("oem3/65");
    let mut raw = Raw::default();
    let ret = feed_oem3(&mut raw, &frame);

    assert_eq!(
        format_raw_obs(ret, &raw),
        include_str!("data/novatel_oem3_rged_65_b9bf_oracle.txt")
    );
}

#[test]
fn corpus_rawephemb_decodes_gps_lnav_ephemeris() {
    let frame = corpus("oem4/41");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 2);
    assert_eq!(raw.ephsat, 11);
    let eph = raw.nav_eph[10];
    assert_eq!(eph.sat, 11);
    assert_eq!(eph.iode, 110);
    assert_eq!(eph.iodc, 110);
    assert_eq!(eph.week, 1562);
    assert_eq!(eph.toes, 518400.0);
    assert_eq!(eph.toe.sec, 1261180800);
    assert_eq!(eph.toc.sec, 1261180800);
    assert_eq!(eph.ttr.sec, 1261177626);
    assert!((eph.a - 26560648.272626232).abs() < 1e-5);
    assert!((eph.e - 0.010375080165).abs() < 1e-12);
    assert!((eph.m0 + 0.643248850857).abs() < 1e-12);
    assert!((eph.omg0 - 2.024775197706).abs() < 1e-12);
    assert!((eph.i0 - 0.888351668373).abs() < 1e-12);
    assert!((eph.crc - 254.3125).abs() < 1e-9);
    assert_eq!(eph.crs, 2.5);
    assert!((eph.f0 + 3.499211743474e-5).abs() < 1e-15);
    assert!((eph.f1 + 2.046363078989e-12).abs() < 1e-18);
    assert!((eph.tgd[0] + 1.164153218269e-8).abs() < 1e-18);
    assert_eq!(eph.sva, 0);
    assert_eq!(eph.svh, 0);
    assert_eq!(eph.flag, 0);
    assert_eq!(eph.code, 1);
    assert_eq!(eph.fit, 4.0);
}

#[test]
fn corpus_rawwaasframeb_decodes_sbas_message() {
    let frame = corpus("oem4/287");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 3);
    assert_eq!(raw.sbs_week, 1562);
    assert_eq!(raw.sbs_tow, 515219);
    assert_eq!(raw.sbs_prn, 129);
    assert_eq!(
        raw.sbs_msg[..12],
        [0xC6, 0x6A, 0x0C, 0x3B, 0xE1, 0xBF, 0x05, 0xF0, 0x2F, 0x81, 0x5C, 0x08]
    );
    assert_eq!(&raw.sbs_msg[26..], &[0x37, 0xE0, 0x00]);
}

#[test]
fn corpus_gloephemerisb_decodes_glonass_ephemeris() {
    let frame = corpus("oem4/723");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 2);
    assert_eq!(raw.ephsat, 46);
    let geph = raw.nav_geph[13];
    assert_eq!(geph.sat, 46);
    assert_eq!(geph.frq, -7);
    assert_eq!(geph.iode, 9);
    assert_eq!(geph.svh, 0);
    assert_eq!(geph.sva, 4);
    assert_eq!(geph.age, 0);
    assert_eq!(geph.flags, 179);
    assert_eq!(geph.toe.sec, 1261178115);
    assert_eq!(geph.tof.sec, 1261177605);
    assert_eq!(geph.pos[0], -14556442.3828125);
    assert_eq!(geph.pos[1], 18190206.0546875);
    assert_eq!(geph.pos[2], 10285083.0078125);
    assert!((geph.vel[0] + 964.970588684082).abs() < 1e-11);
    assert!((geph.vel[1] - 1051.365852355957).abs() < 1e-11);
    assert!((geph.vel[2] + 3229.050636291504).abs() < 1e-11);
    assert_eq!(geph.acc[0], 9.313225746154785e-7);
    assert_eq!(geph.acc[1], -9.313225746154785e-7);
    assert_eq!(geph.acc[2], -9.313225746154785e-7);
    assert_eq!(geph.taun, 1.30841508507728577e-5);
    assert_eq!(geph.gamn, 1.81898940354585648e-12);
    assert_eq!(geph.dtaun, 1.21071934700012207e-8);
}

#[test]
fn synthetic_ionutcb_decodes_gps_ionosphere_and_utc() {
    let frame = corpus("oem4/8");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 9);
    assert_eq!(
        raw.ion_gps,
        [1.0e-8, 2.0e-8, -3.0e-8, 4.0e-8, 5.0e4, 6.0e4, -7.0e4, 8.0e4]
    );
    assert_eq!(
        raw.utc_gps,
        [1.25e-10, -2.5e-12, 518400.0, 1562.0, 18.0, 1563.0, 4.0, 19.0]
    );
}

#[test]
fn synthetic_gpsephemb_decodes_gps_ephemeris() {
    let frame = corpus("oem4/7");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 2);
    assert_eq!(raw.ephsat, 11);
    let eph = raw.nav_eph[10];
    assert_eq!(eph.sat, 11);
    assert_eq!(eph.type_, 0);
    assert_eq!(eph.iode, 110);
    assert_eq!(eph.iodc, 110);
    assert_eq!(eph.week, 1562);
    assert_eq!(eph.toes, 518400.0);
    assert_eq!(eph.toe.sec, 1261180800);
    assert_eq!(eph.toc.sec, 1261180800);
    assert_eq!(eph.ttr.sec, 1261177620);
    assert!((eph.a - 26560648.272626232).abs() < 1e-5);
    assert!((eph.e - 0.010375080165).abs() < 1e-12);
    assert!((eph.m0 + 0.643248850857).abs() < 1e-12);
    assert!((eph.omg0 - 2.024775197706).abs() < 1e-12);
    assert!((eph.i0 - 0.888351668373).abs() < 1e-12);
    assert!((eph.crc - 254.3125).abs() < 1e-9);
    assert_eq!(eph.crs, 2.5);
    assert!((eph.f0 + 3.499211743474e-5).abs() < 1e-15);
    assert!((eph.f1 + 2.046363078989e-12).abs() < 1e-18);
    assert!((eph.tgd[0] + 1.164153218269e-8).abs() < 1e-18);
    assert_eq!(eph.sva, 0);
    assert_eq!(eph.svh, 0);
    assert_eq!(eph.code, 1);
    assert_eq!(eph.fit, 0.0);
}

#[test]
fn gloephemerisb_crash_corpus_never_panics() {
    for seed in ["crash_gloeph_flags_a", "crash_gloeph_flags_b"] {
        let frame = corpus(&format!("oem4/{seed}"));
        let mut raw = Raw::default();
        for &b in &frame {
            let _ = input_oem4(&mut raw, b);
        }
    }
}

#[test]
fn synthetic_rangeb_matches_b9bf_oracle_at_display_precision() {
    let frame = corpus("oem4/43");
    let mut raw = Raw::default();
    let ret = feed_oem4(&mut raw, &frame);

    assert_eq!(
        format_raw_obs(ret, &raw),
        include_str!("data/novatel_oem4_range_43_b9bf_oracle.txt")
    );
}

#[test]
fn synthetic_qzssrawephemb_decodes_qzss_lnav_ephemeris() {
    let frame = corpus("oem4/1331");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 2);
    assert_eq!(raw.ephsat, 96);
    let eph = raw.nav_eph[95];
    assert_eq!(eph.sat, 96);
    assert_eq!(eph.iode, 110);
    assert_eq!(eph.iodc, 110);
    assert_eq!(eph.week, 1562);
    assert_eq!(eph.toes, 518400.0);
    assert_eq!(eph.toe.sec, 1261180800);
    assert_eq!(eph.ttr.sec, 1261177626);
    assert!((eph.a - 26560648.272626232).abs() < 1e-5);
    assert_eq!(eph.code, 1);
    assert_eq!(eph.fit, 4.0);
}

#[test]
fn synthetic_qzssionutcb_decodes_qzss_ionosphere_and_utc() {
    let frame = corpus("oem4/1347");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 9);
    assert_eq!(
        raw.ion_qzs,
        [1.0e-8, 2.0e-8, -3.0e-8, 4.0e-8, 5.0e4, 6.0e4, -7.0e4, 8.0e4]
    );
    assert_eq!(raw.utc_qzs[0], 1.25e-10);
    assert_eq!(raw.utc_qzs[1], -2.5e-12);
    assert_eq!(raw.utc_qzs[2], 518400.0);
    assert_eq!(raw.utc_qzs[3], 1562.0);
    assert_eq!(raw.utc_qzs[4], 18.0);
    assert_eq!(raw.utc_qzs[5], 0.0);
}

#[test]
fn synthetic_qzssephemerisb_decodes_qzss_ephemeris() {
    let frame = corpus("oem4/1336");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 2);
    assert_eq!(raw.ephsat, 96);
    let eph = raw.nav_eph[95];
    assert_eq!(eph.sat, 96);
    assert_eq!(eph.type_, 0);
    assert_eq!(eph.iode, 110);
    assert_eq!(eph.iodc, 110);
    assert_eq!(eph.week, 1562);
    assert_eq!(eph.toes, 518400.0);
    assert_eq!(eph.toe.sec, 1261180800);
    assert_eq!(eph.toc.sec, 1261180800);
    assert_eq!(eph.ttr.sec, 1261177620);
    assert!((eph.a - 26560648.272626232).abs() < 1e-5);
    assert!((eph.e - 0.010375080165).abs() < 1e-12);
    assert_eq!(eph.sva, 0);
    assert_eq!(eph.svh, 0);
    assert_eq!(eph.code, 2);
    assert_eq!(eph.flag, 1);
    assert_eq!(eph.fit, 4.0);
}

#[test]
fn synthetic_qzssrawsubframe_sequence_decodes_ephemeris_ionosphere_and_utc() {
    let frame = corpus("oem4/1330");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 9);
    assert_eq!(raw.ephsat, 96);
    let eph = raw.nav_eph[95];
    assert_eq!(eph.sat, 96);
    assert_eq!(eph.iode, 110);
    assert_eq!(eph.iodc, 110);
    assert_eq!(eph.week, 1562);
    assert_eq!(eph.toes, 518400.0);
    assert_eq!(eph.toe.sec, 1261180800);
    assert_eq!(
        raw.ion_qzs,
        [
            2.2351741790771484e-8,
            -5.21540641784668e-8,
            -2.980232238769531e-7,
            5.960464477539063e-8,
            153600.0,
            376832.0,
            1507328.0,
            2752512.0,
        ]
    );
    assert_eq!(raw.utc_qzs[0], -4.6566128730773926e-9);
    assert_eq!(raw.utc_qzs[1], 0.0);
    assert_eq!(raw.utc_qzs[2], 8192.0);
    assert_eq!(raw.utc_qzs[3], 1561.0);
    assert_eq!(raw.utc_qzs[4], 18.0);
    assert_eq!(raw.utc_qzs[5], 1442.0);
    assert_eq!(raw.utc_qzs[6], 7.0);
    assert_eq!(raw.utc_qzs[7], 18.0);
}

fn assert_gal_core(eph: &mrtk_nav::eph::Eph) {
    assert_eq!(eph.sat, 70);
    assert_eq!(eph.week, 1562);
    assert_eq!(eph.toes, 518400.0);
    assert_eq!(eph.a, 26560623.689999997616);
    assert_eq!(eph.e, 0.0123);
    assert_eq!(eph.m0, -0.62);
    assert_eq!(eph.deln, 4.5e-9);
    assert_eq!(eph.omg0, 2.024);
    assert_eq!(eph.i0, 0.888);
    assert_eq!(eph.omg, 0.77);
    assert_eq!(eph.omgd, -9.1e-9);
    assert_eq!(eph.idot, 3e-8);
    assert_eq!(eph.crc, 254.5);
    assert_eq!(eph.crs, 2.5);
    assert_eq!(eph.cuc, 2.8e-7);
    assert_eq!(eph.cus, 4.4e-6);
    assert_eq!(eph.cic, 7.6e-8);
    assert_eq!(eph.cis, 1.65e-7);
    assert_eq!(eph.tgd[0], 1.1e-9);
    assert_eq!(eph.tgd[1], 2.2e-9);
}

#[test]
fn synthetic_galephemerisb_decodes_fnav_ephemeris_bank() {
    let frame = corpus("oem4/1122");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 2);
    assert_eq!(raw.ephsat, 70);
    assert_eq!(raw.ephset, 1);
    let eph = raw.nav_eph[69 + 231];
    assert_gal_core(&eph);
    assert_eq!(eph.type_, 1);
    assert_eq!(eph.iode, 77);
    assert_eq!(eph.iodc, 77);
    assert_eq!(eph.f0, -3.4e-5);
    assert_eq!(eph.f1, -2e-12);
    assert_eq!(eph.f2, 1e-15);
    assert_eq!(eph.sva, 42);
    assert_eq!(eph.svh, 483);
    assert_eq!(eph.code, 258);
}

#[test]
fn synthetic_galinavephemerisb_decodes_inav_ephemeris() {
    let frame = corpus("oem4/1309");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 2);
    assert_eq!(raw.ephsat, 70);
    assert_eq!(raw.ephset, 0);
    let eph = raw.nav_eph[69];
    assert_gal_core(&eph);
    assert_eq!(eph.type_, 0);
    assert_eq!(eph.iode, 66);
    assert_eq!(eph.iodc, 66);
    assert_eq!(eph.f0, -4.4e-5);
    assert_eq!(eph.f1, -3e-12);
    assert_eq!(eph.f2, 2e-15);
    assert_eq!(eph.sva, 43);
    assert_eq!(eph.svh, 59);
    /* fidelity: 513 is upstream's actual C-precedence result, not the
    parenthesized data-source mask a reader might expect */
    assert_eq!(eph.code, 513);
}

#[test]
fn repeated_galinavephemerisb_keeps_upstream_bank_compare_asymmetry() {
    let frame = corpus("oem4/1309");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 2);
    /* upstream compares the empty F/NAV bank but writes I/NAV, so the repeated
    unchanged message still returns 2; verified directly with the C harness */
    assert_eq!(feed_oem4(&mut raw, &frame), 2);
}

#[test]
fn synthetic_galclockb_decodes_galileo_utc() {
    let frame = corpus("oem4/1121");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 9);
    assert_eq!(
        raw.utc_gal,
        [1.25e-8, 2.5e-13, 589824.0, 2328.0, 18.0, 2209.0, 7.0, 19.0]
    );
}

#[test]
fn synthetic_galionob_decodes_galileo_ionosphere() {
    let frame = corpus("oem4/1127");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 9);
    assert_eq!(raw.ion_gal, [35.0, -10.0, 0.0, 0.0]);
}

fn assert_medium_core(eph: &mrtk_nav::eph::Eph) {
    assert_eq!(eph.toes, 518400.0);
    assert_eq!(eph.a, 26560623.689999997616);
    assert_eq!(eph.e, 0.0123);
    assert_eq!(eph.m0, -0.62);
    assert_eq!(eph.deln, 4.5e-9);
    assert_eq!(eph.omg0, 2.024);
    assert_eq!(eph.i0, 0.888);
    assert_eq!(eph.omg, 0.77);
    assert_eq!(eph.omgd, -9.1e-9);
    assert_eq!(eph.idot, 3e-8);
    assert_eq!(eph.crc, 254.5);
    assert_eq!(eph.crs, 2.5);
    assert_eq!(eph.cuc, 2.8e-7);
    assert_eq!(eph.cus, 4.4e-6);
    assert_eq!(eph.cic, 7.6e-8);
    assert_eq!(eph.cis, 1.65e-7);
    assert_eq!(eph.f0, -4.4e-5);
    assert_eq!(eph.f1, -3e-12);
    assert_eq!(eph.f2, 2e-15);
    assert_eq!(eph.tgd[0], 1.1e-9);
}

#[test]
fn synthetic_bdsephemerisb_decodes_bds_ephemeris() {
    let frame = corpus("oem4/1696");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 2);
    assert_eq!(raw.ephsat, 116);
    assert_eq!(raw.ephset, 0);
    let eph = raw.nav_eph[115];
    assert_medium_core(&eph);
    assert_eq!(eph.sat, 116);
    assert_eq!(eph.type_, 0);
    assert_eq!(eph.week, 935);
    assert_eq!(eph.iode, 66);
    assert_eq!(eph.iodc, 55);
    assert_eq!(eph.sva, 1);
    assert_eq!(eph.svh, 1);
    assert_eq!(eph.tgd[1], 2.2e-9);
    assert_eq!(eph.toe.sec, 1702080014);
    assert_eq!(eph.toc.sec, 1702080014);
}

#[test]
fn synthetic_navicephemerisb_decodes_navic_ephemeris() {
    let frame = corpus("oem4/2123");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 2);
    assert_eq!(raw.ephsat, 170);
    assert_eq!(raw.ephset, 0);
    let eph = raw.nav_eph[169];
    assert_medium_core(&eph);
    assert_eq!(eph.sat, 170);
    assert_eq!(eph.type_, 0);
    assert_eq!(eph.week, 2024);
    assert_eq!(eph.iode, 66);
    assert_eq!(eph.iodc, 66);
    assert_eq!(eph.sva, 7);
    assert_eq!(eph.svh, 2);
    assert_eq!(eph.tgd[1], 0.0);
    assert_eq!(eph.toe.sec, 1540598400);
    assert_eq!(eph.toc.sec, 1540598400);
}

#[test]
fn oem4_accepts_upstream_maxrawlen_sized_frames() {
    let frame = corpus("oem4/range_large_12032");
    let mut raw = Raw::default();
    assert_eq!(feed_oem4(&mut raw, &frame), 1);
    assert_eq!(raw.obs.n, 0);
}

#[test]
fn input_rawf_oem3_honors_upstream_sync_scan_limit_and_event() {
    /* upstream input_oem3f returns 0 after the 4097th non-sync byte instead of
    continuing into the following valid frame. */
    let valid = corpus("oem3/14");
    let mut bytes = vec![0u8; 4097];
    bytes.extend_from_slice(&valid);
    let mut cur = std::io::Cursor::new(bytes);
    let mut raw = Raw::default();
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_OEM3, &mut cur),
        0
    );
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_OEM3, &mut cur),
        2
    );
    assert_eq!(raw.ephsat, 14);
}

#[test]
fn input_rawf_oem4_honors_upstream_sync_scan_limit_and_event() {
    /* upstream input_oem4f shares the same 4096-byte scan limit, then reads
    header, payload, and CRC as one frame-oriented file operation. */
    let valid = corpus("oem4/41");
    let mut bytes = vec![0u8; 4097];
    bytes.extend_from_slice(&valid);
    let mut cur = std::io::Cursor::new(bytes);
    let mut raw = Raw::default();
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_OEM4, &mut cur),
        0
    );
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_OEM4, &mut cur),
        2
    );
    assert_eq!(raw.ephsat, 11);
}
