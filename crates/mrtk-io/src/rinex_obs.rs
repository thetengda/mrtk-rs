//! RINEX 3 observation file reading.
//! fidelity: src/data/mrtk_rinex.c decode_obsh/decode_obsdata semantics (blank=0.0, LLI bit0=slip)

use crate::sig::{satno, NEXOBS, NFREQ};

/// observation storage slots — the upstream b9bf build uses NFREQ=5 primary
/// slots plus NEXOBS=5 spill slots.
pub const NOBSSLOT: usize = NFREQ + NEXOBS;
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
    pub l: [f64; NOBSSLOT],
    pub p: [f64; NOBSSLOT],
    pub d: [f64; NOBSSLOT],
    pub snr: [f64; NOBSSLOT],
    pub lli: [u8; NOBSSLOT],
    /// RINEX obs-type code per slot (two chars packed, 0 = none)
    pub code: [u16; NOBSSLOT],
    /// receiver number that read the record — fidelity: obsd_t.rcv (1-based)
    pub rcv: u8,
    /// facility id of the epoch line (0 when blank) — fidelity: obsd_t.facility,
    /// the trailing column after the satellite count in RINEX 3 epoch headers
    pub facility: u8,
}

/// Quantize a dBHz input the way upstream `obsd_t::SNR` stores it: uint16
/// units of 0.001 dBHz. The RINEX-facing Rust representation remains dBHz
/// as f64, but preserving the storage quantum is required for consumers to see
/// the same values as upstream. The modulo conversion intentionally preserves
/// the upstream uint16 wrap for values above 65.535 dBHz.
pub fn obsd_snr_dbhz(snr: f64) -> f64 {
    if snr < 0.0 || snr >= 100.0 {
        return 0.0;
    }
    let scaled = (snr / 0.001 + 0.5).trunc() as i64;
    (scaled as u16) as f64 * 0.001
}

/// sort and unique observation rows. fidelity: upstream sortobs — rows sort by
/// time (within DTTOL ties), receiver, satellite; exact duplicate
/// sat+rcv+time rows keep the first sorted row. Returns the DTTOL epoch count.
pub fn sortobs(obs: &mut Vec<Obs>) -> usize {
    const DTTOL: f64 = 0.025;
    if obs.is_empty() {
        return 0;
    }
    obs.sort_by(|a, b| {
        let tt = a.time.timediff(&b.time);
        if tt.abs() > DTTOL {
            return if tt < 0.0 {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        a.rcv.cmp(&b.rcv).then_with(|| a.sat.cmp(&b.sat))
    });
    let mut out: Vec<Obs> = Vec::with_capacity(obs.len());
    for row in obs.drain(..) {
        let duplicate = out.last().is_some_and(|last| {
            last.sat == row.sat && last.rcv == row.rcv && row.time.timediff(&last.time) == 0.0
        });
        if !duplicate {
            out.push(row);
        }
    }
    *obs = out;
    let mut epochs = 0usize;
    let mut i = 0usize;
    while i < obs.len() {
        epochs += 1;
        let mut j = i + 1;
        while j < obs.len() && obs[j].time.timediff(&obs[i].time) <= DTTOL {
            j += 1;
        }
        i = j;
    }
    epochs
}

impl Default for Obs {
    fn default() -> Self {
        Obs {
            time: Gtime::default(),
            sat: 0,
            l: [0.0; NOBSSLOT],
            p: [0.0; NOBSSLOT],
            d: [0.0; NOBSSLOT],
            snr: [0.0; NOBSSLOT],
            lli: [0; NOBSSLOT],
            code: [0; NOBSSLOT],
            rcv: 1,
            facility: 0,
        }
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
    /// per system: ordered obs type labels ("C1C",...) plus each type's assigned storage
    /// slot — fidelity: rinex.c set_index pos[], -1 when the type loses the priority
    /// competition for its band slot or maps outside NFREQ
    obs_types: Vec<(NavSys, Vec<String>, Vec<i32>, Vec<f64>)>,
}

/// navsys -> upstream system bits for the sigplan tables
fn sys_bits(sys: NavSys) -> u32 {
    use crate::sigplan::*;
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

/// fidelity: rinex.c set_index — every header type gets its band slot from
/// code2freq_idx under the default plan and its priority from getcodepri. Each
/// primary slot keeps the highest-priority type and all types sharing its code;
/// distinct losing codes then spill into the extended slots in header order.
/// Phase-shift options follow the upstream `-xLnn=shift` parse; the shift is
/// stored per header type and applied by the observation-data reader.
fn assign_slots(
    sys: NavSys,
    types: &[String],
    opt: &str,
    plan: Option<&crate::sigplan::SigPlan>,
) -> (Vec<i32>, Vec<f64>) {
    use crate::sigplan::{code2freq_idx, getcodepri, obs2code};
    let bits = sys_bits(sys);
    let n = types.len();
    let mut idx = vec![0i32; n];
    let mut pri = vec![0i32; n];
    let mut pos = vec![-1i32; n];
    let mut code = vec![0u8; n];
    for (i, t) in types.iter().enumerate() {
        // rinex obs type labels are C1C/L1C/... — the code is the last two chars
        let label = if t.len() >= 3 {
            &t[t.len() - 2..]
        } else {
            t.as_str()
        };
        code[i] = obs2code(label);
        idx[i] = code2freq_idx(bits, code[i], plan);
        pri[i] = getcodepri(bits, code[i], opt, plan);
    }
    for slot in 0..NFREQ as i32 {
        let mut k: i32 = -1;
        for j in 0..n {
            if idx[j] == slot && pri[j] != 0 && (k < 0 || pri[j] > pri[k as usize]) {
                k = j as i32;
            }
        }
        if k < 0 {
            continue;
        }
        for j in 0..n {
            if code[j] == code[k as usize] {
                pos[j] = slot;
            }
        }
    }
    for ext in 0..NEXOBS {
        let mut first = n;
        for j in 0..n {
            if code[j] != 0 && pri[j] != 0 && pos[j] < 0 {
                first = j;
                break;
            }
        }
        if first >= n {
            break;
        }
        for k in 0..n {
            if code[k] == code[first] {
                pos[k] = (NFREQ + ext) as i32;
            }
        }
    }
    let mut shift = vec![0.0; n];
    let prefix = match sys {
        NavSys::Gps => "GL",
        NavSys::Glo => "RL",
        NavSys::Gal => "EL",
        NavSys::Qzs => "JL",
        NavSys::Sbs => "SL",
        NavSys::Cmp => "CL",
        NavSys::Irn => "IL",
    };
    for (dash, _) in opt.match_indices('-') {
        let rest = &opt[dash + 1..];
        let Some(rest) = rest.strip_prefix(prefix) else {
            continue;
        };
        if rest.len() < 3 || !rest.as_bytes()[2..].starts_with(b"=") {
            continue;
        }
        let sig = &rest.as_bytes()[..2];
        let Some(value) = scanf_float_prefix(&rest[3..]) else {
            continue;
        };
        for (i, t) in types.iter().enumerate() {
            let tb = t.as_bytes();
            if tb.len() >= 3 && tb[tb.len() - 2..] == *sig {
                shift[i] = value;
            }
        }
    }
    (pos, shift)
}

/// Parse the leading `%lf`-style decimal token of an option value. upstream
/// uses sscanf and therefore accepts a valid numeric prefix rather than
/// requiring the remainder of the option to end at the number.
pub(crate) fn scanf_float_prefix(s: &str) -> Option<f64> {
    let s = s.trim_start();
    let bytes = s.as_bytes();
    let mut end = 0;
    if matches!(bytes.first(), Some(b'+') | Some(b'-')) {
        end = 1;
    }
    let mut digits = 0;
    while bytes.get(end).is_some_and(|b| b.is_ascii_digit()) {
        end += 1;
        digits += 1;
    }
    if bytes.get(end) == Some(&b'.') {
        end += 1;
        while bytes.get(end).is_some_and(|b| b.is_ascii_digit()) {
            end += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e') | Some(b'E')) {
        let exp_start = end;
        end += 1;
        if matches!(bytes.get(end), Some(b'+') | Some(b'-')) {
            end += 1;
        }
        let mut exp_digits = 0;
        while bytes.get(end).is_some_and(|b| b.is_ascii_digit()) {
            end += 1;
            exp_digits += 1;
        }
        if exp_digits == 0 {
            end = exp_start;
        }
    }
    s[..end].parse().ok()
}

fn parse_header(
    lines: &mut std::str::Lines,
    opt: &str,
    plan: Option<&crate::sigplan::SigPlan>,
) -> Result<(Header, f64), MrtkError> {
    let mut obs_types: Vec<(NavSys, Vec<String>, Vec<i32>, Vec<f64>)> = Vec::new();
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
                        Some(cont) if cont.starts_with("      ") => {
                            collect(cont, &mut types, ntypes)
                        }
                        _ => break,
                    }
                }
                let (pos, shift) = assign_slots(sys, &types, opt, plan);
                obs_types.push((sys, types, pos, shift));
            }
        } else if line.contains("END OF HEADER") {
            break;
        }
    }
    if ver < 3.0 {
        return Err(MrtkError::Parse(format!(
            "rinex obs ver {ver} unsupported (this parser starts at RINEX 3)"
        )));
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
    let lli = line
        .chars()
        .nth(s + 14)
        .and_then(|c| c.to_digit(10))
        .unwrap_or(0) as u8;
    let ss = line
        .chars()
        .nth(s + 15)
        .and_then(|c| c.to_digit(10))
        .unwrap_or(0) as u8;
    (val, lli, ss)
}

/// Read a RINEX 3.x observation file into per-satellite epoch observations.
/// fidelity: readrnx rcv parameter — receiver number stored on every record (VRS
/// multi-receiver files distinguish batches by it). read_rinex_obs delegates with rcv=1.
pub fn read_rinex_obs_rcv(path: &Path, rcv: u8) -> Result<Vec<Obs>, MrtkError> {
    let mut v = read_rinex_obs(path)?;
    for o in v.iter_mut() {
        o.rcv = rcv;
    }
    Ok(v)
}

pub fn read_rinex_obs(path: &Path) -> Result<Vec<Obs>, MrtkError> {
    read_rinex_obs_file_opt(path, "")
}

/// fidelity: readrnxfile opt path — file input with the same signal-priority
/// options as readrnxfp, including gzip-transparent reading.
pub fn read_rinex_obs_file_opt(path: &Path, opt: &str) -> Result<Vec<Obs>, MrtkError> {
    read_rinex_obs_file_opt_plan(path, opt, None)
}

/// fidelity: readrnxfp with nav->sigplan — the run's signal plan chooses the
/// band stored in each observation slot before priority competition.
pub fn read_rinex_obs_file_opt_plan(
    path: &Path,
    opt: &str,
    plan: Option<&crate::sigplan::SigPlan>,
) -> Result<Vec<Obs>, MrtkError> {
    let bytes = crate::read_file_maybe_gz(path)?;
    let text = String::from_utf8_lossy(&bytes);
    read_rinex_obs_opt_plan(&text, opt, None, None, plan)
}

pub fn read_rinex_obs_str(text: &str) -> Result<Vec<Obs>, MrtkError> {
    read_impl(text, "", None, None, None, false)
}

/// fidelity: input_rnxctr/readrnxobsb streaming semantics — parse rows as
/// independent epoch events without the whole-file readrnxobs slip cache.
/// Conversion callers apply their own convobs save_slips/rest_slips state, so
/// blank-phase LLI bits remain visible on the blank row and are also remembered
/// for the next valid phase.
pub fn read_rinex_obs_str_stream(text: &str) -> Result<Vec<Obs>, MrtkError> {
    read_impl(text, "", None, None, None, true)
}

/// fidelity: readrnx opt + readrnxt time window — opt carries the -xLnn signal
/// priority overrides into set_index; ts/te screen epochs (inclusive) when set.
pub fn read_rinex_obs_opt(
    text: &str,
    opt: &str,
    ts: Option<mrtk_core::time::Gtime>,
    te: Option<mrtk_core::time::Gtime>,
) -> Result<Vec<Obs>, MrtkError> {
    read_impl(text, opt, ts, te, None, false)
}

/// fidelity: readrnxobs with the caller-owned signal plan. `None` is the
/// default layout used by legacy direct-reader call sites.
pub fn read_rinex_obs_opt_plan(
    text: &str,
    opt: &str,
    ts: Option<mrtk_core::time::Gtime>,
    te: Option<mrtk_core::time::Gtime>,
    plan: Option<&crate::sigplan::SigPlan>,
) -> Result<Vec<Obs>, MrtkError> {
    read_impl(text, opt, ts, te, plan, false)
}

fn read_impl(
    text: &str,
    opt: &str,
    ts: Option<mrtk_core::time::Gtime>,
    te: Option<mrtk_core::time::Gtime>,
    plan: Option<&crate::sigplan::SigPlan>,
    stream: bool,
) -> Result<Vec<Obs>, MrtkError> {
    let mut lines = text.lines();
    let (header, _ver) = parse_header(&mut lines, opt, plan)?;
    let mut out = Vec::new();
    // fidelity: saveslips/restslips — per-(sat,slot) pending-slip cache (#504):
    // a slip flagged on a BLANK phase stays pending until the first valid phase
    let mut slips = vec![vec![0u8; NOBSSLOT]; 221];

    while let Some(line) = lines.find(|l| l.starts_with('>')) {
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
        // fidelity: decode_obsepoch — optional facility id trailing the satellite count
        let facility: u8 = padded[35..38].trim().parse().unwrap_or(0);
        if flag > 1 || nsat == 0 {
            // event flag: skip nsat following lines
            for _ in 0..nsat {
                lines.next();
            }
            continue;
        }
        // fidelity: readrnxt time screening — out-of-window epochs are still PARSED and
        // still feed the slip cache (upstream test comment: "blank+LLI epoch outside the
        // time window: carried by the slip cache"); only the output records are dropped
        let in_window = ts.is_none_or(|t| time.timediff(&t) >= -1e-3)
            && te.is_none_or(|t| time.timediff(&t) <= 1e-3);
        for _ in 0..nsat {
            let Some(ol) = lines.next() else { break };
            if ol.len() < 3 {
                continue;
            }
            let c = ol.chars().next().unwrap();
            let Some(sys) = sys_from_char(c) else {
                continue;
            };
            let prn: i32 = ol[1..3].trim().parse().unwrap_or(0);
            // fidelity: rinex3 satellite numbering — QZSS Jnn = prn+192, SBAS Snn = prn+100
            let prn = if sys == NavSys::Qzs {
                prn + 192
            } else if sys == NavSys::Sbs {
                prn + 100
            } else {
                prn
            };
            let sat = satno(sys, prn);
            if sat == 0 {
                continue;
            }
            let mut obs = Obs {
                time,
                sat,
                facility,
                ..Default::default()
            };
            let Some((_, types, poss, shifts)) =
                header.obs_types.iter().find(|(s, _, _, _)| *s == sys)
            else {
                continue;
            };
            for (i, tlabel) in types.iter().enumerate() {
                let (raw_val, lli, ss) = parse_field3(ol, i);
                // fidelity: upstream adds ind->shift[i] immediately after str2num,
                // before blank detection and before dispatching C/L/D/S. This makes
                // the nominal phase shift affect every measurement kind sharing the
                // code suffix, and even turns a blank field into +shift.
                let val = raw_val + shifts.get(i).copied().unwrap_or(0.0);
                if val == 0.0 {
                    // fidelity #504: a blank phase may still carry the slip — keep
                    // LLI_SLIP so the slip cache moves it to the next valid phase
                    if tlabel.len() >= 3 && tlabel.as_bytes()[0] == b'L' {
                        let p0 = poss.get(i).copied().unwrap_or(-1);
                        if p0 >= 0 {
                            obs.lli[p0 as usize] |= lli & 1;
                        }
                    }
                    continue;
                }
                if tlabel.len() < 3 {
                    continue;
                }
                let kind = tlabel.as_bytes()[0];
                // fidelity: storage slot from the header-time priority competition,
                // not a per-field preference lookup
                let p = poss.get(i).copied().unwrap_or(-1);
                if p < 0 {
                    continue;
                }
                let slot = p as usize;
                match kind {
                    b'C' => obs.p[slot] = val,
                    b'L' => {
                        obs.l[slot] = val;
                        obs.lli[slot] = lli & 3;
                    }
                    // fidelity: upstream obsd_t stores Doppler as float even
                    // though phase/pseudorange are double.
                    b'D' => obs.d[slot] = (val as f32) as f64,
                    b'S' => obs.snr[slot] = obsd_snr_dbhz(val),
                    _ => {}
                }
                let _ = ss;
                let cb = tlabel.as_bytes();
                obs.code[slot] = ((cb[1] as u16) << 8) | cb[2] as u16;
            }
            // fidelity: whole-file readrnxobs saveslips/restslips — harvest any slip
            // bits (incl. blank-phase ones) into the pending cache, then apply them
            // to valid phases and clear. In streaming conversion this cache is
            // intentionally skipped because convobs owns the slip state there.
            let si = (obs.sat - 1) as usize;
            if !stream && si < slips.len() {
                for f in 0..NOBSSLOT {
                    if obs.lli[f] & 1 != 0 {
                        slips[si][f] |= 1;
                    }
                }
                for f in 0..NOBSSLOT {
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
            if in_window {
                out.push(obs);
            }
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
    fn colliding_codes_use_upstream_primary_and_extended_slots() {
        /* upstream b9bf readrnx oracle compiled with NFREQ=5,NEXOBS=5 on the
        development host: slot0=C1C, slot1=L2W, slot2=L5Q; losing distinct
        codes spill in header order to slots5..9 (C1W,C1L,C2L,C2C,C5X). */
        let mut types = Vec::new();
        for suffix in ["1C", "1W", "1L", "2W", "2L", "2C", "5Q", "5X"] {
            for kind in ['C', 'L', 'D', 'S'] {
                types.push(format!("{kind}{suffix}"));
            }
        }
        let chunks: Vec<_> = types.chunks(13).collect();
        let mut file = String::from(
            "     3.04           OBSERVATION DATA    M                   RINEX VERSION / TYPE\n",
        );
        let first = format!("G  {:3}", types.len());
        file.push_str(&format!(
            "{:<60}SYS / # / OBS TYPES\n",
            chunks[0].iter().fold(first, |mut acc, t| {
                acc.push(' ');
                acc.push_str(&format!("{t:<3}"));
                acc
            })
        ));
        for chunk in &chunks[1..] {
            file.push_str(&format!(
                "{:<60}SYS / # / OBS TYPES\n",
                chunk.iter().fold(String::from("      "), |mut acc, t| {
                    acc.push(' ');
                    acc.push_str(&format!("{t:<3}"));
                    acc
                })
            ));
        }
        file.push_str(&format!("{:60}END OF HEADER\n", ""));
        file.push_str("> 2024 01 02 00 00  0.0000000  0  1\n");
        let mut record = String::from("G01");
        for (i, t) in types.iter().enumerate() {
            let value = match t.as_bytes()[0] {
                b'C' => 20_000_000.0 + i as f64,
                b'L' => 100_000.0 + i as f64,
                b'D' => -100.0 - i as f64,
                _ => 40.0 + i as f64 / 100.0,
            };
            record.push_str(&format!("{value:14.3}  "));
        }
        record.push('\n');
        file.push_str(&record);
        let obs = read_rinex_obs_str(&file).unwrap();
        assert_eq!(obs.len(), 1);
        assert_eq!(obs[0].p.get(5).copied(), Some(20_000_004.0));
        assert_eq!(obs[0].p.get(6).copied(), Some(20_000_008.0));
        assert_eq!(obs[0].p.get(7).copied(), Some(20_000_016.0));
        assert_eq!(obs[0].p.get(8).copied(), Some(20_000_020.0));
        assert_eq!(obs[0].p.get(9).copied(), Some(20_000_028.0));
        assert_eq!(obs[0].p[0], 20_000_000.0);
        assert_eq!(obs[0].l[0], 100_001.0);
        assert_eq!(obs[0].d[0], -102.0f32 as f64);
        assert_eq!(obs[0].snr[0], 40.030);
        assert_eq!(obs[0].p[1], 20_000_012.0);
        assert_eq!(obs[0].l[1], 100_013.0);
        assert_eq!(obs[0].p[2], 20_000_024.0);
        assert_eq!(obs[0].l[2], 100_025.0);
        let packed = |s: &str| {
            let b = s.as_bytes();
            ((b[0] as u16) << 8) | b[1] as u16
        };
        assert_eq!(obs[0].code[0], packed("1C"));
        assert_eq!(obs[0].code[1], packed("2W"));
        assert_eq!(obs[0].code[2], packed("5Q"));
        assert_eq!(obs[0].code[3], 0);
        assert_eq!(obs[0].code[4], 0);
        assert_eq!(obs[0].code[5], packed("1W"));
        assert_eq!(obs[0].code[6], packed("1L"));
        assert_eq!(obs[0].code[7], packed("2L"));
        assert_eq!(obs[0].code[8], packed("2C"));
        assert_eq!(obs[0].code[9], packed("5X"));
        assert_eq!(obs[0].snr[5], 40.070);
        assert_eq!(obs[0].snr[9], 40.310);
        assert_eq!(obs[0].d[9], -130.0f32 as f64);

        /* upstream with `-GL1C=0.25`: the priority option rejects the other L1
        codes before extended assignment, so spill compression starts at C2L;
        the shift itself is added to every C/L/D/S measurement sharing 1C. */
        let shifted = read_rinex_obs_opt(&file, "-GL1C=0.25", None, None).unwrap();
        assert_eq!(shifted[0].p[0], 20_000_000.25);
        assert_eq!(shifted[0].l[0], 100_001.25);
        assert_eq!(shifted[0].d[0], -101.75f32 as f64);
        assert_eq!(shifted[0].snr[0], 40.280);
        assert_eq!(shifted[0].code[5], packed("2L"));
        assert_eq!(shifted[0].p[5], 20_000_016.0);
        assert_eq!(shifted[0].code[6], packed("2C"));
        assert_eq!(shifted[0].p[6], 20_000_020.0);
        assert_eq!(shifted[0].code[7], packed("5X"));
        assert_eq!(shifted[0].p[7], 20_000_028.0);
        assert_eq!(shifted[0].code[8], 0);
        assert_eq!(shifted[0].code[9], 0);
    }

    #[test]
    fn phase_shift_option_matches_upstream_measurement_quirks() {
        /* upstream b9bf readrnx oracle with opt `-GL1C=0.25`: the shift is added
        before type dispatch, so C/L/D/S fields sharing code suffix 1C all move by
        +0.25. A blank phase is not protected either: str2num yields 0 and the
        stored phase becomes +0.25. This is an upstream quirk, not a Rust design
        choice. */
        let header = concat!(
            "     3.04           OBSERVATION DATA    M                   RINEX VERSION / TYPE\n",
            "G    4 C1C L1C D1C S1C                                      SYS / # / OBS TYPES\n",
            "                                                            END OF HEADER\n",
            "> 2024 01 02 00 00  0.0000000  0  1\n",
        );
        let full = format!(
            "{}G01{:14.3}  {:14.3}  {:14.3}  {:14.3}  \n",
            header, 20_000_000.0, 100_001.0, -102.0, 40.03
        );
        let obs = read_rinex_obs_opt(&full, "-GL1C=0.25", None, None).unwrap();
        assert_eq!(obs[0].p[0], 20_000_000.25);
        assert_eq!(obs[0].l[0], 100_001.25);
        assert_eq!(obs[0].d[0], (-101.75f32) as f64);
        assert_eq!(obs[0].snr[0], 40.280);

        let blank = format!(
            "{}G01{:14.3}  {:16}{:14.3}  {:14.3}  \n",
            header, 20_000_000.0, "", -102.0, 40.03
        );
        let obs = read_rinex_obs_opt(&blank, "-GL1C=0.25", None, None).unwrap();
        assert_eq!(obs[0].l[0], 0.25, "upstream blank-plus-shift quirk");
    }

    #[test]
    fn obsd_snr_dbhz_matches_upstream_uint16_storage_examples() {
        /* oracle expression compiled from b9bf snr_val on the development
        host: (uint16_t)(snr/0.001+0.5), then consumers multiply by 0.001. */
        assert_eq!(obsd_snr_dbhz(42.1234), 42.123);
        assert_eq!(obsd_snr_dbhz(42.1235), 42.124);
        assert_eq!(obsd_snr_dbhz(65.5355), 0.0);
        assert_eq!(obsd_snr_dbhz(70.0), 4.464);
        assert_eq!(obsd_snr_dbhz(99.999), 34.463);
        assert_eq!(obsd_snr_dbhz(-0.1), 0.0);
        assert_eq!(obsd_snr_dbhz(100.0), 0.0);
    }

    #[test]
    fn snr_and_lli_use_upstream_storage_resolution() {
        let mut record = String::from("G01");
        for (value, lli) in [
            (22345678.123, 0),
            (123456.7893, 7),
            (-1234.5, 0),
            (45.1234, 0),
        ] {
            record.push_str(&format!("{:14.4}{} ", value, lli));
        }
        record.push('\n');
        let file = format!(
            "{}{}",
            concat!(
                "     3.04           OBSERVATION DATA    M                   RINEX VERSION / TYPE\n",
                "G    4 C1C L1C D1C S1C                                      SYS / # / OBS TYPES\n",
                "                                                            END OF HEADER\n",
                "> 2024 03 15 02 00 00.0000000  0  1\n"
            ),
            record
        );
        let obs = read_rinex_obs_str(&file).unwrap();
        assert_eq!(obs.len(), 1);
        /* upstream obsd_t stores SNR as uint16 in units of 0.001 dBHz; the
        RINEX-facing Rust row keeps dBHz units but must preserve that upstream
        storage resolution. */
        assert_eq!(obs[0].snr[0], 45.123);
        /* upstream keeps the low two RINEX LLI bits, not only the boolean slip bit. */
        assert_eq!(obs[0].lli[0], 3);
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
