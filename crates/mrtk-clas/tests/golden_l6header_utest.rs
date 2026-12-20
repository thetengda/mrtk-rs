//! golden reproduction of upstream utest_l6_header.c — header field extraction
//! exhaustive (256 msgid × 2 alert) and service classification vectors.

use mrtk_clas::l6::{l6_parse_header, L6Header, L6Service, L6_FRAME_LEN};

fn make_frame(prn: u8, msgid: u8, alert: bool, fill: u8) -> Vec<u8> {
    let mut f = vec![fill; L6_FRAME_LEN];
    f[0] = 0x1A;
    f[1] = 0xCF;
    f[2] = 0xFC;
    f[3] = 0x1D;
    f[4] = prn;
    f[5] = msgid;
    f[6] = (if alert { 0x80 } else { 0x00 }) | (fill & 0x7F);
    f
}

#[test]
fn fields_exhaustive() {
    let mut bad = 0;
    for msgid in 0..=255u8 {
        for alert in [false, true] {
            let f = make_frame(199, msgid, alert, 0x5C);
            let mut h = L6Header::default();
            l6_parse_header(&f, &mut h);
            if h.preamble != u32::from_be_bytes([f[0], f[1], f[2], f[3]]) {
                bad += 1;
            }
            if h.prn != f[4] {
                bad += 1;
            }
            if h.msgid != f[5] {
                bad += 1;
            }
            // upstream bit-level layout within byte5: vid 3 + fac 2 + csid 1 + anme 1 + sf 1
            if h.vid != (msgid >> 5) & 0x07 {
                bad += 1;
            }
            if h.fac != (msgid >> 3) & 0x03 {
                bad += 1;
            }
            if h.csid != (msgid >> 2) & 0x01 {
                bad += 1;
            }
            if h.anme != (msgid >> 1) & 0x01 {
                bad += 1;
            }
            if h.sf_ind != msgid & 0x01 {
                bad += 1;
            }
            if h.alert != (f[6] >> 7) & 0x01 {
                bad += 1;
            }
            if h.ptn != (f[5] & 0x06) >> 1 {
                bad += 1;
            }
        }
    }
    assert_eq!(bad, 0, "field extraction exhaustive: {bad} mismatches");
}

#[test]
fn classify_vectors() {
    let cases: [(u8, L6Service); 9] = [
        (0xA1, L6Service::Clas),
        (0xBE, L6Service::Clas),
        (0x48, L6Service::Madoca),
        (0x5A, L6Service::Madoca),
        (0x4D, L6Service::MadocaIono),
        (0x69, L6Service::Qznma),
        (0x20, L6Service::Unknown),
        (0xE0, L6Service::Unknown),
        (0x00, L6Service::Unknown),
    ];
    for (msgid, svc) in cases {
        let f = make_frame(195, msgid, false, 0x5C);
        let mut h = L6Header::default();
        assert!(l6_parse_header(&f, &mut h), "msgid {msgid:#x} preamble");
        assert_eq!(h.svc as u8, svc as u8, "msgid {msgid:#x} service");
    }
    // alert does not change the service
    let f = make_frame(195, 0xA1, true, 0x5C);
    let mut h = L6Header::default();
    l6_parse_header(&f, &mut h);
    assert_eq!(h.svc as u8, L6Service::Clas as u8);
    assert_eq!(h.alert, 1);
}

#[test]
fn classify_exhaustive() {
    let prns = [
        193u8, 194, 195, 196, 197, 199, 200, 201, 204, 205, 209, 210, 211,
    ];
    let mut bad = 0;
    let mut nnull = 0;
    for &prn in &prns {
        for msgid in 0..=255u8 {
            for alert in [false, true] {
                let vid = msgid >> 5;
                let exp = if vid == 5 {
                    L6Service::Clas
                } else if vid == 2 {
                    if (msgid & 0x04) != 0 {
                        L6Service::MadocaIono
                    } else {
                        L6Service::Madoca
                    }
                } else if vid == 3 {
                    L6Service::Qznma
                } else {
                    L6Service::Unknown
                };
                let f = make_frame(prn, msgid, alert, 0x5C);
                let mut h = L6Header::default();
                if !l6_parse_header(&f, &mut h) || h.svc as u8 != exp as u8 {
                    bad += 1;
                }
            }
        }
        // null message classified NULL whatever the PRN
        let f = make_frame(prn, 0x00, true, 0xAA);
        let mut h = L6Header::default();
        if l6_parse_header(&f, &mut h) && h.svc as u8 == L6Service::Null as u8 {
            nnull += 1;
        }
    }
    assert_eq!(
        bad, 0,
        "service classification exhaustive: {bad} mismatches"
    );
    assert_eq!(nnull, prns.len(), "null message for every PRN");
}
