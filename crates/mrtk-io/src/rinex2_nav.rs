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
    eph.sat = satno(NavSys::Gps, prn);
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

pub fn read_rinex2_nav(path: &Path) -> Result<Nav, MrtkError> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut nav = Nav::default();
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
        match decode2(&head, &mut it) {
            Ok(e) => nav.eph.push(e),
            Err(_) => {
                for _ in 0..7 {
                    lines.next();
                }
            }
        }
    }
    Ok(nav)
}
