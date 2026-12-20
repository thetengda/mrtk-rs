//! fidelity: utest_lclblk.c — RTCM local correction block lazy allocation (#295)
//! and trop grid 2001 encode/decode round-trip

use mrtk_core::time::Gtime;
use mrtk_rtcm::frame::getbitu;
use mrtk_rtcm::lclcorr::{block2stat, encode_lcliono, encode_lcltrop, initblkinf, StatT};
use mrtk_rtcm::rtcm::{free_rtcm, gen_rtcm3, init_rtcm, input_rtcm3, rtcm_lclblk, Rtcm};

const TRP_BLKSIZE: f64 = 4.0;
const TRP_DET_LSB: f64 = 0.002;

#[test]
fn golden_lclblk_fresh_struct() {
    let mut r = Rtcm::default();
    assert!(init_rtcm(&mut r), "init_rtcm succeeds");
    assert!(r.lclblk.is_none(), "init_rtcm leaves lclblk NULL");
    let mut stat = StatT::default();
    assert_eq!(
        block2stat(&r, &mut stat),
        0,
        "block2stat NULL lclblk returns 0"
    );
    assert_eq!(
        encode_lcltrop(&mut r, 2001),
        0,
        "encode_lcltrop NULL lclblk returns 0"
    );
    assert_eq!(
        encode_lcliono(&mut r, 2002),
        0,
        "encode_lcliono NULL lclblk returns 0"
    );
    rtcm_lclblk(&mut r);
    assert!(r.lclblk.is_some(), "rtcm_lclblk allocates on first use");
    let p = rtcm_lclblk(&mut r) as *mut _;
    assert_eq!(p, rtcm_lclblk(&mut r) as *mut _, "rtcm_lclblk idempotent");
    free_rtcm(&mut r);
    assert!(r.lclblk.is_none(), "free_rtcm clears lclblk");
    free_rtcm(&mut r); // second call safe
}

#[test]
fn golden_lclblk_trop_roundtrip() {
    // Sunday 2026-08-16 tow=60 — a 30s multiple so the 15-bit epoch round-trips
    let t0 = Gtime::from_epoch(&[2026.0, 8.0, 16.0, 0.0, 1.0, 0.0]).unwrap();
    let zazel = [0.0, std::f64::consts::PI / 2.0];
    let mut enc = Rtcm::default();
    let mut dec = Rtcm::default();
    assert!(init_rtcm(&mut enc) && init_rtcm(&mut dec));
    enc.time = t0;

    // minimal valid trop block: grid type bn=1204 (38N/136E), 16-grid, single point
    {
        let lcl = rtcm_lclblk(&mut enc);
        let bi = &mut lcl.tblkinf[0];
        bi.btype = 0;
        bi.bn = 1204;
        bi.bs = TRP_BLKSIZE;
        bi.gpitch = 0;
        bi.mask[0] = 0x1;
        initblkinf(bi);
        assert!(
            bi.n == 1 && bi.gp[0] == 0,
            "initblkinf single grid point gp[0]==0"
        );
        lcl.tnum = 1;
        lcl.outtn = 0;
        // zhd + 15cm zenith wet delay; std 0.010 quantizes to index 2 -> 0.008
        let zhd = mrtk_models::atmos::tropmodel(&bi.grid[0], &zazel, 0.0);
        let st = &mut lcl.tstat[0][0];
        st.trpd.time = t0;
        st.trpd.trp[0] = zhd + 0.15;
        st.trpd.std[0] = 0.010;
    }
    let trp_in = enc.lclblk.as_ref().unwrap().tstat[0][0].trpd.trp[0];

    assert_eq!(gen_rtcm3(&mut enc, 2001), 1, "gen_rtcm3 type 2001 succeeds");
    assert_eq!(
        enc.nbyte,
        enc.len + 3,
        "framed length nbyte == len + parity"
    );
    assert_eq!(enc.buff[0], 0xD3, "frame starts with preamble");
    assert_eq!(getbitu(&enc.buff, 24, 12), 2001, "message number field");

    dec.time = t0;
    assert!(
        dec.lclblk.is_none(),
        "decoder lclblk NULL before first byte"
    );
    let mut ret = 0;
    let mut mid_ok = true;
    for i in 0..enc.nbyte {
        ret = input_rtcm3(&mut dec, enc.buff[i]);
        if i + 1 < enc.nbyte && ret != 0 {
            mid_ok = false;
        }
    }
    assert!(mid_ok, "no decode result before final byte");
    assert_eq!(ret, 12, "final byte completes the message");
    assert!(dec.lclblk.is_some(), "decoder allocated lclblk lazily");
    let lb = dec.lclblk.as_ref().unwrap();
    assert_eq!(lb.tnum, 1, "decoded tnum");
    assert_eq!(lb.tblkinf[0].bn, 1204, "block number round-trips");
    assert_eq!(lb.tblkinf[0].n, 1, "decoded grid point count");
    let dtrp = &lb.tstat[0][0].trpd;
    assert!(
        dtrp.time.timediff(&t0).abs() < 1e-9,
        "epoch time round-trips exactly, diff {}",
        dtrp.time.timediff(&t0)
    );
    assert!(
        (dtrp.trp[0] - trp_in).abs() < 2.0 * TRP_DET_LSB,
        "trop delay within quantization: {} vs {}",
        dtrp.trp[0],
        trp_in
    );
    assert!(
        (dtrp.std[0] - 0.008).abs() < 1e-12,
        "std quantizes to index 2"
    );

    let mut stat = StatT::default();
    assert_eq!(block2stat(&dec, &mut stat), 1, "block2stat returns 1");
    assert_eq!(stat.nst, 1, "one trop station");
    assert!(
        (stat.strp[0].trpd.trp[0] - trp_in).abs() < 2.0 * TRP_DET_LSB,
        "block2stat trop value"
    );

    free_rtcm(&mut enc);
    free_rtcm(&mut dec);
}
