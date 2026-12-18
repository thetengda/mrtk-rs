//! RINEX CLK precise clock reading. fidelity: readrnxclk semantics (mrtk_peph.c)

use crate::sig::satno;
use crate::NavSys;
use mrtk_core::time::{epoch2time, Gtime};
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

fn sys_from_char(c: char) -> Option<NavSys> {
    match c {
        'G' => Some(NavSys::Gps),
        'R' => Some(NavSys::Glo),
        'E' => Some(NavSys::Gal),
        'J' => Some(NavSys::Qzs),
        'C' => Some(NavSys::Cmp),
        _ => None,
    }
}

pub fn read_clk(path: &Path) -> Result<Vec<Pclk>, MrtkError> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    read_clk_str(&text)
}

pub fn read_clk_str(text: &str) -> Result<Vec<Pclk>, MrtkError> {
    let mut out = Vec::new();
    for line in text.lines() {
        if !line.starts_with("AS ") {
            continue;
        }
        // "AS C06       2026 05 01 00 00 00.000000  2    0.286656894555E-03  0.407455210890E-11"
        let p = format!("{:<80}", line);
        let c = p.chars().nth(3).unwrap_or(' ');
        let Some(sys) = sys_from_char(c) else {
            continue;
        };
        let prn: i32 = p[4..6].trim().parse().unwrap_or(0);
        let sat = satno(sys, prn);
        if sat == 0 {
            continue;
        }
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.len() < 10 {
            continue;
        }
        let ep = [
            toks[2].parse().unwrap_or(0.0),
            toks[3].parse().unwrap_or(0.0),
            toks[4].parse().unwrap_or(0.0),
            toks[5].parse().unwrap_or(0.0),
            toks[6].parse().unwrap_or(0.0),
            toks[7].parse().unwrap_or(0.0),
        ];
        let time = epoch2time(&ep);
        let clock: f64 = toks[9].parse().unwrap_or(f64::NAN);
        let stdv: f64 = toks.get(10).and_then(|v| v.parse().ok()).unwrap_or(0.0);
        if clock.is_nan() {
            continue;
        }
        let _ = &p;
        out.push(Pclk {
            time,
            sat,
            clock,
            std: stdv,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clk_entry_parses() {
        let text = "AS C06       2026 05 01 00 00 00.000000  2    0.286656894555E-03  0.407455210890E-11      \n";
        let v = read_clk_str(text).unwrap();
        assert_eq!(v.len(), 1);
        assert!((v[0].clock - 0.286656894555e-3).abs() < 1e-15);
    }
}
