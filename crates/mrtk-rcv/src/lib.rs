// bit-layout protocol port: explicit indexing is clearer than iterator chains

//! receiver raw protocol decoders — fidelity: src/data/rcv/*

/// fidelity: mrtk_rcvraw.h STRFMT_* stream format numbers
pub const STRFMT_RTCM2: i32 = 0;
pub const STRFMT_RTCM3: i32 = 1;
pub const STRFMT_OEM4: i32 = 2;
pub const STRFMT_OEM3: i32 = 3;
pub const STRFMT_UBX: i32 = 4;
pub const STRFMT_SS2: i32 = 5;
pub const STRFMT_CRES: i32 = 6;
pub const STRFMT_STQ: i32 = 7;
pub const STRFMT_JAVAD: i32 = 8;
pub const STRFMT_NVS: i32 = 9;
pub const STRFMT_BINEX: i32 = 10;
pub const STRFMT_RT17: i32 = 11;
pub const STRFMT_SEPT: i32 = 12;
pub const STRFMT_RINEX: i32 = 13;
pub const STRFMT_SP3: i32 = 14;
pub const STRFMT_RNXCLK: i32 = 15;
pub const STRFMT_SBAS: i32 = 16;
pub const STRFMT_NMEA: i32 = 17;
pub const STRFMT_STAT: i32 = 20;
pub const STRFMT_L6E: i32 = 21;
pub const STRFMT_CLAS: i32 = 22;
pub const STRFMT_DGS: i32 = 23;
pub const STRFMT_QGC: i32 = 24;

/// fidelity: input_raw — byte dispatch for receiver-native formats. DGS and
/// QGC operate directly on this shared Raw facade as upstream does.
pub fn input_raw(raw: &mut sbf::Raw, format: i32, data: u8) -> i32 {
    match format {
        STRFMT_OEM4 => novatel::input_oem4(raw, data),
        STRFMT_OEM3 => novatel::input_oem3(raw, data),
        STRFMT_UBX => ubx::input_ubx_raw(raw, data),
        STRFMT_SS2 => ss2::input_ss2(raw, data),
        STRFMT_CRES => cres::input_cres(raw, data),
        STRFMT_JAVAD => javad::input_javad(raw, data),
        STRFMT_BINEX => binex::input_bnx(raw, data),
        STRFMT_NVS => nvs::input_nvs(raw, data),
        STRFMT_STQ => stq::input_stq(raw, data),
        STRFMT_RT17 => rt17::input_rt17(raw, data),
        STRFMT_SEPT => sbf::input_sbf(raw, data),
        STRFMT_DGS => dgs::input_dgs_raw(raw, data),
        STRFMT_QGC => qgc::input_qgc_raw(raw, data),
        _ => 0,
    }
}

/// fidelity: input_rawf — dispatch each supported receiver format to its
/// upstream-shaped file-input function. Formats outside that switch return -2
/// immediately without consuming input.
pub fn input_rawf<R: std::io::Read>(raw: &mut sbf::Raw, format: i32, reader: &mut R) -> i32 {
    match format {
        STRFMT_UBX => ubx::input_ubxf(raw, reader),
        STRFMT_BINEX => binex::input_bnxf(raw, reader),
        STRFMT_SS2 => ss2::input_ss2f(raw, reader),
        STRFMT_OEM3 => novatel::input_oem3f(raw, reader),
        STRFMT_OEM4 => novatel::input_oem4f(raw, reader),
        STRFMT_CRES => cres::input_cresf(raw, reader),
        STRFMT_STQ => stq::input_stqf(raw, reader),
        STRFMT_SEPT => sbf::input_sbff(raw, reader),
        STRFMT_JAVAD => javad::input_javadf(raw, reader),
        STRFMT_RT17 => rt17::input_rt17f(raw, reader),
        STRFMT_NVS => nvs::input_nvsf(raw, reader),
        STRFMT_QGC => qgc::input_qgcf(raw, reader),
        _ => -2,
    }
}

pub mod sbf;

pub mod l6route;

pub mod dgs;

pub mod mcssr;

pub mod l6time;

pub mod miono;

pub mod ubx;

pub mod qgc;

pub mod binex;
pub mod cres;
pub mod javad;
pub mod novatel;
pub mod nvs;
pub mod rt17;
pub mod ss2;
pub mod stq;
