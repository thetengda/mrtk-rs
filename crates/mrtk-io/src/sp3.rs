//! SP3 precise ephemeris reading. fidelity: src/data/mrtk_peph.c readsp3 semantics
//! (positions km -> m, clock us -> s, sentinel -> invalid)

use crate::sig::satno;
use crate::NavSys;
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_core::MrtkError;
use mrtk_nav::peph::Peph;
use std::path::Path;

fn sys_from_char(c: char) -> Option<NavSys> {
    match c {
        'G' => Some(NavSys::Gps),
        'R' => Some(NavSys::Glo),
        'E' => Some(NavSys::Gal),
        'J' => Some(NavSys::Qzs),
        'C' => Some(NavSys::Cmp),
        'S' => Some(NavSys::Sbs),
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

pub fn read_sp3_str(text: &str) -> Result<Vec<Peph>, MrtkError> {
    let mut out = Vec::new();
    let mut time = Gtime::default();
    for line in text.lines() {
        if line.starts_with('*') {
            // epoch line: "*  2026  5  1  0  0  0.00000000"
            let p = format!("{:<46}", line);
            let ep = [
                p[3..7].trim().parse().unwrap_or(0.0),
                p[8..10].trim().parse().unwrap_or(0.0),
                p[11..13].trim().parse().unwrap_or(0.0),
                p[14..16].trim().parse().unwrap_or(0.0),
                p[17..19].trim().parse().unwrap_or(0.0),
                p[20..31].trim().parse().unwrap_or(0.0),
            ];
            time = epoch2time(&ep);
        } else if line.starts_with('P') && line.len() >= 46 {
            let c = line.chars().nth(1).unwrap_or(' ');
            let Some(sys) = sys_from_char(c) else {
                continue;
            };
            let prn: i32 = line[2..4].trim().parse().unwrap_or(0);
            let sat = satno(sys, prn);
            if sat == 0 {
                continue;
            }
            let x: f64 = line[4..18].trim().parse().unwrap_or(0.0);
            let y: f64 = line[18..32].trim().parse().unwrap_or(0.0);
            let z: f64 = line[32..46].trim().parse().unwrap_or(0.0);
            let clk: f64 = if line.len() >= 60 {
                line[46..60].trim().parse().unwrap_or(0.0)
            } else {
                0.0
            };
            let clock = if (clk - CLOCK_SENTINEL).abs() < 0.5 {
                None
            } else {
                Some(clk * 1e-6)
            };
            out.push(Peph {
                time,
                sat,
                pos: [x * 1000.0, y * 1000.0, z * 1000.0],
                clock,
                std: [0.0; 4],
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sp3_positions_match_literal() {
        let text = concat!(
            "#dP2026  5  1  0  0  0.00000000      32   d   15 IGS20\n",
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
