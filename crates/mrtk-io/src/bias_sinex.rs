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

/* ---- strict lane: upstream readbsnx (post-hardening) -----------------------
fixed-width field validation, per-reason skip accounting, structural
rejection (-1), satellite/station store layout */

pub const MAXSAT: usize = 221;
pub const MAXCODE: usize = 70;
const MAXSTA: usize = 255;
const NS2M: f64 = 299792458.0 / 1E9;

#[derive(Debug, Clone, Copy, Default)]
pub struct Bia {
    pub type_: i32, /* 0:DSB 1:ISB 2:OSB */
    pub code: [u8; 2],
    pub t0: Gtime,
    pub t1: Gtime,
    pub val: f64,
    pub valstd: f64,
    pub slp: f64,
    pub slpstd: f64,
}

#[derive(Debug, Clone, Default)]
pub struct StaBias {
    pub name: String,
    pub syscb: [Vec<Bia>; 7],
    pub satcb: Vec<Vec<Bia>>,
}

#[derive(Debug, Clone, Default)]
pub struct Biass {
    pub cb: Vec<Vec<Bia>>,
    pub pb: Vec<Vec<Bia>>,
    pub sta: Vec<StaBias>,
}

impl Biass {
    pub fn new() -> Self {
        Biass {
            cb: vec![Vec::new(); MAXSAT],
            pb: vec![Vec::new(); MAXSAT],
            sta: Vec::new(),
        }
    }

    /// merge another read into the process store. Satellite records append in
    /// file order; station records merge by station name so repeated reads do
    /// not split one station into two independent validity tables.
    pub fn append_store(&mut self, other: &Biass) {
        for i in 0..MAXSAT {
            self.cb[i].extend(other.cb[i].iter().copied());
            self.pb[i].extend(other.pb[i].iter().copied());
        }
        for sta in &other.sta {
            if let Some(dst) = self.sta.iter_mut().find(|s| s.name == sta.name) {
                for i in 0..dst.syscb.len() {
                    dst.syscb[i].extend(sta.syscb[i].iter().copied());
                }
                for i in 0..MAXSAT {
                    dst.satcb[i].extend(sta.satcb[i].iter().copied());
                }
            } else {
                self.sta.push(sta.clone());
            }
        }
    }
}

/// skip reasons — upstream report_skips order
pub const SKIP_WHY: [&str; 6] = [
    "is shorter than a solution record",
    "is not DSB, ISB or OSB",
    "has a time that is not year:doy:sod",
    "has an estimated value that is not a number",
    "has a non-finite estimated value",
    "names an unknown satellite",
];

pub struct ReadbsnxOut {
    pub n: i32, /* -1 structural rejection, 0 open error, else record count */
    pub store: Biass,
    /// (reason, count, first line) — for the caller's skip summary report
    pub skips: Vec<(usize, usize, usize)>,
    pub reject_why: String,
}

fn line_blank(s: &str) -> bool {
    s.chars()
        .all(|c| c == ' ' || c == '\t' || c == '\r' || c == '\n')
}

/// fidelity: field_yds — strict yyyy:doy:sssss shape
fn field_yds(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 14 {
        return false;
    }
    if !b[0..4].iter().all(|c| c.is_ascii_digit()) || b[4] != b':' {
        return false;
    }
    if !b[5..8].iter().all(|c| c.is_ascii_digit()) || b[8] != b':' {
        return false;
    }
    b[9..14].iter().all(|c| c.is_ascii_digit())
}

/// fidelity: field_number — SINEX fixed-width number shape with exponent lane
fn field_number(s: &str, width: usize) -> bool {
    let b = s.as_bytes();
    let mut i = 0usize;
    let mut digit = false;
    while i < width && i < b.len() && b[i] == b' ' {
        i += 1;
    }
    if i < width && i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    while i < width && i < b.len() && b[i].is_ascii_digit() {
        digit = true;
        i += 1;
    }
    if i < width && i < b.len() && b[i] == b'.' {
        i += 1;
        while i < width && i < b.len() && b[i].is_ascii_digit() {
            digit = true;
            i += 1;
        }
    }
    if i < width && i < b.len() && (b[i] == b'e' || b[i] == b'E' || b[i] == b'd' || b[i] == b'D') {
        i += 1;
        if i < width && i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let mut expd = false;
        while i < width && i < b.len() && b[i].is_ascii_digit() {
            expd = true;
            i += 1;
        }
        if !expd {
            return false;
        }
    }
    while i < width && i < b.len() && b[i] == b' ' {
        i += 1;
    }
    digit && i == width
}

fn str2num(s: &str, off: usize, width: usize) -> f64 {
    let b = s.as_bytes();
    if off + width > b.len() {
        return 0.0;
    }
    let fld = std::str::from_utf8(&b[off..off + width])
        .unwrap_or("")
        .trim()
        .replace(['d', 'D'], "e");
    fld.parse().unwrap_or(0.0)
}

fn btime_strict(s: &str) -> Gtime {
    let mut it = s.split(':');
    let y: f64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let d: f64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let sod: f64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    epoch2time(&[y, 1.0, 1.0, 0.0, 0.0, 0.0]).timeadd((d - 1.0) * 86400.0 + sod)
}

fn obs2code_local(obs: &str) -> u8 {
    crate::sigplan::obs2code(obs)
}

/// fidelity: mrtk_nav.c satid2no — bare numbers select GPS/SBAS/QZSS by
/// range; two-digit letters are PRN suffixes, so J07 means QZSS PRN 199 and
/// S20 means SBAS PRN 120. LEO is disabled in the active NFREQ build.
pub fn satid2no(id: &str) -> i32 {
    if let Ok(prn) = id.parse::<i32>() {
        let sys = if (crate::sig::MINPRNGPS..=crate::sig::MAXPRNGPS).contains(&prn) {
            NavSys::Gps
        } else if (crate::sig::MINPRNSBS..=crate::sig::MAXPRNSBS).contains(&prn) {
            NavSys::Sbs
        } else if (crate::sig::MINPRNQZS..=crate::sig::MAXPRNQZS).contains(&prn) {
            NavSys::Qzs
        } else {
            return 0;
        };
        return crate::sig::satno(sys, prn);
    }
    let b = id.as_bytes();
    if b.len() < 3 {
        return 0;
    }
    let suffix: i32 = match id[1..].parse() {
        Ok(v) => v,
        Err(_) => return 0,
    };
    let (sys, prn) = match b[0] {
        b'G' => (NavSys::Gps, suffix + crate::sig::MINPRNGPS - 1),
        b'R' => (NavSys::Glo, suffix + crate::sig::MINPRNGLO - 1),
        b'E' => (NavSys::Gal, suffix + crate::sig::MINPRNGAL - 1),
        b'J' => (NavSys::Qzs, suffix + crate::sig::MINPRNQZS - 1),
        b'C' => (NavSys::Cmp, suffix + crate::sig::MINPRNCMP - 1),
        b'I' => (NavSys::Irn, suffix + crate::sig::MINPRNIRN - 1),
        b'S' => (NavSys::Sbs, suffix + 100),
        _ => return 0,
    };
    crate::sig::satno(sys, prn)
}

/// fidelity: readbsnx — strict parse with skip accounting and structural
/// rejection. note: upstream writes warnings to stderr itself; we return the
/// accounting and print through `report` so tests can capture either way
pub fn readbsnx_str(text: &str, mut report: Option<&mut dyn FnMut(&str)>) -> ReadbsnxOut {
    let mut store = Biass::new();
    let mut state = 0i32;
    let mut ret = 0i32;
    let mut lineno = 0usize;
    let mut saw_bia = false;
    let mut saw_sol = false;
    let mut saw_end = false;
    let mut closed = false;
    let mut skipn = [0usize; 6];
    let mut skipl = [0usize; 6];
    let note = |k: usize, lineno: usize, skipn: &mut [usize; 6], skipl: &mut [usize; 6]| {
        if skipn[k] == 0 {
            skipl[k] = lineno;
        }
        skipn[k] += 1;
    };
    for line in text.lines() {
        lineno += 1;
        if line.starts_with("%=BIA") {
            saw_bia = true;
        }
        if line.starts_with("%=ENDBIA") {
            saw_end = true;
        }
        if line.starts_with('*') {
            continue;
        }
        if line.contains("+BIAS/DESCRIPTION") {
            state = 1;
            continue;
        }
        if line.contains("-BIAS/DESCRIPTION") {
            state = 0;
            continue;
        }
        if line.contains("+BIAS/SOLUTION") {
            state = 2;
            saw_sol = true;
            continue;
        }
        if line.contains("-BIAS/SOLUTION") {
            state = 0;
            closed = true;
            continue;
        }
        if state != 2 {
            continue;
        }
        if line_blank(line) {
            continue;
        }
        if line.len() < 92 {
            note(0, lineno, &mut skipn, &mut skipl);
            continue;
        }
        let typeid = ["DSB ", "ISB ", "OSB "];
        let mut type_ = 3usize;
        for (i, t) in typeid.iter().enumerate() {
            if line[1..].starts_with(t) {
                type_ = i;
                break;
            }
        }
        if type_ >= 3 {
            note(1, lineno, &mut skipn, &mut skipl);
            continue;
        }
        if !field_yds(&line[35..]) || !field_yds(&line[50..]) {
            note(2, lineno, &mut skipn, &mut skipl);
            continue;
        }
        if !field_number(&line[70..], 21) {
            note(3, lineno, &mut skipn, &mut skipl);
            continue;
        }
        let mut bia = Bia {
            type_: type_ as i32,
            ..Bia::default()
        };
        let satid = &line[11..14];
        let sat = satid2no(satid);
        let sta = line[15..24].trim_end().to_string();
        let sig1 = &line[25..28];
        bia.code[0] = obs2code_local(&sig1[1..]);
        if type_ < 2 {
            let sig2 = &line[30..33];
            bia.code[1] = obs2code_local(&sig2[1..]);
        } else {
            bia.code[1] = 0;
        }
        bia.t0 = btime_strict(&line[35..49]);
        bia.t1 = btime_strict(&line[50..64]);
        let unit = if line[65..].starts_with("ns") {
            NS2M
        } else {
            1.0
        };
        bia.val = str2num(line, 70, 21) * unit;
        if !bia.val.is_finite() {
            note(4, lineno, &mut skipn, &mut skipl);
            continue;
        }
        if line.len() > 92 {
            bia.valstd = str2num(line, 92, 11) * unit;
        }
        if line.len() > 127 {
            bia.slp = str2num(line, 104, 21) * unit;
            bia.slpstd = str2num(line, 126, 11) * unit;
        }
        if sta.is_empty() {
            /* satellite */
            if sat == 0 {
                note(5, lineno, &mut skipn, &mut skipl);
                continue;
            }
            if sig1.starts_with('C') {
                store.cb[(sat - 1) as usize].push(bia);
            } else {
                store.pb[(sat - 1) as usize].push(bia);
            }
        } else {
            /* station */
            if store.sta.len() >= MAXSTA && !store.sta.iter().any(|s| s.name == sta) {
                /* station table full — drop with warning count upstream */
                continue;
            }
            let idx = match store.sta.iter().position(|s| s.name == sta) {
                Some(i) => i,
                None => {
                    store.sta.push(StaBias {
                        name: sta.clone(),
                        syscb: Default::default(),
                        satcb: vec![Vec::new(); MAXSAT],
                    });
                    store.sta.len() - 1
                }
            };
            if sat == 0 {
                /* system code bias — unknown system letters skip uncounted */
                let j = b"GREJCIS".iter().position(|&c| c == satid.as_bytes()[0]);
                match j {
                    Some(j) if j < 7 => store.sta[idx].syscb[j].push(bia),
                    _ => continue,
                }
            } else {
                store.sta[idx].satcb[(sat - 1) as usize].push(bia);
            }
        }
        ret += 1;
    }
    let mut skips = Vec::new();
    for k in 0..6 {
        if skipn[k] > 0 {
            skips.push((k, skipn[k], skipl[k]));
            if let Some(rep) = report.as_mut() {
                rep(&format!(
                    "warning : bias sinex input: {} record{} skipped ({}), first at line {}",
                    skipn[k],
                    if skipn[k] == 1 { "" } else { "s" },
                    SKIP_WHY[k],
                    skipl[k]
                ));
            }
        }
    }
    let reject_why = if !saw_bia {
        "missing %=BIA header"
    } else if !saw_sol {
        "missing +BIAS/SOLUTION block"
    } else if !closed {
        "solution block is not closed"
    } else if !saw_end {
        "missing %=ENDBIA"
    } else if ret <= 0 {
        "no bias record"
    } else {
        ""
    };
    if !reject_why.is_empty() {
        if let Some(rep) = report.as_mut() {
            rep(&format!("warning : bias sinex input: {reject_why}"));
        }
        return ReadbsnxOut {
            n: -1,
            store: Biass::new(),
            skips,
            reject_why: reject_why.to_string(),
        };
    }
    ReadbsnxOut {
        n: ret,
        store,
        skips,
        reject_why: String::new(),
    }
}

pub fn readbsnx(path: &Path) -> ReadbsnxOut {
    let Ok(bytes) = std::fs::read(path) else {
        return ReadbsnxOut {
            n: 0,
            store: Biass::new(),
            skips: Vec::new(),
            reject_why: "open error".to_string(),
        };
    };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    readbsnx_str(&text, None)
}
