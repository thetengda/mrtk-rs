//! fidelity: utest_l6_route.c route lanes — per-format L6 routing counts for
//! real captures (CLAS/MADOCA-iono/QZNMA) and null-frame nowhere-routing.
//! Deferral (ledger-noted): the clas_input_cssr reject/null lanes (CLAS
//! internals) and rtksvr_ssr_applicable lanes (rtksvr subsystem) are not part
//! of this reproduction

use mrtk_rcv::sbf::{input_sbf, rtk_crc16, Raw};
use mrtk_rcv::ubx::{input_ubx, UbxInput};

const L6_FRAME_LEN: usize = 218;
const L6_RAW_LEN: usize = 250;

fn data(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/* fidelity: route_buf — count return codes 10/15/16/17; SBF lane also checks
ephsat consistency against the block SVID */
fn route_buf(buf: &[u8], ubx: bool, n: &mut [i32; 18]) {
    for v in n.iter_mut() {
        *v = 0;
    }
    if ubx {
        let mut inp = UbxInput::default();
        for &b in buf {
            let ret = input_ubx(&mut inp, b);
            if (10..=17).contains(&ret) {
                n[ret as usize] += 1;
            }
        }
    } else {
        let mut raw = Raw::default();
        for (i, &b) in buf.iter().enumerate() {
            let ret = input_sbf(&mut raw, b);
            if (10..=17).contains(&ret) {
                n[ret as usize] += 1;
            }
            if ret == 10 || ret == 16 {
                /* fidelity: ephsat must equal the SVID-derived satellite of the
                block that completed at this byte */
                let start = i + 1 - raw.len;
                let svid = buf[start + 14] as i32;
                let prn = svid - 180 + 192;
                if raw.ephsat != mrtk_rcv::mcssr::satno(mrtk_rcv::mcssr::SYS_QZS, prn) {
                    n[0] += 1;
                }
            }
        }
    }
}

fn make_null(frame: &mut [u8]) {
    frame[5] = 0;
    for b in frame[6..L6_FRAME_LEN].iter_mut() {
        *b = 0xAA;
    }
}

/* fidelity: nullify_stream — rewrite every L6 frame in the stream as a null
frame, fixing the container checksum; returns frames nulled */
fn nullify_stream(buf: &mut [u8], ubx: bool) -> i32 {
    let mut nnull = 0;
    let len = buf.len() as i64;
    let mut i = 0i64;
    while i + 8 <= len {
        let iu = i as usize;
        if ubx {
            if buf[iu] != 0xB5 || buf[iu + 1] != 0x62 {
                i += 1;
                continue;
            }
            let n = buf[iu + 4] as i64 | ((buf[iu + 5] as i64) << 8);
            if i + 8 + n > len {
                break;
            }
            if buf[iu + 2] == 0x02 && buf[iu + 3] == 0x73 && n >= 14 + L6_RAW_LEN as i64 {
                let frame_off = iu + 6 + 14;
                make_null(&mut buf[frame_off..frame_off + L6_FRAME_LEN]);
                let mut a = 0u8;
                let mut b = 0u8;
                for k in 2..(6 + n) as usize {
                    a = a.wrapping_add(buf[iu + k]);
                    b = b.wrapping_add(a);
                }
                buf[iu + 6 + n as usize] = a;
                buf[iu + 7 + n as usize] = b;
                nnull += 1;
            }
            i += 8 + n;
        } else {
            if buf[iu] != b'$' || buf[iu + 1] != b'@' {
                i += 1;
                continue;
            }
            let id = (buf[iu + 4] as i64 | ((buf[iu + 5] as i64) << 8)) & 0x1FFF;
            let n = buf[iu + 6] as i64 | ((buf[iu + 7] as i64) << 8);
            if n < 8 || i + n > len {
                break;
            }
            if (id == 4069 || id == 4270 || id == 4271) && n >= 272 {
                /* NAVBits from block byte 20: big-endian 32-bit words stored
                little-endian within each word */
                let mut frame = [0u8; L6_FRAME_LEN];
                for k in 0..L6_FRAME_LEN {
                    frame[k] = buf[iu + 20 + 4 * (k / 4) + 3 - k % 4];
                }
                make_null(&mut frame);
                for k in 0..L6_FRAME_LEN {
                    buf[iu + 20 + 4 * (k / 4) + 3 - k % 4] = frame[k];
                }
                let crc = rtk_crc16(&buf[iu + 4..iu + n as usize]);
                buf[iu + 2] = (crc & 0xFF) as u8;
                buf[iu + 3] = (crc >> 8) as u8;
                nnull += 1;
            }
            i += n;
        }
    }
    nnull
}

fn test_route(file: &str, ubx: bool, n10: i32, n16: i32, n17: i32, need15: bool) {
    let buf = data(file);
    let mut n = [0i32; 18];
    route_buf(&buf, ubx, &mut n);
    assert_eq!(n[10], n10, "{file}: CLAS frames -> 10");
    assert_eq!(n[16], n16, "{file}: MADOCA iono frames -> 16");
    assert_eq!(n[17], n17, "{file}: QZNMA frames -> 17");
    assert_eq!(n[0], 0, "{file}: ephsat set for every L6D frame");
    if need15 {
        assert!(n[15] > 0, "{file}: MADOCA SSR decoded -> 15 ({})", n[15]);
    }
    println!(
        "ok  : {file:<22} 10={} 15={} 16={} 17={}",
        n[10], n[15], n[16], n[17]
    );
}

fn test_route_null(file: &str, ubx: bool, nframe: i32) {
    let mut buf = data(file);
    let nnull = nullify_stream(&mut buf, ubx);
    assert_eq!(nnull, nframe, "{file}: frames nulled");
    let mut n = [0i32; 18];
    route_buf(&buf, ubx, &mut n);
    assert!(
        n[10] == 0 && n[15] == 0 && n[16] == 0 && n[17] == 0,
        "{file} (null): frames routed nowhere"
    );
    println!("ok  : {file:<22} null frames routed nowhere ({nnull})");
}

#[test]
fn golden_l6_route() {
    test_route("l6route_g5.sbf", false, 60, 0, 12, true);
    test_route("l6route_iono.sbf", false, 0, 30, 0, false);
    test_route("l6route_mcla.sbf", false, 30, 0, 0, false);
    test_route("l6route_d9c.ubx", true, 60, 0, 0, false);
    test_route("l6route_ubx_iono.ubx", true, 0, 30, 0, false);
    test_route("l6route_sbf_197.sbf", false, 30, 0, 0, false);
    test_route("l6route_sbf_src0.sbf", false, 30, 0, 0, false);
    test_route_null("l6route_d9c.ubx", true, 60);
    test_route_null("l6route_mcla.sbf", false, 30);
    test_route_null("l6route_g5.sbf", false, 120);
}
