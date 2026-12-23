//! decode dispatch — fidelity port of decode_qzs_msg message framing:
//! ctype 4073 + subtype extraction then per-subtype decode. integrates the
//! byte-stream assembly with the subtype decoders into a channel-level machine.

use crate::atmos::SsrNet;
use crate::bank::BankCtrl;
use crate::bytestream::{getbitu, input_cssr, L6Buf};
use crate::decode::{decode_cssr_mask, CssrMask};
use crate::ssr::{decode_cssr_cc, decode_cssr_oc, DecSsr, MAXSAT};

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

/// process all complete messages available in the channel bit buffer.
/// returns count of messages decoded this call.
pub fn decode_available(ch: &mut ChannelState, week: i32) -> usize {
    let mut count = 0;
    loop {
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
            break;
        }
        let i0 = ch.l6.nbit as usize;
        if i0 + 16 > ch.l6.havebit as usize {
            break;
        }
        let ctype = getbitu(&ch.l6.buff, i0, 12) as i32;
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
            break;
        }
        let subtype = getbitu(&ch.l6.buff, i0 + 12, 4) as i32;
        if subtype != 1 && !ch.l6.decode_start {
            break;
        }
        let start = i0 + 16;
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
                ) {
                    ch.iod = ch.mask.iod;
                    ch.nmsg[1] += 1;
                    count += 1;
                } else {
                    break;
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
                    break;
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
                    break;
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
                    break;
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
                    break;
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
                    break;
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
                    break;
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
                    break;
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
                if decode_cssr_combo(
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
                    ch.nmsg[11] += 1;
                    count += 1;
                } else {
                    break;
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
                    break;
                }
            }
            _ => break,
        }
        // bit-width guard: a message straddling the end of the assembled bits
        // must not be consumed — reads past havebit are zero-padded garbage and
        // corrupt the bit position (and can overrun the bit buffer). roll the
        // read position back; the message retries once more frames assemble.
        // upstream solves this with per-type check_bit_width_* pre-checks —
        // porting those exactly is queued (ledger); this guard is the safety net
        if ch.l6.nbit as usize > ch.l6.havebit as usize {
            ch.l6.nbit = before;
            break;
        }
        ch.last_subtype = subtype;
        if ch.l6.nbit == before {
            break; // no progress — avoid spinning
        }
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

/// feed one byte — returns messages decoded when a frame completes
pub fn feed_byte(ch: &mut ChannelState, data: u8, week: i32) -> usize {
    ch.l6.week_base = week;
    let had_frame = input_cssr(&mut ch.l6, &mut ch.delivery, data);
    if had_frame {
        let mut hdr = crate::l6::L6Header::default();
        if crate::l6::l6_parse_header(&ch.l6.fbuff, &mut hdr) {
            ch.facility = crate::l6::clas_get_correct_fac(hdr.msgid);
        }
        decode_available(ch, week)
    } else {
        0
    }
}
