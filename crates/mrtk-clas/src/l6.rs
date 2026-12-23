//! L6 frame layer — fidelity port of mrtklib src/data/mrtk_l6.c.
//! frame header parsing, null detection, PRN table, service classification.
//! bit/integer-exact by construction; no floating point involved.

pub const L6_PREAMBLE: u32 = 0x1ACFFC1D;
pub const L6_FRAME_LEN: usize = 218;
pub const L6_RAW_LEN: usize = 250;
pub const L6_HEADER_BITS: usize = 49;
pub const L6_DATA_BITS: usize = 1695;

pub const L6_VID_MADOCA: u8 = 2;
pub const L6_VID_QZNMA: u8 = 3;
pub const L6_VID_CLAS: u8 = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum L6Service {
    #[default]
    Unknown,
    Null,
    Clas,
    Madoca,
    MadocaIono,
    Qznma,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct L6Header {
    pub preamble: u32,
    pub prn: u8,
    pub msgid: u8,
    pub vid: u8,
    pub fac: u8,
    pub ptn: u8,
    pub csid: u8,
    pub anme: u8,
    pub sf_ind: u8,
    pub alert: u8,
    pub svc: L6Service,
}

/// fidelity: l6_is_null — byte 6 = alert bit + first 7 data bits "0101010"b = 0xAA
pub fn l6_is_null(frame: &[u8]) -> bool {
    if frame[5] != 0 || (frame[6] & 0x80) == 0 {
        return false;
    }
    frame[6..L6_FRAME_LEN].iter().all(|&b| b == 0xAA)
}

/// fidelity: l6_parse_header — returns true when preamble valid
pub fn l6_parse_header(frame: &[u8], h: &mut L6Header) -> bool {
    h.preamble = ((frame[0] as u32) << 24)
        | ((frame[1] as u32) << 16)
        | ((frame[2] as u32) << 8)
        | frame[3] as u32;
    h.prn = frame[4];
    h.msgid = frame[5];
    h.vid = (h.msgid >> 5) & 0x07;
    h.fac = (h.msgid >> 3) & 0x03;
    h.ptn = (h.msgid >> 1) & 0x03;
    h.csid = (h.msgid >> 2) & 0x01;
    h.anme = (h.msgid >> 1) & 0x01;
    h.sf_ind = h.msgid & 0x01;
    h.alert = (frame[6] >> 7) & 0x01;

    if h.preamble != L6_PREAMBLE {
        h.svc = L6Service::Unknown;
        return false;
    }
    h.svc = if l6_is_null(frame) {
        L6Service::Null
    } else if h.vid == L6_VID_CLAS {
        L6Service::Clas
    } else if h.vid == L6_VID_MADOCA {
        if h.csid != 0 {
            L6Service::MadocaIono
        } else {
            L6Service::Madoca
        }
    } else if h.vid == L6_VID_QZNMA {
        L6Service::Qznma
    } else {
        L6Service::Unknown
    };
    true
}

#[derive(Clone, Copy)]
pub struct L6PrnInfo {
    pub prn: u8,
    pub sat: &'static str,
    pub l6e: bool,
    pub svc: L6Service,
    pub iono_slot: i8,
    pub pair_prn: u8,
}

/// fidelity: clas_get_correct_fac — correction facility id encoded by the
/// vendor/pattern bits of the L6 message id
pub fn clas_get_correct_fac(msgid: u8) -> i32 {
    let fac = ((msgid & 0x18) >> 3) as i32;
    let ptn = ((msgid & 0x06) >> 1) as i32;
    if ptn == 0 {
        match fac {
            0 => 0,
            1 => 2,
            2 => 1,
            3 => 3,
            _ => -1,
        }
    } else {
        match fac {
            0 => 2,
            1 => 0,
            2 => 3,
            3 => 1,
            _ => -1,
        }
    }
}

/// fidelity: l6_prn_table
pub const L6_PRN_TABLE: &[L6PrnInfo] = &[
    L6PrnInfo {
        prn: 193,
        sat: "QZS1",
        l6e: false,
        svc: L6Service::Clas,
        iono_slot: -1,
        pair_prn: 0,
    },
    L6PrnInfo {
        prn: 194,
        sat: "QZS2",
        l6e: false,
        svc: L6Service::Clas,
        iono_slot: -1,
        pair_prn: 204,
    },
    L6PrnInfo {
        prn: 195,
        sat: "QZS4",
        l6e: false,
        svc: L6Service::Clas,
        iono_slot: -1,
        pair_prn: 205,
    },
    L6PrnInfo {
        prn: 196,
        sat: "QZS1R",
        l6e: false,
        svc: L6Service::Clas,
        iono_slot: -1,
        pair_prn: 206,
    },
    L6PrnInfo {
        prn: 197,
        sat: "QZS5",
        l6e: false,
        svc: L6Service::Clas,
        iono_slot: -1,
        pair_prn: 207,
    },
    L6PrnInfo {
        prn: 199,
        sat: "QZS3",
        l6e: false,
        svc: L6Service::Clas,
        iono_slot: -1,
        pair_prn: 209,
    },
    L6PrnInfo {
        prn: 200,
        sat: "QZS6",
        l6e: false,
        svc: L6Service::MadocaIono,
        iono_slot: 0,
        pair_prn: 210,
    },
    L6PrnInfo {
        prn: 201,
        sat: "QZS7",
        l6e: false,
        svc: L6Service::MadocaIono,
        iono_slot: 1,
        pair_prn: 211,
    },
    L6PrnInfo {
        prn: 204,
        sat: "QZS2",
        l6e: true,
        svc: L6Service::Madoca,
        iono_slot: -1,
        pair_prn: 194,
    },
    L6PrnInfo {
        prn: 205,
        sat: "QZS4",
        l6e: true,
        svc: L6Service::Madoca,
        iono_slot: -1,
        pair_prn: 195,
    },
    L6PrnInfo {
        prn: 206,
        sat: "QZS1R",
        l6e: true,
        svc: L6Service::Madoca,
        iono_slot: -1,
        pair_prn: 196,
    },
    L6PrnInfo {
        prn: 207,
        sat: "QZS5",
        l6e: true,
        svc: L6Service::Madoca,
        iono_slot: -1,
        pair_prn: 197,
    },
    L6PrnInfo {
        prn: 209,
        sat: "QZS3",
        l6e: true,
        svc: L6Service::Madoca,
        iono_slot: -1,
        pair_prn: 199,
    },
    L6PrnInfo {
        prn: 210,
        sat: "QZS6",
        l6e: true,
        svc: L6Service::Madoca,
        iono_slot: -1,
        pair_prn: 200,
    },
    L6PrnInfo {
        prn: 211,
        sat: "QZS7",
        l6e: true,
        svc: L6Service::Madoca,
        iono_slot: -1,
        pair_prn: 201,
    },
];

pub fn l6_prn_info(prn: i32) -> Option<&'static L6PrnInfo> {
    L6_PRN_TABLE.iter().find(|p| p.prn as i32 == prn)
}

/// fidelity: l6_service_expected
pub fn l6_service_expected(h: &L6Header) -> bool {
    if h.svc == L6Service::Null {
        return true;
    }
    let Some(info) = l6_prn_info(h.prn as i32) else {
        return false;
    };
    if info.l6e {
        return h.svc == L6Service::Madoca || h.svc == L6Service::Qznma;
    }
    h.svc == info.svc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prn_table_pairs() {
        // fidelity: l6_prn_table pair relationships (utest_clas_l6 test_l6prn vectors)
        let qzs2 = l6_prn_info(194).unwrap();
        assert_eq!(qzs2.sat, "QZS2");
        assert!(!qzs2.l6e);
        assert_eq!(qzs2.pair_prn, 204);
        let qzs2e = l6_prn_info(204).unwrap();
        assert!(qzs2e.l6e);
        assert_eq!(qzs2e.pair_prn, 194);
        assert_eq!(qzs2e.svc, L6Service::Madoca);
        // MADOCA iono slots only on L6D 200/201
        assert_eq!(l6_prn_info(200).unwrap().iono_slot, 0);
        assert_eq!(l6_prn_info(201).unwrap().iono_slot, 1);
        assert_eq!(l6_prn_info(210).unwrap().iono_slot, -1);
        assert!(l6_prn_info(192).is_none());
    }

    #[test]
    fn header_parse_clas() {
        // synthetic CLAS frame: preamble + prn 194 + vid 5 msgid + alert 0
        let mut frame = vec![0u8; L6_FRAME_LEN];
        frame[0] = 0x1A;
        frame[1] = 0xCF;
        frame[2] = 0xFC;
        frame[3] = 0x1D;
        frame[4] = 194;
        frame[5] = 5 << 5; // vid 5, rest 0
        frame[6] = 0x00;
        let mut h = L6Header::default();
        assert!(l6_parse_header(&frame, &mut h));
        assert_eq!(h.prn, 194);
        assert_eq!(h.vid, 5);
        assert_eq!(h.svc, L6Service::Clas);
        assert_eq!(h.alert, 0);
    }

    #[test]
    fn null_detection() {
        // fidelity: l6_is_null — msgid 0, byte6 alert 0, all data bytes 0xAA
        let mut frame = vec![0u8; L6_FRAME_LEN];
        frame[0] = 0x1A;
        frame[1] = 0xCF;
        frame[2] = 0xFC;
        frame[3] = 0x1D;
        frame[4] = 193;
        frame[5] = 0;
        for b in frame[6..].iter_mut() {
            *b = 0xAA;
        }
        assert!(l6_is_null(&frame));
        let mut h = L6Header::default();
        assert!(l6_parse_header(&frame, &mut h));
        assert_eq!(h.svc, L6Service::Null);
        frame[6] = 0x00;
        assert!(!l6_is_null(&frame));
    }

    #[test]
    fn service_expected() {
        let mut h = L6Header::default();
        h.prn = 194;
        h.svc = L6Service::Clas;
        assert!(l6_service_expected(&h));
        h.svc = L6Service::Madoca;
        assert!(!l6_service_expected(&h));
        // L6E prns accept MADOCA or QZNMA
        h.prn = 204;
        h.svc = L6Service::Madoca;
        assert!(l6_service_expected(&h));
        h.svc = L6Service::Qznma;
        assert!(l6_service_expected(&h));
        h.svc = L6Service::Clas;
        assert!(!l6_service_expected(&h));
        // null always expected
        h.svc = L6Service::Null;
        assert!(l6_service_expected(&h));
    }
}
