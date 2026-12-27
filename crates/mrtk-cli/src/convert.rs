//! `mrtk convert` — raw observation streams to RINEX 3.04 obs/nav.
//! fidelity: apps/convbin/convbin.c + src/data/mrtk_convrnx.c scan,
//! file-input, filtering, and event-output shape; this is not yet the complete
//! upstream conversion matrix.
//!
//! Current documented boundary: rtcm2/rtcm3, RINEX, and receiver-native raw
//! inputs, combined 3.04 obs/nav output, wildcard-expanded multi-file raw/RTCM
//! handover, signal masks, and the small option subset used by the upstream
//! qgc/x20 checkers plus RINEX header overrides.
//! RINEX 2 output, separate system nav files, half-cycle resolution,
//! multi-input RINEX handover, station-list transitions/events,
//! time-tag/file-time inference and the rest of convbin's option matrix are
//! not implemented here.

use mrtk_core::coord::{ecef2enu, ecef2pos};
use mrtk_core::time::{epoch2time, timeget, Gtime};
use mrtk_io::sig::{satno, satno2sysprn};
use mrtk_io::sigplan::{
    code2freq_idx, code2obs, getcodepri, obs2code, SYS_CMP, SYS_GAL, SYS_GLO, SYS_GPS, SYS_IRN,
    SYS_QZS, SYS_SBS,
};
use mrtk_io::NavSys;
use mrtk_nav::eph::{Eph, Geph, Seph};
use mrtk_rtcm::msm::{Obs, LLI_HALFC, LLI_HALFS, LLI_SLIP, NEXOBS, NFREQ, SNR_UNIT};
use mrtk_spp::{pntpos, SppObs, SppOptions};
use std::collections::{BTreeMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};

const SLOTS: usize = NFREQ + NEXOBS;
const DTTOL: f64 = 0.025;
const LLI_HALFA: u8 = 0x40;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Rtcm2,
    Rtcm3,
    Oem4,
    Oem3,
    Ubx,
    Ss2,
    Cres,
    Stq,
    Javad,
    Nvs,
    Binex,
    Rt17,
    Sbf,
    Qgc,
    Rinex,
}

#[derive(Default)]
struct HeaderOptions {
    comments: Vec<String>,
    marker: String,
    marker_number: String,
    marker_type: String,
    observer_agency: [String; 2],
    rec: [String; 3],
    ant: [String; 3],
    approx_pos: [f64; 3],
    ant_delta: [f64; 3],
}

struct Options {
    format: Option<Format>,
    input: String,
    obs_path: Option<PathBuf>,
    nav_path: Option<PathBuf>,
    sbs_path: Option<PathBuf>,
    sep_paths: [Option<PathBuf>; 6],
    rnxver: i32,
    rcvopt: String,
    trtcm: Option<Gtime>,
    ts: Option<Gtime>,
    te: Option<Gtime>,
    tint: f64,
    ttol: f64,
    navsys: u32,
    exsats: Vec<i32>,
    signal_mask: [[u8; 71]; 7],
    freq_count: i32,
    staid: String,
    halfcyc: bool,
    outiono: bool,
    outtime: bool,
    outleaps: bool,
    doppler: bool,
    snr: bool,
    header: HeaderOptions,
}

#[derive(Clone, Copy)]
struct SbsEvent {
    week: i32,
    tow: i32,
    prn: i32,
    msg: [u8; 29],
}

#[derive(Clone, Copy)]
struct HalfcEntry {
    ts: Gtime,
    te: Gtime,
    stat: u8,
}

type HalfcTable = Vec<Vec<Vec<HalfcEntry>>>;

fn new_halfc_table() -> HalfcTable {
    vec![vec![Vec::new(); SLOTS]; 256]
}

#[derive(Clone)]
enum NavRecord {
    Eph(Eph),
    Geph(Geph),
    Seph(Seph),
}

#[derive(Clone, Default)]
struct StationInfo {
    marker_name: String,
    rec: [String; 3],
    ant: [String; 3],
    approx_pos: [f64; 3],
    ant_delta: [f64; 3],
    glo_fcn: [u8; 27],
    glo_cp_bias: [f64; 4],
}

struct Scan {
    epochs: Vec<Obs>,
    nav: Vec<NavRecord>,
    station: StationInfo,
    types: ObsTypeMap,
    file_mask: Vec<bool>,
    halfc: HalfcTable,
    navh: mrtk_nav::Nav,
    tstart: Option<Gtime>,
    sbs: Vec<SbsEvent>,
}

fn parse_time(date: &str, time: &str) -> Option<Gtime> {
    let d: Vec<f64> = date.split('/').filter_map(|x| x.parse().ok()).collect();
    let t: Vec<f64> = time.split(':').filter_map(|x| x.parse().ok()).collect();
    if d.len() != 3 || t.len() != 3 {
        return None;
    }
    Some(epoch2time(&[d[0], d[1], d[2], t[0], t[1], t[2]]))
}

fn parse_satellite_id(id: &str) -> Option<i32> {
    if let Ok(prn) = id.parse::<i32>() {
        if (1..=32).contains(&prn) {
            return Some(satno(NavSys::Gps, prn));
        }
        if (120..=158).contains(&prn) {
            return Some(satno(NavSys::Sbs, prn));
        }
        if (193..=202).contains(&prn) {
            return Some(satno(NavSys::Qzs, prn));
        }
        return None;
    }
    let mut chars = id.chars();
    let system = chars.next()?;
    let prn: i32 = chars.as_str().parse().ok()?;
    let (sys, stored_prn) = match system {
        'G' => (NavSys::Gps, prn),
        'R' => (NavSys::Glo, prn),
        'E' => (NavSys::Gal, prn),
        'J' => (NavSys::Qzs, prn + 192),
        'C' => (NavSys::Cmp, prn),
        'I' => (NavSys::Irn, prn),
        'S' => (NavSys::Sbs, prn + 100),
        _ => return None,
    };
    Some(satno(sys, stored_prn)).filter(|sat| *sat > 0)
}

// fidelity: reppath — replace % keywords in a file path with date/time and
// rover/base station ids. Returns None when the path carries time keywords but
// no valid time is available (upstream -1 "no time for output path").
fn reppath(path: &str, time: Option<Gtime>, rov: &str) -> Option<String> {
    let mut out = path.to_string();
    if !out.contains('%') {
        return Some(out);
    }
    if !rov.is_empty() {
        out = out.replace("%r", rov);
    }
    if let Some(time) = time {
        let ep = mrtk_core::time::time2epoch(time);
        let (week, tow) = time.time2gpst();
        let dow = (tow / 86400.0).floor() as i32;
        let jan1 = mrtk_core::time::epoch2time(&[ep[0], 1.0, 1.0, 0.0, 0.0, 0.0]);
        let doy = (time.timediff(&jan1) / 86400.0).floor() as i32 + 1;
        let reps: [(&str, String); 17] = [
            ("%ha", format!("{:02}", (ep[3] as i32 / 3) * 3)),
            ("%hb", format!("{:02}", (ep[3] as i32 / 6) * 6)),
            ("%hc", format!("{:02}", (ep[3] as i32 / 12) * 12)),
            ("%Y", format!("{:04}", ep[0] as i32)),
            ("%y", format!("{:02}", (ep[0] as i32) % 100)),
            ("%m", format!("{:02}", ep[1] as i32)),
            ("%d", format!("{:02}", ep[2] as i32)),
            ("%h", format!("{:02}", ep[3] as i32)),
            ("%M", format!("{:02}", ep[4] as i32)),
            ("%S", format!("{:02}", ep[5].floor() as i32)),
            ("%n", format!("{:03}", doy)),
            ("%W", format!("{:04}", week)),
            ("%D", format!("{}", dow)),
            ("%H", format!("{}", (b'a' + ep[3] as u8) as char)),
            ("%t", format!("{:02}", (ep[4] as i32 / 15) * 15)),
            ("%r", rov.to_string()),
            ("%b", String::new()),
        ];
        for (key, rep) in reps {
            out = out.replace(key, &rep);
        }
        Some(out)
    } else {
        const TIME_KEYS: [&str; 15] = [
            "%ha", "%hb", "%hc", "%Y", "%y", "%m", "%d", "%h", "%M", "%S", "%n", "%W", "%D", "%H",
            "%t",
        ];
        if TIME_KEYS.iter().any(|key| out.contains(key)) {
            return None;
        }
        Some(out)
    }
}

fn artifact_default(input: &str, ext: &str) -> PathBuf {
    let base = Path::new(input)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(&base);
    Path::new(input).with_file_name(format!("{stem}.{ext}"))
}

fn infer_format(input: &str) -> Option<Format> {
    let path = Path::new(input);
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    match ext.as_str() {
        "rtcm2" => Some(Format::Rtcm2),
        "rtcm3" => Some(Format::Rtcm3),
        "gps" => Some(Format::Oem4),
        "ubx" => Some(Format::Ubx),
        "log" => Some(Format::Ss2),
        "bin" => Some(Format::Cres),
        "stq" => Some(Format::Stq),
        "jps" => Some(Format::Javad),
        "bnx" | "binex" => Some(Format::Binex),
        "rt17" => Some(Format::Rt17),
        "sbf" => Some(Format::Sbf),
        "qgc" => Some(Format::Qgc),
        "obs" | "rnx" | "nav" => Some(Format::Rinex),
        _ if ext.len() == 3 && matches!(ext.as_bytes()[2], b'o' | b'O' | b'n' | b'N') => {
            Some(Format::Rinex)
        }
        _ => None,
    }
}

fn apply_signal_mask_arg(arg: &str, mask: &mut [[u8; 71]; 7], value: u8) {
    for token in arg.split(',') {
        let bytes = token.as_bytes();
        if bytes.len() < 4 || bytes[1] != b'L' {
            continue;
        }
        let system = match bytes[0] {
            b'G' => 0,
            b'R' => 1,
            b'E' => 2,
            b'J' => 3,
            b'S' => 4,
            b'C' => 5,
            b'I' => 6,
            _ => continue,
        };
        let code = obs2code(&token[2..]);
        if code > 0 {
            mask[system][(code - 1) as usize] = value;
        }
    }
}

fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut format = None;
    let mut input = String::new();
    let mut obs_path = None;
    let mut nav_path = None;
    let mut sbs_path = None;
    let mut sep_paths: [Option<PathBuf>; 6] = [None, None, None, None, None, None];
    let mut rnxver = 304i32;
    let mut rcvopt = String::new();
    let mut span = 0.0f64;
    let mut trtcm = None;
    let mut ts = None;
    let mut te = None;
    let mut tint = 0.0;
    let mut ttol = 0.0;
    let mut navsys = SYS_GPS | SYS_GLO | SYS_GAL | SYS_QZS | SYS_SBS | SYS_CMP | SYS_IRN;
    let mut exsats = Vec::new();
    let mut signal_mask = [[b'1'; 71]; 7];
    let mut freq_count = 5;
    let mut staid = String::new();
    let mut outdir = String::new();
    let mut halfcyc = false;
    let mut outiono = false;
    let mut outtime = false;
    let mut outleaps = false;
    let mut doppler = true;
    let mut snr = true;
    let mut header = HeaderOptions::default();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "-r" => {
                let val = args.get(i + 1).ok_or("missing -r value")?;
                format = Some(match val.as_str() {
                    "rtcm2" => Format::Rtcm2,
                    "rtcm3" => Format::Rtcm3,
                    "nov" => Format::Oem4,
                    "oem3" => Format::Oem3,
                    "ubx" => Format::Ubx,
                    "ss2" => Format::Ss2,
                    "hemis" => Format::Cres,
                    "stq" => Format::Stq,
                    "javad" => Format::Javad,
                    "nvs" => Format::Nvs,
                    "binex" => Format::Binex,
                    "rt17" => Format::Rt17,
                    "sbf" => Format::Sbf,
                    "qgc" => Format::Qgc,
                    "rinex" => Format::Rinex,
                    other => return Err(format!("unsupported input format '{other}'")),
                });
                i += 1;
            }
            "-o" => {
                obs_path = Some(PathBuf::from(args.get(i + 1).ok_or("missing -o value")?));
                i += 1;
            }
            "-n" => {
                nav_path = Some(PathBuf::from(args.get(i + 1).ok_or("missing -n value")?));
                i += 1;
            }
            "-s" => {
                sbs_path = Some(PathBuf::from(args.get(i + 1).ok_or("missing -s value")?));
                i += 1;
            }
            "-v" => {
                let ver: f64 = args
                    .get(i + 1)
                    .ok_or("missing -v value")?
                    .parse()
                    .map_err(|_| "invalid -v value".to_string())?;
                // fidelity: convbin truncates atof(ver)*100 to an integer scale.
                rnxver = (ver * 100.0) as i32;
                i += 1;
            }
            "-g" => {
                sep_paths[0] = Some(PathBuf::from(args.get(i + 1).ok_or("missing -g value")?));
                i += 1;
            }
            "-h" => {
                sep_paths[1] = Some(PathBuf::from(args.get(i + 1).ok_or("missing -h value")?));
                i += 1;
            }
            "-q" => {
                sep_paths[2] = Some(PathBuf::from(args.get(i + 1).ok_or("missing -q value")?));
                i += 1;
            }
            "-l" => {
                sep_paths[3] = Some(PathBuf::from(args.get(i + 1).ok_or("missing -l value")?));
                i += 1;
            }
            "-b" => {
                sep_paths[4] = Some(PathBuf::from(args.get(i + 1).ok_or("missing -b value")?));
                i += 1;
            }
            "-i" => {
                sep_paths[5] = Some(PathBuf::from(args.get(i + 1).ok_or("missing -i value")?));
                i += 1;
            }
            "-span" => {
                span = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(0.0);
                i += 1;
            }
            "-ro" => {
                rcvopt = args.get(i + 1).ok_or("missing -ro value")?.clone();
                i += 1;
            }
            "-ti" => {
                if i + 1 >= args.len() {
                    return Err("missing -ti value".to_string());
                }
                tint = args[i + 1].parse().unwrap_or(0.0);
                i += 1;
            }
            "-tr" | "-ts" | "-te" => {
                if i + 2 >= args.len() {
                    return Err(format!("missing {} date/time", args[i]));
                }
                let time = parse_time(&args[i + 1], &args[i + 2])
                    .ok_or_else(|| format!("invalid {} date/time", args[i]))?;
                match args[i].as_str() {
                    "-tr" => trtcm = Some(time),
                    "-ts" => ts = Some(time),
                    _ => te = Some(time),
                }
                i += 2;
            }
            "-f" => {
                freq_count = args
                    .get(i + 1)
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0);
                i += 1;
            }
            "-tt" => {
                if i + 1 >= args.len() {
                    return Err("missing -tt value".to_string());
                }
                ttol = args[i + 1].parse().unwrap_or(0.0);
                i += 1;
            }
            "-mask" | "-nomask" => {
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| format!("missing {} value", args[i]))?;
                if args[i] == "-mask" {
                    // fidelity: each -mask occurrence first clears the complete
                    // system/code mask, then enables only the listed signals.
                    signal_mask = [[b'0'; 71]; 7];
                    apply_signal_mask_arg(value, &mut signal_mask, b'1');
                } else {
                    apply_signal_mask_arg(value, &mut signal_mask, b'0');
                }
                i += 1;
            }
            "-y" => {
                let sys = args.get(i + 1).ok_or("missing -y value")?;
                let bits = match sys.as_str() {
                    "G" => SYS_GPS,
                    "R" => SYS_GLO,
                    "E" => SYS_GAL,
                    "J" => SYS_QZS,
                    "S" => SYS_SBS,
                    "C" => SYS_CMP,
                    "I" => SYS_IRN,
                    _ => 0,
                };
                navsys &= !bits;
                i += 1;
            }
            "-x" => {
                let id = args.get(i + 1).ok_or("missing -x value")?;
                if let Some(sat) = parse_satellite_id(id) {
                    exsats.push(sat);
                }
                i += 1;
            }
            "-halfc" => halfcyc = true,
            "-c" => {
                staid = args.get(i + 1).ok_or("missing -c value")?.to_string();
                i += 1;
            }
            "-d" => {
                outdir = args.get(i + 1).ok_or("missing -d value")?.to_string();
                i += 1;
            }
            // fidelity: convbin parses -scan as an obsolete no-op and -trace
            // only selects the debug trace level.
            "-scan" => {}
            "-trace" => {
                i += 1;
            }
            "-oi" => outiono = true,
            "-ot" => outtime = true,
            "-ol" => outleaps = true,
            "-od" => doppler = true,
            "-os" => snr = true,
            "-hc" | "-hm" | "-hn" | "-ht" | "-ho" | "-hr" | "-ha" | "-hp" | "-hd" => {
                if i + 1 >= args.len() {
                    return Err(format!("missing {} value", args[i]));
                }
                let value = args[i + 1].clone();
                match args[i].as_str() {
                    "-hc" => {
                        if header.comments.len() < 98 {
                            header.comments.push(value);
                        }
                    }
                    "-hm" => header.marker = value,
                    "-hn" => header.marker_number = value,
                    "-ht" => header.marker_type = value,
                    "-ho" => {
                        for (slot, part) in header
                            .observer_agency
                            .iter_mut()
                            .zip(value.split('/').filter(|x| !x.is_empty()))
                        {
                            *slot = part.to_string();
                        }
                    }
                    "-hr" => {
                        for (slot, part) in header
                            .rec
                            .iter_mut()
                            .zip(value.split('/').filter(|x| !x.is_empty()))
                        {
                            *slot = part.to_string();
                        }
                    }
                    "-ha" => {
                        for (slot, part) in header
                            .ant
                            .iter_mut()
                            .zip(value.split('/').filter(|x| !x.is_empty()))
                        {
                            *slot = part.to_string();
                        }
                    }
                    "-hp" => {
                        for (slot, part) in header
                            .approx_pos
                            .iter_mut()
                            .zip(value.split('/').filter(|x| !x.is_empty()))
                        {
                            *slot = part.parse().unwrap_or(0.0);
                        }
                    }
                    _ => {
                        for (slot, part) in header
                            .ant_delta
                            .iter_mut()
                            .zip(value.split('/').filter(|x| !x.is_empty()))
                        {
                            *slot = part.parse().unwrap_or(0.0);
                        }
                    }
                }
                i += 1;
            }
            other if other.starts_with('-') => return Err(format!("unknown option '{other}'")),
            other => {
                // fidelity: convbin assigns every positional argument to the
                // same input string, so a later positional argument silently
                // replaces an earlier one. Multiple physical inputs are an
                // upstream wildcard expansion, not multiple CLI positionals.
                input = other.to_string();
            }
        }
        i += 1;
    }
    if input.is_empty() {
        return Err("missing input file".to_string());
    }
    let format = match format {
        Some(format) => Some(format),
        None => Some(
            infer_format(&input)
                .ok_or_else(|| "input format can not be recognized (use -r)".to_string())?,
        ),
    };
    // fidelity: convbin replaces '*' by '0' in the input name before deriving
    // default output names. `def` is true only when no output file was
    // specified at all; with a station id the outputs are reppath keyword
    // templates, otherwise input-name-derived names. When the user specifies
    // any output file, the unspecified ones are not generated at all.
    let input0: String = input
        .chars()
        .map(|c| if c == '*' { '0' } else { c })
        .collect();
    let def = obs_path.is_none()
        && nav_path.is_none()
        && sbs_path.is_none()
        && sep_paths.iter().all(|p| p.is_none());
    let nav_ext = if rnxver <= 299 || navsys == SYS_GPS {
        "N"
    } else {
        "P"
    };
    let obs_path = obs_path.or_else(|| {
        if !staid.is_empty() {
            Some(PathBuf::from("%r%n0.%yO"))
        } else if def {
            Some(artifact_default(&input0, "obs"))
        } else {
            None
        }
    });
    let nav_path = nav_path.or_else(|| {
        if !staid.is_empty() {
            Some(PathBuf::from(format!("%r%n0.%y{nav_ext}")))
        } else if def {
            Some(artifact_default(&input0, "nav"))
        } else {
            None
        }
    });
    // fidelity: convbin derives the separate-system nav paths only for
    // rnxver <= 2.99 (ver.2 output forces separate navigation files).
    let sep_names = ["gnav", "hnav", "qnav", "lnav", "cnav", "inav"];
    let sep_templates = [
        "%r%n0.%yG",
        "%r%n0.%yH",
        "%r%n0.%yQ",
        "%r%n0.%yL",
        "%r%n0.%yC",
        "%r%n0.%yI",
    ];
    for (index, path) in sep_paths.iter_mut().enumerate() {
        if path.is_some() {
            continue;
        }
        *path = if rnxver <= 299 && !staid.is_empty() {
            Some(PathBuf::from(sep_templates[index]))
        } else if rnxver <= 299 && def {
            Some(artifact_default(&input0, sep_names[index]))
        } else {
            None
        };
    }
    // fidelity: convbin derives the .sbs log path from -s, then the staid
    // template, then—only when no output file was specified at all—the
    // input-name-derived default.
    let sbs_path = sbs_path.or_else(|| {
        if !staid.is_empty() {
            Some(PathBuf::from("%r%n0_%y.sbs"))
        } else if def {
            Some(artifact_default(&input0, "sbs"))
        } else {
            None
        }
    });
    // fidelity: convbin -d prepends the output directory to every output file,
    // keeping only the file name part of the original path.
    let apply_outdir = |path: PathBuf| -> PathBuf {
        if outdir.is_empty() {
            return path;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Path::new(&outdir).join(name)
    };
    let sbs_path = sbs_path.map(apply_outdir);
    let obs_path = obs_path.map(apply_outdir);
    let nav_path = nav_path.map(apply_outdir);
    let sep_paths: [Option<PathBuf>; 6] = sep_paths.map(|p| p.map(apply_outdir));
    // fidelity: convbin derives -te from -span once at parse time; the
    // multi-session splitting loop is unreachable because convbin never sets
    // opt->tunit, so conversion always runs the single-session branch.
    let te = if span > 0.0 {
        match ts {
            Some(start) => Some(start.timeadd(span * 3600.0 - 1e-3)),
            None => te,
        }
    } else {
        te
    };
    Ok(Options {
        format,
        input,
        obs_path,
        nav_path,
        sbs_path,
        sep_paths,
        rnxver,
        rcvopt,
        trtcm,
        ts,
        te,
        tint,
        ttol,
        navsys,
        exsats,
        signal_mask,
        freq_count,
        staid,
        halfcyc,
        outiono,
        outtime,
        outleaps,
        doppler,
        snr,
        header,
    })
}

fn wildcard_match(name: &str, pattern: &str) -> bool {
    let name = name.to_lowercase();
    let pattern = pattern.to_lowercase();
    let parts: Vec<&str> = pattern.split('*').filter(|part| !part.is_empty()).collect();
    if parts.is_empty() {
        return true;
    }
    let mut rest = name.as_str();
    for (index, part) in parts.iter().enumerate() {
        if index == 0 && !pattern.starts_with('*') {
            if !rest.starts_with(part) {
                return false;
            }
            rest = &rest[part.len()..];
            continue;
        }
        let Some(pos) = rest.find(part) else {
            return false;
        };
        rest = &rest[pos + part.len()..];
    }
    if !pattern.ends_with('*') {
        if let Some(last) = parts.last() {
            return name.ends_with(last);
        }
    }
    true
}

fn expand_input_files(input: &str) -> Vec<String> {
    if !input.contains('*') {
        return vec![input.to_string()];
    }
    let split = input.rfind(['/', '\\']).map(|pos| pos + 1).unwrap_or(0);
    let (prefix, pattern) = input.split_at(split);
    let dir = if prefix.is_empty() {
        "."
    } else {
        prefix.trim_end_matches(['/', '\\'])
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || !wildcard_match(&name, pattern) {
                return None;
            }
            Some(format!("{prefix}{name}"))
        })
        .collect();
    paths.sort();
    paths
}

fn valid_norm3(v: [f64; 3]) -> bool {
    v.iter().any(|x| x.abs() > 0.0)
}

fn antenna_delta(sta_pos: [f64; 3], deltype: i32, del: [f64; 3], hgt: f64) -> [f64; 3] {
    // fidelity: setopt_sta — ENU station deltas are stored as h/e/n; XYZ
    // conversion is only needed for receiver formats that provide it, while
    // the height-only fallback is h/0/0.
    if valid_norm3(del) {
        if deltype == 0 {
            [del[2], del[0], del[1]]
        } else if valid_norm3(sta_pos) {
            let llh = ecef2pos(&sta_pos);
            let enu = ecef2enu(&llh, &del);
            [enu[2], enu[0], enu[1]]
        } else {
            [0.0, 0.0, 0.0]
        }
    } else {
        [hgt, 0.0, 0.0]
    }
}

fn harvest_geph_channels(gephs: &[Geph], glo_fcn: &mut [u8]) {
    // fidelity: scan_file harvests GLONASS frequency channels from the scan
    // pass ephemerides before clearing navigation for the conversion pass.
    for geph in gephs {
        let Some((mrtk_io::NavSys::Glo, prn)) = satno2sysprn(geph.sat) else {
            continue;
        };
        if (1..=27).contains(&prn) {
            glo_fcn[(prn - 1) as usize] = (geph.frq + 8) as u8;
        }
    }
}

fn station_from_parts(
    name: &str,
    recsno: &str,
    rectype: &str,
    recver: &str,
    antsno: &str,
    antdes: &str,
    antsetup: i32,
    pos: [f64; 3],
    deltype: i32,
    del: [f64; 3],
    hgt: f64,
    glo_fcn: &[u8],
    glo_cp_bias: [f64; 4],
) -> StationInfo {
    let mut channels = [0u8; 27];
    channels.copy_from_slice(&glo_fcn[..27]);
    StationInfo {
        marker_name: name.to_string(),
        rec: [recsno.to_string(), rectype.to_string(), recver.to_string()],
        ant: [
            antsno.to_string(),
            antdes.to_string(),
            if antsetup != 0 {
                antsetup.to_string()
            } else {
                String::new()
            },
        ],
        approx_pos: if valid_norm3(pos) { pos } else { [0.0; 3] },
        ant_delta: antenna_delta(pos, deltype, del, hgt),
        glo_fcn: channels,
        glo_cp_bias,
    }
}

fn station_from_rtcm(rtcm: &mrtk_rtcm::rtcm::Rtcm) -> StationInfo {
    station_from_parts(
        &rtcm.sta_name,
        &rtcm.sta_recsno,
        &rtcm.sta_rectype,
        &rtcm.sta_recver,
        &rtcm.sta_antsno,
        &rtcm.sta_antdes,
        rtcm.sta_antsetup,
        rtcm.sta_pos,
        rtcm.sta_deltype,
        rtcm.sta_del,
        rtcm.sta_hgt,
        &rtcm.glo_fcn,
        rtcm.sta_glo_cp_bias,
    )
}

fn station_from_raw(raw: &mrtk_rcv::sbf::Raw) -> StationInfo {
    station_from_parts(
        &raw.sta_name,
        &raw.sta_recsno,
        &raw.sta_rectype,
        &raw.sta_recver,
        &raw.sta_antsno,
        &raw.sta_antdes,
        raw.sta_antsetup,
        raw.sta_pos,
        raw.sta_deltype,
        raw.sta_del,
        raw.sta_hgt,
        &raw.glo_fcn,
        raw.sta_glo_cp_bias,
    )
}

type TypeScan = BTreeMap<usize, (NavSys, Vec<(u8, u8)>)>;
type ObsTypeMap = BTreeMap<usize, (NavSys, Vec<ObsType>)>;

fn update_halfc(halfc: &mut HalfcTable, row: &mrtk_rtcm::msm::Obsd) {
    if row.sat <= 0 {
        return;
    }
    for slot in 0..SLOTS {
        if row.l[slot] == 0.0 {
            continue;
        }
        let entries = &mut halfc[(row.sat - 1) as usize][slot];
        if entries.is_empty() {
            entries.push(HalfcEntry {
                ts: row.time,
                te: row.time,
                stat: 0,
            });
        }
        let current = entries.last_mut().unwrap();
        if row.lli[slot] & LLI_SLIP != 0 {
            current.stat = 0;
        }
        if row.lli[slot] & LLI_HALFC != 0 {
            if current.stat == 0 {
                current.ts = row.time;
            }
            current.te = row.time;
            current.stat = 1;
        } else if current.stat == 1 {
            current.stat = if row.lli[slot] & LLI_HALFA != 0 {
                2
            } else if row.lli[slot] & LLI_HALFS != 0 {
                3
            } else {
                4
            };
            entries.push(HalfcEntry {
                ts: row.time,
                te: row.time,
                stat: 0,
            });
        }
    }
}

fn update_halfc_epoch(halfc: &mut HalfcTable, epoch: &Obs) {
    for row in &epoch.data[..epoch.n] {
        update_halfc(halfc, row);
    }
}

fn resolve_halfc(halfc: &HalfcTable, epoch: &mut Obs) {
    for row in &mut epoch.data[..epoch.n] {
        if row.sat <= 0 {
            continue;
        }
        for slot in 0..SLOTS {
            for entry in &halfc[(row.sat - 1) as usize][slot] {
                if entry.stat <= 1 {
                    continue;
                }
                if row.time.timediff(&entry.ts) < -DTTOL || row.time.timediff(&entry.te) > DTTOL {
                    continue;
                }
                // fidelity: resolve_halfc — stat2 adds no correction, stat3
                // adds +0.5 cycles and stat4 subtracts +0.5 cycles.
                if entry.stat == 3 {
                    row.l[slot] += 0.5;
                } else if entry.stat == 4 {
                    row.l[slot] -= 0.5;
                }
                row.lli[slot] &= !LLI_HALFC;
            }
            row.lli[slot] &= !(LLI_HALFA | LLI_HALFS);
        }
    }
}

fn scan_type_time_accept(time: Gtime, ts: Option<Gtime>, te: Option<Gtime>, ttol: f64) -> bool {
    // fidelity: scan_file/conversion input-loop prefilter uses the user ttol
    // directly; unlike convobs there is no DTTOL fallback here.
    if let Some(ts) = ts {
        if time.timediff(&ts) < -ttol {
            return false;
        }
    }
    if let Some(te) = te {
        if time.timediff(&te) > -ttol {
            return false;
        }
    }
    true
}

fn update_type_scan(systems: &mut TypeScan, epoch: &Obs, navsys: u32) {
    // fidelity: scan_file accumulates distinct observation codes in first-use
    // order and ORs their C/L/D/S measurement masks across the scan pass. The
    // output interval filter deliberately does not apply to this pass.
    for row in &epoch.data[..epoch.n] {
        let Some((sys, _, _)) = sat_id(row.sat) else {
            continue;
        };
        if sys_bits(sys) & navsys == 0 {
            continue;
        }
        let entry = &mut systems
            .entry(sys_order(sys))
            .or_insert_with(|| (sys, Vec::new()))
            .1;
        for slot in 0..SLOTS {
            let code = row.code[slot];
            if code == 0 {
                continue;
            }
            // fidelity: scan_file caps the per-system distinct-code list at
            // 32 entries; codes beyond the cap are never inserted and their
            // measurement masks never accumulate.
            let pos = match entry.iter().position(|(existing, _)| *existing == code) {
                Some(pos) => pos,
                None => {
                    if entry.len() >= 32 {
                        continue;
                    }
                    entry.push((code, 0));
                    entry.len() - 1
                }
            };
            let mut mask = 0u8;
            if row.p[slot] != 0.0 {
                mask |= 1;
            }
            if row.l[slot] != 0.0 {
                mask |= 2;
            }
            if row.d[slot] != 0.0 {
                mask |= 4;
            }
            if row.snr[slot] != 0 {
                mask |= 8;
            }
            entry[pos].1 |= mask;
        }
    }
}

fn finish_type_scan(systems: TypeScan) -> ObsTypeMap {
    let mut out = BTreeMap::new();
    for (order, (sys, mut entries)) in systems {
        // fidelity: sort_obstype — frequency index first, then descending
        // default-signal priority. Conversion intentionally uses the default
        // signal plan, matching upstream convbin.
        let bits = sys_bits(sys);
        entries.sort_by_key(|(code, _)| {
            (
                code2freq_idx(bits, *code, None),
                -getcodepri(bits, *code, "", None),
            )
        });
        let mut types = Vec::new();
        for (code, mask) in entries {
            if code2obs(code).is_empty() || code2freq_idx(bits, code, None) < 0 {
                continue;
            }
            for (bit, kind) in [(1, 'C'), (2, 'L'), (4, 'D'), (8, 'S')] {
                if mask & bit != 0 {
                    types.push(ObsType { code, kind });
                }
            }
        }
        out.insert(order, (sys, types));
    }
    out
}

fn filter_type_map_signal_masks(mut types: ObsTypeMap, opt: &Options) -> ObsTypeMap {
    for (sys, list) in types.values_mut() {
        let index = sys_order(*sys);
        let bits = sys_bits(*sys);
        list.retain(|ty| {
            ty.code > 0
                && opt.signal_mask[index][(ty.code - 1) as usize] == b'1'
                && code2freq_idx(bits, ty.code, None) < opt.freq_count
        });
    }
    types
}

fn reset_eph_store(ephs: &mut [Eph], gephs: &mut [Geph]) {
    // fidelity: scan_file clears navigation between the scan and conversion
    // passes while deliberately preserving receiver lock/loss state.
    for eph in ephs {
        *eph = Eph {
            iode: -1,
            iodc: -1,
            ..Default::default()
        };
    }
    for geph in gephs {
        *geph = Geph {
            iode: -1,
            ..Default::default()
        };
    }
}

fn convert_spp_options() -> SppOptions {
    // fidelity: setopt_apppos uses prcopt_default with only navsys replaced.
    // prcopt_default has ionoopt/tropopt off (with their fixed a-priori
    // variances), nf=2, 15 deg elevation and maxgdop=30.
    SppOptions {
        iono_brdc: false,
        trop_saas: false,
        use_iflc: false,
        iono_off_error: true,
        trop_off_error: true,
        ..Default::default()
    }
}

fn spp_observation_rows(epoch: &Obs, opt: &Options) -> Vec<SppObs> {
    epoch.data[..epoch.n]
        .iter()
        .filter(|row| row.p[0] != 0.0 && !opt.exsats.contains(&row.sat))
        .filter_map(|row| {
            let (sys, _) = satno2sysprn(row.sat)?;
            if sys_bits(sys) & opt.navsys == 0 {
                return None;
            }
            Some(SppObs {
                time: row.time,
                sat: row.sat,
                sys,
                p: row.p[0],
                snr: row.snr[0] as f64 * SNR_UNIT,
                snr2: row.snr[1] as f64 * SNR_UNIT,
                freq2_idx: 1,
                code: row.code[0],
                code2: row.code[1],
                p2: row.p[1],
                l: row.l[0],
                d: row.d[0],
                lli: row.lli[0],
            })
        })
        .collect()
}

fn nav_from_ephemeris_store(
    ephs: &[Eph],
    gephs: &[Geph],
    sephs: &[Seph],
    ion_gps: [f64; 8],
    ion_gal: [f64; 4],
    ion_qzs: [f64; 8],
    ion_cmp: [f64; 8],
    ion_irn: [f64; 8],
) -> mrtk_nav::eph::Nav {
    let mut nav = mrtk_nav::eph::Nav::default();
    nav.ion_gps = ion_gps;
    nav.ion_gal = ion_gal;
    nav.ion_qzs = ion_qzs;
    nav.ion_cmp = ion_cmp;
    nav.ion_irn = ion_irn;
    nav.eph = ephs.iter().copied().filter(|eph| eph.sat != 0).collect();
    nav.geph = gephs.iter().copied().filter(|geph| geph.sat != 0).collect();
    nav.seph = sephs.iter().copied().filter(|seph| seph.sat != 0).collect();
    nav
}

fn auto_approx_position(epoch: &Obs, nav: &mrtk_nav::eph::Nav, opt: &Options) -> Option<[f64; 3]> {
    // fidelity: setopt_apppos — point positioning with the last observation
    // data; only the ECEF position is transferred to the RINEX header.
    let rows = spp_observation_rows(epoch, opt);
    let sol = pntpos(&rows, nav, &convert_spp_options(), &nav.ion_gps)?;
    let rr = [sol.rr[0], sol.rr[1], sol.rr[2]];
    valid_norm3(rr).then_some(rr)
}

fn update_sbas_ephemeris(raw: &mut mrtk_rcv::sbf::Raw) -> Option<Seph> {
    // fidelity: convsbs feeds raw->sbsmsg through sbsupdatecorr; only the
    // type-9 GEO navigation decoder is needed for combined-nav output here.
    let msg = mrtk_nav::sbas::SbsMsg {
        week: raw.sbs_week,
        tow: raw.sbs_tow,
        prn: raw.sbs_prn,
        band: raw.sbs_band as u8,
        msg: raw.sbs_msg,
    };
    if mrtk_nav::sbas::sbsmsgtype(&msg) != 9
        || mrtk_nav::sbas::decode_sbstype9(&msg, &mut raw.nav_seph) != 1
    {
        return None;
    }
    let idx = (raw.sbs_prn - 120) as usize;
    raw.nav_seph.get(idx).copied()
}

fn scan_rtcm_file(
    datas: &[Vec<u8>],
    trtcm: Option<Gtime>,
    opt: &Options,
    input: fn(&mut mrtk_rtcm::rtcm::Rtcm, &mut std::io::Cursor<&[u8]>) -> i32,
) -> Scan {
    let (ts, te, ttol, navsys) = (opt.ts, opt.te, opt.ttol, opt.navsys);
    let mut rtcm = Box::new(mrtk_rtcm::rtcm::Rtcm::default());
    rtcm.opt = opt.rcvopt.clone();
    if let Some(time) = trtcm {
        rtcm.time = time;
    }
    // fidelity: conversion is a two-pass scan over every wildcard-expanded
    // input file with one persistent decoder. A post-te event terminates only
    // the current file's input loop, as in upstream convrnx_s.
    let mut type_scan = TypeScan::new();
    let mut halfc = new_halfc_table();
    let mut tstart = None;
    let mut file_mask = vec![false; datas.len()];
    for (file_index, data) in datas.iter().enumerate() {
        let mut cursor = std::io::Cursor::new(data.as_slice());
        loop {
            let ret = input(&mut rtcm, &mut cursor);
            if ret < -1 {
                break;
            }
            // fidelity: input_strfile stamps tstart at the first event before
            // the scan loop applies the ts/te prefilter.
            if tstart.is_none() && ret >= 1 && rtcm.time.sec != 0 {
                tstart = Some(rtcm.time);
            }
            if ts.is_some_and(|start| rtcm.time.timediff(&start) < -ttol) {
                continue;
            }
            if te.is_some_and(|end| rtcm.time.timediff(&end) > -ttol) {
                break;
            }
            file_mask[file_index] = true;
            if ret == 1 && rtcm.obs.n > 0 {
                update_type_scan(&mut type_scan, &rtcm.obs, navsys);
                if opt.halfcyc {
                    update_halfc_epoch(&mut halfc, &rtcm.obs);
                }
            }
        }
    }
    let types = finish_type_scan(type_scan);
    harvest_geph_channels(&rtcm.nav_geph, &mut rtcm.glo_fcn);
    let mut station = station_from_rtcm(&rtcm);
    reset_eph_store(&mut rtcm.nav_eph, &mut rtcm.nav_geph);
    let mut epochs = Vec::new();
    let mut nav = Vec::new();
    let mut auto_pos = None;
    for (file_index, data) in datas.iter().enumerate() {
        if !file_mask[file_index] {
            continue;
        }
        let mut cursor = std::io::Cursor::new(data.as_slice());
        loop {
            let ret = input(&mut rtcm, &mut cursor);
            if ret < -1 {
                break;
            }
            if ts.is_some_and(|start| rtcm.time.timediff(&start) < -ttol) {
                continue;
            }
            if te.is_some_and(|end| rtcm.time.timediff(&end) > -ttol) {
                break;
            }
            match ret {
                1 => {
                    epochs.push(rtcm.obs.clone());
                    if auto_pos.is_none() && !valid_norm3(station.approx_pos) {
                        let nav_store = nav_from_ephemeris_store(
                            &rtcm.nav_eph,
                            &rtcm.nav_geph,
                            &[],
                            [0.0; 8],
                            [0.0; 4],
                            [0.0; 8],
                            [0.0; 8],
                            [0.0; 8],
                        );
                        auto_pos = auto_approx_position(&rtcm.obs, &nav_store, opt);
                    }
                }
                2 => {
                    let sat = rtcm.ephsat;
                    let record = if let Some((mrtk_io::NavSys::Glo, prn)) = satno2sysprn(sat) {
                        rtcm.nav_geph
                            .get((prn - 1) as usize)
                            .map(|geph| NavRecord::Geph(*geph))
                    } else if sat > 0 {
                        let idx = (sat - 1) as usize + 231 * rtcm.ephset.max(0) as usize;
                        rtcm.nav_eph.get(idx).map(|eph| NavRecord::Eph(*eph))
                    } else {
                        None
                    };
                    if let Some(record) = record {
                        if convnav_screen_at(rtcm.time, sat, ts, te) {
                            nav.push(record);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(pos) = auto_pos {
        station.approx_pos = pos;
    }
    let mut navh = mrtk_nav::Nav::default();
    navh.utc_gps = rtcm.utc_gps;
    Scan {
        epochs,
        nav,
        station,
        types,
        file_mask,
        halfc,
        navh,
        tstart,
        sbs: Vec::new(),
    }
}

fn rinex_slot_code(packed: u16) -> u8 {
    if packed == 0 {
        return 0;
    }
    let hi = (packed >> 8) as u8 as char;
    let lo = packed as u8 as char;
    mrtk_io::sigplan::obs2code(&format!("{hi}{lo}"))
}

fn rinex_input_epochs(data: &[u8]) -> Vec<Obs> {
    let text = String::from_utf8_lossy(data);
    let version = text
        .lines()
        .next()
        .and_then(|line| line[..9.min(line.len())].trim().parse::<f64>().ok())
        .unwrap_or(0.0);
    let rows = if version < 3.0 {
        mrtk_io::rinex2_obs::read_rinex2_obs_str_stream(&text)
    } else {
        mrtk_io::rinex_obs::read_rinex_obs_str_stream(&text)
    };
    let Ok(rows) = rows else {
        return Vec::new();
    };
    let mut epochs: Vec<Obs> = Vec::new();
    for row in rows {
        let new_epoch = epochs.last().is_none_or(|epoch: &Obs| {
            epoch.n == 0 || epoch.data[0].time.timediff(&row.time) != 0.0
        });
        if new_epoch {
            epochs.push(Obs::default());
        }
        let Some(epoch) = epochs.last_mut() else {
            continue;
        };
        if epoch.n >= epoch.data.len() {
            continue;
        }
        let dst = &mut epoch.data[epoch.n];
        *dst = mrtk_rtcm::msm::Obsd::default();
        dst.time = row.time;
        dst.sat = row.sat;
        dst.rcv = row.rcv as i32;
        for slot in 0..SLOTS {
            dst.code[slot] = rinex_slot_code(row.code[slot]);
            dst.l[slot] = row.l[slot];
            dst.p[slot] = row.p[slot];
            dst.d[slot] = row.d[slot];
            dst.snr[slot] = if row.snr[slot] == 0.0 {
                0
            } else {
                mrtk_rtcm::msm::obsd_snr_u16(row.snr[slot])
            };
            dst.lli[slot] = row.lli[slot];
        }
        epoch.n += 1;
    }
    epochs
}

fn rinex_nav_record_ids(text: &str) -> Vec<String> {
    let mut body = false;
    let mut ids = Vec::new();
    for line in text.lines() {
        if !body {
            if line.contains("END OF HEADER") {
                body = true;
            }
            continue;
        }
        let bytes = line.as_bytes();
        if bytes.len() >= 3
            && matches!(bytes[0], b'G' | b'R' | b'E' | b'J' | b'C' | b'S' | b'I')
            && bytes[1].is_ascii_digit()
            && bytes[2].is_ascii_digit()
        {
            ids.push(line[..3].to_string());
        }
    }
    ids
}

fn pop_eph_record(ephs: &mut VecDeque<Eph>, id: &str) -> Option<NavRecord> {
    let matches = ephs
        .front()
        .and_then(|eph| sat_id(eph.sat))
        .is_some_and(|(_, _, rid)| rid == id);
    if matches {
        ephs.pop_front().map(NavRecord::Eph)
    } else {
        None
    }
}

fn pop_geph_record(gephs: &mut VecDeque<Geph>, id: &str) -> Option<NavRecord> {
    let matches = gephs
        .front()
        .and_then(|geph| sat_id(geph.sat))
        .is_some_and(|(_, _, rid)| rid == id);
    if matches {
        gephs.pop_front().map(NavRecord::Geph)
    } else {
        None
    }
}

fn pop_seph_record(sephs: &mut VecDeque<Seph>, id: &str) -> Option<NavRecord> {
    let matches = sephs
        .front()
        .and_then(|seph| sat_id(seph.sat))
        .is_some_and(|(_, _, rid)| rid == id);
    if matches {
        sephs.pop_front().map(NavRecord::Seph)
    } else {
        None
    }
}

fn rinex_nav_input_records(text: &str, input_nav: mrtk_nav::Nav) -> Vec<NavRecord> {
    let mut ephs: VecDeque<Eph> = input_nav.eph.into_iter().collect();
    let mut gephs: VecDeque<Geph> = input_nav.geph.into_iter().collect();
    let mut sephs: VecDeque<Seph> = input_nav.seph.into_iter().collect();
    let mut records = Vec::new();
    for id in rinex_nav_record_ids(text) {
        let record = match id.as_bytes()[0] {
            b'R' => pop_geph_record(&mut gephs, &id),
            b'S' => pop_seph_record(&mut sephs, &id),
            _ => pop_eph_record(&mut ephs, &id),
        };
        if let Some(record) = record {
            records.push(record);
        }
    }
    records
}

fn nav_record_system(record: &NavRecord) -> Option<NavSys> {
    let sat = match record {
        NavRecord::Eph(eph) => eph.sat,
        NavRecord::Geph(geph) => geph.sat,
        NavRecord::Seph(seph) => seph.sat,
    };
    satno2sysprn(sat).map(|(sys, _)| sys)
}

fn convnav_event_time(record: &NavRecord) -> Gtime {
    match record {
        NavRecord::Eph(eph) => eph.ttr,
        NavRecord::Geph(geph) => geph.tof,
        NavRecord::Seph(seph) => seph.tof,
    }
}

fn convnav_screen_at(time: Gtime, sat: i32, ts: Option<Gtime>, te: Option<Gtime>) -> bool {
    const DTTOL: f64 = 0.025;
    const MAXDTOE_SBS: f64 = 360.0;
    if ts.is_none() && te.is_none() {
        return true;
    }
    let dtoe = match satno2sysprn(sat).map(|(sys, _)| sys) {
        Some(mrtk_io::NavSys::Glo) => mrtk_nav::MAXDTOE_GLO,
        Some(mrtk_io::NavSys::Gal) => mrtk_nav::MAXDTOE_GAL,
        Some(mrtk_io::NavSys::Qzs) => mrtk_nav::MAXDTOE_QZS,
        Some(mrtk_io::NavSys::Cmp) => mrtk_nav::MAXDTOE_CMP,
        Some(mrtk_io::NavSys::Sbs) => MAXDTOE_SBS,
        _ => mrtk_nav::MAXDTOE,
    };
    // fidelity: convnav shifts only the start bound back by the per-system
    // MAXDTOE before applying the ordinary screent DTTOL inequalities to the
    // stream event time (not independently to ephemeris reference times).
    let ts = ts.map(|time| time.timeadd(-dtoe));
    ts.is_none_or(|start| time.timediff(&start) >= -DTTOL)
        && te.is_none_or(|end| time.timediff(&end) < DTTOL)
}

fn convnav_time_accept(record: &NavRecord, ts: Option<Gtime>, te: Option<Gtime>) -> bool {
    let (time, sat) = match record {
        NavRecord::Eph(eph) => (eph.ttr, eph.sat),
        NavRecord::Geph(geph) => (geph.tof, geph.sat),
        NavRecord::Seph(seph) => (seph.tof, seph.sat),
    };
    convnav_screen_at(time, sat, ts, te)
}

// fidelity: multi-file RINEX inputs share one accumulated nav header store in
// upstream; a later file overwrites only the system arrays it actually carries.
fn merge_navh(dst: &mut mrtk_nav::Nav, src: &mrtk_nav::Nav) {
    macro_rules! merge {
        ($field:ident) => {
            if src.$field.iter().any(|v| *v != 0.0) {
                dst.$field = src.$field;
            }
        };
    }
    merge!(ion_gps);
    merge!(ion_gal);
    merge!(ion_qzs);
    merge!(ion_cmp);
    merge!(ion_irn);
    merge!(utc_gps);
    merge!(utc_glo);
    merge!(utc_gal);
    merge!(utc_qzs);
    merge!(utc_cmp);
    merge!(utc_irn);
    merge!(utc_sbs);
}

fn scan_rinex(datas: &[Vec<u8>], opt: &Options) -> Scan {
    let (ts, te, ttol, navsys) = (opt.ts, opt.te, opt.ttol, opt.navsys);
    // fidelity: multiple wildcard-expanded RINEX inputs are converted in one
    // pass per file; a post-te event terminates only the current file's input
    // loop, the type scan unions every file, and convobs handover duplicate
    // suppression applies across file boundaries.
    let mut epochs = Vec::new();
    let mut nav = Vec::new();
    let mut type_scan = TypeScan::new();
    let mut halfc = new_halfc_table();
    let mut navh = mrtk_nav::Nav::default();
    let mut tstart = None;
    let mut file_mask = vec![false; datas.len()];
    for (file_index, data) in datas.iter().enumerate() {
        let text = String::from_utf8_lossy(data);
        let first = text.lines().next().unwrap_or("");
        let rinex_type = first.chars().nth(20);
        let version = first[..9.min(first.len())]
            .trim()
            .parse::<f64>()
            .unwrap_or(0.0);
        if rinex_type != Some('O') {
            let mut records = Vec::new();
            if version < 3.0 && rinex_type == Some('G') {
                if let Ok(input_nav) = mrtk_io::rinex2_nav::read_rinex2_nav_str(&text) {
                    records.extend(input_nav.geph.into_iter().map(NavRecord::Geph));
                }
            } else if version >= 3.0 {
                if let Ok(input_nav) = mrtk_io::rinex_nav::read_rinex_nav_str(&text) {
                    merge_navh(&mut navh, &input_nav);
                    records = rinex_nav_input_records(&text, input_nav);
                }
            }
            if tstart.is_none() {
                if let Some(first) = records.first() {
                    tstart = Some(convnav_event_time(first));
                }
            }
            for record in records {
                // fidelity: readrnxnavb applies the navsys mask while decoding the
                // RINEX record, so an excluded-system navigation record is not an
                // input event and cannot terminate the post-te scan.
                if nav_record_system(&record).is_some_and(|sys| sys_bits(sys) & navsys == 0) {
                    continue;
                }
                let time = convnav_event_time(&record);
                // fidelity: the conversion input loop first applies the unshifted
                // event-time prefilter and terminates at the first post-te event;
                // convnav's own MAXDTOE-backshifted screen runs only after that.
                if ts.is_some_and(|start| time.timediff(&start) < -ttol) {
                    continue;
                }
                file_mask[file_index] = true;
                if te.is_some_and(|end| time.timediff(&end) > -ttol) {
                    break;
                }
                if convnav_time_accept(&record, ts, te) {
                    nav.push(record);
                }
            }
            continue;
        }
        let file_epochs = rinex_input_epochs(data);
        if tstart.is_none() {
            if let Some(first) = file_epochs.iter().find(|epoch| epoch.n > 0) {
                tstart = Some(first.data[0].time);
            }
        }
        for epoch in &file_epochs {
            if epoch.n > 0 && scan_type_time_accept(epoch.data[0].time, ts, te, ttol) {
                file_mask[file_index] = true;
                update_type_scan(&mut type_scan, epoch, navsys);
                if opt.halfcyc {
                    update_halfc_epoch(&mut halfc, epoch);
                }
            }
        }
        epochs.extend(file_epochs);
    }
    Scan {
        epochs,
        nav,
        station: station_from_parts(
            "", "", "", "", "", "", 0, [0.0; 3], 0, [0.0; 3], 0.0, &[0; 27], [0.0; 4],
        ),
        types: finish_type_scan(type_scan),
        file_mask,
        halfc,
        navh,
        tstart,
        sbs: Vec::new(),
    }
}

fn scan_rtcm2(datas: &[Vec<u8>], trtcm: Option<Gtime>, opt: &Options) -> Scan {
    scan_rtcm_file(datas, trtcm, opt, |rtcm, cursor| {
        mrtk_rtcm::rtcm2::input_rtcm2f(rtcm, cursor)
    })
}

fn scan_rtcm3(datas: &[Vec<u8>], trtcm: Option<Gtime>, opt: &Options) -> Scan {
    scan_rtcm_file(datas, trtcm, opt, |rtcm, cursor| {
        mrtk_rtcm::rtcm::input_rtcm3f(rtcm, cursor)
    })
}

fn scan_raw(datas: &[Vec<u8>], format: Format, opt: &Options) -> Scan {
    let (ts, te, ttol, navsys) = (opt.ts, opt.te, opt.ttol, opt.navsys);
    let fmt = match format {
        Format::Oem4 => mrtk_rcv::STRFMT_OEM4,
        Format::Oem3 => mrtk_rcv::STRFMT_OEM3,
        Format::Ubx => mrtk_rcv::STRFMT_UBX,
        Format::Ss2 => mrtk_rcv::STRFMT_SS2,
        Format::Cres => mrtk_rcv::STRFMT_CRES,
        Format::Stq => mrtk_rcv::STRFMT_STQ,
        Format::Javad => mrtk_rcv::STRFMT_JAVAD,
        Format::Nvs => mrtk_rcv::STRFMT_NVS,
        Format::Binex => mrtk_rcv::STRFMT_BINEX,
        Format::Rt17 => mrtk_rcv::STRFMT_RT17,
        Format::Sbf => mrtk_rcv::STRFMT_SEPT,
        Format::Qgc => mrtk_rcv::STRFMT_QGC,
        Format::Rtcm2 | Format::Rtcm3 | Format::Rinex => unreachable!(),
    };
    let mut raw = mrtk_rcv::sbf::Raw::default();
    // fidelity: convrnx copies opt->rcvopt into raw->opt (and the embedded
    // QGC RTCM3 decoder) at every file open, so receiver options like
    // -EPHALL/-STA= reach the frame decoders.
    raw.opt = opt.rcvopt.clone();
    let mut type_scan = TypeScan::new();
    let mut halfc = new_halfc_table();
    let mut tstart = None;
    let mut file_mask = vec![false; datas.len()];
    // fidelity: convrnx.c seeds str->time with opt->ts-1s for receiver formats
    // and open_strfile() copies it into raw->time at each file open; without
    // it the persistent decoder would carry stale end-of-stream time into the
    // conversion pass and pre-obs messages (e.g. SBAS) decode wrong.
    let mut strtime = match ts {
        Some(start) => start.timeadd(-1.0),
        None => Gtime::default(),
    };
    for (file_index, data) in datas.iter().enumerate() {
        let mut cursor = std::io::Cursor::new(data.as_slice());
        raw.time = strtime;
        loop {
            let ret = mrtk_rcv::input_rawf(&mut raw, fmt, &mut cursor);
            if ret < -1 {
                break;
            }
            if ret >= 1 {
                strtime = raw.time;
            }
            if tstart.is_none() && ret >= 1 && raw.time.sec != 0 {
                tstart = Some(raw.time);
            }
            if ts.is_some_and(|start| raw.time.timediff(&start) < -ttol) {
                continue;
            }
            if te.is_some_and(|end| raw.time.timediff(&end) > -ttol) {
                break;
            }
            file_mask[file_index] = true;
            if ret == 1 && raw.obs.n > 0 {
                update_type_scan(&mut type_scan, &raw.obs, navsys);
                if opt.halfcyc {
                    update_halfc_epoch(&mut halfc, &raw.obs);
                }
            }
        }
    }
    let types = finish_type_scan(type_scan);
    harvest_geph_channels(&raw.nav_geph, &mut raw.glo_fcn);
    raw.rtcm.glo_fcn[..27].copy_from_slice(&raw.glo_fcn);
    let mut station = station_from_raw(&raw);
    reset_eph_store(&mut raw.nav_eph, &mut raw.nav_geph);
    reset_eph_store(&mut raw.rtcm.nav_eph, &mut raw.rtcm.nav_geph);
    for seph in &mut raw.nav_seph {
        *seph = Seph::default();
    }
    let mut epochs = Vec::new();
    let mut nav = Vec::new();
    let mut sbs = Vec::new();
    let mut auto_pos = None;
    strtime = tstart.unwrap_or_default();
    for (file_index, data) in datas.iter().enumerate() {
        if !file_mask[file_index] {
            continue;
        }
        let mut cursor = std::io::Cursor::new(data.as_slice());
        raw.time = strtime;
        loop {
            let ret = mrtk_rcv::input_rawf(&mut raw, fmt, &mut cursor);
            if ret < -1 {
                break;
            }
            if ret >= 1 {
                strtime = raw.time;
            }
            if ts.is_some_and(|start| raw.time.timediff(&start) < -ttol) {
                continue;
            }
            if te.is_some_and(|end| raw.time.timediff(&end) > -ttol) {
                break;
            }
            match ret {
                1 => {
                    epochs.push(raw.obs.clone());
                    if auto_pos.is_none() && !valid_norm3(station.approx_pos) {
                        let nav_store = nav_from_ephemeris_store(
                            &raw.nav_eph,
                            &raw.nav_geph,
                            &raw.nav_seph,
                            raw.ion_gps,
                            raw.ion_gal,
                            raw.ion_qzs,
                            raw.ion_cmp,
                            raw.ion_irn,
                        );
                        auto_pos = auto_approx_position(&raw.obs, &nav_store, opt);
                    }
                }
                2 => {
                    let sat = raw.ephsat;
                    let record = if let Some((mrtk_io::NavSys::Sbs, prn)) = satno2sysprn(sat) {
                        raw.nav_seph
                            .get((prn - 120) as usize)
                            .map(|seph| NavRecord::Seph(*seph))
                    } else if let Some((mrtk_io::NavSys::Glo, prn)) = satno2sysprn(sat) {
                        raw.nav_geph
                            .get((prn - 1) as usize)
                            .map(|geph| NavRecord::Geph(*geph))
                    } else if sat > 0 {
                        let idx = (sat - 1) as usize + 231 * raw.ephset.max(0) as usize;
                        raw.nav_eph.get(idx).map(|eph| NavRecord::Eph(*eph))
                    } else {
                        None
                    };
                    if let Some(record) = record {
                        if convnav_screen_at(raw.time, sat, ts, te) {
                            nav.push(record);
                        }
                    }
                }
                3 => {
                    sbs.push(SbsEvent {
                        week: raw.sbs_week,
                        tow: raw.sbs_tow,
                        prn: raw.sbs_prn,
                        msg: raw.sbs_msg,
                    });
                    if let Some(seph) = update_sbas_ephemeris(&mut raw) {
                        nav.push(NavRecord::Seph(seph));
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(pos) = auto_pos {
        station.approx_pos = pos;
    }
    let mut navh = mrtk_nav::Nav::default();
    navh.ion_gps = raw.ion_gps;
    navh.ion_gal = raw.ion_gal;
    navh.ion_qzs = raw.ion_qzs;
    navh.ion_cmp = raw.ion_cmp;
    navh.ion_irn = raw.ion_irn;
    navh.utc_gps = raw.utc_gps;
    navh.utc_glo = raw.utc_glo;
    navh.utc_gal = raw.utc_gal;
    navh.utc_qzs = raw.utc_qzs;
    navh.utc_cmp = raw.utc_cmp;
    navh.utc_irn = raw.utc_irn;
    navh.utc_sbs = raw.utc_sbs;
    Scan {
        epochs,
        nav,
        station,
        types,
        file_mask,
        halfc,
        navh,
        tstart,
        sbs,
    }
}

fn filtered_epochs(epochs_in: Vec<Obs>, opt: &Options, halfc: &HalfcTable) -> Vec<Obs> {
    let ttol = if opt.ttol > 0.0 { opt.ttol } else { DTTOL };
    let mut merged: Vec<Obs> = Vec::new();
    // fidelity: convobs save_slips/rest_slips. Slip bits are remembered before
    // time/interval filtering and re-applied to the next epoch whose carrier is valid.
    let mut slips = [[false; SLOTS]; 256];
    let mut tend: Option<Gtime> = None;
    for mut epoch in epochs_in {
        if epoch.n == 0 {
            continue;
        }
        let time = epoch.data[0].time;
        // fidelity: convobs suppresses multiple-file handover duplicates with
        // the raw user ttol before saving slip state; default ttol=0 does not
        // suppress an exactly equal timestamp.
        if tend.is_some_and(|end| time.timediff(&end) < opt.ttol) {
            continue;
        }
        tend = Some(time);
        for row in &epoch.data[..epoch.n] {
            if row.sat <= 0 {
                continue;
            }
            for (slot, bits) in row.lli.iter().enumerate().take(SLOTS) {
                if bits & LLI_SLIP != 0 {
                    slips[(row.sat - 1) as usize][slot] = true;
                }
            }
        }
        if let Some(ts) = opt.ts {
            if time.timediff(&ts) < -ttol {
                continue;
            }
        }
        if let Some(te) = opt.te {
            if time.timediff(&te) >= ttol {
                continue;
            }
        }
        // fidelity: convobs writes receiver order rather than sorting by satellite.
        if opt.tint > 0.0 {
            let (_, tow) = time.time2gpst();
            if (tow + ttol).rem_euclid(opt.tint) > ttol * 2.0 {
                continue;
            }
        }
        for row in &mut epoch.data[..epoch.n] {
            if row.sat <= 0 {
                continue;
            }
            for slot in 0..SLOTS {
                let remembered = &mut slips[(row.sat - 1) as usize][slot];
                if row.l[slot] != 0.0 && *remembered {
                    row.lli[slot] |= LLI_SLIP;
                    *remembered = false;
                }
            }
        }
        if opt.halfcyc {
            resolve_halfc(halfc, &mut epoch);
        }
        merged.push(epoch);
    }
    merged
}

fn sys_letter(sys: NavSys) -> char {
    match sys {
        NavSys::Gps => 'G',
        NavSys::Glo => 'R',
        NavSys::Gal => 'E',
        NavSys::Qzs => 'J',
        NavSys::Cmp => 'C',
        NavSys::Irn => 'I',
        NavSys::Sbs => 'S',
    }
}

fn sys_bits(sys: NavSys) -> u32 {
    match sys {
        NavSys::Gps => mrtk_io::sigplan::SYS_GPS,
        NavSys::Sbs => mrtk_io::sigplan::SYS_SBS,
        NavSys::Glo => mrtk_io::sigplan::SYS_GLO,
        NavSys::Gal => mrtk_io::sigplan::SYS_GAL,
        NavSys::Qzs => mrtk_io::sigplan::SYS_QZS,
        NavSys::Cmp => mrtk_io::sigplan::SYS_CMP,
        NavSys::Irn => mrtk_io::sigplan::SYS_IRN,
    }
}

fn sys_order(sys: NavSys) -> usize {
    match sys {
        NavSys::Gps => 0,
        NavSys::Glo => 1,
        NavSys::Gal => 2,
        NavSys::Qzs => 3,
        NavSys::Sbs => 4,
        NavSys::Cmp => 5,
        NavSys::Irn => 6,
    }
}

fn sat_id(sat: i32) -> Option<(NavSys, i32, String)> {
    let (sys, mut prn) = satno2sysprn(sat)?;
    if sys == NavSys::Qzs {
        prn -= 192;
    } else if sys == NavSys::Sbs {
        prn -= 100;
    }
    let letter = sys_letter(sys);
    if letter == ' ' {
        return None;
    }
    Some((sys, prn, format!("{letter}{prn:02}")))
}

#[derive(Clone)]
struct ObsType {
    code: u8,
    kind: char,
}

fn padded80(s: String) -> String {
    if s.len() >= 80 {
        s[..80].to_string()
    } else {
        format!("{s:<80}")
    }
}

fn rinex_coord_value(value: f64) -> f64 {
    // fidelity: outrnxobsh clamps oversized approximate-position and antenna
    // delta components back to zero before formatting.
    if value.abs() < 1e8 {
        value
    } else {
        0.0
    }
}

fn fit_width(text: &str, width: usize) -> String {
    let truncated: String = text.chars().take(width).collect();
    format!("{truncated:<width$}")
}

fn field20(text: &str) -> String {
    fit_width(text, 20)
}

fn comment_line(text: &str) -> String {
    format!("{}{}", fit_width(text, 60), field20("COMMENT"))
}

fn rinex_date() -> String {
    let ep = timeget().epoch();
    format!(
        "{:04.0}{:02.0}{:02.0} {:02.0}{:02.0}{:02.0} UTC",
        ep[0], ep[1], ep[2], ep[3], ep[4], ep[5]
    )
}

fn program_line() -> String {
    format!(
        "{}{}{}{}",
        field20("CONVBIN 0.7.20"),
        field20(""),
        field20(&rinex_date()),
        field20("PGM / RUN BY / DATE")
    )
}

fn format_name(format: Format) -> &'static str {
    match format {
        Format::Rtcm2 => "RTCM 2",
        Format::Rtcm3 => "RTCM 3",
        Format::Oem4 => "NovAtel OEM7",
        Format::Oem3 => "NovAtel OEM3",
        Format::Ubx => "u-blox UBX",
        Format::Ss2 => "Superstar II",
        Format::Cres => "Hemisphere",
        Format::Stq => "SkyTraq",
        Format::Javad => "Javad GREIS",
        Format::Nvs => "NVS BINR",
        Format::Binex => "BINEX",
        Format::Rt17 => "Trimble RT17",
        Format::Sbf => "Septentrio SBF",
        Format::Qgc => "Quectel QGC",
        Format::Rinex => "RINEX",
    }
}

fn write_file_comments(
    file: &mut impl Write,
    format: Format,
    inputs: &[String],
) -> std::io::Result<()> {
    writeln!(
        file,
        "{}",
        comment_line(&format!("format: {}", format_name(format)))
    )?;
    for input in inputs {
        writeln!(file, "{}", comment_line(&format!("log: {input}")))?;
    }
    Ok(())
}

fn write_time_header(file: &mut impl Write, label: &str, time: Gtime) -> std::io::Result<()> {
    let ep = time.epoch();
    writeln!(
        file,
        "  {:04.0}    {:02.0}    {:02.0}    {:02.0}    {:02.0}   {:010.7}     {:<12}{}",
        ep[0],
        ep[1],
        ep[2],
        ep[3],
        ep[4],
        ep[5],
        "GPS",
        field20(label)
    )
}

fn phase_reference(sys: NavSys, obs: &str) -> bool {
    match sys {
        NavSys::Gps => matches!(obs, "1C" | "2P" | "5I"),
        NavSys::Glo => matches!(obs, "1C" | "4A" | "2C" | "6A" | "3I"),
        NavSys::Gal => matches!(obs, "1B" | "5I" | "7I" | "8I" | "6B"),
        NavSys::Qzs => matches!(obs, "1C" | "2S" | "5I" | "5D" | "6S"),
        NavSys::Sbs => matches!(obs, "1C" | "5I"),
        NavSys::Cmp => matches!(obs, "2I" | "1D" | "5D" | "7I" | "7D" | "8D" | "6I"),
        NavSys::Irn => matches!(obs, "5A" | "9A"),
    }
}

fn write_phase_shift_header(
    file: &mut impl Write,
    types: &BTreeMap<usize, (NavSys, Vec<ObsType>)>,
) -> std::io::Result<()> {
    for (sys, list) in types.values() {
        for ty in list {
            if ty.kind != 'L' {
                continue;
            }
            let code = code2obs(ty.code);
            let obs = format!("L{code}");
            if phase_reference(*sys, code) {
                writeln!(
                    file,
                    "{} {:>3} {:54}{}",
                    sys_letter(*sys),
                    obs,
                    "",
                    field20("SYS / PHASE SHIFT")
                )?;
            } else {
                // fidelity: convbin phase-shift correction is disabled unless
                // the unimplemented half-cycle lane enables it; with the
                // implemented options the shift column is zero.
                writeln!(
                    file,
                    "{} {:>3} {:8.5}{:46}{}",
                    sys_letter(*sys),
                    obs,
                    0.0,
                    "",
                    field20("SYS / PHASE SHIFT")
                )?;
            }
        }
    }
    Ok(())
}

fn write_glo_channel_header(file: &mut impl Write, station: &StationInfo) -> std::io::Result<()> {
    let mut entries = Vec::new();
    for (i, stored) in station.glo_fcn.iter().enumerate() {
        if *stored > 0 {
            entries.push((i + 1, *stored as i32 - 8));
        }
    }
    let chunks = if entries.is_empty() {
        1
    } else {
        entries.len().div_ceil(8)
    };
    for chunk_ix in 0..chunks {
        let mut line = if chunk_ix == 0 {
            format!("{:3}", entries.len())
        } else {
            "   ".to_string()
        };
        let start = chunk_ix * 8;
        let mut used = 0usize;
        for (prn, fcn) in entries.iter().skip(start).take(8) {
            line.push_str(&format!(" R{prn:02} {fcn:2}"));
            used += 1;
        }
        line.push_str(&" ".repeat((8 - used) * 7));
        line.push(' ');
        line.push_str(&field20("GLONASS SLOT / FRQ #"));
        writeln!(file, "{line}")?;
    }
    writeln!(
        file,
        " C1C {:8.3} C1P {:8.3} C2C {:8.3} C2P {:8.3}{:8}{}",
        station.glo_cp_bias[0],
        station.glo_cp_bias[1],
        station.glo_cp_bias[2],
        station.glo_cp_bias[3],
        "",
        field20("GLONASS COD/PHS/BIS")
    )
}

fn measurement_slot(row: &mrtk_rtcm::msm::Obsd, code: u8) -> Option<usize> {
    // fidelity: obsindex — output lookup is by observation code in slot order,
    // not by a scan-time slot assignment.
    row.code.iter().position(|existing| *existing == code)
}

/// fidelity: convrnx.c convcode — converts a RINEX3 observation type label
/// (kind letter + 2-char obs code) into the RINEX2 form in place.
fn convcode_ver2(rnxver: i32, sysbits: u32, type3: &str) -> String {
    let mut ty = type3.to_string();
    let suffix = &type3[1..];
    let is = |bits: u32| sysbits & bits != 0;
    if rnxver >= 212 && (is(SYS_GPS) || is(SYS_QZS) || is(SYS_SBS)) && suffix == "1C" {
        ty = format!("{}A", &type3[..1]);
    } else if rnxver >= 212
        && (is(SYS_GPS) || is(SYS_QZS))
        && (suffix == "1S" || suffix == "1L" || suffix == "1X")
    {
        ty = format!("{}B", &type3[..1]);
    } else if rnxver >= 212
        && (is(SYS_GPS) || is(SYS_QZS))
        && (suffix == "2S" || suffix == "2L" || suffix == "2X")
    {
        ty = format!("{}C", &type3[..1]);
    } else if rnxver >= 212 && is(SYS_GLO) && suffix == "1C" {
        ty = format!("{}A", &type3[..1]);
    } else if rnxver >= 212 && is(SYS_GLO) && suffix == "2C" {
        ty = format!("{}D", &type3[..1]);
    } else if is(SYS_CMP) && (suffix == "2I" || suffix == "2Q" || suffix == "2X") {
        ty = format!("{}2", &type3[..1]);
    } else if type3 == "C1P" || type3 == "C1W" || type3 == "C1Y" || type3 == "C1N" {
        ty = "P1".to_string();
    } else if type3 == "C2P" || type3 == "C2W" || type3 == "C2Y" || type3 == "C2N" || type3 == "C2D"
    {
        ty = "P2".to_string();
    } else {
        ty.truncate(2);
    }
    ty
}

/// fidelity: setopt_obstype for rnxver <= 2.99 — builds the single combined
/// observation-type table across all systems with convcode deduplication.
fn ver2_combined_types(types: &ObsTypeMap, opt: &Options) -> Vec<String> {
    let mut table: Vec<String> = Vec::new();
    for (sys, list) in types.values() {
        let bits = sys_bits(*sys);
        for ty in list {
            if ty.kind == 'D' && !opt.doppler {
                continue;
            }
            if ty.kind == 'S' && !opt.snr {
                continue;
            }
            let type3 = format!("{}{}", ty.kind, code2obs(ty.code));
            if type3.starts_with('C') && type3.ends_with('N') {
                continue;
            }
            let converted = convcode_ver2(opt.rnxver, bits, &type3);
            if !table.contains(&converted) {
                table.push(converted);
            }
        }
    }
    table
}

/// fidelity: obsindex for rnxver <= 2.99 — locates the measurement slot whose
/// code matches a converted RINEX2 type for the satellite system.
fn obsindex_ver2(
    row: &mrtk_rtcm::msm::Obsd,
    sysbits: u32,
    tobs: &str,
    mask: &[u8; 71],
    rnxver: i32,
) -> Option<usize> {
    for slot in 0..SLOTS {
        let code = row.code[slot];
        if code == 0 {
            continue;
        }
        if mask[(code - 1) as usize] == b'0' {
            continue;
        }
        let id = code2obs(code);
        if id.is_empty() {
            continue;
        }
        let digit = tobs.as_bytes().get(1).copied().unwrap_or(0) as char;
        let matched =
            if tobs == "C1" && (sysbits & (SYS_GPS | SYS_GLO | SYS_QZS | SYS_SBS | SYS_CMP)) != 0 {
                id == "1C"
            } else if tobs == "P1" {
                id == "1P" || id == "1W" || id == "1Y" || id == "1N"
            } else if tobs == "C2" && (sysbits & (SYS_GPS | SYS_QZS)) != 0 {
                id == "2S" || id == "2L" || id == "2X"
            } else if tobs == "C2" && sysbits & SYS_GLO != 0 {
                id == "2C"
            } else if tobs == "P2" {
                id == "2P" || id == "2W" || id == "2Y" || id == "2N" || id == "2D"
            } else if rnxver >= 212 && digit == 'A' {
                // fidelity: ver2.12 L1C/A
                id == "1C"
            } else if rnxver >= 212 && digit == 'B' {
                // fidelity: ver2.12 L1C
                id == "1S" || id == "1L" || id == "1X"
            } else if rnxver >= 212 && digit == 'C' {
                // fidelity: ver2.12 L2C
                id == "2S" || id == "2L" || id == "2X"
            } else if rnxver >= 212 && digit == 'D' && sysbits & SYS_GLO != 0 {
                // fidelity: ver2.12 GLO L2C/A
                id == "2C"
            } else if digit == '2' && sysbits & SYS_CMP != 0 {
                // fidelity: BDS B1
                id == "2I" || id == "2Q" || id == "2X"
            } else {
                id.as_bytes()[0] as char == digit
            };
        if matched {
            return Some(slot);
        }
    }
    None
}

fn write_obs_ver2(
    path: &Path,
    epochs: &[Obs],
    opt: &Options,
    station: &StationInfo,
    types: &ObsTypeMap,
    input_logs: &[String],
) -> std::io::Result<usize> {
    let table = ver2_combined_types(types, opt);
    let mut file = std::fs::File::create(path)?;
    let ver = opt.rnxver as f64 / 100.0;
    let syslabel = "M: Mixed";
    writeln!(
        file,
        "{}{}",
        fit_width(
            &format!(
                "{:9.2}           {:<20}{:<20}",
                ver, "OBSERVATION DATA", syslabel
            ),
            60
        ),
        field20("RINEX VERSION / TYPE")
    )?;
    writeln!(file, "{}", program_line())?;
    write_file_comments(&mut file, opt.format.unwrap(), input_logs)?;
    for comment in &opt.header.comments {
        writeln!(file, "{}", comment_line(comment))?;
    }
    let marker = if opt.header.marker.is_empty() {
        station.marker_name.clone()
    } else {
        opt.header.marker.clone()
    };
    let rec = if opt.header.rec.iter().any(|x| !x.is_empty()) {
        opt.header.rec.clone()
    } else {
        station.rec.clone()
    };
    let ant = if opt.header.ant.iter().any(|x| !x.is_empty()) {
        opt.header.ant.clone()
    } else {
        station.ant.clone()
    };
    let approx_pos = if valid_norm3(opt.header.approx_pos) {
        opt.header.approx_pos
    } else {
        station.approx_pos
    };
    let ant_delta = if valid_norm3(opt.header.ant_delta) {
        opt.header.ant_delta
    } else {
        station.ant_delta
    };
    writeln!(file, "{}{}", fit_width(&marker, 60), field20("MARKER NAME"))?;
    writeln!(
        file,
        "{}{}{}",
        field20(&opt.header.marker_number),
        fit_width("", 40),
        field20("MARKER NUMBER")
    )?;
    // fidelity: outrnxobsh omits MARKER TYPE entirely for rnxver <= 2.99.
    writeln!(
        file,
        "{}{}{}",
        field20(&opt.header.observer_agency[0]),
        fit_width(&opt.header.observer_agency[1], 40),
        field20("OBSERVER / AGENCY")
    )?;
    writeln!(
        file,
        "{}{}{}{}",
        field20(&rec[0]),
        field20(&rec[1]),
        field20(&rec[2]),
        field20("REC # / TYPE / VERS")
    )?;
    writeln!(
        file,
        "{}{}{}{}",
        field20(&ant[0]),
        field20(&ant[1]),
        field20(""),
        field20("ANT # / TYPE")
    )?;
    writeln!(
        file,
        "{:14.4}{:14.4}{:14.4}{:18}{}",
        rinex_coord_value(approx_pos[0]),
        rinex_coord_value(approx_pos[1]),
        rinex_coord_value(approx_pos[2]),
        "",
        field20("APPROX POSITION XYZ")
    )?;
    writeln!(
        file,
        "{:14.4}{:14.4}{:14.4}{:18}{}",
        rinex_coord_value(ant_delta[0]),
        rinex_coord_value(ant_delta[1]),
        rinex_coord_value(ant_delta[2]),
        "",
        field20("ANTENNA: DELTA H/E/N")
    )?;
    writeln!(
        file,
        "{:6}{:6}{}{}",
        1,
        1,
        fit_width("", 48),
        field20("WAVELENGTH FACT L1/2")
    )?;
    // fidelity: outobstype_ver2 — count then 9 types per line, each %6s.
    let n = table.len();
    write!(file, "{:6}", n)?;
    for (i, ty) in table.iter().enumerate() {
        if i > 0 && i % 9 == 0 {
            write!(file, "      ")?;
        }
        write!(file, "{:>6}", ty)?;
        if i % 9 == 8 {
            writeln!(file, "{}", field20("# / TYPES OF OBSERV"))?;
        }
    }
    if n == 0 || n % 9 > 0 {
        let pad = (9 - n % 9) * 6;
        writeln!(
            file,
            "{:pad$}{}",
            "",
            field20("# / TYPES OF OBSERV"),
            pad = pad
        )?;
    }
    if opt.tint > 0.0 {
        writeln!(file, "{:10.3}{:50}{}", opt.tint, "", field20("INTERVAL"))?;
    }
    let time_first = epochs
        .first()
        .and_then(|obs| obs.data.first().map(|row| row.time))
        .unwrap_or_default();
    let time_last = epochs
        .last()
        .and_then(|obs| obs.data.first().map(|row| row.time))
        .unwrap_or_default();
    write_time_header(&mut file, "TIME OF FIRST OBS", time_first)?;
    write_time_header(&mut file, "TIME OF LAST OBS", time_last)?;
    // fidelity: phase shift / GLONASS fcn / bias headers are rnxver >= 3.01
    // only, and the ver.2 converted one-character code suffixes never resolve
    // to a signal-plan code, so the ver.2 phase shift applied to L values is
    // always zero upstream.
    writeln!(file, "{}{}", fit_width("", 60), field20("END OF HEADER"))?;
    let mut written = 0usize;
    for epoch in epochs {
        let ep = epoch.data[0].time.epoch();
        let sec = ep[5];
        let rows: Vec<_> = epoch.data[..epoch.n]
            .iter()
            .filter_map(|row| sat_id(row.sat).map(|id| (id, row)))
            .filter(|((sys, _, _), row)| {
                sys_bits(*sys) & opt.navsys != 0 && !opt.exsats.contains(&row.sat)
            })
            .collect();
        // fidelity: convobs increments the output counter for every epoch
        // event reaching the writer even when no satellite row survives the
        // version-dependent system mask, so an all-filtered epoch still keeps
        // the (header-only) file alive.
        written += 1;
        if rows.is_empty() {
            continue;
        }
        write!(
            file,
            " {:02} {:02.0} {:02.0} {:02.0} {:02.0} {:010.7}  0{:3}",
            (ep[0] as i32) % 100,
            ep[1],
            ep[2],
            ep[3],
            ep[4],
            sec,
            rows.len()
        )?;
        for (i, ((_, _, id), _)) in rows.iter().enumerate() {
            if i > 0 && i % 12 == 0 {
                write!(file, "\n{:32}", "")?;
            }
            write!(file, "{:<3}", id)?;
        }
        let mut out = String::new();
        for ((sys, _, _), row) in &rows {
            let sysindex = sys_order(*sys);
            let bits = sys_bits(*sys);
            for (j, ty) in table.iter().enumerate() {
                if j % 5 == 0 {
                    out.push('\n');
                }
                let Some(slot) =
                    obsindex_ver2(row, bits, ty, &opt.signal_mask[sysindex], opt.rnxver)
                else {
                    out.push_str("                ");
                    continue;
                };
                let value = match ty.as_bytes()[0] as char {
                    'C' | 'P' => row.p[slot],
                    'L' => row.l[slot],
                    'D' => row.d[slot],
                    _ => row.snr[slot] as f64 * SNR_UNIT,
                };
                if value == 0.0 || value <= -1e9 || value >= 1e9 {
                    out.push_str("              ");
                } else {
                    out.push_str(&format!("{value:14.3}"));
                }
                if ty.starts_with('L') {
                    let mut lli = row.lli[slot];
                    // fidelity: the initial station-id transition in convobs
                    // marks every valid carrier-phase measurement with LLI_SLIP.
                    if written == 1 && row.l[slot] != 0.0 {
                        lli |= LLI_SLIP;
                    }
                    if lli & 0x07 != 0 {
                        out.push_str(&format!("{} ", lli & 0x07));
                    } else {
                        out.push_str("  ");
                    }
                } else {
                    out.push_str("  ");
                }
            }
        }
        // fidelity: outrnxobsf writes blank 14+2 fields even when the slot is
        // missing only via obsindex miss; the final newline closes the epoch.
        writeln!(file, "{out}")?;
    }
    Ok(written)
}

fn write_obs(
    path: &Path,
    epochs: &[Obs],
    opt: &Options,
    station: &StationInfo,
    types: &ObsTypeMap,
    input_logs: &[String],
) -> std::io::Result<usize> {
    let mut file = std::fs::File::create(path)?;
    writeln!(
        file,
        "{}",
        padded80(
            "     3.04           OBSERVATION DATA    M: Mixed            RINEX VERSION / TYPE"
                .to_string()
        )
    )?;
    writeln!(file, "{}", program_line())?;
    write_file_comments(&mut file, opt.format.unwrap(), input_logs)?;
    for comment in &opt.header.comments {
        writeln!(file, "{}", comment_line(comment))?;
    }
    let marker = if opt.header.marker.is_empty() {
        station.marker_name.clone()
    } else {
        opt.header.marker.clone()
    };
    let rec = if opt.header.rec.iter().any(|x| !x.is_empty()) {
        opt.header.rec.clone()
    } else {
        station.rec.clone()
    };
    let ant = if opt.header.ant.iter().any(|x| !x.is_empty()) {
        opt.header.ant.clone()
    } else {
        station.ant.clone()
    };
    let approx_pos = if valid_norm3(opt.header.approx_pos) {
        opt.header.approx_pos
    } else {
        station.approx_pos
    };
    let ant_delta = if valid_norm3(opt.header.ant_delta) {
        opt.header.ant_delta
    } else {
        station.ant_delta
    };
    writeln!(file, "{}{}", fit_width(&marker, 60), field20("MARKER NAME"))?;
    writeln!(
        file,
        "{}{}{}",
        field20(&opt.header.marker_number),
        fit_width("", 40),
        field20("MARKER NUMBER")
    )?;
    writeln!(
        file,
        "{}{}{}",
        field20(&opt.header.marker_type),
        fit_width("", 40),
        field20("MARKER TYPE")
    )?;
    writeln!(
        file,
        "{}{}{}",
        field20(&opt.header.observer_agency[0]),
        fit_width(&opt.header.observer_agency[1], 40),
        field20("OBSERVER / AGENCY")
    )?;
    writeln!(
        file,
        "{}{}{}{}",
        field20(&rec[0]),
        field20(&rec[1]),
        field20(&rec[2]),
        field20("REC # / TYPE / VERS")
    )?;
    writeln!(
        file,
        "{}{}{}{}",
        field20(&ant[0]),
        field20(&ant[1]),
        field20(""),
        field20("ANT # / TYPE")
    )?;
    writeln!(
        file,
        "{:14.4}{:14.4}{:14.4}{:18}{}",
        rinex_coord_value(approx_pos[0]),
        rinex_coord_value(approx_pos[1]),
        rinex_coord_value(approx_pos[2]),
        "",
        field20("APPROX POSITION XYZ")
    )?;
    writeln!(
        file,
        "{:14.4}{:14.4}{:14.4}{:18}{}",
        rinex_coord_value(ant_delta[0]),
        rinex_coord_value(ant_delta[1]),
        rinex_coord_value(ant_delta[2]),
        "",
        field20("ANTENNA: DELTA H/E/N")
    )?;
    for (sys, list) in types.values() {
        let mut names = Vec::new();
        for ty in list {
            if ty.kind == 'D' && !opt.doppler {
                continue;
            }
            if ty.kind == 'S' && !opt.snr {
                continue;
            }
            names.push(format!("{}{}", ty.kind, code2obs(ty.code)));
        }
        for (chunk_ix, chunk) in names.chunks(13).enumerate() {
            let mut line = if chunk_ix == 0 {
                format!("{}{:>5} ", sys_letter(*sys), names.len())
            } else {
                "       ".to_string()
            };
            for name in chunk {
                line.push_str(&format!("{name:<4}"));
            }
            line = padded80(line);
            line.replace_range(60..80, &format!("{:<20}", "SYS / # / OBS TYPES"));
            writeln!(file, "{line}")?;
        }
    }
    if opt.tint > 0.0 {
        writeln!(file, "{:10.3}{:50}{}", opt.tint, "", field20("INTERVAL"))?;
    }
    let time_first = epochs
        .first()
        .and_then(|obs| obs.data.first().map(|row| row.time))
        .unwrap_or_default();
    let time_last = epochs
        .last()
        .and_then(|obs| obs.data.first().map(|row| row.time))
        .unwrap_or_default();
    write_time_header(&mut file, "TIME OF FIRST OBS", time_first)?;
    write_time_header(&mut file, "TIME OF LAST OBS", time_last)?;
    write_phase_shift_header(&mut file, types)?;
    write_glo_channel_header(&mut file, station)?;
    writeln!(file, "{}{}", fit_width("", 60), field20("END OF HEADER"))?;
    let mut written = 0usize;
    for epoch in epochs {
        let ep = epoch.data[0].time.epoch();
        let sec = ep[5];
        let rows: Vec<_> = epoch.data[..epoch.n]
            .iter()
            .filter_map(|row| sat_id(row.sat).map(|id| (id, row)))
            .filter(|((sys, _, _), row)| {
                sys_bits(*sys) & opt.navsys != 0
                    && !opt.exsats.contains(&row.sat)
                    && types
                        .get(&sys_order(*sys))
                        .is_some_and(|(_, list)| !list.is_empty())
            })
            .collect();
        if rows.is_empty() {
            continue;
        }
        writeln!(
            file,
            "> {:4.0} {:02.0} {:02.0} {:02.0} {:02.0} {:010.7}  0{:3}                     ",
            ep[0],
            ep[1],
            ep[2],
            ep[3],
            ep[4],
            sec,
            rows.len()
        )?;
        for ((sys, _prn, id), row) in rows {
            let mut line = id;
            let Some((_, list)) = types.get(&sys_order(sys)) else {
                continue;
            };
            for ty in list {
                if ty.kind == 'D' && !opt.doppler {
                    continue;
                }
                if ty.kind == 'S' && !opt.snr {
                    continue;
                }
                let slot = measurement_slot(row, ty.code);
                let value = slot
                    .map(|slot| match ty.kind {
                        'C' => row.p[slot],
                        'L' => row.l[slot],
                        'D' => row.d[slot],
                        _ => row.snr[slot] as f64 * SNR_UNIT,
                    })
                    .unwrap_or(0.0);
                if value == 0.0 || value <= -1e9 || value >= 1e9 {
                    line.push_str("              ");
                } else {
                    line.push_str(&format!("{value:14.3}"));
                }
                if ty.kind == 'L' {
                    let mut lli = slot.map(|slot| row.lli[slot]);
                    // fidelity: the initial station-id transition in convobs
                    // marks every valid carrier-phase measurement with LLI_SLIP.
                    if written == 0 && value != 0.0 && slot.is_some() {
                        lli = lli.map(|bits| bits | LLI_SLIP);
                    }
                    if lli.is_some_and(|bits| bits & 0x07 != 0) {
                        line.push_str(&format!("{} ", lli.unwrap() & 0x07));
                    } else {
                        line.push_str("  ");
                    }
                } else {
                    line.push_str("  ");
                }
            }
            writeln!(file, "{line}")?;
        }
        written += 1;
    }
    Ok(written)
}

fn navf(value: f64) -> String {
    // fidelity: outnavf — RINEX navigation fields use leading sign-space,
    // no leading zero before the decimal point and a D exponent.
    let e = if value.abs() < 1e-99 {
        0.0
    } else {
        (value.abs().log10() + 1.0).floor()
    };
    let scaled = value.abs() / 10f64.powf(e - 12.0);
    format!(
        " {}.{:012.0}D{}{:02}",
        if value < 0.0 { '-' } else { ' ' },
        scaled,
        if e < 0.0 { '-' } else { '+' },
        e.abs() as i32
    )
}

fn uravalue(sva: i32) -> f64 {
    const URA_NOMINAL: [f64; 16] = [
        2.0, 2.8, 4.0, 5.7, 8.0, 11.3, 16.0, 32.0, 64.0, 128.0, 256.0, 512.0, 1024.0, 2048.0,
        4096.0, 8192.0,
    ];
    if (0..15).contains(&sva) {
        URA_NOMINAL[sva as usize]
    } else {
        8192.0
    }
}

fn sisa_value(sisa: i32) -> f64 {
    if sisa <= 49 {
        sisa as f64 * 0.01
    } else if sisa <= 74 {
        0.5 + (sisa - 50) as f64 * 0.02
    } else if sisa <= 99 {
        1.0 + (sisa - 75) as f64 * 0.04
    } else if sisa <= 125 {
        2.0 + (sisa - 100) as f64 * 0.16
    } else {
        -1.0
    }
}

fn write_eph_record(
    file: &mut impl Write,
    eph: &Eph,
    sys: NavSys,
    id: &str,
) -> std::io::Result<()> {
    let toc = if sys == NavSys::Cmp {
        eph.toc.gpst2bdt()
    } else {
        eph.toc
    };
    let ep = toc.epoch();
    write!(
        file,
        "{:<3} {:04.0} {:02.0} {:02.0} {:02.0} {:02.0} {:02.0}{}{}{}",
        id,
        ep[0],
        ep[1],
        ep[2],
        ep[3],
        ep[4],
        ep[5],
        navf(eph.f0),
        navf(eph.f1),
        navf(eph.f2)
    )?;
    let accuracy = if sys == NavSys::Gal {
        sisa_value(eph.sva)
    } else {
        uravalue(eph.sva)
    };
    let group_delay2 = if sys == NavSys::Gal || sys == NavSys::Cmp {
        eph.tgd[1]
    } else if sys == NavSys::Gps || sys == NavSys::Qzs {
        eph.iodc as f64
    } else {
        0.0
    };
    let (week, ttr0) = if sys == NavSys::Cmp {
        eph.ttr.gpst2bdt().time2bdt()
    } else {
        eph.ttr.time2gpst()
    };
    let ttr = ttr0 + (week - eph.week) as f64 * 604800.0;
    let fit = if sys == NavSys::Gps {
        eph.fit
    } else if sys == NavSys::Qzs {
        if eph.fit > 2.0 {
            1.0
        } else {
            0.0
        }
    } else if sys == NavSys::Cmp {
        eph.iodc as f64
    } else {
        0.0
    };
    let rows: [[f64; 4]; 6] = [
        [eph.iode as f64, eph.crs, eph.deln, eph.m0],
        [eph.cuc, eph.e, eph.cus, eph.a.sqrt()],
        [eph.toes, eph.cic, eph.omg0, eph.cis],
        [eph.i0, eph.crc, eph.omg, eph.omgd],
        [
            eph.idot,
            eph.code as f64,
            eph.week as f64,
            if sys == NavSys::Gps || sys == NavSys::Qzs {
                eph.flag as f64
            } else {
                0.0
            },
        ],
        [accuracy, eph.svh as f64, eph.tgd[0], group_delay2],
    ];
    for row in rows {
        write!(file, "\n    ")?;
        for value in row {
            write!(file, "{}", navf(value))?;
        }
    }
    write!(file, "\n    {}{}", navf(ttr), navf(fit))?;
    writeln!(file)?;
    Ok(())
}

fn write_geph_record(file: &mut impl Write, geph: &Geph, id: &str) -> std::io::Result<()> {
    let toe = geph.toe.gpst2utc();
    let ep = toe.epoch();
    let (_, tof) = geph.tof.gpst2utc().time2gpst();
    write!(
        file,
        "{:<3} {:04.0} {:02.0} {:02.0} {:02.0} {:02.0} {:02.0}{}{}{}",
        id,
        ep[0],
        ep[1],
        ep[2],
        ep[3],
        ep[4],
        ep[5],
        navf(-geph.taun),
        navf(geph.gamn),
        navf(tof)
    )?;
    let rows = [
        [
            geph.pos[0] / 1e3,
            geph.vel[0] / 1e3,
            geph.acc[0] / 1e3,
            (geph.svh & 1) as f64,
        ],
        [
            geph.pos[1] / 1e3,
            geph.vel[1] / 1e3,
            geph.acc[1] / 1e3,
            geph.frq as f64,
        ],
        [
            geph.pos[2] / 1e3,
            geph.vel[2] / 1e3,
            geph.acc[2] / 1e3,
            geph.age as f64,
        ],
    ];
    for row in rows {
        write!(file, "\n    ")?;
        for value in row {
            write!(file, "{}", navf(value))?;
        }
    }
    writeln!(file)?;
    Ok(())
}

fn write_seph_record(file: &mut impl Write, seph: &Seph, id: &str) -> std::io::Result<()> {
    let ep = seph.t0.epoch();
    let (_, tof) = seph.tof.time2gpst();
    write!(
        file,
        "{:<3} {:04.0} {:2.0} {:2.0} {:2.0} {:2.0} {:2.0}{}{}{}",
        id,
        ep[0],
        ep[1],
        ep[2],
        ep[3],
        ep[4],
        ep[5],
        navf(seph.af0),
        navf(seph.af1),
        navf(tof)
    )?;
    let rows = [
        [
            seph.pos[0] / 1e3,
            seph.vel[0] / 1e3,
            seph.acc[0] / 1e3,
            seph.svh as f64,
        ],
        [
            seph.pos[1] / 1e3,
            seph.vel[1] / 1e3,
            seph.acc[1] / 1e3,
            uravalue(seph.sva),
        ],
        [seph.pos[2] / 1e3, seph.vel[2] / 1e3, seph.acc[2] / 1e3, 0.0],
    ];
    for row in rows {
        write!(
            file,
            "
    "
        )?;
        for value in row {
            write!(file, "{}", navf(value))?;
        }
    }
    writeln!(file)?;
    Ok(())
}

// fidelity: outnavf_n — RINEX nav numeric field with D exponent
fn outnavf_n(value: f64, n: usize) -> String {
    let e = if value.abs() < 1e-99 {
        0.0
    } else {
        (value.abs().log10() + 1.0).floor()
    };
    let scaled = value.abs() / 10f64.powf(e - n as f64);
    format!(
        " {}.{:0width$.0}D{:+03.0}",
        if value < 0.0 { "-" } else { " " },
        scaled,
        e,
        width = n
    )
}

fn norm_nonzero(values: &[f64]) -> bool {
    values.iter().any(|v| *v != 0.0)
}

// fidelity: out_iono_sys — one or two rows per system, label IONOSPHERIC CORR
fn out_iono_sys(file: &mut std::fs::File, sys: &str, ion: &[f64], n: usize) -> std::io::Result<()> {
    if !norm_nonzero(&ion[..n]) {
        return Ok(());
    }
    let rows = n.div_ceil(4);
    for i in 0..rows {
        let prefix = if sys.is_empty() {
            format!("{} ", (b'A' + i as u8) as char)
        } else {
            format!("{}{}", sys, (b'A' + i as u8) as char)
        };
        write!(file, "{:<4} ", prefix)?;
        let mut j = 0usize;
        while j < 4 && i * 4 + j < n {
            write!(file, " ")?;
            write!(file, "{}", outnavf_n(ion[i * 4 + j], 4))?;
            j += 1;
        }
        let pad = if sys.is_empty() { 10 } else { 7 + 12 * (4 - j) };
        let label = if sys.is_empty() {
            ["ION ALPHA", "ION BETA"][i.min(1)]
        } else {
            "IONOSPHERIC CORR"
        };
        writeln!(file, "{:>width$}{:<20}", "", label, width = pad)?;
    }
    Ok(())
}

// fidelity: out_iono for rnxver 3.04 combined nav (all systems pass version gates)
fn out_iono(
    file: &mut std::fs::File,
    navsys: u32,
    opt: &Options,
    navh: &mrtk_nav::Nav,
) -> std::io::Result<()> {
    if !opt.outiono {
        return Ok(());
    }
    if navsys & mrtk_io::sigplan::SYS_GPS != 0 {
        out_iono_sys(file, "GPS", &navh.ion_gps, 8)?;
    }
    if navsys & mrtk_io::sigplan::SYS_GAL != 0 {
        out_iono_sys(file, "GAL", &navh.ion_gal, 3)?;
    }
    if navsys & mrtk_io::sigplan::SYS_QZS != 0 {
        out_iono_sys(file, "QZS", &navh.ion_qzs, 8)?;
    }
    if navsys & mrtk_io::sigplan::SYS_CMP != 0 {
        out_iono_sys(file, "BDS", &navh.ion_cmp, 8)?;
    }
    if navsys & mrtk_io::sigplan::SYS_IRN != 0 {
        out_iono_sys(file, "IRN", &navh.ion_irn, 8)?;
    }
    Ok(())
}

// fidelity: out_time_sys — TIME SYSTEM CORR row (rnxver 3.x form)
fn out_time_sys(file: &mut std::fs::File, sys: &str, utc: &[f64]) -> std::io::Result<()> {
    if !norm_nonzero(&utc[..3]) {
        return Ok(());
    }
    write!(file, "{:<4} ", sys)?;
    write!(file, "{}", outnavf_n(utc[0], 10))?;
    write!(file, "{}", outnavf_n(utc[1], 9))?;
    writeln!(
        file,
        "{:7.0}{:5.0}{:>10}{:<20}",
        utc[2], utc[3], "", "TIME SYSTEM CORR"
    )?;
    Ok(())
}

// fidelity: out_time for rnxver 3.04 — GLUT tau_C negated on output
fn out_time(
    file: &mut std::fs::File,
    navsys: u32,
    opt: &Options,
    navh: &mrtk_nav::Nav,
) -> std::io::Result<()> {
    if !opt.outtime {
        return Ok(());
    }
    if navsys & mrtk_io::sigplan::SYS_GPS != 0 {
        out_time_sys(file, "GPUT", &navh.utc_gps)?;
    }
    if navsys & mrtk_io::sigplan::SYS_GLO != 0 {
        let mut utc = [0.0f64; 8];
        utc[0] = -navh.utc_glo[0];
        out_time_sys(file, "GLUT", &utc)?;
    }
    if navsys & mrtk_io::sigplan::SYS_SBS != 0 {
        out_time_sys(file, "SBUT", &navh.utc_sbs)?;
    }
    if navsys & mrtk_io::sigplan::SYS_GAL != 0 {
        out_time_sys(file, "GAUT", &navh.utc_gal)?;
    }
    if navsys & mrtk_io::sigplan::SYS_QZS != 0 {
        out_time_sys(file, "QZUT", &navh.utc_qzs)?;
    }
    if navsys & mrtk_io::sigplan::SYS_CMP != 0 {
        out_time_sys(file, "BDUT", &navh.utc_cmp)?;
    }
    if navsys & mrtk_io::sigplan::SYS_IRN != 0 {
        out_time_sys(file, "IRUT", &navh.utc_irn)?;
    }
    Ok(())
}

// fidelity: out_leaps — combined nav always uses utc_gps + 4, rnxver > 3.00 forms
fn out_leaps(file: &mut std::fs::File, opt: &Options, navh: &mrtk_nav::Nav) -> std::io::Result<()> {
    if !opt.outleaps {
        return Ok(());
    }
    let leaps = &navh.utc_gps[4..8];
    if leaps[0] == 0.0 {
        return Ok(());
    }
    if !norm_nonzero(&leaps[1..4]) {
        writeln!(
            file,
            "{:6.0}{:>18}{:>3}{:>33}{:<20}",
            leaps[0], "", "", "", "LEAP SECONDS"
        )?;
    } else {
        writeln!(
            file,
            "{:6.0}{:6.0}{:6.0}{:6.0}{:>3}{:>33}{:<20}",
            leaps[0], leaps[3], leaps[1], leaps[2], "", "", "LEAP SECONDS"
        )?;
    }
    Ok(())
}

// fidelity: convsbs + sbsoutmsg — SBAS message log with ts/te screening,
// positive-ttol handover duplicate suppression and satellite exclusion.
fn write_sbs(path: &Path, events: &[SbsEvent], opt: &Options) -> std::io::Result<usize> {
    let mut file = std::fs::File::create(path)?;
    let mut written = 0usize;
    let mut tend: Option<Gtime> = None;
    for event in events {
        let time = Gtime::gpst(event.week, event.tow as f64);
        if opt.ts.is_some_and(|ts| time.timediff(&ts) < 0.0) {
            continue;
        }
        if opt.te.is_some_and(|te| time.timediff(&te) >= 0.0) {
            continue;
        }
        if tend.is_some_and(|end| time.timediff(&end) < opt.ttol) {
            continue;
        }
        tend = Some(time);
        let mut prn = event.prn;
        let sys = if (120..=158).contains(&prn) {
            mrtk_io::NavSys::Sbs
        } else if (183..=191).contains(&prn) {
            prn += 10;
            mrtk_io::NavSys::Qzs
        } else {
            continue;
        };
        let sat = satno(sys, prn);
        if sat <= 0 || opt.exsats.contains(&sat) {
            continue;
        }
        let msgtype = mrtk_nav::sbas::sbsmsgtype(&mrtk_nav::sbas::SbsMsg {
            week: event.week,
            tow: event.tow,
            prn: event.prn,
            band: 0,
            msg: event.msg,
        });
        write!(
            file,
            "{:4} {:6} {:3} {:2} : ",
            event.week, event.tow, event.prn, msgtype
        )?;
        for byte in event.msg {
            write!(file, "{:02X}", byte)?;
        }
        writeln!(file)?;
        written += 1;
    }
    drop(file);
    if written == 0 {
        let _ = std::fs::remove_file(path);
    }
    Ok(written)
}

/// fidelity: outrnxnavb for rnxver <= 2.99 — GPS-only two-digit-year record
/// header with a three-space continuation separator. Other systems return
/// without output upstream, so callers never invoke this for them.
fn write_eph_record_ver2(file: &mut impl Write, eph: &Eph, prn: i32) -> std::io::Result<()> {
    let ep = eph.toc.epoch();
    write!(
        file,
        "{:2} {:02} {:02.0} {:02.0} {:02.0} {:02.0} {:04.1}{}{}{}",
        prn,
        (ep[0] as i32) % 100,
        ep[1],
        ep[2],
        ep[3],
        ep[4],
        ep[5],
        navf(eph.f0),
        navf(eph.f1),
        navf(eph.f2)
    )?;
    let (week, ttr0) = eph.ttr.time2gpst();
    let ttr = ttr0 + (week - eph.week) as f64 * 604800.0;
    let rows: [[f64; 4]; 6] = [
        [eph.iode as f64, eph.crs, eph.deln, eph.m0],
        [eph.cuc, eph.e, eph.cus, eph.a.sqrt()],
        [eph.toes, eph.cic, eph.omg0, eph.cis],
        [eph.i0, eph.crc, eph.omg, eph.omgd],
        [eph.idot, eph.code as f64, eph.week as f64, eph.flag as f64],
        [
            uravalue(eph.sva),
            eph.svh as f64,
            eph.tgd[0],
            eph.iodc as f64,
        ],
    ];
    for row in rows {
        write!(file, "\n   ")?;
        for value in row {
            write!(file, "{}", navf(value))?;
        }
    }
    write!(file, "\n   {}{}", navf(ttr), navf(eph.fit))?;
    writeln!(file)?;
    Ok(())
}

/// fidelity: outrnxgnavb for rnxver <= 2.99 — GLONASS record with toe/tof in
/// UTC, tof truncated to time-of-day.
fn write_geph_record_ver2(file: &mut impl Write, geph: &Geph, prn: i32) -> std::io::Result<()> {
    let (_, tof0) = geph.tof.gpst2utc().time2gpst();
    let tof = tof0 % 86400.0;
    let ep = geph.toe.gpst2utc().epoch();
    write!(
        file,
        "{:2} {:02} {:02.0} {:02.0} {:02.0} {:02.0} {:04.1}{}{}{}",
        prn,
        (ep[0] as i32) % 100,
        ep[1],
        ep[2],
        ep[3],
        ep[4],
        ep[5],
        navf(-geph.taun),
        navf(geph.gamn),
        navf(tof)
    )?;
    let rows = [
        [
            geph.pos[0] / 1e3,
            geph.vel[0] / 1e3,
            geph.acc[0] / 1e3,
            (geph.svh & 1) as f64,
        ],
        [
            geph.pos[1] / 1e3,
            geph.vel[1] / 1e3,
            geph.acc[1] / 1e3,
            geph.frq as f64,
        ],
        [
            geph.pos[2] / 1e3,
            geph.vel[2] / 1e3,
            geph.acc[2] / 1e3,
            geph.age as f64,
        ],
    ];
    for row in rows {
        write!(file, "\n   ")?;
        for value in row {
            write!(file, "{}", navf(value))?;
        }
    }
    writeln!(file)?;
    Ok(())
}

/// fidelity: outrnxhnavb for rnxver <= 2.99 — SBAS GEO record with prn-100
/// upstream, which matches this project's internal SBAS numbering directly
/// (internal prn already carries the actual-PRN-minus-100 convention), and
/// space-padded single-digit date fields.
fn write_seph_record_ver2(file: &mut impl Write, seph: &Seph, prn: i32) -> std::io::Result<()> {
    let ep = seph.t0.epoch();
    let (_, tof) = seph.tof.time2gpst();
    write!(
        file,
        "{:2} {:02} {:2.0} {:2.0} {:2.0} {:2.0} {:4.1}{}{}{}",
        prn,
        (ep[0] as i32) % 100,
        ep[1],
        ep[2],
        ep[3],
        ep[4],
        ep[5],
        navf(seph.af0),
        navf(seph.af1),
        navf(tof)
    )?;
    let rows = [
        [
            seph.pos[0] / 1e3,
            seph.vel[0] / 1e3,
            seph.acc[0] / 1e3,
            seph.svh as f64,
        ],
        [
            seph.pos[1] / 1e3,
            seph.vel[1] / 1e3,
            seph.acc[1] / 1e3,
            uravalue(seph.sva),
        ],
        [seph.pos[2] / 1e3, seph.vel[2] / 1e3, seph.acc[2] / 1e3, 0.0],
    ];
    for row in rows {
        write!(file, "\n   ")?;
        for value in row {
            write!(file, "{}", navf(value))?;
        }
    }
    writeln!(file)?;
    Ok(())
}

fn write_nav_comments(
    file: &mut impl Write,
    opt: &Options,
    input_logs: &[String],
) -> std::io::Result<()> {
    writeln!(file, "{}", program_line())?;
    write_file_comments(file, opt.format.unwrap(), input_logs)?;
    for comment in &opt.header.comments {
        writeln!(file, "{}", comment_line(comment))?;
    }
    Ok(())
}

/// fidelity: convnav dispatch + outrnx*navb/h for rnxver <= 2.99 — writes the
/// separate navigation files. GPS ephemeris land in the nav file, GLONASS in
/// gnav, SBAS in hnav; QZSS/Galileo/BeiDou/IRNSS records are counted by the
/// upstream dispatch but suppressed inside the ver.2 writers, so their files
/// carry headers only.
fn write_navs_ver2(
    paths: &[Option<PathBuf>],
    records: &[NavRecord],
    opt: &Options,
    input_logs: &[String],
) -> Vec<(PathBuf, usize)> {
    // returns per-file (path, count) for empty-output deletion; index 0 is the
    // GPS nav file, 1..=6 the separate gnav/hnav/qnav/lnav/cnav/inav files.
    let mut out = Vec::new();
    let ver = opt.rnxver as f64 / 100.0;
    // GPS nav (ofp[1])
    if let Some(path) = &paths[0] {
        if let Ok(mut file) = std::fs::File::create(path) {
            let _ = writeln!(
                file,
                "{}{}",
                fit_width(
                    &format!("{:9.2}           {:<20}{:<20}", ver, "N: GPS NAV DATA", ""),
                    60
                ),
                field20("RINEX VERSION / TYPE")
            );
            let _ = write_nav_comments(&mut file, opt, input_logs);
            // fidelity: out_iono/out_time/out_leaps emit nothing for zero
            // navigation-header arrays, the only forms these oracle lanes use;
            // the ver.2 ION ALPHA/BETA/DELTA-UTC forms are not implemented.
            let _ = writeln!(file, "{}{}", fit_width("", 60), field20("END OF HEADER"));
            let mut count = 0usize;
            for record in records {
                if let NavRecord::Eph(eph) = record {
                    if eph.sat <= 0 || eph.iode < 0 || eph.a <= 0.0 || opt.exsats.contains(&eph.sat)
                    {
                        continue;
                    }
                    let Some((sys, prn, _)) = sat_id(eph.sat) else {
                        continue;
                    };
                    if sys != NavSys::Gps || sys_bits(sys) & opt.navsys == 0 {
                        continue;
                    }
                    let _ = write_eph_record_ver2(&mut file, eph, prn);
                    count += 1;
                }
            }
            out.push((path.clone(), count));
        }
    }
    // gnav (ofp[2])
    if let Some(path) = &paths[1] {
        if let Ok(mut file) = std::fs::File::create(path) {
            let _ = writeln!(
                file,
                "{}{}",
                fit_width(
                    &format!("{:9.2}           {:<20}{:<20}", ver, "GLONASS NAV DATA", ""),
                    60
                ),
                field20("RINEX VERSION / TYPE")
            );
            let _ = write_nav_comments(&mut file, opt, input_logs);
            let _ = writeln!(file, "{}{}", fit_width("", 60), field20("END OF HEADER"));
            let mut count = 0usize;
            for record in records {
                if let NavRecord::Geph(geph) = record {
                    if geph.sat <= 0 || geph.iode < 0 || opt.exsats.contains(&geph.sat) {
                        continue;
                    }
                    let Some((sys, prn, _)) = sat_id(geph.sat) else {
                        continue;
                    };
                    if sys != NavSys::Glo || sys_bits(sys) & opt.navsys == 0 {
                        continue;
                    }
                    let _ = write_geph_record_ver2(&mut file, geph, prn);
                    count += 1;
                }
            }
            out.push((path.clone(), count));
        }
    }
    // hnav (ofp[3])
    if let Some(path) = &paths[2] {
        if let Ok(mut file) = std::fs::File::create(path) {
            let _ = writeln!(
                file,
                "{}{}",
                fit_width(
                    &format!(
                        "{:9.2}           {:<20}{:<20}",
                        ver, "H: GEO NAV MSG DATA", ""
                    ),
                    60
                ),
                field20("RINEX VERSION / TYPE")
            );
            let _ = write_nav_comments(&mut file, opt, input_logs);
            let _ = writeln!(file, "{}{}", fit_width("", 60), field20("END OF HEADER"));
            let mut count = 0usize;
            for record in records {
                if let NavRecord::Seph(seph) = record {
                    if seph.sat <= 0 || opt.exsats.contains(&seph.sat) {
                        continue;
                    }
                    let Some((sys, prn, _)) = sat_id(seph.sat) else {
                        continue;
                    };
                    if sys != NavSys::Sbs || sys_bits(sys) & opt.navsys == 0 {
                        continue;
                    }
                    let _ = write_seph_record_ver2(&mut file, seph, prn);
                    count += 1;
                }
            }
            out.push((path.clone(), count));
        }
    }
    // qnav/lnav/cnav/inav (ofp[4..7]): headers carry the ver.3-type label even
    // in ver.2 output upstream, and ver.2 records are suppressed inside the
    // writers while the dispatch counter still increments.
    let sep_labels = ["J: QZSS", "E: Galileo", "C: BeiDou", "I: IRNSS"];
    let sep_systems = [NavSys::Qzs, NavSys::Gal, NavSys::Cmp, NavSys::Irn];
    for (index, path) in paths[3..].iter().enumerate() {
        let Some(path) = path else { continue };
        if let Ok(mut file) = std::fs::File::create(path) {
            let _ = writeln!(
                file,
                "{}{}",
                fit_width(
                    &format!(
                        "{:9.2}           {:<20}{:<20}",
                        ver, "N: GNSS NAV DATA", sep_labels[index]
                    ),
                    60
                ),
                field20("RINEX VERSION / TYPE")
            );
            let _ = write_nav_comments(&mut file, opt, input_logs);
            let _ = writeln!(file, "{}{}", fit_width("", 60), field20("END OF HEADER"));
            let mut count = 0usize;
            for record in records {
                if let NavRecord::Eph(eph) = record {
                    if eph.sat <= 0 || eph.iode < 0 || eph.a <= 0.0 || opt.exsats.contains(&eph.sat)
                    {
                        continue;
                    }
                    let Some((sys, _, _)) = sat_id(eph.sat) else {
                        continue;
                    };
                    if sys == sep_systems[index] && sys_bits(sys) & opt.navsys != 0 {
                        count += 1;
                    }
                }
            }
            out.push((path.clone(), count));
        }
    }
    out
}

fn write_nav(
    path: &Path,
    records_in: &[NavRecord],
    opt: &Options,
    input_logs: &[String],
    navh: &mrtk_nav::Nav,
) -> std::io::Result<usize> {
    let mut file = std::fs::File::create(path)?;
    writeln!(
        file,
        "{}",
        padded80(
            "     3.04           N: GNSS NAV DATA    M: Mixed            RINEX VERSION / TYPE"
                .to_string()
        )
    )?;
    writeln!(file, "{}", program_line())?;
    write_file_comments(&mut file, opt.format.unwrap(), input_logs)?;
    for comment in &opt.header.comments {
        writeln!(file, "{}", comment_line(comment))?;
    }
    out_iono(&mut file, opt.navsys, opt, navh)?;
    out_time(&mut file, opt.navsys, opt, navh)?;
    out_leaps(&mut file, opt, navh)?;
    writeln!(file, "{}{}", fit_width("", 60), field20("END OF HEADER"))?;
    let mut written = 0usize;
    for record in records_in {
        match record {
            NavRecord::Eph(eph) => {
                if eph.sat <= 0 || eph.iode < 0 || eph.a <= 0.0 || opt.exsats.contains(&eph.sat) {
                    continue;
                }
                let Some((sys, _prn, id)) = sat_id(eph.sat) else {
                    continue;
                };
                if sys_bits(sys) & opt.navsys == 0 {
                    continue;
                }
                write_eph_record(&mut file, eph, sys, &id)?;
            }
            NavRecord::Geph(geph) => {
                if geph.sat <= 0 || geph.iode < 0 || opt.exsats.contains(&geph.sat) {
                    continue;
                }
                let Some((sys, _prn, id)) = sat_id(geph.sat) else {
                    continue;
                };
                if sys_bits(sys) & opt.navsys == 0 {
                    continue;
                }
                write_geph_record(&mut file, geph, &id)?;
            }
            NavRecord::Seph(seph) => {
                if seph.sat <= 0 || opt.exsats.contains(&seph.sat) {
                    continue;
                }
                let Some((sys, _prn, id)) = sat_id(seph.sat) else {
                    continue;
                };
                if sys_bits(sys) & opt.navsys == 0 {
                    continue;
                }
                write_seph_record(&mut file, seph, &id)?;
            }
        }
        written += 1;
    }
    Ok(written)
}

// fidelity: convbin get_filetime — when -tr is not given, the RTCM absolute
// reference time comes from a `<file>.tag` TIMETAG binary file (7-byte magic,
// then host-endian time_t seconds and a double fractional part) or, failing
// that, the input log's last-modified time converted UTC->GPST.
fn get_filetime(file: &str) -> Option<Gtime> {
    let tag_path = format!("{file}.tag");
    if let Ok(data) = std::fs::read(&tag_path) {
        if data.len() >= 64 + 4 && &data[..7] == b"TIMETAG" {
            let secs = u32::from_le_bytes([data[64], data[65], data[66], data[67]]) as i64;
            let frac = if data.len() >= 64 + 12 {
                f64::from_le_bytes([
                    data[68], data[69], data[70], data[71], data[72], data[73], data[74], data[75],
                ])
            } else {
                0.0
            };
            return Some(Gtime { sec: secs, frac });
        }
    }
    let meta = std::fs::metadata(file).ok()?;
    let mtime = meta.modified().ok()?;
    let unix = mtime
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs_f64();
    // convert unix epoch (UTC) to broken-down UTC then epoch2time+utc2gpst,
    // matching gmtime+epoch2time upstream.
    let days = (unix / 86400.0).floor() as i64;
    let secs_of_day = unix - days as f64 * 86400.0;
    let (year, month, day) = civil_from_days(days);
    let hour = (secs_of_day / 3600.0).floor();
    let minute = ((secs_of_day - hour * 3600.0) / 60.0).floor();
    let second = secs_of_day - hour * 3600.0 - minute * 60.0;
    let utc =
        mrtk_core::time::epoch2time(&[year as f64, month as f64, day as f64, hour, minute, second]);
    Some(utc.utc2gpst())
}

// howard hinnant's civil-from-days algorithm for the gmtime fallback.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn run(args: &[String]) -> i32 {
    // fidelity: -h is the HNAV output flag upstream, not a help flag.
    if args.iter().any(|a| a == "--help") {
        eprintln!("usage: mrtk convert [-r format] [options] input");
        return 0;
    }
    let mut opt = match parse_args(args) {
        Ok(opt) => opt,
        Err(err) => {
            eprintln!("Error: {err}");
            return 1;
        }
    };
    // fidelity: convrnx disables navigation systems according to the RINEX
    // version — 2.10 keeps only GPS/GLO/SBS, 2.11 adds Galileo, 2.12 adds
    // BeiDou, 3.00 drops BeiDou again, 3.01 re-adds it, 3.02 adds QZSS — and
    // caps the frequency type to L1+L2 for ver <= 2.10.
    let sys_grs = SYS_GPS | SYS_GLO | SYS_SBS;
    opt.navsys &= if opt.rnxver <= 210 {
        sys_grs
    } else if opt.rnxver <= 211 {
        sys_grs | SYS_GAL
    } else if opt.rnxver <= 212 {
        sys_grs | SYS_GAL | SYS_CMP
    } else if opt.rnxver <= 300 {
        sys_grs | SYS_GAL
    } else if opt.rnxver <= 301 {
        sys_grs | SYS_GAL | SYS_CMP
    } else if opt.rnxver <= 302 {
        sys_grs | SYS_GAL | SYS_CMP | SYS_QZS
    } else {
        opt.navsys
    };
    if opt.rnxver <= 210 {
        opt.freq_count = opt.freq_count.min(2);
    }
    let staname = if opt.staid.is_empty() {
        "0000"
    } else {
        opt.staid.as_str()
    };
    // fidelity: convrnx_s reppath-expands the input file pattern itself with
    // opt->ts before wildcard expansion; time keywords without -ts are fatal.
    let input_pattern = match reppath(&opt.input, opt.ts, staname) {
        Some(path) => path,
        None => {
            eprintln!("Error: no time for input file: {}", opt.input);
            return 1;
        }
    };
    let input_files = expand_input_files(&input_pattern);
    if input_files.is_empty() {
        eprintln!("Error: cannot open '{}'", opt.input);
        return 1;
    }
    let mut datas = Vec::new();
    for input_file in &input_files {
        match std::fs::read(input_file) {
            Ok(data) => datas.push(data),
            Err(_) => {
                eprintln!("Error: cannot open '{input_file}'");
                return 1;
            }
        }
    }
    // fidelity: convbin falls back to the time-tag file or the input file's
    // mtime for the RTCM absolute reference time when -tr is not given.
    if opt.trtcm.is_none() {
        opt.trtcm = get_filetime(&input_files[0]);
    }
    let scan = match opt.format.unwrap() {
        Format::Rtcm2 => scan_rtcm2(&datas, opt.trtcm, &opt),
        Format::Rtcm3 => scan_rtcm3(&datas, opt.trtcm, &opt),
        Format::Rinex => scan_rinex(&datas, &opt),
        format => scan_raw(&datas, format, &opt),
    };
    let input_logs: Vec<String> = input_files
        .iter()
        .zip(&scan.file_mask)
        .filter(|(_, mask)| **mask)
        .map(|(file, _)| file.clone())
        .collect();
    let nav_records = scan.nav.clone();
    let epochs = filtered_epochs(scan.epochs, &opt, &scan.halfc);
    let output_types = filter_type_map_signal_masks(scan.types.clone(), &opt);
    // fidelity: convrnx_s expands output keywords with opt->ts when given,
    // otherwise with the scan start time (first input event time).
    let rep_time = opt.ts.or(scan.tstart);
    let expand_output = |path: &Path| -> Option<PathBuf> {
        reppath(&path.to_string_lossy(), rep_time, staname).map(PathBuf::from)
    };
    // fidelity: openfile appends '_' when an output would overwrite the input
    // and creates missing parent directories before fopen. Unspecified output
    // files are not generated at all.
    let overwrite_guard = |path: PathBuf| -> PathBuf {
        if path.to_string_lossy() == input_pattern {
            PathBuf::from(format!("{}_", path.to_string_lossy()))
        } else {
            path
        }
    };
    let resolve = |path: &Option<PathBuf>| -> Result<Option<PathBuf>, i32> {
        let Some(template) = path else {
            return Ok(None);
        };
        match expand_output(template) {
            Some(expanded) => {
                let expanded = overwrite_guard(expanded);
                if let Some(parent) = expanded.parent() {
                    if !parent.as_os_str().is_empty() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                }
                Ok(Some(expanded))
            }
            None => {
                eprintln!("Error: no time for output path: {}", template.display());
                Err(1)
            }
        }
    };
    let obs_out = match resolve(&opt.obs_path) {
        Ok(path) => path,
        Err(code) => return code,
    };
    let nav_out = match resolve(&opt.nav_path) {
        Ok(path) => path,
        Err(code) => return code,
    };
    // fidelity: reppath-fatal errors in separate-system nav paths are fatal
    // upstream too (openfile/path resolution failures abort the conversion).
    let mut sep_outs: Vec<Option<PathBuf>> = Vec::new();
    for path in &opt.sep_paths {
        match resolve(path) {
            Ok(path) => sep_outs.push(path),
            Err(code) => return code,
        }
    }
    let obs_count = if let Some(obs_out) = &obs_out {
        let result = if opt.rnxver <= 299 {
            write_obs_ver2(
                obs_out,
                &epochs,
                &opt,
                &scan.station,
                &output_types,
                &input_logs,
            )
        } else {
            write_obs(
                obs_out,
                &epochs,
                &opt,
                &scan.station,
                &output_types,
                &input_logs,
            )
        };
        match result {
            Ok(n) => n,
            Err(_) => {
                eprintln!("Error: cannot open '{}'", obs_out.display());
                return 1;
            }
        }
    } else {
        0
    };
    // fidelity: convrnx_s removes output files whose record counters stayed zero.
    if obs_count == 0 {
        if let Some(obs_out) = &obs_out {
            let _ = std::fs::remove_file(obs_out);
        }
    }
    let mut nav_paths: Vec<Option<PathBuf>> = vec![nav_out];
    nav_paths.extend(sep_outs);
    if opt.rnxver <= 299 {
        for (path, count) in write_navs_ver2(&nav_paths, &nav_records, &opt, &input_logs) {
            if count == 0 {
                let _ = std::fs::remove_file(&path);
            }
        }
    } else if let Some(nav_out) = &nav_paths[0] {
        let nav_count = match write_nav(nav_out, &nav_records, &opt, &input_logs, &scan.navh) {
            Ok(n) => n,
            Err(_) => {
                eprintln!("Error: cannot open '{}'", nav_out.display());
                return 1;
            }
        };
        if nav_count == 0 {
            let _ = std::fs::remove_file(nav_out);
        }
    }
    if let Some(sbs_template) = &opt.sbs_path {
        match expand_output(sbs_template) {
            Some(sbs_out) => {
                let sbs_out = overwrite_guard(sbs_out);
                if let Some(parent) = sbs_out.parent() {
                    if !parent.as_os_str().is_empty() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                }
                if write_sbs(&sbs_out, &scan.sbs, &opt).is_err() {
                    eprintln!("Error: cannot open '{}'", sbs_out.display());
                    return 1;
                }
            }
            None => {
                eprintln!("Error: no time for output path: {}", sbs_template.display());
                return 1;
            }
        }
    }
    eprintln!("mrtk convert: {} obs epochs written", obs_count);
    0
}
