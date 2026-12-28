//! atmospheric correction decoders — fidelity port of decode_cssr_stec (ST8),
//! decode_cssr_grid (ST9), decode_cssr_si (ST10-12) from mrtk_clas.c.

use crate::bytestream::{getbitu, L6Buf};
use crate::decode::{check_week_ref, decode_cssr_head, l6_epoch};
use crate::ssr::{decode_sval, getbits, CSSR_INVALID_VALUE};

pub const CSSR_MAX_LOCAL_SV: usize = 32;
pub const CSSR_MAX_GP: usize = 128;
pub const CLAS_MAX_GP: usize = 80;
pub const CSSR_MAX_NET: usize = 32;
pub const P2_S9_MAX: i32 = 255;
pub const P2_S8_MAX: i32 = 127;
pub const CSSR_TROP_HS_REF: f32 = 2.3;
pub const CSSR_TROP_INVALID_AS_F64: f64 = -10000.0;
const R2D: f64 = 180.0 / std::f64::consts::PI;
const D2R: f64 = std::f64::consts::PI / 180.0;

/// fidelity: ssrn_t — per-network correction data
#[derive(Clone)]
pub struct SsrNet {
    pub t0: [f64; 2],
    pub udi: [f64; 2],
    pub iod: [i32; 2],
    pub ngp: usize,
    pub quality_f: [f32; CSSR_MAX_LOCAL_SV],
    pub trop_wet: [f32; CSSR_MAX_GP],
    pub trop_total: [f32; CSSR_MAX_GP],
    pub nsat_f: usize,
    pub sat_f: [i32; CSSR_MAX_LOCAL_SV],
    pub quality: f32,
    pub a: [[f64; 4]; CSSR_MAX_LOCAL_SV],
    pub nsat: [usize; CSSR_MAX_GP],
    pub sat: [[i32; CSSR_MAX_LOCAL_SV]; CSSR_MAX_GP],
    pub stec: [[f32; CSSR_MAX_LOCAL_SV]; CSSR_MAX_GP],
    pub stec0: [[f32; CSSR_MAX_LOCAL_SV]; CSSR_MAX_GP],
    pub grid: [[f64; 3]; CSSR_MAX_GP],
    pub update: [bool; 3],
}

impl Default for SsrNet {
    fn default() -> Self {
        SsrNet {
            t0: [0.0; 2],
            udi: [0.0; 2],
            iod: [0; 2],
            ngp: 0,
            quality_f: [0.0; CSSR_MAX_LOCAL_SV],
            trop_wet: [0.0; CSSR_MAX_GP],
            trop_total: [0.0; CSSR_MAX_GP],
            nsat_f: 0,
            sat_f: [0; CSSR_MAX_LOCAL_SV],
            quality: 0.0,
            a: [[0.0; 4]; CSSR_MAX_LOCAL_SV],
            nsat: [0; CSSR_MAX_GP],
            sat: [[0; CSSR_MAX_LOCAL_SV]; CSSR_MAX_GP],
            stec: [[0.0; CSSR_MAX_LOCAL_SV]; CSSR_MAX_GP],
            stec0: [[0.0; CSSR_MAX_LOCAL_SV]; CSSR_MAX_GP],
            grid: [[0.0; 3]; CSSR_MAX_GP],
            update: [false; 3],
        }
    }
}

/// fidelity: decode_cssr_quality_stec — (0,0) and (7,7) are the invalid sentinels
pub fn quality_stec(a: i32, b: i32) -> f32 {
    if (a == 0 && b == 0) || (a == 7 && b == 7) {
        return 9999.0 * 1000.0;
    }
    ((1.0 + b as f64 * 0.25) * 3.0f64.powi(a) - 1.0) as f32
}

pub fn quality_trop(a: i32, b: i32) -> f32 {
    if (a == 0 && b == 0) || (a == 7 && b == 7) {
        return 9999.0;
    }
    ((1.0 + b as f64 * 0.25) * 3.0f64.powi(a) - 1.0) as f32
}

/// fidelity: netmask2nsat
pub fn netmask2nsat(mask: u64) -> usize {
    mask.count_ones() as usize
}

/// fidelity: getbitu64 — same MSB-first order extended past 32 bits
pub fn getbitu64(buff: &[u8], pos: usize, len: usize) -> u64 {
    getbitu(buff, pos, len)
}

/// grouped decode context (arity lint)
pub struct NetCtx<'a> {
    pub sats: &'a [i32],
    pub iod_mask: i32,
    pub facility_match: bool,
    pub time_gps_s: f64,
}

/// fidelity: decode_cssr_stec — ST8 polynomial coefficients per network satellite.
/// stec_type gates the coefficient count: 0 → a0 only; 1 → +a1,a2; 2 → +a3.
pub fn decode_cssr_stec(
    l6: &mut L6Buf,
    net: &mut SsrNet,
    net_svmask_out: &mut u64,
    c: &NetCtx,
    i0: usize,
) -> Option<(usize, i32)> {
    let (sats, iod_mask, facility_match, time_gps_s) =
        (c.sats, c.iod_mask, c.facility_match, c.time_gps_s);
    let h = decode_cssr_head(l6, 8, i0);
    let mut i = h.next;
    check_week_ref(l6, h.tow, 7); // CSSR_REF_STEC
    l6.time = l6_epoch(l6, h.tow, 7);
    // fidelity: gpst2time(week_ref[idx], tow) — subtype week rollover correction
    let time_gps_s = time_gps_s + h.tow as f64 + l6.week_ref[7] as f64 * 604800.0;
    let stec_type = getbitu(&l6.buff, i, 2) as i32;
    i += 2;
    let inet = getbitu(&l6.buff, i, 5) as usize;
    i += 5;
    if !facility_match || iod_mask != h.iod || inet >= CSSR_MAX_NET {
        if std::env::var("ST8GATE_DEBUG").is_ok() {
            eprintln!(
                "st8 gate-fail: fac={} iod_mask={} h.iod={} inet={}",
                facility_match, iod_mask, h.iod, inet
            );
        }
        return None;
    }
    if std::env::var("ST8GATE_DEBUG").is_ok() {
        eprintln!("st8 gate-pass: iod={} inet={} tow={}", h.iod, inet, h.tow);
    }
    let nsat = sats.len();
    let net_svmask = getbitu64(&l6.buff, i, nsat);
    i += nsat;
    if netmask2nsat(net_svmask) > CSSR_MAX_LOCAL_SV {
        return None;
    }
    *net_svmask_out = net_svmask;
    net.t0[1] = time_gps_s;
    net.udi[1] = h.udint;
    net.iod[1] = h.iod;
    let mut s = 0usize;
    for (j, &satj) in sats.iter().enumerate() {
        if (net_svmask >> (nsat - 1 - j)) & 1 != 0 {
            net.sat_f[s] = satj;
            let a = getbitu(&l6.buff, i, 3) as i32;
            i += 3;
            let b = getbitu(&l6.buff, i, 3) as i32;
            i += 3;
            net.quality_f[s] = quality_stec(a, b);
            net.a[s] = [0.0; 4];
            net.a[s][0] = decode_sval(&l6.buff, i, 14, 0.05);
            i += 14;
            if stec_type > 0 {
                net.a[s][1] = decode_sval(&l6.buff, i, 12, 0.02);
                i += 12;
                net.a[s][2] = decode_sval(&l6.buff, i, 12, 0.02);
                i += 12;
            }
            if stec_type > 1 {
                net.a[s][3] = decode_sval(&l6.buff, i, 10, 0.02);
                i += 10;
            }
            s += 1;
        }
    }
    net.nsat_f = s;
    net.update[1] = true;
    if std::env::var("ST8_DEBUG").is_ok() {
        let nonzero = net.a.iter().filter(|a| a[0] != 0.0).count();
        eprintln!(
            "st8 decode: inet={inet} nsat_f={s} nonzero_a0={nonzero} sats={:?} first={:.3}",
            &net.sat_f[..s],
            net.a.first().map(|a| a[0]).unwrap_or(0.0)
        );
    }
    l6.nbit = i as i32;
    Some((i, inet as i32))
}

/// fidelity: decode_cssr_grid — ST9 troposphere + STEC residuals per grid point.
/// trop_type 0 = none, 1 = hydrostatic+wet; sz 7 or 16 bits per sz_idx.
pub fn decode_cssr_grid(
    l6: &mut L6Buf,
    net: &mut SsrNet,
    net_svmask_out: &mut u64,
    c: &NetCtx,
    grid_pos_all: &[Vec<[f64; 3]>], // per-network grid positions {lat,lon,hgt} deg/deg/m
    i0: usize,
    coeff_src: Option<&[SsrNet]>,
) -> Option<(usize, i32)> {
    let (sats, iod_mask, facility_match, time_gps_s) =
        (c.sats, c.iod_mask, c.facility_match, c.time_gps_s);
    let h = decode_cssr_head(l6, 9, i0);
    let mut i = h.next;
    check_week_ref(l6, h.tow, 8); // CSSR_REF_GRID
    l6.time = l6_epoch(l6, h.tow, 8);
    // fidelity: gpst2time(week_ref[idx], tow) — subtype week rollover correction
    let time_gps_s = time_gps_s + h.tow as f64 + l6.week_ref[8] as f64 * 604800.0;
    let trop_type = getbitu(&l6.buff, i, 2) as i32;
    i += 2;
    let sz_idx = getbitu(&l6.buff, i, 1) as usize;
    i += 1;
    let inet = getbitu(&l6.buff, i, 5) as usize;
    i += 5;
    if inet >= CSSR_MAX_NET {
        return None;
    }
    let nsat = sats.len();
    let net_svmask = getbitu64(&l6.buff, i, nsat);
    i += nsat;
    if netmask2nsat(net_svmask) > CSSR_MAX_LOCAL_SV {
        return None;
    }
    *net_svmask_out = net_svmask;
    let a = getbitu(&l6.buff, i, 3) as i32;
    i += 3;
    let b = getbitu(&l6.buff, i, 3) as i32;
    i += 3;
    net.ngp = getbitu(&l6.buff, i, 6) as usize;
    i += 6;
    net.t0[0] = time_gps_s;
    net.quality = quality_trop(a, b);
    if !facility_match || iod_mask != h.iod {
        return None;
    }
    for j in 0..CSSR_MAX_GP {
        net.grid[j] = [0.0; 3];
        net.nsat[j] = 0;
    }
    let grid_pos: &[[f64; 3]] = grid_pos_all.get(inet).map(|v| v.as_slice()).unwrap_or(&[]);
    for j in 0..net.ngp.min(CLAS_MAX_GP).min(grid_pos.len()) {
        net.grid[j][0] = grid_pos[j][0] * D2R;
        net.grid[j][1] = grid_pos[j][1] * D2R;
        net.grid[j][2] = grid_pos[j][2];
    }
    let sz = if sz_idx != 0 { 16 } else { 7 };
    let ngp = net.ngp.min(CLAS_MAX_GP);
    for j in 0..ngp {
        let mut valid = true;
        if trop_type == 1 {
            let hs = getbits(&l6.buff, i, 9);
            i += 9;
            let wet = getbits(&l6.buff, i, 8);
            i += 8;
            if hs == (-P2_S9_MAX - 1) || wet == (-P2_S8_MAX - 1) {
                valid = false;
            }
            if valid {
                // fidelity: upstream computes these expressions in double and
                // only then narrows on assignment to the float correction array.
                // f32 arithmetic lands one ulp above the oracle for nominal
                // values such as 0.248/0.240. CSSR_TROP_HS_REF is a double 2.3
                // literal upstream, not the f32-rounded constant.
                net.trop_wet[j] = (wet as f64 * 0.004 + 0.252) as f32;
                net.trop_total[j] = ((hs + wet) as f64 * 0.004 + 0.252 + 2.3) as f32;
            } else {
                net.trop_wet[j] = CSSR_INVALID_VALUE as f32;
                net.trop_total[j] = CSSR_INVALID_VALUE as f32;
            }
        }
        let dlat = (net.grid[j][0] - net.grid[0][0]) * R2D;
        let dlon = (net.grid[j][1] - net.grid[0][1]) * R2D;
        let mut s = 0usize;
        let mut ii = 0usize;
        for (k, &satk) in sats.iter().enumerate() {
            if (net_svmask >> (nsat - 1 - k)) & 1 != 0 {
                let dstec = decode_sval(&l6.buff, i, sz, 0.04);
                i += sz;
                // fidelity: coefficients live in the persistent network state
                // written by ST8 — a scratch decode slot is empty otherwise
                let acoef = coeff_src
                    .and_then(|src| src.get(inet))
                    .and_then(|pn| pn.a.get(ii).copied())
                    .unwrap_or(net.a[ii]);
                let stec0 = acoef[0] + acoef[1] * dlat + acoef[2] * dlon + acoef[3] * dlat * dlon;
                if std::env::var("ST8_DEBUG").is_ok() && s == 0 && j == 0 {
                    eprintln!(
                        "st9 inet={inet} ii=0 a0={:.3} stec0={:.3}",
                        net.a[ii][0], stec0
                    );
                }
                if dstec == CSSR_INVALID_VALUE {
                    net.stec[j][s] = CSSR_INVALID_VALUE as f32;
                } else {
                    net.stec[j][s] = (dstec + stec0) as f32;
                }
                net.stec0[j][s] = stec0 as f32;
                net.sat[j][s] = satk;
                ii += 1;
                s += 1;
            }
        }
        net.nsat[j] = s;
    }
    net.update[0] = true;
    l6.nbit = i as i32;
    Some((i, inet as i32))
}

/// fidelity: decode_cssr_si — ST10-12 service information, 40-bit blocks
pub fn decode_cssr_si(l6: &mut L6Buf, i0: usize) -> (usize, bool, i32, i32, [u64; 4]) {
    let mut i = i0;
    let sync = getbitu(&l6.buff, i, 1) != 0;
    i += 1;
    let cnt = getbitu(&l6.buff, i, 3) as i32;
    i += 3;
    let sz = getbitu(&l6.buff, i, 2) as i32;
    i += 2;
    let mut data = [0u64; 4];
    for d in data.iter_mut().take((sz + 1) as usize) {
        *d = getbitu(&l6.buff, i, 8) << 32;
        i += 8;
        *d |= getbitu(&l6.buff, i, 32);
        i += 32;
    }
    l6.nbit = i as i32;
    (i, sync, cnt, sz, data)
}

/// fidelity: decode_cssr_atmos — ST12 combined atmospheric correction.
/// trop polynomial + wet residual per grid; stec polynomial per network satellite
/// with per-grid residual. avail bitmasks gate each section.
pub fn decode_cssr_atmos(
    l6: &mut L6Buf,
    net: &mut SsrNet,
    net_svmask_out: &mut u64,
    c: &crate::atmos::NetCtx,
    grid_pos_all: &[Vec<[f64; 3]>],
    i0: usize,
) -> Option<(usize, i32)> {
    let (sats, iod_mask, facility_match, time_gps_s) =
        (c.sats, c.iod_mask, c.facility_match, c.time_gps_s);
    let h = decode_cssr_head(l6, 12, i0);
    let mut i = h.next;
    check_week_ref(l6, h.tow, 10); // CSSR_REF_ATMOSPHERIC
    l6.time = l6_epoch(l6, h.tow, 10);
    // fidelity: gpst2time(week_ref[idx], tow) — subtype week rollover correction
    let time_gps_s = time_gps_s + h.tow as f64 + l6.week_ref[10] as f64 * 604800.0;
    let nsat = sats.len();
    let trop_avail = getbitu(&l6.buff, i, 2) as i32;
    i += 2;
    let stec_avail = getbitu(&l6.buff, i, 2) as i32;
    i += 2;
    let inet = getbitu(&l6.buff, i, 5) as usize;
    i += 5;
    if !facility_match || iod_mask != h.iod || inet >= CSSR_MAX_NET {
        return None;
    }
    net.ngp = getbitu(&l6.buff, i, 6) as usize;
    i += 6;
    net.t0[0] = time_gps_s;
    // fidelity: upstream resets all grid slots before populating — stale
    // entries otherwise survive when ngp shrinks and nsat accumulates without bound
    for j in 0..CSSR_MAX_GP {
        net.trop_total[j] = CSSR_INVALID_VALUE as f32;
        net.trop_wet[j] = CSSR_INVALID_VALUE as f32;
        net.grid[j] = [0.0; 3];
        net.nsat[j] = 0;
    }
    let mut ct = [0.0f64; 6];
    let mut trop_type = -1i32;
    let mut stec_type = -1i32;
    // fidelity: quality bits precede the trop polynomial whenever trop is
    // available at all — missing this read bit-misaligned everything downstream
    if trop_avail != 0 {
        let qa = getbitu(&l6.buff, i, 3) as i32;
        i += 3;
        let qb = getbitu(&l6.buff, i, 3) as i32;
        i += 3;
        net.quality = quality_trop(qa, qb);
    }
    if trop_avail & 0x01 == 0x01 {
        trop_type = getbitu(&l6.buff, i, 2) as i32;
        i += 2;
        ct = [0.0; 6];
        ct[0] = decode_sval(&l6.buff, i, 9, 0.004);
        i += 9;
        if trop_type > 0 {
            ct[1] = decode_sval(&l6.buff, i, 7, 0.002);
            i += 7;
            ct[2] = decode_sval(&l6.buff, i, 7, 0.002);
            i += 7;
        }
        if trop_type > 1 {
            ct[3] = decode_sval(&l6.buff, i, 7, 0.001);
            i += 7;
        }
    }
    let grid_pos: &[[f64; 3]] = grid_pos_all.get(inet).map(|v| v.as_slice()).unwrap_or(&[]);
    let ngp = net.ngp.min(CLAS_MAX_GP).min(grid_pos.len());
    for j in 0..ngp {
        net.grid[j][0] = grid_pos[j][0] * D2R;
        net.grid[j][1] = grid_pos[j][1] * D2R;
        net.grid[j][2] = grid_pos[j][2];
        let dlat = (net.grid[j][0] - net.grid[0][0]) * R2D;
        let dlon = (net.grid[j][1] - net.grid[0][1]) * R2D;
        let mut total = 2.3 + ct[0];
        if trop_type > 0 {
            total += ct[1] * dlat + ct[2] * dlon;
        }
        if trop_type > 1 {
            total += ct[3] * dlat * dlon;
        }
        net.trop_total[j] = total as f32;
    }
    if trop_avail & 0x02 == 0x02 {
        let sz_idx_t = getbitu(&l6.buff, i, 1) as usize;
        i += 1;
        let trop_ofst = getbitu(&l6.buff, i, 4) as f64 * 0.02;
        i += 4;
        let sz = if sz_idx_t == 0 { 6 } else { 8 };
        for j in 0..ngp {
            let trop_residual = decode_sval(&l6.buff, i, sz, 0.004);
            i += sz;
            if trop_residual != CSSR_INVALID_VALUE {
                net.trop_wet[j] = (trop_residual + trop_ofst) as f32;
                net.trop_total[j] += net.trop_wet[j];
            } else {
                net.trop_total[j] = CSSR_INVALID_VALUE as f32;
            }
        }
    }
    if stec_avail != 0 {
        let net_svmask = getbitu64(&l6.buff, i, nsat);
        i += nsat;
        if netmask2nsat(net_svmask) > CSSR_MAX_LOCAL_SV {
            return None;
        }
        *net_svmask_out = net_svmask;
        let mut s = 0usize;
        for (j, &satj) in sats.iter().enumerate() {
            if (net_svmask >> (nsat - 1 - j)) & 1 == 0 {
                continue;
            }
            let a = getbitu(&l6.buff, i, 3) as i32;
            i += 3;
            let b = getbitu(&l6.buff, i, 3) as i32;
            i += 3;
            net.quality_f[s] = quality_stec(a, b);
            let mut ci = [0.0; 6];
            if stec_avail & 0x01 == 0x01 {
                stec_type = getbitu(&l6.buff, i, 2) as i32;
                i += 2;
                ci[0] = decode_sval(&l6.buff, i, 14, 0.05);
                i += 14;
                if stec_type > 0 {
                    ci[1] = decode_sval(&l6.buff, i, 12, 0.02);
                    i += 12;
                    ci[2] = decode_sval(&l6.buff, i, 12, 0.02);
                    i += 12;
                }
                if stec_type > 1 {
                    ci[3] = decode_sval(&l6.buff, i, 10, 0.02);
                    i += 10;
                }
                if stec_type > 2 {
                    ci[4] = decode_sval(&l6.buff, i, 8, 0.005);
                    i += 8;
                    ci[5] = decode_sval(&l6.buff, i, 8, 0.005);
                    i += 8;
                }
            }
            let sz_idx = if stec_avail & 0x02 == 0x02 {
                let v = getbitu(&l6.buff, i, 2) as usize;
                i += 2;
                v
            } else {
                0
            };
            for k in 0..ngp {
                let dlat = (net.grid[k][0] - net.grid[0][0]) * R2D;
                let dlon = (net.grid[k][1] - net.grid[0][1]) * R2D;
                let mut dstec = 0.0;
                if stec_avail & 0x02 == 0x02 {
                    dstec = decode_sval(&l6.buff, i, DSTEC_SZ_T[sz_idx], DSTEC_LSB_T[sz_idx]);
                    i += DSTEC_SZ_T[sz_idx];
                }
                let mut stec0 = ci[0];
                if stec_type > 0 {
                    stec0 += ci[1] * dlat + ci[2] * dlon;
                }
                if stec_type > 1 {
                    stec0 += ci[3] * dlat * dlon;
                }
                if stec_type > 2 {
                    stec0 += ci[4] * dlat * dlat + ci[5] * dlon * dlon;
                }
                if dstec == CSSR_INVALID_VALUE {
                    net.stec[k][s] = CSSR_INVALID_VALUE as f32;
                } else {
                    net.stec[k][s] = (stec0 + dstec) as f32;
                }
                net.stec0[k][s] = stec0 as f32;
                net.sat[k][s] = satj;
                net.nsat[k] += 1;
            }
            s += 1;
        }
    }
    net.update[0] = true;
    l6.nbit = i as i32;
    Some((i, inet as i32))
}

const DSTEC_LSB_T: [f64; 4] = [0.04, 0.12, 0.16, 0.24];
const DSTEC_SZ_T: [usize; 4] = [4, 4, 5, 7];
