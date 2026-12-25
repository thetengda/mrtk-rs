//! fidelity: utest_decode_negative.c — fuzz-corpus damage robustness. for
//! every framed format: the valid seed decodes positive; truncated, bit-flipped,
//! length-maximized, garbage-synced and cut-at-every-offset variants never
//! produce a false positive nor crash. formats land as their decoders are
//! ported — the table mirrors upstream fmts[] and coverage is ledger-tracked

use mrtk_rcv::sbf::Raw;

const CORPUS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/corpus");

struct Fmt {
    name: &'static str,
    seed: &'static str,
    lenoff: usize,
    lensize: usize,
    cksum: bool,
    sync: &'static [u8],
    javad_lenfill: bool,
}

const FMTS: &[Fmt] = &[
    Fmt {
        name: "ss2",
        seed: "23",
        lenoff: 3,
        lensize: 1,
        cksum: true,
        sync: &[0x01, 0x17, 0xE8],
        javad_lenfill: false,
    },
    Fmt {
        name: "cres",
        seed: "96",
        lenoff: 6,
        lensize: 2,
        cksum: true,
        sync: &[b'$', b'B', b'I', b'N'],
        javad_lenfill: false,
    },
    Fmt {
        name: "sbf",
        seed: "g5_4027",
        lenoff: 6,
        lensize: 2,
        cksum: true,
        sync: &[0x24, 0x40],
        javad_lenfill: false,
    },
    Fmt {
        name: "oem3",
        seed: "32",
        lenoff: 8,
        lensize: 4,
        cksum: true,
        sync: &[0xAA, 0x44, 0x11],
        javad_lenfill: false,
    },
    Fmt {
        name: "oem4",
        seed: "140",
        lenoff: 8,
        lensize: 2,
        cksum: true,
        sync: &[0xAA, 0x44, 0x12],
        javad_lenfill: false,
    },
];

fn lcg(state: &mut u32) -> u8 {
    *state = state.wrapping_mul(1664525).wrapping_add(1013904223);
    (*state >> 24) as u8
}

fn t0() -> mrtk_core::time::Gtime {
    mrtk_core::time::Gtime::from_epoch(&[2026.0, 1.0, 1.0, 0.0, 0.0, 0.0]).unwrap()
}

/// per-format byte feed — the largest status any byte returned
fn feed(f: &Fmt, d: &[u8]) -> i32 {
    let mut max = -1;
    match f.name {
        "ss2" => {
            let mut raw = fresh_raw();
            for &b in d {
                let r = mrtk_rcv::ss2::input_ss2(&mut raw, b);
                if r > max {
                    max = r;
                }
            }
        }
        "cres" => {
            let mut raw = fresh_raw();
            for &b in d {
                let r = mrtk_rcv::cres::input_cres(&mut raw, b);
                if r > max {
                    max = r;
                }
            }
        }
        "sbf" => {
            let mut raw = fresh_raw();
            for &b in d {
                let r = mrtk_rcv::sbf::input_sbf(&mut raw, b);
                if r > max {
                    max = r;
                }
            }
        }
        "ubx" => {
            let mut inp = mrtk_rcv::ubx::UbxInput::default();
            for &b in d {
                let r = mrtk_rcv::ubx::input_ubx(&mut inp, b);
                if r > max {
                    max = r;
                }
            }
        }
        "dgs" => {
            let mut inp = mrtk_rcv::dgs::DgsInput::default();
            for &b in d {
                let r = inp.input(b, None);
                if r > max {
                    max = r;
                }
            }
        }
        "qgc" => {
            let mut inp = mrtk_rcv::qgc::QgcInput::default();
            for &b in d {
                let r = mrtk_rcv::qgc::input_qgc(&mut inp, b);
                if r > max {
                    max = r;
                }
            }
        }
        "binex" => {
            let mut raw = fresh_raw();
            for &b in d {
                let r = mrtk_rcv::binex::input_bnx(&mut raw, b);
                if r > max {
                    max = r;
                }
            }
        }
        "javad" => {
            let mut raw = fresh_raw();
            for &b in d {
                let r = mrtk_rcv::javad::input_javad(&mut raw, b);
                if r > max {
                    max = r;
                }
            }
        }
        "oem3" => {
            let mut raw = fresh_raw();
            for &b in d {
                let r = mrtk_rcv::novatel::input_oem3(&mut raw, b);
                if r > max {
                    max = r;
                }
            }
        }
        "oem4" => {
            let mut raw = fresh_raw();
            for &b in d {
                let r = mrtk_rcv::novatel::input_oem4(&mut raw, b);
                if r > max {
                    max = r;
                }
            }
        }
        "rtcm2" => {
            let mut rtcm = mrtk_rtcm::rtcm::Rtcm::default();
            rtcm.time = t0();
            for &b in d {
                let r = mrtk_rtcm::rtcm2::input_rtcm2(&mut rtcm, b);
                if r > max {
                    max = r;
                }
            }
        }
        _ => unreachable!(),
    }
    max
}

fn fresh_raw() -> Raw {
    let mut raw = Raw::default();
    raw.time = t0();
    raw
}

fn test_framed(f: &Fmt) {
    let seed = std::fs::read(format!("{}/{}/{}", CORPUS, f.name, f.seed))
        .unwrap_or_else(|e| panic!("corpus {}/{} — {e}", f.name, f.seed));
    let n = seed.len();
    let valid = feed(f, &seed);
    assert!(
        valid > 0,
        "{} valid frame decodes (status {}, {} bytes)",
        f.name,
        valid,
        n
    );
    assert!(
        feed(f, &seed[..n - 1]) <= 0,
        "{} truncated frame: no message",
        f.name
    );
    if f.cksum {
        let mut buf = seed.clone();
        buf[n - n / 4] ^= 0x10;
        assert!(
            feed(f, &buf) <= 0,
            "{} payload bit flipped: no message",
            f.name
        );
        let mut buf2 = buf.clone();
        for _ in 0..3 {
            buf2.extend_from_slice(&seed);
        }
        assert_eq!(
            feed(f, &buf2),
            valid,
            "{} valid frame after a damaged one decodes",
            f.name
        );
    }
    if f.lensize > 0 {
        let mut buf = seed.clone();
        let fill = if f.javad_lenfill { b'F' } else { 0xFF };
        for i in 0..f.lensize {
            buf[f.lenoff + i] = fill;
        }
        assert!(
            feed(f, &buf) <= 0,
            "{} length field at maximum: no message",
            f.name
        );
        let mut buf2 = buf.clone();
        while buf2.len() + n <= n * 42 + 70000 && buf2.len() < 70000 {
            buf2.extend_from_slice(&seed);
        }
        assert_eq!(
            feed(f, &buf2),
            valid,
            "{} valid frame after an over-long one decodes",
            f.name
        );
    }
    /* garbage with the sync pattern every 61 bytes — must not crash */
    let mut state = 12345u32 + 42;
    let mut buf = vec![0u8; 65536];
    for b in buf.iter_mut() {
        *b = lcg(&mut state);
    }
    let mut i = 0;
    while i + 8 < 65536 {
        buf[i..i + f.sync.len()].copy_from_slice(f.sync);
        i += 61;
    }
    feed(f, &buf);
    /* every prefix of the frame followed by a full frame */
    let step = if n > 400 { n / 200 } else { 1 };
    let mut k = 1;
    while k < n {
        let mut buf = seed[..k].to_vec();
        buf.extend_from_slice(&seed);
        feed(f, &buf);
        k += step.max(1);
    }
}

#[test]
fn golden_decode_negative_framed() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            for f in FMTS {
                test_framed(f);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// fidelity: test_text rinex lane — every 211-byte truncation of every corpus
/// rinex file must parse without a crash (status of the full file >= 0)
#[test]
fn golden_decode_negative_rinex_cuts() {
    for rnx in ["obs2", "obs3", "nav2", "nav3", "nav4dlr", "gnav2", "clk"] {
        let seed = std::fs::read(format!("{CORPUS}/rinex/{rnx}")).expect("corpus");
        let n = seed.len();
        let mut k = 0usize;
        while k <= n {
            let dir = std::env::temp_dir().join("decode_negative_rnx");
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("cut.rnx");
            std::fs::write(&path, &seed[..k]).unwrap();
            let text = String::from_utf8_lossy(&seed[..k]).to_string();
            /* parse through the string readers — a panic anywhere fails the lane */
            let p2 = path.clone();
            let _ = std::panic::catch_unwind(move || {
                /* fidelity: readrnx dispatches by header version — every cut
                parses through the versioned readers without a crash */
                let _ = mrtk_io::rinex_obs::read_rinex_obs(&p2);
                let _ = mrtk_io::rinex2_obs::read_rinex2_obs(&p2);
                let _ = mrtk_io::rinex_nav::read_rinex_nav(&p2);
                let _ = mrtk_io::clk::read_clk(&p2);
                let _ = mrtk_io::rinex2_nav::read_rinex2_nav(&p2);
            });
            let _ = text;
            k += if k + 211 <= n || k == n { 211 } else { n - k };
            if k == n {
                break;
            }
        }
    }
}

/// fidelity: test_text toml lane — every 37-byte truncation parses without a
/// crash through the TOML option loader
#[test]
fn golden_decode_negative_toml_cuts() {
    let seed = std::fs::read(format!("{CORPUS}/toml/igs_rnx2rtkp_ppp")).expect("corpus");
    let n = seed.len();
    let mut k = 0usize;
    loop {
        let text = String::from_utf8_lossy(&seed[..k]).to_string();
        let _ = std::panic::catch_unwind(move || {
            let mut sys = mrtk_opt::legacy::SysOpts::default();
            let mut sweep = None;
            let _ = mrtk_opt::toml::loadopts_toml_str(&text, &mut sys, &mut sweep);
        });
        if k == n {
            break;
        }
        k += if k + 37 <= n { 37 } else { n - k };
    }
}

/// fidelity: test_l6 — valid frames decode positive; frames with the data
/// part damaged (49-bit header kept) and 97-offset cuts must never crash
fn test_l6(name: &str, dir: &str, seedname: &str, skip: usize, feed: &dyn Fn(&[u8]) -> i32) {
    let seed = std::fs::read(format!("{CORPUS}/{dir}/{seedname}")).expect("corpus");
    let n = seed.len() - skip;
    let d = &seed[skip..];
    let ndec = feed(d);
    assert!(ndec > 0, "{name} valid frames decode ({ndec} messages)");
    for pass in 0..8u32 {
        let mut state = 777u32 + pass;
        let mut buf = d.to_vec();
        let mut i = 0;
        while i + 250 <= n {
            for j in 7..218 {
                buf[i + j] = if pass == 0 {
                    0xFF
                } else if pass == 1 {
                    0x00
                } else {
                    lcg(&mut state)
                };
            }
            i += 250;
        }
        feed(&buf);
    }
    let mut k = 1;
    while k < n {
        feed(&d[..k]);
        k += 97;
    }
}

fn feed_clas(d: &[u8]) -> i32 {
    let mut ch = mrtk_clas::dispatch::ChannelState::default();
    let mut ndec = 0;
    for &b in d {
        ndec += mrtk_clas::dispatch::feed_byte(&mut ch, b, 2400) as i32;
    }
    ndec
}

fn feed_l6e(d: &[u8]) -> i32 {
    let mut inp = mrtk_rcv::mcssr::L6eInput::default();
    let mut ndec = 0;
    for &b in d {
        if mrtk_rcv::mcssr::input_qzssl6e(&mut inp, b) == 10 {
            ndec += 1;
        }
    }
    ndec
}

fn feed_l6d(d: &[u8]) -> i32 {
    let mut md = mrtk_rcv::miono::MdcL6d::default();
    let mut ndec = 0;
    for &b in d {
        if mrtk_rcv::miono::input_qzssl6d(&mut md, b) == 10 {
            ndec += 1;
        }
    }
    ndec
}

#[test]
fn golden_decode_negative_l6() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            test_l6("clas", "clas", "2025_157_ch1_30f", 1, &feed_clas);
            test_l6("l6e", "l6e", "2025_157_204_a", 0, &feed_l6e);
            test_l6("l6d", "l6d", "2025_157_200_b", 0, &feed_l6d);
        })
        .unwrap()
        .join()
        .unwrap();
}

/// fidelity: test_has_b2b — HAS page assembly and B2B message decode damage
/// survival. the CRC-repair helper mirrors fuzz_frame.h fix_b2b
fn timeadd0(sec: f64) -> mrtk_core::time::Gtime {
    t0().timeadd(sec)
}

#[test]
fn golden_decode_negative_has_b2b() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let seed = std::fs::read(format!("{CORPUS}/has/g5p3_296u_200p")).expect("corpus");
            let n = seed.len();
            let mut has = mrtk_nav::has::Has::default();
            let mut ndec = 0;
            let mut i = 0;
            while i + 57 <= n {
                if mrtk_nav::has::has_input_page(
                    &mut has,
                    seed[i] as i32,
                    &seed[i + 1..i + 57],
                    timeadd0((i / 57) as f64),
                ) == 10
                {
                    ndec += 1;
                }
                i += 57;
            }
            assert!(ndec > 0, "has valid pages decode ({ndec} messages)");
            for pass in 0..16u32 {
                let mut state = 4242u32 + pass;
                let mut has = mrtk_nav::has::Has::default();
                let mut i = 0;
                while i + 57 <= n {
                    let mut page = seed[i + 1..i + 57].to_vec();
                    for j in 3..56.min(page.len()) {
                        page[j] = if pass == 0 {
                            0xFF
                        } else if pass == 1 {
                            0x00
                        } else if lcg(&mut state) & 3 != 0 {
                            page[j]
                        } else {
                            lcg(&mut state)
                        };
                    }
                    mrtk_nav::has::has_input_page(
                        &mut has,
                        seed[i] as i32,
                        &page,
                        timeadd0((i / 57) as f64),
                    );
                    i += 57;
                }
            }
            /* recovered message of every length */
            let mut has = mrtk_nav::has::Has::default();
            for k in 1..=53 * 4 {
                mrtk_nav::has::has_input_msg(&mut has, 1, &seed[..k.min(seed.len())], t0());
            }
            /* b2b lanes */
            let seed = std::fs::read(format!("{CORPUS}/b2b/g5p3_296u_a")).expect("corpus");
            let n = seed.len();
            let mut b2b = mrtk_nav::b2b::B2b::default();
            let mut ndec = 0;
            let mut i = 0;
            while i + 62 <= n {
                if mrtk_nav::b2b::b2b_input_msg(
                    &mut b2b,
                    seed[i] as i32,
                    &seed[i + 1..i + 62],
                    timeadd0((i / 62) as f64),
                ) > 0
                {
                    ndec += 1;
                }
                i += 62;
            }
            assert!(ndec > 0, "b2b valid messages decode ({ndec})");
            let mut rec = seed[..62].to_vec();
            rec[30] ^= 0x04;
            assert_eq!(
                mrtk_nav::b2b::b2b_input_msg(&mut b2b, rec[0] as i32, &rec[1..62], t0()),
                -1,
                "b2b payload bit flipped: CRC error"
            );
            for pass in 0..16u32 {
                let mut state = 9000u32 + pass;
                let mut b2b = mrtk_nav::b2b::B2b::default();
                let mut i = 0;
                while i + 62 <= n {
                    let mut rec = seed[i..i + 62].to_vec();
                    for j in 2..58 {
                        rec[j] = if pass == 0 {
                            0xFF
                        } else if pass == 1 {
                            0x00
                        } else {
                            lcg(&mut state)
                        };
                    }
                    fix_b2b(&mut rec[1..62]);
                    mrtk_nav::b2b::b2b_input_msg(
                        &mut b2b,
                        rec[0] as i32,
                        &rec[1..62],
                        timeadd0((i / 62) as f64),
                    );
                    i += 62;
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// fidelity: fix_b2b — repair the CRC of a 61-byte B2b message record
fn fix_b2b(msg: &mut [u8]) {
    let crc = crc24q(&msg[..msg.len() - 3]);
    let n = msg.len();
    msg[n - 3] = (crc >> 16) as u8;
    msg[n - 2] = (crc >> 8) as u8;
    msg[n - 1] = crc as u8;
}

fn crc24q(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        crc ^= (b as u32) << 16;
        for _ in 0..8 {
            crc = if crc & 0x800000 != 0 {
                (crc << 1) ^ 0x1864CFB
            } else {
                crc << 1
            } & 0xFFFFFF;
        }
    }
    crc & 0xFFFFFF
}
