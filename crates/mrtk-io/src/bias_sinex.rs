//! Bias-SINEX OSB reading. fidelity: src/data/mrtk_bias_sinex.c readbsnx semantics
//! (recently hardened upstream for malformed input — match its leniency: skip bad lines)

use crate::sig::satno;
use crate::NavSys;
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_core::MrtkError;
use std::path::Path;

/// One OSB observable-specific bias entry.
#[derive(Debug, Clone, Copy)]
pub struct BiasOsb {
    pub sat: i32,
    /// obs code 1/2 as packed two-char (e.g. 'C','1C' -> chars); simple strings for clarity
    pub code1: [u8; 3],
    pub code2: [u8; 3],
    pub bias: f64, // ns as in file; conversion to metres happens at application site upstream
    pub std: f64,
    pub start: Gtime,
    pub end: Gtime,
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

/// bias-sinex time "yyyy:ddd:secofdoy" -> Gtime
fn btime(s: &str) -> Gtime {
    let mut it = s.split(':');
    let y: f64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let d: f64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let sod: f64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let t0 = epoch2time(&[y, 1.0, 1.0, 0.0, 0.0, 0.0]);
    t0.timeadd((d - 1.0) * 86400.0 + sod)
}

pub fn read_bias_sinex(path: &Path) -> Result<Vec<BiasOsb>, MrtkError> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    read_bias_sinex_str(&text)
}

pub fn read_bias_sinex_str(text: &str) -> Result<Vec<BiasOsb>, MrtkError> {
    let mut out = Vec::new();
    for line in text.lines() {
        if !line.starts_with(" OSB") {
            continue;
        }
        // " OSB  G080 G01           C1C       2026:121:00000 2026:122:00000 ns                 -6.1626      0.0"
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.len() < 9 {
            continue; // malformed: skip, matching hardened upstream
        }
        // tokens: OSB, svn?, prn, obs1, [obs2], start, end, unit, bias, std
        // layout varies: when only one code present fields shift; upstream uses fixed columns.
        // fixed-column fallback below uses the canonical v1.00 layout.
        let p = format!("{:<130}", line);
        let c = p.chars().nth(11).unwrap_or(' ');
        let Some(sys) = sys_from_char(c) else {
            continue;
        };
        let prn: i32 = p[12..14].trim().parse().unwrap_or(0);
        let sat = satno(sys, prn);
        if sat == 0 {
            continue;
        }
        let mut code1 = [0u8; 3];
        let mut code2 = [0u8; 3];
        let c1 = toks[3].as_bytes();
        for (i, b) in c1.iter().take(3).enumerate() {
            code1[i] = *b;
        }
        let (c2tok, rest) = if toks.len() >= 10 {
            (toks[4], 5)
        } else {
            ("", 4)
        };
        for (i, b) in c2tok.as_bytes().iter().take(3).enumerate() {
            code2[i] = *b;
        }
        if toks.len() < rest + 4 {
            continue;
        }
        let start = btime(toks[rest]);
        let end = btime(toks[rest + 1]);
        let bias: f64 = toks[rest + 3].parse().unwrap_or(f64::NAN);
        let std_: f64 = toks
            .get(rest + 4)
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0);
        if bias.is_nan() {
            continue;
        }
        out.push(BiasOsb {
            sat,
            code1,
            code2,
            bias,
            std: std_,
            start,
            end,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osb_entry_parses() {
        let text = " OSB  G080 G01           C1C       2026:121:00000 2026:122:00000 ns                 -6.1626      0.0\n";
        let v = read_bias_sinex_str(text).unwrap();
        assert_eq!(v.len(), 1, "parsed {:?}", v);
        assert!((v[0].bias + 6.1626).abs() < 1e-9);
    }
}
