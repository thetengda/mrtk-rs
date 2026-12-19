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

/// process all complete messages available in the channel bit buffer.
/// returns count of messages decoded this call.
pub fn decode_available(ch: &mut ChannelState, week: i32) -> usize {
    let mut count = 0;
    loop {
        if ch.l6.frame == 0 || ch.l6.nbit == -1 {
            break;
        }
        let i0 = ch.l6.nbit as usize;
        if i0 + 16 > ch.l6.havebit as usize {
            break;
        }
        let ctype = getbitu(&ch.l6.buff, i0, 12) as i32;
        if ctype != 4073 {
            ch.l6.nbit = -1;
            ch.l6.frame = 0;
            break;
        }
        let subtype = getbitu(&ch.l6.buff, i0 + 12, 4) as i32;
        if subtype != 1 && !ch.l6.decode_start {
            break;
        }
        let start = i0 + 16;
        let time_gps_s = (week as f64) * 604800.0 + ch.l6.tow_last as f64;
        let facility_match =
            ch.mask.l6facility == ch.facility || ch.mask.l6facility == 0 || ch.facility == 0;
        let before = ch.l6.nbit;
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
                    ch.nmsg[3] += 1;
                    count += 1;
                } else {
                    break;
                }
            }
            _ => break, // remaining subtypes wired as the retrieval layer lands
        }
        if ch.l6.nbit == before {
            break; // no progress — avoid spinning
        }
    }
    count
}

/// feed one byte — returns messages decoded when a frame completes
pub fn feed_byte(ch: &mut ChannelState, data: u8, week: i32) -> usize {
    let had_frame = input_cssr(&mut ch.l6, &mut ch.delivery, data);
    if had_frame {
        decode_available(ch, week)
    } else {
        0
    }
}
