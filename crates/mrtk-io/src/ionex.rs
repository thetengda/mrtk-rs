//! IONEX TEC grid parser. fidelity: mrtk_ionex.c readtec/readionexh/readionexb —
//! lat/lon/hgt grid maps with exponent scaling, 9999 sentinel, rms maps matched by epoch,
//! wildcard expansion/combtec/DCB aux data, and iontec interpolation.
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_core::MrtkError;
use std::path::Path;

/// one tec map epoch. fidelity: tec_t
#[derive(Debug, Clone, Default)]
pub struct Tec {
    pub time: Gtime,
    pub ndata: [usize; 3],
    pub lats: [f64; 3],
    pub lons: [f64; 3],
    pub hgts: [f64; 3],
    pub rb: f64,
    /// tec values scaled by 10^exponent, layout i + ndata0*(j + ndata1*k)
    pub data: Vec<f64>,
    pub rms: Vec<f32>,
}

fn getindex(value: f64, range: &[f64; 3]) -> i32 {
    if range[2] == 0.0 {
        return 0;
    }
    if range[1] > 0.0 && (value < range[0] || range[1] < value) {
        return -1;
    }
    if range[1] < 0.0 && (value < range[1] || range[0] < value) {
        return -1;
    }
    ((value - range[0]) / range[2] + 0.5).floor() as i32
}

fn nitem(range: &[f64; 3]) -> usize {
    (getindex(range[1], range) + 1).max(0) as usize
}

fn dataindex(i: i32, j: i32, k: i32, ndata: &[usize; 3]) -> Option<usize> {
    if i < 0
        || i as usize >= ndata[0]
        || j < 0
        || j as usize >= ndata[1]
        || k < 0
        || k as usize >= ndata[2]
    {
        return None;
    }
    Some(i as usize + ndata[0] * (j as usize + ndata[1] * k as usize))
}

fn str2num(s: &str, i: usize, n: usize) -> f64 {
    s.get(i..(i + n).min(s.len()))
        .unwrap_or("")
        .trim()
        .parse()
        .unwrap_or(0.0)
}

struct Hdr {
    lats: [f64; 3],
    lons: [f64; 3],
    hgts: [f64; 3],
    rb: f64,
    nexp: f64,
    ver: f64,
    dcb: [f64; crate::bias_sinex::MAXSAT],
    dcb_rms: [f64; crate::bias_sinex::MAXSAT],
    has_dcb: bool,
}

fn read_header(lines: &[&str], pos: &mut usize) -> Hdr {
    let mut h = Hdr {
        lats: [0.0; 3],
        lons: [0.0; 3],
        hgts: [0.0; 3],
        rb: 0.0,
        nexp: -1.0,
        ver: 0.0,
        dcb: [0.0; crate::bias_sinex::MAXSAT],
        dcb_rms: [0.0; crate::bias_sinex::MAXSAT],
        has_dcb: false,
    };
    while *pos < lines.len() {
        let buff = lines[*pos];
        *pos += 1;
        if buff.len() < 60 {
            continue;
        }
        let label = &buff[60..];
        if label.starts_with("IONEX VERSION / TYPE") {
            if buff.as_bytes().get(20) == Some(&b'I') {
                h.ver = str2num(buff, 0, 8);
            }
        } else if label.starts_with("BASE RADIUS") {
            h.rb = str2num(buff, 0, 8);
        } else if label.starts_with("HGT1 / HGT2 / DHGT") {
            h.hgts = [
                str2num(buff, 2, 6),
                str2num(buff, 8, 6),
                str2num(buff, 14, 6),
            ];
        } else if label.starts_with("LAT1 / LAT2 / DLAT") {
            h.lats = [
                str2num(buff, 2, 6),
                str2num(buff, 8, 6),
                str2num(buff, 14, 6),
            ];
        } else if label.starts_with("LON1 / LON2 / DLON") {
            h.lons = [
                str2num(buff, 2, 6),
                str2num(buff, 8, 6),
                str2num(buff, 14, 6),
            ];
        } else if label.starts_with("EXPONENT") {
            h.nexp = str2num(buff, 0, 6);
        } else if label.starts_with("START OF AUX DATA")
            && buff.contains("DIFFERENTIAL CODE BIASES")
        {
            h.dcb.fill(0.0);
            h.dcb_rms.fill(0.0);
            h.has_dcb = true;
            while *pos < lines.len() {
                let aux = lines[*pos];
                *pos += 1;
                if aux.len() < 60 {
                    continue;
                }
                let aux_label = &aux[60..];
                if aux_label.starts_with("PRN / BIAS / RMS") {
                    let sat = crate::bias_sinex::satid2no(aux.get(3..6).unwrap_or(""));
                    if sat > 0 && (sat as usize) <= crate::bias_sinex::MAXSAT {
                        let idx = (sat - 1) as usize;
                        h.dcb[idx] = str2num(aux, 6, 10);
                        h.dcb_rms[idx] = str2num(aux, 16, 10);
                    }
                } else if aux_label.starts_with("END OF AUX DATA") {
                    break;
                }
            }
        } else if label.starts_with("END OF HEADER") {
            return h;
        }
    }
    h
}

fn parse_epoch(buff: &str) -> Option<Gtime> {
    let f: Vec<f64> = buff[..36.min(buff.len())]
        .split_whitespace()
        .filter_map(|v| v.parse().ok())
        .collect();
    if f.len() < 6 {
        return None;
    }
    Some(epoch2time(&[f[0], f[1], f[2], f[3], f[4], f[5]]))
}

fn parse_ionex_text(text: &str) -> (Vec<Tec>, Hdr) {
    let lines: Vec<&str> = text.lines().collect();
    let mut pos = 0usize;
    let h = read_header(&lines, &mut pos);
    let mut out: Vec<Tec> = Vec::new();
    let mut cur: Option<usize> = None;
    let mut mtype = 0u8; // 1 tec, 2 rms
    let scale = 10.0f64.powf(h.nexp);

    while pos < lines.len() {
        let buff = lines[pos];
        pos += 1;
        if buff.len() < 60 {
            continue;
        }
        let label = &buff[60..];
        if label.starts_with("START OF TEC MAP") {
            let ndata = [nitem(&h.lats), nitem(&h.lons), nitem(&h.hgts)];
            let n = ndata[0] * ndata[1] * ndata[2];
            out.push(Tec {
                ndata,
                lats: h.lats,
                lons: h.lons,
                hgts: h.hgts,
                rb: h.rb,
                data: vec![0.0; n],
                rms: vec![0.0; n],
                ..Default::default()
            });
            cur = Some(out.len() - 1);
            mtype = 1;
        } else if label.starts_with("END OF TEC MAP") {
            cur = None;
            mtype = 0;
        } else if label.starts_with("START OF RMS MAP") {
            mtype = 2;
            cur = None;
        } else if label.starts_with("END OF RMS MAP") {
            mtype = 0;
            cur = None;
        } else if label.starts_with("EPOCH OF CURRENT MAP") {
            if let Some(time) = parse_epoch(buff) {
                if mtype == 2 {
                    // rms map attaches to the tec map at the same epoch
                    cur = out.iter().rposition(|t| time.timediff(&t.time).abs() < 1.0);
                } else if let Some(i) = cur {
                    out[i].time = time;
                }
            }
        } else if label.starts_with("LAT/LON1/LON2/DLON/H") {
            let Some(ci) = cur else { continue };
            let lat = str2num(buff, 2, 6);
            let lon = [
                str2num(buff, 8, 6),
                str2num(buff, 14, 6),
                str2num(buff, 20, 6),
            ];
            let hgt = str2num(buff, 26, 6);
            let (lats, lons, hgts, ndata) = {
                let t = &out[ci];
                (t.lats, t.lons, t.hgts, t.ndata)
            };
            let i = getindex(lat, &lats);
            let k = getindex(hgt, &hgts);
            let n = nitem(&lon);
            // fidelity: values are 5-char fields, 16 per line, continuing over
            // as many lines as needed — consume them here
            let mut values = Vec::new();
            while values.len() < n && pos < lines.len() {
                let vl = lines[pos];
                pos += 1;
                for fidx in 0..16 {
                    let x = str2num(vl, fidx * 5, 5);
                    values.push(x);
                    if values.len() >= n {
                        break;
                    }
                }
            }
            for (m, x) in values.iter().enumerate().take(n) {
                let j = getindex(lon[0] + lon[2] * m as f64, &lons);
                let Some(index) = dataindex(i, j, k, &ndata) else {
                    continue;
                };
                if (*x - 9999.0).abs() < 0.5 {
                    continue;
                }
                if mtype == 1 {
                    out[ci].data[index] = x * scale;
                } else {
                    out[ci].rms[index] = (x * scale) as f32;
                }
            }
        }
    }
    (out, h)
}

/// IONEX navigation data carried outside individual TEC maps.
/// fidelity: nav_t subset populated by readtec (cbias slot0 is P1-P2 in meters)
pub struct IonexData {
    pub tec: Vec<Tec>,
    pub cbias: [[f64; 3]; crate::bias_sinex::MAXSAT],
    pub dcb_rms: [f64; crate::bias_sinex::MAXSAT],
}

impl Default for IonexData {
    fn default() -> Self {
        Self {
            tec: Vec::new(),
            cbias: [[0.0; 3]; crate::bias_sinex::MAXSAT],
            dcb_rms: [0.0; crate::bias_sinex::MAXSAT],
        }
    }
}

fn ionex_data_from_hdr(tec: Vec<Tec>, h: &Hdr) -> IonexData {
    let mut out = IonexData {
        tec,
        ..Default::default()
    };
    if h.has_dcb {
        out.dcb_rms = h.dcb_rms;
        for i in 0..crate::bias_sinex::MAXSAT {
            out.cbias[i][0] = mrtk_core::coord::CLIGHT * h.dcb[i] * 1e-9;
        }
    }
    out
}

/// fidelity: readtec on one concrete file — parse TEC maps, discarding DCB metadata
pub fn read_ionex(path: &Path) -> Result<Vec<Tec>, MrtkError> {
    let text = std::fs::read_to_string(path)?;
    Ok(parse_ionex_text(&text).0)
}

/// fidelity: readtec on one concrete file, retaining the IONEX DCB aux-data subset
pub fn read_ionex_data(path: &Path) -> Result<IonexData, MrtkError> {
    let text = std::fs::read_to_string(path)?;
    let (tec, h) = parse_ionex_text(&text);
    Ok(ionex_data_from_hdr(tec, &h))
}

fn wildcard_match(name: &str, pattern: &str) -> bool {
    fn rec(name: &[u8], pattern: &[u8]) -> bool {
        if pattern.is_empty() {
            return name.is_empty();
        }
        if pattern[0] == b'*' {
            let mut rest = pattern;
            while rest.first() == Some(&b'*') {
                rest = &rest[1..];
            }
            return (0..=name.len()).any(|skip| rec(&name[skip..], rest));
        }
        !name.is_empty() && name[0] == pattern[0] && rec(&name[1..], &pattern[1..])
    }
    /* fidelity: upstream expath anchors both the directory entry and pattern
    with ^...$ before ordered strstr matching. Thus a pattern without '*' is
    exact, and '*' is the only wildcard metacharacter. */
    rec(
        name.to_ascii_lowercase().as_bytes(),
        pattern.to_ascii_lowercase().as_bytes(),
    )
}

fn expand_path_impl(pattern: &str, nmax: usize, width: usize) -> Vec<std::path::PathBuf> {
    if nmax == 0 || width == 0 {
        return Vec::new();
    }
    let (dir, file) = match pattern.rfind(['/', '\\']) {
        Some(pos) => (&pattern[..pos + 1], &pattern[pos + 1..]),
        None => ("", pattern),
    };
    if dir.len() >= width {
        return Vec::new();
    }
    let dir_path = if dir.is_empty() { "." } else { dir };
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir_path) else {
        return out;
    };
    for entry in entries.flatten() {
        if out.len() >= nmax {
            break;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.starts_with('.') || !wildcard_match(name, file) {
            continue;
        }
        /* fidelity: upstream checks dir+name against the fixed output width
        before sprintf; an exactly-full row is omitted rather than truncated. */
        if dir.len() + name.len() >= width {
            continue;
        }
        out.push(if dir.is_empty() {
            std::path::PathBuf::from(name)
        } else {
            std::path::PathBuf::from(format!("{dir}{name}"))
        });
    }
    out.sort();
    out
}

/// fidelity: expath for file-name `*` wildcards — case-insensitive anchored
/// glob matching, hidden files skipped, concrete paths alphabetically sorted.
/// Rust's production representation is an unbounded Vec; use expand_path_limited
/// when reproducing upstream's fixed-width/nmax API contract.
pub fn expand_path(pattern: &str) -> Vec<std::path::PathBuf> {
    expand_path_impl(pattern, usize::MAX, usize::MAX)
}

/// fidelity-specific bounded expath form: at most nmax rows, and rows whose
/// dir+name length reaches width are omitted before copying. Production Rust
/// does not otherwise need the C fixed-buffer contract.
pub fn expand_path_limited(pattern: &str, nmax: usize, width: usize) -> Vec<std::path::PathBuf> {
    expand_path_impl(pattern, nmax, width)
}

/// fidelity: readtec wildcard/multi-file lane — expand, append, combtec, and
/// convert the last aux-data DCB set from nanoseconds to meters
pub fn read_ionex_wildcard(pattern: &str) -> Result<IonexData, MrtkError> {
    let mut out = IonexData::default();
    let mut last_dcb = None;
    let mut last_rms = None;
    for path in expand_path(pattern) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let (mut tec, h) = parse_ionex_text(&text);
        out.tec.append(&mut tec);
        if h.has_dcb {
            last_dcb = Some(h.dcb);
            last_rms = Some(h.dcb_rms);
        }
    }
    combine_tec(&mut out.tec);
    if let Some(dcb) = last_dcb {
        out.dcb_rms = last_rms.unwrap_or([0.0; crate::bias_sinex::MAXSAT]);
        for i in 0..crate::bias_sinex::MAXSAT {
            out.cbias[i][0] = mrtk_core::coord::CLIGHT * dcb[i] * 1e-9;
        }
    }
    Ok(out)
}

const FREQ1: f64 = 1.57542e9;
const VAR_NOTEC: f64 = 900.0;
const MIN_EL: f64 = 0.0;
const MIN_HGT: f64 = -1000.0;

/// fidelity: combtec — ascending time order, later duplicate epoch replacing the earlier one
pub fn combine_tec(tecs: &mut Vec<Tec>) {
    tecs.sort_by(|a, b| a.time.timediff(&b.time).partial_cmp(&0.0).unwrap());
    let mut out: Vec<Tec> = Vec::new();
    for t in tecs.drain(..) {
        if let Some(last) = out.last_mut() {
            if t.time.timediff(&last.time) == 0.0 {
                *last = t;
                continue;
            }
        }
        out.push(t);
    }
    *tecs = out;
}

fn interp_index(i: i32, j: i32, k: i32, ndata: &[usize; 3]) -> Option<usize> {
    dataindex(i, j, k, ndata)
}

/// fidelity: interptec — bilinear interpolation inside grid, nearest-neighbour
/// extrapolation at edges, otherwise mean of available positive grid corners
fn interptec(tec: &Tec, k: usize, posp: &[f64; 3]) -> Option<(f64, f64)> {
    if tec.lats[2] == 0.0 || tec.lons[2] == 0.0 {
        return None;
    }
    let dlat = posp[0] * (180.0 / std::f64::consts::PI) - tec.lats[0];
    let mut dlon = posp[1] * (180.0 / std::f64::consts::PI) - tec.lons[0];
    if tec.lons[2] > 0.0 {
        dlon -= (dlon / 360.0).floor() * 360.0;
    } else {
        dlon += (-dlon / 360.0).floor() * 360.0;
    }
    let mut a = dlat / tec.lats[2];
    let mut b = dlon / tec.lons[2];
    let i = a.floor() as i32;
    a -= i as f64;
    let j = b.floor() as i32;
    b -= j as f64;
    let mut d = [0.0; 4];
    let mut r = [0.0; 4];
    for n in 0..4 {
        if let Some(index) = interp_index(
            i + (n % 2) as i32,
            j + if n < 2 { 0 } else { 1 },
            k as i32,
            &tec.ndata,
        ) {
            d[n] = tec.data[index];
            r[n] = tec.rms[index] as f64;
        }
    }
    if d[0] > 0.0 && d[1] > 0.0 && d[2] > 0.0 && d[3] > 0.0 {
        Some((
            (1.0 - a) * (1.0 - b) * d[0]
                + a * (1.0 - b) * d[1]
                + (1.0 - a) * b * d[2]
                + a * b * d[3],
            (1.0 - a) * (1.0 - b) * r[0]
                + a * (1.0 - b) * r[1]
                + (1.0 - a) * b * r[2]
                + a * b * r[3],
        ))
    } else if a <= 0.5 && b <= 0.5 && d[0] > 0.0 {
        Some((d[0], r[0]))
    } else if a > 0.5 && b <= 0.5 && d[1] > 0.0 {
        Some((d[1], r[1]))
    } else if a <= 0.5 && b > 0.5 && d[2] > 0.0 {
        Some((d[2], r[2]))
    } else if a > 0.5 && b > 0.5 && d[3] > 0.0 {
        Some((d[3], r[3]))
    } else {
        let mut npos = 0;
        let mut value = 0.0;
        let mut rms = 0.0;
        for n in 0..4 {
            if d[n] > 0.0 {
                npos += 1;
                value += d[n];
                rms += r[n];
            }
        }
        if npos == 0 {
            None
        } else {
            Some((value / npos as f64, rms / npos as f64))
        }
    }
}

/// fidelity: iondelay — pierce-point mapping and layer-wise TEC accumulation
fn iondelay(
    time: Gtime,
    tec: &Tec,
    pos: &[f64; 3],
    azel: &[f64; 2],
    opt: i32,
) -> Option<(f64, f64)> {
    let fact = 40.30e16 / FREQ1 / FREQ1;
    let mut delay = 0.0;
    let mut var = 0.0;
    for i in 0..tec.ndata[2] {
        let hion = tec.hgts[0] + tec.hgts[2] * i as f64;
        let (mut fs, mut posp) = mrtk_core::coord::ionppp(pos, azel, tec.rb, hion);
        if opt & 2 != 0 {
            let rp =
                tec.rb / (tec.rb + hion) * (0.9782 * (std::f64::consts::PI / 2.0 - azel[1])).sin();
            fs = 1.0 / (1.0 - rp * rp).sqrt();
        }
        if opt & 1 != 0 {
            posp[1] += 2.0 * std::f64::consts::PI * time.timediff(&tec.time) / 86400.0;
        }
        let (vtec, rms) = interptec(tec, i, &posp)?;
        delay += fact * fs * vtec;
        var += fact * fact * fs * fs * rms * rms;
    }
    Some((delay, var))
}

/// Ionospheric L1 delay and variance from IONEX TEC grids.
/// fidelity: iontec — bracketing-grid temporal interpolation/extrapolation,
/// low-elevation/low-height valid zero-delay semantics, and opt bit0/bit1.
pub fn iontec(
    time: Gtime,
    tecs: &[Tec],
    pos: &[f64; 3],
    azel: &[f64; 2],
    opt: i32,
) -> Option<(f64, f64)> {
    if azel[1] < MIN_EL || pos[2] < MIN_HGT {
        return Some((0.0, VAR_NOTEC));
    }
    let mut i = 0usize;
    while i < tecs.len() {
        if tecs[i].time.timediff(&time) > 0.0 {
            break;
        }
        i += 1;
    }
    if i == 0 || i >= tecs.len() {
        return None;
    }
    let tt = tecs[i].time.timediff(&tecs[i - 1].time);
    if tt == 0.0 {
        return None;
    }
    let s0 = iondelay(time, &tecs[i - 1], pos, azel, opt);
    let s1 = iondelay(time, &tecs[i], pos, azel, opt);
    match (s0, s1) {
        (Some((d0, v0)), Some((d1, v1))) => {
            let a = time.timediff(&tecs[i - 1].time) / tt;
            Some((d0 * (1.0 - a) + d1 * a, v0 * (1.0 - a) + v1 * a))
        }
        (Some(x), None) => Some(x),
        (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}
