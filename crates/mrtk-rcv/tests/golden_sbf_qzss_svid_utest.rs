//! fidelity: utest_sbf_qzss_svid.c — QZSS SVID-to-PRN mapping through the
//! MeasEpoch (4027), QZSRawL1CA (4066 LNAV chain) and QZSNav (4095) blocks.
//! SVID 187/188/190 -> PRN 199/200/202

use mrtk_rcv::sbf::*;

const ID_MEASEPOCH: u16 = 4027;
const ID_QZSRAWL1CA: u16 = 4066;
const ID_QZSNAV: u16 = 4095;
const SVIDS: [u8; 3] = [187, 188, 190];
const PRNS: [i32; 3] = [199, 200, 202];

fn data_file(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
fn blk_id(blk: &[u8]) -> u16 {
    (u16::from(blk[4]) | u16::from(blk[5]) << 8) & 0x1FFF
}
fn blk_len(blk: &[u8]) -> usize {
    usize::from(blk[6]) | usize::from(blk[7]) << 8
}
fn blk_all(buf: &[u8]) -> bool {
    let mut i = 0usize;
    while i + 8 <= buf.len() {
        let n = blk_len(&buf[i..]);
        if n < 8 || i + n > buf.len() {
            break;
        }
        i += n;
    }
    !buf.is_empty() && i == buf.len()
}
fn set_crc(blk: &mut [u8]) {
    let len = blk_len(blk);
    let crc = rtk_crc16(&blk[4..len]);
    blk[2] = (crc & 0xFF) as u8;
    blk[3] = (crc >> 8) as u8;
}
fn feed(raw: &mut Raw, blk: &[u8]) -> i32 {
    let mut ret = 0;
    for &b in blk.iter().take(blk_len(blk)) {
        ret = input_sbf(raw, b);
    }
    ret
}
fn qzs_sat(prn: i32) -> i32 {
    mrtk_rtcm::msm::satno_of(16, prn)
}

/* rewrite the SVID of the main-antenna Type-1 sub-blocks */
fn measepoch_set_svid(blk: &mut [u8], from: u8, to: u8) -> usize {
    let n1 = blk[14] as usize;
    let len1 = blk[15] as usize;
    let len2 = blk[16] as usize;
    let total = blk_len(blk);
    let mut n = 0;
    let mut p = 20usize;
    for _ in 0..n1 {
        if p + 20 > total {
            break;
        }
        if blk[p + 1] >> 5 == 0 && blk[p + 2] == from {
            blk[p + 2] = to;
            n += 1;
        }
        p += len1 + len2 * blk[p + 19] as usize;
    }
    set_crc(blk);
    n
}

#[test]
fn golden_sbf_qzss_svid_measepoch() {
    let buf = data_file("sbfqzs_g5.sbf");
    assert!(blk_all(&buf), "measepoch: whole-block layout");
    let mut off = 0usize;
    let mut src: Option<&[u8]> = None;
    while off + 8 <= buf.len() {
        let n = blk_len(&buf[off..]);
        if n < 8 || off + n > buf.len() {
            break;
        }
        if blk_id(&buf[off..]) == ID_MEASEPOCH {
            src = Some(&buf[off..off + n]);
            break;
        }
        off += n;
    }
    let src = src.expect("measepoch: MeasEpoch present in sbfqzs_g5.sbf");
    for i in 0..3 {
        let mut blk = src.to_vec();
        if SVIDS[i] == 190 {
            assert_eq!(
                measepoch_set_svid(&mut blk, 188, 190),
                1,
                "measepoch: one SVID 188 sub-block"
            );
        }
        let sat = qzs_sat(PRNS[i]);
        let mut raw = Raw::default();
        let r = feed(&mut raw, &blk);
        let sats: Vec<i32> = raw.obs.data.iter().take(raw.obs.n).map(|d| d.sat).collect();
        assert!(
            r == 1 && raw.obs.data.iter().take(raw.obs.n).any(|d| d.sat == sat),
            "measepoch: SVID {} -> PRN {} ret={r} n={} sats={sats:?}",
            SVIDS[i],
            PRNS[i],
            raw.obs.n
        );
    }
}

#[test]
fn golden_sbf_qzss_svid_qzsrawl1ca() {
    let src = data_file("sbfqzs_g5.sbf");
    assert!(blk_all(&src), "qzsrawl1ca: whole-block layout");
    for i in 0..3 {
        let mut buf = src.clone();
        let from = if SVIDS[i] == 190 { 188 } else { SVIDS[i] };
        let sat = qzs_sat(PRNS[i]);
        let mut raw = Raw::default();
        let mut n = 0;
        let mut off = 0usize;
        while off + 8 <= buf.len() {
            let blen = blk_len(&buf[off..]);
            if blen < 8 || off + blen > buf.len() {
                break;
            }
            if blk_id(&buf[off..]) == ID_QZSRAWL1CA && buf[off + 14] == from {
                buf[off + 14] = SVIDS[i];
                set_crc(&mut buf[off..off + blen]);
                if feed(&mut raw, &buf[off..off + blen]) == 2 && raw.ephsat == sat {
                    n += 1;
                }
            }
            off += blen;
        }
        assert!(
            n == 1 && raw.nav_eph[(sat - 1) as usize].sat == sat,
            "qzsrawl1ca: SVID {} -> PRN {} (n={n})",
            SVIDS[i],
            PRNS[i]
        );
    }
}

#[test]
fn golden_sbf_qzss_svid_qzsnav() {
    let mut blk = data_file("sbfqzs_malib.sbf");
    assert!(
        blk_all(&blk) && blk_id(&blk) == ID_QZSNAV,
        "qzsnav: read the QZSNav of sbfqzs_malib.sbf"
    );
    for i in 0..3 {
        blk[14] = SVIDS[i];
        set_crc(&mut blk);
        let sat = qzs_sat(PRNS[i]);
        let mut raw = Raw::default();
        assert!(
            feed(&mut raw, &blk) == 2
                && raw.ephsat == sat
                && raw.nav_eph[(sat - 1) as usize].sat == sat,
            "qzsnav: SVID {} -> PRN {}",
            SVIDS[i],
            PRNS[i]
        );
    }
}
