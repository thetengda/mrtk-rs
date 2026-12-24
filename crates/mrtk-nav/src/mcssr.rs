//! MADOCA-PPP SSR bias reference-signal selection.
//! fidelity: src/madoca/mrtk_madoca.c mcssr_sel_biascode.

use crate::satpos::NavSys;

const CODE_NONE: u8 = 0;
const CODE_L1C: u8 = 1;
const CODE_L1P: u8 = 2;
const CODE_L1W: u8 = 3;
const CODE_L1S: u8 = 7;
const CODE_L1L: u8 = 8;
const CODE_L1E: u8 = 9;
const CODE_L1B: u8 = 11;
const CODE_L1X: u8 = 12;
const CODE_L2C: u8 = 14;
const CODE_L2S: u8 = 16;
const CODE_L2L: u8 = 17;
const CODE_L2X: u8 = 18;
const CODE_L2P: u8 = 19;
const CODE_L2W: u8 = 20;
const CODE_L5I: u8 = 24;
const CODE_L5Q: u8 = 25;
const CODE_L5X: u8 = 26;
const CODE_L7I: u8 = 27;
const CODE_L7Q: u8 = 28;
const CODE_L7X: u8 = 29;
const CODE_L6B: u8 = 31;
const CODE_L6C: u8 = 32;
const CODE_L6X: u8 = 33;
const CODE_L2I: u8 = 40;
const CODE_L2Q: u8 = 41;
const CODE_L6I: u8 = 42;
const CODE_L6Q: u8 = 43;
const CODE_L1D: u8 = 56;
const CODE_L5D: u8 = 57;
const CODE_L5P: u8 = 58;
const CODE_L7D: u8 = 61;

/// fidelity: mcssr_sel_biascode — MADOCA applicable signal table
/// (IS-QZSS-MDC section 5.5.3.1). Input and output are authoritative
/// OBSCODES indices.
pub fn mcssr_sel_biascode(sys: NavSys, code: u8) -> u8 {
    match sys {
        NavSys::Gps => match code {
            CODE_L1C => CODE_L1C,
            CODE_L1P | CODE_L1W => CODE_L1W,
            CODE_L1S | CODE_L1L | CODE_L1X => CODE_L1X,
            CODE_L2S | CODE_L2L | CODE_L2X => CODE_L2X,
            CODE_L2P | CODE_L2W => CODE_L2W,
            CODE_L5I => CODE_L5I,
            CODE_L5Q => CODE_L5Q,
            CODE_L5X => CODE_L5X,
            _ => CODE_NONE,
        },
        NavSys::Glo => match code {
            CODE_L1C | CODE_L1P => CODE_L1C,
            CODE_L2C | CODE_L2P => CODE_L2C,
            _ => CODE_NONE,
        },
        NavSys::Gal => match code {
            CODE_L1C | CODE_L1B | CODE_L1X => CODE_L1X,
            CODE_L5I | CODE_L5Q | CODE_L5X => CODE_L5X,
            CODE_L7I | CODE_L7Q | CODE_L7X => CODE_L7X,
            CODE_L6B | CODE_L6C | CODE_L6X => CODE_L6B,
            _ => CODE_NONE,
        },
        NavSys::Qzs => match code {
            CODE_L1C => CODE_L1C,
            CODE_L1S | CODE_L1L | CODE_L1X => CODE_L1X,
            CODE_L2S | CODE_L2L | CODE_L2X => CODE_L2X,
            CODE_L5I | CODE_L5Q | CODE_L5X => CODE_L5X,
            CODE_L1E => CODE_L1E,
            _ => CODE_NONE,
        },
        NavSys::Cmp => match code {
            CODE_L2I | CODE_L2Q | CODE_L2X => CODE_L2I,
            CODE_L6I | CODE_L6Q | CODE_L6X => CODE_L6I,
            CODE_L7I | CODE_L7Q | CODE_L7X => CODE_L7I,
            CODE_L5D => CODE_L5D,
            CODE_L5P => CODE_L5P,
            CODE_L5X => CODE_L5X,
            CODE_L1D => CODE_L1D,
            CODE_L1P => CODE_L1P,
            CODE_L1X => CODE_L1X,
            CODE_L7D => CODE_L7D,
            _ => CODE_NONE,
        },
        NavSys::Sbs | NavSys::Irn => CODE_NONE,
    }
}
