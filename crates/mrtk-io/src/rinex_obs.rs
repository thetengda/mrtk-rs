//! RINEX 3 observation file reading.
//! fidelity: src/data/mrtk_rinex.c decode_obsh/decode_obsdata semantics (blank=0.0, LLI bit0=slip)

use crate::sig::{satno, NFREQ};
use crate::NavSys;
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_core::MrtkError;
use std::path::Path;

/// Single-satellite observation at one epoch. Mirrors upstream obsd_t semantics.
#[derive(Debug, Clone, Copy)]
pub struct Obs {
    pub time: Gtime,
    pub sat: i32,
    /// frequency-slot indices chosen per signal plan; usize::MAX = absent
    pub l: [f64; NFREQ],
    pub p: [f64; NFREQ],
    pub d: [f64; NFREQ],
    pub snr: [f64; NFREQ],
    pub lli: [u8; NFREQ],
    /// RINEX obs-type code per slot (two chars packed, 0 = none)
    pub code: [u16; NFREQ],
}

impl Default for Obs {
    fn default() -> Self {
        Obs {
            time: Gtime::default(),
            sat: 0,
            l: [0.0; NFREQ],
            p: [0.0; NFREQ],
            d: [0.0; NFREQ],
            snr: [0.0; NFREQ],
            lli: [0; NFREQ],
            code: [0; NFREQ],
        }
    }
}

fn sys_char(sys: NavSys) -> char {
    match sys {
        NavSys::Gps => 'G',
        NavSys::Glo => 'R',
        NavSys::Gal => 'E',
        NavSys::Qzs => 'J',
        NavSys::Cmp => 'C',
        NavSys::Sbs => 'S',
        NavSys::Irn => 'I',
    }
}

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

struct Header {
    obs_types: Vec<(NavSys, Vec<String>)>, // per system, ordered obs type labels like "C1C","L1C","D1C","S1C"
}

fn parse_header(lines: &mut std::str::Lines) -> Result<(Header, f64), MrtkError> {
    let mut obs_types: Vec<(NavSys, Vec<String>)> = Vec::new();
    let mut ver = 0.0;
    while let Some(raw) = lines.next() {
        let owned = raw.to_string();
        let line = owned.as_str();
        if line.contains("RINEX VERSION / TYPE") {
            ver = line[..9.min(line.len())].trim().parse().unwrap_or(0.0);
        } else if line.contains("SYS / # / OBS TYPES") {
            let c = line.chars().next().unwrap_or(' ');
            if let Some(sys) = sys_from_char(c) {
                let ntypes: usize = line[3..6].trim().parse().unwrap_or(0);
                let mut types: Vec<String> = Vec::new();
                fn collect(l: &str, types: &mut Vec<String>, ntypes: usize) {
                    for k in 0..13 {
                        let st = 7 + k * 4;
                        if st + 3 <= l.len().min(60) && types.len() < ntypes {
                            let t = l[st..(st + 3).min(l.len())].trim().to_string();
                            if !t.is_empty() {
                                types.push(t);
                            }
                        }
                    }
                }
                collect(line, &mut types, ntypes);
                while types.len() < ntypes {
                    match lines.next() {
                        Some(cont) if cont.starts_with("      ") => collect(cont, &mut types, ntypes),
                        _ => break,
                    }
                }
                obs_types.push((sys, types));
            }
        } else if line.contains("END OF HEADER") {
            break;
        }
    }
    if ver < 3.0 {
        return Err(MrtkError::Parse(format!("rinex obs ver {ver} unsupported (v1 scope: 3.x)")));
    }
    Ok((Header { obs_types }, ver))
}

fn parse_field3(line: &str, idx: usize) -> (f64, u8, u8) {
    // 16-char obs field: value(14) + lli(1) + snr(1); blank -> 0.0
    let s = 3 + idx * 16;
    if s + 14 > line.len() {
        return (0.0, 0, 0);
    }
    let val: f64 = line[s..s + 14].trim().parse().unwrap_or(0.0);
    let lli = line.chars().nth(s + 14).and_then(|c| c.to_digit(10)).unwrap_or(0) as u8;
    let ss = line.chars().nth(s + 15).and_then(|c| c.to_digit(10)).unwrap_or(0) as u8;
    (val, lli, ss)
}

/// Assign an obs type label (e.g. "1C") to a frequency slot using the preference table.
fn slot_for(sys: NavSys, label: &str) -> Option<usize> {
    if label.len() != 2 {
        return None;
    }
    for slot in 0..NFREQ {
        if crate::sig::preferred_codes(sys, slot).contains(&label) {
            return Some(slot);
        }
    }
    None
}

/// Read a RINEX 3.x observation file into per-satellite epoch observations.
pub fn read_rinex_obs(path: &Path) -> Result<Vec<Obs>, MrtkError> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    read_rinex_obs_str(&text)
}

pub fn read_rinex_obs_str(text: &str) -> Result<Vec<Obs>, MrtkError> {
    let mut lines = text.lines();
    let (header, _ver) = parse_header(&mut lines)?;
    let mut out = Vec::new();

    while let Some(line) = lines.next() {
        if !line.starts_with('>') {
            continue;
        }
        // epoch line: "> 2024 03 15 02 00 00.0000000  0  3"
        let padded = format!("{:<45}", line);
        let ep = [
            padded[2..6].trim().parse().unwrap_or(0.0),
            padded[7..9].trim().parse().unwrap_or(0.0),
            padded[10..12].trim().parse().unwrap_or(0.0),
            padded[13..15].trim().parse().unwrap_or(0.0),
            padded[16..18].trim().parse().unwrap_or(0.0),
            padded[19..29].trim().parse().unwrap_or(0.0),
        ];
        let time = epoch2time(&ep);
        let flag: i32 = padded[31..32].trim().parse().unwrap_or(0);
        let nsat: usize = padded[32..35].trim().parse().unwrap_or(0);
        if flag > 1 || nsat == 0 {
            // event flag: skip nsat following lines
            for _ in 0..nsat {
                lines.next();
            }
            continue;
        }
        for _ in 0..nsat {
            let Some(ol) = lines.next() else { break };
            if ol.len() < 3 {
                continue;
            }
            let c = ol.chars().next().unwrap();
            let Some(sys) = sys_from_char(c) else { continue };
            let prn: i32 = ol[1..3].trim().parse().unwrap_or(0);
            let sat = satno(sys, prn);
            if sat == 0 {
                continue;
            }
            let mut obs = Obs { time, sat, ..Default::default() };
            let Some((_, types)) = header.obs_types.iter().find(|(s, _)| *s == sys) else {
                continue;
            };
            for (i, tlabel) in types.iter().enumerate() {
                let (val, lli, ss) = parse_field3(ol, i);
                if val == 0.0 {
                    continue;
                }
                if tlabel.len() < 3 {
                    continue;
                }
                let kind = tlabel.as_bytes()[0];
                let band_label = &tlabel[1..3];
                let Some(slot) = slot_for(sys, band_label) else { continue };
                match kind {
                    b'C' => obs.p[slot] = val,
                    b'L' => {
                        obs.l[slot] = val;
                        obs.lli[slot] = lli & 1;
                    }
                    b'D' => obs.d[slot] = val,
                    b'S' => obs.snr[slot] = val,
                    _ => {}
                }
                let _ = ss;
                let cb = tlabel.as_bytes();
                obs.code[slot] = ((cb[1] as u16) << 8) | cb[2] as u16;
            }
            out.push(obs);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINI: &str = concat!(
        "     3.04           OBSERVATION DATA    M                   RINEX VERSION / TYPE\n",
        "G    4 C1C L1C D1C S1C                                      SYS / # / OBS TYPES\n",
        "                                                            END OF HEADER\n",
        "> 2024 03 15 02 00 00.0000000  0  2\n",
        "G01  22345678.123          123456.789         -1234.5           45.0  \n",
        "G03  23456789.456          234567.891         -2345.6           42.0  \n",
        "> 2024 03 15 02 00 30.0000000  0  1\n",
        "G01  22345778.223          123556.789         -1235.5           46.0  \n"
    );

    #[test]
    fn obs_epoch_multi_sat() {
        let obs = read_rinex_obs_str(MINI).unwrap();
        assert_eq!(obs.len(), 3);
        assert!(obs[0].p[0] > 20e6, "p0={}", obs[0].p[0]);
        assert!(obs[0].l[0] > 100000.0, "l0={}", obs[0].l[0]);
        assert_eq!(obs[0].sat, 1);
        assert_eq!(obs[1].sat, 3);
        assert!(obs[2].time.timediff(&obs[0].time) > 29.0);
    }

    #[test]
    fn missing_fields_zero_no_panic() {
        let short = concat!(
            "     3.04           OBSERVATION DATA    M                   RINEX VERSION / TYPE\n",
            "G    4 C1C L1C D1C S1C                                      SYS / # / OBS TYPES\n",
            "                                                            END OF HEADER\n",
            "> 2024 03 15 02 00 00.0000000  0  1\n",
            "G01  22345678.123\n" // truncated: only pseudorange present
        );
        let obs = read_rinex_obs_str(short).unwrap();
        assert_eq!(obs.len(), 1);
        assert!(obs[0].p[0] > 0.0);
        assert_eq!(obs[0].l[0], 0.0); // absent stays exactly 0.0
    }
}
