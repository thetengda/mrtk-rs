//! fidelity: tests/utest/t_preceph.c — sp3/clk parse parity (epoch counts over upstream data).
use mrtk_io::clk::{read_clk, read_clk_str};
use mrtk_io::sp3::read_sp3;
use std::path::Path;

#[test]
fn utest1_sp3_epoch_count() {
    // upstream: readsp3(igs15904.sp3) fills nav.ne == 96 epochs
    let peph = read_sp3(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/igs15904.sp3")
            .as_path(),
    )
    .unwrap();
    let mut epochs = std::collections::BTreeSet::new();
    for p in &peph {
        epochs.insert((p.time.sec, (p.time.frac * 1e9) as i64));
    }
    assert_eq!(epochs.len(), 96, "sp3 epoch count");
}

#[test]
fn sp3_std_and_time_system_match_b9bf_oracle() {
    let peph = read_sp3(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/igs15904.sp3")
            .as_path(),
    )
    .unwrap();
    let first_time = peph[0].time;
    let row = |sat: i32| {
        peph.iter()
            .find(|p| {
                p.time.sec == first_time.sec && p.time.frac == first_time.frac && p.sat == sat
            })
            .unwrap()
    };
    let r2 = row(2);
    assert!((r2.pos[0] + 1.4889160729e7).abs() < 1e-6);
    assert!((r2.clock.unwrap() - 2.69108429e-4).abs() < 1e-15);
    let e2 = [
        4.768371582031250e-3f32,
        3.814697265625000e-3,
        5.960464477539062e-3,
        1.512255598523637e-11,
    ];
    for i in 0..4 {
        assert!(
            (r2.std[i] - e2[i]).abs() < 1e-18,
            "std[{i}] {} vs {}",
            r2.std[i],
            e2[i]
        );
    }
    let r5 = row(5);
    let e5 = [
        7.450580596923828e-3f32,
        4.768371582031250e-3,
        9.313225746154785e-3,
        1.710978407565289e-11,
    ];
    for i in 0..4 {
        assert!(
            (r5.std[i] - e5[i]).abs() < 1e-18,
            "sat5 std[{i}] {} vs {}",
            r5.std[i],
            e5[i]
        );
    }
}

#[test]
fn utest3_clk_parse() {
    // upstream utest3: readrnxc on igs15904.cls/clk — clk parses with entries
    let pclk = read_clk(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/igs15904.clk")
            .as_path(),
    )
    .unwrap();
    assert!(!pclk.is_empty(), "clk entries");
    // upstream asserts nav.nc > 0 after reading; sanity: multiple epochs present
    let mut epochs = std::collections::BTreeSet::new();
    for c in &pclk {
        epochs.insert((c.time.sec, (c.time.frac * 1e9) as i64));
    }
    assert!(epochs.len() > 1, "clk epochs {}", epochs.len());
}

#[test]
fn sp3_system_id_contract_matches_b9bf() {
    // upstream SP3 body accepts blank as GPS and J as QZSS-with-+192, but its
    // code2sys has no 'S' arm: SBAS-looking lines are unsupported even though
    // the dead prn+=100 branch remains in the C source.
    let text = concat!(
        "#cP2010  7  1  0  0  0.00000000       2 ORBIT IGS05 HLM  IGS
",
        "## 1590 345600.00000000   900.00000000 55378 0.0000000000000
",
        "+    2   J01S20  0  0  0  0  0  0  0  0  0  0  0  0  0  0  0
",
        "%c G  cc GPS ccc cccc cccc cccc cccc ccccc ccccc ccccc ccccc
",
        "%f  1.2500000  1.025000000  0.00000000000  0.000000000000000
",
        "*  2010  7  1  0  0  0.00000000
",
        "PJ01  10000.000000      0.000000      0.000000      1.000000  1  1  1 100
",
        "PS20  20000.000000      0.000000      0.000000      2.000000  1  1  1 100
",
    );
    let v = mrtk_io::sp3::read_sp3_str(text).unwrap();
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].sat, 96, "J01 maps to first QZSS satellite slot");
    assert!((v[0].pos[0] - 1e7).abs() < 1e-6);

    let text = text.replace("PJ01", "P 01").replace("PS20", "PG02");
    let v = mrtk_io::sp3::read_sp3_str(&text).unwrap();
    assert_eq!(v.len(), 2);
    assert_eq!(v[0].sat, 1, "blank system is GPS");
    assert_eq!(v[1].sat, 2);
}

#[test]
fn clk_fixed_columns_and_satid_match_b9bf() {
    let pclk = read_clk(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/igs15904.clk")
            .as_path(),
    )
    .unwrap();
    let first_time = pclk[0].time;
    let row = |sat: i32| {
        pclk.iter()
            .find(|p| {
                p.time.sec == first_time.sec && p.time.frac == first_time.frac && p.sat == sat
            })
            .unwrap()
    };
    let g02 = row(2);
    assert!((g02.clock - 2.691084288582e-4).abs() < 1e-18);
    assert!((g02.std - 1.507490528240e-11).abs() < 1e-23);
    let text = concat!(
        "     3.00           C                                       RINEX VERSION / TYPE
",
        "END OF HEADER
",
        "AS J01  2010 07 01 00 00  0.000000  2    1.000000000000e-04  2.000000000000e-11
",
    );
    let v = read_clk_str(text).unwrap();
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].sat, 96, "J01 uses upstream satid2no QZSS +192 mapping");
    assert!((v[0].clock - 1e-4).abs() < 1e-18);
    assert!((v[0].std - 2e-11).abs() < 1e-23);
}

#[test]
fn sp3_velocity_rows_match_b9bf_oracle() {
    let text = concat!(
        "#cV2010  7  1  0  0  0.00000000       1 ORBIT IGS05 HLM  IGS
",
        "## 1590 345600.00000000   900.00000000 55378 0.0000000000000
",
        "+    1   G01  0  0  0  0  0  0  0  0  0  0  0  0  0  0  0
",
        "%c G  cc GPS ccc cccc cccc cccc cccc ccccc ccccc ccccc ccccc
",
        "%f  1.2500000  1.025000000  0.00000000000  0.000000000000000
",
        "*  2010  7  1  0  0  0.00000000
",
        "PG01  10000.000000   2000.000000   3000.000000      1.000000  1  2  3 100
",
        "VG01     10.000000     20.000000     30.000000      4.000000  2  3  4 101
",
    );
    let v = mrtk_io::sp3::read_sp3_str(text).unwrap();
    assert_eq!(v.len(), 1);
    let ev = [1.0, 2.0, 3.0, 4.0e-10];
    let es = [
        1.562499960527930e-7f32,
        1.953124950659912e-7,
        2.441406365960574e-7,
        1.210905913537894e-15,
    ];
    for i in 0..4 {
        assert!(
            (v[0].vel[i] - ev[i]).abs() < 1e-15,
            "vel[{i}] {} vs {}",
            v[0].vel[i],
            ev[i]
        );
        assert!(
            (v[0].vst[i] - es[i]).abs() < 1e-20,
            "vst[{i}] {} vs {}",
            v[0].vst[i],
            es[i]
        );
    }
}

#[test]
fn pephpos_positions_clock_and_variance_match_b9bf_oracle() {
    use mrtk_core::coord::CLIGHT;
    use mrtk_nav::peph::pephpos;
    let peph = read_sp3(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/igs15904.sp3")
            .as_path(),
    )
    .unwrap();
    let mut sat4: Vec<_> = peph.iter().copied().filter(|p| p.sat == 4).collect();
    sat4.sort_by_key(|p| (p.time.sec, (p.time.frac * 1e9) as i64));
    let t0 = sat4[0].time;
    let cases = [
        (
            0.0,
            [-8.564044770000000e6, -1.8176750564e7, -1.7362471382e7],
            1.152702838843585e-4,
            1.790552174111277e-4,
        ),
        (
            1.0,
            [
                -8.563295603458315e6,
                -1.817882272931559e7,
                -1.736061757628402e7,
            ],
            1.152702920549031e-4,
            1.347596700517379e-4,
        ),
        (
            450.0,
            [
                -8.243390036165461e6,
                -1.909006289915137e7,
                -1.649151121548845e7,
            ],
            1.152739128488335e-4,
            2.026337596865897e-1,
        ),
        (
            899.999,
            [
                -7.954606992761331e6,
                -1.996150571373285e7,
                -1.554936327090130e7,
            ],
            1.152774531290817e-4,
            1.337596710068757e-4,
        ),
        (
            900.0,
            [
                -7.954606385000000e6,
                -1.996150760000000e7,
                -1.554936110100000e7,
            ],
            1.152774531346814e-4,
            1.642718771720347e-4,
        ),
    ];
    for (off, ers, edts, evar) in cases {
        let t = t0.timeadd(off);
        let (r, d, vare, varc) = pephpos(t, &sat4).unwrap();
        let (_, d2, ..) = pephpos(t.timeadd(1e-3), &sat4).unwrap();
        let (r2, ..) = {
            let out = pephpos(t.timeadd(1e-3), &sat4).unwrap();
            (out.0, out.1, out.2, out.3)
        };
        let vel = [
            (r2[0] - r[0]) / 1e-3,
            (r2[1] - r[1]) / 1e-3,
            (r2[2] - r[2]) / 1e-3,
        ];
        let relcorr = 2.0 * (r[0] * vel[0] + r[1] * vel[1] + r[2] * vel[2]) / (CLIGHT * CLIGHT);
        let dcorr = d - relcorr;
        for i in 0..3 {
            assert!(
                (r[i] - ers[i]).abs() < 2e-5,
                "off{off} rs{i} {} vs {}",
                r[i],
                ers[i]
            );
        }
        assert!(
            (dcorr - edts).abs() < 2e-10,
            "off{off} dts {dcorr} vs {edts}"
        );
        assert!(
            (vare + varc - evar).abs() < 1e-10,
            "off{off} var {} vs {evar}",
            vare + varc
        );
        let _ = d2;
    }
}

#[test]
fn pephclk_override_and_variance_match_b9bf_oracle() {
    use mrtk_core::coord::CLIGHT;
    use mrtk_nav::peph::{pephclk, pephpos, Peph};
    let peph = read_sp3(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/igs15904.sp3")
            .as_path(),
    )
    .unwrap();
    let clk = read_clk(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/igs15904.clk")
            .as_path(),
    )
    .unwrap();
    let mut sat4: Vec<_> = peph.iter().copied().filter(|p| p.sat == 4).collect();
    sat4.sort_by_key(|p| (p.time.sec, (p.time.frac * 1e9) as i64));
    let mut clk4: Vec<Peph> = clk
        .iter()
        .filter(|c| c.sat == 4)
        .map(|c| Peph {
            time: c.time,
            sat: c.sat,
            pos: [0.0; 3],
            clock: Some(c.clock),
            std: [0.0, 0.0, 0.0, c.std as f32],
            vel: [0.0; 4],
            vst: [0.0; 4],
        })
        .collect();
    clk4.sort_by_key(|p| (p.time.sec, (p.time.frac * 1e9) as i64));
    let t0 = sat4[0].time;
    let cases = [
        (0.0, 1.152702834155585e-4, 1.790504294200204e-4),
        (1.0, 1.152702919371924e-4, 1.935101113498702e-4),
        (450.0, 1.152739855874335e-4, 2.437182231932340e-2),
        (899.999, 1.152774534888159e-4, 1.647980512323853e-4),
        (900.0, 1.152774534942814e-4, 1.647869098123207e-4),
    ];
    for (off, edts, evar) in cases {
        let t = t0.timeadd(off);
        let (r, _d, vare, _embedded) = pephpos(t, &sat4).unwrap();
        let (dclk, varc) = pephclk(t, &clk4, 0.0).unwrap();
        let out2 = pephpos(t.timeadd(1e-3), &sat4).unwrap();
        let r2 = out2.0;
        let vel = [
            (r2[0] - r[0]) / 1e-3,
            (r2[1] - r[1]) / 1e-3,
            (r2[2] - r[2]) / 1e-3,
        ];
        let relcorr = 2.0 * (r[0] * vel[0] + r[1] * vel[1] + r[2] * vel[2]) / (CLIGHT * CLIGHT);
        let dcorr = dclk - relcorr;
        assert!(
            (dcorr - edts).abs() < 2e-10,
            "off{off} dts {dcorr} vs {edts}"
        );
        assert!(
            (vare + varc - evar).abs() < 1e-10,
            "off{off} var {} vs {evar}",
            vare + varc
        );
    }
}

#[test]
fn unified_peph2pos_matches_b9bf_oracle() {
    use mrtk_nav::peph::{peph2pos, Peph};
    let peph = read_sp3(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/igs15904.sp3")
            .as_path(),
    )
    .unwrap();
    let clk = read_clk(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/igs15904.clk")
            .as_path(),
    )
    .unwrap();
    let mut sat4: Vec<_> = peph.iter().copied().filter(|p| p.sat == 4).collect();
    sat4.sort_by_key(|p| (p.time.sec, (p.time.frac * 1e9) as i64));
    let mut clk4: Vec<Peph> = clk
        .iter()
        .filter(|c| c.sat == 4)
        .map(|c| Peph {
            time: c.time,
            sat: c.sat,
            pos: [0.0; 3],
            clock: Some(c.clock),
            std: [0.0, 0.0, 0.0, c.std as f32],
            vel: [0.0; 4],
            vst: [0.0; 4],
        })
        .collect();
    clk4.sort_by_key(|p| (p.time.sec, (p.time.frac * 1e9) as i64));
    let t0 = sat4[0].time;
    let cases = [
        (
            0.0,
            [-8.564044770000000e6, -1.8176750564e7, -1.7362471382e7],
            1.152702834155585e-4,
            8.584428198669947e-12,
            1.790504294200204e-4,
        ),
        (
            450.0,
            [
                -8.243390036165461e6,
                -1.909006289915137e7,
                -1.649151121548845e7,
            ],
            1.152739855874335e-4,
            8.019192948571785e-12,
            2.437182231932340e-2,
        ),
        (
            900.0,
            [
                -7.954606385000000e6,
                -1.996150760000000e7,
                -1.554936110100000e7,
            ],
            1.152774534942814e-4,
            8.125227921040867e-12,
            1.647869098123207e-4,
        ),
    ];
    for (off, ers, edts, edrift, evar) in cases {
        let (rs, dts, var) = peph2pos(t0.timeadd(off), &sat4, Some(&clk4)).unwrap();
        for i in 0..3 {
            assert!(
                (rs[i] - ers[i]).abs() < 2e-5,
                "off{off} rs{i} {} vs {}",
                rs[i],
                ers[i]
            );
        }
        assert!(rs[3].abs() > 100.0, "finite-difference velocity populated");
        assert!(
            (dts[0] - edts).abs() < 2e-10,
            "off{off} dts {} vs {edts}",
            dts[0]
        );
        assert!(
            (dts[1] - edrift).abs() < 2e-13,
            "off{off} drift {} vs {edrift}",
            dts[1]
        );
        assert!((var - evar).abs() < 1e-10, "off{off} var {var} vs {evar}");
    }
}

#[test]
fn unified_peph2pos_clk_outage_matches_b9bf_oracle() {
    use mrtk_nav::peph::peph2pos;
    let peph = read_sp3(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/igs15904.sp3")
            .as_path(),
    )
    .unwrap();
    let mut sat4: Vec<_> = peph.iter().copied().filter(|p| p.sat == 4).collect();
    sat4.sort_by_key(|p| (p.time.sec, (p.time.frac * 1e9) as i64));
    let empty: Vec<mrtk_nav::peph::Peph> = Vec::new();
    assert!(
        peph2pos(sat4[0].time, &sat4, Some(&empty)).is_none(),
        "upstream: an active precise-clock product with no rows for the satellite is an outage, not embedded-clock fallback"
    );
}

#[test]
fn unified_peph2pos_clk_interior_gap_matches_b9bf_oracle() {
    use mrtk_nav::peph::{peph2pos, Peph};
    let peph = read_sp3(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/igs15904.sp3")
            .as_path(),
    )
    .unwrap();
    let clk = read_clk(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/igs15904.clk")
            .as_path(),
    )
    .unwrap();
    let mut sat4: Vec<_> = peph.iter().copied().filter(|p| p.sat == 4).collect();
    sat4.sort_by_key(|p| (p.time.sec, (p.time.frac * 1e9) as i64));
    let mut clk4: Vec<Peph> = clk
        .iter()
        .filter(|c| c.sat == 4)
        .enumerate()
        .filter(|(i, _)| !matches!(i, 4 | 5))
        .map(|(_, c)| Peph {
            time: c.time,
            sat: c.sat,
            pos: [0.0; 3],
            clock: Some(c.clock),
            std: [0.0, 0.0, 0.0, c.std as f32],
            vel: [0.0; 4],
            vst: [0.0; 4],
        })
        .collect();
    clk4.sort_by_key(|p| (p.time.sec, (p.time.frac * 1e9) as i64));
    let t0 = sat4[0].time;
    for off in [900.0, 1200.0, 1500.0, 1799.999] {
        assert!(
            peph2pos(t0.timeadd(off), &sat4, Some(&clk4)).is_none(),
            "off{off}: upstream missing CLK epochs must not be interpolated across"
        );
    }
    for off in [1800.0, 2100.0] {
        assert!(
            peph2pos(t0.timeadd(off), &sat4, Some(&clk4)).is_some(),
            "off{off}: evaluation after the gap remains valid"
        );
    }
}
