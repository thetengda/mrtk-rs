//! RINEX 2.x observation file reading (GPS-focused legacy format).
//! fidelity: mrtk_rinex.c RINEX 2 branch semantics — obs type table maps
//! L1/C1/P1/L2/P2/D1/D2/S1/S2 onto canonical slots; blank fields are 0.0.

use crate::rinex_obs::Obs;
use crate::sig::satno;
use crate::NavSys;
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_core::MrtkError;
use std::path::Path;

/// type-label -> (kind, slot). RINEX 2 GPS types.
fn slot2(label: &str) -> Option<(u8, usize)> {
    match label {
        "C1" => Some((b'C', 0)),
        "P1" => Some((b'C', 0)),
        "L1" => Some((b'L', 0)),
        "D1" => Some((b'D', 0)),
        "S1" => Some((b'S', 0)),
        "C2" => Some((b'C', 1)),
        "P2" => Some((b'C', 1)),
        "L2" => Some((b'L', 1)),
        "D2" => Some((b'D', 1)),
        "S2" => Some((b'S', 1)),
        _ => None,
    }
}

fn parse_types_header(line: &str, lines: &mut std::str::Lines) -> Vec<String> {
    // "     4    L1    C1    L2    P2  # / TYPES OF OBSERV" — 6-char fields from col 6
    let mut types = Vec::new();
    let n: usize = line[0..6].trim().parse().unwrap_or(0);
    let mut cur = line.to_string();
    loop {
        let body_end = cur.find("# / TYPES").unwrap_or(cur.len().min(60));
        let body = &cur[6.min(cur.len())..body_end.min(cur.len())];
        for i in 0..9 {
            let j = i * 6;
            if j + 6 <= body.len() && types.len() < n {
                let t = body[j..j + 6].trim();
                if !t.is_empty() {
                    types.push(t.to_string());
                }
            }
        }
        if types.len() >= n {
            break;
        }
        let Some(next) = lines.next() else { break };
        cur = format!("      {next}");
    }
    types.truncate(n);
    types
}

/// one 16-char obs field: 14 chars value + LLI digit + snr digit
fn field16(line: &str, idx: usize) -> (f64, u8, u8) {
    let j = idx * 16;
    if j + 14 > line.len() {
        return (0.0, 0, 0);
    }
    let v: f64 = line[j..j + 14].trim().parse().unwrap_or(0.0);
    let lli = line
        .as_bytes()
        .get(j + 14)
        .copied()
        .unwrap_or(b' ')
        .saturating_sub(b'0');
    let ss = line
        .as_bytes()
        .get(j + 15)
        .copied()
        .unwrap_or(b' ')
        .saturating_sub(b'0');
    (
        v,
        if lli <= 9 { lli } else { 0 },
        if ss <= 9 { ss } else { 0 },
    )
}

pub fn read_rinex2_obs(path: &Path) -> Result<Vec<Obs>, MrtkError> {
    let bytes = crate::read_file_maybe_gz(path)?;
    let text = String::from_utf8_lossy(&bytes);
    read_rinex2_obs_str(&text)
}

pub fn read_rinex2_obs_str(text: &str) -> Result<Vec<Obs>, MrtkError> {
    let mut lines = text.lines();
    let mut types: Vec<String> = Vec::new();
    // header scan
    for line in lines.by_ref() {
        if line.contains("# / TYPES OF OBSERV") {
            // note: borrowing issue workaround — reparse with index loop below
        }
        if line.contains("END OF HEADER") {
            break;
        }
    }
    // simpler: re-scan the whole text for types using a fresh iterator
    let mut hlines = text.lines();
    while let Some(line) = hlines.next() {
        if line.contains("# / TYPES OF OBSERV") {
            types = parse_types_header(line, &mut hlines);
        }
        if line.contains("END OF HEADER") {
            break;
        }
    }
    if types.is_empty() {
        return Err(MrtkError::Parse("rinex2: no obs types".into()));
    }

    let mut out = Vec::new();
    let mut lines = text.lines().peekable();
    // skip header
    for line in lines.by_ref() {
        if line.contains("END OF HEADER") {
            break;
        }
    }
    while let Some(line) = lines.next() {
        // epoch line: " 05  4  2  0  0  0.0000000  0  8G 3G 7..." or with year 2-digit
        let b = line.as_bytes();
        if b.len() < 30
            || !(line.starts_with(' ')
                && line[1..3].trim().parse::<i32>().is_ok()
                && line.as_bytes().get(3) == Some(&b' '))
        {
            continue;
        }
        let y2: i32 = line[1..3].trim().parse().unwrap_or(-1);
        if !(0..=99).contains(&y2) {
            continue;
        }
        let year = if y2 >= 80 { 1900 + y2 } else { 2000 + y2 } as f64;
        let mo: f64 = line[4..6].trim().parse().unwrap_or(0.0);
        let d: f64 = line[7..9].trim().parse().unwrap_or(0.0);
        let h: f64 = line[10..12].trim().parse().unwrap_or(0.0);
        let mi: f64 = line[13..15].trim().parse().unwrap_or(0.0);
        let sec: f64 = line[16..26].trim().parse().unwrap_or(0.0);
        if !(1..=12).contains(&(mo as i32)) || !(0..=31).contains(&(d as i32)) {
            continue;
        }
        let flag: i32 = line[28..29].trim().parse().unwrap_or(0);
        let nsat: usize = line[29..32].trim().parse().unwrap_or(0);
        if flag != 0 && flag != 1 {
            for _ in 0..nsat {
                lines.next();
            }
            continue;
        }
        // satellite list: 3-char fields starting col 32, up to 12 per line
        let mut sats: Vec<i32> = Vec::new();
        let mut cur = line.to_string();
        loop {
            for i in 0..12 {
                let j = 32 + i * 3;
                if j + 3 <= cur.len() && sats.len() < nsat {
                    let f = &cur[j..j + 3];
                    let (sys, off) = match f.as_bytes()[0] {
                        b'G' | b' ' => (NavSys::Gps, 0),
                        b'R' => (NavSys::Glo, 0),
                        b'E' => (NavSys::Gal, 0),
                        b'J' => (NavSys::Qzs, 192),
                        b'C' => (NavSys::Cmp, 0),
                        b'S' => (NavSys::Sbs, 0),
                        _ => continue,
                    };
                    let prn: i32 = f[1..3].trim().parse().unwrap_or(0);
                    if prn > 0 {
                        let s = satno(sys, prn + off);
                        if s > 0 {
                            sats.push(s);
                        }
                    }
                }
            }
            if sats.len() >= nsat {
                break;
            }
            let Some(next) = lines.next() else { break };
            cur = format!("{:<32}{}", "", next.trim_start());
            cur = format!("{:<68}", cur);
        }
        let time: Gtime = epoch2time(&[year, mo, d, h, mi, sec]);
        for (si, sat) in sats.iter().enumerate() {
            if si >= nsat {
                break;
            }
            // collect obs lines: ceil(types/5) lines per satellite
            let nlines = types.len().div_ceil(5);
            let mut blob = String::new();
            for _ in 0..nlines {
                let Some(ol) = lines.next() else { break };
                blob.push_str(&format!("{ol:<80}"));
            }
            let mut obs = Obs {
                time,
                sat: *sat,
                ..Default::default()
            };
            for (ti, tlabel) in types.iter().enumerate() {
                let Some((kind, slot)) = slot2(tlabel) else {
                    continue;
                };
                let (val, lli, ss) = field16(&blob, ti);
                if val == 0.0 {
                    continue;
                }
                match kind {
                    b'C' => obs.p[slot] = val,
                    b'L' => {
                        obs.l[slot] = val;
                        obs.lli[slot] = lli & 1;
                    }
                    b'D' => obs.d[slot] = val,
                    b'S' => {
                        let _ = ss;
                        obs.snr[slot] = val;
                    }
                    _ => {}
                }
            }
            out.push(obs);
        }
    }
    Ok(out)
}
