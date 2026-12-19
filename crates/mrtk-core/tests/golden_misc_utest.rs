//! fidelity: tests/utest/t_misc.c utest2 — reppath template substitution exact strings.
use mrtk_core::misc::reppath;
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
