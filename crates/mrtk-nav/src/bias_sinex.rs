//! fidelity: mrtk_bias_sinex.c — BIAS-SINEX read lane. Dynamic arrays replace
//! the upstream realloc bookkeeping; ncb/npb counts and record order are
//! bit-identical, which the bias_incoherent fingerprint locks.

use mrtk_core::time::{epoch2time, Gtime};

pub const MAXSAT: usize = 231;
pub const MAXSTA: usize = 255;
pub const MAXBSNXSYS: usize = 7;
pub const CLIGHT: f64 = 299792458.0;
pub const NS2M: f64 = CLIGHT / 1e9;

pub const SYSGREJCIS: &[u8; 7] = b"GREJCIS";

#[derive(Clone, Copy, Debug, Default)]
pub struct Bia {
    pub type_: i32, /* 0:DSB 1:ISB 2:OSB */
    pub t0: Gtime,
    pub t1: Gtime,
    pub code: [u8; 2],
    pub val: f64,
    pub valstd: f64,
    pub slp: f64,
    pub slpstd: f64,
}

#[derive(Default)]
pub struct Biass {
    pub nsta: usize,
    /* satellite lanes */
    pub cb: Vec<Vec<Bia>>, /* per sat index 0..MAXSAT */
    pub pb: Vec<Vec<Bia>>,
    /* station lanes */
    pub sta_name: Vec<String>,
    pub syscb: Vec<[Vec<Bia>; MAXBSNXSYS]>,
    pub satcb: Vec<Vec<Vec<Bia>>>, /* per station: per-sat Vec */
}

impl Biass {
    pub fn new() -> Self {
        Biass {
            nsta: 0,
            cb: vec![Vec::new(); MAXSAT],
            pb: vec![Vec::new(); MAXSAT],
            sta_name: Vec::new(),
            syscb: Vec::new(),
            satcb: Vec::new(),
        }
    }
    pub fn ncb(&self, sat0: usize) -> usize {
        self.cb[sat0].len()
    }
    pub fn npb(&self, sat0: usize) -> usize {
        self.pb[sat0].len()
    }
}

thread_local! {
    static BIASS: std::cell::RefCell<Biass> = std::cell::RefCell::new(Biass::new());
}

/// fidelity: getbiass — process-wide store access for inspection
pub fn with_biass<R>(f: impl FnOnce(&Biass) -> R) -> R {
    BIASS.with(|b| f(&b.borrow()))
}

fn freebiass() {
    BIASS.with(|b| *b.borrow_mut() = Biass::new());
}

fn line_blank(s: &str) -> bool {
    s.chars()
        .all(|c| c == ' ' || c == '\t' || c == '\r' || c == '\n')
}

/// fidelity: field_yds — fixed yyyy:doy:sssss
fn field_yds(s: &[u8]) -> bool {
    if s.len() < 14 {
        return false;
    }
    for i in 0..4 {
        if !s[i].is_ascii_digit() {
            return false;
        }
    }
    if s[4] != b':' {
        return false;
    }
    for i in 5..8 {
        if !s[i].is_ascii_digit() {
            return false;
        }
    }
    if s[8] != b':' {
        return false;
    }
    for i in 9..14 {
        if !s[i].is_ascii_digit() {
            return false;
        }
    }
    true
}

/// fidelity: field_number — fixed-width padded number incl exponent
fn field_number(s: &[u8], width: usize) -> bool {
    let mut i = 0usize;
    let mut digit = false;
    let mut expd = false;
    while i < width && i < s.len() && s[i] == b' ' {
        i += 1;
    }
    if i < width && i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        i += 1;
    }
    while i < width && i < s.len() && s[i].is_ascii_digit() {
        digit = true;
        i += 1;
    }
    if i < width && i < s.len() && s[i] == b'.' {
        i += 1;
        while i < width && i < s.len() && s[i].is_ascii_digit() {
            digit = true;
            i += 1;
        }
    }
    if i < width && i < s.len() && (s[i] == b'e' || s[i] == b'E' || s[i] == b'd' || s[i] == b'D') {
        i += 1;
        if i < width && i < s.len() && (s[i] == b'+' || s[i] == b'-') {
            i += 1;
        }
        while i < width && i < s.len() && s[i].is_ascii_digit() {
            expd = true;
            i += 1;
        }
        if !expd {
            return false;
        }
    }
    while i < width && i < s.len() && s[i] == b' ' {
        i += 1;
    }
    digit && i == width
}

/// fidelity: str2num — substring parse with trailing-space tolerance
fn str2num(buff: &[u8], pos: usize, width: usize) -> f64 {
    let end = (pos + width).min(buff.len());
    if pos >= end {
        return 0.0;
    }
    let s = String::from_utf8_lossy(&buff[pos..end]);
    let t = s.trim();
    t.parse::<f64>().unwrap_or(0.0)
}

fn field_sub(buff: &[u8], pos: usize, width: usize) -> String {
    let end = (pos + width).min(buff.len());
    if pos >= end {
        return String::new();
    }
    String::from_utf8_lossy(&buff[pos..end]).to_string()
}

#[allow(clippy::collapsible_if)] // band-range guards kept explicit for layout readability
/// fidelity: satid2no — canonical band layout (GLO 33-59/GAL 60-95/QZS 96-105/CMP 106-168)
pub fn satid2no(id: &str) -> i32 {
    let b = id.as_bytes();
    if b.len() < 3 {
        return 0;
    }
    let prn: i32 = match id[1..].trim().parse() {
        Ok(v) => v,
        Err(_) => return 0,
    };
    match b[0] {
        b'G' => {
            if (1..=32).contains(&prn) {
                prn
            } else {
                0
            }
        }
        b'R' => {
            if (1..=27).contains(&prn) {
                32 + prn
            } else {
                0
            }
        }
        b'E' => {
            if (1..=36).contains(&prn) {
                59 + prn
            } else {
                0
            }
        }
        b'J' => {
            if (193..=202).contains(&prn) {
                96 + (prn - 193) /* prn-97 canonical */
            } else {
                0
            }
        }
        b'C' => {
            if (1..=63).contains(&prn) {
                105 + prn
            } else {
                0
            }
        }
        b'I' => {
            if (1..=14).contains(&prn) {
                168 + prn
            } else {
                0
            }
        }
        b'S' => {
            if (120..=158).contains(&prn) {
                182 + prn - 119
            } else {
                0
            }
        }
        _ => 0,
    }
}

/// fidelity: obscodes table (mrtk_obs.c) — authoritative code numbering
pub const OBSCODES: [&str; 72] = [
    "", "1C", "1P", "1W", "1Y", "1M", "1N", "1S", "1L", "1E", /* 0-9 */
    "1A", "1B", "1X", "1Z", "2C", "2D", "2S", "2L", "2X", "2P", /* 10-19 */
    "2W", "2Y", "2M", "2N", "5I", "5Q", "5X", "7I", "7Q", "7X", /* 20-29 */
    "6A", "6B", "6C", "6X", "6Z", "6S", "6L", "8I", "8Q", "8X", /* 30-39 */
    "2I", "2Q", "6I", "6Q", "3I", "3Q", "3X", "1I", "1Q", "5A", /* 40-49 */
    "5B", "5C", "9A", "9B", "9C", "9X", "1D", "5D", "5P", "5Z", /* 50-59 */
    "6E", "7D", "7P", "7Z", "8D", "8P", "4A", "4B", "4X", "6D", /* 60-69 */
    "6P", "",
];

/// fidelity: obs2code — exact string match over the table
pub fn obs2code2(two: &str) -> u8 {
    for (i, c) in OBSCODES.iter().enumerate().skip(1) {
        if c.is_empty() {
            break;
        }
        if *c == two {
            return i as u8;
        }
    }
    0
}

/// read BIAS-SINEX file — fidelity: readbsnx. Returns count of stored records,
/// -1 on structural failure (store cleared), 0 when the file cannot be opened.
pub fn readbsnx(file: &str) -> i32 {
    let content = match std::fs::read(file) {
        Ok(c) => c,
        Err(_) => return 0,
    };
    freebiass();
    let typeid: [&str; 3] = ["DSB ", "ISB ", "OSB "];
    let mut state = 0i32;
    let mut ret = 0i32;
    let mut lineno = 0;
    let mut saw_bia = false;
    let mut saw_sol = false;
    let mut saw_end = false;
    let mut closed = false;
    let mut skipn = [0i32; 6];
    let mut skipl = [0i32; 6];
    let mut dropped: Vec<String> = Vec::new();
    /* upstream reads with a 256 buffer and treats an over-long line as one
    record — logical lines here are unbounded, equivalent semantics */
    let text = String::from_utf8_lossy(&content);
    for raw_line in text.split_inclusive('\n') {
        let line = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        let buff = line.as_bytes();
        lineno += 1;
        if line.starts_with("%=BIA") {
            saw_bia = true;
        }
        if line.starts_with("%=ENDBIA") {
            saw_end = true;
        }
        if buff.first() == Some(&b'*') {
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
        if state == 2 {
            if line_blank(line) {
                continue;
            }
            if buff.len() < 92 {
                skipn[0] += 1;
                if skipl[0] == 0 {
                    skipl[0] = lineno;
                }
                continue;
            }
            let mut bia = Bia::default();
            let mut matched = false;
            for (i, tid) in typeid.iter().enumerate() {
                if field_sub(buff, 1, 4) == *tid {
                    bia.type_ = i as i32;
                    matched = true;
                    break;
                }
            }
            if !matched {
                skipn[1] += 1;
                if skipl[1] == 0 {
                    skipl[1] = lineno;
                }
                continue;
            }
            if !field_yds(&buff[35..]) || !field_yds(&buff[50..]) {
                skipn[2] += 1;
                if skipl[2] == 0 {
                    skipl[2] = lineno;
                }
                continue;
            }
            if !field_number(&buff[70..], 21) {
                skipn[3] += 1;
                if skipl[3] == 0 {
                    skipl[3] = lineno;
                }
                continue;
            }
            let satid = field_sub(buff, 11, 3);
            let sat = satid2no(&satid);
            let sta = field_sub(buff, 15, 9).trim_end().to_string();
            let sig1 = field_sub(buff, 25, 3);
            let s1b = sig1.as_bytes();
            bia.code[0] = if s1b.len() >= 3 {
                obs2code2(&sig1[1..3])
            } else {
                0
            };
            if bia.type_ < 2 {
                let sig2 = field_sub(buff, 30, 3);
                if sig2.len() >= 3 {
                    bia.code[1] = obs2code2(&sig2[1..3]);
                }
            }
            /* BIAS_START / BIAS_END yyyy:doy:sssss */
            let parse_yds = |pos: usize| -> Gtime {
                let f = field_sub(buff, pos, 14);
                let mut ep = [0f64, 1.0, 1.0, 0.0, 0.0, 0.0];
                let parts: Vec<&str> = f.split(':').collect();
                if parts.len() == 3 {
                    ep[0] = parts[0].trim().parse().unwrap_or(0.0);
                    let doy: f64 = parts[1].trim().parse().unwrap_or(0.0);
                    let tod: f64 = parts[2].trim().parse().unwrap_or(0.0);
                    return epoch2time(&ep).timeadd((doy - 1.0) * 86400.0 + tod);
                }
                epoch2time(&ep)
            };
            bia.t0 = parse_yds(35);
            bia.t1 = parse_yds(50);
            let unit = if field_sub(buff, 65, 2) == "ns" {
                NS2M
            } else {
                1.0
            };
            bia.val = str2num(buff, 70, 21) * unit;
            if !bia.val.is_finite() {
                skipn[4] += 1;
                if skipl[4] == 0 {
                    skipl[4] = lineno;
                }
                continue;
            }
            if buff.len() > 92 {
                bia.valstd = str2num(buff, 92, 11) * unit;
            }
            if buff.len() > 127 {
                bia.slp = str2num(buff, 104, 21) * unit;
                bia.slpstd = str2num(buff, 126, 11) * unit;
            } else {
                bia.slp = 0.0;
                bia.slpstd = 0.0;
            }
            let firstc = sig1.chars().next().unwrap_or(' ');
            let stored = BIASS.with(|cell| {
                let mut s = cell.borrow_mut();
                if sta.is_empty() {
                    /* satellite */
                    if sat == 0 {
                        skipn[5] += 1;
                        if skipl[5] == 0 {
                            skipl[5] = lineno;
                        }
                        return false;
                    }
                    if firstc == 'C' {
                        s.cb[(sat - 1) as usize].push(bia);
                    } else {
                        s.pb[(sat - 1) as usize].push(bia);
                    }
                } else {
                    /* station */
                    let mut idx = usize::MAX;
                    for i in 0..s.nsta.min(MAXSTA) {
                        if s.sta_name[i] == sta {
                            idx = i;
                            break;
                        }
                    }
                    if idx == usize::MAX {
                        if s.nsta >= MAXSTA {
                            if !dropped.contains(&sta) {
                                dropped.push(sta.clone());
                            }
                            return false;
                        }
                        s.sta_name.push(sta.clone());
                        s.syscb.push(Default::default());
                        s.satcb.push(vec![Vec::new(); MAXSAT]);
                        idx = s.nsta;
                        s.nsta += 1;
                    }
                    if sat == 0 {
                        /* system code bias keyed on the satellite id letter */
                        let sid = satid.as_bytes()[0];
                        let mut j = MAXBSNXSYS;
                        for (k, &c) in SYSGREJCIS.iter().enumerate() {
                            if sid == c {
                                j = k;
                                break;
                            }
                        }
                        if j >= MAXBSNXSYS {
                            return false;
                        }
                        s.syscb[idx][j].push(bia);
                    } else {
                        s.satcb[idx][(sat - 1) as usize].push(bia);
                    }
                }
                true
            });
            if stored {
                ret += 1;
            }
        }
    }
    /* skip/structural reports — upstream writes them to stderr; the sta_limit
    harness captures stderr text for the drop warning */
    let why_msg = [
        "is shorter than a solution record",
        "is not DSB, ISB or OSB",
        "has a time that is not year:doy:sod",
        "has an estimated value that is not a number",
        "has a non-finite estimated value",
        "names an unknown satellite",
    ];
    for k in 0..6 {
        if skipn[k] == 0 {
            continue;
        }
        eprintln!(
            "warning : bias sinex {}: {} record{} skipped ({}), first at line {}",
            file,
            skipn[k],
            if skipn[k] == 1 { "" } else { "s" },
            why_msg[k],
            skipl[k]
        );
    }
    if !dropped.is_empty() {
        eprintln!(
            "warning : {} stations discarded, station table full ({})",
            dropped.len(),
            MAXSTA
        );
    }
    let bad = if !saw_bia {
        Some("missing %=BIA header")
    } else if !saw_sol {
        Some("missing +BIAS/SOLUTION")
    } else if !closed {
        Some("solution block is not closed")
    } else if !saw_end {
        Some("missing %=ENDBIA")
    } else if ret <= 0 {
        Some("no bias record")
    } else {
        None
    };
    if let Some(why) = bad {
        freebiass();
        eprintln!("warning : bias sinex {}: {}", file, why);
        return -1;
    }
    ret
}
