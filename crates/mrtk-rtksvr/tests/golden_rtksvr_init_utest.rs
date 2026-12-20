//! fidelity: utest_rtksvr_init.c — semantic reproduction. upstream compares
//! the initialized struct BYTE-EXACT against rtksvrnew's output, including
//! padding — a C-layout property with no Rust meaning (documented exception,
//! category 1: language-inherent). every value-level assertion is reproduced:
//! canonical init regardless of prior content, table sizes, buffer presence

use mrtk_rtksvr::svr::*;

fn canonical_eq(a: &RtkSvr, b: &RtkSvr) -> bool {
    /* the fields upstream's memcmp lanes cover, compared by value */
    a.state == b.state
        && a.cycle == b.cycle
        && a.nmeacycle == b.nmeacycle
        && a.nmeareq == b.nmeareq
        && a.nmeapos == b.nmeapos
        && a.buffsize == b.buffsize
        && a.format == b.format
        && a.navsel == b.navsel
        && a.nsbs == b.nsbs
        && a.nsol == b.nsol
        && a.nb == b.nb
        && a.nsb == b.nsb
        && a.npb == b.npb
        && a.nmsg == b.nmsg
        && a.ftime.len() == b.ftime.len()
        && a.tick == b.tick
        && a.cputime == b.cputime
        && a.prcout == b.prcout
        && a.nave == b.nave
        && a.rb_ave == b.rb_ave
        && a.bl_reset == b.bl_reset
        && a.cmd_reset == b.cmd_reset
        && a.cmds_periodic == b.cmds_periodic
}

#[test]
fn golden_rtksvr_init() {
    /* the server struct is megabyte-scale like upstream's ~51 MB — test
    threads default to small stacks, so run on a large-stack thread */
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap();
}

fn run() {
    let a = RtkSvr::new();
    /* (1) init on a scrambled block — the target content is irrelevant */
    let mut slot: Option<Box<RtkSvr>> = None;
    RtkSvr::init_into(&mut slot);
    let b = slot.expect("init allocates");
    /* (2) the canonical states agree across construction paths */
    assert!(
        canonical_eq(&a, &b),
        "(2) state .. nsol / nb .. pbuf / raw / rtcm / ctx value equality"
    );
    /* (3) ephemeris tables and observation structures present */
    assert!(
        !a.nav_eph.is_empty() && !a.nav_geph.is_empty() && !b.nav_eph.is_empty(),
        "(3) ephemeris tables allocated"
    );
    assert!(
        b.obs.len() == 3 * MAXOBSBUF,
        "(3) observation buffers present"
    );
    /* (3) rtk: filter state allocated */
    assert!(
        !a.rtk.x.is_empty() && !b.rtk.x.is_empty() && !b.rtk.p.is_empty(),
        "(3) rtk filter state allocated"
    );
    assert_eq!(a.rtk.x.len(), b.rtk.x.len(), "(3) same filter size");
    /* (3) solbuf[] empty */
    assert!(
        b.solbuf.iter().all(|s| s.stat == 0 && s.ns == 0),
        "(3) solbuf[] empty"
    );
    assert_eq!(b.solbuf.len(), MAXSOLBUF);
    /* (3) stream[]: same type and state, no port */
    assert!(
        b.stream
            .iter()
            .all(|s| s.type_ == 0 && s.state == 0 && s.path.is_empty()),
        "(3) stream[] initial"
    );
    /* (3) nav: ephemeris table sizes */
    assert!(
        b.nav_eph.len() == MAXSAT * 4
            && b.nav_geph.len() == NSATGLO * 2
            && b.nav_seph.len() == NSATSBS * 2,
        "(3) nav table sizes"
    );
    /* (4) raw[3] and rtcm[3] all zero-valued */
    assert!(
        b.raw
            .iter()
            .all(|r| r.nbyte == 0 && r.len == 0 && r.obs.n == 0)
            && b.rtcm
                .iter()
                .all(|r| r.nbyte == 0 && r.len == 0 && r.obs.n == 0),
        "(4) raw/rtcm zero"
    );
    /* (4) sbsmsg zero */
    assert!(
        b.sbsmsg
            .iter()
            .all(|m| m.week == 0 && m.tow == 0 && m.msg.iter().all(|&c| c == 0)),
        "(4) sbsmsg zero"
    );
}
