//! fidelity: mrtk_rtcm.c rtcm_t control struct — large allocations are boxed
//! (upstream rtcm_t is ~7.5 MB: never place on the stack)

use crate::frame::crc24q;
use crate::frame::{getbitu, setbitu};
use crate::lclcorr::LclBlock;
use crate::msm::{sigplan_default, Obs, SigPlan};
use crate::ssr::Ssr;
use mrtk_core::time::Gtime;
use mrtk_nav::eph::{Eph, Geph};

pub const RTCM3PREAMB: u8 = 0xD3;

pub struct Rtcm {
    pub buff: [u8; 1200],
    pub nbyte: usize,
    /// fidelity: rtcm->word — the 30-bit assembly register of the rtcm2 lane
    pub word: u32,
    /// fidelity: rtcm->loss — loss-of-lock counters indexed (sat-1)*10+band
    pub loss: [u16; 256 * 10],
    pub len: usize,
    pub time: Gtime,
    pub nbit: usize,
    /// iono/trop corrections; lazily allocated on the first 2001-2016 message
    pub lclblk: Option<Box<LclBlock>>,
    pub obs: Obs,
    /// fidelity: rtcm->ssr — output SSR correction store indexed sat-1
    pub ssr: Vec<Ssr>,
    /// fidelity: rtcm->msg — NUL-terminated special message bytes of type1029
    pub msg: [u8; 128],
    /// fidelity: rtcm->nmsg2/nmsg3 — decoded-message counters; slot0 is other
    pub nmsg2: [u32; 100],
    pub nmsg3: [u32; 400],
    pub sigplan: SigPlan,
    pub staid: i32,
    pub staid_recv: i32,
    pub seqno: i32,
    pub obsflag: i32,
    /// carrier-phase integer-cycle offsets, indexed (sat-1)*8+slot
    pub glo_fcn: [u8; 64],
    pub cp: [f64; 256 * 10],
    /// per-satellite lock counters for loss-of-lock detection
    pub lock: [u16; 256 * 10],
    /// last loss-of-lock reset times, indexed (sat-1)*8+slot
    pub lltime: [Gtime; 256 * 10],
    /// ephemeris store (upstream rtcm->nav indexed arrays) + decode indices
    pub nav_eph: Vec<Eph>,
    pub nav_geph: Vec<Geph>,
    pub ephsat: i32,
    pub ephset: i32,
    /// decode-time option string (-EPHALL/-STA=)
    pub opt: String,
    /// station descriptor fields of type 1005-1008/1033
    pub sta_name: String,
    pub sta_antdes: String,
    pub sta_antsetup: i32,
    pub sta_antsno: String,
    pub sta_rectype: String,
    pub sta_recver: String,
    pub sta_recsno: String,
    /// fidelity: rtcm->sta GLONASS code-phase alignment/bias fields of type1230
    pub sta_glo_cp_align: i32,
    pub sta_glo_cp_bias: [f64; 4],
    /// GPS UTC parameters decoded by RTCM2 type14.
    pub utc_gps: [f64; 8],
    /// fidelity: rtcm->sta position/delta fields of type 1005/1006
    pub sta_itrf: i32,
    pub sta_deltype: i32,
    pub sta_pos: [f64; 3],
    pub sta_del: [f64; 3],
    pub sta_hgt: f64,
}

impl Default for Rtcm {
    fn default() -> Self {
        Rtcm {
            buff: [0; 1200],
            nbyte: 0,
            word: 0,
            loss: [0; 256 * 10],
            len: 0,
            time: Gtime::default(),
            nbit: 0,
            obs: Obs::default(),
            ssr: (0..231).map(|_| Ssr::default()).collect(),
            msg: [0; 128],
            nmsg2: [0; 100],
            nmsg3: [0; 400],
            sigplan: sigplan_default(),
            staid: 0,
            staid_recv: 0,
            seqno: 0,
            obsflag: 0,
            glo_fcn: [0; 64],
            cp: [0.0; 256 * 10],
            lock: [0; 256 * 10],
            lltime: [Gtime::default(); 256 * 10],
            lclblk: None,
            nav_eph: vec![Eph::default(); 231 * 2],
            nav_geph: vec![Geph::default(); 27],
            ephsat: 0,
            ephset: 0,
            opt: String::new(),
            sta_name: String::new(),
            sta_antdes: String::new(),
            sta_antsetup: 0,
            sta_antsno: String::new(),
            sta_rectype: String::new(),
            sta_recver: String::new(),
            sta_recsno: String::new(),
            sta_glo_cp_align: 0,
            sta_glo_cp_bias: [0.0; 4],
            utc_gps: [0.0; 8],
            sta_itrf: 0,
            sta_deltype: 0,
            sta_pos: [0.0; 3],
            sta_del: [0.0; 3],
            sta_hgt: 0.0,
        }
    }
}

/// fidelity: init_rtcm — an existing lclblk allocation is preserved across re-init
pub fn init_rtcm(rtcm: &mut Rtcm) -> bool {
    let keep = rtcm.lclblk.take();
    *rtcm = Rtcm::default();
    rtcm.lclblk = keep;
    true
}

/// fidelity: free_rtcm — frees + clears lclblk; a second call is safe
pub fn free_rtcm(rtcm: &mut Rtcm) {
    rtcm.lclblk = None;
}

/// fidelity: rtcm_lclblk — allocates on first use
pub fn rtcm_lclblk(rtcm: &mut Rtcm) -> &mut LclBlock {
    if rtcm.lclblk.is_none() {
        rtcm.lclblk = Some(Box::new(LclBlock::new()));
    }
    rtcm.lclblk.as_deref_mut().unwrap()
}

/// fidelity: input_rtcm3 — byte-by-byte frame synchronization and CRC check;
/// returns the decode status of completed messages (0: no message)
pub fn input_rtcm3(rtcm: &mut Rtcm, data: u8) -> i32 {
    if rtcm.nbyte == 0 {
        if data != RTCM3PREAMB {
            return 0;
        }
        rtcm.buff[rtcm.nbyte] = data;
        rtcm.nbyte += 1;
        return 0;
    }
    rtcm.buff[rtcm.nbyte] = data;
    rtcm.nbyte += 1;
    if rtcm.nbyte == 3 {
        rtcm.len = getbitu(&rtcm.buff, 14, 10) as usize + 3; // length without parity
    }
    if rtcm.nbyte < 3 || rtcm.nbyte < rtcm.len + 3 {
        return 0;
    }
    rtcm.nbyte = 0;
    if crc24q(&rtcm.buff[..rtcm.len]) != getbitu(&rtcm.buff, rtcm.len * 8, 24) as u32 {
        return 0; // parity error
    }
    decode_rtcm3(rtcm)
}

/// fidelity: input_rtcm3f — byte-pump file input returning the first nonzero
/// event, 0 after each 4096-byte batch, and -2 at EOF
pub fn input_rtcm3f<R: std::io::Read>(rtcm: &mut Rtcm, reader: &mut R) -> i32 {
    for _ in 0..4096 {
        let mut data = [0u8; 1];
        if reader.read_exact(&mut data).is_err() {
            return -2;
        }
        let ret = input_rtcm3(rtcm, data[0]);
        if ret != 0 {
            return ret;
        }
    }
    0
}

/// fidelity: decode_type1029 — UNICODE text string stored as raw message bytes;
/// upstream returns 0 because this is not an observation/ephemeris event.
fn decode_type1029(rtcm: &mut Rtcm) -> i32 {
    let mut i = 24 + 12;
    if i + 60 > rtcm.len * 8 {
        return -1;
    }
    i += 12 + 16 + 17;
    let nchar = getbitu(&rtcm.buff, i, 7) as usize;
    i += 7 + 8;
    if i + nchar * 8 > rtcm.len * 8 {
        return -1;
    }
    let mut j = 0usize;
    while j < nchar && j < 126 {
        rtcm.msg[j] = getbitu(&rtcm.buff, i, 8) as u8;
        i += 8;
        j += 1;
    }
    rtcm.msg[j] = 0;
    0
}

/// fidelity: decode_rtcm3 message-type dispatch for the implemented MSM,
/// ephemeris, legacy, and local-correction families
fn decode_rtcm3(rtcm: &mut Rtcm) -> i32 {
    let type_ = getbitu(&rtcm.buff, 24, 12) as i32;
    use crate::msm::*;
    let ret = match type_ {
        11 => crate::ssr::decode_ssr7(rtcm, SYS_GPS),
        12 => crate::ssr::decode_ssr7(rtcm, SYS_GAL),
        13 => crate::ssr::decode_ssr7(rtcm, SYS_QZS),
        14 => crate::ssr::decode_ssr7(rtcm, SYS_CMP),
        1265 => crate::ssr::decode_ssr7(rtcm, SYS_GPS),
        1266 => crate::ssr::decode_ssr7(rtcm, SYS_GLO),
        1267 => crate::ssr::decode_ssr7(rtcm, SYS_GAL),
        1268 => crate::ssr::decode_ssr7(rtcm, SYS_QZS),
        4076 => crate::ssr::decode_type4076(rtcm),
        2001 | 2011 => crate::lclcorr::decode_lcltrop(rtcm, type_),
        2002..=2006 | 2012..=2016 => crate::lclcorr::decode_lcliono(rtcm, type_),
        1004 => crate::legacy::decode_type1004(rtcm),
        1012 => crate::legacy::decode_type1012(rtcm),
        1019 => crate::ephdec::decode_type1019(rtcm),
        1020 => crate::ephdec::decode_type1020(rtcm),
        1029 => decode_type1029(rtcm),
        1041 => crate::ephdec::decode_type1041(rtcm),
        1042 | 63 => crate::ephdec::decode_type1042(rtcm),
        1044 => crate::ephdec::decode_type1044(rtcm),
        1045 => crate::ephdec::decode_type1045(rtcm),
        1046 => crate::ephdec::decode_type1046(rtcm),
        1005 => crate::ephdec::decode_type1005(rtcm),
        1006 => crate::ephdec::decode_type1006(rtcm),
        1007 => crate::ephdec::decode_type1007(rtcm),
        1008 => crate::ephdec::decode_type1008(rtcm),
        1033 => crate::ephdec::decode_type1033(rtcm),
        1230 => crate::ephdec::decode_type1230(rtcm),
        1057 => crate::ssr::decode_ssr1(rtcm, SYS_GPS),
        1058 => crate::ssr::decode_ssr2(rtcm, SYS_GPS),
        1059 => crate::ssr::decode_ssr3(rtcm, SYS_GPS),
        1060 => crate::ssr::decode_ssr4(rtcm, SYS_GPS),
        1061 => crate::ssr::decode_ssr5(rtcm, SYS_GPS),
        1062 => crate::ssr::decode_ssr6(rtcm, SYS_GPS),
        1063 => crate::ssr::decode_ssr1(rtcm, SYS_GLO),
        1064 => crate::ssr::decode_ssr2(rtcm, SYS_GLO),
        1065 => crate::ssr::decode_ssr3(rtcm, SYS_GLO),
        1066 => crate::ssr::decode_ssr4(rtcm, SYS_GLO),
        1067 => crate::ssr::decode_ssr5(rtcm, SYS_GLO),
        1068 => crate::ssr::decode_ssr6(rtcm, SYS_GLO),
        1240 => crate::ssr::decode_ssr1(rtcm, SYS_GAL),
        1241 => crate::ssr::decode_ssr2(rtcm, SYS_GAL),
        1242 => crate::ssr::decode_ssr3(rtcm, SYS_GAL),
        1243 => crate::ssr::decode_ssr4(rtcm, SYS_GAL),
        1244 => crate::ssr::decode_ssr5(rtcm, SYS_GAL),
        1245 => crate::ssr::decode_ssr6(rtcm, SYS_GAL),
        1246 => crate::ssr::decode_ssr1(rtcm, SYS_QZS),
        1247 => crate::ssr::decode_ssr2(rtcm, SYS_QZS),
        1248 => crate::ssr::decode_ssr3(rtcm, SYS_QZS),
        1249 => crate::ssr::decode_ssr4(rtcm, SYS_QZS),
        1250 => crate::ssr::decode_ssr5(rtcm, SYS_QZS),
        1251 => crate::ssr::decode_ssr6(rtcm, SYS_QZS),
        1252 => crate::ssr::decode_ssr1(rtcm, SYS_SBS),
        1253 => crate::ssr::decode_ssr2(rtcm, SYS_SBS),
        1254 => crate::ssr::decode_ssr3(rtcm, SYS_SBS),
        1255 => crate::ssr::decode_ssr4(rtcm, SYS_SBS),
        1256 => crate::ssr::decode_ssr5(rtcm, SYS_SBS),
        1257 => crate::ssr::decode_ssr6(rtcm, SYS_SBS),
        1258 => crate::ssr::decode_ssr1(rtcm, SYS_CMP),
        1259 => crate::ssr::decode_ssr2(rtcm, SYS_CMP),
        1260 => crate::ssr::decode_ssr3(rtcm, SYS_CMP),
        1261 => crate::ssr::decode_ssr4(rtcm, SYS_CMP),
        1262 => crate::ssr::decode_ssr5(rtcm, SYS_CMP),
        1263 => crate::ssr::decode_ssr6(rtcm, SYS_CMP),
        1074 => decode_msm4(rtcm, SYS_GPS),
        1075 => decode_msm5(rtcm, SYS_GPS),
        1076 => decode_msm6(rtcm, SYS_GPS),
        1077 => decode_msm7(rtcm, SYS_GPS),
        1084 => decode_msm4(rtcm, SYS_GLO),
        1085 => decode_msm5(rtcm, SYS_GLO),
        1086 => decode_msm6(rtcm, SYS_GLO),
        1087 => decode_msm7(rtcm, SYS_GLO),
        1094 => decode_msm4(rtcm, SYS_GAL),
        1095 => decode_msm5(rtcm, SYS_GAL),
        1096 => decode_msm6(rtcm, SYS_GAL),
        1097 => decode_msm7(rtcm, SYS_GAL),
        1104 => decode_msm4(rtcm, SYS_SBS),
        1105 => decode_msm5(rtcm, SYS_SBS),
        1106 => decode_msm6(rtcm, SYS_SBS),
        1107 => decode_msm7(rtcm, SYS_SBS),
        1114 => decode_msm4(rtcm, SYS_QZS),
        1115 => decode_msm5(rtcm, SYS_QZS),
        1116 => decode_msm6(rtcm, SYS_QZS),
        1117 => decode_msm7(rtcm, SYS_QZS),
        1124 => decode_msm4(rtcm, SYS_CMP),
        1125 => decode_msm5(rtcm, SYS_CMP),
        1126 => decode_msm6(rtcm, SYS_CMP),
        1127 => decode_msm7(rtcm, SYS_CMP),
        1134 => decode_msm4(rtcm, SYS_IRN),
        1135 => decode_msm5(rtcm, SYS_IRN),
        1136 => decode_msm6(rtcm, SYS_IRN),
        1137 => decode_msm7(rtcm, SYS_IRN),
        _ => 0,
    };
    if ret >= 0 {
        if (1001..=1299).contains(&type_) {
            rtcm.nmsg3[(type_ - 1000) as usize] += 1;
        } else if (4070..=4099).contains(&type_) {
            rtcm.nmsg3[(type_ - 3770) as usize] += 1;
        } else {
            rtcm.nmsg3[0] += 1;
        }
    }
    ret
}

/// fidelity: gen_rtcm3 — frame the encoded payload in-place: preamble+length
/// header, 8-bit padding, crc24q; nbyte = len + 3 total bytes
pub fn gen_rtcm3(rtcm: &mut Rtcm, type_: i32) -> i32 {
    gen_rtcm3_sync(rtcm, type_, 0)
}

/// fidelity: gen_rtcm3(type, subtype=0, sync) for the implemented encoder
/// lanes. The separate Rust entry point preserves the existing two-argument
/// users while exposing the upstream MSM multiple-message sync bit.
pub fn gen_rtcm3_sync(rtcm: &mut Rtcm, type_: i32, sync: i32) -> i32 {
    rtcm.nbit = 0;
    rtcm.len = 0;
    rtcm.nbyte = 0;
    setbitu(&mut rtcm.buff, 0, 8, RTCM3PREAMB as u64);
    setbitu(&mut rtcm.buff, 8, 6, 0);
    setbitu(&mut rtcm.buff, 14, 10, 0);

    use crate::msm::*;
    let ok = match type_ {
        2001 | 2011 => crate::lclcorr::encode_lcltrop(rtcm, type_),
        2002..=2006 | 2012..=2016 => crate::lclcorr::encode_lcliono(rtcm, type_),
        1004 => crate::legacy::encode_type1004(rtcm, sync),
        1005 => crate::ephdec::encode_type1005(rtcm),
        1012 => crate::legacy::encode_type1012(rtcm, sync),
        1230 => crate::ephdec::encode_type1230(rtcm),
        1074 => encode_msm4(rtcm, SYS_GPS, sync),
        1075 => encode_msm5(rtcm, SYS_GPS, sync),
        1076 => encode_msm6(rtcm, SYS_GPS, sync),
        1077 => encode_msm7(rtcm, SYS_GPS, sync),
        1084 => encode_msm4(rtcm, SYS_GLO, sync),
        1085 => encode_msm5(rtcm, SYS_GLO, sync),
        1086 => encode_msm6(rtcm, SYS_GLO, sync),
        1087 => encode_msm7(rtcm, SYS_GLO, sync),
        1094 => encode_msm4(rtcm, SYS_GAL, sync),
        1114 => encode_msm4(rtcm, SYS_QZS, sync),
        1124 => encode_msm4(rtcm, SYS_CMP, sync),
        1125 => encode_msm5(rtcm, SYS_CMP, sync),
        1126 => encode_msm6(rtcm, SYS_CMP, sync),
        1127 => encode_msm7(rtcm, SYS_CMP, sync),
        _ => 0,
    };
    if ok == 0 {
        return 0;
    }
    // padding to the 8-bit boundary
    let mut i = rtcm.nbit;
    while i % 8 != 0 {
        setbitu(&mut rtcm.buff, i, 1, 0);
        i += 1;
    }
    rtcm.len = i / 8; // header + data
    if rtcm.len >= 3 + 1024 {
        rtcm.nbit = 0;
        rtcm.len = 0;
        return 0;
    }
    setbitu(&mut rtcm.buff, 14, 10, (rtcm.len - 3) as u64);
    let crc = crc24q(&rtcm.buff[..rtcm.len]);
    setbitu(&mut rtcm.buff, i, 24, crc as u64);
    rtcm.nbyte = rtcm.len + 3;
    1
}
