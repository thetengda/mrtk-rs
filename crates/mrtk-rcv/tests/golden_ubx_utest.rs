//! Source-derived UBX receiver behavioral lanes for upstream
//! `develop @ b9bf8206` `src/data/rcv/mrtk_rcv_ublox.c`. The RXM-RAW oracle is
//! generated from the upstream rcvraw corpus `ubx_20080526.ubx`.

use mrtk_rcv::ubx::{input_ubx, UbxInput};

fn format_obs(inp: &UbxInput) -> String {
    let raw = &inp.raw;
    let mut out = format!(
        "ret=1 n={} time={} {:.12}\n",
        raw.obs.n, raw.time.sec, raw.time.frac
    );
    for e in &raw.obs.data[..raw.obs.n] {
        out.push_str(&format!(
            "sat={} P={:.12} L={:.12} D={:.9} S={} I={} C={} lock={:.6}\n",
            e.sat,
            e.p[0],
            e.l[0],
            e.d[0],
            e.snr[0],
            e.lli[0],
            e.code[0],
            raw.lockt[(e.sat - 1) as usize][0]
        ));
    }
    out
}

fn feed_with_opt(path: &str, opt: &str) -> (Vec<i32>, UbxInput, String) {
    let bytes = std::fs::read(format!("{}/tests/data/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut inp = UbxInput::default();
    inp.opt = opt.to_string();
    let mut rets = Vec::new();
    let mut events = String::new();
    for &b in &bytes {
        let ret = input_ubx(&mut inp, b);
        if ret != 0 {
            rets.push(ret);
        }
        if ret == 1 {
            events.push_str(&format_obs(&inp));
        }
    }
    (rets, inp, events)
}

fn feed(path: &str) -> (Vec<i32>, UbxInput, String) {
    feed_with_opt(path, "")
}

#[test]
fn rxmraw_frames_return_observation_events() {
    let (rets, _inp, _) = feed("ubx_rxmraw_first3.ubx");
    assert_eq!(rets, [1, 1, 1]);
}

#[test]
fn rxmraw_first_three_epochs_match_b9bf_oracle_bitwise_display() {
    let (_, _, events) = feed("ubx_rxmraw_first3.ubx");
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_rxmraw_first3_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn rxmraw_invcp_and_tadj_options_match_b9bf_oracles() {
    for (opt, oracle_name) in [
        ("-INVCP", "ubx_rxmraw_one_invcp_b9bf_oracle.txt"),
        ("-TADJ=1", "ubx_rxmraw_one_tadj1_b9bf_oracle.txt"),
    ] {
        let (_, _, events) = feed_with_opt("ubx_rxmraw_one.ubx", opt);
        let oracle = std::fs::read_to_string(format!(
            "{}/tests/data/{oracle_name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        assert_eq!(events, oracle, "opt {opt}");
    }
}

#[test]
fn rxmrawx_multignss_slots_match_b9bf_oracle() {
    let (rets, inp, _) = feed("ubx_rxmrawx_synthetic.ubx");
    assert_eq!(rets, [1]);
    let raw = &inp.raw;
    let mut events = format!(
        "ret=1 n={} time={} {:.12}\n",
        raw.obs.n, raw.time.sec, raw.time.frac
    );
    for e in &raw.obs.data[..raw.obs.n] {
        events.push_str(&format!("sat={}", e.sat));
        for j in 0..mrtk_rtcm::msm::NFREQ + mrtk_rtcm::msm::NEXOBS {
            if e.code[j] != 0 || e.p[j] != 0.0 || e.l[j] != 0.0 {
                events.push_str(&format!(
                    " j{j}:c{}:P{:.6}:L{:.6}:D{:.6}:S{}:I{}",
                    e.code[j], e.p[j], e.l[j], e.d[j], e.snr[j], e.lli[j]
                ));
            }
        }
        events.push_str(&format!(
            " lock={:.6} half={}\n",
            raw.lockt[(e.sat - 1) as usize][0],
            raw.halfc[(e.sat - 1) as usize][0]
        ));
    }
    events.push_str("glofcn");
    for v in raw.glo_fcn {
        events.push_str(&format!(" {v}"));
    }
    events.push('\n');
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_rxmrawx_synthetic_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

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

fn c_e17(v: f64) -> String {
    let s = format!("{v:.17e}");
    let (mantissa, exp) = s.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    format!(
        "{}e{}{:02}",
        mantissa,
        if exp < 0 { "-" } else { "+" },
        exp.abs()
    )
}

struct TimeGuard;
impl Drop for TimeGuard {
    fn drop(&mut self) {
        mrtk_core::time::timereset();
    }
}

#[test]
fn rxmsfrb_gps_lnav_and_sbas_match_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_sfrb_first.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let _time_guard = TimeGuard;
    mrtk_core::time::timeset(mrtk_core::time::Gtime::gpst(1481, 108000.0).gpst2utc());
    let mut inp = UbxInput::default();
    let mut events = String::new();
    for &b in &bytes {
        let ret = input_ubx(&mut inp, b);
        if ret == 2 {
            let idx = (inp.raw.ephsat - 1) as usize;
            let e = &inp.raw.nav_eph[idx];
            events.push_str(&format!(
                "ret=2 sat={} set={} iode={} iodc={} svh={} sva={} week={} toe={:.12} toc={:.12} af0={} af1={} af2={}\n",
                e.sat,
                inp.raw.ephset,
                e.iode,
                e.iodc,
                e.svh,
                e.sva,
                e.week,
                e.toe.sec as f64 + e.toe.frac,
                e.toc.sec as f64 + e.toc.frac,
                c_e15(e.f0),
                c_e15(e.f1),
                c_e15(e.f2)
            ));
        } else if ret == 3 {
            events.push_str(&format!(
                "ret=3 prn={} week={} tow={} msg=",
                inp.raw.sbs_prn, inp.raw.sbs_week, inp.raw.sbs_tow
            ));
            for v in inp.raw.sbs_msg {
                events.push_str(&format!("{v:02x}"));
            }
            events.push('\n');
        } else if ret == 9 {
            events.push_str("ret=9 ion=");
            for v in inp.raw.ion_gps {
                events.push_str(&format!(" {v:.17e}"));
            }
            events.push_str(" utc=");
            for v in inp.raw.utc_gps {
                events.push_str(&format!(" {v:.17e}"));
            }
            events.push('\n');
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_sfrb_first_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn rxmsfrbx_gps_lnav_matches_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_sfrbx_gps.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &b in &bytes {
        bc += 1;
        let ret = input_ubx(&mut inp, b);
        if ret == 2 {
            let idx = (inp.raw.ephsat - 1) as usize;
            let e = &inp.raw.nav_eph[idx];
            events.push_str(&format!(
                "bc={bc} ret=2 sat={} set={} iode={} iodc={} svh={} sva={} week={} toe={:.12} toc={:.12} af0={} af1={} af2={}\n",
                e.sat,
                inp.raw.ephset,
                e.iode,
                e.iodc,
                e.svh,
                e.sva,
                e.week,
                e.toe.sec as f64 + e.toe.frac,
                e.toc.sec as f64 + e.toc.frac,
                c_e15(e.f0),
                c_e15(e.f1),
                c_e15(e.f2)
            ));
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_sfrbx_gps_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn rxmsfrbx_galileo_inav_matches_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_sfrbx_gal.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &b in &bytes {
        bc += 1;
        let ret = input_ubx(&mut inp, b);
        if ret == 2 {
            let idx = (inp.raw.ephsat - 1) as usize;
            let e = &inp.raw.nav_eph[idx];
            events.push_str(&format!(
                "bc={bc} ret=2 sat={} set={} iode={} iodc={} svh={} sva={} week={} toe={:.12} toc={:.12} af0={} af1={} af2={} code={} type={} ion=",
                e.sat,
                inp.raw.ephset,
                e.iode,
                e.iodc,
                e.svh,
                e.sva,
                e.week,
                e.toe.sec as f64 + e.toe.frac,
                e.toc.sec as f64 + e.toc.frac,
                c_e15(e.f0),
                c_e15(e.f1),
                c_e15(e.f2),
                e.code,
                e.type_
            ));
            for v in inp.raw.ion_gal {
                events.push_str(&format!(" {}", c_e17(v)));
            }
            events.push_str(" utc=");
            for v in inp.raw.utc_gal {
                events.push_str(&format!(" {}", c_e17(v)));
            }
            events.push('\n');
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_sfrbx_gal_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn trksfrbx_galileo_inav_matches_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_trksfrbx_gal.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &b in &bytes {
        bc += 1;
        let ret = input_ubx(&mut inp, b);
        if ret == 2 {
            let idx = (inp.raw.ephsat - 1) as usize;
            let e = &inp.raw.nav_eph[idx];
            events.push_str(&format!(
                "bc={bc} ret=2 sat={} set={} iode={} iodc={} svh={} sva={} week={} toe={:.12} toc={:.12} af0={} af1={} af2={} code={} type={} ion=",
                e.sat,
                inp.raw.ephset,
                e.iode,
                e.iodc,
                e.svh,
                e.sva,
                e.week,
                e.toe.sec as f64 + e.toe.frac,
                e.toc.sec as f64 + e.toc.frac,
                c_e15(e.f0),
                c_e15(e.f1),
                c_e15(e.f2),
                e.code,
                e.type_
            ));
            for v in inp.raw.ion_gal {
                events.push_str(&format!(" {}", c_e17(v)));
            }
            events.push_str(" utc=");
            for v in inp.raw.utc_gal {
                events.push_str(&format!(" {}", c_e17(v)));
            }
            events.push('\n');
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_trksfrbx_gal_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn rxmsfrbx_qzss_lnav_matches_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_sfrbx_qzs.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &b in &bytes {
        bc += 1;
        let ret = input_ubx(&mut inp, b);
        if ret == 2 {
            let idx = (inp.raw.ephsat - 1) as usize;
            let e = &inp.raw.nav_eph[idx];
            events.push_str(&format!(
                "bc={bc} ret=2 sat={} set={} iode={} iodc={} svh={} sva={} week={} toe={:.12} toc={:.12} af0={} af1={} af2={}\n",
                e.sat,
                inp.raw.ephset,
                e.iode,
                e.iodc,
                e.svh,
                e.sva,
                e.week,
                e.toe.sec as f64 + e.toe.frac,
                e.toc.sec as f64 + e.toc.frac,
                c_e15(e.f0),
                c_e15(e.f1),
                c_e15(e.f2)
            ));
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_sfrbx_qzs_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn trksfrbx_gps_lnav_matches_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_trksfrbx_gps.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &b in &bytes {
        bc += 1;
        let ret = input_ubx(&mut inp, b);
        if ret == 2 {
            let idx = (inp.raw.ephsat - 1) as usize;
            let e = &inp.raw.nav_eph[idx];
            events.push_str(&format!(
                "bc={bc} ret=2 sat={} set={} iode={} iodc={} svh={} sva={} week={} toe={:.12} toc={:.12} af0={} af1={} af2={}\n",
                e.sat,
                inp.raw.ephset,
                e.iode,
                e.iodc,
                e.svh,
                e.sva,
                e.week,
                e.toe.sec as f64 + e.toe.frac,
                e.toc.sec as f64 + e.toc.frac,
                c_e15(e.f0),
                c_e15(e.f1),
                c_e15(e.f2)
            ));
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_trksfrbx_gps_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn rxmsfrbx_bds_d1_matches_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_sfrbx_bds.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &b in &bytes {
        bc += 1;
        if input_ubx(&mut inp, b) == 2 {
            let idx = (inp.raw.ephsat - 1) as usize;
            let e = &inp.raw.nav_eph[idx];
            events.push_str(&format!(
                "bc={bc} ret=2 sat={} set={} iode={} iodc={} svh={} sva={} week={} toe={:.12} toc={:.12} ttr={:.12} A={:.12} e={} i0={} OMG0={} omg={} M0={} deln={} OMGd={} idot={} crc={} crs={} cuc={} cus={} cic={} cis={} af0={} af1={} af2={} tgd0={} tgd1={} flag={} type={}\n",
                e.sat,
                inp.raw.ephset,
                e.iode,
                e.iodc,
                e.svh,
                e.sva,
                e.week,
                e.toe.sec as f64 + e.toe.frac,
                e.toc.sec as f64 + e.toc.frac,
                e.ttr.sec as f64 + e.ttr.frac,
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
                e.type_
            ));
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_sfrbx_bds_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn rxmsfrbx_bds_d2_geo_matches_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_sfrbx_bds_d2.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &b in &bytes {
        bc += 1;
        if input_ubx(&mut inp, b) == 2 {
            let idx = (inp.raw.ephsat - 1) as usize;
            let e = &inp.raw.nav_eph[idx];
            events.push_str(&format!(
                "bc={bc} ret=2 sat={} set={} iode={} iodc={} svh={} sva={} week={} toe={:.12} toc={:.12} ttr={:.12} A={:.12} e={} i0={} OMG0={} omg={} M0={} deln={} OMGd={} idot={} crc={} crs={} cuc={} cus={} cic={} cis={} af0={} af1={} af2={} tgd0={} tgd1={} flag={} type={}\n",
                e.sat,
                inp.raw.ephset,
                e.iode,
                e.iodc,
                e.svh,
                e.sva,
                e.week,
                e.toe.sec as f64 + e.toe.frac,
                e.toc.sec as f64 + e.toc.frac,
                e.ttr.sec as f64 + e.ttr.frac,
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
                e.type_
            ));
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_sfrbx_bds_d2_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn trksfrbx_bds_d2_geo_matches_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_trksfrbx_bds_d2.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &b in &bytes {
        bc += 1;
        if input_ubx(&mut inp, b) == 2 {
            let idx = (inp.raw.ephsat - 1) as usize;
            let e = &inp.raw.nav_eph[idx];
            events.push_str(&format!(
                "bc={bc} ret=2 sat={} set={} iode={} iodc={} svh={} sva={} week={} toe={:.12} toc={:.12} ttr={:.12} A={:.12} e={} i0={} OMG0={} omg={} M0={} deln={} OMGd={} idot={} crc={} crs={} cuc={} cus={} cic={} cis={} af0={} af1={} af2={} tgd0={} tgd1={} flag={} type={}\n",
                e.sat,
                inp.raw.ephset,
                e.iode,
                e.iodc,
                e.svh,
                e.sva,
                e.week,
                e.toe.sec as f64 + e.toe.frac,
                e.toc.sec as f64 + e.toc.frac,
                e.ttr.sec as f64 + e.ttr.frac,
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
                e.type_
            ));
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_trksfrbx_bds_d2_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn trksfrbx_bds_d1_matches_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_trksfrbx_bds.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &b in &bytes {
        bc += 1;
        if input_ubx(&mut inp, b) == 2 {
            let idx = (inp.raw.ephsat - 1) as usize;
            let e = &inp.raw.nav_eph[idx];
            events.push_str(&format!(
                "bc={bc} ret=2 sat={} set={} iode={} iodc={} svh={} sva={} week={} toe={:.12} toc={:.12} ttr={:.12} A={:.12} e={} i0={} OMG0={} omg={} M0={} deln={} OMGd={} idot={} crc={} crs={} cuc={} cus={} cic={} cis={} af0={} af1={} af2={} tgd0={} tgd1={} flag={} type={}\n",
                e.sat,
                inp.raw.ephset,
                e.iode,
                e.iodc,
                e.svh,
                e.sva,
                e.week,
                e.toe.sec as f64 + e.toe.frac,
                e.toc.sec as f64 + e.toc.frac,
                e.ttr.sec as f64 + e.ttr.frac,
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
                e.type_
            ));
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_trksfrbx_bds_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn rxmsfrbx_bds_d1_ionutc_matches_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_sfrbx_bds_ionutc.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &b in &bytes {
        bc += 1;
        if input_ubx(&mut inp, b) == 9 {
            events.push_str(&format!("bc={bc} ret=9 ion="));
            for v in inp.raw.ion_cmp {
                events.push_str(&format!(" {}", c_e17(v)));
            }
            events.push_str(" utc=");
            for v in inp.raw.utc_cmp {
                events.push_str(&format!(" {}", c_e17(v)));
            }
            events.push('\n');
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_sfrbx_bds_ionutc_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn rxmsfrbx_glonass_utc_matches_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_sfrbx_glo_utc.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &b in &bytes {
        bc += 1;
        if input_ubx(&mut inp, b) == 9 {
            events.push_str(&format!("bc={bc} ret=9 utc="));
            for v in inp.raw.utc_glo {
                events.push_str(&format!(" {}", c_e17(v)));
            }
            events.push('\n');
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_sfrbx_glo_utc_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn rxmsfrbx_glonass_strings_match_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_sfrbx_glo.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &b in &bytes {
        bc += 1;
        if input_ubx(&mut inp, b) == 2 {
            let prn = (inp.raw.ephsat - 32) as usize;
            let e = &inp.raw.nav_geph[prn - 1];
            events.push_str(&format!(
                "bc={bc} ret=2 sat={} set={} iode={} frq={} svh={} flags={} sva={} age={} toe={:.12} tof={:.12} pos0={:.12} pos1={:.12} pos2={:.12} vel0={} vel1={} vel2={} acc0={} acc1={} acc2={} taun={} gamn={} dtaun={}\n",
                e.sat,
                inp.raw.ephset,
                e.iode,
                e.frq,
                e.svh,
                e.flags,
                e.sva,
                e.age,
                e.toe.sec as f64 + e.toe.frac,
                e.tof.sec as f64 + e.tof.frac,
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
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_sfrbx_glo_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn trksfrbx_glonass_strings_match_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_trksfrbx_glo.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &b in &bytes {
        bc += 1;
        if input_ubx(&mut inp, b) == 2 {
            let prn = (inp.raw.ephsat - 32) as usize;
            let e = &inp.raw.nav_geph[prn - 1];
            events.push_str(&format!(
                "bc={bc} ret=2 sat={} set={} iode={} frq={} svh={} flags={} sva={} age={} toe={:.12} tof={:.12} pos0={:.12} pos1={:.12} pos2={:.12} vel0={} vel1={} vel2={} acc0={} acc1={} acc2={} taun={} gamn={} dtaun={}\n",
                e.sat,
                inp.raw.ephset,
                e.iode,
                e.frq,
                e.svh,
                e.flags,
                e.sva,
                e.age,
                e.toe.sec as f64 + e.toe.frac,
                e.tof.sec as f64 + e.tof.frac,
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
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_trksfrbx_glo_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn rxmsfrbx_sbas_message_matches_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_sfrbx_sbas.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    for &b in &bytes {
        if input_ubx(&mut inp, b) == 3 {
            events.push_str(&format!(
                "ret=3 prn={} week={} tow={} msg=",
                inp.raw.sbs_prn, inp.raw.sbs_week, inp.raw.sbs_tow
            ));
            for v in inp.raw.sbs_msg {
                events.push_str(&format!("{v:02x}"));
            }
            events.push('\n');
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_sfrbx_sbas_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn rxmsfrbx_qzss_l1s_reclassifies_to_sbas_like_b9bf() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_sfrbx_qzsl1s.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    for &b in &bytes {
        if input_ubx(&mut inp, b) == 3 {
            events.push_str(&format!(
                "ret=3 prn={} week={} tow={} msg=",
                inp.raw.sbs_prn, inp.raw.sbs_week, inp.raw.sbs_tow
            ));
            for v in inp.raw.sbs_msg {
                events.push_str(&format!("{v:02x}"));
            }
            events.push('\n');
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_sfrbx_qzsl1s_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn trksfrbx_sbas_upstream_sat_prn_quirk_matches_b9bf() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_trksfrbx_sbas.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut events = String::new();
    for &b in &bytes {
        if input_ubx(&mut inp, b) == 3 {
            events.push_str(&format!(
                "ret=3 prn={} week={} tow={} msg=",
                inp.raw.sbs_prn, inp.raw.sbs_week, inp.raw.sbs_tow
            ));
            for v in inp.raw.sbs_msg {
                events.push_str(&format!("{v:02x}"));
            }
            events.push('\n');
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_trksfrbx_sbas_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn navsol_and_navtime_update_receiver_time_like_b9bf() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_navtime_synthetic.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut inp = UbxInput::default();
    let mut prev = mrtk_core::time::Gtime::default();
    let mut changes = 0usize;
    let mut events = String::new();
    for &b in &bytes {
        let ret = input_ubx(&mut inp, b);
        if inp.raw.time != prev {
            changes += 1;
            events.push_str(&format!(
                "change{changes}={} {:.12} ret{ret}\n",
                inp.raw.time.sec, inp.raw.time.frac
            ));
            prev = inp.raw.time;
        }
    }
    events.push_str(&format!(
        "final={} {:.12} changes={changes}\n",
        inp.raw.time.sec, inp.raw.time.frac
    ));
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_navtime_synthetic_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn trkmeas_measurements_match_b9bf_oracle() {
    let (rets, _inp, events) = feed("ubx_trkmeas_synthetic.ubx");
    assert_eq!(rets, [1]);
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_trkmeas_synthetic_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn trkd5_measurements_match_b9bf_oracle() {
    let (rets, _inp, events) = feed("ubx_trkd5_synthetic.ubx");
    assert_eq!(rets, [1]);
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_trkd5_synthetic_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn shared_input_raw_dispatches_ubx_rxmraw() {
    /* upstream input_raw STRFMT_UBX dispatches to input_ubx rather than
    requiring a protocol-specific entry point. */
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_rxmraw_one.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut raw = mrtk_rcv::sbf::Raw::default();
    let rets: Vec<i32> = bytes
        .iter()
        .map(|&b| mrtk_rcv::input_raw(&mut raw, mrtk_rcv::STRFMT_UBX, b))
        .filter(|&r| r != 0)
        .collect();
    assert_eq!(rets, [1]);
    assert_eq!(raw.obs.n, 11);
}

#[test]
fn input_rawf_reads_ubx_file_until_first_nonzero_events() {
    /* upstream input_rawf byte-pumps the shared input_raw machine and returns
    the first nonzero event; EOF maps to -2. */
    let bytes = std::fs::read(format!(
        "{}/tests/data/ubx_rxmraw_first3.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut cur = std::io::Cursor::new(bytes);
    let mut raw = mrtk_rcv::sbf::Raw::default();
    let mut rets = Vec::new();
    loop {
        let ret = mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_UBX, &mut cur);
        rets.push(ret);
        if ret == -2 {
            break;
        }
    }
    assert_eq!(rets, [1, 1, 1, -2]);
}

#[test]
fn input_rawf_ubx_honors_upstream_4096_byte_sync_scan_limit() {
    /* input_ubxf is frame-oriented, not a transparent byte pump: after the
    4097th non-sync byte (i=4096 in the upstream loop) it returns 0. The next
    call resumes scanning at the following byte. */
    let valid = std::fs::read(format!(
        "{}/tests/data/ubx_rxmraw_one.ubx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut bytes = vec![0u8; 4097];
    bytes.extend_from_slice(&valid);
    let mut cur = std::io::Cursor::new(bytes);
    let mut raw = mrtk_rcv::sbf::Raw::default();
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_UBX, &mut cur),
        0
    );
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_UBX, &mut cur),
        1
    );
    assert_eq!(raw.obs.n, 11);
}

#[test]
fn input_rawf_unsupported_format_returns_eof_without_consuming_input() {
    /* upstream input_rawf switch returns -2 immediately for formats outside
    its receiver-file-input surface; it does not byte-scan the file. */
    let bytes = [0u8; 32];
    let mut cur = std::io::Cursor::new(bytes);
    let mut raw = mrtk_rcv::sbf::Raw::default();
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_RTCM3, &mut cur),
        -2
    );
    assert_eq!(cur.position(), 0);
}

#[test]
fn gen_ubx_matches_upstream_matrix_oracle() {
    /* upstream gen_ubx oracle harvested from develop @ b9bf8206. Matrix covers
    all 37 command-table rows plus value, string, float, hex, signed and
    variable-tail cases. */
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/gen_ubx_oracle.txt"),
    )
    .unwrap();
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        let mut parts = line.split('|');
        assert_eq!(parts.next(), Some("ubx"));
        let msg = parts.next().unwrap();
        let len: usize = parts.next().unwrap().parse().unwrap();
        let hex = parts.next().unwrap();
        let mut buff = [0u8; 2048];
        let n = mrtk_rcv::ubx::gen_ubx(msg, &mut buff);
        assert_eq!(n, len, "{msg}");
        let got = buff[..n]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        assert_eq!(got, hex, "{msg}");
    }
}
