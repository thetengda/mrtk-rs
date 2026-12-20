//! fidelity: src/data/mrtk_nav.c satexclude — satellite exclusion by health,
//! exclusion flags, system selection and ephemeris variance.

use crate::satpos::{satsys, NavSys};

pub const SYS_GPS: u32 = 1;
pub const SYS_SBS: u32 = 2;
pub const SYS_GLO: u32 = 4;
pub const SYS_GAL: u32 = 8;
pub const SYS_CMP: u32 = 16;
pub const SYS_QZS: u32 = 32;
pub const SYS_IRN: u32 = 64;
pub const SYS_ALL: u32 = 0xFF;

fn sysmask(sys: NavSys) -> u32 {
    match sys {
        NavSys::Gps => SYS_GPS,
        NavSys::Sbs => SYS_SBS,
        NavSys::Glo => SYS_GLO,
        NavSys::Gal => SYS_GAL,
        NavSys::Cmp => SYS_CMP,
        NavSys::Qzs => SYS_QZS,
        NavSys::Irn => SYS_IRN,
    }
}

/// fidelity: satexclude — returns true when the satellite is excluded.
/// exsat: 0 default, 1 force-excluded, 2 force-included (upstream exsats[sat-1])
pub fn satexclude(sat: i32, svh: i32, exsat: i32, navsys: u32) -> bool {
    let (sys, _) = satsys(sat);
    if svh < 0 {
        return true; // ephemeris unavailable
    }
    if exsat == 1 {
        return true;
    }
    if exsat == 2 {
        return false;
    }
    if sysmask(sys) & navsys == 0 {
        return true; // unselected sat sys
    }
    let mut svh = svh;
    if sys == NavSys::Qzs {
        // fidelity: LNAV health bit4 = L1C/A, bit0 = L1C/B (IS-QZSS-PNT-006
        // Table 4.1.2-5) — broadcast exclusively; the bit of the one not
        // broadcast is 1. Clear only when exactly one of the two is set (#512)
        if (svh & 0x11) == 0x01 {
            svh &= !0x01;
        } else if (svh & 0x11) == 0x10 {
            svh &= !0x10;
        }
    }
    if sys == NavSys::Cmp {
        svh &= !0x1D; // BeiDou health reserved bits masked
    }
    if sys == NavSys::Glo {
        // fidelity: GLONASS ICD health — bit0=L1 bad, bit3=malfunction,
        // bits1-2 binary 01 means L2 bad; other bits benign
        if (svh & 9) != 0 || (svh & 6) == 4 {
            return true;
        }
        return false;
    }
    svh != 0
}
