//! Fractional cycle bias reading. fidelity: src/data/mrtk_fcb.c readfcbf —
//! one input row expands over the fixed L1/L2/L5 tracking-mode table for
//! GPS/GAL/QZS/CMP, cycle values convert to metres with the physical band
//! frequency, and unsupported systems (notably GLO) are skipped.

use crate::bias_sinex::{satid2no, Bia};
use crate::sig::satno2sysprn;
use crate::sigplan::{code2freq, SYS_CMP, SYS_GAL, SYS_GPS, SYS_QZS};
use crate::NavSys;
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_core::MrtkError;
use std::path::Path;

#[derive(Debug, Clone, Copy)]
pub struct FcbEntry {
    pub sat: i32,
    pub bia: Bia,
}

fn table(sys: u32) -> Option<[[u8; 16]; 3]> {
    const N: u8 = 0;
    // upstream obs-code numeric values, mrtk_foundation.h
    const L1C: u8 = 1;
    const L1P: u8 = 2;
    const L1W: u8 = 3;
    const L1Y: u8 = 4;
    const L1M: u8 = 5;
    const L1S: u8 = 7;
    const L1L: u8 = 8;
    const L1B: u8 = 11;
    const L1X: u8 = 12;
    const L2C: u8 = 14;
    const L2D: u8 = 15;
    const L2S: u8 = 16;
    const L2L: u8 = 17;
    const L2X: u8 = 18;
    const L2P: u8 = 19;
    const L2W: u8 = 20;
    const L2Y: u8 = 21;
    const L2M: u8 = 22;
    const L5I: u8 = 24;
    const L5Q: u8 = 25;
    const L5X: u8 = 26;
    const L6X: u8 = 33;
    const L2I: u8 = 40;
    const L2Q: u8 = 41;
    const L6I: u8 = 42;
    const L6Q: u8 = 43;
    const L1D: u8 = 56;
    const L5D: u8 = 57;
    const L5P: u8 = 58;
    match sys {
        SYS_GPS => Some([
            [L1C, L1P, L1W, L1Y, L1M, N, N, N, N, N, N, N, N, N, N, N],
            [
                L2C, L2D, L2S, L2L, L2X, L2P, L2W, L2Y, L2M, N, N, N, N, N, N, N,
            ],
            [L5I, L5Q, L5X, N, N, N, N, N, N, N, N, N, N, N, N, N],
        ]),
        SYS_GAL => Some([
            [L1B, L1C, L1X, N, N, N, N, N, N, N, N, N, N, N, N, N],
            [N; 16],
            [L5I, L5Q, L5X, N, N, N, N, N, N, N, N, N, N, N, N, N],
        ]),
        SYS_QZS => Some([
            [L1C, L1S, L1L, L1X, N, N, N, N, N, N, N, N, N, N, N, N],
            [L2S, L2L, L2X, N, N, N, N, N, N, N, N, N, N, N, N, N],
            [L5I, L5Q, L5X, N, N, N, N, N, N, N, N, N, N, N, N, N],
        ]),
        SYS_CMP => Some([
            [L2I, L2Q, L2X, L1D, L1P, L1X, N, N, N, N, N, N, N, N, N, N],
            [L5D, L5P, L5X, N, N, N, N, N, N, N, N, N, N, N, N, N],
            [L6I, L6Q, L6X, N, N, N, N, N, N, N, N, N, N, N, N, N],
        ]),
        _ => None,
    }
}

fn sys_bits(sys: NavSys) -> u32 {
    match sys {
        NavSys::Gps => SYS_GPS,
        NavSys::Gal => SYS_GAL,
        NavSys::Qzs => SYS_QZS,
        NavSys::Cmp => SYS_CMP,
        _ => 0,
    }
}

fn scan_float(s: &str) -> Option<f64> {
    // sscanf %lf numeric-prefix acceptance. This deliberately accepts a valid
    // numeric prefix instead of requiring the whole token to be numeric.
    let b = s.as_bytes();
    let mut saw_digit = false;
    let mut pos = 0usize;
    if matches!(b.first(), Some(b'+') | Some(b'-')) {
        pos = 1;
    }
    while pos < b.len() && b[pos].is_ascii_digit() {
        pos += 1;
        saw_digit = true;
    }
    if pos < b.len() && b[pos] == b'.' {
        pos += 1;
        while pos < b.len() && b[pos].is_ascii_digit() {
            pos += 1;
            saw_digit = true;
        }
    }
    if !saw_digit {
        return None;
    }
    let mut end = pos;
    if pos < b.len() && matches!(b[pos], b'e' | b'E') {
        let expmark = pos;
        pos += 1;
        if pos < b.len() && matches!(b[pos], b'+' | b'-') {
            pos += 1;
        }
        let expstart = pos;
        while pos < b.len() && b[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos > expstart {
            end = pos;
        } else {
            end = expmark;
        }
    }
    s[..end].parse().ok()
}

fn parse_epoch(date: &str, tod: &str) -> Option<Gtime> {
    let d: Vec<&str> = date.split('/').collect();
    let t: Vec<&str> = tod.split(':').collect();
    if d.len() != 3 || t.len() != 3 {
        return None;
    }
    let mut ep = [0.0; 6];
    for (out, s) in ep.iter_mut().zip([d[0], d[1], d[2], t[0], t[1], t[2]]) {
        *out = scan_float(s)?;
    }
    Some(epoch2time(&ep))
}

/// Parse one FCB text into expanded per-code entries in file order.
pub fn read_fcb_str(text: &str) -> Vec<FcbEntry> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("");
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.len() < 9 {
            continue;
        }
        let Some(t0) = parse_epoch(toks[0], toks[1]) else {
            continue;
        };
        let Some(t1) = parse_epoch(toks[2], toks[3]) else {
            continue;
        };
        let sat = satid2no(toks[4]);
        if sat == 0 {
            continue;
        }
        let Some((sys, _)) = satno2sysprn(sat) else {
            continue;
        };
        let bits = sys_bits(sys);
        let Some(sigs) = table(bits) else {
            continue;
        };
        let mut bias = [0.0; 3];
        let mut stdv = [0.0; 3];
        /* upstream accepts at least 17 sscanf conversions: twelve epoch
        fields, satellite id, and the first four bias/std fields. Conversion
        stops at the first missing or nonnumeric numeric field and every later
        field remains zero. */
        let mut conversions = 13;
        for k in 0..6 {
            let Some(value) = toks.get(5 + k).and_then(|tok| scan_float(tok)) else {
                break;
            };
            if k % 2 == 0 {
                bias[k / 2] = value;
            } else {
                stdv[k / 2] = value;
            }
            conversions += 1;
        }
        if conversions < 17 {
            continue;
        }
        for (i, band) in sigs.iter().enumerate() {
            for code in band.iter().copied().filter(|c| *c != 0) {
                let freq = code2freq(bits, code, 0, None);
                if freq == 0.0 {
                    continue;
                }
                let cyc2m = crate::sigplan::CLIGHT / freq;
                out.push(FcbEntry {
                    sat,
                    bia: Bia {
                        type_: 2,
                        code: [code, 0],
                        t0,
                        t1,
                        val: bias[i] * cyc2m,
                        valstd: stdv[i] * cyc2m,
                        slp: 0.0,
                        slpstd: 0.0,
                    },
                });
            }
        }
    }
    out
}

/// upstream osb_t satellite-phase-bias subset. fidelity: udfcb_sat storage
/// shape; arrays use code-1 indexing exactly as upstream.
pub struct FcbOsb {
    pub spb: [[f64; 70]; crate::bias_sinex::MAXSAT],
    pub vspb: [[i32; 70]; crate::bias_sinex::MAXSAT],
    pub gt: Gtime,
    pub ret: i32,
}

/// fidelity: udfcb_sat — clear all slots, then select every entry whose
/// validity interval contains gt (or every entry in mode=1). Later rows
/// overwrite earlier rows while every match increments ret.
pub fn udfcb_sat(rows: &[FcbEntry], gt: Gtime, mode: i32) -> FcbOsb {
    let mut out = FcbOsb {
        spb: [[0.0; 70]; crate::bias_sinex::MAXSAT],
        vspb: [[0; 70]; crate::bias_sinex::MAXSAT],
        gt,
        ret: 0,
    };
    for row in rows {
        let code = row.bia.code[0] as usize;
        if code == 0 || code > 70 || row.sat <= 0 {
            continue;
        }
        if mode != 0 || (row.bia.t0.timediff(&gt) <= 0.0 && row.bia.t1.timediff(&gt) >= 0.0) {
            let si = row.sat as usize - 1;
            if si >= crate::bias_sinex::MAXSAT {
                continue;
            }
            out.vspb[si][code - 1] = 1;
            out.spb[si][code - 1] = row.bia.val;
            out.ret += 1;
        }
    }
    out
}

pub fn read_fcb(path: &Path) -> Result<Vec<FcbEntry>, MrtkError> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(read_fcb_str(&text))
}

/// fidelity: readfcb wildcard lane — expath expansion order, entries appended
/// across files. Unreadable or non-matching files contribute nothing, matching
/// upstream's always-success aggregate wrapper.
pub fn read_fcb_pattern(pattern: &str) -> Vec<FcbEntry> {
    let mut out = Vec::new();
    for path in crate::ionex::expand_path(pattern) {
        if let Ok(mut rows) = read_fcb(&path) {
            out.append(&mut rows);
        }
    }
    out
}
