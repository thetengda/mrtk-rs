//! fidelity: realtime input_bnx 0x7f-05 observation and decoded-navigation
//! lanes against the upstream C decoder on the aligned day-349 NetR9 stream.
//! The hard-coded first-epoch values below are the upstream C oracle printed
//! with NFREQ=NEXOBS=5 and the CLAS semantic signal plan.

use mrtk_rcv::sbf::Raw;
use mrtk_rcv::{input_raw, STRFMT_BINEX};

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

fn gpst(t: mrtk_core::time::Gtime) -> f64 {
    t.sec as f64 + t.frac
}

fn semantic_raw() -> Raw {
    let mut raw = Raw::default();
    let mut plan = mrtk_io::sigplan::SigPlan::default_layout();
    mrtk_io::sigplan::apply_claslib_ppprtk_obsdef(&mut plan);
    raw.sigplan.freq_num = plan.freq_num;
    raw.sigplan.set = plan.set;
    raw.sigplan_qzs_l1_claslib = plan.qzs_l1_claslib;
    raw
}

fn data_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../upstream_replay/work349/0627349AB.bnx")
}

#[test]
fn binex_stream_first_epoch_matches_upstream_c_oracle() {
    let data = std::fs::read(data_path()).unwrap();
    let mut raw = semantic_raw();
    let mut first = None;
    for &b in &data {
        if input_raw(&mut raw, STRFMT_BINEX, b) == 1 {
            first = Some((raw.time, raw.obs.n, raw.obs.data[..raw.obs.n].to_vec()));
            break;
        }
    }
    let (time, n, obs) = first.expect("first BINEX epoch");
    assert_eq!(time.sec, 1_576_368_022);
    assert_eq!(n, 26);

    let glo = obs.iter().find(|o| o.sat == 41).unwrap();
    assert_eq!(&glo.code[..2], &[1, 14]);
    assert_eq!(&glo.p[..2], &[22506562.539, 22506563.063]);
    assert_eq!(&glo.l[..2], &[120183806.48501264, 93476300.17983408]);
    assert_eq!(&glo.snr[..2], &[43200, 40800]);

    let gps = obs.iter().find(|o| o.sat == 30).unwrap();
    assert_eq!(&gps.code[..3], &[1, 20, 26]);
    assert_eq!(&gps.p[..3], &[22037140.344, 22037147.305, 22037147.395]);
    assert_eq!(
        &gps.l[..3],
        &[115805955.98136649, 90238452.57752433, 86478494.86453764]
    );
    assert_eq!(&gps.snr[..3], &[44600, 36700, 52000]);

    /* qzs_l1_claslib makes slot 0 prefer 1C over 1X, exactly as upstream */
    let qzs = obs.iter().find(|o| o.sat == 102).unwrap();
    assert_eq!(&qzs.code[..3], &[1, 18, 26]);
    for (got, want) in qzs.p[..3]
        .iter()
        .zip([37344975.164, 37344979.355, 37344982.941])
    {
        assert!((got - want).abs() < 1e-6, "qzs pseudorange {got} vs {want}");
    }
    assert_eq!(
        &qzs.l[..3],
        &[196249191.50996014, 152921452.13834447, 146549726.8894066]
    );
    assert_eq!(&qzs.snr[..3], &[40200, 48600, 52200]);
}

#[test]
fn binex_stream_decodes_all_epochs_and_nav_subrecords() {
    let data = std::fs::read(data_path()).unwrap();
    let mut raw = semantic_raw();
    let mut epochs = 0usize;
    let mut nav_messages = 0usize;
    let mut glo_events = Vec::new();
    let mut bc = 0usize;
    for &b in &data {
        bc += 1;
        match input_raw(&mut raw, STRFMT_BINEX, b) {
            1 => epochs += 1,
            2 => {
                nav_messages += 1;
                if (33..=59).contains(&raw.ephsat) {
                    let e = raw.nav_geph[(raw.ephsat - 33) as usize];
                    glo_events.push((bc, raw.ephset, e));
                }
            }
            _ => {}
        }
    }
    assert_eq!(epochs, 7200);
    /* upstream C returns 163 decoded-navigation updates on this stream,
    including 31 GLONASS 0x01-02 records. */
    assert_eq!(nav_messages, 163);
    assert_eq!(glo_events.len(), 31);
    let mut glo_lines = String::new();
    for (bc, set, e) in glo_events.iter().take(3).copied() {
        glo_lines.push_str(&format!(
            "bc={bc} ret=2 glo sat={} set={set} iode={} frq={} svh={} flags={} sva={} age={} toe={:.12} tof={:.12} pos0={:.12} pos1={:.12} pos2={:.12} vel0={} vel1={} vel2={} acc0={} acc1={} acc2={} taun={} gamn={} dtaun={}\n",
            e.sat,
            e.iode,
            e.frq,
            e.svh,
            e.flags,
            e.sva,
            e.age,
            gpst(e.toe),
            gpst(e.tof),
            e.pos[0],
            e.pos[1],
            e.pos[2],
            c_e15(e.vel[0]),
            c_e15(e.vel[1]),
            c_e15(e.vel[2]),
            c_e15(e.acc[0]),
            c_e15(e.acc[1]),
            c_e15(e.acc[2]),
            c_e15(e.taun),
            c_e15(e.gamn),
            c_e15(e.dtaun)
        ));
    }
    let oracle = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/binex_gloeph_b9bf_oracle.txt"
    ))
    .unwrap();
    assert_eq!(glo_lines, oracle);
    assert_eq!(raw.time.sec, 1_576_375_221);

    let mut gps = 0;
    let mut gal = 0;
    let mut qzs = 0;
    for eph in raw.nav_eph.iter().filter(|e| e.sat != 0) {
        match eph.sat {
            1..=32 => gps += 1,
            60..=95 => gal += 1,
            96..=105 => qzs += 1,
            _ => {}
        }
    }
    assert_eq!((gps, gal, qzs), (11, 20, 4));
    assert!(raw.nav_eph.iter().any(|e| e.sat == 2 && e.iode == 56));
    assert!(raw.nav_eph.iter().any(|e| e.sat == 96 && e.iode == 5));
    assert!(raw.nav_eph.iter().any(|e| e.sat == 30 && e.iode == 0));
}

#[test]
fn binex_bds_irn_ephemeris_match_b9bf_oracle() {
    let data = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/bnx0507.bin"
    ))
    .unwrap();
    let mut raw = Raw::default();
    let mut events = Vec::new();
    let mut bc = 0usize;
    for &b in &data {
        bc += 1;
        if input_raw(&mut raw, STRFMT_BINEX, b) == 2 {
            events.push((bc, raw.ephset, raw.nav_eph[(raw.ephsat - 1) as usize]));
        }
    }
    let mut lines = String::new();
    for (bc, set, e) in events {
        lines.push_str(&format!(
            "bc={bc} sat={} set={set} iode={} iodc={} svh={} sva={} week={} toe={:.12} toc={:.12} ttr={:.12} A={:.12} e={} i0={} OMG0={} omg={} M0={} deln={} OMGd={} idot={} crc={} crs={} cuc={} cus={} cic={} cis={} af0={} af1={} af2={} tgd0={} tgd1={} flag={} code={} fit={:.1} type={}\n",
            e.sat,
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
    let oracle = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/bnx0507_b9bf_oracle.txt"
    ))
    .unwrap();
    assert_eq!(lines, oracle);
}

#[test]
fn binex_sbas_ephemeris_matches_b9bf_oracle() {
    let data = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/bnx03.bin")).unwrap();
    let mut raw = Raw::default();
    let mut lines = String::new();
    let mut bc = 0usize;
    for &b in &data {
        bc += 1;
        if input_raw(&mut raw, STRFMT_BINEX, b) == 2 {
            let e = raw.nav_seph[0];
            lines.push_str(&format!(
                "bc={bc} sat={} set={} svh={} sva={} t0={:.12} tof={:.12} pos0={:.12} pos1={:.12} pos2={:.12} vel0={} vel1={} vel2={} acc0={} acc1={} acc2={} af0={} af1={}\n",
                e.sat,
                raw.ephset,
                e.svh,
                e.sva,
                gpst(e.t0),
                gpst(e.tof),
                e.pos[0],
                e.pos[1],
                e.pos[2],
                c_e15(e.vel[0]),
                c_e15(e.vel[1]),
                c_e15(e.vel[2]),
                c_e15(e.acc[0]),
                c_e15(e.acc[1]),
                c_e15(e.acc[2]),
                c_e15(e.af0),
                c_e15(e.af1)
            ));
        }
    }
    let oracle = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/bnx03_b9bf_oracle.txt"
    ))
    .unwrap();
    assert_eq!(lines, oracle);
}

#[test]
fn input_rawf_binex_honors_upstream_sync_scan_limit_and_event() {
    /* upstream input_bnxf is frame-oriented like input_ubxf: the 4097th
    non-sync byte returns 0, and the next call resumes scanning. */
    let valid =
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/bnx03.bin")).unwrap();
    let mut bytes = vec![0u8; 4097];
    bytes.extend_from_slice(&valid);
    let mut cur = std::io::Cursor::new(bytes);
    let mut raw = Raw::default();
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_BINEX, &mut cur),
        0
    );
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_BINEX, &mut cur),
        2
    );
}

#[test]
fn input_rawf_binex_reads_valid_file_to_eof() {
    let valid =
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/bnx03.bin")).unwrap();
    let mut cur = std::io::Cursor::new(valid);
    let mut raw = Raw::default();
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_BINEX, &mut cur),
        2
    );
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_BINEX, &mut cur),
        -2
    );
}
