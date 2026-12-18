//! RINEX 3 navigation file reading (LNAV path).
//! fidelity: src/data/mrtk_rinex.c decode_eph + str2num + adjweek (MRTKLIB develop @ b9bf8206)

use mrtk_core::time::{epoch2time, Gtime};
use mrtk_core::MrtkError;
use mrtk_nav::satpos::NavSys;
use mrtk_nav::{Eph, Nav};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum NavParseError {
    #[error("bad nav record: {0}")]
    BadRecord(String),
}

/// Parse one fixed-width numeric field: blank -> 0.0, D/d/E exponents normalised.
/// fidelity: str2num semantics
pub fn str2num(field: &str) -> f64 {
    let t = field.trim();
    if t.is_empty() {
        return 0.0;
    }
    let norm: String = t
        .chars()
        .map(|c| if c == 'D' || c == 'd' { 'E' } else { c })
        .collect();
    norm.parse().unwrap_or(0.0)
}

/// Slice a RINEX fixed-width data line into 19-char fields (padding short lines).
fn fields19(line: &str) -> Vec<String> {
    let padded = format!("{:<76}", line);
    (0..4)
        .map(|i| padded[i * 19..(i * 19 + 19).min(padded.len())].to_string())
        .collect()
}

fn sys_from_prefix(c: char) -> Option<NavSys> {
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

/// Galileo SISA nominal value (m) to index. fidelity: sisa_index
fn sisa_index(value: f64) -> i32 {
    if value < 0.0 || value > 6.0 {
        return 255;
    }
    if value <= 0.5 {
        return (value / 0.01) as i32;
    }
    if value <= 1.0 {
        return ((value - 0.5) / 0.02) as i32 + 50;
    }
    if value <= 2.0 {
        return ((value - 1.0) / 0.04) as i32 + 75;
    }
    // fidelity: upstream precedence quirk — (int)(value - 2.0) truncates BEFORE
    // the division: sisa 3.12 -> 106 -> var 2.96^2 = 8.76, not the roundtrip 3.12^2
    ((value - 2.0) as i32 as f64 / 0.16) as i32 + 100
}

/// URA value (m) to index. fidelity: uraindex
fn uraindex(value: f64) -> i32 {
    uraindex_impl(value)
}

/// exposed for the RINEX 2 parser
pub fn uraindex_pub(value: f64) -> i32 {
    uraindex_impl(value)
}

fn uraindex_impl(value: f64) -> i32 {
    const URA_EPH: [f64; 15] = [
        2.4, 3.4, 4.85, 6.85, 9.65, 13.65, 24.0, 48.0, 96.0, 192.0, 384.0, 768.0, 1536.0, 3072.0,
        6144.0,
    ];
    let mut i = 0;
    while i < 15 && URA_EPH[i] < value {
        i += 1;
    }
    i as i32
}

/// Adjust week-ambiguous time to within half week of t0. fidelity: adjweek
fn adjweek(t: Gtime, t0: Gtime) -> Gtime {
    let tt = t.timediff(&t0);
    if tt < -302400.0 {
        t.timeadd(604800.0)
    } else if tt > 302400.0 {
        t.timeadd(-604800.0)
    } else {
        t
    }
}

/// Parse a complete LNAV nav record: 8 lines of 4x19-char fields each.
/// `lines` is the full record text starting at the epoch line.
/// fidelity: decode_eph GPS/QZS/GAL/CMP shared layout (Galileo/BDS branches follow upstream)
pub fn parse_nav_record(_sys: NavSys, lines: &str) -> Result<Eph, NavParseError> {
    let mut rows = lines.lines();
    let head = rows
        .next()
        .ok_or_else(|| NavParseError::BadRecord("empty".into()))?;
    if head.len() < 23 {
        return Err(NavParseError::BadRecord("short header".into()));
    }
    // epoch line: "G01 2024 03 15 02 00 00" then 3x19 clock fields
    let prn: i32 = head[1..3]
        .trim()
        .parse()
        .map_err(|_| NavParseError::BadRecord("prn".into()))?;
    let y: f64 = head[4..8].trim().parse().unwrap_or(0.0);
    let (mo, d, h, mi, sec) = (
        head[9..11].trim().parse().unwrap_or(0.0),
        head[12..14].trim().parse().unwrap_or(0.0),
        head[15..17].trim().parse().unwrap_or(0.0),
        head[18..20].trim().parse().unwrap_or(0.0),
        str2num(&head[20..23]),
    );
    let toc = epoch2time(&[y, mo, d, h, mi, sec]);
    let mut data = [0.0f64; 30];
    // first line carries f0,f1,f2 in its 19-char fields after col 23
    let f0line = format!("{:<80}", head);
    for (k, fld) in fields19(&f0line[23..]).iter().enumerate().take(3) {
        data[k] = str2num(fld);
    }
    let mut idx = 3;
    for row in rows.take(7) {
        let padded = format!("{:<80}", row);
        // continuation lines: 4 leading columns then 19-char fields (RINEX 3)
        let body = &padded[4.min(padded.len())..];
        for fld in fields19(body).iter() {
            if idx >= 30 {
                break;
            }
            data[idx] = str2num(fld);
            idx += 1;
        }
    }

    let mut eph = Eph::default();
    // satellite numbering consistent with mrtk-nav satsys bands; refined in Task 8
    let sys = _sys;
    let prn = if sys == NavSys::Qzs { prn + 192 } else { prn };
    eph.sat = crate::sig::satno(sys, prn);
    if eph.sat == 0 {
        return Err(NavParseError::BadRecord(format!(
            "invalid sat {sys:?}{prn}"
        )));
    }
    eph.toc = toc;
    eph.f0 = data[0];
    eph.f1 = data[1];
    eph.f2 = data[2];
    eph.a = data[10] * data[10];
    eph.e = data[8];
    eph.i0 = data[15];
    eph.omg0 = data[13];
    eph.omg = data[17];
    eph.m0 = data[6];
    eph.deln = data[5];
    eph.omgd = data[18];
    eph.idot = data[19];
    eph.crc = data[16];
    eph.crs = data[4];
    eph.cuc = data[7];
    eph.cus = data[9];
    eph.cic = data[12];
    eph.cis = data[14];
    eph.iode = data[3] as i32;
    eph.toes = data[11];
    eph.week = data[21] as i32;
    if sys == NavSys::Cmp {
        // fidelity: decode_eph SYS_CMP — BDT week/sec -> GPST.
        // BDT epoch 2006-01-01 = GPS week 1356; BDT = GPST - 14 s
        let bdt_week_base = 1356;
        let toc_g = toc.timeadd(14.0);
        eph.toc = toc_g;
        eph.iodc = data[28] as i32; // AODC for CMP
        eph.toe = adjweek(
            Gtime::gpst(eph.week + bdt_week_base, data[11]).timeadd(14.0),
            toc_g,
        );
        eph.ttr = adjweek(
            Gtime::gpst(eph.week + bdt_week_base, data[27]).timeadd(14.0),
            toc_g,
        );
    } else {
        eph.iodc = data[26] as i32;
        eph.toe = adjweek(Gtime::gpst(eph.week, data[11]), toc);
        eph.ttr = adjweek(Gtime::gpst(eph.week, data[27]), toc);
    }
    eph.code = data[20] as i32;
    eph.svh = data[24] as i32;
    // fidelity: decode_eph — Galileo accuracy is SISA metres -> sisa index;
    // all other systems use the GPS-style URA metres -> index table
    eph.sva = if sys == NavSys::Gal {
        sisa_index(data[23])
    } else {
        uraindex(data[23])
    };
    eph.flag = data[22] as i32;
    eph.tgd[0] = data[25];
    // fidelity: decode_eph SYS_GAL — tgd[1] is BGD E5b/E1 at data[26]
    if sys == NavSys::Gal {
        eph.tgd[1] = data[26];
    }
    eph.fit = data[28];
    Ok(eph)
}

/// Read a RINEX 3.x navigation file (mixed or per-system, LNAV records).
pub fn read_rinex_nav(path: &Path) -> Result<Nav, MrtkError> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut nav = Nav::default();
    let mut lines = text.lines().peekable();
    // skip header to END OF HEADER
    let mut ver = 3.0f64;
    for line in lines.by_ref() {
        if line.contains("RINEX VERSION / TYPE") {
            ver = str2num(&line[0..9.min(line.len())]);
        }
        if line.contains("IONOSPHERIC CORR") {
            let parse12 = |j: usize| -> f64 {
                let f = &line[j.min(line.len())..(j + 12).min(line.len())];
                f.trim().replace(['D', 'd'], "E").parse().unwrap_or(0.0)
            };
            if line.starts_with("GPSA") {
                for (i, slot) in nav.ion_gps.iter_mut().take(4).enumerate() {
                    *slot = parse12(5 + i * 12);
                }
            } else if line.starts_with("GPSB") {
                for i in 0..4 {
                    let v = parse12(5 + i * 12);
                    nav.ion_gps[i + 4] = v;
                }
            }
            continue;
        }
        if line.contains("END OF HEADER") {
            break;
        }
    }
    if ver < 3.0 {
        return Err(MrtkError::Parse(format!(
            "rinex nav ver {ver} unsupported (v1 scope: 3.x)"
        )));
    }
    while let Some(line) = lines.next() {
        if line.len() < 4 {
            continue;
        }
        let c = line.chars().next().unwrap();
        let Some(sys) = sys_from_prefix(c) else {
            continue;
        };
        // record length by system: GLO/SBS/GEO use 4 lines, others 8 (fidelity: readrnxnav)
        let nlines = match sys {
            NavSys::Glo | NavSys::Sbs => 4,
            _ => 8,
        };
        let mut rec = String::new();
        rec.push_str(line);
        rec.push('\n');
        let mut got = 1;
        while got < nlines {
            match lines.next() {
                Some(l) => {
                    rec.push_str(l);
                    rec.push('\n');
                    got += 1;
                }
                None => break,
            }
        }
        if got < nlines {
            break;
        }
        // GLO/SBAS records have a different layout — v1 scope: skip them (LNAV systems only)
        if matches!(sys, NavSys::Glo | NavSys::Sbs) {
            continue;
        }
        if let Ok(eph) = parse_nav_record(sys, &rec) {
            nav.eph.push(eph);
        }
    }
    Ok(nav)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_record() -> String {
        // data[] slots follow upstream decode_eph layout: line1 carries f0,f1,f2 (0..2),
        // continuation lines carry data[3..31] in order, 4 fields per line.
        let mut data = [0.0f64; 31];
        data[3] = 95.0; // IODE
        data[4] = 100.0; // crs
        data[5] = 4.5e-9; // deln
        data[6] = 0.5; // M0
        data[7] = -2.0e-6; // cuc
        data[8] = 5.0e-3; // e
        data[9] = 3.0e-6; // cus
        data[10] = 5153.7954775; // sqrt_A
        data[11] = 259200.0; // toes
        data[12] = 3.0e-7; // cic
        data[13] = 1.2; // OMG0
        data[14] = 2.0e-7; // cis
        data[15] = 0.97; // i0
        data[16] = 100.0; // crc
        data[17] = 0.5; // omg
        data[18] = -8.0e-9; // OMGd
        data[19] = 1.0e-9; // idot
        data[20] = 0.0; // code on L2
        data[21] = 2309.0; // week
        data[22] = 0.0; // L2P flag
        data[23] = 4.0; // ura (m)
        data[24] = 0.0; // svh
        data[25] = 1.0e-8; // tgd
        data[26] = 300.0; // iodc
        data[27] = 0.0; // ttr tow
        data[28] = 4.0; // fit
        let mut s = String::new();
        s.push_str(
            "G01 2024 03 15 02 00 00  .123456789012D-04  .000000000000D+00  .000000000000D+00\n",
        );
        for line_idx in 0..7 {
            let mut line = "    ".to_string();
            for k in 0..4 {
                let idx = 3 + line_idx * 4 + k;
                line.push_str(&format!("{:19.12E}", data[idx]).replace('E', "D"));
                line = line.replace('E', "D");
            }
            line.push('\n');
            s.push_str(&line);
        }
        s
    }

    #[test]
    fn parses_gps_nav_record_with_d_exponents() {
        let rec = fixture_record();
        let eph = parse_nav_record(NavSys::Gps, &rec).unwrap();
        assert_eq!(eph.sat, 1);
        let sqrt_a = eph.a.sqrt();
        assert!((sqrt_a - 5153.7954775).abs() < 1e-4, "sqrt_a={sqrt_a}");
        assert_eq!(eph.week, 2309);
        assert!((eph.toes - 259200.0).abs() < 1e-6);
    }

    #[test]
    fn mixed_exponent_and_blank_padding_no_panic() {
        let mut rec = fixture_record();
        rec = rec.replace('D', "d");
        rec = rec.replace(" .123456789012d-04", "                   ");
        let eph = parse_nav_record(NavSys::Gps, &rec).unwrap();
        assert_eq!(eph.f0, 0.0); // blank becomes 0.0 exactly
        assert_eq!(eph.sat, 1);
    }
}
