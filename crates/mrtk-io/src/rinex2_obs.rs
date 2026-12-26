//! RINEX 2.x observation file reading (GPS-focused legacy format).
//! fidelity: mrtk_rinex.c RINEX 2 branch semantics — obs type table maps
//! L1/C1/P1/L2/P2/D1/D2/S1/S2 onto canonical slots; blank fields are 0.0.

use crate::rinex_obs::Obs;
use crate::sig::satno;
use crate::NavSys;
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_core::MrtkError;
use std::path::Path;

/// convert a RINEX 2 observation type to the RINEX 3 three-character form.
/// fidelity: mrtk_rinex.c convcode. `ver` is the upstream integer scaling
/// (2.10 -> 210, 2.12 -> 212); systems use the canonical upstream bit values.
fn convcode(ver: i32, sysbits: u32, label: &str) -> Option<[u8; 3]> {
    use crate::sigplan::{SYS_CMP, SYS_GAL, SYS_GLO, SYS_GPS, SYS_QZS, SYS_SBS};
    let b = label.as_bytes();
    if b.len() < 2 {
        return None;
    }
    let out = |band: u8, attr: u8| Some([b[0], band, attr]);
    let cout = |band: u8, attr: u8| Some([b'C', band, attr]);
    if label == "P1" {
        if sysbits & SYS_GPS != 0 {
            return cout(b'1', b'W');
        }
        if sysbits & SYS_GLO != 0 {
            return cout(b'1', b'P');
        }
        return None;
    }
    if label == "P2" {
        if sysbits & SYS_GPS != 0 {
            return cout(b'2', b'W');
        }
        if sysbits & SYS_GLO != 0 {
            return cout(b'2', b'P');
        }
        return None;
    }
    if label == "C1" {
        if ver >= 212 {
            return None;
        }
        if sysbits & (SYS_GPS | SYS_GLO | SYS_QZS | SYS_SBS) != 0 {
            return out(b'1', b'C');
        }
        if sysbits & SYS_GAL != 0 {
            return out(b'1', b'X');
        }
        return None;
    }
    if label == "C2" {
        if sysbits & SYS_GPS != 0 {
            return if ver >= 212 {
                out(b'2', b'W')
            } else {
                out(b'2', b'X')
            };
        }
        if sysbits & SYS_GLO != 0 {
            return out(b'2', b'C');
        }
        if sysbits & (SYS_QZS | SYS_CMP) != 0 {
            return out(b'2', b'X');
        }
        return None;
    }
    if (ver as f64) >= 2.12
        && b[1] == b'A'
        && sysbits & (SYS_GPS | SYS_GLO | SYS_QZS | SYS_SBS) != 0
    {
        return out(b'1', b'C');
    }
    if (ver as f64) >= 2.12 && b[1] == b'B' && sysbits & (SYS_GPS | SYS_QZS) != 0 {
        return out(b'1', b'X');
    }
    if (ver as f64) >= 2.12 && b[1] == b'C' && sysbits & (SYS_GPS | SYS_QZS) != 0 {
        return out(b'2', b'X');
    }
    if (ver as f64) >= 2.12 && b[1] == b'D' && sysbits & SYS_GLO != 0 {
        return out(b'2', b'C');
    }
    if b[1] == b'1' {
        if (ver as f64) >= 2.12 {
            if sysbits & SYS_GPS != 0 {
                return out(b'1', b'W');
            }
            if sysbits & SYS_GLO != 0 {
                return out(b'1', b'P');
            }
            if sysbits & SYS_GAL != 0 {
                return out(b'1', b'X');
            }
            if sysbits & SYS_CMP != 0 {
                return out(b'2', b'X');
            }
        } else {
            if sysbits & (SYS_GPS | SYS_GLO | SYS_QZS | SYS_SBS) != 0 {
                return out(b'1', b'C');
            }
            if sysbits & SYS_GAL != 0 {
                return out(b'1', b'X');
            }
        }
        return None;
    }
    if b[1] == b'2' {
        if sysbits & SYS_GPS != 0 {
            return out(b'2', b'W');
        }
        if sysbits & SYS_GLO != 0 {
            return out(b'2', b'P');
        }
        if sysbits & (SYS_QZS | SYS_CMP) != 0 {
            return out(b'2', b'X');
        }
        return None;
    }
    if b[1] == b'5' && sysbits & (SYS_GPS | SYS_GAL | SYS_QZS | SYS_SBS) != 0 {
        return out(b'5', b'X');
    }
    if b[1] == b'6' && sysbits & (SYS_GAL | SYS_QZS | SYS_CMP) != 0 {
        return out(b'6', b'X');
    }
    if b[1] == b'7' && sysbits & (SYS_GAL | SYS_CMP) != 0 {
        return out(b'7', b'X');
    }
    if b[1] == b'8' && sysbits & SYS_GAL != 0 {
        return out(b'8', b'X');
    }
    None
}

fn navsys_bits(sys: NavSys) -> u32 {
    use crate::sigplan::{SYS_CMP, SYS_GAL, SYS_GLO, SYS_GPS, SYS_IRN, SYS_QZS, SYS_SBS};
    match sys {
        NavSys::Gps => SYS_GPS,
        NavSys::Glo => SYS_GLO,
        NavSys::Gal => SYS_GAL,
        NavSys::Qzs => SYS_QZS,
        NavSys::Sbs => SYS_SBS,
        NavSys::Cmp => SYS_CMP,
        NavSys::Irn => SYS_IRN,
    }
}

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
    let ver = text
        .lines()
        .find(|l| l.contains("RINEX VERSION / TYPE"))
        .and_then(|l| l[..9.min(l.len())].trim().parse::<f64>().ok())
        .map(|v| (v * 100.0 + 0.5) as i32)
        .unwrap_or(0);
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
                        obs.lli[slot] = lli & 3;
                    }
                    // fidelity: upstream obsd_t stores Doppler as float even
                    // though phase/pseudorange are double.
                    b'D' => obs.d[slot] = (val as f32) as f64,
                    b'S' => {
                        let _ = ss;
                        obs.snr[slot] = crate::rinex_obs::obsd_snr_dbhz(val);
                    }
                    _ => {}
                }
                if let Some((sys, _prn)) = crate::sig::satno2sysprn(obs.sat) {
                    if let Some(conv) = convcode(ver, navsys_bits(sys), tlabel) {
                        obs.code[slot] = ((conv[1] as u16) << 8) | conv[2] as u16;
                    }
                }
            }
            out.push(obs);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{convcode, read_rinex2_obs_str};
    use crate::sigplan::SYS_GPS;

    #[test]
    fn doppler_snr_and_lli_use_upstream_storage_resolution() {
        let mut record = String::new();
        for (value, lli) in [
            (22345678.123, 0),
            (123456.7893, 7),
            (-123.12345, 0),
            (45.1234, 0),
        ] {
            record.push_str(&format!("{:14.5}{} ", value, lli));
        }
        record.push('\n');
        let file = format!(
            "{}{}",
            concat!(
                "     2.10           OBSERVATION DATA    G (GPS)             RINEX VERSION / TYPE\n",
                "     4    C1    L1    D1    S1                            # / TYPES OF OBSERV\n",
                "                                                            END OF HEADER\n",
                " 05  4  2  0  0  0.0000000  0  1G 1\n"
            ),
            record
        );
        let obs = read_rinex2_obs_str(&file).unwrap();
        assert_eq!(obs.len(), 1);
        assert_eq!(obs[0].d[0], (-123.12345f32) as f64);
        assert_ne!(obs[0].d[0], -123.12345f64);
        assert_eq!(obs[0].snr[0], 45.123);
        assert_eq!(obs[0].lli[0], 3);
    }

    #[test]
    fn convcode_mirrors_upstream_scaled_version_comparison() {
        /* upstream convcode receives ver as scaled integer (210 for RINEX
        2.10) but compares it with decimal 2.12 in the generic branches. That
        upstream quirk makes ordinary RINEX 2.10 L1/L2 phase labels use the
        P(Y)-era W attribute even though C1 remains the special C1C case. */
        assert_eq!(convcode(210, SYS_GPS, "L1"), Some(*b"L1W"));
        assert_eq!(convcode(210, SYS_GPS, "C1"), Some(*b"C1C"));
        assert_eq!(convcode(210, SYS_GPS, "L2"), Some(*b"L2W"));
        assert_eq!(convcode(210, SYS_GPS, "P2"), Some(*b"C2W"));
    }

    #[test]
    fn convcode_matches_b9bf_exhaustive_type_matrix() {
        /* upstream oracle generated by compiling b9bf mrtk_rinex.c convcode
        over ver={0,200,210,211,212,299}, canonical system bits, and C/L/D/S/X
        labels with frequency/code suffixes {1,2,5,6,7,8,A,B,C,D}. */
        let oracle = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/rinex2_convcode_b9bf_oracle.txt"
        ))
        .unwrap();
        for line in oracle.lines() {
            let open = line.rfind('[').unwrap();
            let close = line.rfind(']').unwrap();
            let want = &line[open + 1..close];
            let head: Vec<&str> = line[..open].split_whitespace().collect();
            let ver: i32 = head[0].parse().unwrap();
            let sys: u32 = head[1].parse().unwrap();
            let label = head[2];
            let got = convcode(ver, sys, label)
                .map(|c| String::from_utf8_lossy(&c).into_owned())
                .unwrap_or_else(|| "   ".to_string());
            assert_eq!(got, want, "ver={ver} sys={sys} label={label}");
        }
    }
}
