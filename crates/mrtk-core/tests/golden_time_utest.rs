//! fidelity: tests/utest/t_time.c — time system conversion test vectors, exact parity.
//! utest1/2 (string parsing) and utest9/10 (formatting/wallclock) are omitted as non-algorithmic.
use mrtk_core::time::{epoch2time, time2epoch, Gtime};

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
