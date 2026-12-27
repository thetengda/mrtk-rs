//! RINEX 3 navigation file reading.
//! fidelity: src/data/mrtk_rinex.c decode_eph/decode_geph/decode_seph + str2num + adjweek
//! (MRTKLIB develop @ b9bf8206)

use mrtk_core::time::{epoch2time, Gtime};
use mrtk_core::MrtkError;
use mrtk_nav::eph::Seph;
use mrtk_nav::satpos::NavSys;
use mrtk_nav::{Eph, Geph, Nav};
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
// -----------------------------------------------------------------------------
/// parse a GLONASS 4-line nav record. fidelity: decode_geph — Toc rounded to 15min in UTC,
/// Tof adjusted to the same day, km→m conversion, negative freq channel unwrap
pub fn parse_geph_record(lines: &str) -> Result<Geph, NavParseError> {
    let mut rows = lines.lines();
    let head = rows
        .next()
        .ok_or_else(|| NavParseError::BadRecord("empty".into()))?;
    if head.len() < 23 {
        return Err(NavParseError::BadRecord("short header".into()));
    }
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
    // RINEX GLO epochs are UTC — convert to GPST for storage (fidelity: utc2gpst(toc))
    let toc_utc = epoch2time(&[y, mo, d, h, mi, sec]);
    let mut data = [0.0f64; 19];
    let f0line = format!("{:<80}", head);
    for (k, fld) in fields19(&f0line[23..]).iter().enumerate().take(3) {
        data[k] = str2num(fld);
    }
    // fidelity: rinex 3.05 GLO — optional 4th BROADCAST ORBIT-4 row parsed when present
    for (ri, row) in rows.take(4).enumerate() {
        let rl = format!("{:<80}", row);
        // continuation lines indent 4 spaces before the 19-char fields
        for (k, fld) in fields19(&rl[4..]).iter().enumerate().take(4) {
            if 3 + ri * 4 + k < 19 {
                data[3 + ri * 4 + k] = str2num(fld);
            }
        }
    }
    // fidelity: decode_geph time handling — round toc to 15 min in UTC frame,
    // time-of-frame from data[2] in UTC, adjusted onto the toc day
    let (week, tow) = {
        let g = toc_utc.utc2gpst();
        g.time2gpst()
    };
    let toc15 = Gtime::gpst(week, ((tow + 450.0) / 900.0).floor() * 900.0);
    let dow = (tow / 86400.0).floor();
    let tod = data[2] % 86400.0;
    let mut tof = Gtime::gpst(week, tod + dow * 86400.0);
    // adjday: shift by whole days until within half a day of toc15
    while tof.timediff(&toc15) > 43200.0 {
        tof = tof.timeadd(-86400.0);
    }
    while tof.timediff(&toc15) < -43200.0 {
        tof = tof.timeadd(86400.0);
    }
    let sat = crate::sig::satno(NavSys::Glo, prn);
    let mut frq = data[10] as i32;
    if frq > 128 {
        frq -= 256;
    }
    Ok(Geph {
        sat,
        iode: ((tow + 10800.0) % 86400.0 / 900.0 + 0.5) as i32,
        frq,
        // fidelity: decode_geph n>=19 — extended svh bit1-or, flags/sva from orbit-4 row
        svh: data[6] as i32 | ((data[18] as i32) << 1),
        sva: data[17] as i32,
        flags: data[15] as i32,
        age: data[14] as i32,
        toe: toc15.utc2gpst(),
        tof: tof.utc2gpst(),
        pos: [data[3] * 1e3, data[7] * 1e3, data[11] * 1e3],
        vel: [data[4] * 1e3, data[8] * 1e3, data[12] * 1e3],
        acc: [data[5] * 1e3, data[9] * 1e3, data[13] * 1e3],
        taun: -data[0],
        gamn: data[1],
        dtaun: 0.0,
    })
}

/// Parse one RINEX 3 SBAS navigation record. fidelity: decode_seph — positions,
/// velocities and accelerations are stored in metres after km-input scaling;
/// `tof` is week-adjusted against the record epoch and `sva` uses uraindex.
pub fn parse_seph_record(lines: &str) -> Result<Seph, NavParseError> {
    let mut rows = lines.lines();
    let head = rows
        .next()
        .ok_or_else(|| NavParseError::BadRecord("empty".into()))?;
    if head.len() < 23 {
        return Err(NavParseError::BadRecord("short header".into()));
    }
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
    let mut data = [0.0f64; 14];
    let f0line = format!("{:<80}", head);
    for (k, fld) in fields19(&f0line[23..]).iter().enumerate().take(3) {
        data[k] = str2num(fld);
    }
    for (ri, row) in rows.take(3).enumerate() {
        let rl = format!("{:<80}", row);
        for (k, fld) in fields19(&rl[4..]).iter().enumerate().take(4) {
            if 3 + ri * 4 + k < 14 {
                data[3 + ri * 4 + k] = str2num(fld);
            }
        }
    }
    // RINEX3 SBAS ids omit the +100 PRN offset, as in observation satellite ids.
    let sat = crate::sig::satno(NavSys::Sbs, prn + 100);
    if sat == 0 {
        return Err(NavParseError::BadRecord("sat".into()));
    }
    let (week, _) = toc.time2gpst();
    let tof = adjweek(Gtime::gpst(week, data[2]), toc);
    Ok(Seph {
        sat,
        t0: toc,
        tof,
        sva: uraindex(data[10]),
        svh: data[6] as i32,
        pos: [data[3] * 1e3, data[7] * 1e3, data[11] * 1e3],
        vel: [data[4] * 1e3, data[8] * 1e3, data[12] * 1e3],
        acc: [data[5] * 1e3, data[9] * 1e3, data[13] * 1e3],
        af0: data[0],
        af1: data[1],
    })
}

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
    // fidelity: decode_eph — Galileo tgd[1] is BGD E5b/E1 and BDS tgd[1]
    // is TGD2 B2/B3, both at data[26].
    if sys == NavSys::Gal || sys == NavSys::Cmp {
        eph.tgd[1] = data[26];
    }
    eph.fit = data[28];
    Ok(eph)
}

/// Read a RINEX 3.x navigation file (mixed or per-system records).
pub fn read_rinex_nav(path: &Path) -> Result<Nav, MrtkError> {
    let bytes = crate::read_file_maybe_gz(path)?;
    read_rinex_nav_str(&String::from_utf8_lossy(&bytes))
}

/// Read RINEX 3.x navigation text. fidelity: the same record parser as
/// read_rinex_nav, exposed for stream-like consumers that already hold bytes.
pub fn read_rinex_nav_str(text: &str) -> Result<Nav, MrtkError> {
    let mut nav = Nav::default();
    let mut lines = text.lines().peekable();
    // skip header to END OF HEADER
    let mut ver = 3.0f64;
    for line in lines.by_ref() {
        if line.contains("RINEX VERSION / TYPE") {
            ver = str2num(&line[0..9.min(line.len())]);
        }
        if line.contains("ION ALPHA") || line.contains("ION BETA") {
            // fidelity: decode_navh opt ver.2 — four 12-char fields from col 2
            let padded = format!("{:<60}", line);
            let upper = line.contains("ION BETA");
            for i in 0..4 {
                let j = 2 + i * 12;
                let v = str2num(&padded[j..(j + 12).min(padded.len())]);
                let idx = if upper { i + 4 } else { i };
                nav.ion_gps[idx] = v;
            }
            continue;
        }
        if line.contains("DELTA-UTC: A0,A1,T,W") {
            // fidelity: decode_navh opt ver.2 — A0/A1 19-char from col 3, then
            // T/W 9-char fields
            let padded = format!("{:<60}", line);
            let at = |j: usize, w: usize| str2num(&padded[j..(j + w).min(padded.len())]);
            nav.utc_gps[0] = at(3, 19);
            nav.utc_gps[1] = at(22, 19);
            nav.utc_gps[2] = at(41, 9);
            nav.utc_gps[3] = at(50, 9);
            continue;
        }
        if line.contains("IONOSPHERIC CORR") {
            // fidelity: decode_navh opt ver.3 — fixed columns 5+12i, width 12
            let parse12 = |j: usize| -> f64 {
                let padded = format!("{:<60}", line);
                str2num(&padded[j..(j + 12).min(padded.len())])
            };
            let (target, upper): (&mut [f64], bool) = if line.starts_with("GPSA") {
                (&mut nav.ion_gps, false)
            } else if line.starts_with("GPSB") {
                (&mut nav.ion_gps, true)
            } else if line.starts_with("GAL") {
                (&mut nav.ion_gal, false)
            } else if line.starts_with("QZSA") {
                (&mut nav.ion_qzs, false)
            } else if line.starts_with("QZSB") {
                (&mut nav.ion_qzs, true)
            } else if line.starts_with("BDSA") {
                (&mut nav.ion_cmp, false)
            } else if line.starts_with("BDSB") {
                (&mut nav.ion_cmp, true)
            } else if line.starts_with("IRNA") {
                (&mut nav.ion_irn, false)
            } else if line.starts_with("IRNB") {
                (&mut nav.ion_irn, true)
            } else {
                continue;
            };
            for i in 0..4 {
                let v = parse12(5 + i * 12);
                let idx = if upper { i + 4 } else { i };
                if idx < target.len() {
                    target[idx] = v;
                }
            }
            continue;
        }
        if line.contains("TIME SYSTEM CORR") {
            // fidelity: decode_navh TIME SYSTEM CORR — columns 5(17),22(16),38(7),45(5)
            let padded = format!("{:<60}", line);
            let at = |j: usize, w: usize| str2num(&padded[j..(j + w).min(padded.len())]);
            let parse4 = |utc: &mut [f64]| {
                utc[0] = at(5, 17);
                utc[1] = at(22, 16);
                utc[2] = at(38, 7);
                utc[3] = at(45, 5);
            };
            if line.starts_with("GPUT") {
                parse4(&mut nav.utc_gps);
            } else if line.starts_with("GLUT") {
                nav.utc_glo[0] = -at(5, 17); // tau_C negated on input
            } else if line.starts_with("GLGP") {
                nav.utc_glo[1] = at(5, 17);
            } else if line.starts_with("GAUT") {
                parse4(&mut nav.utc_gal);
            } else if line.starts_with("QZUT") {
                parse4(&mut nav.utc_qzs);
            } else if line.starts_with("BDUT") {
                parse4(&mut nav.utc_cmp);
            } else if line.starts_with("SBUT") {
                nav.utc_sbs[0] = at(5, 17);
                nav.utc_sbs[1] = at(22, 16);
                nav.utc_sbs[2] = at(38, 7);
                nav.utc_sbs[3] = at(45, 5);
            } else if line.starts_with("IRUT") {
                parse4(&mut nav.utc_irn);
                nav.utc_irn[8] = 0.0; // A2
            }
            continue;
        }
        if line.contains("LEAP SECONDS") {
            // fidelity: decode_navh opt ver.3 LEAP SECONDS — columns 0/6/12/18 width 6
            let padded = format!("{:<60}", line);
            let at = |j: usize| str2num(&padded[j..(j + 6).min(padded.len())]);
            nav.utc_gps[4] = at(0);
            nav.utc_gps[7] = at(6);
            nav.utc_gps[5] = at(12);
            nav.utc_gps[6] = at(18);
            continue;
        }
        if line.contains("END OF HEADER") {
            break;
        }
    }
    if ver < 3.0 {
        return Err(MrtkError::Parse(format!(
            "rinex nav ver {ver} unsupported (this parser starts at RINEX 3)"
        )));
    }
    if ver >= 4.0 {
        read_rnx4_body(&mut lines, &mut nav);
        return Ok(nav);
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
        // rinex 3.05: GLO records may carry a 4th continuation row — consume it when the
        // next line is whitespace-led continuation content rather than a system record
        if matches!(sys, NavSys::Glo) {
            if let Some(peek) = lines.peek() {
                let continuation = !peek.is_empty()
                    && peek.as_bytes()[0].is_ascii_whitespace()
                    && peek.chars().any(|c| c.is_ascii_digit());
                if continuation {
                    rec.push_str(lines.next().unwrap());
                    rec.push('\n');
                }
            }
        }
        if matches!(sys, NavSys::Sbs) {
            if let Ok(seph) = parse_seph_record(&rec) {
                nav.seph.push(seph);
            }
            continue;
        }
        if matches!(sys, NavSys::Glo) {
            if let Ok(geph) = parse_geph_record(&rec) {
                nav.geph.push(geph);
            }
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

#[cfg(test)]
mod geph_tests {
    use super::*;

    #[test]
    fn real_brdm_geph_parse() {
        let path = std::path::Path::new("/home/ubuntu/pppwork/BRDM00DLR_S_20261210000_01D_MN.rnx");
        if !path.exists() {
            return;
        }
        let nav = read_rinex_nav(path).unwrap();
        assert!(!nav.geph.is_empty(), "no GLONASS ephemeris parsed");
        let g = &nav.geph[0];
        eprintln!(
            "geph sat{} frq={} pos={:.1} {:.1} {:.1} svh={}",
            g.sat, g.frq, g.pos[0], g.pos[1], g.pos[2], g.svh
        );
        // position magnitude should be orbital radius ~25.5e6 m
        let r = (g.pos[0].powi(2) + g.pos[1].powi(2) + g.pos[2].powi(2)).sqrt();
        assert!(r > 2.4e7 && r < 2.7e7, "orbit radius {r}");
        // velocity magnitude ~3-4 km/s
        let v = (g.vel[0].powi(2) + g.vel[1].powi(2) + g.vel[2].powi(2)).sqrt();
        assert!(v > 2500.0 && v < 4500.0, "orbital speed {v}");
    }
}

// BDT conversion helpers — fidelity: mrtk_time.c bdt0 = 2006-01-01 epoch with its
// own week numbering; the time SCALE is GPST-14s but week counts from bdt0
fn bdt0_time() -> Gtime {
    epoch2time(&[2006.0, 1.0, 1.0, 0.0, 0.0, 0.0])
}
fn bdt2time(week: i32, tow: f64) -> Gtime {
    let t0 = bdt0_time();
    let tow = if !(-1e9..=1e9).contains(&tow) {
        0.0
    } else {
        tow
    };
    let isec = tow as i64;
    Gtime {
        sec: t0.sec + 86400 * 7 * week as i64 + isec,
        frac: tow - isec as f64,
    }
}
fn bdt2gpst(t: Gtime) -> Gtime {
    t.timeadd(14.0)
}
/// returns (tow_in_bdt_week, bdt_week) — fidelity: time2bdt
fn time2bdt(t: Gtime) -> (f64, i32) {
    let t0 = bdt0_time();
    let sec = t.sec - t0.sec;
    let w = (sec / (86400 * 7)) as i32;
    ((sec - w as i64 * 86400 * 7) as f64 + t.frac, w)
}
fn gpst2time(week: i32, tow: f64) -> Gtime {
    Gtime::gpst(week, tow)
}

// ─── RINEX 4 navigation ─────────────────────────────────────────────────────
// fidelity: readrnxnavb v4 path — `>` marker lines select the record type
// (v4type), orbit counts follow the type, CNAV-family decoders below.

/// v4type of a marker line — fidelity: the strncmp chain in readrnxnavb
fn v4_marker_type(line: &str) -> i32 {
    if !line.starts_with('>') {
        return -1;
    }
    // normalize the system columns to xx as upstream does (buff[7]=buff[8]='x')
    let mut b: Vec<u8> = line.as_bytes().to_vec();
    if b.len() > 8 {
        b[7] = b'x';
        b[8] = b'x';
    }
    let s = String::from_utf8_lossy(&b);
    let body = if s.len() >= 14 { &s[2..14] } else { return 0 };
    match body {
        "EPH Gxx LNAV" => 1,
        "EPH Sxx SBAS" => 11,
        "EPH Rxx FDMA" => 21,
        "EPH Exx INAV" => 31,
        "EPH Exx FNAV" => 32,
        "EPH Jxx LNAV" => 41,
        "EPH Gxx CNAV" => 2,
        "EPH Gxx CNV2" => 3,
        "EPH Jxx CNAV" => 42,
        "EPH Jxx CNV2" => 43,
        "EPH Cxx D1  " => 51,
        "EPH Cxx D2  " => 52,
        "EPH Cxx CNV1" => 53,
        "EPH Cxx CNV2" => 54,
        "EPH Cxx CNV3" => 55,
        "EPH Ixx LNAV" => 61,
        "STO Gxx LNAV" => 101,
        "STO Rxx FDMA" => 121,
        "STO Exx IFNV" => 131,
        "STO Jxx LNAV" => 141,
        "STO Cxx D1D2" => 151,
        "STO Ixx LNAV" => 161,
        "STO Gxx CNVX" => 102,
        "STO Jxx CNVX" => 142,
        "STO Cxx CNVX" => 152,
        "ION Gxx LNAV" => 301,
        "ION Exx IFNV" => 331,
        "ION Jxx LNAV" => 341,
        "ION Cxx D1D2" => 351,
        "ION Ixx LNAV" => 361,
        "ION Gxx CNVX" => 302,
        "ION Jxx CNVX" => 342,
        "ION Cxx CNVX" => 352,
        _ => 0,
    }
}

/// system of a v4type EPH marker — fidelity: the v4type/sys correspondence table
fn v4_sys(v4type: i32) -> Option<NavSys> {
    match v4type {
        1..=3 => Some(NavSys::Gps),
        11 => Some(NavSys::Sbs),
        21 => Some(NavSys::Glo),
        31 | 32 => Some(NavSys::Gal),
        41..=43 => Some(NavSys::Qzs),
        51..=55 => Some(NavSys::Cmp),
        61 => Some(NavSys::Irn),
        _ => None,
    }
}

/// data-field count of an EPH record by v4type — fidelity: ndata_eph selection
fn v4_eph_ndata(v4type: i32) -> usize {
    if v4type == 2 || v4type == 42 || v4type == 55 {
        35 // 8 orbits (GPS/QZSS CNAV, BDS CNV3)
    } else if v4type == 3 || v4type == 43 || v4type == 53 || v4type == 54 {
        39 // 9 orbits (GPS/QZSS CNV2, BDS CNV1/2)
    } else {
        31 // 7 orbits (LNAV/INAV/FNAV/D1/D2)
    }
}

/// fidelity: decode_eph_cnav — GPS/QZSS CNAV(type1)/CNV2(type2) record layout
#[allow(clippy::field_reassign_with_default)]
fn decode_eph_cnav(sat: i32, toc: Gtime, data: &[f64], v4type: i32) -> Eph {
    let mut eph = Eph::default();
    eph.sat = sat;
    eph.toc = toc;
    eph.f0 = data[0];
    eph.f1 = data[1];
    eph.f2 = data[2];
    eph.adot = data[3]; // A_DOT (CNAV-specific)
    eph.crs = data[4];
    eph.deln = data[5];
    eph.m0 = data[6];
    eph.cuc = data[7];
    eph.e = data[8];
    eph.cus = data[9];
    eph.a = data[10] * data[10];
    eph.toes = data[11]; // t_op
    eph.cic = data[12];
    eph.omg0 = data[13];
    eph.cis = data[14];
    eph.i0 = data[15];
    eph.crc = data[16];
    eph.omg = data[17];
    eph.omgd = data[18];
    eph.idot = data[19];
    eph.ndot = data[20]; // Delta_n0_dot
    eph.sva = data[23] as i32; // URAI_ED
    eph.svh = data[24] as i32;
    eph.tgd[0] = data[25]; // TGD
    eph.tgd[1] = data[27]; // ISC_L1CA
    eph.tgd[2] = data[28]; // ISC_L2C
    eph.tgd[3] = data[29]; // ISC_L5I5
    eph.tgd[4] = data[30]; // ISC_L5Q5
    if v4type == 2 || v4type == 42 {
        // CNAV: 8 orbits
        eph.ttr = adjweek(gpst2time(data[32] as i32, data[31]), toc);
        eph.week = data[32] as i32; // wn_op
        eph.type_ = 1; // CNAV
    } else {
        // CNV2: 9 orbits
        eph.tgd[5] = data[31]; // ISC_L1Cd
        eph.ttr = adjweek(gpst2time(data[36] as i32, data[35]), toc);
        eph.week = data[36] as i32;
        eph.type_ = 2; // CNV2
    }
    eph.toe = adjweek(gpst2time(eph.week, eph.toes), toc);
    // no traditional IODE: pseudo-IODE from toes for dedup (sat+iode+type unique)
    eph.iode = (eph.toes as i32 / 300) % 256;
    eph.iodc = eph.iode;
    eph.fit = 0.0;
    eph
}

/// fidelity: decode_eph_bds_cnav — BDS CNV1(type2)/CNV2(type3)/CNV3(type4);
/// no week field: derived from Toc, times converted BDT→GPST
#[allow(clippy::field_reassign_with_default)]
fn decode_eph_bds_cnav(sat: i32, toc: Gtime, data: &[f64], v4type: i32) -> Eph {
    let mut eph = Eph::default();
    eph.sat = sat;
    eph.toc = bdt2gpst(toc);
    eph.f0 = data[0];
    eph.f1 = data[1];
    eph.f2 = data[2];
    eph.adot = data[3];
    eph.crs = data[4];
    eph.deln = data[5];
    eph.m0 = data[6];
    eph.cuc = data[7];
    eph.e = data[8];
    eph.cus = data[9];
    eph.a = data[10] * data[10];
    eph.toes = data[11]; // ToE in BDT
    eph.cic = data[12];
    eph.omg0 = data[13];
    eph.cis = data[14];
    eph.i0 = data[15];
    eph.crc = data[16];
    eph.omg = data[17];
    eph.omgd = data[18];
    eph.idot = data[19];
    eph.ndot = data[20];
    let (_, bdt_week) = time2bdt(toc);
    if v4type == 55 {
        // CNV3 (Table A24): 8 orbits
        eph.sva = data[27] as i32; // SISMAI
        eph.svh = data[28] as i32; // Health
        eph.tgd[1] = data[30]; // TGD_B2bI
        eph.week = bdt_week;
        eph.ttr = bdt2gpst(bdt2time(bdt_week, data[31])); // t_tm
        eph.iode = (eph.toes as i32 / 300) % 256;
        eph.iodc = eph.iode;
        eph.type_ = 4; // CNAV-3
    } else {
        // CNV1 (A22)/CNV2 (A23): 9 orbits
        eph.sva = data[31] as i32; // SISMAI
        eph.svh = data[32] as i32;
        eph.tgd[2] = data[29]; // TGD_B1Cp
        eph.tgd[3] = data[30]; // TGD_B2ap
        if v4type == 53 {
            eph.tgd[4] = data[27]; // ISC_B1Cd (CNV1)
        } else {
            eph.tgd[5] = data[28]; // ISC_B2ad (CNV2)
        }
        eph.iodc = data[34] as i32;
        eph.week = bdt_week;
        eph.ttr = bdt2gpst(bdt2time(bdt_week, data[35]));
        eph.iode = data[38] as i32; // explicit IODE
        eph.type_ = if v4type == 53 { 2 } else { 3 }; // CNAV-1 or CNAV-2
    }
    eph.toe = adjweek(bdt2gpst(bdt2time(eph.week, eph.toes)), eph.toc);
    eph.ttr = adjweek(eph.ttr, eph.toc);
    eph
}

/// fidelity: readrnxnavb v4 state machine — marker lines select v4type; EPH
/// records accumulate orbit fields until the type's count, then decode.
/// STO/ION records are consumed for state-machine correctness (typed data is
/// skipped — upstream stores UTC/iono parameters into nav but no consumer of
/// this crate reads them yet).
fn read_rnx4_body<'a, I: Iterator<Item = &'a str>>(
    lines: &mut std::iter::Peekable<I>,
    nav: &mut Nav,
) {
    let mut v4type = 0i32;
    // EPH accumulation state
    let mut i = 0usize;
    let mut data = [0.0f64; 64];
    let mut sat = 0i32;
    let mut sys_opt: Option<NavSys> = None;
    let mut toc = Gtime::default();
    let mut eph_v4type = 0i32;
    let mut rec_text = String::new();
    // STO consumption state: first line carries the type id, second the data
    let mut sto_first = true;
    for line in lines.by_ref() {
        if line.starts_with('>') {
            v4type = v4_marker_type(line);
            sto_first = true;
            continue;
        }
        if v4type == 0 {
            continue;
        }
        if (100..200).contains(&v4type) {
            // STO: two lines per record — fidelity: first carries the type, second data
            sto_first = !sto_first;
            continue;
        }
        if (300..400).contains(&v4type) {
            // ION records: consumed without storing (see note above)
            continue;
        }
        if v4type >= 100 {
            continue;
        }
        // EPH record — accumulate flat fields AND the raw text: the CNAV-family
        // decoders read the flat array, LNAV/INAV/FNAV/D1 records reuse the verified
        // v3 text parser (identical body layout, fidelity: readrnxnavb)
        if i == 0 {
            eph_v4type = v4type;
            sys_opt = v4_sys(v4type);
            let padded = format!("{:<80}", line);
            let id = &padded[0..3];
            let Some(sys) = sys_opt else {
                v4type = 0;
                continue;
            };
            sat = sat_from_id(id, sys);
            if sat == 0 {
                continue;
            }
            rec_text = format!(
                "{}
",
                line
            );
            let ep = parse_epoch19(&padded[4..23]);
            toc = epoch2time(&ep);
            for (k, fld) in fields19(&padded[23..]).iter().enumerate() {
                if k >= 3 {
                    break;
                }
                data[i] = str2num(fld);
                i += 1;
            }
        } else {
            rec_text.push_str(line);
            rec_text.push('\n');
            let padded = format!("{:<80}", line);
            for fld in fields19(&padded[4.min(padded.len())..]).iter() {
                if i >= 64 {
                    break;
                }
                data[i] = str2num(fld);
                i += 1;
            }
        }
        let ndata = v4_eph_ndata(eph_v4type);
        if i >= ndata {
            let sys = sys_opt.unwrap();
            match eph_v4type {
                2 | 42 | 3 | 43 => {
                    let eph = decode_eph_cnav(sat, toc, &data, eph_v4type);
                    nav.eph.push(eph);
                }
                53..=55 => {
                    let eph = decode_eph_bds_cnav(sat, toc, &data, eph_v4type);
                    nav.eph.push(eph);
                }
                21 | 11 => {}
                _ => {
                    if let Ok(eph) = parse_nav_record(sys, &rec_text) {
                        nav.eph.push(eph);
                    }
                }
            }
            i = 0;
            data = [0.0; 64];
            rec_text.clear();
        }
    }
}

/// sat number from a v4 sat id (e.g. "G05") — fidelity: satid2no path for v4 records
fn sat_from_id(id: &str, sys: NavSys) -> i32 {
    let prn: i32 = id[1..3].trim().parse().unwrap_or(0);
    if prn <= 0 {
        return 0;
    }
    let prn = if sys == NavSys::Qzs { prn + 192 } else { prn };
    crate::sig::satno(sys, prn)
}

fn parse_epoch19(s: &str) -> [f64; 6] {
    // whitespace-separated y/m/d/h/m/s — the rinex epoch columns
    let v: Vec<f64> = s
        .split_whitespace()
        .map(|x| x.parse().unwrap_or(0.0))
        .collect();
    let mut ep = [0.0; 6];
    for (i, x) in v.iter().take(6).enumerate() {
        ep[i] = *x;
    }
    ep
}
