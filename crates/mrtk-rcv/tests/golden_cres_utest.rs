//! fidelity: upstream rcvraw corpus cres_20080526.bin — Crescent $BIN frame
//! machine observations, GPS ephemeris and WAAS/SBAS message events compared
//! byte-for-byte with a develop@b9bf8206 C harness oracle.

use mrtk_rcv::cres::input_cres;
use mrtk_rcv::sbf::Raw;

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

fn gpst(t: mrtk_core::time::Gtime) -> f64 {
    t.sec as f64 + t.frac
}

#[test]
fn cres_head19932_matches_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/cres_head19932.bin",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut raw = Raw::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &byte in &bytes {
        bc += 1;
        match input_cres(&mut raw, byte) {
            1 => {
                events.push_str(&format!(
                    "bc={bc} ret=1 time={:.12} n={}\n",
                    gpst(raw.time),
                    raw.obs.n
                ));
                for d in raw.obs.data.iter().take(raw.obs.n) {
                    events.push_str(&format!(" obs sat={} P=", d.sat));
                    for v in d.p.iter().take(5).copied() {
                        events.push_str(&format!(" {v:.6}"));
                    }
                    events.push_str(" L=");
                    for v in d.l.iter().take(5).copied() {
                        events.push_str(&format!(" {v:.6}"));
                    }
                    events.push_str(" D=");
                    for v in d.d.iter().take(5).copied() {
                        events.push_str(&format!(" {v:.6}"));
                    }
                    events.push_str(" SNR=");
                    for v in d.snr.iter().take(5).copied() {
                        events.push_str(&format!(" {v}"));
                    }
                    events.push_str(" LLI=");
                    for v in d.lli.iter().take(5).copied() {
                        events.push_str(&format!(" {v}"));
                    }
                    events.push_str(" code=");
                    for v in d.code.iter().take(5).copied() {
                        events.push_str(&format!(" {v}"));
                    }
                    events.push('\n');
                }
            }
            2 => {
                let e = &raw.nav_eph[(raw.ephsat - 1) as usize];
                events.push_str(&format!(
                    "bc={bc} ret=2 sat={} set={} iode={} iodc={} svh={} sva={} week={} toe={:.12} toc={:.12} ttr={:.12} A={:.12} e={} i0={} OMG0={} omg={} M0={} deln={} OMGd={} idot={} crc={} crs={} cuc={} cus={} cic={} cis={} af0={} af1={} af2={} tgd0={} tgd1={} flag={} type={}\n",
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
                    e.type_
                ));
            }
            3 => {
                events.push_str(&format!(
                    "bc={bc} ret=3 week={} tow={} prn={} msg=",
                    raw.sbs_week, raw.sbs_tow, raw.sbs_prn
                ));
                for b in raw.sbs_msg {
                    events.push_str(&format!("{b:02x}"));
                }
                events.push('\n');
            }
            9 => {
                events.push_str(&format!("bc={bc} ret=9 ion="));
                for v in raw.ion_gps.iter().copied() {
                    events.push_str(&format!(" {}", c_e17(v)));
                }
                events.push_str(" utc=");
                for v in raw.utc_gps.iter().copied() {
                    events.push_str(&format!(" {}", c_e17(v)));
                }
                events.push('\n');
            }
            _ => {}
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/cres_head19932_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn cres_bin94_ionutc_matches_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/cres_ionutc.bin",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut raw = Raw::default();
    let mut events = String::new();
    let mut bc = 0usize;
    for &byte in &bytes {
        bc += 1;
        if input_cres(&mut raw, byte) == 9 {
            events.push_str(&format!("bc={bc} ret=9 ion="));
            for v in raw.ion_gps {
                events.push_str(&format!(" {}", c_e17(v)));
            }
            events.push_str(" utc=");
            for v in raw.utc_gps {
                events.push_str(&format!(" {}", c_e17(v)));
            }
            events.push('\n');
        }
    }
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/cres_ionutc_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}
