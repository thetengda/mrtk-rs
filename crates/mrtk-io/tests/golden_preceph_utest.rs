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
