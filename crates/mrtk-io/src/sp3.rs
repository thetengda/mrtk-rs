//! SP3 precise ephemeris reading. fidelity: src/data/mrtk_peph.c readsp3 semantics
//! (positions km -> m, clock us -> s, sentinel -> invalid)

use crate::sig::satno;
use crate::NavSys;
use mrtk_core::time::Gtime;
use mrtk_core::MrtkError;
use mrtk_nav::peph::Peph;
use std::path::Path;

fn sys_from_char(c: char) -> Option<NavSys> {
    match c {
        'G' | ' ' => Some(NavSys::Gps),
        'R' => Some(NavSys::Glo),
        'E' => Some(NavSys::Gal),
        'J' => Some(NavSys::Qzs),
        'C' => Some(NavSys::Cmp),
        'I' => Some(NavSys::Irn),
        _ => None,
    }
}

const CLOCK_SENTINEL: f64 = 999999.999999;

/// Read an SP3 file: positions in metres, clocks in seconds.
pub fn read_sp3(path: &Path) -> Result<Vec<Peph>, MrtkError> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    read_sp3_str(&text)
}

fn fixed_num(line: &str, i: usize, n: usize) -> f64 {
    if i >= line.len() {
        return 0.0;
    }
    let end = (i + n).min(line.len());
    line[i..end].trim().parse().unwrap_or(0.0)
}

fn fixed_str(line: &str, i: usize, n: usize) -> &str {
    if i >= line.len() {
        return "";
    }
    let end = (i + n).min(line.len());
    &line[i..end]
}

fn sp3_satno(line: &str) -> i32 {
    let c = line.chars().nth(1).unwrap_or(' ');
    let Some(sys) = sys_from_char(c) else {
        return 0;
    };
    let mut prn: i32 = line
        .get(2..4)
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);
    /* fidelity: SP3-c extension numbering — upstream maps short SBS/QZS
    file PRNs into the internal PRN ranges before satno(). The SBS arm is
    unreachable because upstream code2sys has no 'S' case. */
    if sys == NavSys::Sbs {
        prn += 100;
    } else if sys == NavSys::Qzs {
        prn += 192;
    }
    satno(sys, prn)
}

fn sp3_std(line: &str, bfact: [f64; 2], pos_scale: f64, clk_scale: f64) -> [f32; 4] {
    let mut std = [0.0f32; 4];
    for (j, slot) in std.iter_mut().enumerate() {
        let width = if j < 3 { 2 } else { 3 };
        let exponent = fixed_num(line, 61 + j * 3, width);
        let base = bfact[if j < 3 { 0 } else { 1 }];
        if base > 0.0 && exponent > 0.0 {
            *slot = (base.powf(exponent) * if j < 3 { pos_scale } else { clk_scale }) as f32;
        }
    }
    std
}

pub fn read_sp3_str(text: &str) -> Result<Vec<Peph>, MrtkError> {
    read_sp3_str_opt(text, 0)
}

pub fn read_sp3_str_opt(text: &str, opt: i32) -> Result<Vec<Peph>, MrtkError> {
    let mut bfact = [0.0; 2];
    let mut tsys = String::new();
    read_sp3_str_opt_state(text, opt, &mut bfact, &mut tsys)
}

fn read_sp3_str_opt_state(
    text: &str,
    opt: i32,
    bfact: &mut [f64; 2],
    tsys: &mut String,
) -> Result<Vec<Peph>, MrtkError> {
    let mut out = Vec::new();
    let mut time = Gtime::default();
    let mut first_line = true;
    let mut sp3_type = 'P';
    let mut ns = 0usize;
    let mut rows_left = 0usize;
    let mut pred_o = false;
    let mut pred_c = false;
    for line in text.lines() {
        if first_line {
            sp3_type = line.chars().nth(2).unwrap_or('P');
            first_line = false;
        }
        /* fidelity: readsp3b consumes exactly ns rows per epoch (2*ns in a
        type-V file), regardless of whether a physical line is malformed or is
        the next epoch header. Extra rows after that budget are ignored by the
        outer scan until the next epoch header. */
        if rows_left > 0 {
            rows_left -= 1;
            if line.len() < 4 || !(line.starts_with('P') || line.starts_with('V')) {
                continue;
            }
            if line.starts_with('P') && line.len() >= 46 {
                let sat = sp3_satno(line);
                if sat == 0 {
                    continue;
                }
                pred_c = line.len() >= 76 && line.as_bytes()[75] == b'P';
                pred_o = line.len() >= 80 && line.as_bytes()[79] == b'P';
                let use_pos = !((opt & 1 != 0 && pred_o) || (opt & 2 != 0 && !pred_o));
                let use_clk = !((opt & 1 != 0 && pred_c) || (opt & 2 != 0 && !pred_c));
                let parse_pos = |start: usize, end: usize| {
                    if use_pos {
                        line[start..end].trim().parse().unwrap_or(0.0)
                    } else {
                        0.0
                    }
                };
                let x: f64 = parse_pos(4, 18);
                let y: f64 = parse_pos(18, 32);
                let z: f64 = parse_pos(32, 46);
                let clk: f64 = if use_clk && line.len() >= 60 {
                    line[46..60].trim().parse().unwrap_or(0.0)
                } else {
                    0.0
                };
                let clock = if (clk - CLOCK_SENTINEL).abs() < 0.5 {
                    None
                } else {
                    Some(clk * 1e-6)
                };
                let std = sp3_std(line, *bfact, 1e-3, 1e-12);
                out.push(Peph {
                    time,
                    sat,
                    pos: [x * 1000.0, y * 1000.0, z * 1000.0],
                    clock,
                    std,
                    vel: [0.0; 4],
                    vst: [0.0; 4],
                });
            } else if line.starts_with('V') && line.len() >= 46 {
                let sat = sp3_satno(line);
                if sat == 0 {
                    continue;
                }
                /* upstream stores P/V in one epoch array. In the flat row model a
                velocity row updates the matching position row; absent/invalid P is
                skipped exactly like upstream's valid-epoch gate. */
                let Some(row) = out.iter_mut().rev().find(|row: &&mut Peph| {
                    row.sat == sat && row.time.sec == time.sec && row.time.frac == time.frac
                }) else {
                    continue;
                };
                let use_pos = !((opt & 1 != 0 && pred_o) || (opt & 2 != 0 && !pred_o));
                let use_clk = !((opt & 1 != 0 && pred_c) || (opt & 2 != 0 && !pred_c));
                for (j, outv) in row.vel.iter_mut().enumerate() {
                    let use_value = if j < 3 { use_pos } else { use_clk };
                    let val = if use_value {
                        fixed_num(line, 4 + j * 14, 14)
                    } else {
                        0.0
                    };
                    if val != 0.0 && (val - CLOCK_SENTINEL).abs() >= 1e-6 {
                        *outv = val * if j < 3 { 0.1 } else { 1e-10 };
                    }
                }
                row.vst = sp3_std(line, *bfact, 1e-7, 1e-16);
            }
            continue;
        }
        if line.starts_with("+ ") && ns == 0 {
            ns = fixed_num(line, 3, 3) as usize;
            continue;
        }
        if line.starts_with("%c") {
            *tsys = fixed_str(line, 9, 3).to_string();
            continue;
        }
        if line.starts_with("%f") && bfact[0] == 0.0 {
            bfact[0] = fixed_num(line, 3, 10);
            bfact[1] = fixed_num(line, 14, 12);
            continue;
        }
        if line.starts_with('*') {
            let Some(mut epoch_time) = mrtk_core::time::str2time(line, 3, 28) else {
                continue;
            };
            if tsys == "UTC" {
                epoch_time = epoch_time.utc2gpst();
            }
            time = epoch_time;
            pred_o = false;
            pred_c = false;
            rows_left = ns * if sp3_type == 'P' { 1 } else { 2 };
        }
    }
    /* upstream adds an epoch only when at least one row has a nonzero,
    non-sentinel position/clock value. Rows that are individually zero remain in
    a valid epoch; wholly invalid epochs disappear. */
    let mut filtered = Vec::new();
    let mut start = 0usize;
    while start < out.len() {
        let mut end = start + 1;
        while end < out.len()
            && out[end].time.sec == out[start].time.sec
            && out[end].time.frac == out[start].time.frac
        {
            end += 1;
        }
        let valid = out[start..end].iter().any(|row| {
            row.pos.iter().take(3).any(|v| *v != 0.0) || row.clock.is_some_and(|c| c != 0.0)
        });
        if valid {
            filtered.extend_from_slice(&out[start..end]);
        }
        start = end;
    }
    Ok(filtered)
}

/// combpeph row-level kernel. Input order is the tie order for equal times,
/// matching the file index order of a single upstream readsp3 call.
pub fn combine_sp3_rows(rows: &[Peph], opt: i32) -> Vec<Peph> {
    let mut rows = rows.to_vec();
    rows.sort_by(|a, b| {
        a.time
            .sec
            .cmp(&b.time.sec)
            .then_with(|| a.time.frac.total_cmp(&b.time.frac))
    });
    if opt & 4 != 0 {
        return rows;
    }
    let mut out: Vec<Peph> = Vec::new();
    let mut slots = std::collections::HashMap::new();
    let mut group_time: Option<Gtime> = None;
    for row in rows {
        let same_group = group_time
            .as_ref()
            .is_some_and(|t| row.time.timediff(t).abs() < 1e-9);
        if !same_group {
            slots.clear();
            group_time = Some(row.time);
        }
        if let Some(index) = slots.get(&row.sat).copied() {
            /* fidelity: combpeph skips a later row whose position+clock 4-norm
            is zero instead of letting it erase an earlier valid row. */
            let clock = row.clock.unwrap_or(0.0);
            let norm4 = row.pos[0] * row.pos[0]
                + row.pos[1] * row.pos[1]
                + row.pos[2] * row.pos[2]
                + clock * clock;
            if norm4 > 0.0 {
                out[index] = row;
            }
        } else {
            slots.insert(row.sat, out.len());
            out.push(row);
        }
    }
    out
}

/// fidelity: readsp3 wildcard/multi-file lane. Files are expath-expanded and
/// filtered by the upstream extension substring test, read in expansion order,
/// then passed through combpeph. Prediction filtering bits 1/2 are not part of
/// this lane.
pub fn read_sp3_pattern(pattern: &str, opt: i32) -> Vec<Peph> {
    let mut rows = Vec::new();
    let mut bfact = [0.0; 2];
    let mut tsys = String::new();
    for path in crate::ionex::expand_path(pattern) {
        let Some(name) = path.file_name().and_then(|v| v.to_str()) else {
            continue;
        };
        let Some(dot) = name.rfind('.') else {
            continue;
        };
        let ext = &name[dot..];
        if !(ext.contains(".sp3")
            || ext.contains(".SP3")
            || ext.contains(".eph")
            || ext.contains(".EPH"))
        {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        /* fidelity: upstream readsp3 keeps bfact/tsys as function-call state
        across every expanded file. The first nonzero `%f` therefore wins for
        all later files, and a file without `%c` inherits the prior time system. */
        let Ok(mut file_rows) = read_sp3_str_opt_state(&text, opt, &mut bfact, &mut tsys) else {
            continue;
        };
        rows.append(&mut file_rows);
    }
    combine_sp3_rows(&rows, opt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sp3_positions_match_literal() {
        let text = concat!(
            "#dP2026  5  1  0  0  0.00000000      32   d   15 IGS20\n",
            "+    2   G01G02  0  0  0  0  0  0  0  0  0  0  0  0  0  0\n",
            "*  2026  5  1  0  0  0.00000000\n",
            "PG01 -15427.762682  20707.084245   6017.142669    285.708168\n",
            "PG02 -15427.000000  20707.000000   6017.000000 999999.999999\n"
        );
        let v = read_sp3_str(text).unwrap();
        assert_eq!(v.len(), 2);
        assert!((v[0].pos[0] + 15427762.682).abs() < 1e-3);
        assert!((v[0].clock.unwrap() - 285.708168e-6).abs() < 1e-12);
        assert!(v[1].clock.is_none(), "sentinel must be None");
    }
}
