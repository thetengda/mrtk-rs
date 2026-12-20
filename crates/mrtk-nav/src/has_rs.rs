//! fidelity: mrtk_has_rs.c — RS(255,32) erasure decoder over GF(256) prim 0x11D

pub const RS_N: usize = 255;
pub const RS_K: usize = 32;
pub const RS_NPAR: usize = RS_N - RS_K;
pub const PAGE_OCT: usize = 53;
const GF_PRIM: i32 = 0x11D;

use std::sync::OnceLock;

struct RsTables {
    gf_exp: [u8; 2 * RS_N],
    gf_log: [u8; 256],
    g: [[u8; RS_K]; RS_N],
}

static TABLES: OnceLock<RsTables> = OnceLock::new();

fn gf_mul_t(t: &RsTables, a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    t.gf_exp[t.gf_log[a as usize] as usize + t.gf_log[b as usize] as usize]
}

fn gf_inv_t(t: &RsTables, a: u8) -> u8 {
    if a == 0 {
        return 0;
    }
    t.gf_exp[RS_N - t.gf_log[a as usize] as usize]
}

#[allow(clippy::explicit_counter_loop)] // polynomial degree walk mirrors the upstream arithmetic
fn build() -> RsTables {
    let mut gf_exp = [0u8; 2 * RS_N];
    let mut gf_log = [0u8; 256];
    let mut x: i32 = 1;
    for i in 0..RS_N {
        gf_exp[i] = x as u8;
        gf_log[x as usize] = i as u8;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= GF_PRIM;
        }
    }
    for i in RS_N..2 * RS_N {
        gf_exp[i] = gf_exp[i - RS_N];
    }
    let mut t = RsTables {
        gf_exp,
        gf_log,
        g: [[0; RS_K]; RS_N],
    };
    /* generator polynomial g(x) = prod_{i=1..223}(x - a^i) */
    let mut gpoly = [0u8; RS_NPAR + 1];
    gpoly[0] = 1;
    let mut deg = 0usize;
    for i in 1..=RS_NPAR {
        let root = t.gf_exp[i];
        for j in (1..=deg + 1).rev() {
            gpoly[j] = gf_mul_t(&t, gpoly[j], root) ^ gpoly[j - 1];
        }
        gpoly[0] = gf_mul_t(&t, gpoly[0], root);
        deg += 1;
    }
    /* systematic generator matrix columns */
    for col in 0..RS_K {
        let info_exp = (RS_K - 1) - col;
        let div_deg = info_exp + RS_NPAR;
        let mut rem = [0u8; RS_N];
        rem[div_deg] = 1;
        for d in (RS_NPAR..=div_deg).rev() {
            let lead = rem[d];
            if lead == 0 {
                continue;
            }
            for j in 0..=RS_NPAR {
                rem[d - RS_NPAR + j] ^= gf_mul_t(&t, lead, gpoly[j]);
            }
        }
        for r in 0..RS_N {
            let sym = if r >= RS_NPAR {
                if r - RS_NPAR == info_exp {
                    1
                } else {
                    0
                }
            } else {
                rem[r]
            };
            t.g[RS_N - 1 - r][col] = sym;
        }
    }
    t
}

fn tables() -> &'static RsTables {
    TABLES.get_or_init(build)
}

/// fidelity: gf_invert — Gauss-Jordan over GF(256); false when singular
fn gf_invert(k: usize, a: &mut [[u8; RS_K]; RS_K], inv: &mut [[u8; RS_K]; RS_K]) -> bool {
    let t = tables();
    for i in 0..k {
        for j in 0..k {
            inv[i][j] = if i == j { 1 } else { 0 };
        }
    }
    for col in 0..k {
        let mut piv = -1i32;
        for r in col..k {
            if a[r][col] != 0 {
                piv = r as i32;
                break;
            }
        }
        if piv < 0 {
            return false;
        }
        if piv as usize != col {
            for j in 0..k {
                let ta = a[col][j];
                a[col][j] = a[piv as usize][j];
                a[piv as usize][j] = ta;
                let ti = inv[col][j];
                inv[col][j] = inv[piv as usize][j];
                inv[piv as usize][j] = ti;
            }
        }
        let pinv = gf_inv_t(t, a[col][col]);
        for j in 0..k {
            a[col][j] = gf_mul_t(t, a[col][j], pinv);
            inv[col][j] = gf_mul_t(t, inv[col][j], pinv);
        }
        for r in 0..k {
            if r == col {
                continue;
            }
            let f = a[r][col];
            if f == 0 {
                continue;
            }
            for j in 0..k {
                a[r][j] ^= gf_mul_t(t, f, a[col][j]);
                inv[r][j] ^= gf_mul_t(t, f, inv[col][j]);
            }
        }
    }
    true
}

/// fidelity: has_rs_decode — erasure decode of k pages into k*53 ordered output
pub fn has_rs_decode(pages: &[[u8; PAGE_OCT]], pids: &[u8], out: &mut Vec<u8>) -> i32 {
    let k = pids.len();
    if !(1..=RS_K).contains(&k) || pages.len() < k {
        return -1;
    }
    let t = tables();
    let mut seen = [false; 256];
    for i in 0..k {
        let p = pids[i] as usize;
        if !(1..=RS_N).contains(&p) {
            return -1;
        }
        if seen[p] {
            return -1;
        }
        seen[p] = true;
    }
    let mut d = [[0u8; RS_K]; RS_K];
    let mut dinv = [[0u8; RS_K]; RS_K];
    for i in 0..k {
        let row = pids[i] as usize - 1;
        for j in 0..k {
            d[i][j] = t.g[row][j];
        }
    }
    if !gf_invert(k, &mut d, &mut dinv) {
        return -1;
    }
    out.clear();
    out.resize(k * PAGE_OCT, 0);
    for oct in 0..PAGE_OCT {
        for i in 0..k {
            let mut acc = 0u8;
            for r in 0..k {
                acc ^= gf_mul_t(t, dinv[i][r], pages[r][oct]);
            }
            out[i * PAGE_OCT + oct] = acc;
        }
    }
    0
}
