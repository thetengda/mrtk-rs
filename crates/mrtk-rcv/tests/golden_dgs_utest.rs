//! fidelity: utest_dgs.c — DGS container parsing on real captures (frame-level
//! lanes); the input-machine routing lane covers CLAS frames end-to-end; the
//! MADOCA L6E body decode lanes land with the MADOCA campaign (ledger-noted)

use mrtk_rcv::dgs::*;
use mrtk_rcv::l6route::{l6_parse_header, L6_SVC_CLAS};

fn data(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn fix_checksum(frame: &mut [u8]) {
    let mut c1 = 0u8;
    let mut c2 = 0u8;
    for i in 2..DGS_FRAME_LEN - 2 {
        c1 = c1.wrapping_add(frame[i]);
        c2 = c2.wrapping_add(c1);
    }
    frame[DGS_FRAME_LEN - 2] = c1;
    frame[DGS_FRAME_LEN - 1] = c2;
}

#[test]
fn golden_dgs_real_slice() {
    let buf = data("l6route_ma10p.dgs");
    assert_eq!(buf.len(), 16684, "fixture readable");
    let mut n = 0;
    let mut nrs = 0;
    let mut nprn = [0, 0];
    let mut nhdr = 0;
    let mut nclas = 0;
    let mut tow_first = 0.0;
    let mut tow_last = 0.0;
    let mut tow_rs = 0.0;
    let mut i = 0usize;
    while i + DGS_FRAME_LEN <= buf.len() {
        let dgs = match dgs_decode_l6(&buf[i..]) {
            Some(d) => d,
            None => {
                i += 1;
                continue;
            }
        };
        if n == 0 {
            tow_first = dgs.tow;
            assert!(
                dgs.prn == 195 && dgs.week == 2446 && dgs.snr == 34 && dgs.flag == 0,
                "first frame fields"
            );
            assert_eq!(
                dgs.l6.as_ptr(),
                unsafe { buf.as_ptr().add(i + 18) },
                "L6 frame offset"
            );
        }
        tow_last = dgs.tow;
        if dgs.prn == 195 {
            nprn[0] += 1;
        }
        if dgs.prn == 199 {
            nprn[1] += 1;
        }
        if dgs.flag & DGS_FLAG_RS != 0 {
            nrs += 1;
            tow_rs = dgs.tow;
        }
        let (ok, hdr) = l6_parse_header(dgs.l6);
        if ok && hdr.prn as i32 == dgs.prn {
            nhdr += 1;
        }
        if hdr.svc == L6_SVC_CLAS {
            nclas += 1;
        }
        n += 1;
        i += DGS_FRAME_LEN;
    }
    assert!(
        n == 60 && nprn[0] == 30 && nprn[1] == 30,
        "60 frames, 30 per PRN: n={n}"
    );
    assert_eq!(nhdr, 60, "SVN-700 equals header PRN");
    assert_eq!(nclas, 60, "every frame CLAS");
    assert!(
        tow_first == 197986.0 && tow_last == 198015.0,
        "tow big-endian"
    );
    assert!(
        nrs == 2 && tow_rs == 198000.0,
        "two RS failures at TOW 198000"
    );
}

#[test]
fn golden_dgs_rewrapped() {
    let buf = data("l6route_dgs_l6e.dgs");
    assert_eq!(buf.len(), 10160, "fixture readable");
    let mut n = 0;
    let mut nok = 0;
    let mut nweek = 0;
    let mut ntow = 0;
    let mut i = 0usize;
    while i + DGS_FRAME_LEN <= buf.len() {
        let dgs = match dgs_decode_l6(&buf[i..]) {
            Some(d) => d,
            None => {
                i += 1;
                continue;
            }
        };
        n += 1;
        if dgs.flag & DGS_FLAG_UNUSABLE == 0 {
            nok += 1;
        }
        if dgs.flag == DGS_FLAG_WEEK {
            nweek += 1;
        }
        if dgs.flag == DGS_FLAG_TOW {
            ntow += 1;
        }
        assert!(dgs.prn == 205 && dgs.week == 2446, "re-wrapped PRN/week");
        i += DGS_FRAME_LEN;
    }
    assert!(
        n == 32 && nok == 30 && nweek == 1 && ntow == 1,
        "30 usable + 2 flagged: n={n} nok={nok}"
    );
}

#[test]
fn golden_dgs_invalid() {
    let buf = data("l6route_ma10p.dgs");
    assert!(buf.len() >= DGS_FRAME_LEN, "fixture");
    let mut f = buf[..DGS_FRAME_LEN].to_vec();
    assert!(dgs_decode_l6(&f).is_some(), "reference frame valid");
    /* every single-byte corruption of the checksummed part rejected */
    let mut all_rejected = true;
    for i in 0..DGS_FRAME_LEN {
        let mut g = buf[..DGS_FRAME_LEN].to_vec();
        g[i] ^= 0x01;
        if dgs_decode_l6(&g).is_some() {
            all_rejected = false;
            break;
        }
    }
    assert!(all_rejected, "single-bit error in any byte rejected");
    f.copy_from_slice(&buf[..DGS_FRAME_LEN]);
    f[3] = 0x57;
    fix_checksum(&mut f);
    assert!(dgs_decode_l6(&f).is_none(), "other message id rejected");
    f.copy_from_slice(&buf[..DGS_FRAME_LEN]);
    f[4] = 0x00;
    fix_checksum(&mut f);
    assert!(dgs_decode_l6(&f).is_none(), "wrong payload length rejected");
    f.copy_from_slice(&buf[..DGS_FRAME_LEN]);
    f[9] = 64;
    fix_checksum(&mut f);
    assert!(dgs_decode_l6(&f).is_none(), "wrong data length rejected");
    f.copy_from_slice(&buf[..DGS_FRAME_LEN]);
    f[17] = DGS_FLAG_RS | DGS_FLAG_WEEK | DGS_FLAG_TOW;
    fix_checksum(&mut f);
    let d = dgs_decode_l6(&f).expect("flags reported, not applied");
    assert_eq!(d.flag, DGS_FLAG_UNUSABLE, "flag combination");
}

#[test]
fn golden_dgs_input_real() {
    let buf = data("l6route_ma10p.dgs");
    let mut inp = DgsInput::default();
    let mut n10 = 0;
    let mut nerr = 0;
    let mut n15 = 0;
    let mut n16 = 0;
    let mut n17 = 0;
    let mut nframe = 0;
    let mut tag = 0.0f64;
    let mut tag0 = 0.0;
    let mut tag1 = 0.0;
    let mut prn_seen = 0u8;
    for &b in buf.iter() {
        let ret = inp.input(b, None);
        match ret {
            10 => n10 += 1,
            15 => n15 += 1,
            16 => n16 += 1,
            17 => n17 += 1,
            -1 => nerr += 1,
            _ => {}
        }
        if inp.l6tag != tag || inp.cur_prn != prn_seen {
            if nframe == 0 && inp.l6tag != 0.0 {
                tag0 = inp.l6tag;
            }
            if inp.l6tag != 0.0 {
                tag = inp.l6tag;
                tag1 = tag;
                prn_seen = inp.cur_prn;
                nframe += 1;
            }
        }
    }
    assert!(
        n10 == 58 && nerr == 2,
        "58 CLAS frames, 2 RS failures: n10={n10} nerr={nerr}"
    );
    assert!(n15 == 0 && n16 == 0 && n17 == 0, "no other service");
    assert!(
        nframe == 58
            && tag0 == 2446.0 * 604800.0 + 197986.0
            && tag1 == 2446.0 * 604800.0 + 198015.0,
        "frame tags: nframe={nframe}"
    );
    assert!(
        inp.time_week == 2446 && inp.time_tow == 198015.0,
        "time from frame"
    );
    /* truncated then complete frame */
    let mut cut = buf[..100].to_vec();
    cut.extend_from_slice(&buf[DGS_FRAME_LEN..2 * DGS_FRAME_LEN]);
    let mut inp2 = DgsInput::default();
    let mut n10 = 0;
    let mut nerr = 0;
    for &b in cut.iter() {
        match inp2.input(b, None) {
            10 => n10 += 1,
            -1 => nerr += 1,
            _ => {}
        }
    }
    assert!(
        n10 == 1 && nerr == 0,
        "complete frame after truncated: n10={n10} nerr={nerr}"
    );
}

/* ---- test_input_rewrapped lane (fidelity: same stream through input_dgs
and input_ubx must deliver identical MADOCA/QZNMA routing) ---- */

use mrtk_core::time::Gtime;
use mrtk_rcv::mcssr::{init_mcssr, satno, Mcssr, Ssr, MAXSAT, SYS_QZS};
use mrtk_rcv::ubx::{input_ubx, UbxInput};

#[derive(Default)]
struct Feed {
    n: [i32; 18],
    nerr: i32,
    nframe: i32,
    nsat: i32,
}

fn feed_dgs(buf: &[u8], mc: &mut Mcssr, ssr: &mut Vec<Ssr>) -> Feed {
    let mut r = Feed::default();
    let mut inp = mrtk_rcv::dgs::DgsInput::default();
    let mut tag = 0.0f64;
    let mut prn = 0u8;
    for (bi, &b) in buf.iter().enumerate() {
        let _ = bi;
        let ret = {
            let mut l6e = |fr: &[u8]| -> i32 {
                mrtk_rcv::mcssr::decode_qzss_l6emsg(mc, fr, ssr.as_mut_slice())
            };
            let hook: Option<&mut mrtk_rcv::l6route::L6eHook> = Some(&mut l6e);
            inp.input(b, hook)
        };
        if (10..=17).contains(&ret) {
            r.n[ret as usize] += 1;
        }
        if ret == -1 {
            r.nerr += 1;
        }
        if (ret == 10 || ret == 16) && satno(SYS_QZS, inp.l6frame[4] as i32) == inp.ephsat {
            r.nsat += 1;
        }
        if inp.l6tag != tag || inp.l6frame[4] != prn {
            tag = inp.l6tag;
            prn = inp.l6frame[4];
            r.nframe += 1;
        }
    }
    r
}

fn feed_ubx(buf: &[u8], mc: &mut Mcssr, ssr: &mut Vec<Ssr>) -> Feed {
    let mut r = Feed::default();
    let mut inp = UbxInput::default();
    std::mem::swap(&mut inp.raw.mcssr, mc);
    std::mem::swap(&mut inp.raw.ssr, ssr);
    let mut tag = 0.0f64;
    let mut prn = 0u8;
    for &b in buf {
        let ret = input_ubx(&mut inp, b);
        if (10..=17).contains(&ret) {
            r.n[ret as usize] += 1;
        }
        if ret == -1 {
            r.nerr += 1;
        }
        if inp.raw.l6tag != tag || inp.raw.l6frame[4] != prn {
            tag = inp.raw.l6tag;
            prn = inp.raw.l6frame[4];
            r.nframe += 1;
        }
    }
    std::mem::swap(&mut inp.raw.mcssr, mc);
    std::mem::swap(&mut inp.raw.ssr, ssr);
    r
}

#[test]
fn golden_dgs_input_rewrapped() {
    let ubx = data("l6route_ubx_l6e.ubx");
    let dgs = data("l6route_dgs_l6e.dgs");
    /* fidelity: upstream decoder state is a static shared across both feeds —
    the UBX feed runs first, so the DGS feed inherits its assembly state */
    let mut mc = Mcssr::default();
    let mut ssr = vec![Ssr::default(); MAXSAT];
    init_mcssr(&mut mc, Gtime::gpst(2446, 0.0));
    let ru = feed_ubx(&ubx, &mut mc, &mut ssr);
    init_mcssr(&mut mc, Gtime::gpst(2446, 0.0));
    let rd = feed_dgs(&dgs, &mut mc, &mut ssr);
    assert!(
        rd.nframe == 30 && ru.nframe == 30 && rd.nerr == 0,
        "30 frames delivered: rd.nframe={} ru.nframe={} rd.nerr={}",
        rd.nframe,
        ru.nframe,
        rd.nerr
    );
    assert!(
        rd.n[15] > 0 && rd.n[15] == ru.n[15],
        "MADOCA-PPP SSR decoded as through input_ubx: {} vs {}",
        rd.n[15],
        ru.n[15]
    );
    assert!(
        rd.n[17] > 0 && rd.n[17] == ru.n[17],
        "QZNMA frames as through input_ubx: {} vs {}",
        rd.n[17],
        ru.n[17]
    );
    assert!(
        rd.n[10] == 0 && rd.n[16] == 0,
        "no L6E frame routed as CLAS or iono"
    );
    println!(
        "rewrapped: 15={} 17={} nframe={}",
        rd.n[15], rd.n[17], rd.nframe
    );
}

#[test]
fn shared_input_raw_dispatches_dgs_real_frame() {
    /* upstream input_raw STRFMT_DGS dispatches to input_dgs rather than
    requiring a protocol-specific input object. */
    let buf = data("l6route_ma10p.dgs");
    let mut raw = mrtk_rcv::sbf::Raw::default();
    let mut first = 0;
    for &b in &buf {
        first = mrtk_rcv::input_raw(&mut raw, mrtk_rcv::STRFMT_DGS, b);
        if first != 0 {
            break;
        }
    }
    assert_eq!(first, 10);
    assert_eq!(raw.ephsat, satno(SYS_QZS, 195));
    assert_eq!(raw.time, Gtime::gpst(2446, 197986.0));
    assert_eq!(raw.l6tag, 2446.0 * 604800.0 + 197986.0);
}

#[test]
fn shared_input_raw_dgs_real_stream_matches_frame_oracle_counts() {
    /* whole real capture through shared input_raw: the same 58 CLAS events and
    two Reed-Solomon failures as the legacy input-owner lane. */
    let buf = data("l6route_ma10p.dgs");
    let mut raw = mrtk_rcv::sbf::Raw::default();
    let mut n10 = 0;
    let mut nerr = 0;
    let mut last_tag = 0.0;
    for &b in &buf {
        match mrtk_rcv::input_raw(&mut raw, mrtk_rcv::STRFMT_DGS, b) {
            10 => {
                n10 += 1;
                last_tag = raw.l6tag;
            }
            -1 => nerr += 1,
            _ => {}
        }
    }
    assert_eq!((n10, nerr), (58, 2));
    assert_eq!(last_tag, 2446.0 * 604800.0 + 198015.0);
}
