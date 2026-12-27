//! RINEX 2.x observation file reading.
//! fidelity: mrtk_rinex.c RINEX 2 branch semantics — convcode converts labels
//! per constellation, set_index applies signal priority/extended assignment,
//! ver<=2.11 pseudorange collisions are selected per epoch after reading the
//! values, and blank fields are 0.0 before any phase-shift option is added.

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
    read_rinex2_obs_file_opt_plan(path, "", None)
}

/// fidelity: readrnxfile opt path for RINEX 2 observations.
pub fn read_rinex2_obs_file_opt(path: &Path, opt: &str) -> Result<Vec<Obs>, MrtkError> {
    read_rinex2_obs_file_opt_plan(path, opt, None)
}

/// fidelity: readrnxfp with nav->sigplan for RINEX 2 observations.
pub fn read_rinex2_obs_file_opt_plan(
    path: &Path,
    opt: &str,
    plan: Option<&crate::sigplan::SigPlan>,
) -> Result<Vec<Obs>, MrtkError> {
    let bytes = crate::read_file_maybe_gz(path)?;
    let text = String::from_utf8_lossy(&bytes);
    read_rinex2_obs_str_opt_plan(&text, opt, plan)
}

pub fn read_rinex2_obs_str(text: &str) -> Result<Vec<Obs>, MrtkError> {
    read_rinex2_obs_str_opt(text, "")
}

#[derive(Debug, Clone)]
struct Rnx2TypeIndex {
    kind: u8,
    code: u8,
    idx: i32,
    pri: i32,
    pos: i32,
    shift: f64,
}

#[derive(Debug, Clone)]
struct Rnx2SystemIndex {
    types: Vec<Rnx2TypeIndex>,
}

fn shift_prefix(sysbits: u32) -> Option<&'static str> {
    use crate::sigplan::{SYS_CMP, SYS_GAL, SYS_GLO, SYS_GPS, SYS_IRN, SYS_QZS, SYS_SBS};
    match sysbits {
        SYS_GPS => Some("GL"),
        SYS_GLO => Some("RL"),
        SYS_GAL => Some("EL"),
        SYS_QZS => Some("JL"),
        SYS_SBS => Some("SL"),
        SYS_CMP => Some("CL"),
        SYS_IRN => Some("IL"),
        /* fidelity: upstream set_index has no SYS_BD2 case in its phase-shift
         * option switch, so BDS-2 rows never receive -CLnn shifts. */
        _ => None,
    }
}

/// fidelity: set_index for one RINEX 2 system. The converted type strings are
/// system-dependent, but priority competition and extended assignment are the
/// same upstream algorithm as RINEX 3. `conv_sysbits` is the system used by
/// convcode; `eval_sysbits` is the system whose signal plan/priorities are
/// evaluated (they differ for upstream's BDS-2 pseudo-system).
fn build_system_index(
    ver: i32,
    conv_sysbits: u32,
    eval_sysbits: u32,
    labels: &[String],
    opt: &str,
    plan: Option<&crate::sigplan::SigPlan>,
) -> Rnx2SystemIndex {
    use crate::sig::{NEXOBS, NFREQ};
    use crate::sigplan::{code2freq_idx, code2obs, getcodepri, obs2code};
    let n = labels.len();
    let mut out = Vec::with_capacity(n);
    for label in labels {
        let conv = convcode(ver, conv_sysbits, label).unwrap_or(*b"   ");
        let suffix = [conv[1] as char, conv[2] as char]
            .iter()
            .collect::<String>();
        let code = obs2code(suffix.trim_end());
        let kind = if matches!(conv[0], b'C' | b'L' | b'D' | b'S') {
            conv[0]
        } else {
            b'C'
        };
        out.push(Rnx2TypeIndex {
            kind,
            code,
            idx: code2freq_idx(eval_sysbits, code, plan),
            pri: getcodepri(eval_sysbits, code, opt, plan),
            pos: -1,
            shift: 0.0,
        });
    }
    if let Some(prefix) = shift_prefix(eval_sysbits) {
        for (dash, _) in opt.match_indices('-') {
            let rest = &opt[dash + 1..];
            let Some(rest) = rest.strip_prefix(prefix) else {
                continue;
            };
            if rest.len() < 3 || !rest.as_bytes()[2..].starts_with(b"=") {
                continue;
            }
            let sig = &rest.as_bytes()[..2];
            let Some(value) = crate::rinex_obs::scanf_float_prefix(&rest[3..]) else {
                continue;
            };
            for entry in out.iter_mut() {
                if code2obs(entry.code).as_bytes() == sig {
                    entry.shift = value;
                }
            }
        }
    }
    for slot in 0..NFREQ as i32 {
        let mut k: i32 = -1;
        for j in 0..n {
            if out[j].idx == slot && out[j].pri != 0 && (k < 0 || out[j].pri > out[k as usize].pri)
            {
                k = j as i32;
            }
        }
        if k < 0 {
            continue;
        }
        let winning_code = out[k as usize].code;
        for j in 0..n {
            if out[j].code == winning_code {
                out[j].pos = slot;
            }
        }
    }
    for ext in 0..NEXOBS {
        let mut first = n;
        for j in 0..n {
            if out[j].code != 0 && out[j].pri != 0 && out[j].pos < 0 {
                first = j;
                break;
            }
        }
        if first >= n {
            break;
        }
        let first_code = out[first].code;
        for k in 0..n {
            if out[k].code == first_code {
                out[k].pos = (NFREQ + ext) as i32;
            }
        }
    }
    Rnx2SystemIndex { types: out }
}

fn rinex2_indexes(
    ver: i32,
    labels: &[String],
    opt: &str,
    plan: Option<&crate::sigplan::SigPlan>,
) -> Vec<(u32, Rnx2SystemIndex)> {
    use crate::sigplan::{SYS_BD2, SYS_CMP, SYS_GAL, SYS_GLO, SYS_GPS, SYS_QZS, SYS_SBS};
    /* fidelity: decode_obsh convcode fills only GPS/GLO/GAL/QZS/SBS/CMP tables;
     * upstream then evaluates the CMP-converted table once as CMP and once as
     * the BD2 pseudo-system. */
    [
        (SYS_GPS, SYS_GPS),
        (SYS_GLO, SYS_GLO),
        (SYS_GAL, SYS_GAL),
        (SYS_QZS, SYS_QZS),
        (SYS_SBS, SYS_SBS),
        (SYS_CMP, SYS_CMP),
        (SYS_CMP, SYS_BD2),
    ]
    .into_iter()
    .map(|(conv, eval)| (eval, build_system_index(ver, conv, eval, labels, opt, plan)))
    .collect()
}

fn sat_system_bits(sat: i32) -> Option<u32> {
    let (sys, prn) = crate::sig::satno2sysprn(sat)?;
    if sys == NavSys::Cmp && mrtk_nav::bds::is_bds2prn(prn) {
        return Some(crate::sigplan::SYS_BD2);
    }
    Some(navsys_bits(sys))
}

fn adjust_rinex2_collision(p: &mut [i32], types: &[Rnx2TypeIndex], val: &[f64], ver: i32) {
    use crate::sig::{NEXOBS, NFREQ};
    if ver > 211 {
        return;
    }
    for band in 0..=1i32 {
        let mut candidates = Vec::new();
        for (i, entry) in types.iter().enumerate() {
            if entry.kind == b'C' && p[i] == band {
                candidates.push(i);
                if candidates.len() == 2 {
                    break;
                }
            }
        }
        if candidates.len() < 2 {
            continue;
        }
        let (a, b) = (candidates[0], candidates[1]);
        if val[a] == 0.0 && val[b] == 0.0 {
            p[a] = -1;
            p[b] = -1;
        } else if val[a] != 0.0 && val[b] == 0.0 {
            p[a] = band;
            p[b] = -1;
        } else if val[a] == 0.0 && val[b] != 0.0 {
            p[a] = -1;
            p[b] = band;
        } else if types[b].pri > types[a].pri {
            p[b] = band;
            p[a] = if band == 0 && NEXOBS >= 1 {
                NFREQ as i32
            } else if band == 1 && NEXOBS >= 2 {
                (NFREQ + 1) as i32
            } else {
                -1
            };
        } else {
            p[a] = band;
            p[b] = if band == 0 && NEXOBS >= 1 {
                NFREQ as i32
            } else if band == 1 && NEXOBS >= 2 {
                (NFREQ + 1) as i32
            } else {
                -1
            };
        }
    }
}

/// fidelity: input_rnxctr/readrnxobsb streaming semantics for RINEX 2 — no
/// whole-file readrnxobs slip cache; conversion applies convobs slip state.
pub fn read_rinex2_obs_str_stream(text: &str) -> Result<Vec<Obs>, MrtkError> {
    read_rinex2_impl(text, "", None, true)
}

/// fidelity: readrnx opt path for RINEX 2 observations. `opt` carries the
/// upstream -xLnn priority/phase-shift options into set_index.
pub fn read_rinex2_obs_str_opt(text: &str, opt: &str) -> Result<Vec<Obs>, MrtkError> {
    read_rinex2_obs_str_opt_plan(text, opt, None)
}

/// fidelity: readrnxobs with the caller-owned signal plan for RINEX 2.
pub fn read_rinex2_obs_str_opt_plan(
    text: &str,
    opt: &str,
    plan: Option<&crate::sigplan::SigPlan>,
) -> Result<Vec<Obs>, MrtkError> {
    read_rinex2_impl(text, opt, plan, false)
}

fn read_rinex2_impl(
    text: &str,
    opt: &str,
    plan: Option<&crate::sigplan::SigPlan>,
    stream: bool,
) -> Result<Vec<Obs>, MrtkError> {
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
    let indexes = rinex2_indexes(ver, &types, opt, plan);

    let mut out = Vec::new();
    let mut lines = text.lines().peekable();
    // skip header
    for line in lines.by_ref() {
        if line.contains("END OF HEADER") {
            break;
        }
    }
    // fidelity: saveslips/restslips — shared upstream cache for both RINEX 2 and 3
    let mut slips = vec![vec![0u8; crate::rinex_obs::NOBSSLOT]; 221];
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
                let truncated: String = ol.chars().take(80).collect();
                blob.push_str(&format!("{truncated:<80}"));
            }
            let mut obs = Obs {
                time,
                sat: *sat,
                ..Default::default()
            };
            let Some(sysbits) = sat_system_bits(*sat) else {
                continue;
            };
            let Some((_, index)) = indexes.iter().find(|(bits, _)| *bits == sysbits) else {
                continue;
            };
            let ntypes = types.len();
            let mut val = vec![0.0; ntypes];
            let mut lli = vec![0u8; ntypes];
            for (i, entry) in index.types.iter().enumerate() {
                let (raw, li, _ss) = field16(&blob, i);
                val[i] = raw + entry.shift;
                lli[i] = li & 3;
            }
            let mut p = Vec::with_capacity(ntypes);
            for entry in &index.types {
                p.push(if ver <= 211 { entry.idx } else { entry.pos });
            }
            adjust_rinex2_collision(&mut p, &index.types, &val, ver);
            for (i, entry) in index.types.iter().enumerate() {
                let slot = p[i];
                if slot < 0 || slot as usize >= crate::rinex_obs::NOBSSLOT {
                    continue;
                }
                let slot = slot as usize;
                if val[i] == 0.0 {
                    if entry.kind == b'L' {
                        obs.lli[slot] |= lli[i] & 1;
                    }
                    continue;
                }
                match entry.kind {
                    b'C' => {
                        obs.p[slot] = val[i];
                        let cb = crate::sigplan::code2obs(entry.code).as_bytes();
                        if cb.len() >= 2 {
                            obs.code[slot] = ((cb[0] as u16) << 8) | cb[1] as u16;
                        }
                    }
                    b'L' => {
                        obs.l[slot] = val[i];
                        obs.lli[slot] = lli[i];
                    }
                    // fidelity: upstream obsd_t stores Doppler as float even
                    // though phase/pseudorange are double.
                    b'D' => obs.d[slot] = (val[i] as f32) as f64,
                    b'S' => obs.snr[slot] = crate::rinex_obs::obsd_snr_dbhz(val[i]),
                    _ => {}
                }
            }
            // fidelity: whole-file saveslips/restslips — harvest slip bits
            // (including blank-phase ones), move pending slips to the next valid
            // phase. Streaming conversion skips this cache because convobs owns it.
            let si = (obs.sat - 1) as usize;
            if !stream && si < slips.len() {
                for f in 0..crate::rinex_obs::NOBSSLOT {
                    if obs.lli[f] & 1 != 0 {
                        slips[si][f] |= 1;
                    }
                }
                for f in 0..crate::rinex_obs::NOBSSLOT {
                    if obs.l[f] == 0.0 {
                        obs.lli[f] = 0;
                        continue;
                    }
                    if slips[si][f] & 1 != 0 {
                        obs.lli[f] |= 1;
                    }
                    slips[si][f] = 0;
                }
            }
            out.push(obs);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{convcode, read_rinex2_obs_str, read_rinex2_obs_str_opt};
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
    fn packed2(s: &str) -> u16 {
        let b = s.as_bytes();
        ((b[0] as u16) << 8) | b[1] as u16
    }

    #[test]
    fn rinex2_dynamic_collision_matches_upstream_slots() {
        /* upstream b9bf readrnx oracle on rinex2_dynamic_collision.obs, ver2.10:
         * C1/P1 and C2/P2 compete per epoch after reading the measurement values.
         * With both present, C1 wins slot0 but P2 wins slot1; losers spill to the
         * fixed extended slots NFREQ and NFREQ+1. If one side is blank the
         * nonblank side takes the primary slot. */
        let obs = read_rinex2_obs_str(include_str!("../tests/data/rinex2_dynamic_collision.obs"))
            .unwrap();
        assert_eq!(obs.len(), 3);
        assert_eq!(obs[0].p[0], 20_000_000.0);
        assert_eq!(obs[0].code[0], packed2("1C"));
        assert_eq!(obs[0].p[1], 21_000_001.0);
        assert_eq!(obs[0].code[1], packed2("2W"));
        assert_eq!(obs[0].p[5], 20_000_001.0);
        assert_eq!(obs[0].code[5], packed2("1W"));
        assert_eq!(obs[0].p[6], 21_000_000.0);
        assert_eq!(obs[0].code[6], packed2("2X"));
        assert_eq!(obs[0].l[0], 100_000.0);
        assert_eq!(obs[0].d[0], -100.0f32 as f64);
        assert_eq!(obs[0].snr[0], 40.0);
        assert_eq!(obs[1].p[0], 20_000_011.0);
        assert_eq!(obs[1].code[0], packed2("1W"));
        assert_eq!(obs[1].p[1], 21_000_011.0);
        assert_eq!(obs[1].code[1], packed2("2W"));
        assert_eq!(obs[1].p[5], 0.0);
        assert_eq!(obs[1].p[6], 0.0);
        assert_eq!(obs[2].p[0], 20_000_021.0);
        assert_eq!(obs[2].code[0], packed2("1C"));
        assert_eq!(obs[2].p[1], 21_000_021.0);
        assert_eq!(obs[2].code[1], packed2("2X"));
    }

    #[test]
    fn rinex2_shift_is_applied_before_dynamic_collision() {
        /* upstream b9bf readrnx oracle with `-GL1W=0.25`: shift is added before
         * the blank/value test and before the dynamic C1/P1 competition. It hits
         * every measurement kind whose converted code is 1W, so blank P1 becomes
         * 0.25 and can win the primary slot. */
        let obs = read_rinex2_obs_str_opt(
            include_str!("../tests/data/rinex2_dynamic_collision.obs"),
            "-GL1W=0.25",
        )
        .unwrap();
        assert_eq!(obs[0].p[0], 20_000_001.25);
        assert_eq!(obs[0].code[0], packed2("1W"));
        assert_eq!(obs[0].l[0], 100_000.25);
        assert_eq!(obs[0].d[0], -99.75f32 as f64);
        assert_eq!(obs[0].snr[0], 40.25);
        assert_eq!(obs[0].p[5], 20_000_000.0);
        assert_eq!(obs[0].code[5], packed2("1C"));
        assert_eq!(obs[2].p[0], 0.25);
        assert_eq!(obs[2].code[0], packed2("1W"));
        assert_eq!(obs[2].l[0], 100_020.25);
        assert_eq!(obs[2].d[0], -101.75f32 as f64);
        assert_eq!(obs[2].snr[0], 40.45);
        assert_eq!(obs[2].p[5], 20_000_021.0);
        assert_eq!(obs[2].code[5], packed2("1C"));

        /* `-GL1C=0.25` does not shift L1/D1/S1 in ver2.10 because upstream's
         * integer-scaled `ver >= 2.12` comparison is always true and maps those
         * generic labels to 1W. It does turn blank C1 into 0.25, making C1 win. */
        let shifted_c1 = read_rinex2_obs_str_opt(
            include_str!("../tests/data/rinex2_dynamic_collision.obs"),
            "-GL1C=0.25",
        )
        .unwrap();
        assert_eq!(shifted_c1[1].p[0], 0.25);
        assert_eq!(shifted_c1[1].code[0], packed2("1C"));
        assert_eq!(shifted_c1[1].l[0], 100_010.0);
        assert_eq!(shifted_c1[1].d[0], -101.0f32 as f64);
        assert_eq!(shifted_c1[1].snr[0], 40.1);
        assert_eq!(shifted_c1[1].p[5], 20_000_011.0);
        assert_eq!(shifted_c1[1].code[5], packed2("1W"));
    }
    #[test]
    fn rinex2_ver212_uses_static_extended_assignment() {
        /* upstream b9bf readrnx oracle on rinex2_static212.obs: ver>=2.12 uses
         * the header-time pos[] assignment, not the ver<=2.11 per-epoch value
         * competition. CA/1C wins slot0; P1+L1 share 1W and spill together to
         * slot5 even when CA/LA are blank. */
        let obs = read_rinex2_obs_str(include_str!("../tests/data/rinex2_static212.obs")).unwrap();
        assert_eq!(obs.len(), 2);
        assert_eq!(obs[0].p[0], 20_000_000.0);
        assert_eq!(obs[0].code[0], packed2("1C"));
        assert_eq!(obs[0].l[0], 100_000.0);
        assert_eq!(obs[0].p[5], 20_000_001.0);
        assert_eq!(obs[0].code[5], packed2("1W"));
        assert_eq!(obs[0].l[5], 100_001.0);
        assert_eq!(obs[1].p[0], 0.0);
        assert_eq!(obs[1].code[0], 0);
        assert_eq!(obs[1].l[0], 0.0);
        assert_eq!(obs[1].p[5], 20_000_011.0);
        assert_eq!(obs[1].code[5], packed2("1W"));
        assert_eq!(obs[1].l[5], 100_011.0);
    }
    #[test]
    fn rinex2_blank_phase_slip_is_restored_on_next_valid_phase() {
        /* upstream b9bf readrnx oracle on rinex2_blank_slip.obs: the slip bit on
         * a blank L1 is cached and re-applied to the next valid phase epoch. */
        let obs = read_rinex2_obs_str(include_str!("../tests/data/rinex2_blank_slip.obs")).unwrap();
        assert_eq!(obs.len(), 3);
        assert_eq!(obs[0].l[0], 0.0);
        assert_eq!(obs[0].lli[0], 0);
        assert_eq!(obs[1].l[0], 100_000.0);
        assert_eq!(obs[1].lli[0] & 1, 1);
        assert_eq!(obs[2].l[0], 100_010.0);
        assert_eq!(obs[2].lli[0] & 1, 0);
    }
}
