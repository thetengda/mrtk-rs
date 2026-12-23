//! CSSR subtype decode layer — fidelity port of decode_cssr_* (mrtk_clas.c).
//! bit-exact integer work: MSB-first bitfield extraction per IS-QZSS-L6.

use crate::bytestream::{getbitu, L6Buf, CSSR_REF_MAX};

pub const CSSR_MAX_GNSS: usize = 16;
pub const CSSR_MAX_SV_GNSS: usize = 40;
pub const CSSR_MAX_SV: usize = 64 + 37; // upstream CSSR_MAX_SV — verify against header
pub const CSSR_MAX_SIG: usize = 16;
pub const CSSR_TYPE_MASK: i32 = 1;
pub const CSSR_TYPE_OC: i32 = 2;

pub const CSSR_REF_MASK: usize = 0;
pub const CSSR_REF_ORBIT: usize = 1;

/// sibling-channel week reference snapshot used by upstream anchor_week_ref.
/// In this port week_ref is a delta from the channel-shared week_base.
#[derive(Clone, Copy, Debug)]
pub struct WeekRefAnchor {
    pub week_ref: i32,
    pub tow_ref: i32,
}

/// fidelity: ssrudint — update-interval lookup table
pub const SSRUDINT: [f64; 16] = [
    1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 240.0, 300.0, 600.0, 900.0, 1800.0, 3600.0,
    7200.0, 10800.0,
];

/// CSSR decoder state subset — masks and cell structures (fidelity: cssr_t mask region)
#[derive(Clone)]
pub struct CssrMask {
    pub cmi: [u8; CSSR_MAX_GNSS],
    pub svmask: [u64; CSSR_MAX_GNSS],
    pub sigmask: [u16; CSSR_MAX_GNSS],
    pub cellmask: [u16; CSSR_MAX_SV],
    pub iod: i32,
    pub l6delivery: i32,
    pub l6facility: i32,
}

impl Default for CssrMask {
    fn default() -> Self {
        CssrMask {
            cmi: [0; CSSR_MAX_GNSS],
            svmask: [0; CSSR_MAX_GNSS],
            sigmask: [0; CSSR_MAX_GNSS],
            cellmask: [0; CSSR_MAX_SV],
            iod: 0,
            l6delivery: 0,
            l6facility: 0,
        }
    }
}

pub fn clear_cssr_mask(cssr: &mut CssrMask) {
    cssr.cmi = [0; CSSR_MAX_GNSS];
    cssr.svmask = [0; CSSR_MAX_GNSS];
    cssr.sigmask = [0; CSSR_MAX_GNSS];
    cssr.cellmask = [0; CSSR_MAX_SV];
}

pub fn svmask2nsat(svmask: u64) -> usize {
    (0..CSSR_MAX_SV_GNSS)
        .filter(|&j| (svmask >> (CSSR_MAX_SV_GNSS - 1 - j)) & 1 != 0)
        .count()
}

pub fn cssr_prn_base(id: usize) -> i32 {
    match id {
        0 => 1,   // GPS
        1 => 1,   // GLO
        2 => 1,   // GAL
        3 => 1,   // BDS
        4 => 193, // QZS
        _ => 0,
    }
}

// fidelity: satno resolution — positive only for valid system+prn combos.
// GPS 1-32, GLO 1-24, GAL 1-36, BDS 1-63, QZS 193-202 ranges enforced.
fn cssr_satno(id: usize, prn: i32) -> i32 {
    if prn <= 0 {
        return 0;
    }
    match id {
        0 if (1..=32).contains(&prn) => prn,
        1 if (1..=24).contains(&prn) => 40 + prn,
        2 if (1..=36).contains(&prn) => 100 + prn,
        3 if (1..=63).contains(&prn) => 160 + prn,
        4 if (193..=202).contains(&prn) => 240 + prn - 193 + 1,
        _ => 0,
    }
}

fn sigmask2nsig(sigmask: u16) -> usize {
    (0..CSSR_MAX_SIG)
        .filter(|&j| (sigmask >> j) & 1 != 0)
        .count()
}

/// fidelity: svmask2nsatlist — satellite numbers in mask order; prn base per GNSS id
/// sys mapping (CSSR_SYS_GPS 0/GLO 1/GAL 2/BDS 3/QZS 4) — prn_min values per IS-QZSS-L6
pub fn svmask2nsatlist(svmask: u64, id: usize, prn_base: i32) -> Vec<i32> {
    let mut out = Vec::new();
    for j in 0..CSSR_MAX_SV_GNSS {
        if (svmask >> (CSSR_MAX_SV_GNSS - 1 - j)) & 1 != 0 {
            out.push(prn_base + j as i32);
        }
    }
    let _ = id;
    out
}

/// fidelity: decode_cssr_head — epoch/udi/sync/iod extraction with the hourly
/// wrap-forward rule (#392: tow0 advances when wrap detected without ST1)
pub struct HeadOut {
    pub sync: bool,
    pub tow: i32,
    pub iod: i32,
    pub udint: f64,
    pub ngnss: i32,
    pub next: usize,
}

pub fn decode_cssr_head(l6: &mut L6Buf, subtype: i32, i0: usize) -> HeadOut {
    let mut i = i0;
    let tow;
    if subtype == CSSR_TYPE_MASK {
        tow = getbitu(&l6.buff, i, 20) as i32;
        i += 20;
    } else {
        let raw = getbitu(&l6.buff, i, 12) as i32;
        i += 12;
        let mut t = l6.tow0 + raw;
        // hourly epoch wrapped but ST1 lost — advance tow0 (#392)
        if l6.tow_last != 0 && t < l6.tow_last - 1800 {
            l6.tow0 += 3600;
            if l6.tow0 >= 604800 {
                l6.tow0 -= 604800;
            }
            t = l6.tow0 + raw;
        }
        tow = t;
    }
    l6.tow_last = tow;
    let udi = getbitu(&l6.buff, i, 4) as usize;
    i += 4;
    let sync = getbitu(&l6.buff, i, 1) != 0;
    i += 1;
    let udint = SSRUDINT[udi];
    let iod = getbitu(&l6.buff, i, 4) as i32;
    i += 4;
    let mut ngnss = 0;
    if subtype == CSSR_TYPE_MASK {
        ngnss = getbitu(&l6.buff, i, 4) as i32;
        i += 4;
    }
    HeadOut {
        sync,
        tow,
        iod,
        udint,
        ngnss,
        next: i,
    }
}

/// fidelity: anchor_week_ref — a channel first received after a week rollover
/// borrows the week of a sibling channel, half-week-adjusted. Our week_ref is
/// a rollover DELTA from the shared feed week rather than upstream's absolute
/// week, but both channels share the same feed week so the delta copies 1:1
pub fn anchor_week_ref(l6: &mut L6Buf, tow: i32, sib_week: i32, sib_tow: i32) {
    let mut week = sib_week;
    let d = tow - sib_tow;
    if d < -86400 * 7 / 2 {
        week += 1;
    } else if d > 86400 * 7 / 2 {
        week -= 1;
    }
    for wr in l6.week_ref.iter_mut().take(CSSR_REF_MAX) {
        *wr = week;
    }
}

/// fidelity: gpst2time(week_ref[idx], tow) — decoded message epoch helper;
/// week_base+week_ref[idx] is the absolute week, unix time base 315964800
pub fn l6_epoch(l6: &L6Buf, tow: i32, idx: usize) -> f64 {
    315964800.0 + (l6.week_base + l6.week_ref[idx]) as f64 * 604800.0 + tow as f64
}

/// fidelity: check_week_ref — week rollover detection per subtype
pub fn check_week_ref(l6: &mut L6Buf, tow: i32, idx: usize) {
    if l6.tow0 != -1 {
        if l6.tow_ref[idx] != -1 && (tow - l6.tow_ref[idx]) < -(86400 * 7 / 2) {
            l6.week_ref[idx] += 1;
        }
        l6.tow_ref[idx] = tow;
    }
}

/// fidelity: decode_cssr_mask — ST1 satellite/signal mask message.
/// returns (bits consumed end position, is_async) or None on invalid mask drop
pub fn decode_cssr_mask(
    l6: &mut L6Buf,
    cssr: &mut CssrMask,
    delivery: i32,
    facility: i32,
    i0: usize,
    anchor: Option<WeekRefAnchor>,
) -> Option<(usize, bool)> {
    let h = decode_cssr_head(l6, CSSR_TYPE_MASK, i0);
    let mut i = h.next;
    l6.tow0 = ((h.tow as f64 / 3600.0).floor() * 3600.0) as i32;
    if l6.tow_ref[CSSR_REF_MASK] == -1 {
        if let Some(anchor) = anchor {
            anchor_week_ref(l6, h.tow, anchor.week_ref, anchor.tow_ref);
        }
    }
    check_week_ref(l6, h.tow, CSSR_REF_MASK);
    l6.time = l6_epoch(l6, h.tow, CSSR_REF_MASK);
    clear_cssr_mask(cssr);
    let mut ncell = 0usize;
    let mut seen = 0u32;
    for _k in 0..h.ngnss {
        let id = getbitu(&l6.buff, i, 4) as usize;
        i += 4;
        cssr.svmask[id] = getbitu(&l6.buff, i, 8) << 32;
        i += 8;
        cssr.svmask[id] |= getbitu(&l6.buff, i, 32);
        i += 32;
        cssr.sigmask[id] = getbitu(&l6.buff, i, 16) as u16;
        i += 16;
        cssr.cmi[id] = getbitu(&l6.buff, i, 1) as u8;
        i += 1;
        if std::env::var("MASKRAW_DEBUG").is_ok() {
            eprintln!(
                "maskraw id={} svmask={:010x} sigmask={:04x} cmi={}",
                id, cssr.svmask[id], cssr.sigmask[id], cssr.cmi[id]
            );
        }
        let nsig = sigmask2nsig(cssr.sigmask[id]);
        let nsat_g = svmask2nsat(cssr.svmask[id]);
        // fidelity: has_unknown_sat — masks carrying satellites that do not
        // resolve to a valid satno (unknown gnss id, out-of-range prn) drop
        let unknown = {
            let mut bad = false;
            for j in 0..40usize {
                if (cssr.svmask[id] >> (39 - j)) & 1 != 0 {
                    let prn = cssr_prn_base(id) + j as i32;
                    if cssr_satno(id, prn) <= 0 {
                        bad = true;
                        break;
                    }
                }
            }
            bad
        };
        if (seen >> id) & 1 != 0 || ncell + nsat_g > CSSR_MAX_SV || unknown {
            clear_cssr_mask(cssr);
            return None;
        }
        seen |= 1u32 << id;
        if cssr.cmi[id] != 0 {
            for _j in 0..nsat_g {
                cssr.cellmask[ncell] = getbitu(&l6.buff, i, nsig) as u16;
                i += nsig;
                ncell += 1;
            }
        } else {
            for _j in 0..nsat_g {
                for l in 0..nsig {
                    cssr.cellmask[ncell] |= 1u16 << (nsig - 1 - l);
                }
                ncell += 1;
            }
        }
    }
    cssr.iod = h.iod;
    cssr.l6delivery = delivery;
    cssr.l6facility = facility;
    l6.nbit = i as i32;
    Some((i, h.sync))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytestream::setbitu;

    fn build_mask_msg() -> L6Buf {
        // synthetic ST1: ctype 4073(12) subtype 1(4) tow 20 udi 4 sync 1 iod 4 ngnss 4
        // then one GNSS block: id 0 (GPS) svmask 8+32 sigmask 16 cmi 1
        let mut l6 = L6Buf::default();
        let mut pos = 0;
        setbitu(&mut l6.buff, pos, 12, 4073);
        pos += 12;
        setbitu(&mut l6.buff, pos, 4, 1);
        pos += 4;
        setbitu(&mut l6.buff, pos, 20, 432000);
        pos += 20;
        setbitu(&mut l6.buff, pos, 4, 5); // udi 5 = 30s
        pos += 4;
        setbitu(&mut l6.buff, pos, 1, 1); // sync
        pos += 1;
        setbitu(&mut l6.buff, pos, 4, 3); // iod 3
        pos += 4;
        setbitu(&mut l6.buff, pos, 4, 1); // ngnss 1
        pos += 4;
        // GPS block: id 0, svmask with sats 1+2 set (bits 39/38), sigmask bit0+1, cmi 1
        setbitu(&mut l6.buff, pos, 4, 0);
        pos += 4;
        setbitu(&mut l6.buff, pos, 8, 0xC0); // svmask high bits — sats 1+2 only
        pos += 8;
        setbitu(&mut l6.buff, pos, 32, 0);
        pos += 32;
        setbitu(&mut l6.buff, pos, 16, 0b11); // sigmask: two signals
        pos += 16;
        setbitu(&mut l6.buff, pos, 1, 0); // cmi 0 — cellmasks implicit
        pos += 1;
        l6.havebit = pos as i32;
        l6.frame = 0x1F;
        l6
    }

    #[test]
    fn mask_decode_synthetic() {
        let mut l6 = build_mask_msg();
        let mut cssr = CssrMask::default();
        // skip ctype+subtype (16 bits) — caller's dispatch consumes those
        let r = decode_cssr_mask(&mut l6, &mut cssr, 194, 0, 16, None);
        assert!(r.is_some());
        let (_, sync) = r.unwrap();
        assert!(sync);
        assert_eq!(cssr.iod, 3);
        assert_eq!(l6.tow0, 432000 / 3600 * 3600);
        // GPS svmask: sats 1+2 => 2 sats, 2 sigs each
        assert_eq!(svmask2nsat(cssr.svmask[0]), 2);
        assert_eq!(sigmask2nsig(cssr.sigmask[0]), 2);
        // cmi=0 => implicit full cellmask: two bits per sat
        assert_eq!(cssr.cellmask[0], 0b11);
    }

    #[test]
    fn head_wrap_forward() {
        // fidelity #392: subtype non-mask with raw epoch smaller than tow_last-1800
        // triggers tow0 advance
        let mut l6 = L6Buf::default();
        l6.tow0 = 3600;
        l6.tow_last = 3599 + 3600; // 7199 — near hour end
        let mut pos = 0;
        setbitu(&mut l6.buff, pos, 12, 100); // raw epoch 100 (next hour)
        pos += 12;
        setbitu(&mut l6.buff, pos, 4, 5);
        pos += 4;
        setbitu(&mut l6.buff, pos, 1, 1);
        pos += 1;
        setbitu(&mut l6.buff, pos, 4, 2);
        pos += 4;
        let _ = pos;
        let h = decode_cssr_head(&mut l6, CSSR_TYPE_OC, 0);
        // tow0 3600+raw100=3700 < tow_last 7199-1800=5399 => wrap: tow0 7200, tow 7300
        assert_eq!(h.tow, 7300);
        assert_eq!(l6.tow0, 7200);
    }
}

/// fidelity: sigmask2sig — expand per-satellite cellmasks into signal-code lists.
/// code values are the OBSCODES table indices (fidelity: upstream CODE_* constants
/// share the same numbering). signal tables per system follow upstream exactly.
pub fn sigmask2sig(mask: &CssrMask, sats_sys: &[(i32, usize)]) -> (Vec<usize>, Vec<Vec<i32>>) {
    use mrtk_io::sigplan::obs2code;
    // upstream tables as obs strings — index into OBSCODES via obs2code
    const GPS: [&str; 14] = [
        "1C", "1P", "1W", "1S", "1L", "1X", "2S", "2L", "2X", "2P", "2W", "5I", "5Q", "5X",
    ];
    const GLO: [&str; 7] = ["1C", "1P", "2C", "2P", "3I", "3Q", "3X"];
    const GAL: [&str; 12] = [
        "1B", "1C", "1X", "5I", "5Q", "5X", "7I", "7Q", "7X", "8I", "8Q", "8X",
    ];
    const QZS: [&str; 10] = ["1C", "1S", "1L", "1X", "2S", "2L", "2X", "5I", "5Q", "5X"];
    const BDS: [&str; 9] = ["2I", "2Q", "2X", "6I", "6Q", "6X", "7I", "7Q", "7X"];
    let mut nsig = Vec::new();
    let mut sig = Vec::new();
    let mut sys_p = usize::MAX;
    let mut code: Vec<i32> = Vec::new();
    let mut nsig_s = 0usize;
    for (j, &(_sat, sys_id)) in sats_sys.iter().enumerate() {
        if sys_id != sys_p {
            let table: &[&str] = match sys_id {
                0 => &GPS,
                1 => &GLO,
                2 => &GAL,
                4 => &QZS,
                3 => &BDS,
                _ => &[],
            };
            code.clear();
            for (k, c) in table.iter().enumerate().take(CSSR_MAX_SIG) {
                if (mask.sigmask[sys_id] >> (CSSR_MAX_SIG - 1 - k)) & 1 != 0 {
                    code.push(obs2code(c) as i32);
                }
            }
            nsig_s = code.len();
        }
        sys_p = sys_id;
        let mut n = 0usize;
        let mut sigs = Vec::new();
        for (k, &ck) in code.iter().enumerate().take(nsig_s) {
            if (mask.cellmask[j] >> (nsig_s - 1 - k)) & 1 != 0 {
                sigs.push(ck);
                n += 1;
            }
        }
        nsig.push(n);
        sig.push(sigs);
    }
    (nsig, sig)
}
