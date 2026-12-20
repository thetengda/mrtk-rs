//! fidelity: utest_madoca_l6gap.c — L6 message assembly across a lost frame:
//! the frame after a gap must not change decoded state; messages resume from
//! the next subframe indicator exactly as without the loss

use mrtk_rcv::miono::{init_miono, input_qzssl6d, MdcL6d};
use mrtk_rcv::sbf::{input_sbf, Raw};

fn data(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/* SBF QZSRawL6 block scan — fidelity: the utest l6block() scan */
fn l6block(buf: &[u8], i: usize) -> Option<(usize, i32, i32)> {
    if i + 8 > buf.len() || buf[i] != b'$' || buf[i + 1] != b'@' {
        return None;
    }
    let id = (buf[i + 4] as u32 | ((buf[i + 5] as u32) << 8)) & 0x1fff;
    if id != 4069 && id != 4270 && id != 4271 {
        return None;
    }
    let blen = buf[i + 6] as usize | ((buf[i + 7] as usize) << 8);
    if blen < 272 || i + blen > buf.len() {
        return None;
    }
    let tow = u32::from_le_bytes([buf[i + 8], buf[i + 9], buf[i + 10], buf[i + 11]]) as i32;
    Some((blen, tow, 0))
}

fn first_time(buf: &[u8]) -> (i32, i32) {
    /* (week, tow_ms) of the first L6 block */
    for i in 0..buf.len() {
        if l6block(buf, i).is_some() {
            let week = buf[i + 12] as i32 | ((buf[i + 13] as i32) << 8);
            let tow = u32::from_le_bytes([buf[i + 8], buf[i + 9], buf[i + 10], buf[i + 11]]) as i32;
            return (week, tow);
        }
    }
    (0, 0)
}

fn prn_of(buf: &[u8], i: usize) -> i32 {
    /* svid at block+8+6 */
    buf[i + 14] as i32 - 180 + 192
}

fn run_l6e(buf: &[u8], drop: Option<[i32; 2]>, tchk: i32, tcount: i32, changed: &mut bool) -> i32 {
    let (week, tow_ms) = first_time(buf);
    let t0 = tow_ms / 1000;
    let mut raw = Raw::default();
    mrtk_rcv::mcssr::init_mcssr(
        &mut raw.mcssr,
        mrtk_core::time::Gtime::gpst(week, tow_ms as f64 * 1e-3),
    );
    let mut n = 0;
    let mut i = 0usize;
    let mut saved: Option<Vec<mrtk_rcv::mcssr::Ssr>> = None;
    while i < buf.len() {
        let (blen, towm, _p) = match l6block(buf, i) {
            Some(v) => v,
            None => {
                i += 1;
                continue;
            }
        };
        let tow = towm / 1000;
        let prn = prn_of(buf, i);
        if tow < t0 + 1
            || (prn == 205
                && drop.is_some()
                && (tow == t0 + drop.unwrap()[0] || tow == t0 + drop.unwrap()[1]))
        {
            i += blen;
            continue;
        }
        if prn == 205 && tow == t0 + tchk {
            saved = Some(raw.ssr.clone());
        }
        for k in 0..blen {
            let ret = input_sbf(&mut raw, buf[i + k]);
            if ret == 15 && tow >= t0 + tcount {
                n += 1;
            }
        }
        if prn == 205 && tow == t0 + tchk {
            if let Some(sv) = saved.take() {
                for (a, b) in sv.iter().zip(raw.ssr.iter()) {
                    if a.t0
                        .iter()
                        .zip(b.t0.iter())
                        .any(|(x, y)| x.sec != y.sec || x.frac != y.frac)
                        || a.deph != b.deph
                        || a.dclk != b.dclk
                        || a.cbias != b.cbias
                        || a.pbias != b.pbias
                    {
                        *changed = true;
                    }
                }
            }
        }
        i += blen;
    }
    n
}

fn run_iono(buf: &[u8], drop: Option<[i32; 2]>, tchk: i32, tcount: i32, changed: &mut bool) -> i32 {
    let (week, tow_ms) = first_time(buf);
    let t0 = tow_ms / 1000;
    let mut raw = Raw::default();
    let mut mdc = MdcL6d::default();
    init_miono(
        &mut mdc,
        mrtk_core::time::Gtime::gpst(week, tow_ms as f64 * 1e-3),
    );
    mdc.time = mrtk_core::time::Gtime::gpst(week, tow_ms as f64 * 1e-3);
    let mut n = 0;
    let mut i = 0usize;
    let mut saved: Option<mrtk_rcv::miono::MionoRegion> = None;
    while i < buf.len() {
        let (blen, towm, _p) = match l6block(buf, i) {
            Some(v) => v,
            None => {
                i += 1;
                continue;
            }
        };
        let tow = towm / 1000;
        let prn = prn_of(buf, i);
        if tow < t0 + 1
            || (prn == 200
                && drop.is_some()
                && (tow == t0 + drop.unwrap()[0] || tow == t0 + drop.unwrap()[1]))
        {
            i += blen;
            continue;
        }
        let mut ret = 0;
        for k in 0..blen {
            ret = input_sbf(&mut raw, buf[i + k]);
        }
        if ret == 16 {
            if tow == t0 + tchk {
                saved = Some(mdc.re.clone());
            }
            mdc.ftag = raw.l6tag;
            for k in 0..218 {
                if input_qzssl6d(&mut mdc, raw.l6frame[k]) == 10 && tow >= t0 + tcount {
                    n += 1;
                }
            }
            if tow == t0 + tchk {
                if let Some(sv) = saved.take() {
                    for (a, b) in sv.area.iter().zip(mdc.re.area.iter()) {
                        if a.avalid != b.avalid
                            || a.type_ != b.type_
                            || a.ref_ != b.ref_
                            || a.span != b.span
                        {
                            *changed = true;
                        }
                        for (sa, sb) in a.sat.iter().zip(b.sat.iter()) {
                            if sa.sqi != sb.sqi || sa.coef != sb.coef {
                                *changed = true;
                            }
                        }
                    }
                }
            }
        }
        i += blen;
    }
    n
}

#[test]
fn golden_madoca_l6gap() {
    /* (1) L6E: lose the last frame of the ST7 message (t0+10) and the head of
    the next (t0+11) */
    {
        let buf = data("l6route_g5.sbf");
        let mut changed = false;
        let n0 = run_l6e(&buf, None, 12, 18, &mut changed);
        assert!(
            n0 > 0,
            "L6E: messages decoded from the ST3 message at t0+18 on"
        );
        let mut changed = false;
        let n1 = run_l6e(&buf, Some([10, 11]), 12, 18, &mut changed);
        assert!(
            !changed,
            "L6E: the frame after the gap must not change rtcm->ssr"
        );
        assert_eq!(
            n1, n0,
            "L6E: messages from the next subframe indicator decode as without the loss"
        );
        println!("(1) L6E PRN 205: decoded {n1}/{n0}");
    }
    /* (2) L6D iono: lose the second frame of the first coverage message */
    {
        let buf = data("l6route_iono.sbf");
        let mut changed = false;
        let n0 = run_iono(&buf, None, 4, 6, &mut changed);
        assert!(
            n0 > 0,
            "iono: messages decoded from the coverage message at t0+6 on"
        );
        let mut changed = false;
        let n1 = run_iono(&buf, Some([2, 3]), 4, 6, &mut changed);
        assert!(
            !changed,
            "iono: the frame after the gap must not change the decoded region"
        );
        assert_eq!(
            n1, n0,
            "iono: messages from the next subframe indicator decode as without the loss"
        );
        println!("(2) L6D iono PRN 200: decoded {n1}/{n0}");
    }
}
