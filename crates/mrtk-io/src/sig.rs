//! Satellite numbering and signal-slot mapping.
//! fidelity: mrtk_nav.c satno + sigplan preference ordering (MRTKLIB develop @ b9bf8206)

use crate::NavSys;

pub const NFREQ: usize = 5;
pub const NEXOBS: usize = 5;

// upstream PRN bounds (mrtk_foundation.h, multi-GNSS enabled build)
pub const MINPRNGPS: i32 = 1;
pub const MAXPRNGPS: i32 = 32;
pub const NSATGPS: i32 = MAXPRNGPS - MINPRNGPS + 1;
pub const MINPRNGLO: i32 = 1;
pub const MAXPRNGLO: i32 = 27;
pub const NSATGLO: i32 = MAXPRNGLO - MINPRNGLO + 1;
pub const MINPRNGAL: i32 = 1;
pub const MAXPRNGAL: i32 = 36;
pub const NSATGAL: i32 = MAXPRNGAL - MINPRNGAL + 1;
pub const MINPRNQZS: i32 = 193;
pub const MAXPRNQZS: i32 = 202;
pub const NSATQZS: i32 = MAXPRNQZS - MINPRNQZS + 1;
pub const MINPRNCMP: i32 = 1;
pub const MAXPRNCMP: i32 = 63;
pub const NSATCMP: i32 = MAXPRNCMP - MINPRNCMP + 1;
pub const MINPRNIRN: i32 = 1;
pub const MAXPRNIRN: i32 = 14;
pub const NSATIRN: i32 = MAXPRNIRN - MINPRNIRN + 1;
pub const NSATLEO: i32 = 0;
pub const MINPRNSBS: i32 = 120;
pub const MAXPRNSBS: i32 = 158;

/// fidelity: satno (mrtk_nav.c) — satellite number from (sys, prn); 0 if invalid
pub fn satno(sys: NavSys, prn: i32) -> i32 {
    if prn <= 0 {
        return 0;
    }
    match sys {
        NavSys::Gps if (MINPRNGPS..=MAXPRNGPS).contains(&prn) => prn - MINPRNGPS + 1,
        NavSys::Glo if (MINPRNGLO..=MAXPRNGLO).contains(&prn) => NSATGPS + prn - MINPRNGLO + 1,
        NavSys::Gal if (MINPRNGAL..=MAXPRNGAL).contains(&prn) => {
            NSATGPS + NSATGLO + prn - MINPRNGAL + 1
        }
        NavSys::Qzs if (MINPRNQZS..=MAXPRNQZS).contains(&prn) => {
            NSATGPS + NSATGLO + NSATGAL + prn - MINPRNQZS + 1
        }
        NavSys::Cmp if (MINPRNCMP..=MAXPRNCMP).contains(&prn) => {
            NSATGPS + NSATGLO + NSATGAL + NSATQZS + prn - MINPRNCMP + 1
        }
        NavSys::Irn if (MINPRNIRN..=MAXPRNIRN).contains(&prn) => {
            NSATGPS + NSATGLO + NSATGAL + NSATQZS + NSATCMP + prn - MINPRNIRN + 1
        }
        NavSys::Sbs if (MINPRNSBS..=MAXPRNSBS).contains(&prn) => {
            NSATGPS + NSATGLO + NSATGAL + NSATQZS + NSATCMP + NSATIRN + NSATLEO + prn - MINPRNSBS
                + 1
        }
        _ => 0,
    }
}

/// inverse of satno: (sys, prn) from satellite number
pub fn satno2sysprn(sat: i32) -> Option<(NavSys, i32)> {
    let mut s = sat;
    if s <= 0 {
        return None;
    }
    if s <= NSATGPS {
        return Some((NavSys::Gps, s + MINPRNGPS - 1));
    }
    s -= NSATGPS;
    if s <= NSATGLO {
        return Some((NavSys::Glo, s + MINPRNGLO - 1));
    }
    s -= NSATGLO;
    if s <= NSATGAL {
        return Some((NavSys::Gal, s + MINPRNGAL - 1));
    }
    s -= NSATGAL;
    if s <= NSATQZS {
        return Some((NavSys::Qzs, s + MINPRNQZS - 1));
    }
    s -= NSATQZS;
    if s <= NSATCMP {
        return Some((NavSys::Cmp, s + MINPRNCMP - 1));
    }
    s -= NSATCMP;
    if s <= NSATIRN {
        return Some((NavSys::Irn, s + MINPRNIRN - 1));
    }
    s -= NSATIRN + NSATLEO;
    Some((NavSys::Sbs, s + MINPRNSBS - 1))
}

/// Per-system preferred observation codes per frequency slot, as RINEX 3 obs-type
/// two-char codes after the leading type letter (e.g. "1C", "2W", "5Q").
/// fidelity: upstream signal preference (code2ix/sigplan) simplified to the
/// common civil signals; ordering is the priority within a slot.
pub fn preferred_codes(sys: NavSys, slot: usize) -> &'static [&'static str] {
    match (sys, slot) {
        (NavSys::Gps, 0) => &["1C", "1P", "1W", "1Y", "1M"],
        (NavSys::Gps, 1) => &["2W", "2X", "2C", "2D", "2S", "2L", "2P", "2Y", "2M"],
        (NavSys::Gps, 2) => &["5X", "5I", "5Q"],
        (NavSys::Glo, 0) => &["1C", "1P"],
        (NavSys::Glo, 1) => &["2C", "2P"],
        (NavSys::Glo, 2) => &["3X", "3I", "3Q"],
        (NavSys::Gal, 0) => &["1X", "1C", "1A", "1B"],
        (NavSys::Gal, 1) => &["7X", "7I", "7Q"], // E5b in slot 2 per upstream freq layout
        (NavSys::Gal, 2) => &["5X", "5I", "5Q"], // E5a
        (NavSys::Cmp, 0) => &["2I", "1X", "1D", "1P"],
        (NavSys::Cmp, 1) => &["7I", "7D", "7P"],
        (NavSys::Cmp, 2) => &["6I", "6D", "6P"],
        (NavSys::Qzs, 0) => &["1C", "1S", "1L", "1X"],
        (NavSys::Qzs, 1) => &["2S", "2L", "2X"],
        (NavSys::Qzs, 2) => &["5X", "5I", "5Q"],
        (NavSys::Sbs, 0) => &["1C"],
        (NavSys::Sbs, 2) => &["5I", "5Q", "5X"],
        _ => &[],
    }
}
