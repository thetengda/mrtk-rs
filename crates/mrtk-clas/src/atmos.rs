//! atmospheric correction decoders — fidelity port of decode_cssr_stec (ST8),
//! decode_cssr_grid (ST9), decode_cssr_si (ST10-12) from mrtk_clas.c.

use crate::bytestream::{getbitu, L6Buf};
use crate::decode::{check_week_ref, decode_cssr_head};
use crate::ssr::{decode_sval, getbits, CSSR_INVALID_VALUE};

pub const CSSR_MAX_LOCAL_SV: usize = 32;
pub const CSSR_MAX_GP: usize = 128;
pub const CLAS_MAX_GP: usize = 80;
pub const CSSR_MAX_NET: usize = 32;
pub const P2_S9_MAX: i32 = 255;
pub const P2_S8_MAX: i32 = 127;
pub const CSSR_TROP_HS_REF: f32 = 2.3;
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
    check_week_ref(l6, h.tow, 8); // CSSR_REF_STEC
    let stec_type = getbitu(&l6.buff, i, 2) as i32;
    i += 2;
    let inet = getbitu(&l6.buff, i, 5) as usize;
    i += 5;
    if !facility_match || iod_mask != h.iod || inet >= CSSR_MAX_NET {
        return None;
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
    grid_pos: &[[f64; 3]], // network grid positions {lat,lon,hgt} deg/deg/m from ctx tables
    i0: usize,
) -> Option<(usize, i32)> {
    let (sats, iod_mask, facility_match, time_gps_s) =
        (c.sats, c.iod_mask, c.facility_match, c.time_gps_s);
    let h = decode_cssr_head(l6, 9, i0);
    let mut i = h.next;
    check_week_ref(l6, h.tow, 9); // CSSR_REF_GRID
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
                net.trop_wet[j] = wet as f32 * 0.004 + 0.252;
                net.trop_total[j] = (hs + wet) as f32 * 0.004 + 0.252 + CSSR_TROP_HS_REF;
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
                let stec0 = net.a[ii][0]
                    + net.a[ii][1] * dlat
                    + net.a[ii][2] * dlon
                    + net.a[ii][3] * dlat * dlon;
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
