//! IONEX TEC grid parser. fidelity: mrtk_ionex.c readtec/readionexh/readionexb —
//! lat/lon/hgt grid maps with exponent scaling, 9999 sentinel, rms maps matched by epoch.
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
        return if (value - range[0]).abs() < 1e-6 {
            0
        } else {
            -1
        };
    }
    let i = ((value - range[0]) / range[2] + 0.5) as i32;
    if i < 0 || (range[1] - range[0]) / range[2] < i as f64 {
        return -1;
    }
    i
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
}

fn read_header(lines: &[&str], pos: &mut usize) -> Hdr {
    let mut h = Hdr {
        lats: [0.0; 3],
        lons: [0.0; 3],
        hgts: [0.0; 3],
        rb: 0.0,
        nexp: -1.0,
        ver: 0.0,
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

/// fidelity: readtec — parse one ionex file appending all tec maps
pub fn read_ionex(path: &Path) -> Result<Vec<Tec>, MrtkError> {
    let text = std::fs::read_to_string(path)?;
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
            let n = nitem(&lon) as usize;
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
    Ok(out)
}
