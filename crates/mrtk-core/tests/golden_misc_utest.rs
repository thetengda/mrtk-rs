//! fidelity: tests/utest/t_misc.c utest2 — reppath template substitution exact strings.
use mrtk_core::bits::{crc16, crc24q, crc32, decode_word, getbits, getbitu, setbits, setbitu};
use mrtk_core::misc::{reppath, reppaths};
use mrtk_core::time::{epoch2time, Gtime};

#[test]
fn reppath_vectors() {
    let t0 = Gtime::default();
    let t1 = epoch2time(&[1990.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
    let t2 = epoch2time(&[2010.0, 12.0, 31.0, 23.0, 59.0, 59.99999]);
    // no percent: identity regardless of inputs
    assert_eq!(
        reppath("01234567890123456789", t1, "", "").unwrap().0,
        "01234567890123456789"
    );
    assert!(!reppath("01234567890123456789", t1, "", "").unwrap().1);
    let (r, stat) = reppath("abcde_%Y/%m/%d_%h:%M:%S_%Y%m%d%h%M%S", t1, "", "").unwrap();
    assert!(stat);
    assert_eq!(r, "abcde_1990/01/01_00:00:00_19900101000000");
    let (r, stat) = reppath("abcde_%y%n_%W%D%H_%ha%hb%hc", t2, "RRRRRRRR", "BBBBBBBB").unwrap();
    assert!(stat);
    assert_eq!(r, "abcde_10365_16165x_211812");
    let (r, _) = reppath("rover %r %r base %b %b", t0, "RRRRRRRR", "BBBBBBBB").unwrap();
    assert_eq!(r, "rover RRRRRRRR RRRRRRRR base BBBBBBBB BBBBBBBB");
    // unknown tokens pass through unsubstituted, stat false for those
    let (r, stat) = reppath("%a %b %c", t1, "RRRRRRRR", "").unwrap();
    assert!(!stat);
    assert_eq!(r, "%a %b %c");
}

#[test]
fn reppaths_vectors() {
    let t0 = Gtime::default();
    let t1 = epoch2time(&[2010.0, 7.0, 31.0, 21.0, 36.0, 50.0]);
    let t2 = epoch2time(&[2010.0, 8.0, 1.0, 4.0, 0.0, 0.0]);
    let t3 = epoch2time(&[2010.0, 8.0, 31.0, 0.0, 0.0, 0.0]);
    let t4 = epoch2time(&[2012.0, 1.0, 31.0, 0.0, 0.0, 0.0]);
    let path1 = "abcde_%Y/%m/%d_%h:%M:%S_%Y%m%d%h%M%S";
    assert!(reppaths(path1, 10, t0, t1, "ROV", "BASE").is_empty());
    assert!(reppaths(path1, 10, t1, t0, "ROV", "BASE").is_empty());
    assert!(reppaths(path1, 0, t1, t2, "ROV", "BASE").is_empty());
    assert!(reppaths(path1, 10, t2, t1, "ROV", "BASE").is_empty());
    assert_eq!(
        reppaths("01234567890123456789", 10, t1, t2, "ROV", "BASE"),
        ["01234567890123456789"]
    );
    let paths = reppaths(path1, 100, t1, t2, "ROV", "BASE");
    assert_eq!(paths.len(), 27);
    assert_eq!(paths[0], "abcde_2010/07/31_21:30:00_20100731213000");
    assert_eq!(paths[26], "abcde_2010/08/01_04:00:00_20100801040000");
    let paths = reppaths(
        "%r_%b_%r_%b_%y%n_%W%D%H_%ha%hb%hc",
        100,
        t1,
        t3,
        "ROV",
        "BASE",
    );
    assert_eq!(paths.len(), 100);
    assert_eq!(paths[0], "ROV_BASE_ROV_BASE_10212_15946v_211812");
    assert_eq!(paths[99], "ROV_BASE_ROV_BASE_10217_15954a_000000");
    let paths = reppaths("YEAR=%Y GPSWEEK=%W", 100, t1, t4, "ROV", "BASE");
    assert_eq!(paths.len(), 81);
    assert_eq!(paths[0], "YEAR=2010 GPSWEEK=1594");
    assert_eq!(paths[80], "YEAR=2012 GPSWEEK=1673");
}

#[test]
fn bit_get_set_vectors() {
    let mut buff = [0u8; 1024];
    for (pos, len, val) in [
        (0, 8, 1),
        (4, 8, 255),
        (13, 8, 1),
        (29, 8, 255),
        (99, 10, 1023),
        (666, 31, 123456),
        (777, 32, 789012),
    ] {
        setbitu(&mut buff, pos, len, val);
        assert_eq!(getbitu(&buff, pos, len), val);
    }
    for (pos, len, val) in [
        (100, 8, 1),
        (104, 8, 127),
        (113, 8, 1),
        (129, 8, 127),
        (199, 10, 511),
        (766, 31, 123456),
        (877, 32, 789012),
    ] {
        setbits(&mut buff, pos, len, val);
        assert_eq!(getbitu(&buff, pos, len), val as u32);
    }
    for (pos, len, val) in [
        (200, 8, -1),
        (204, 8, -127),
        (213, 8, -3),
        (229, 8, -126),
        (299, 24, -99999),
        (866, 31, -12345),
        (977, 32, -67890),
    ] {
        setbits(&mut buff, pos, len, val);
        assert_eq!(getbits(&buff, pos, len), val);
    }
}

#[test]
fn crc_matches_b9bf_oracle_vectors() {
    let a = b"123456789";
    let b = [0x00, 0x01, 0x02, 0x03, 0xfe, 0xff];
    let c = [0xd3, 0x00, 0x13];
    assert_eq!(
        (crc32(a), crc24q(a), crc16(a)),
        (0x2dfd2d88, 0xcde703, 0x31c3)
    );
    assert_eq!(
        (crc32(&b), crc24q(&b), crc16(&b)),
        (0x32127cdc, 0xd30906, 0x3057)
    );
    assert_eq!(
        (crc32(&c), crc24q(&c), crc16(&c)),
        (0x0b71cab7, 0x8e3d34, 0x1e96)
    );
    assert_eq!((crc32(&[]), crc24q(&[]), crc16(&[])), (0, 0, 0));
}

#[test]
fn decode_word_matches_b9bf_oracle_vectors() {
    let valid = [
        (0x34733ac5, [0xd1, 0xcc, 0xeb]),
        (0x11a22a59, [0x46, 0x88, 0xa9]),
        (0x1794d35c, [0x5e, 0x53, 0x4d]),
        (0x33790e50, [0xcd, 0xe4, 0x39]),
        (0x0dc6597f, [0x37, 0x19, 0x65]),
        (0x2a68ca48, [0xa9, 0xa3, 0x29]),
    ];
    for (word, expected) in valid {
        let mut data = [0; 3];
        assert!(decode_word(word, &mut data));
        assert_eq!(data, expected);
    }
    for word in [0x3c88596c, 0x1e8885db, 0x0116017e, 0x0cf06d60] {
        let mut data = [0xaa; 3];
        assert!(!decode_word(word, &mut data));
    }
}
