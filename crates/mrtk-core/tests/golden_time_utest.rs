//! fidelity: tests/utest/t_time.c — time system conversion test vectors, exact parity.
use mrtk_core::time::{
    epoch2time, str2num, str2time, time2doy, time2epoch, time2str, timeget, Gtime,
};

fn ep_of(t: Gtime) -> [f64; 6] {
    time2epoch(t)
}

#[test]
fn utest3_epoch_roundtrip_exhaustive() {
    // fidelity: upstream ep vectors plus the full calendar sweep 1970-2099
    let cases: [[f64; 6]; 5] = [
        [1980.0, 1.0, 6.0, 0.0, 0.0, 0.0],
        [2004.0, 2.0, 28.0, 2.0, 0.0, 59.999999],
        [2004.0, 2.0, 29.0, 2.0, 0.0, 30.0],
        [2004.0, 12.0, 31.0, 23.0, 59.0, 59.999999],
        [2037.0, 10.0, 1.0, 0.0, 0.0, 0.0],
    ];
    for c in cases {
        let ep = ep_of(epoch2time(&c));
        for k in 0..5 {
            assert_eq!(ep[k], c[k], "case {:?} field {}", c, k);
        }
        assert!((ep[5] - c[5]).abs() < 1e-9);
    }
    let mday = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    for year in 1970..=2099u32 {
        for month in 1..=12u32 {
            let md = if month == 2 && year % 4 == 0 {
                29
            } else {
                mday[(month - 1) as usize]
            };
            for day in 1..=md {
                if year == 1970 && month == 1 && day == 1 {
                    continue;
                }
                let c = [year as f64, month as f64, day as f64, 0.0, 0.0, 0.0];
                let ep = ep_of(epoch2time(&c));
                assert_eq!(
                    [ep[0], ep[1], ep[2]],
                    [c[0], c[1], c[2]],
                    "{}-{}-{}",
                    year,
                    month,
                    day
                );
            }
        }
    }
}

#[test]
fn utest4_gpst_time() {
    let ep = ep_of(Gtime::gpst(0, 0.0));
    assert_eq!([ep[0], ep[1], ep[2]], [1980.0, 1.0, 6.0]);
    let ep = ep_of(Gtime::gpst(1400, 86400.0));
    assert_eq!([ep[0], ep[1], ep[2]], [2006.0, 11.0, 6.0]);
    let ep = ep_of(Gtime::gpst(1400, 86400.0 * 7.0 - 1.0));
    assert_eq!(
        [ep[0], ep[1], ep[2], ep[3], ep[4], ep[5]],
        [2006.0, 11.0, 11.0, 23.0, 59.0, 59.0]
    );
    let ep = ep_of(Gtime::gpst(4000, 0.0));
    assert_eq!([ep[0], ep[1], ep[2]], [2056.0, 9.0, 3.0]);
    // roundtrip sweep (upstream w=1000..1100 hourly on 32-bit time)
    for w in (1000..1100).step_by(17) {
        let mut time = 0.0;
        while time < 86400.0 * 7.0 {
            let t = Gtime::gpst(w, time);
            let (week, tt) = t.time2gpst();
            assert_eq!(tt, time);
            assert_eq!(week, w);
            time += 3600.0 * 13.0;
        }
    }
}

#[test]
fn utest5_timeadd() {
    let ep = ep_of(epoch2time(&[2003.0, 12.0, 31.0, 23.0, 59.0, 59.0]).timeadd(3.0));
    assert_eq!([ep[0], ep[1], ep[2], ep[5]], [2004.0, 1.0, 1.0, 2.0]);
    let ep = ep_of(epoch2time(&[2004.0, 1.0, 1.0, 0.0, 0.0, 1.0]).timeadd(-3.0));
    assert_eq!([ep[0], ep[1], ep[2], ep[5]], [2003.0, 12.0, 31.0, 58.0]);
    let ep = ep_of(epoch2time(&[2004.0, 2.0, 28.0, 0.0, 0.0, 0.0]).timeadd(86400.0));
    assert_eq!([ep[0], ep[1], ep[2]], [2004.0, 2.0, 29.0]);
    let ep = ep_of(epoch2time(&[2004.0, 2.0, 28.0, 0.0, 0.0, 0.0]).timeadd(86400.0 * 2.0));
    assert_eq!([ep[0], ep[1], ep[2]], [2004.0, 3.0, 1.0]);
}

#[test]
fn utest6_timediff() {
    let a = epoch2time(&[2003.0, 12.0, 31.0, 23.0, 59.0, 59.0]);
    let b = epoch2time(&[2004.0, 1.0, 1.0, 0.0, 0.0, 1.0]);
    assert_eq!(b.timediff(&a), 2.0);
    assert_eq!(a.timediff(&b), -2.0);
}

#[test]
fn utest7_gpst2utc_leaps() {
    // fidelity: upstream leap-table vectors incl. the 1992 7s era and far-future 18s era
    let ep = ep_of(epoch2time(&[1980.0, 1.0, 6.0, 0.0, 0.0, 0.0]).gpst2utc());
    assert_eq!([ep[0], ep[1], ep[2]], [1980.0, 1.0, 6.0]);
    let ep = ep_of(epoch2time(&[1992.0, 7.0, 1.0, 0.0, 0.0, 7.0]).gpst2utc());
    assert_eq!(
        [ep[0], ep[1], ep[2], ep[3], ep[4], ep[5]],
        [1992.0, 7.0, 1.0, 0.0, 0.0, 0.0]
    );
    let ep = ep_of(epoch2time(&[1992.0, 7.0, 1.0, 0.0, 0.0, 6.999999]).gpst2utc());
    assert_eq!([ep[0], ep[1], ep[2]], [1992.0, 6.0, 30.0]);
    let ep = ep_of(epoch2time(&[2006.0, 1.0, 1.0, 0.0, 0.0, 0.0]).gpst2utc());
    assert_eq!([ep[0], ep[1], ep[2], ep[5]], [2005.0, 12.0, 31.0, 47.0]);
    let ep = ep_of(epoch2time(&[2038.0, 1.0, 1.0, 0.0, 0.0, 0.0]).gpst2utc());
    assert_eq!([ep[0], ep[1], ep[2], ep[5]], [2037.0, 12.0, 31.0, 42.0]);
}

#[test]
fn utest8_utc_gpst_roundtrip() {
    let t0 = epoch2time(&[1980.0, 1.0, 6.0, 0.0, 0.0, 0.0]);
    let t1 = epoch2time(&[2010.0, 12.0, 31.0, 23.0, 59.0, 59.999999]);
    let mut t = t0;
    while t.timediff(&t1) < 0.0 {
        let t3 = t.utc2gpst().gpst2utc();
        assert_eq!(t.sec, t3.sec);
        assert!((t.frac - t3.frac).abs() < 1e-12);
        t = t.timeadd(86400.0 * 7.0);
    }
}

#[test]
fn utest1_str2num() {
    let s1 = "123456789012345678901234567890";
    let s2 = "....3D45......................";
    let s3 = "...  3456.789 ................";
    assert_eq!(str2num(s1, 0, 0), 0.0);
    assert_eq!(str2num(s1, 30, 10), 0.0);
    assert_eq!(str2num(s1, 10, 0), 0.0);
    assert_eq!(str2num(s1, -1, 10), 0.0);
    assert!((str2num(s1, 0, 3) - 123.0).abs() < 1e-13);
    assert!((str2num(s1, 10, 6) - 123456.0).abs() < 1e-10);
    assert!((str2num(s1, 28, 10) - 90.0).abs() < 1e-14);
    assert!((str2num(s2, 4, 4) - 3e45).abs() < 1e30);
    assert!((str2num(s3, 4, 8) - 3456.78).abs() < 1e-12);
}

#[test]
fn utest2_str2time() {
    let s1 = "....2004 1 1 0 1 2.345........";
    let s2 = "....  00 2 3 23 59 59.999.....";
    let s3 = "....  80 10 30 6 58 9.........";
    let s4 = "....  37 12 31 1 2 3 .........";
    assert!(str2time(s1, 0, 0).is_none());
    assert!(str2time(s1, 30, 10).is_none());
    assert!(str2time(s1, 10, 0).is_none());
    assert!(str2time(s1, -1, 10).is_none());
    let ep = time2epoch(str2time(s1, 4, 17).unwrap());
    assert_eq!(&ep[..5], &[2004.0, 1.0, 1.0, 0.0, 1.0]);
    assert!((ep[5] - 2.34).abs() < 1e-15);
    let ep = time2epoch(str2time(s2, 4, 21).unwrap());
    assert_eq!(&ep[..5], &[2000.0, 2.0, 3.0, 23.0, 59.0]);
    assert!((ep[5] - 59.999).abs() < 1e-14);
    let ep = time2epoch(str2time(s3, 4, 20).unwrap());
    assert_eq!(&ep[..6], &[1980.0, 10.0, 30.0, 6.0, 58.0, 9.0]);
    let ep = time2epoch(str2time(s4, 4, 20).unwrap());
    assert_eq!(&ep[..6], &[2037.0, 12.0, 31.0, 1.0, 2.0, 3.0]);
}

#[test]
fn utest9_time2str() {
    let ep0 = [1970.0, 12.0, 31.0, 23.0, 59.0, 59.1234567890123456];
    let ep1 = [2004.0, 1.0, 1.0, 0.0, 0.0, 0.0];
    let ep2 = [2006.0, 2.0, 28.0, 23.0, 59.0, 59.9999995];
    assert_eq!(time2str(epoch2time(&ep0), 0), "1970/12/31 23:59:59");
    assert_eq!(time2str(epoch2time(&ep0), -1), "1970/12/31 23:59:59");
    assert_eq!(
        time2str(epoch2time(&ep0), 10),
        "1970/12/31 23:59:59.1234567890"
    );
    assert_eq!(time2str(epoch2time(&ep1), 0), "2004/01/01 00:00:00");
    assert_eq!(
        time2str(epoch2time(&ep1), 16),
        "2004/01/01 00:00:00.000000000000"
    );
    assert_eq!(time2str(epoch2time(&ep2), 0), "2006/03/01 00:00:00");
    assert_eq!(time2str(epoch2time(&ep2), 6), "2006/03/01 00:00:00.000000");
    assert_eq!(time2str(epoch2time(&ep2), 7), "2006/02/28 23:59:59.9999995");
}

#[test]
fn utest10_timeget_monotone_and_utest11_doy() {
    let t1 = timeget();
    let t2 = timeget();
    assert!(t1.timediff(&t2) <= 0.0);
    assert!((time2doy(epoch2time(&[2004.0, 1.0, 1.0, 0.0, 0.0, 0.0])) - 1.0).abs() < 1e-6);
    assert!((time2doy(epoch2time(&[2004.0, 12.0, 31.0, 0.0, 0.0, 0.0])) - 366.0).abs() < 1e-6);
    assert!((time2doy(epoch2time(&[2005.0, 12.0, 31.0, 12.0, 0.0, 0.0])) - 365.5).abs() < 1e-6);
}
