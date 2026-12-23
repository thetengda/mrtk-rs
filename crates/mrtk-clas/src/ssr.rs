//! per-satellite correction state + ST2/ST3 decoders — fidelity port of
//! decode_cssr_oc/decode_cssr_cc (mrtk_clas.c) and clas_dec_ssr_t.

use crate::bytestream::{getbitu, L6Buf};
use crate::decode::{check_week_ref, decode_cssr_head, CSSR_REF_ORBIT, CSSR_TYPE_OC};

pub const CSSR_INVALID_VALUE: f64 = -10000.0; // fidelity: mrtk_clas.h:144
pub const MAXCODE: usize = 70;
pub const MAXSAT: usize = 300;

/// fidelity: clas_dec_ssr_t — per-satellite correction state
#[derive(Clone)]
pub struct DecSsr {
    pub t0: [[i64; 2]; 6], // epoch time per corr type as (time,sec) pairs — simplified to gpst seconds
    pub udi: [f64; 6],
    pub iod: [i32; 6],
    pub iode: i32,
    pub ura: i32,
    pub deph: [f64; 3],
    pub ddeph: [f64; 3],
    pub dclk: [f64; 3],
    pub cbias: [f64; MAXCODE],
    pub pbias: [f64; MAXCODE],
    pub discnt: [i32; MAXCODE],
    pub smode: [i32; MAXCODE],
    pub nsig: i32,
    pub update: bool,
    pub update_oc: bool,
    pub update_cc: bool,
    pub update_cb: bool,
    pub update_pb: bool,
    pub update_ura: bool,
}

impl Default for DecSsr {
    fn default() -> Self {
        DecSsr {
            t0: [[0; 2]; 6],
            udi: [0.0; 6],
            iod: [0; 6],
            iode: 0,
            ura: 0,
            deph: [0.0; 3],
            ddeph: [0.0; 3],
            dclk: [0.0; 3],
            cbias: [0.0; MAXCODE],
            pbias: [0.0; MAXCODE],
            discnt: [0; MAXCODE],
            smode: [0; MAXCODE],
            nsig: 0,
            update: false,
            update_oc: false,
            update_cc: false,
            update_cb: false,
            update_pb: false,
            update_ura: false,
        }
    }
}

/// fidelity: getbits — signed MSB-first bitfield extraction
pub fn getbits(buff: &[u8], pos: usize, len: usize) -> i32 {
    let v = getbitu(buff, pos, len);
    if len == 0 || len >= 32 {
        return v as i32;
    }
    // sign extension
    if (v >> (len - 1)) & 1 != 0 {
        (v as i32) | !((1i32 << len) - 1)
    } else {
        v as i32
    }
}

/// fidelity: decode_sval — scaled signed value with invalid sentinel
pub fn decode_sval(buff: &[u8], pos: usize, n: usize, lsb: f64) -> f64 {
    let slim = -((1i32 << (n - 1)) - 1) - 1;
    let v = getbits(buff, pos, n);
    if v == slim {
        CSSR_INVALID_VALUE
    } else {
        v as f64 * lsb
    }
}

/// fidelity: decode_cssr_oc — ST2 orbit correction.
/// masks: satellite list in mask order with per-system iode width (GAL 10 bits else 8)
pub fn decode_cssr_oc(
    l6: &mut L6Buf,
    dec: &mut [DecSsr],
    sats: &[(i32, bool)], // (satno, is_gal) in mask order
    iod_mask: i32,
    facility_match: bool,
    time_gps_s: f64,
    i0: usize,
) -> Option<usize> {
    let h = decode_cssr_head(l6, CSSR_TYPE_OC, i0);
    let mut i = h.next;
    check_week_ref(l6, h.tow, CSSR_REF_ORBIT);
    // fidelity: gpst2time(week_ref[idx], tow) — subtype week rollover correction
    let time_gps_s = time_gps_s + h.tow as f64 + l6.week_ref[CSSR_REF_ORBIT] as f64 * 604800.0;
    if !facility_match || iod_mask != h.iod {
        return None;
    }
    // reset orbit slots for all satellites (fidelity: full MAXSAT sweep)
    for ssr in dec.iter_mut() {
        ssr.t0[0] = [0; 2];
        ssr.udi[0] = 0.0;
        ssr.iod[0] = 0;
        ssr.update_oc = false;
        ssr.update = false;
        ssr.iode = 0;
        ssr.deph = [0.0; 3];
    }
    for &(sat, is_gal) in sats.iter() {
        let ssr = &mut dec[(sat - 1) as usize];
        let iode = if is_gal {
            let v = getbitu(&l6.buff, i, 10) as i32;
            i += 10;
            v
        } else {
            let v = getbitu(&l6.buff, i, 8) as i32;
            i += 8;
            v
        };
        ssr.deph[0] = decode_sval(&l6.buff, i, 15, 0.0016);
        i += 15;
        ssr.deph[1] = decode_sval(&l6.buff, i, 13, 0.0064);
        i += 13;
        ssr.deph[2] = decode_sval(&l6.buff, i, 13, 0.0064);
        i += 13;
        ssr.iode = iode;
        ssr.t0[0][0] = time_gps_s as i64;
        ssr.udi[0] = h.udint;
        ssr.iod[0] = iod_mask;
        // fidelity: any-invalid invalidates all three components
        if ssr.deph[0] == CSSR_INVALID_VALUE
            || ssr.deph[1] == CSSR_INVALID_VALUE
            || ssr.deph[2] == CSSR_INVALID_VALUE
        {
            ssr.deph = [CSSR_INVALID_VALUE; 3];
        }
        ssr.ddeph = [0.0; 3];
        ssr.update_oc = true;
        ssr.update = true;
    }
    l6.nbit = i as i32;
    Some(i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytestream::setbitu;

    #[test]
    fn getbits_signed() {
        let mut b = [0u8; 8];
        setbitu(&mut b, 0, 4, 0b1111); // -1 in 4-bit signed
        assert_eq!(getbits(&b, 0, 4), -1);
        setbitu(&mut b, 0, 4, 0b0111); // +7
        assert_eq!(getbits(&b, 0, 4), 7);
        setbitu(&mut b, 0, 4, 0b1000); // -8
        assert_eq!(getbits(&b, 0, 4), -8);
    }

    #[test]
    fn sval_invalid_sentinel() {
        let mut b = [0u8; 8];
        // 15-bit signed: slim = -(2^14-1)-1 = -16384 — the invalid sentinel
        setbitu(&mut b, 0, 15, (0x8000u64 | 0x4000u64) as u64 & 0x7FFF); // bits for -16384
                                                                         // -16384 in 15-bit two's complement = 0x4000 pattern: bit14 set, rest 0
        let mut b2 = [0u8; 8];
        setbitu(&mut b2, 0, 15, 0x4000);
        assert_eq!(decode_sval(&b2, 0, 15, 0.0016), CSSR_INVALID_VALUE);
        // +1
        let mut b3 = [0u8; 8];
        setbitu(&mut b3, 0, 15, 1);
        assert!((decode_sval(&b3, 0, 15, 0.0016) - 0.0016).abs() < 1e-12);
        let _ = b;
    }
}

// fidelity: decode_cssr_cc — ST3 clock correction. same dispatch shape as ST2:
// full-sweep reset then per-mask-satellite extraction, 15-bit 0.0016m scaled.
pub fn decode_cssr_cc(
    l6: &mut L6Buf,
    dec: &mut [DecSsr],
    sats: &[i32],
    iod_mask: i32,
    facility_match: bool,
    time_gps_s: f64,
    i0: usize,
) -> Option<usize> {
    let h = decode_cssr_head(l6, 3, i0);
    let mut i = h.next;
    check_week_ref(l6, h.tow, 2); // CSSR_REF_CLOCK
                                  // fidelity: gpst2time(week_ref[idx], tow) — subtype week rollover correction
    l6.time = crate::decode::l6_epoch(l6, h.tow, 2);
    let time_gps_s = time_gps_s + h.tow as f64 + l6.week_ref[2] as f64 * 604800.0;
    if !facility_match || iod_mask != h.iod {
        return None;
    }
    for ssr in dec.iter_mut() {
        ssr.t0[1] = [0; 2];
        ssr.udi[1] = 0.0;
        ssr.iod[1] = 0;
        ssr.update_cc = false;
        ssr.update = false;
        ssr.dclk[0] = 0.0;
    }
    for &sat in sats.iter() {
        let ssr = &mut dec[(sat - 1) as usize];
        ssr.t0[1][0] = time_gps_s as i64;
        ssr.udi[1] = h.udint;
        ssr.iod[1] = iod_mask;
        ssr.dclk[0] = decode_sval(&l6.buff, i, 15, 0.0016);
        i += 15;
        ssr.dclk[1] = 0.0;
        ssr.dclk[2] = 0.0;
        ssr.update_cc = true;
        ssr.update = true;
    }
    l6.nbit = i as i32;
    Some(i)
}

/// grouped decode context to satisfy the arity lint
pub struct BiasCtx<'a> {
    pub sats: &'a [i32],
    pub nsig: &'a [usize],
    pub sig: &'a [Vec<i32>],
    pub iod_mask: i32,
    pub facility_match: bool,
    pub time_gps_s: f64,
}

// fidelity: decode_cssr_cb — ST4 code bias. per-signal 11-bit 0.02m values indexed
// by the cellmask signal expansion (sig list per satellite).
pub fn decode_cssr_cb(l6: &mut L6Buf, dec: &mut [DecSsr], c: &BiasCtx, i0: usize) -> Option<usize> {
    let (sats, nsig, sig, iod_mask, facility_match, time_gps_s) = (
        c.sats,
        c.nsig,
        c.sig,
        c.iod_mask,
        c.facility_match,
        c.time_gps_s,
    );
    let h = decode_cssr_head(l6, 4, i0);
    let mut i = h.next;
    check_week_ref(l6, h.tow, 3); // CSSR_REF_CBIAS
                                  // fidelity: gpst2time(week_ref[idx], tow) — subtype week rollover correction
    let time_gps_s = time_gps_s + h.tow as f64 + l6.week_ref[3] as f64 * 604800.0;
    if !facility_match || iod_mask != h.iod {
        return None;
    }
    for ssr in dec.iter_mut() {
        ssr.t0[4] = [0; 2];
        ssr.udi[4] = 0.0;
        ssr.iod[4] = 0;
        ssr.update_cb = false;
        ssr.update = false;
        ssr.nsig = 0;
        ssr.cbias = [0.0; MAXCODE];
        ssr.smode = [0; MAXCODE];
    }
    for (k, &sat) in sats.iter().enumerate() {
        let ssr = &mut dec[(sat - 1) as usize];
        ssr.t0[4][0] = time_gps_s as i64;
        ssr.udi[4] = h.udint;
        ssr.iod[4] = iod_mask;
        ssr.update_cb = true;
        ssr.update = true;
        for j in 0..nsig[k] {
            let s = sig[k][j] as usize;
            ssr.cbias[s - 1] = decode_sval(&l6.buff, i, 11, 0.02);
            i += 11;
            ssr.smode[j] = s as i32;
        }
        if std::env::var("DECDBG").is_ok() && sat == 8 {
            eprintln!(
                "decpb sat8 pb0={:.3} pb17={:.3} pb19={:.3} pb25={:.3} cb0={:.3} cb17={:.3} cb19={:.3}",
                ssr.pbias[0], ssr.pbias[17], ssr.pbias[19], ssr.pbias[25],
                ssr.cbias[0], ssr.cbias[17], ssr.cbias[19]
            );
        }
        ssr.nsig = nsig[k] as i32;
    }
    l6.nbit = i as i32;
    Some(i)
}

// fidelity: decode_cssr_pb — ST5 phase bias. 15-bit 0.001m + 2-bit discontinuity.
pub fn decode_cssr_pb(l6: &mut L6Buf, dec: &mut [DecSsr], c: &BiasCtx, i0: usize) -> Option<usize> {
    let (sats, nsig, sig, iod_mask, facility_match, time_gps_s) = (
        c.sats,
        c.nsig,
        c.sig,
        c.iod_mask,
        c.facility_match,
        c.time_gps_s,
    );
    let h = decode_cssr_head(l6, 5, i0);
    let mut i = h.next;
    check_week_ref(l6, h.tow, 4); // CSSR_REF_PBIAS
                                  // fidelity: gpst2time(week_ref[idx], tow) — subtype week rollover correction
    let time_gps_s = time_gps_s + h.tow as f64 + l6.week_ref[4] as f64 * 604800.0;
    if !facility_match || iod_mask != h.iod {
        return None;
    }
    for ssr in dec.iter_mut() {
        ssr.t0[5] = [0; 2];
        ssr.udi[5] = 0.0;
        ssr.iod[5] = 0;
        ssr.update_pb = false;
        ssr.update = false;
        ssr.nsig = 0;
        ssr.pbias = [0.0; MAXCODE];
        ssr.smode = [0; MAXCODE];
    }
    for (k, &sat) in sats.iter().enumerate() {
        let ssr = &mut dec[(sat - 1) as usize];
        ssr.t0[5][0] = time_gps_s as i64;
        ssr.udi[5] = h.udint;
        ssr.iod[5] = iod_mask;
        ssr.update_pb = true;
        ssr.update = true;
        for j in 0..nsig[k] {
            let s = sig[k][j] as usize;
            ssr.pbias[s - 1] = decode_sval(&l6.buff, i, 15, 0.001);
            i += 15;
            ssr.discnt[s - 1] = getbitu(&l6.buff, i, 2) as i32;
            i += 2;
            ssr.smode[j] = s as i32;
        }
        ssr.nsig = nsig[k] as i32;
    }
    l6.nbit = i as i32;
    Some(i)
}

// fidelity: decode_cssr_bias — ST6 combined code+phase bias with optional network
// window. cbflag/pbflag gate which bias families are present; netflag gates the
// 5-bit network id and per-satellite network membership mask.
pub struct BiasOut {
    pub end: usize,
    pub cb_present: bool,
    pub pb_present: bool,
    pub network: i32,
}

pub fn decode_cssr_bias(
    l6: &mut L6Buf,
    dec: &mut [DecSsr],
    c: &BiasCtx,
    i0: usize,
) -> Option<BiasOut> {
    let (sats, nsig, sig, iod_mask, facility_match, time_gps_s) = (
        c.sats,
        c.nsig,
        c.sig,
        c.iod_mask,
        c.facility_match,
        c.time_gps_s,
    );
    let h = decode_cssr_head(l6, 6, i0);
    let mut i = h.next;
    check_week_ref(l6, h.tow, 5); // CSSR_REF_BIAS
                                  // fidelity: gpst2time(week_ref[idx], tow) — subtype week rollover correction
    let time_gps_s = time_gps_s + h.tow as f64 + l6.week_ref[5] as f64 * 604800.0;
    let cbflag = getbitu(&l6.buff, i, 1) != 0;
    i += 1;
    let pbflag = getbitu(&l6.buff, i, 1) != 0;
    i += 1;
    let netflag = getbitu(&l6.buff, i, 1) != 0;
    i += 1;
    let network = if netflag {
        let v = getbitu(&l6.buff, i, 5) as i32;
        i += 5;
        v
    } else {
        0
    };
    // fidelity: upstream reads the per-network membership mask with getbitu64
    // (>32 satellites need the wide read) and SKIPS non-member satellites —
    // their bias data is absent from the bitstream; decoding them anyway
    // overreads and misaligns every subsequent message in the subframe
    let netmask = if netflag {
        let nbits = sats.len();
        let v = if nbits <= 32 {
            getbitu(&l6.buff, i, nbits)
        } else {
            (getbitu(&l6.buff, i, nbits - 32) << 32) | getbitu(&l6.buff, i + nbits - 32, 32)
        };
        i += nbits;
        v
    } else {
        0
    };
    if !facility_match || iod_mask != h.iod {
        return None;
    }
    for ssr in dec.iter_mut() {
        if cbflag {
            ssr.t0[4] = [0; 2];
            ssr.udi[4] = 0.0;
            ssr.iod[4] = 0;
            ssr.update_cb = false;
            ssr.update = false;
            ssr.nsig = 0;
        }
        if pbflag {
            ssr.t0[5] = [0; 2];
            ssr.udi[5] = 0.0;
            ssr.iod[5] = 0;
            ssr.update_pb = false;
            ssr.update = false;
        }
    }
    for (k, &sat) in sats.iter().enumerate() {
        if netflag && (netmask >> (sats.len() - 1 - k)) & 1 == 0 {
            continue;
        }
        let ssr = &mut dec[(sat - 1) as usize];
        if cbflag {
            ssr.t0[4][0] = time_gps_s as i64;
            ssr.udi[4] = h.udint;
            ssr.iod[4] = iod_mask;
            ssr.update_cb = true;
            ssr.update = true;
        }
        if pbflag {
            ssr.t0[5][0] = time_gps_s as i64;
            ssr.udi[5] = h.udint;
            ssr.iod[5] = iod_mask;
            ssr.update_pb = true;
            ssr.update = true;
        }
        if std::env::var("SIGDBG").is_ok() && (sat == 8 || sat == 97) && pbflag {
            eprintln!("sigdbg sat{} sig={:?}", sat, &sig[k][..nsig[k].min(8)]);
        }
        for j in 0..nsig[k] {
            let s = sig[k][j] as usize;
            if cbflag {
                ssr.cbias[s - 1] = decode_sval(&l6.buff, i, 11, 0.02);
                i += 11;
            }
            if pbflag {
                ssr.pbias[s - 1] = decode_sval(&l6.buff, i, 15, 0.001);
                i += 15;
                ssr.discnt[s - 1] = getbitu(&l6.buff, i, 2) as i32;
                i += 2;
                if std::env::var("DECDBG").is_ok() && sat == 85 && s == 26 {
                    eprintln!(
                        "decdbg sat85 slot26 val={:.3} net={} tow={} cbflag={}",
                        ssr.pbias[s - 1],
                        network,
                        h.tow,
                        cbflag
                    );
                }
            }
            ssr.smode[j] = s as i32;
        }
        ssr.nsig = nsig[k] as i32;
    }
    l6.nbit = i as i32;
    Some(BiasOut {
        end: i,
        cb_present: cbflag,
        pb_present: pbflag,
        network,
    })
}

// fidelity: decode_cssr_ura — ST7, 6-bit URA per satellite, no full-sweep reset
pub fn decode_cssr_ura(
    l6: &mut L6Buf,
    dec: &mut [DecSsr],
    sats: &[i32],
    iod_mask: i32,
    facility_match: bool,
    time_gps_s: f64,
    i0: usize,
) -> Option<usize> {
    let h = decode_cssr_head(l6, 7, i0);
    let mut i = h.next;
    check_week_ref(l6, h.tow, 6); // CSSR_REF_URA
                                  // fidelity: gpst2time(week_ref[idx], tow) — subtype week rollover correction
    let time_gps_s = time_gps_s + h.tow as f64 + l6.week_ref[6] as f64 * 604800.0;
    if !facility_match || iod_mask != h.iod {
        return None;
    }
    for &sat in sats.iter() {
        let ssr = &mut dec[(sat - 1) as usize];
        ssr.t0[3][0] = time_gps_s as i64;
        ssr.udi[3] = h.udint;
        ssr.iod[3] = h.iod;
        ssr.ura = getbitu(&l6.buff, i, 6) as i32;
        i += 6;
        ssr.update_ura = true;
        ssr.update = true;
    }
    l6.nbit = i as i32;
    Some(i)
}

// fidelity: decode_cssr_combo — ST11 combined orbit+clock with optional network
// window. flg_orbit/flg_clock gate families; flg_net gates 5-bit netid + per-sat
// membership mask.
pub fn decode_cssr_combo(
    l6: &mut L6Buf,
    dec: &mut [DecSsr],
    sats: &[(i32, bool)],
    iod_mask: i32,
    facility_match: bool,
    time_gps_s: f64,
    i0: usize,
) -> Option<(usize, bool, bool, i32)> {
    let h = decode_cssr_head(l6, 11, i0);
    let mut i = h.next;
    check_week_ref(l6, h.tow, 10); // CSSR_REF_COMBINED
                                   // fidelity: gpst2time(week_ref[idx], tow) — subtype week rollover correction
    let time_gps_s = time_gps_s + h.tow as f64 + l6.week_ref[10] as f64 * 604800.0;
    let flg_orbit = getbitu(&l6.buff, i, 1) != 0;
    i += 1;
    let flg_clock = getbitu(&l6.buff, i, 1) != 0;
    i += 1;
    let flg_net = getbitu(&l6.buff, i, 1) != 0;
    i += 1;
    let netid = if flg_net {
        let v = getbitu(&l6.buff, i, 5) as i32;
        i += 5;
        v
    } else {
        0
    };
    let nsat = sats.len();
    let net_svmask = if flg_net {
        let v = getbitu(&l6.buff, i, nsat);
        i += nsat;
        v
    } else {
        0
    };
    if !facility_match || iod_mask != h.iod {
        return None;
    }
    for ssr in dec.iter_mut() {
        if flg_orbit {
            ssr.t0[0] = [0; 2];
            ssr.udi[0] = 0.0;
            ssr.iod[0] = 0;
            ssr.update_oc = false;
            ssr.update = false;
            ssr.iode = 0;
            ssr.deph = [0.0; 3];
        }
        if flg_clock {
            ssr.t0[1] = [0; 2];
            ssr.udi[1] = 0.0;
            ssr.iod[1] = 0;
            ssr.update_cc = false;
            ssr.update = false;
            ssr.dclk[0] = 0.0;
        }
    }
    for (j, &(sat, is_gal)) in sats.iter().enumerate() {
        if flg_net && (net_svmask >> (nsat - 1 - j)) & 1 == 0 {
            continue;
        }
        let ssr = &mut dec[(sat - 1) as usize];
        if flg_orbit {
            let iode = if is_gal {
                let v = getbitu(&l6.buff, i, 10) as i32;
                i += 10;
                v
            } else {
                let v = getbitu(&l6.buff, i, 8) as i32;
                i += 8;
                v
            };
            ssr.deph[0] = decode_sval(&l6.buff, i, 15, 0.0016);
            i += 15;
            ssr.deph[1] = decode_sval(&l6.buff, i, 13, 0.0064);
            i += 13;
            ssr.deph[2] = decode_sval(&l6.buff, i, 13, 0.0064);
            i += 13;
            ssr.iode = iode;
            ssr.t0[0][0] = time_gps_s as i64;
            ssr.udi[0] = h.udint;
            ssr.iod[0] = iod_mask;
            ssr.ddeph = [0.0; 3];
            ssr.update_oc = true;
            ssr.update = true;
            if ssr.deph[0] == CSSR_INVALID_VALUE
                || ssr.deph[1] == CSSR_INVALID_VALUE
                || ssr.deph[2] == CSSR_INVALID_VALUE
            {
                ssr.deph = [CSSR_INVALID_VALUE; 3];
            }
        }
        if flg_clock {
            ssr.dclk[0] = decode_sval(&l6.buff, i, 15, 0.0016);
            i += 15;
            ssr.dclk[1] = 0.0;
            ssr.dclk[2] = 0.0;
            ssr.t0[1][0] = time_gps_s as i64;
            ssr.udi[1] = h.udint;
            ssr.iod[1] = iod_mask;
            ssr.update_cc = true;
            ssr.update = true;
        }
    }
    l6.nbit = i as i32;
    Some((i, flg_orbit, flg_clock, if flg_net { netid } else { 0 }))
}
