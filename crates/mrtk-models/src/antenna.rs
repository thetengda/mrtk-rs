//! Antenna phase center parameters: antex parser + pcv models.
//! fidelity: mrtk_antenna.c readantex/searchpcv/antmodel/antmodel_s/interpvar/decodefn.
//! NFREQPCV=12 slots (upstream mrtk_foundation.h). azimuth-dependent terms unsupported
//! upstream and here.
use mrtk_core::time::Gtime;
use mrtk_nav::satpos::{satsys, NavSys};
use std::path::Path;

pub const NFREQPCV: usize = 12;

/// antenna phase center parameters. fidelity: pcv_t
#[derive(Debug, Clone, Default)]
pub struct Pcv {
    /// antenna type+radome (20 chars as read)
    pub atype: String,
    /// serial/satellite code (20 chars as read)
    pub code: String,
    /// satellite number, 0 for receiver antennas
    pub sat: i32,
    /// valid-from/to (zero time = unbounded)
    pub ts: Gtime,
    pub te: Gtime,
    /// phase center offset per frequency slot: receiver {e,n,u} / satellite {x,y,z} (m)
    pub off: [[f64; 3]; NFREQPCV],
    /// phase center variation per slot, resampled to the uniform 5deg receiver /
    /// 1deg satellite grid by decodefn (m)
    pub var: [[f64; 19]; NFREQPCV],
}

// fidelity: mrtklib mrtk_nav.c:729 — upstream compaction shares slots across
// constellations by frequency number (f1→0 for GPS/GAL/QZS/SBS/CMP/BD2 alike),
// NOT the RTKLIB-standard per-system layout. this governs BOTH the ANTEX
// reader storage and the correction lookup, so a wrong mapping scrambles the
// whole receiver-PCV table (the root cause of the antenna evidence matrix).
pub fn freq_num2ant_idx(sys: NavSys, freq_num: i32) -> i32 {
    use NavSys::*;
    let anyf1 = matches!(sys, Gps | Gal | Qzs | Sbs | Cmp);
    let anyf5 = anyf1;
    if anyf1 && freq_num == 1 {
        0
    } else if matches!(sys, Gps | Qzs) && freq_num == 2 {
        1
    } else if anyf5 && freq_num == 5 {
        2
    } else if sys == Glo && (freq_num == 1 || freq_num == 4) {
        3
    } else if matches!(sys, Cmp) && freq_num == 2 {
        4
    } else if matches!(sys, Gal | Qzs) && freq_num == 6 {
        5
    } else if matches!(sys, Cmp) && freq_num == 6 {
        6
    } else if sys == Glo && (freq_num == 2 || freq_num == 6) {
        7
    } else if matches!(sys, Cmp) && freq_num == 7 {
        8
    } else if sys == Glo && freq_num == 3 {
        9
    } else if matches!(sys, Gal | Cmp) && freq_num == 7 {
        8
    } else if matches!(sys, Gal | Cmp) && freq_num == 8 {
        10
    } else {
        -1
    }
}

/// fidelity: decodef — whitespace-separated fields scaled mm to m (x1e-3)
fn decodef(p: &str, n: usize) -> Vec<f64> {
    p.split_whitespace()
        .take(n)
        .map(|v| v.parse::<f64>().unwrap_or(0.0) * 1e-3)
        .collect()
}

/// fidelity: decodefn — resample the zenith grid onto the uniform output grid with
/// linear interpolation at fractional source positions; flat-extrapolate the tail.
fn decodefn(p: &str, n: usize, start: f64, stride: f64, end: f64) -> (Vec<f64>, usize) {
    let line = p.trim_end();
    let samples = decodef(line, 256);
    if samples.is_empty() {
        return (vec![0.0; n], 0);
    }
    let count = samples.len();
    let last = end.min((count - 1) as f64);
    let mut v = vec![0.0; n];
    for i in 0..n {
        let index = start + i as f64 * stride;
        let u = index.max(0.0).min(last);
        let j = u as usize;
        let next = if j + 1 < count { j + 1 } else { j };
        v[i] = samples[j] + (u - j as f64) * (samples[next] - samples[j]);
        if index >= last {
            return (v, i + 1);
        }
    }
    (v, n)
}

/// fidelity: readantex — parse antex .atx file. satellite antennas keyed by pcv.sat,
/// receiver antennas by type string. VALID FROM/UNTIL gate searchpcv.
pub fn read_antex(path: &Path) -> Result<Vec<Pcv>, mrtk_core::MrtkError> {
    let text = std::fs::read_to_string(path)?;
    let mut out = Vec::new();
    let mut pcv = Pcv::default();
    let (mut zen1, mut zen2, mut dzen) = (0.0f64, 90.0f64, 5.0f64);
    let mut state = false;
    let mut idx: i32 = -1;

    for line in text.lines() {
        if line.len() < 60 || line[60.min(line.len())..].contains("COMMENT") {
            continue;
        }
        let tag = &line[60.min(line.len())..];
        if tag.contains("START OF ANTENNA") {
            pcv = Pcv::default();
            zen1 = 0.0;
            zen2 = 90.0;
            dzen = 5.0;
            state = true;
        }
        if tag.contains("END OF ANTENNA") {
            out.push(pcv.clone());
            state = false;
        }
        if !state {
            continue;
        }
        if tag.contains("TYPE / SERIAL NO") {
            pcv.atype = line[..20.min(line.len())].trim_end().to_string();
            pcv.code = line[20.min(line.len())..40.min(line.len())].to_string();
            // satellite antenna: code positions 3+ blank-padded then a sat id
            if line.len() >= 28 && line[23..28].trim().is_empty() {
                if let Some(sat) = crate::antenna::satid2no(pcv.code.trim_start()) {
                    pcv.sat = sat;
                    zen2 = 18.0;
                    dzen = 1.0;
                }
            }
        } else if tag.contains("ZEN1 / ZEN2 / DZEN") {
            let mut it = line.split_whitespace();
            zen1 = it.next().and_then(|v| v.parse().ok()).unwrap_or(zen1);
            zen2 = it.next().and_then(|v| v.parse().ok()).unwrap_or(zen2);
            dzen = it.next().and_then(|v| v.parse().ok()).unwrap_or(dzen);
        } else if tag.contains("VALID FROM") {
            pcv.ts = parse_atx_time(line).unwrap_or_default();
        } else if tag.contains("VALID UNTIL") {
            pcv.te = parse_atx_time(line).unwrap_or_default();
        } else if tag.contains("START OF FREQUENCY") {
            let fnum: i32 = line[4..8.min(line.len())].trim().parse().unwrap_or(0);
            let sys = if pcv.sat != 0 {
                satsys(pcv.sat).0
            } else {
                // station antenna frequency ids carry the system letter at col 3
                let c = line.as_bytes().get(3).copied().unwrap_or(b'G');
                match c {
                    b'G' => NavSys::Gps,
                    b'R' => NavSys::Glo,
                    b'E' => NavSys::Gal,
                    b'C' => NavSys::Cmp,
                    b'J' => NavSys::Qzs,
                    b'S' => NavSys::Sbs,
                    b'I' => NavSys::Irn,
                    _ => NavSys::Gps,
                }
            };
            idx = freq_num2ant_idx(sys, fnum);
        } else if tag.contains("END OF FREQUENCY") {
            idx = -1;
        } else if tag.contains("NORTH / EAST / UP") {
            if idx < 0 || idx as usize >= NFREQPCV {
                continue;
            }
            let neu = decodef(line, 3);
            if neu.len() < 3 {
                continue;
            }
            let (x, y) = if pcv.sat != 0 { (0, 1) } else { (1, 0) };
            pcv.off[idx as usize][0] = neu[x];
            pcv.off[idx as usize][1] = neu[y];
            pcv.off[idx as usize][2] = neu[2];
        } else if line.contains("NOAZI") {
            if idx < 0 || idx as usize >= NFREQPCV || dzen <= 0.0 {
                continue;
            }
            let step = if pcv.sat != 0 { 1.0 } else { 5.0 };
            let body = &line[8.min(line.len())..];
            let (mut vals, filled) =
                decodefn(body, 19, -zen1 / dzen, step / dzen, (zen2 - zen1) / dzen);
            // flat-extrapolate unfilled tail (fidelity: upstream copy-forward loop)
            for i in filled..19 {
                if i > 0 {
                    vals[i] = vals[i - 1];
                }
            }
            pcv.var[idx as usize].copy_from_slice(&vals[..19]);
        }
    }
    // fidelity: readpcv frequency fallback copies. Receiver antennas reuse the
    // GPS calibration across compacted slots when the constellation-specific
    // frequency is absent; ordering matters because slot10 copies the already
    // backfilled slot2. GPS BLOCK IIF satellites additionally use G02 for L5.
    fn norm3(v: &[f64; 3]) -> f64 {
        (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
    }
    fn norm19(v: &[f64; 19]) -> f64 {
        v.iter().map(|x| x * x).sum::<f64>().sqrt()
    }
    for pcv in &mut out {
        if pcv.sat == 0 || !pcv.atype.contains("BLOCK IIF") {
            continue;
        }
        if norm3(&pcv.off[2]) == 0.0 && norm19(&pcv.var[2]) == 0.0 {
            pcv.off[2] = pcv.off[1];
            pcv.var[2] = pcv.var[1];
        }
    }
    for (idx, src) in [
        (2, 1),
        (3, 0),
        (4, 0),
        (5, 1),
        (6, 1),
        (7, 1),
        (8, 1),
        (9, 1),
        (10, 2),
    ] {
        for pcv in &mut out {
            if pcv.sat != 0 {
                continue;
            }
            if norm3(&pcv.off[idx]) == 0.0 && norm19(&pcv.var[idx]) == 0.0 {
                pcv.off[idx] = pcv.off[src];
                pcv.var[idx] = pcv.var[src];
            }
        }
    }
    Ok(out)
}

fn parse_atx_time(line: &str) -> Option<Gtime> {
    // "  2017     4    15    0     0      0.0000000" fixed columns
    let f: Vec<f64> = line[..43.min(line.len())]
        .split_whitespace()
        .filter_map(|v| v.parse().ok())
        .collect();
    if f.len() < 6 {
        return None;
    }
    Some(mrtk_core::time::epoch2time(&[
        f[0], f[1], f[2], f[3], f[4], f[5],
    ]))
}

/// satellite id string ("G01"/"R13"-ish) to internal sat number. fidelity: satid2no
pub fn satid2no(id: &str) -> Option<i32> {
    use mrtk_io::sig::{
        MAXPRNGPS, MAXPRNQZS, MAXPRNSBS, MINPRNCMP, MINPRNGAL, MINPRNGLO, MINPRNGPS, MINPRNIRN,
        MINPRNQZS, MINPRNSBS,
    };
    if let Ok(prn) = id.trim().parse::<i32>() {
        let sys = if (MINPRNGPS..=MAXPRNGPS).contains(&prn) {
            NavSys::Gps
        } else if (MINPRNSBS..=MAXPRNSBS).contains(&prn) {
            NavSys::Sbs
        } else if (MINPRNQZS..=MAXPRNQZS).contains(&prn) {
            NavSys::Qzs
        } else {
            return None;
        };
        let sat = mrtk_io::sig::satno(sys, prn);
        return (sat != 0).then_some(sat);
    }
    let b = id.as_bytes();
    if b.len() < 2 {
        return None;
    }
    let prn: i32 = id[1..].trim().parse().ok()?;
    let (sys, prn) = match b[0] {
        b'G' => (NavSys::Gps, prn + MINPRNGPS - 1),
        b'R' => (NavSys::Glo, prn + MINPRNGLO - 1),
        b'E' => (NavSys::Gal, prn + MINPRNGAL - 1),
        b'J' => (NavSys::Qzs, prn + MINPRNQZS - 1),
        b'C' => (NavSys::Cmp, prn + MINPRNCMP - 1),
        b'I' => (NavSys::Irn, prn + MINPRNIRN - 1),
        b'S' => (NavSys::Sbs, prn + 100),
        _ => return None,
    };
    let sat = mrtk_io::sig::satno(sys, prn);
    (sat != 0).then_some(sat)
}

/// fidelity: searchpcv — satellite match on sat+validity window; receiver match on
/// type-with-radome substring first, then type-without-radome prefix.
/// fidelity: readsap — read an ANTEX/SAP file and select each satellite's
/// first time-valid antenna into a MAXSAT-indexed table. Rust represents the
/// upstream zeroed `pcv0` fallback as None at the table slot.
pub fn readsap(path: &Path, time: Gtime) -> Result<Vec<Option<Pcv>>, mrtk_core::MrtkError> {
    let pcvs = read_antex(path)?;
    let mut out = vec![None; mrtk_io::bias_sinex::MAXSAT];
    for (sat, slot) in out.iter_mut().enumerate() {
        *slot = searchpcv((sat + 1) as i32, "", time, &pcvs).cloned();
    }
    Ok(out)
}

pub fn searchpcv<'a>(sat: i32, atype: &str, time: Gtime, pcvs: &'a [Pcv]) -> Option<&'a Pcv> {
    if sat != 0 {
        for pcv in pcvs {
            if pcv.sat != sat {
                continue;
            }
            if pcv.ts.sec != 0 && pcv.ts.timediff(&time) > 0.0 {
                continue;
            }
            if pcv.te.sec != 0 && pcv.te.timediff(&time) < 0.0 {
                continue;
            }
            return Some(pcv);
        }
        None
    } else {
        let types: Vec<&str> = atype.split_whitespace().take(2).collect();
        if types.is_empty() {
            return None;
        }
        // with radome: all tokens must appear in the pcv type
        'outer: for pcv in pcvs {
            for t in &types {
                if !pcv.atype.contains(t) {
                    continue 'outer;
                }
            }
            return Some(pcv);
        }
        // without radome: first token must prefix-match
        for pcv in pcvs {
            if pcv.atype.starts_with(types[0]) {
                return Some(pcv);
            }
        }
        None
    }
}

/// fidelity: interpvar — 5-degree grid linear interpolation with clamping
pub fn interpvar(ang: f64, var: &[f64; 19]) -> f64 {
    let a = ang / 5.0;
    let i = a as usize as i64;
    if i < 0 {
        return var[0];
    }
    if i >= 18 {
        return var[18];
    }
    let i = i as usize;
    var[i] * (1.0 - a + i as f64) + var[i + 1] * (a - i as f64)
}

/// fidelity: antmodel — receiver antenna range offset per frequency (m).
/// opt 0: offset only, 1: offset+pcv. azimuth-dependent terms unsupported (upstream).
pub fn antmodel(pcv: &Pcv, del: &[f64; 3], azel: &[f64; 2], opt: bool) -> [f64; NFREQPCV] {
    let cosel = azel[1].cos();
    let e = [azel[0].sin() * cosel, azel[0].cos() * cosel, azel[1].sin()];
    let mut dant = [0.0; NFREQPCV];
    for i in 0..NFREQPCV {
        let off = [
            pcv.off[i][0] + del[0],
            pcv.off[i][1] + del[1],
            pcv.off[i][2] + del[2],
        ];
        let dot = off[0] * e[0] + off[1] * e[1] + off[2] * e[2];
        dant[i] = -dot
            + if opt {
                interpvar(90.0 - azel[1].to_degrees(), &pcv.var[i])
            } else {
                0.0
            };
    }
    dant
}

/// fidelity: antmodel_s — satellite antenna pcv at nadir angle (rad). NOTE upstream
/// scales nadir by 5x because the satellite var grid is 1-degree while interpvar
/// divides by 5.
pub fn antmodel_s(pcv: &Pcv, nadir: f64) -> [f64; NFREQPCV] {
    let mut dant = [0.0; NFREQPCV];
    for i in 0..NFREQPCV {
        dant[i] = interpvar(nadir.to_degrees() * 5.0, &pcv.var[i]);
    }
    dant
}
