//! fidelity: mrtk_nav.c BeiDou generation tables — configurable BDS-2 PRN set
//! (default: none, PRN 1-18 all BDS-3), BDS-3 IGSO (default C06-C08) and GEO
//! (default C01-C04) lists, exact parse/reject semantics of parse_bdslist

use std::sync::Mutex;

pub const BDSGEN_2: u8 = 2;
pub const BDSGEN_3: u8 = 3;
pub const MINPRNCMP: i32 = 1;
pub const MAXPRNCMP: i32 = 63;
pub const MINPRNBDS3: i32 = 19;

const NBDSTBL: usize = 64;

struct BdsTables {
    gen: [u8; NBDSTBL],
    igso: [u8; NBDSTBL],
    geo: [u8; NBDSTBL],
}

static TABLES: Mutex<Option<BdsTables>> = Mutex::new(None);

fn default_tables() -> BdsTables {
    let mut gen = [0u8; NBDSTBL];
    for prn in 1..=18usize {
        gen[prn] = BDSGEN_3;
    }
    let mut igso = [0u8; NBDSTBL];
    igso[6] = 1;
    igso[7] = 1;
    igso[8] = 1;
    let mut geo = [0u8; NBDSTBL];
    geo[1] = 1;
    geo[2] = 1;
    geo[3] = 1;
    geo[4] = 1;
    BdsTables { gen, igso, geo }
}

fn with_tables<R>(f: impl FnOnce(&BdsTables) -> R) -> R {
    let mut g = TABLES.lock().unwrap();
    if g.is_none() {
        *g = Some(default_tables());
    }
    f(g.as_ref().unwrap())
}

fn with_tables_mut<R>(f: impl FnOnce(&mut BdsTables) -> R) -> R {
    let mut g = TABLES.lock().unwrap();
    if g.is_none() {
        *g = Some(default_tables());
    }
    f(g.as_mut().unwrap())
}

/// fidelity: parse_bdslist — "C09,C10" / "C01-C18", comma/space separated;
/// each number must consume its token; over-long input rejected wholesale
fn parse_bdslist(s: &str, maxprn: i32, val: u8, list: &mut [u8; NBDSTBL]) -> i32 {
    if s.len() >= 1024 {
        return -1;
    }
    let mut n = 0i32;
    for tok in s.split([',', ' ']).filter(|t| !t.is_empty()) {
        let b = tok.as_bytes();
        if b.is_empty() || (b[0] != b'C' && b[0] != b'c') {
            return -1;
        }
        /* strtol-style scan: digits after C, then optional -C<digits> */
        let rest = &tok[1..];
        let d1len = rest.bytes().take_while(|c| c.is_ascii_digit()).count();
        if d1len == 0 {
            return -1;
        }
        let prn1: i32 = match rest[..d1len].parse() {
            Ok(v) => v,
            Err(_) => return -1,
        };
        let mut after = &rest[d1len..];
        let prn2;
        if after.starts_with('-') {
            after = &after[1..];
            let b2 = after.as_bytes();
            if b2.is_empty() || (b2[0] != b'C' && b2[0] != b'c') {
                return -1;
            }
            let rest2 = &after[1..];
            let d2len = rest2.bytes().take_while(|c| c.is_ascii_digit()).count();
            if d2len == 0 {
                return -1;
            }
            prn2 = match rest2[..d2len].parse::<i32>() {
                Ok(v) => v,
                Err(_) => return -1,
            };
            after = &rest2[d2len..];
        } else {
            prn2 = prn1;
        }
        if !after.is_empty() || prn1 < MINPRNCMP || prn2 > maxprn || prn1 > prn2 {
            return -1;
        }
        for prn in prn1..=prn2 {
            if (prn as usize) < NBDSTBL {
                if list[prn as usize] != val {
                    n += 1;
                }
                list[prn as usize] = val;
            }
        }
    }
    n
}

/// fidelity: set_bds2prn — resets to all-BDS-3 first (even on reject), empty
/// accepts, parse failure leaves the reset state
pub fn set_bds2prn(s: Option<&str>) -> i32 {
    with_tables_mut(|t| {
        let mut list = [0u8; NBDSTBL];
        for prn in MINPRNCMP..MINPRNBDS3 {
            list[prn as usize] = BDSGEN_3;
        }
        t.gen = list;
        let str_ = match s {
            None => return 0,
            Some(x) => {
                if x.is_empty() {
                    return 0;
                }
                x
            }
        };
        let n = parse_bdslist(str_, MINPRNBDS3 - 1, BDSGEN_2, &mut list);
        if n < 0 {
            return -1;
        }
        t.gen = list;
        n
    })
}

/// fidelity: bds_gen
pub fn bds_gen(prn: i32) -> u8 {
    if !(MINPRNCMP..=MAXPRNCMP).contains(&prn) {
        return 0;
    }
    if MINPRNBDS3 <= prn {
        return BDSGEN_3;
    }
    with_tables(|t| t.gen[prn as usize])
}

/// fidelity: is_bds2prn
pub fn is_bds2prn(prn: i32) -> bool {
    bds_gen(prn) == BDSGEN_2
}

/// fidelity: satsys_bd2 for the CMP band — SYS_CMP generic unless configured BD2
pub const SYS_CMP: i32 = 0x20;
pub const SYS_BD2: i32 = 0x200; /* distinct marker — upstream ENACMP overlays SYS_CMP */

pub fn satsys_bd2_cmp(prn: i32) -> i32 {
    if is_bds2prn(prn) {
        SYS_BD2
    } else {
        SYS_CMP
    }
}

/// fidelity: set_bds3igso — explicit list replaces the default wholesale;
/// parse failure falls back to C06-C08
pub fn set_bds3igso(s: Option<&str>) -> i32 {
    with_tables_mut(|t| {
        let mut igso = [0u8; NBDSTBL];
        igso[6] = 1;
        igso[7] = 1;
        igso[8] = 1;
        t.igso = igso;
        let str_ = match s {
            None => return 3,
            Some(x) => {
                if x.is_empty() {
                    return 3;
                }
                x
            }
        };
        let mut list = [0u8; NBDSTBL];
        let n = parse_bdslist(str_, MAXPRNCMP, 1, &mut list);
        if n < 0 {
            return -1;
        }
        t.igso = list;
        n
    })
}

/// fidelity: is_bds3igso
pub fn is_bds3igso(prn: i32) -> bool {
    if !(MINPRNCMP..=MAXPRNCMP).contains(&prn) {
        return false;
    }
    with_tables(|t| t.igso[prn as usize] != 0)
}

/// fidelity: set_bdsgeo / is_bdsgeo
pub fn set_bdsgeo(s: Option<&str>) -> i32 {
    with_tables_mut(|t| {
        let mut geo = [0u8; NBDSTBL];
        geo[1] = 1;
        geo[2] = 1;
        geo[3] = 1;
        geo[4] = 1;
        t.geo = geo;
        let str_ = match s {
            None => return 4,
            Some(x) => {
                if x.is_empty() {
                    return 4;
                }
                x
            }
        };
        let mut list = [0u8; NBDSTBL];
        let n = parse_bdslist(str_, MAXPRNCMP, 1, &mut list);
        if n < 0 {
            return -1;
        }
        t.geo = list;
        n
    })
}

pub fn is_bdsgeo(prn: i32) -> bool {
    if !(MINPRNCMP..=MAXPRNCMP).contains(&prn) {
        return false;
    }
    with_tables(|t| t.geo[prn as usize] != 0)
}

/// fidelity: satid2no for the test lanes — canonical band layout
pub fn satid2no(id: &str) -> i32 {
    let b = id.as_bytes();
    if b.len() < 2 {
        return 0;
    }
    let prn: i32 = match id[1..].parse() {
        Ok(v) => v,
        Err(_) => return 0,
    };
    match b[0] {
        b'G' if (1..=32).contains(&prn) => prn,
        b'R' if (1..=27).contains(&prn) => 32 + prn,
        b'E' if (1..=36).contains(&prn) => 59 + prn,
        b'J' if (193..=202).contains(&prn) => 96 + prn - 193,
        b'C' if (1..=63).contains(&prn) => 105 + prn,
        b'I' if (1..=14).contains(&prn) => 168 + prn,
        b'S' if (120..=158).contains(&prn) => 182 + prn - 119,
        _ => 0,
    }
}
