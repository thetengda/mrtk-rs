//! RINEX 2.x navigation file reading (GPS LNAV, D-exponent format).
//! fidelity: mrtk_rinex.c decode_eph for RINEX 2 — same 8-line record layout,
//! two-digit year, no system prefix (GPS implied).

use crate::sig::satno;
use crate::NavSys;
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_core::MrtkError;
use mrtk_nav::eph::{Eph, Nav};
use std::path::Path;

fn str2num(s: &str) -> f64 {
    s.trim().replace(['D', 'd'], "E").parse().unwrap_or(0.0)
}

fn fields19(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut j = 0;
    while j + 19 <= body.len() + 1 && j < body.len() {
        let end = (j + 19).min(body.len());
        out.push(body[j..end].to_string());
        j += 19;
    }
    out
}

/// decode one 8-line GPS LNAV record. fidelity: decode_eph RINEX 2 branch
#[allow(clippy::field_reassign_with_default)]
fn decode2(
    head: &str,
    rows: &mut dyn Iterator<Item = String>,
) -> Result<Eph, crate::rinex_nav::NavParseError> {
    let padded = format!("{:<80}", head);
    let prn: i32 = padded[0..2].trim().parse().unwrap_or(0);
    let y2: i32 = padded[3..5].trim().parse().unwrap_or(0);
    let year = if y2 >= 80 { 1900 + y2 } else { 2000 + y2 } as f64;
    let ep = [
        year,
        padded[6..8].trim().parse().unwrap_or(0.0),
        padded[9..11].trim().parse().unwrap_or(0.0),
        padded[12..14].trim().parse().unwrap_or(0.0),
        padded[15..17].trim().parse().unwrap_or(0.0),
        str2num(&padded[17..22]),
    ];
    let toc = epoch2time(&ep);
    let mut data = [0.0f64; 30];
    let f0line = format!("{:<80}", head);
    // clock fields occupy cols 22..79 as three 19-char fields
    for (k, fld) in fields19(&f0line[22.min(f0line.len())..])
        .iter()
        .enumerate()
        .take(3)
    {
        data[k] = str2num(fld);
    }
    let mut idx = 3;
    for row in rows.take(7) {
        let padded = format!("{:<80}", row);
        let body = &padded[3.min(padded.len())..];
        for fld in fields19(body).iter() {
            if idx >= 30 {
                break;
            }
            data[idx] = str2num(fld);
            idx += 1;
        }
    }
    let mut eph = Eph::default();
    // fidelity: mrtk_rinex.c:2008 — RINEX2 GPS-nav PRN 93..99 is the QZSS J193..J199 extension
    eph.sat = if (93..=99).contains(&prn) {
        satno(NavSys::Qzs, prn + 100)
    } else {
        satno(NavSys::Gps, prn)
    };
    if eph.sat == 0 {
        return Err(crate::rinex_nav::NavParseError::BadRecord(format!(
            "bad prn {prn}"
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
    eph.iodc = data[26] as i32;
    eph.toe = adjweek2(Gtime::gpst(eph.week, data[11]), toc);
    eph.ttr = adjweek2(Gtime::gpst(eph.week, data[27]), toc);
    eph.code = data[20] as i32;
    eph.svh = data[24] as i32;
    eph.sva = crate::rinex_nav::uraindex_pub(data[23]);
    eph.flag = data[22] as i32;
    eph.tgd[0] = data[25];
    eph.fit = data[28];
    Ok(eph)
}

/// week-rollover adjustment of ephemeris reference time toward toc.
/// fidelity: adjweek (mrtk_time.c) — ± half week shifts
fn adjweek2(t: Gtime, toc: Gtime) -> Gtime {
    let mut tt = t;
    let dt = tt.timediff(&toc);
    if dt > 302400.0 {
        tt = tt.timeadd(-604800.0);
    } else if dt < -302400.0 {
        tt = tt.timeadd(604800.0);
    }
    tt
}

/// decode one RINEX2 GLONASS nav record (head + 3 rows, 15 fields).
/// fidelity: mrtk_rinex.c decode_geph ver<=299 path — Toc rounded to 15 min UTC,
/// tof from UTC seconds-of-day, taun negated, km to m.
fn decode_geph2(head: &str, rows: &mut dyn Iterator<Item = String>) -> Option<mrtk_nav::eph::Geph> {
    let padded = format!("{:<80}", head);
    let prn: i32 = padded[0..2].trim().parse().unwrap_or(0);
    if prn <= 0 {
        return None;
    }
    let y2: i32 = padded[3..5].trim().parse().unwrap_or(0);
    let year = if y2 >= 80 { 1900 + y2 } else { 2000 + y2 } as f64;
    let ep = [
        year,
        padded[6..8].trim().parse().unwrap_or(0.0),
        padded[9..11].trim().parse().unwrap_or(0.0),
        padded[12..14].trim().parse().unwrap_or(0.0),
        padded[15..17].trim().parse().unwrap_or(0.0),
        str2num(&padded[17..22]),
    ];
    let toc_raw = epoch2time(&ep);
    // NOTE rinex2 timestamps are UTC (GLONASS) — convert through gpst leap handling as upstream
    let mut data = [0.0f64; 15];
    let f0line = format!("{:<80}", head);
    for (k, fld) in fields19(&f0line[22.min(f0line.len())..])
        .iter()
        .enumerate()
        .take(3)
    {
        data[k] = str2num(fld);
    }
    for row in 0..3 {
        let line = rows.next()?;
        let padded = format!("{:<80}", line);
        for (k, fld) in fields19(&padded[3.min(padded.len())..])
            .iter()
            .enumerate()
            .take(4)
        {
            data[3 + row * 4 + k] = str2num(fld);
        }
    }
    // fidelity: decode_geph exact order — round to 15 min in the RAW (utc) frame first,
    // then convert to gpst. swapping the order loses the leap offset to the floor rounding.
    let (week, tow) = toc_raw.time2gpst();
    let toc_r = Gtime::gpst(week, ((tow + 450.0) / 900.0).floor() * 900.0);
    let dow = (tow / 86400.0).floor();
    let tof_r = Gtime::gpst(week, data[2] + dow * 86400.0);
    // adjday in the raw frame against the rounded toc
    let mut tof_r = tof_r;
    if tof_r.timediff(&toc_r) > 43200.0 {
        tof_r = tof_r.timeadd(-86400.0);
    } else if tof_r.timediff(&toc_r) < -43200.0 {
        tof_r = tof_r.timeadd(86400.0);
    }
    let toc = toc_r.utc2gpst();
    let tof = tof_r.utc2gpst();
    let mut frq = data[10] as i32;
    if frq > 128 {
        frq -= 256;
    }
    Some(mrtk_nav::eph::Geph {
        sat: satno(NavSys::Glo, prn),
        iode: ((tow + 10800.0) % 86400.0 / 900.0 + 0.5) as i32,
        frq,
        svh: data[6] as i32,
        sva: 0,
        age: data[14] as i32,
        toe: toc,
        tof,
        pos: [data[3] * 1e3, data[7] * 1e3, data[11] * 1e3],
        vel: [data[4] * 1e3, data[8] * 1e3, data[12] * 1e3],
        acc: [data[5] * 1e3, data[9] * 1e3, data[13] * 1e3],
        taun: -data[0],
        gamn: data[1],
        dtaun: 0.0,
        flags: 0,
    })
}

pub fn read_rinex2_nav(path: &Path) -> Result<Nav, MrtkError> {
    let bytes = crate::read_file_maybe_gz(path)?;
    read_rinex2_nav_str(&String::from_utf8_lossy(&bytes))
}

/// Read RINEX 2.x navigation text. fidelity: the same record parser as
/// read_rinex2_nav, exposed for stream-like consumers that already hold bytes.
pub fn read_rinex2_nav_str(text: &str) -> Result<Nav, MrtkError> {
    let mut nav = Nav::default();
    let mut is_glo = false;
    let mut lines = text.lines().peekable();
    for line in lines.by_ref() {
        if line.contains("ION ALPHA") {
            for (i, v) in nav.ion_gps.iter_mut().take(4).enumerate() {
                *v = str2num(&format!("{:<80}", line)[2 + i * 12..2 + i * 12 + 12]);
            }
        } else if line.contains("ION BETA") {
            for i in 0..4 {
                let v = str2num(&format!("{:<80}", line)[2 + i * 12..2 + i * 12 + 12]);
                nav.ion_gps[i + 4] = v;
            }
        }
        if line.contains("END OF HEADER") {
            break;
        }
        if line.contains("GLONASS") {
            is_glo = true;
        }
    }
    while let Some(line) = lines.next() {
        if line.len() < 23 || !line.starts_with(' ') && !line.as_bytes()[0].is_ascii_digit() {
            continue;
        }
        if !line
            .as_bytes()
            .get(3)
            .is_some_and(|c| c.is_ascii_digit() || *c == b' ')
        {
            continue;
        }
        let head = line.to_string();
        let rows = (&mut lines).map(|s| s.to_string());
        let mut it = rows;
        if is_glo {
            if let Some(g) = decode_geph2(&head, &mut it) {
                nav.geph.push(g);
            }
        } else {
            match decode2(&head, &mut it) {
                Ok(e) => nav.eph.push(e),
                Err(_) => {
                    for _ in 0..7 {
                        lines.next();
                    }
                }
            }
        }
    }
    Ok(nav)
}
