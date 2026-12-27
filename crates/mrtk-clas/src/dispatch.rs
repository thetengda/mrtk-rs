//! decode dispatch — fidelity port of decode_qzs_msg message framing:
//! ctype 4073 + subtype extraction then per-subtype decode. integrates the
//! byte-stream assembly with the subtype decoders into a channel-level machine.

use crate::atmos::SsrNet;
use crate::bank::{get_close_orbit, get_close_trop, BankCtrl};
use crate::bytestream::{getbitu, input_cssr, L6Buf, CSSR_REF_MAX};
use crate::decode::{decode_cssr_mask, CssrMask, WeekRefAnchor, CSSR_REF_MASK};
use crate::ssr::{decode_cssr_cc, decode_cssr_oc, DecSsr, CSSR_INVALID_VALUE, MAXSAT};

pub const CSSR_MAX_NET: usize = 32;

/// channel-level decode state — masks + per-satellite corrections + networks + bank
pub struct ChannelState {
    pub l6: L6Buf,
    pub mask: CssrMask,
    pub dec: Vec<DecSsr>,
    pub nets: Vec<SsrNet>,
    pub net_svmasks: [u64; CSSR_MAX_NET],
    pub bank: BankCtrl,
    pub delivery: u8,
    pub facility: i32,
    pub iod: i32,
    /// decoded message counters per subtype (diagnostics)
    pub nmsg: [usize; 13],
    /// dispatch attempt counters per subtype (diagnostics)
    pub attempts: [usize; 16],
    /// upstream decode_qzs_msg ret=10 count: completed sync=0 correction messages
    pub nret10: usize,
    pub last_subtype: i32,
    /// grid positions per network (from grid definition file)
    pub grid_pos: crate::griddef::GridPos,
    /// upstream ctx.grid_stat[ch][network][gridpoint], zero until checked
    pub grid_stat: Vec<Vec<i32>>,
    /// upstream per-channel grid interpolation selection state
    pub grid: crate::gridsel::ClasGrid,
    /// upstream current/backup correction snapshots and backup grid
    pub current: crate::corr::ClasCorr,
    pub backup: crate::corr::ClasCorr,
    pub backup_grid: crate::gridsel::ClasGrid,
    pub si_data: [u64; 4],
    /// fidelity: cssr_t si_cnt/si_sz — ST10 service-information counter and block size
    pub si_cnt: i32,
    pub si_sz: i32,
}

impl Default for ChannelState {
    fn default() -> Self {
        ChannelState {
            l6: L6Buf::default(),
            mask: CssrMask::default(),
            dec: vec![DecSsr::default(); MAXSAT],
            nets: vec![SsrNet::default(); CSSR_MAX_NET],
            net_svmasks: [0; CSSR_MAX_NET],
            bank: BankCtrl::default(),
            delivery: 0,
            facility: 0,
            iod: -1,
            nmsg: [0; 13],
            attempts: [0; 16],
            nret10: 0,
            last_subtype: 0,
            grid_pos: crate::griddef::GridPos::default(),
            grid_stat: vec![vec![0; crate::atmos::CLAS_MAX_GP]; crate::griddef::CLAS_MAX_NETWORK],
            grid: crate::gridsel::ClasGrid::default(),
            current: crate::corr::ClasCorr::default(),
            backup: crate::corr::ClasCorr::default(),
            backup_grid: crate::gridsel::ClasGrid::default(),
            si_data: [0; 4],
            si_cnt: 0,
            si_sz: 0,
        }
    }
}

/// fidelity: svmask2nsatlist through cssr_gnss2sys — CSSR gnss ids map to systems
/// with prn bases (GPS/GLO/GAL/BDS 1, QZS 193, SBS 120); global satellite numbers
/// come from the shared mrtk-io satno scheme so downstream indexing matches upstream.
pub fn mask_satlist(mask: &CssrMask) -> Vec<(i32, bool)> {
    use mrtk_io::sig::satno;
    use mrtk_io::NavSys;
    let mut out = Vec::new();
    for (id, &svm) in mask.svmask.iter().enumerate() {
        if svm == 0 || id >= 16 {
            continue;
        }
        let (sys, prn0) = match id {
            0 => (NavSys::Gps, 1),
            1 => (NavSys::Glo, 1),
            2 => (NavSys::Gal, 1),
            3 => (NavSys::Cmp, 1),
            4 => (NavSys::Qzs, 193),
            _ => continue,
        };
        let is_gal = sys == NavSys::Gal;
        for j in 0..40 {
            if (svm >> (39 - j)) & 1 != 0 {
                let sn = satno(sys, prn0 + j);
                if sn > 0 {
                    out.push((sn, is_gal));
                }
            }
        }
    }
    out
}

/// mask satellites with their cssr system ids — for sigmask2sig expansion
pub fn mask_satlist_sys(mask: &CssrMask) -> Vec<(i32, usize, bool)> {
    use mrtk_io::sig::satno;
    use mrtk_io::NavSys;
    let mut out = Vec::new();
    for (id, &svm) in mask.svmask.iter().enumerate() {
        if svm == 0 || id >= 16 {
            continue;
        }
        let (sys, prn0) = match id {
            0 => (NavSys::Gps, 1),
            1 => (NavSys::Glo, 1),
            2 => (NavSys::Gal, 1),
            3 => (NavSys::Cmp, 1),
            4 => (NavSys::Qzs, 193),
            _ => continue,
        };
        let is_gal = sys == NavSys::Gal;
        for j in 0..40 {
            if (svm >> (39 - j)) & 1 != 0 {
                let sn = satno(sys, prn0 + j);
                if sn > 0 {
                    out.push((sn, id, is_gal));
                }
            }
        }
    }
    out
}

/* fidelity: upstream check_bit_width_* pre-checks. A compact-CSSR message may
straddle several L6 frames; decoding before its final bit is assembled reads
zero padding as correction data and, worse, writes those artifacts into the
correction bank. These checks use the same mask-dependent bit layouts as
upstream and leave nbit untouched until the whole message is available. */
fn width_sats(mask: &CssrMask) -> Vec<(i32, usize, bool)> {
    mask_satlist_sys(mask)
}

fn width_nsig(mask: &CssrMask, sats_sys: &[(i32, usize)]) -> Vec<usize> {
    crate::decode::sigmask2sig(mask, sats_sys).0
}

fn check_bit_width_mask(l6: &L6Buf, i0: usize) -> bool {
    if i0 + 33 > l6.havebit as usize {
        return false;
    }
    let ngnss = getbitu(&l6.buff, i0 + 29, 4) as usize;
    let mut i = i0 + 33;
    for _ in 0..ngnss {
        if i + 61 > l6.havebit as usize {
            return false;
        }
        let svmask = (getbitu(&l6.buff, i + 4, 8) << 32) | getbitu(&l6.buff, i + 12, 32);
        let sigmask = getbitu(&l6.buff, i + 44, 16) as u16;
        let cmi = getbitu(&l6.buff, i + 60, 1) != 0;
        i += 61;
        if cmi {
            let nsat = crate::decode::svmask2nsat(svmask);
            let nsig = sigmask.count_ones() as usize;
            if i + nsat * nsig > l6.havebit as usize {
                return false;
            }
            i += nsat * nsig;
        }
    }
    true
}

fn check_bit_width_oc(l6: &L6Buf, mask: &CssrMask, i0: usize) -> bool {
    let mut i = i0 + 21;
    if i > l6.havebit as usize {
        return false;
    }
    for (_, _, is_gal) in width_sats(mask) {
        i += if is_gal { 51 } else { 49 };
        if i > l6.havebit as usize {
            return false;
        }
    }
    true
}

fn check_bit_width_cc(l6: &L6Buf, mask: &CssrMask, i0: usize) -> bool {
    let nsat = width_sats(mask).len();
    i0 + 21 + 15 * nsat <= l6.havebit as usize
}

fn check_bit_width_cb_pb(l6: &L6Buf, mask: &CssrMask, i0: usize, bits_per_sig: usize) -> bool {
    let sats = width_sats(mask);
    let sats_sys: Vec<(i32, usize)> = sats.iter().map(|&(sat, sys, _)| (sat, sys)).collect();
    let nsig_total: usize = width_nsig(mask, &sats_sys).iter().sum();
    i0 + 21 + nsig_total * bits_per_sig <= l6.havebit as usize
}

fn check_bit_width_bias(l6: &L6Buf, mask: &CssrMask, i0: usize) -> bool {
    let sats = width_sats(mask);
    let nsat = sats.len();
    let sats_sys: Vec<(i32, usize)> = sats.iter().map(|&(sat, sys, _)| (sat, sys)).collect();
    let nsig = width_nsig(mask, &sats_sys);
    if i0 + 24 > l6.havebit as usize {
        return false;
    }
    let mut i = i0 + 21;
    let cbflag = getbitu(&l6.buff, i, 1) != 0;
    i += 1;
    let pbflag = getbitu(&l6.buff, i, 1) != 0;
    i += 1;
    let netflag = getbitu(&l6.buff, i, 1) != 0;
    i += 1;
    let mut netmask = 0u64;
    if netflag {
        if i + 5 + nsat > l6.havebit as usize {
            return false;
        }
        i += 5;
        netmask = getbitu(&l6.buff, i, nsat);
        i += nsat;
    }
    let slen = if cbflag { 11 } else { 0 } + if pbflag { 17 } else { 0 };
    for (k, &nsig_k) in nsig.iter().enumerate().take(nsat) {
        if netflag && ((netmask >> (nsat - 1 - k)) & 1) == 0 {
            continue;
        }
        for _ in 0..nsig_k {
            if i + slen > l6.havebit as usize {
                return false;
            }
            i += slen;
        }
    }
    true
}

fn check_bit_width_ura(l6: &L6Buf, mask: &CssrMask, i0: usize) -> bool {
    let nsat = width_sats(mask).len();
    i0 + 21 + 6 * nsat <= l6.havebit as usize
}

fn check_bit_width_stec(l6: &L6Buf, mask: &CssrMask, i0: usize) -> bool {
    const SLEN_T: [usize; 4] = [20, 44, 54, 70];
    let nsat = width_sats(mask).len();
    if i0 + 28 + nsat > l6.havebit as usize {
        return false;
    }
    let mut i = i0 + 21;
    let stec_type = getbitu(&l6.buff, i, 2) as usize;
    i += 2;
    i += 5;
    let net_svmask = getbitu(&l6.buff, i, nsat);
    i += nsat;
    let nsat_local = (0..nsat)
        .filter(|&j| ((net_svmask >> (nsat - 1 - j)) & 1) != 0)
        .count();
    i + nsat_local * SLEN_T[stec_type.min(3)] <= l6.havebit as usize
}

fn check_bit_width_grid(l6: &L6Buf, mask: &CssrMask, i0: usize) -> bool {
    let nsat = width_sats(mask).len();
    if i0 + 41 + nsat > l6.havebit as usize {
        return false;
    }
    let mut i = i0 + 21;
    let trop_type = getbitu(&l6.buff, i, 2) as usize;
    i += 2;
    let sz_idx = getbitu(&l6.buff, i, 1) as usize;
    i += 1;
    i += 5;
    let net_svmask = getbitu(&l6.buff, i, nsat);
    i += nsat;
    i += 6;
    let ngp = getbitu(&l6.buff, i, 6) as usize;
    i += 6;
    let sz_trop = if trop_type == 0 { 0 } else { 17 };
    let sz_stec = if sz_idx == 0 { 7 } else { 16 };
    let nsat_local = (0..nsat)
        .filter(|&k| ((net_svmask >> (nsat - 1 - k)) & 1) != 0)
        .count();
    i + ngp * (sz_trop + nsat_local * sz_stec) <= l6.havebit as usize
}

fn check_bit_width_combo(l6: &L6Buf, mask: &CssrMask, i0: usize) -> bool {
    let sats = width_sats(mask);
    let nsat = sats.len();
    if i0 + 24 > l6.havebit as usize {
        return false;
    }
    let mut i = i0 + 21;
    let flg_orbit = getbitu(&l6.buff, i, 1) != 0;
    i += 1;
    let flg_clock = getbitu(&l6.buff, i, 1) != 0;
    i += 1;
    let flg_net = getbitu(&l6.buff, i, 1) != 0;
    i += 1;
    let mut net_svmask = 0u64;
    if flg_net {
        if i + 5 + nsat > l6.havebit as usize {
            return false;
        }
        i += 5;
        net_svmask = getbitu(&l6.buff, i, nsat);
        i += nsat;
    }
    for (j, &(_, _, is_gal)) in sats.iter().enumerate().take(nsat) {
        if flg_net && ((net_svmask >> (nsat - 1 - j)) & 1) == 0 {
            continue;
        }
        if flg_orbit {
            i += if is_gal { 10 } else { 8 } + 41;
            if i > l6.havebit as usize {
                return false;
            }
        }
        if flg_clock {
            i += 15;
            if i > l6.havebit as usize {
                return false;
            }
        }
    }
    true
}

fn check_bit_width_atmos(l6: &L6Buf, mask: &CssrMask, i0: usize) -> bool {
    const DSTEC_SZ_T: [usize; 4] = [4, 4, 5, 7];
    const TROP_SZ_T: [usize; 4] = [9, 23, 30, 30];
    const STEC_SZ_T: [usize; 4] = [14, 38, 48, 64];
    let nsat = width_sats(mask).len();
    if i0 + 36 > l6.havebit as usize {
        return false;
    }
    let mut i = i0 + 21;
    let trop_avail = getbitu(&l6.buff, i, 2) as usize;
    i += 2;
    let stec_avail = getbitu(&l6.buff, i, 2) as usize;
    i += 2;
    i += 5;
    let ngp = getbitu(&l6.buff, i, 6) as usize;
    i += 6;
    if trop_avail != 0 {
        if i + 6 > l6.havebit as usize {
            return false;
        }
        i += 6;
    }
    if trop_avail & 1 != 0 {
        if i + 2 > l6.havebit as usize {
            return false;
        }
        let trop_type = getbitu(&l6.buff, i, 2) as usize;
        i += 2;
        let sz = TROP_SZ_T[trop_type.min(3)];
        if i + sz > l6.havebit as usize {
            return false;
        }
        i += sz;
    }
    if trop_avail & 2 != 0 {
        if i + 5 > l6.havebit as usize {
            return false;
        }
        let sz_idx = getbitu(&l6.buff, i, 1) as usize;
        i += 1;
        i += 4;
        let sz = if sz_idx == 0 { 6 } else { 8 };
        if i + sz * ngp > l6.havebit as usize {
            return false;
        }
        i += sz * ngp;
    }
    if stec_avail != 0 {
        if i + nsat > l6.havebit as usize {
            return false;
        }
        let net_svmask = getbitu(&l6.buff, i, nsat);
        i += nsat;
        for j in 0..nsat {
            if ((net_svmask >> (nsat - 1 - j)) & 1) == 0 {
                continue;
            }
            if i + 6 > l6.havebit as usize {
                return false;
            }
            i += 6;
            if stec_avail & 1 != 0 {
                if i + 2 > l6.havebit as usize {
                    return false;
                }
                let stec_type = getbitu(&l6.buff, i, 2) as usize;
                i += 2;
                let sz = STEC_SZ_T[stec_type.min(3)];
                if i + sz > l6.havebit as usize {
                    return false;
                }
                i += sz;
            }
            if stec_avail & 2 != 0 {
                if i + 2 > l6.havebit as usize {
                    return false;
                }
                let sz_idx = getbitu(&l6.buff, i, 2) as usize;
                i += 2;
                i += ngp * DSTEC_SZ_T[sz_idx.min(3)];
                if i > l6.havebit as usize {
                    return false;
                }
            }
        }
    }
    true
}

fn check_bit_width_si(l6: &L6Buf, i0: usize) -> bool {
    if i0 + 6 > l6.havebit as usize {
        return false;
    }
    let data_sz = getbitu(&l6.buff, i0 + 4, 2) as usize;
    i0 + 6 + 40 * (data_sz + 1) <= l6.havebit as usize
}

fn check_bit_width(l6: &L6Buf, mask: &CssrMask, subtype: i32, i0: usize) -> bool {
    match subtype {
        1 => check_bit_width_mask(l6, i0),
        2 => check_bit_width_oc(l6, mask, i0),
        3 => check_bit_width_cc(l6, mask, i0),
        4 => check_bit_width_cb_pb(l6, mask, i0, 11),
        5 => check_bit_width_cb_pb(l6, mask, i0, 17),
        6 => check_bit_width_bias(l6, mask, i0),
        7 => check_bit_width_ura(l6, mask, i0),
        8 => check_bit_width_stec(l6, mask, i0),
        9 => check_bit_width_grid(l6, mask, i0),
        10 => check_bit_width_si(l6, i0),
        11 => check_bit_width_combo(l6, mask, i0),
        12 => check_bit_width_atmos(l6, mask, i0),
        _ => false,
    }
}

/// process all complete messages available in the channel bit buffer.
/// returns count of messages decoded this call.
pub fn decode_available(ch: &mut ChannelState, week: i32) -> usize {
    decode_available_with_anchor(ch, week, None)
}

/// process available messages with the sibling-channel anchor upstream consults
/// when this channel decodes its first ST1 after a week rollover
pub fn decode_available_with_anchor(
    ch: &mut ChannelState,
    week: i32,
    anchor: Option<WeekRefAnchor>,
) -> usize {
    /* fidelity: the GPS week reference is initialized once and then held fixed;
    week_ref carries rollover deltas. The feed-time week argument is only a
    startup fallback for direct byte-feed users, not a per-byte override. */
    let week = if ch.l6.week_base != 0 {
        ch.l6.week_base
    } else {
        week
    };
    let mut count = 0;
    'one: {
        if std::env::var("LEFTOVER_DEBUG").is_ok() && ch.l6.nbit >= 0 && count > 0 {
            let left = ch.l6.havebit - ch.l6.nbit;
            if left > 30 && ch.l6.nframe >= 5 {
                eprintln!(
                    "leftover nframe={} nbit={} have={} left={}",
                    ch.l6.nframe, ch.l6.nbit, ch.l6.havebit, left
                );
            }
        }
        if ch.l6.frame == 0 || ch.l6.nbit == -1 {
            break 'one;
        }
        let i0 = ch.l6.nbit as usize;
        if i0 + 16 > ch.l6.havebit as usize {
            break 'one;
        }
        let ctype = getbitu(&ch.l6.buff, i0, 12) as i32;
        ch.l6.ctype = ctype;
        if ctype != 4073 {
            if std::env::var("SEQ_DEBUG").is_ok() {
                let mut nonzero = 0usize;
                let mut first_nz = 0usize;
                for p in i0..ch.l6.havebit as usize {
                    if getbitu(&ch.l6.buff, p, 1) != 0 {
                        nonzero += 1;
                        if first_nz == 0 {
                            first_nz = p - i0;
                        }
                    }
                }
                eprintln!(
                    "ctype-miss at nbit={} have={} prev_type={} ctype={} trailing_nonzero={} first_nz_at={}",
                    i0, ch.l6.havebit, ch.last_subtype, ctype, nonzero, first_nz
                );
            }
            ch.l6.nbit = -1;
            ch.l6.frame = 0;
            break 'one;
        }
        let subtype = getbitu(&ch.l6.buff, i0 + 12, 4) as i32;
        ch.l6.subtype = subtype;
        if subtype != 1 && !ch.l6.decode_start {
            break 'one;
        }
        if !check_bit_width(&ch.l6, &ch.mask, subtype, i0 + 16) {
            break 'one;
        }
        let start = i0 + 16;
        let sync = getbitu(&ch.l6.buff, start + if subtype == 1 { 24 } else { 16 }, 1) != 0;
        // fidelity: correction epochs are each message's OWN tow — the decoders
        // receive the week-base time and add h.tow themselves (pre-capturing the
        // full time here used the PRIOR message's tow — the mask's — collapsing
        // distinct epochs); bank writes below read tow_last after the decode
        let time_gps_s = 315964800.0 + (week as f64) * 604800.0;
        let facility_match =
            ch.mask.l6facility == ch.facility || ch.mask.l6facility == 0 || ch.facility == 0;
        let before = ch.l6.nbit;
        if std::env::var("DISP_DEBUG").is_ok() {
            ch.attempts[subtype as usize & 0xF] += 1;
        }
        if std::env::var("SEQ_DEBUG").is_ok() {
            eprintln!(
                "seq subtype={} nbit={} have={}",
                subtype, ch.l6.nbit, ch.l6.havebit
            );
        }
        match subtype {
            1 => {
                if let Some((_end, _sync)) = decode_cssr_mask(
                    &mut ch.l6,
                    &mut ch.mask,
                    ch.delivery as i32,
                    ch.facility,
                    start,
                    anchor,
                ) {
                    ch.iod = ch.mask.iod;
                    ch.nmsg[1] += 1;
                    count += 1;
                } else {
                    break 'one;
                }
            }
            2 => {
                let sats = mask_satlist(&ch.mask);
                let c = sats;
                if decode_cssr_oc(
                    &mut ch.l6,
                    &mut ch.dec,
                    &c,
                    ch.iod,
                    facility_match,
                    time_gps_s,
                    start,
                )
                .is_some()
                {
                    crate::bank::check_cssr_changed_facility(&mut ch.bank, ch.facility);
                    crate::bank::set_bank_orbit(
                        &mut ch.bank,
                        &ch.dec,
                        315964800.0 + (week as f64) * 604800.0 + ch.l6.tow_last as f64,
                        0,
                    );
                    ch.nmsg[2] += 1;
                    count += 1;
                } else {
                    break 'one;
                }
            }
            3 => {
                let sats: Vec<i32> = mask_satlist(&ch.mask).iter().map(|s| s.0).collect();
                if decode_cssr_cc(
                    &mut ch.l6,
                    &mut ch.dec,
                    &sats,
                    ch.iod,
                    facility_match,
                    time_gps_s,
                    start,
                )
                .is_some()
                {
                    crate::bank::check_cssr_changed_facility(&mut ch.bank, ch.facility);
                    crate::bank::set_bank_clock(
                        &mut ch.bank,
                        &ch.dec,
                        315964800.0 + (week as f64) * 604800.0 + ch.l6.tow_last as f64,
                        0,
                        ch.delivery as i32,
                    );
                    ch.nmsg[3] += 1;
                    count += 1;
                } else {
                    break 'one;
                }
            }
            4 | 5 => {
                use crate::decode::sigmask2sig;
                use crate::ssr::{decode_cssr_cb, decode_cssr_pb, BiasCtx};
                let sats_sys = mask_satlist_sys(&ch.mask);
                let sats: Vec<i32> = sats_sys.iter().map(|s| s.0).collect();
                let sys_pairs: Vec<(i32, usize)> = sats_sys.iter().map(|s| (s.0, s.1)).collect();
                let (nsig, sig) = sigmask2sig(&ch.mask, &sys_pairs);
                let ctx = BiasCtx {
                    sats: &sats,
                    nsig: &nsig,
                    sig: &sig,
                    iod_mask: ch.iod,
                    facility_match,
                    time_gps_s,
                };
                let r = if subtype == 4 {
                    decode_cssr_cb(&mut ch.l6, &mut ch.dec, &ctx, start)
                } else {
                    decode_cssr_pb(&mut ch.l6, &mut ch.dec, &ctx, start)
                };
                if r.is_some() {
                    if subtype == 4 {
                        crate::bank::check_cssr_changed_facility(&mut ch.bank, ch.facility);
                        let mut nx = ch.bank.next_bias;
                        crate::bank::set_bank_cbias(
                            &mut ch.bank.bias,
                            &mut nx,
                            &ch.dec,
                            315964800.0 + (week as f64) * 604800.0 + ch.l6.tow_last as f64,
                            0,
                        );
                        ch.bank.next_bias = nx;
                    } else {
                        crate::bank::check_cssr_changed_facility(&mut ch.bank, ch.facility);
                        let mut nx = ch.bank.next_bias;
                        crate::bank::set_bank_pbias(
                            &mut ch.bank.bias,
                            &mut nx,
                            &ch.dec,
                            315964800.0 + (week as f64) * 604800.0 + ch.l6.tow_last as f64,
                            0,
                        );
                        ch.bank.next_bias = nx;
                    }
                    ch.nmsg[subtype as usize] += 1;
                    count += 1;
                } else {
                    break 'one;
                }
            }
            6 => {
                use crate::decode::sigmask2sig;
                use crate::ssr::{decode_cssr_bias, BiasCtx};
                let sats_sys = mask_satlist_sys(&ch.mask);
                let sats: Vec<i32> = sats_sys.iter().map(|s| s.0).collect();
                let sys_pairs: Vec<(i32, usize)> = sats_sys.iter().map(|s| (s.0, s.1)).collect();
                let (nsig, sig) = sigmask2sig(&ch.mask, &sys_pairs);
                let ctx = BiasCtx {
                    sats: &sats,
                    nsig: &nsig,
                    sig: &sig,
                    iod_mask: ch.iod,
                    facility_match,
                    time_gps_s,
                };
                if let Some(out) = decode_cssr_bias(&mut ch.l6, &mut ch.dec, &ctx, start) {
                    if std::env::var("ST6END_DEBUG").is_ok() {
                        eprintln!("st6 end={} start={}", out.end, start);
                    }
                    if out.cb_present {
                        crate::bank::check_cssr_changed_facility(&mut ch.bank, ch.facility);
                        let mut nx = ch.bank.next_bias;
                        crate::bank::set_bank_cbias(
                            &mut ch.bank.bias,
                            &mut nx,
                            &ch.dec,
                            315964800.0 + (week as f64) * 604800.0 + ch.l6.tow_last as f64,
                            out.network,
                        );
                        ch.bank.next_bias = nx;
                    }
                    if out.pb_present {
                        crate::bank::check_cssr_changed_facility(&mut ch.bank, ch.facility);
                        let mut nx = ch.bank.next_bias;
                        crate::bank::set_bank_pbias(
                            &mut ch.bank.bias,
                            &mut nx,
                            &ch.dec,
                            315964800.0 + (week as f64) * 604800.0 + ch.l6.tow_last as f64,
                            out.network,
                        );
                        ch.bank.next_bias = nx;
                    }
                    ch.nmsg[6] += 1;
                    count += 1;
                } else {
                    break 'one;
                }
            }
            7 => {
                use crate::ssr::decode_cssr_ura;
                let sats: Vec<i32> = mask_satlist(&ch.mask).iter().map(|s| s.0).collect();
                if decode_cssr_ura(
                    &mut ch.l6,
                    &mut ch.dec,
                    &sats,
                    ch.iod,
                    facility_match,
                    time_gps_s,
                    start,
                )
                .is_some()
                {
                    ch.nmsg[7] += 1;
                    count += 1;
                } else {
                    break 'one;
                }
            }
            8 => {
                use crate::atmos::{decode_cssr_stec, NetCtx};
                let sats: Vec<i32> = mask_satlist(&ch.mask).iter().map(|s| s.0).collect();
                let ctx = NetCtx {
                    sats: &sats,
                    iod_mask: ch.iod,
                    facility_match,
                    time_gps_s,
                };
                let mut svmask_out = 0u64;
                // decode into a scratch net first — network id only known inside
                let mut scratch = crate::atmos::SsrNet::default();
                if let Some((_end, inet)) =
                    decode_cssr_stec(&mut ch.l6, &mut scratch, &mut svmask_out, &ctx, start)
                {
                    // fidelity: upstream ssrn[inet] is ONE persistent struct
                    // shared by ST8 (coefficients a/sat_f/quality_f — fresh
                    // from this message) and ST9 (grid residuals — preserved
                    // from the existing entry)
                    {
                        let dst = &mut ch.nets[inet as usize];
                        scratch.grid = dst.grid;
                        scratch.stec = dst.stec;
                        scratch.stec0 = dst.stec0;
                        scratch.sat = dst.sat;
                        scratch.nsat = dst.nsat;
                        scratch.trop_wet = dst.trop_wet;
                        scratch.trop_total = dst.trop_total;
                        scratch.ngp = dst.ngp;
                        scratch.t0[0] = dst.t0[0];
                        scratch.quality = dst.quality;
                        *dst = scratch;
                    }
                    ch.net_svmasks[inet as usize] = svmask_out;
                    ch.nmsg[8] += 1;
                    count += 1;
                } else {
                    break 'one;
                }
            }
            9 => {
                use crate::atmos::{decode_cssr_grid, NetCtx};
                let sats: Vec<i32> = mask_satlist(&ch.mask).iter().map(|s| s.0).collect();
                let ctx = NetCtx {
                    sats: &sats,
                    iod_mask: ch.iod,
                    facility_match,
                    time_gps_s,
                };
                let mut svmask_out = 0u64;
                let mut scratch = crate::atmos::SsrNet::default();
                if let Some((_end, inet)) = decode_cssr_grid(
                    &mut ch.l6,
                    &mut scratch,
                    &mut svmask_out,
                    &ctx,
                    &ch.grid_pos.pos,
                    start,
                    Some(&ch.nets),
                ) {
                    // fidelity: upstream l6->time = gpst2time(week, tow) computed
                    // AFTER the message's own head decode — the correction epoch
                    // is the message tow, not the prior (mask) tow. pre-capturing
                    // collapsed distinct correction epochs into one bank slot
                    let msg_time = 315964800.0 + (week as f64) * 604800.0 + ch.l6.tow_last as f64;
                    if std::env::var("GRIDTOW_DEBUG").is_ok() {
                        eprintln!(
                            "gridtow st9 inet={} tow_last={} msg_time={:.0}",
                            inet, ch.l6.tow_last, msg_time
                        );
                    }
                    crate::bank::check_cssr_changed_facility(&mut ch.bank, ch.facility);
                    let mut nx = ch.bank.next_trop;
                    crate::bank::set_bank_trop(
                        &mut ch.bank.trop,
                        &mut nx,
                        &scratch,
                        msg_time,
                        inet,
                        &ch.bank.latest_trop,
                    );
                    ch.bank.next_trop = nx;
                    crate::bank::set_latest_trop(
                        &mut ch.bank.latest_trop,
                        msg_time,
                        &scratch,
                        inet,
                    );
                    // fidelity: ST9 preserves the ST8-owned coefficient fields
                    // (a/sat_f/quality_f + their timestamps) — the polynomial
                    // base the grid reconstruction depends on (the cm-only-STEC
                    // root cause — ledger)
                    {
                        let dst = &mut ch.nets[inet as usize];
                        scratch.a = dst.a;
                        scratch.sat_f = dst.sat_f;
                        scratch.quality_f = dst.quality_f;
                        scratch.nsat_f = dst.nsat_f;
                        scratch.t0[1] = dst.t0[1];
                        scratch.udi[1] = dst.udi[1];
                        scratch.iod[1] = dst.iod[1];
                        *dst = scratch;
                    }
                    ch.net_svmasks[inet as usize] = svmask_out;
                    ch.nmsg[9] += 1;
                    count += 1;
                } else {
                    break 'one;
                }
            }
            10 => {
                use crate::atmos::decode_cssr_si;
                let (_end, _sync, cnt, sz, data) = decode_cssr_si(&mut ch.l6, start);
                ch.si_data = data;
                ch.si_cnt = cnt;
                ch.si_sz = sz;
                ch.nmsg[10] += 1;
                count += 1;
            }
            11 => {
                use crate::ssr::decode_cssr_combo;
                let sats = mask_satlist(&ch.mask);
                if let Some((_end, flg_orbit, flg_clock, netid)) = decode_cssr_combo(
                    &mut ch.l6,
                    &mut ch.dec,
                    &sats,
                    ch.iod,
                    facility_match,
                    time_gps_s,
                    start,
                ) {
                    crate::bank::check_cssr_changed_facility(&mut ch.bank, ch.facility);
                    if netid > 0 {
                        ch.bank.separation |= 1 << (netid - 1);
                    }
                    let msg_time = 315964800.0 + (week as f64) * 604800.0 + ch.l6.tow_last as f64;
                    if flg_orbit {
                        crate::bank::set_bank_orbit(&mut ch.bank, &ch.dec, msg_time, netid);
                    }
                    if flg_clock {
                        crate::bank::set_bank_clock(
                            &mut ch.bank,
                            &ch.dec,
                            msg_time,
                            netid,
                            ch.delivery as i32,
                        );
                    }
                    ch.nmsg[11] += 1;
                    count += 1;
                } else {
                    break 'one;
                }
            }
            12 => {
                use crate::atmos::{decode_cssr_atmos, NetCtx};
                let sats: Vec<i32> = mask_satlist(&ch.mask).iter().map(|s| s.0).collect();
                let ctx = NetCtx {
                    sats: &sats,
                    iod_mask: ch.iod,
                    facility_match,
                    time_gps_s,
                };
                let mut svmask_out = 0u64;
                let mut scratch = ch.nets[0].clone();
                if let Some((_end, inet)) = decode_cssr_atmos(
                    &mut ch.l6,
                    &mut scratch,
                    &mut svmask_out,
                    &ctx,
                    &ch.grid_pos.pos,
                    start,
                ) {
                    let msg_time = 315964800.0 + (week as f64) * 604800.0 + ch.l6.tow_last as f64;
                    if std::env::var("GRIDTOW_DEBUG").is_ok() {
                        eprintln!(
                            "gridtow st12 inet={} tow_last={} msg_time={:.0}",
                            inet, ch.l6.tow_last, msg_time
                        );
                    }
                    crate::bank::check_cssr_changed_facility(&mut ch.bank, ch.facility);
                    let mut nx = ch.bank.next_trop;
                    crate::bank::set_bank_trop(
                        &mut ch.bank.trop,
                        &mut nx,
                        &scratch,
                        msg_time,
                        inet,
                        &ch.bank.latest_trop,
                    );
                    ch.bank.next_trop = nx;
                    crate::bank::set_latest_trop(
                        &mut ch.bank.latest_trop,
                        msg_time,
                        &scratch,
                        inet,
                    );
                    ch.nets[inet as usize] = scratch;
                    ch.net_svmasks[inet as usize] = svmask_out;
                    ch.nmsg[12] += 1;
                    count += 1;
                } else {
                    break 'one;
                }
            }
            _ => break 'one,
        }
        // bit-width guard: a message straddling the end of the assembled bits
        // must not be consumed — reads past havebit are zero-padded garbage and
        // corrupt the bit position (and can overrun the bit buffer). roll the
        // read position back; the message retries once more frames assemble.
        // upstream solves this with per-type check_bit_width_* pre-checks —
        // porting those exactly is queued (ledger); this guard is the safety net
        if ch.l6.nbit as usize > ch.l6.havebit as usize {
            ch.l6.nbit = before;
            break 'one;
        }
        ch.last_subtype = subtype;
        if ch.l6.nbit == before {
            break 'one; // no progress — avoid spinning
        }
        if !sync {
            ch.nret10 += 1;
        }
        /* fidelity: decode_qzs_msg handles at most one message per invocation.
        Since feed_byte invokes it for every input byte, parity bytes drain any
        backlog in the same order as upstream realtime input. */
        break 'one;
    }
    count
}

/// fidelity: clas_set_l6tag — per-frame receiver time tag driving the frame-gap
/// discard rule; write before feeding the frame's bytes
pub fn set_l6tag(ch: &mut ChannelState, tag: f64) {
    ch.l6.ftag = tag;
}

fn backup_cssr_time(corr: &crate::corr::ClasCorr) -> f64 {
    corr.clock_time.max(corr.orbit_time).max(corr.bias_time)
}

/// fidelity: backup_usable — live bank, matching facility and no more than
/// 180 s since the newest orbit/clock/bias epoch of the backup snapshot
pub fn backup_valid(ch: &ChannelState, time: f64) -> bool {
    ch.bank.in_use
        && ch.backup.in_use
        && ch.backup.facility == ch.bank.facility
        && time - backup_cssr_time(&ch.backup) <= 180.0
}

/// fidelity: clas_backup_current (single-channel l6mrg=0 lane)
pub fn backup_current(ch: &mut ChannelState) {
    ch.backup = ch.current.clone();
    ch.backup_grid = ch.grid;
}

/// fidelity: clas_clear_current
pub fn clear_current(ch: &mut ChannelState) {
    ch.current = crate::corr::ClasCorr::default();
}

/// fidelity: clas_restore_backup — restore the snapshot/grid and re-anchor the
/// clock rows to the closest clock entry for the snapshot orbit epoch. Returns
/// false when the backup is not usable, leaving current cleared as upstream does.
pub fn restore_backup(ch: &mut ChannelState, time: f64) -> bool {
    if !backup_valid(ch, time) {
        clear_current(ch);
        return false;
    }
    ch.current = ch.backup.clone();
    ch.grid = ch.backup_grid;
    let network = ch.grid.network;
    if let Some(ci) =
        crate::bank::get_close_clock(&ch.bank, time, ch.current.orbit_time, network, 30.0)
    {
        let clock = ch.bank.clocks[ci].clone();
        if ch.current.clock_time != clock.time_gps_s {
            ch.current.clock_time = clock.time_gps_s;
            ch.current.l6prn = clock.l6prn;
            for i in 0..crate::ssr::MAXSAT {
                if clock.prn[i] != 0 {
                    ch.current.time[i][1] = clock.time_gps_s;
                    ch.current.prn[i][1] = clock.prn[i];
                    ch.current.udi[i][1] = clock.udi[i];
                    ch.current.iod[i][1] = clock.iod[i];
                    ch.current.c0[i] = clock.c0[i];
                    ch.current.flag[i] |= 0x02;
                } else {
                    ch.current.flag[i] &= !0x02;
                    ch.current.prn[i][1] = 0;
                }
            }
        }
    }
    true
}

/// fidelity: clas_check_grid_status — trop validity plus at least eight valid
/// STEC entries make a gridpoint usable. Successful retrieval also ends the
/// network's initial fastfix window once the requested correction time reaches
/// the trop epoch.
pub fn check_grid_status(ch: &mut ChannelState, corr: &crate::corr::ClasCorr) {
    if !corr.in_use
        || corr.network <= 0
        || corr.network as usize >= crate::griddef::CLAS_MAX_NETWORK
    {
        return;
    }
    let network = corr.network as usize;
    if corr.orbit_time == 0.0 || corr.trop_time == 0.0 {
        for stat in ch.grid_stat[network].iter_mut() {
            *stat = 0;
        }
        return;
    }
    if ch.bank.fastfix[network] && corr.update_time - corr.trop_time >= 0.0 {
        ch.bank.fastfix[network] = false;
    }
    for (i, stat) in ch.grid_stat[network]
        .iter_mut()
        .enumerate()
        .take(corr.gridnum.max(0) as usize)
    {
        let valid_zwd = corr
            .zwd
            .get(i)
            .and_then(|z| z.data.as_ref())
            .map(|d| d.valid)
            .unwrap_or(0);
        if valid_zwd == 0 {
            *stat = 0;
            continue;
        }
        let valid = corr.stec.get(i).map(|s| s.data.len()).unwrap_or(0);
        *stat = if valid >= 8 { 1 } else { 0 };
    }
    for stat in ch.grid_stat[network]
        .iter_mut()
        .skip(corr.gridnum.max(0) as usize)
    {
        *stat = 0;
    }
}

/// fidelity: clas_check_grid_status_time — rebuild every preliminary network's
/// grid validity table directly from the correction bank at an observation
/// time. Unlike check_grid_status (which consumes an already assembled corr),
/// this is the post-processing scheduler's epoch-end scan and preserves the
/// upstream outer-index `i` used for trop rows even when a global orbit makes
/// `network` differ from preliminary+1.
pub fn check_grid_status_time(ch: &mut ChannelState, time: f64) {
    if !ch.bank.in_use {
        return;
    }
    for i in 0..crate::griddef::CLAS_MAX_NETWORK - 1 {
        let preliminary = (i + 1) as i32;
        let Some(orbit_idx) = get_close_orbit(&ch.bank, time, preliminary, 180.0)
            .or_else(|| get_close_orbit(&ch.bank, time, 0, 180.0))
        else {
            for stat in ch.grid_stat[preliminary as usize].iter_mut() {
                *stat = 0;
            }
            continue;
        };
        let orbit_network = ch.bank.orbits[orbit_idx].network;
        let network = if orbit_network != 0 {
            orbit_network
        } else {
            preliminary
        };
        let orbit_time = ch.bank.orbits[orbit_idx].time_gps_s;
        let nu = network as usize;
        let trop_idx =
            get_close_trop(&ch.bank, time, orbit_time, network, 30.0, true).or_else(|| {
                if ch.bank.fastfix[nu] {
                    get_close_trop(&ch.bank, time, orbit_time, network, 30.0, false)
                } else {
                    None
                }
            });
        let Some(trop_idx) = trop_idx else {
            for stat in ch.grid_stat[preliminary as usize].iter_mut() {
                *stat = 0;
            }
            continue;
        };

        let trop_time = ch.bank.trop[trop_idx].time_gps_s;
        let gridnum = ch.bank.trop[trop_idx].gridnum[i].max(0) as usize;
        let mut stats = [0i32; crate::atmos::CLAS_MAX_GP];
        for (j, stat) in stats.iter_mut().enumerate().take(gridnum) {
            let trop = &ch.bank.trop[trop_idx];
            if trop.total[i][j] == CSSR_INVALID_VALUE || trop.wet[i][j] == CSSR_INVALID_VALUE {
                continue;
            }
            let satnum = trop.satnum[i][j].max(0) as usize;
            let mut valid = satnum;
            for k in 0..satnum.min(crate::atmos::CSSR_MAX_LOCAL_SV) {
                if trop.iono[i][j][k] == CSSR_INVALID_VALUE {
                    valid -= 1;
                }
            }
            *stat = if valid >= 8 { 1 } else { 0 };
        }
        if ch.bank.fastfix[nu] && time - trop_time >= 0.0 {
            ch.bank.fastfix[nu] = false;
        }
        ch.grid_stat[nu].copy_from_slice(&stats);
    }
}

/// upstream clas_week_ref_isset — the shared week base is valid when nonzero
pub fn week_ref_isset(channels: &[ChannelState]) -> bool {
    channels
        .first()
        .map(|ch| ch.l6.week_base != 0)
        .unwrap_or(false)
}

/// upstream clas_set_week_ref — initialize both channels once from rover time.
/// week_ref is this port's rollover delta from week_base, so initialization
/// resets it to zero and clears per-subtype TOW history exactly as upstream
/// clears tow_ref when installing the absolute week.
pub fn set_week_ref(channels: &mut [ChannelState], week: i32) {
    for ch in channels {
        ch.l6.week_base = week;
        ch.l6.week_ref = [0; CSSR_REF_MAX];
        ch.l6.tow_ref = [-1; CSSR_REF_MAX];
    }
}

/// sibling snapshot consumed by upstream anchor_week_ref at first ST1 decode
pub fn week_ref_anchor(ch: &ChannelState) -> Option<WeekRefAnchor> {
    if ch.l6.tow_ref[CSSR_REF_MASK] == -1 {
        None
    } else {
        Some(WeekRefAnchor {
            week_ref: ch.l6.week_ref[CSSR_REF_MASK],
            tow_ref: ch.l6.tow_ref[CSSR_REF_MASK],
        })
    }
}

/// feed one byte — returns messages decoded when a frame completes
pub fn feed_byte(ch: &mut ChannelState, data: u8, week: i32) -> usize {
    feed_byte_with_anchor(ch, data, week, None)
}

/// feed one byte with the sibling-channel week anchor visible at decode time
pub fn feed_byte_with_anchor(
    ch: &mut ChannelState,
    data: u8,
    week: i32,
    anchor: Option<WeekRefAnchor>,
) -> usize {
    if week > 0 && ch.l6.week_base == 0 {
        ch.l6.week_base = week;
    }
    let had_frame = input_cssr(&mut ch.l6, &mut ch.delivery, data);
    if had_frame {
        let mut hdr = crate::l6::L6Header::default();
        if crate::l6::l6_parse_header(&ch.l6.fbuff, &mut hdr) {
            ch.facility = crate::l6::clas_get_correct_fac(hdr.msgid);
        }
    }
    decode_available_with_anchor(ch, week, anchor)
}

#[cfg(test)]
mod grid_status_time_tests {
    use super::*;

    fn seed_network1(ch: &mut ChannelState, orbit_time: f64, trop_time: f64) {
        ch.bank.orbits[0].in_use = true;
        ch.bank.orbits[0].time_gps_s = orbit_time;
        ch.bank.orbits[0].network = 0;
        ch.bank.trop[0].in_use = true;
        ch.bank.trop[0].time_gps_s = trop_time;
        ch.bank.trop[0].gridnum[0] = 2;
        for j in 0..2 {
            ch.bank.trop[0].total[0][j] = 0.2;
            ch.bank.trop[0].wet[0][j] = 0.1;
            ch.bank.trop[0].satnum[0][j] = 8;
            for k in 0..8 {
                ch.bank.trop[0].iono[0][j][k] = 0.3;
            }
        }
        ch.bank.trop[0].iono[0][1][7] = CSSR_INVALID_VALUE;
    }

    #[test]
    fn grid_status_time_uses_orbit_trop_validity_and_fastfix_rule() {
        let mut ch = ChannelState::default();
        seed_network1(&mut ch, 1000.0, 1000.0);
        check_grid_status_time(&mut ch, 1000.0);
        assert_eq!(ch.grid_stat[1][0], 1, "eight valid STEC rows usable");
        assert_eq!(ch.grid_stat[1][1], 0, "seven valid STEC rows unusable");
        assert_eq!(ch.grid_stat[1][2], 0);
        assert_eq!(ch.grid_stat[2][0], 0, "other networks remain empty");
        assert!(!ch.bank.fastfix[1], "reached trop epoch ends fastfix");

        let mut ch = ChannelState::default();
        seed_network1(&mut ch, 1000.0, 1010.0);
        check_grid_status_time(&mut ch, 1000.0);
        assert_eq!(ch.grid_stat[1][0], 1, "fastfix accepts future trop");
        assert!(ch.bank.fastfix[1], "future trop does not end fastfix");
    }

    #[test]
    fn grid_status_time_zeroes_missing_or_invalid_network_rows() {
        let mut ch = ChannelState::default();
        ch.grid_stat[1][0] = 1;
        check_grid_status_time(&mut ch, 1000.0);
        assert_eq!(ch.grid_stat[1][0], 0, "missing orbit/trop clears row");

        seed_network1(&mut ch, 1000.0, 1000.0);
        ch.bank.trop[0].total[0][0] = CSSR_INVALID_VALUE;
        check_grid_status_time(&mut ch, 1000.0);
        assert_eq!(ch.grid_stat[1][0], 0, "invalid total trop clear gridpoint");
        assert_eq!(ch.grid_stat[1][1], 0, "seven valid STEC rows unusable");
    }
}
