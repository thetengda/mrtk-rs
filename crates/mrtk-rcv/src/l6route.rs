//! fidelity: mrtk_l6.c + decode_qzss_l6frame (mrtk_rcvraw.c) — L6 frame
//! classification and service routing. Return codes: 10 CLAS frame, 15 MADOCA
//! SSR decoded, 16 MADOCA iono, 17 QZNMA; the CLAS/iono/QZNMA lanes are pure
//! routing (their decoders run downstream in the demux).

pub const L6_FRAME_LEN: usize = 250; /* L6_RAW_LEN upstream (with RS parity); the bare frame is 218 */
pub const L6_PREAMBLE: u32 = 0x1ACFFC1D;
pub const L6_VID_MADOCA: i32 = 2;
pub const L6_VID_QZNMA: i32 = 3;
pub const L6_VID_CLAS: i32 = 5;

pub const L6_SVC_UNKNOWN: i32 = 0;
pub const L6_SVC_NULL: i32 = 1;
pub const L6_SVC_CLAS: i32 = 2;
pub const L6_SVC_MADOCA: i32 = 3;
pub const L6_SVC_MADOCA_IONO: i32 = 4;
pub const L6_SVC_QZNMA: i32 = 5;

#[derive(Default, Clone, Copy)]
pub struct L6Header {
    pub preamble: u32,
    pub prn: u8,
    pub msgid: u8,
    pub vid: i32,
    pub fac: i32,
    pub ptn: i32,
    pub csid: i32,
    pub anme: i32,
    pub sf_ind: i32,
    pub alert: i32,
    pub svc: i32,
}

/// fidelity: l6_is_null — alert bit plus all-0xAA data
pub fn l6_is_null(frame: &[u8]) -> bool {
    if frame[5] != 0 || frame[6] & 0x80 == 0 {
        return false;
    }
    for i in 6..L6_FRAME_LEN {
        if frame[i] != 0xAA {
            return false;
        }
    }
    true
}

/// fidelity: l6_parse_header — service classification from vid/csid
pub fn l6_parse_header(frame: &[u8]) -> (bool, L6Header) {
    let mut h = L6Header {
        preamble: ((frame[0] as u32) << 24)
            | ((frame[1] as u32) << 16)
            | ((frame[2] as u32) << 8)
            | frame[3] as u32,
        prn: frame[4],
        msgid: frame[5],
        ..Default::default()
    };
    h.vid = ((h.msgid >> 5) & 0x07) as i32;
    h.fac = ((h.msgid >> 3) & 0x03) as i32;
    h.ptn = ((h.msgid >> 1) & 0x03) as i32;
    h.csid = ((h.msgid >> 2) & 0x01) as i32;
    h.anme = ((h.msgid >> 1) & 0x01) as i32;
    h.sf_ind = (h.msgid & 0x01) as i32;
    h.alert = ((frame[6] >> 7) & 0x01) as i32;
    if h.preamble != L6_PREAMBLE {
        h.svc = L6_SVC_UNKNOWN;
        return (false, h);
    }
    if l6_is_null(frame) {
        h.svc = L6_SVC_NULL;
    } else if h.vid == L6_VID_CLAS {
        h.svc = L6_SVC_CLAS;
    } else if h.vid == L6_VID_MADOCA {
        h.svc = if h.csid != 0 {
            L6_SVC_MADOCA_IONO
        } else {
            L6_SVC_MADOCA
        };
    } else if h.vid == L6_VID_QZNMA {
        h.svc = L6_SVC_QZNMA;
    } else {
        h.svc = L6_SVC_UNKNOWN;
    }
    (true, h)
}

struct L6PrnInfo {
    prn: i32,
    l6e: i32,
    svc: i32,
}

/// fidelity: l6_prn_table — nominal assignments
const L6_PRN_TABLE: [L6PrnInfo; 15] = [
    L6PrnInfo {
        prn: 193,
        l6e: 0,
        svc: L6_SVC_CLAS,
    },
    L6PrnInfo {
        prn: 194,
        l6e: 0,
        svc: L6_SVC_CLAS,
    },
    L6PrnInfo {
        prn: 195,
        l6e: 0,
        svc: L6_SVC_CLAS,
    },
    L6PrnInfo {
        prn: 196,
        l6e: 0,
        svc: L6_SVC_CLAS,
    },
    L6PrnInfo {
        prn: 197,
        l6e: 0,
        svc: L6_SVC_CLAS,
    },
    L6PrnInfo {
        prn: 199,
        l6e: 0,
        svc: L6_SVC_CLAS,
    },
    L6PrnInfo {
        prn: 200,
        l6e: 0,
        svc: L6_SVC_MADOCA_IONO,
    },
    L6PrnInfo {
        prn: 201,
        l6e: 0,
        svc: L6_SVC_MADOCA_IONO,
    },
    L6PrnInfo {
        prn: 204,
        l6e: 1,
        svc: L6_SVC_MADOCA,
    },
    L6PrnInfo {
        prn: 205,
        l6e: 1,
        svc: L6_SVC_MADOCA,
    },
    L6PrnInfo {
        prn: 206,
        l6e: 1,
        svc: L6_SVC_MADOCA,
    },
    L6PrnInfo {
        prn: 207,
        l6e: 1,
        svc: L6_SVC_MADOCA,
    },
    L6PrnInfo {
        prn: 209,
        l6e: 1,
        svc: L6_SVC_MADOCA,
    },
    L6PrnInfo {
        prn: 210,
        l6e: 1,
        svc: L6_SVC_MADOCA,
    },
    L6PrnInfo {
        prn: 211,
        l6e: 1,
        svc: L6_SVC_MADOCA,
    },
];

/// fidelity: l6_service_expected — nominal service per PRN (null passes)
pub fn l6_service_expected(h: &L6Header) -> bool {
    if h.svc == L6_SVC_NULL {
        return true;
    }
    let info = L6_PRN_TABLE.iter().find(|i| i.prn == h.prn as i32);
    let info = match info {
        Some(i) => i,
        None => return false,
    };
    if info.l6e != 0 {
        return h.svc == L6_SVC_MADOCA || h.svc == L6_SVC_QZNMA;
    }
    h.svc == info.svc
}

pub type L6eHook<'a> = dyn FnMut(&[u8]) -> i32 + 'a;

/// fidelity: decode_qzss_l6frame — routing only; the MADOCA SSR body decode
/// (decode_qzss_l6emsg -> 15) lands with the MADOCA campaign. The `l6e_decode`
/// hook keeps the routing semantics exact once the decoder exists.
pub fn decode_qzss_l6frame(
    buff: &[u8],
    is_l6d: bool,
    _tag: f64,
    mut l6e_decode: Option<&mut L6eHook<'_>>,
) -> i32 {
    let (_ok, hdr) = l6_parse_header(buff);
    let _ = l6_service_expected(&hdr);
    match hdr.svc {
        L6_SVC_CLAS => 10,
        L6_SVC_MADOCA_IONO => 16,
        L6_SVC_QZNMA => 17,
        L6_SVC_MADOCA => {
            let ret = l6e_decode.as_mut().map(|f| f(buff)).unwrap_or(0);
            if ret == 10 {
                15
            } else {
                ret
            }
        }
        L6_SVC_NULL => {
            if is_l6d {
                0 /* L6D null dropped before the CLAS demux */
            } else {
                let ret = l6e_decode.as_mut().map(|f| f(buff)).unwrap_or(0);
                if ret == 10 {
                    15
                } else {
                    ret
                }
            }
        }
        _ => 0,
    }
}
