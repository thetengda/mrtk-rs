//! RINEX CLK precise clock reading. fidelity: readrnxclk semantics (mrtk_peph.c)

use mrtk_core::time::{str2time, Gtime};
use mrtk_core::MrtkError;
use std::path::Path;

/// Satellite clock entry at one epoch (seconds).
#[derive(Debug, Clone, Copy)]
pub struct Pclk {
    pub time: Gtime,
    pub sat: i32,
    pub clock: f64,
    pub std: f64,
}

pub fn read_clk(path: &Path) -> Result<Vec<Pclk>, MrtkError> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    read_clk_str(&text)
}

pub fn read_clk_str(text: &str) -> Result<Vec<Pclk>, MrtkError> {
    let ver = text
        .lines()
        .find(|line| {
            line.get(60..)
                .is_some_and(|label| label.contains("RINEX VERSION / TYPE"))
        })
        .and_then(|line| line.get(..9))
        .and_then(|v| v.trim().parse::<f64>().ok())
        .map(|v| (v * 100.0) as i32)
        .unwrap_or(210);
    let epoch_pos = if ver >= 304 { 13 } else { 8 };
    let data_pos = if ver >= 304 { 45 } else { 40 };
    let mut out = Vec::new();
    for line in text.lines() {
        if !line.starts_with("AS") {
            continue;
        }
        let p = format!("{:<80}", line);
        let Some(time) = str2time(&p, epoch_pos, 26) else {
            continue;
        };
        /* fidelity: upstream copies four bytes into satid then satid2no uses
        atoi-style numeric-prefix semantics; trim is the Rust equivalent for
        the normal blank-padded form. */
        let sat = crate::bias_sinex::satid2no(p[3..7].trim());
        if sat == 0 {
            continue;
        }
        let clock: f64 = p[data_pos..data_pos + 19]
            .trim()
            .parse()
            .unwrap_or(f64::NAN);
        let stdv: f64 = p[data_pos + 20..data_pos + 39]
            .trim()
            .parse()
            .unwrap_or(0.0);
        if clock.is_nan() {
            continue;
        }
        out.push(Pclk {
            time,
            sat,
            clock,
            std: stdv,
        });
    }
    Ok(out)
}

/// combpclk row-level kernel. Input order is the tie order for equal times.
pub fn combine_clk_rows(rows: &[Pclk]) -> Vec<Pclk> {
    let mut rows = rows.to_vec();
    rows.sort_by(|a, b| {
        a.time
            .sec
            .cmp(&b.time.sec)
            .then_with(|| a.time.frac.total_cmp(&b.time.frac))
    });
    let mut out: Vec<Pclk> = Vec::new();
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
            if row.clock != 0.0 {
                out[index] = row;
            }
        } else {
            slots.insert(row.sat, out.len());
            out.push(row);
        }
    }
    out
}

fn is_rinex_clock(text: &str) -> bool {
    for line in text.lines() {
        if line.len() <= 60 {
            continue;
        }
        if !line
            .as_bytes()
            .get(60..)
            .is_some_and(|label| label.windows(20).any(|w| w == b"RINEX VERSION / TYPE"))
        {
            continue;
        }
        let ver = line
            .get(..9)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .unwrap_or(2.10);
        let bytes = line.as_bytes();
        /* fidelity: readrnxh — the 3.04 column-21 clock marker is an
        additional special case, not a replacement for the ordinary type column:
        upstream falls through to column 20 when column 21 is not `C`. */
        if ver >= 3.04 && bytes.get(21) == Some(&b'C') {
            return true;
        }
        return bytes.get(20) == Some(&b'C');
    }
    false
}

/// fidelity: readrnxc wildcard/combpclk lane, including its mixed-wildcard
/// abort quirk: the first unreadable/non-clock file (or an empty first clock)
/// stops the scan before combpclk. Rows already read remain raw and therefore
/// duplicate same-time satellite clocks are not merged in that failure mode.
pub fn read_clk_pattern(pattern: &str) -> Vec<Pclk> {
    let mut rows = Vec::new();
    for path in crate::ionex::expand_path(pattern) {
        let Ok(bytes) = std::fs::read(&path) else {
            return rows;
        };
        let text = String::from_utf8_lossy(&bytes);
        if !is_rinex_clock(&text) {
            return rows;
        }
        let Ok(mut file_rows) = read_clk_str(&text) else {
            return rows;
        };
        if file_rows.is_empty() && rows.is_empty() {
            return rows;
        }
        rows.append(&mut file_rows);
    }
    combine_clk_rows(&rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rinex304_column20_clock_header_is_accepted() {
        // fidelity/red evidence: COD0MGXFIN RINEX 3.04 clock products place C in
        // the ordinary type column 20 while the 3.04-specific column-21 clock
        // marker is blank. Upstream readrnxh still accepts column 20.
        let line = "3.04                C                     M                      RINEX VERSION / TYPE\n";
        assert!(is_rinex_clock(line));
    }

    #[test]
    fn clk_entry_parses() {
        let text =
            "AS C06  2026 05 01 00 00  0.000000  2    0.286656894555E-03  0.407455210890E-11\n";
        let v = read_clk_str(text).unwrap();
        assert_eq!(v.len(), 1);
        assert!((v[0].clock - 0.286656894555e-3).abs() < 1e-15);
    }
}
