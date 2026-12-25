//! Path template substitution. fidelity: mrtk_sys.c reppath — time/rover/base tokens.
use crate::time::{epoch2time, time2epoch, Gtime};

fn repstr(path: &mut String, from: &str, to: &str) -> bool {
    if path.contains(from) {
        *path = path.replace(from, to);
        true
    } else {
        false
    }
}

/// fidelity: reppath — returns Ok(stat) where stat>0 means a substitution happened,
/// Err(()) for a time-token template with no valid time (upstream -1).
#[allow(clippy::result_unit_err)]
pub fn reppath(path: &str, time: Gtime, rov: &str, base: &str) -> Result<(String, bool), ()> {
    let mut rpath = path.to_string();
    if !rpath.contains('%') {
        return Ok((rpath, false));
    }
    let mut stat = false;
    if !rov.is_empty() {
        stat |= repstr(&mut rpath, "%r", rov);
    }
    if !base.is_empty() {
        stat |= repstr(&mut rpath, "%b", base);
    }
    if time.sec != 0 {
        let ep = time2epoch(time);
        let ep0 = [ep[0], 1.0, 1.0, 0.0, 0.0, 0.0];
        let (week, tow) = time.time2gpst();
        let dow = (tow / 86400.0).floor() as i32;
        let doy = (time.timediff(&epoch2time(&ep0)) / 86400.0).floor() as i32 + 1;
        stat |= repstr(&mut rpath, "%ha", &format!("{:02}", (ep[3] as i32 / 3) * 3));
        stat |= repstr(&mut rpath, "%hb", &format!("{:02}", (ep[3] as i32 / 6) * 6));
        stat |= repstr(
            &mut rpath,
            "%hc",
            &format!("{:02}", (ep[3] as i32 / 12) * 12),
        );
        stat |= repstr(&mut rpath, "%Y", &format!("{:04}", ep[0] as i32));
        stat |= repstr(&mut rpath, "%y", &format!("{:02}", ep[0] as i32 % 100));
        stat |= repstr(&mut rpath, "%m", &format!("{:02}", ep[1] as i32));
        stat |= repstr(&mut rpath, "%d", &format!("{:02}", ep[2] as i32));
        stat |= repstr(&mut rpath, "%h", &format!("{:02}", ep[3] as i32));
        stat |= repstr(&mut rpath, "%M", &format!("{:02}", ep[4] as i32));
        stat |= repstr(&mut rpath, "%S", &format!("{:02}", ep[5].floor() as i32));
        stat |= repstr(&mut rpath, "%n", &format!("{:03}", doy));
        stat |= repstr(&mut rpath, "%W", &format!("{:04}", week));
        stat |= repstr(&mut rpath, "%D", &format!("{}", dow));
        stat |= repstr(
            &mut rpath,
            "%H",
            &format!("{}", (b'a' + ep[3] as u8) as char),
        );
        stat |= repstr(
            &mut rpath,
            "%t",
            &format!("{:02}", (ep[4] as i32 / 15) * 15),
        );
    } else if [
        "%ha", "%hb", "%hc", "%Y", "%y", "%m", "%d", "%h", "%M", "%S", "%n", "%W", "%D", "%H", "%t",
    ]
    .iter()
    .any(|t| rpath.contains(t))
    {
        return Err(());
    }
    Ok((rpath, stat))
}

/// fidelity: reppaths — GPST-aligned periodic expansion at 15min/hour/day
/// depending on the finest time token, suppressing consecutive duplicates.
pub fn reppaths(
    path: &str,
    nmax: usize,
    ts: Gtime,
    te: Gtime,
    rov: &str,
    base: &str,
) -> Vec<String> {
    if ts.sec == 0 || te.sec == 0 || ts.timediff(&te) > 0.0 || nmax == 0 {
        return Vec::new();
    }
    let tint = if path.contains("%S") || path.contains("%M") || path.contains("%t") {
        900.0
    } else if path.contains("%h") || path.contains("%H") {
        3600.0
    } else {
        86400.0
    };
    let (week, tow) = ts.time2gpst();
    let mut time = Gtime::gpst(week, (tow / tint).floor() * tint);
    let mut out = Vec::new();
    while time.timediff(&te) <= 0.0 && out.len() < nmax {
        if let Ok((candidate, _)) = reppath(path, time, rov, base) {
            if out.last() != Some(&candidate) {
                out.push(candidate);
            }
        }
        time = time.timeadd(tint);
    }
    out
}

/// snr mask with per-frequency 9-bin elevation profile. fidelity: snrmask_t
#[derive(Debug, Clone, Copy, Default)]
pub struct SnrMask {
    /// [rover, base] enable flags
    pub ena: [bool; 2],
    /// mask[f][bin] minimum C/N0 dBHz at bin centers 5,15,...,85 deg
    pub mask: [[f64; 9]; 5],
}

/// fidelity: testsnr — snr=0 means UNKNOWN C/N0 (absent in input), never masked.
/// linear interpolation over 10-degree bins with edge clamping.
pub fn testsnr(base: usize, idx: usize, el: f64, snr: f64, mask: &SnrMask) -> bool {
    if base >= 2 || !mask.ena[base] || idx >= 5 || snr <= 0.0 {
        return false;
    }
    let a = (el.to_degrees() + 5.0) / 10.0;
    let i = a.floor() as i32;
    let frac = a - i as f64;
    let minsnr = if i < 1 {
        mask.mask[idx][0]
    } else if i > 8 {
        mask.mask[idx][8]
    } else {
        let i = i as usize;
        (1.0 - frac) * mask.mask[idx][i - 1] + frac * mask.mask[idx][i]
    };
    snr < minsnr
}
