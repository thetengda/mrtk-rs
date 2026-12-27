//! first `mrtk convert` slice — raw observation streams to RINEX 3.04 obs/nav.
//! fidelity: apps/convbin/convbin.c + src/data/mrtk_convrnx.c in its scan and
//! epoch-merge shape; this is not yet the complete upstream conversion matrix.
//!
//! Current documented boundary: only rtcm3/ubx/qgc inputs, one input file,
//! combined 3.04 obs/nav output, and the small option subset used by the
//! upstream qgc/x20 checkers. Station metadata, first/last-observation time,
//! phase-shift/GLONASS header records, RINEX 2 output, separate system nav
//! files, half-cycle resolution, exclusion/signal masks, multiple-input
//! handover, time-tag/file-time inference and the rest of convbin's option
//! matrix are not implemented here.

use mrtk_core::time::{epoch2time, Gtime};
use mrtk_io::sig::satno2sysprn;
use mrtk_io::sigplan::{code2freq_idx, code2obs, getcodepri};
use mrtk_io::NavSys;
use mrtk_nav::eph::{Eph, Geph};
use mrtk_rtcm::msm::{Obs, LLI_SLIP, NEXOBS, NFREQ, SNR_UNIT};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

const SLOTS: usize = NFREQ + NEXOBS;
const TTOL: f64 = 0.005;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Rtcm3,
    Ubx,
    Qgc,
}

struct Options {
    format: Option<Format>,
    input: String,
    obs_path: PathBuf,
    nav_path: PathBuf,
    trtcm: Option<Gtime>,
    ts: Option<Gtime>,
    te: Option<Gtime>,
    tint: f64,
    doppler: bool,
    snr: bool,
}

#[derive(Clone)]
enum NavRecord {
    Eph(Eph),
    Geph(Geph),
}

struct Scan {
    epochs: Vec<Obs>,
    nav: Vec<NavRecord>,
}

fn parse_time(date: &str, time: &str) -> Option<Gtime> {
    let d: Vec<f64> = date.split('/').filter_map(|x| x.parse().ok()).collect();
    let t: Vec<f64> = time.split(':').filter_map(|x| x.parse().ok()).collect();
    if d.len() != 3 || t.len() != 3 {
        return None;
    }
    Some(epoch2time(&[d[0], d[1], d[2], t[0], t[1], t[2]]))
}

fn artifact_default(input: &str, ext: &str) -> PathBuf {
    let base = Path::new(input)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(&base);
    Path::new(input).with_file_name(format!("{stem}.{ext}"))
}

fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut format = None;
    let mut input = String::new();
    let mut obs_path = None;
    let mut nav_path = None;
    let mut trtcm = None;
    let mut ts = None;
    let mut te = None;
    let mut tint = 0.0;
    let mut doppler = true;
    let mut snr = true;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "-r" => {
                let val = args.get(i + 1).ok_or("missing -r value")?;
                format = Some(match val.as_str() {
                    "rtcm3" => Format::Rtcm3,
                    "ubx" => Format::Ubx,
                    "qgc" => Format::Qgc,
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
            "-v" | "-ti" => {
                if i + 1 >= args.len() {
                    return Err(format!("missing {} value", args[i]));
                }
                if args[i] == "-ti" {
                    tint = args[i + 1].parse().unwrap_or(0.0);
                }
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
            "-od" => doppler = true,
            "-os" => snr = true,
            "-hc" | "-hm" | "-hn" | "-hd" => {
                if i + 1 >= args.len() {
                    return Err(format!("missing {} value", args[i]));
                }
                i += 1;
            }
            other if other.starts_with('-') => return Err(format!("unknown option '{other}'")),
            other => {
                if input.is_empty() {
                    input = other.to_string();
                } else {
                    return Err(format!(
                        "multiple input files are not implemented: '{other}'"
                    ));
                }
            }
        }
        i += 1;
    }
    if input.is_empty() {
        return Err("missing input file".to_string());
    }
    if format.is_none() {
        return Err("missing input format (-r)".to_string());
    }
    let obs_path = obs_path.unwrap_or_else(|| artifact_default(&input, "obs"));
    let nav_path = nav_path.unwrap_or_else(|| artifact_default(&input, "nav"));
    Ok(Options {
        format,
        input,
        obs_path,
        nav_path,
        trtcm,
        ts,
        te,
        tint,
        doppler,
        snr,
    })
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

fn scan_rtcm3(data: &[u8], trtcm: Option<Gtime>) -> Scan {
    let mut rtcm = Box::new(mrtk_rtcm::rtcm::Rtcm::default());
    if let Some(time) = trtcm {
        rtcm.time = time;
    }
    // fidelity: conversion is a two-pass scan. The first pass is only for
    // observability/state discovery; its lock and loss histories intentionally
    // carry into the output pass.
    for &byte in data {
        let _ = mrtk_rtcm::rtcm::input_rtcm3(&mut rtcm, byte);
    }
    reset_eph_store(&mut rtcm.nav_eph, &mut rtcm.nav_geph);
    let mut epochs = Vec::new();
    let mut nav = Vec::new();
    for &byte in data {
        match mrtk_rtcm::rtcm::input_rtcm3(&mut rtcm, byte) {
            1 => epochs.push(rtcm.obs.clone()),
            2 => {
                let sat = rtcm.ephsat;
                if let Some((mrtk_io::NavSys::Glo, prn)) = satno2sysprn(sat) {
                    if let Some(geph) = rtcm.nav_geph.get((prn - 1) as usize) {
                        nav.push(NavRecord::Geph(*geph));
                    }
                } else if sat > 0 {
                    let idx = (sat - 1) as usize + 231 * rtcm.ephset.max(0) as usize;
                    if let Some(eph) = rtcm.nav_eph.get(idx) {
                        nav.push(NavRecord::Eph(*eph));
                    }
                }
            }
            _ => {}
        }
    }
    Scan { epochs, nav }
}

fn scan_raw(data: &[u8], format: Format) -> Scan {
    let fmt = match format {
        Format::Ubx => mrtk_rcv::STRFMT_UBX,
        Format::Qgc => mrtk_rcv::STRFMT_QGC,
        Format::Rtcm3 => unreachable!(),
    };
    let mut raw = mrtk_rcv::sbf::Raw::default();
    for &byte in data {
        let _ = mrtk_rcv::input_raw(&mut raw, fmt, byte);
    }
    reset_eph_store(&mut raw.nav_eph, &mut raw.nav_geph);
    reset_eph_store(&mut raw.rtcm.nav_eph, &mut raw.rtcm.nav_geph);
    let mut epochs = Vec::new();
    let mut nav = Vec::new();
    for &byte in data {
        match mrtk_rcv::input_raw(&mut raw, fmt, byte) {
            1 => epochs.push(raw.obs.clone()),
            2 => {
                let sat = raw.ephsat;
                if let Some((mrtk_io::NavSys::Glo, prn)) = satno2sysprn(sat) {
                    if let Some(geph) = raw.nav_geph.get((prn - 1) as usize) {
                        nav.push(NavRecord::Geph(*geph));
                    }
                } else if sat > 0 {
                    let idx = (sat - 1) as usize + 231 * raw.ephset.max(0) as usize;
                    if let Some(eph) = raw.nav_eph.get(idx) {
                        nav.push(NavRecord::Eph(*eph));
                    }
                }
            }
            _ => {}
        }
    }
    Scan { epochs, nav }
}

fn merge_measurement(dst: &mut mrtk_rtcm::msm::Obsd, src: &mrtk_rtcm::msm::Obsd) {
    for k in 0..SLOTS {
        if src.p[k] != 0.0 {
            dst.p[k] = src.p[k];
        }
        if src.l[k] != 0.0 {
            dst.l[k] = src.l[k];
        }
        if src.d[k] != 0.0 {
            dst.d[k] = src.d[k];
        }
        if src.snr[k] != 0 {
            dst.snr[k] = src.snr[k];
        }
        if src.lli[k] != 0 {
            dst.lli[k] = src.lli[k];
        }
        if src.code[k] != 0 {
            dst.code[k] = src.code[k];
        }
    }
}

fn merge_epoch(dst: &mut Obs, src: &Obs) {
    for si in 0..src.n {
        let row = src.data[si];
        let mut found = None;
        for di in 0..dst.n {
            if dst.data[di].sat == row.sat {
                found = Some(di);
                break;
            }
        }
        if let Some(di) = found {
            merge_measurement(&mut dst.data[di], &row);
        } else if dst.n < dst.data.len() {
            dst.data[dst.n] = row;
            dst.n += 1;
        }
    }
}

fn filtered_epochs(epochs_in: Vec<Obs>, opt: &Options) -> Vec<Obs> {
    let mut merged: Vec<Obs> = Vec::new();
    for epoch in epochs_in {
        if epoch.n == 0 {
            continue;
        }
        let time = epoch.data[0].time;
        if let Some(ts) = opt.ts {
            if time.timediff(&ts) < -TTOL {
                continue;
            }
        }
        if let Some(te) = opt.te {
            if time.timediff(&te) > TTOL {
                continue;
            }
        }
        if let Some(last) = merged.last_mut() {
            let lt = last.data[0].time;
            if time.timediff(&lt).abs() <= TTOL {
                merge_epoch(last, &epoch);
                continue;
            }
        }
        // fidelity: convobs writes receiver order rather than sorting by satellite.
        if opt.tint > 0.0 {
            let (_, tow) = time.time2gpst();
            if (tow + TTOL).rem_euclid(opt.tint) > TTOL * 2.0 {
                continue;
            }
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
        NavSys::Cmp => 4,
        NavSys::Irn => 5,
        NavSys::Sbs => 6,
    }
}

fn sat_id(sat: i32) -> Option<(NavSys, i32, String)> {
    let (sys, mut prn) = satno2sysprn(sat)?;
    if sys == NavSys::Qzs {
        prn -= 192;
    }
    let letter = sys_letter(sys);
    if letter == ' ' {
        return None;
    }
    Some((sys, prn, format!("{letter}{prn:02}")))
}

#[derive(Clone)]
struct ObsType {
    slot: usize,
    code: u8,
    kind: char,
}

fn collect_types(epochs: &[Obs]) -> BTreeMap<usize, (NavSys, Vec<ObsType>)> {
    let mut systems: BTreeMap<usize, (NavSys, [u8; SLOTS], [u8; SLOTS])> = BTreeMap::new();
    for epoch in epochs {
        for row in &epoch.data[..epoch.n] {
            let Some((sys, _, _)) = sat_id(row.sat) else {
                continue;
            };
            let entry = &mut systems
                .entry(sys_order(sys))
                .or_insert((sys, [0; SLOTS], [0; SLOTS]));
            for slot in 0..SLOTS {
                if entry.1[slot] == 0 && row.code[slot] != 0 {
                    entry.1[slot] = row.code[slot];
                }
                if row.code[slot] != 0 {
                    if row.p[slot] != 0.0 {
                        entry.2[slot] |= 1;
                    }
                    if row.l[slot] != 0.0 {
                        entry.2[slot] |= 2;
                    }
                    if row.d[slot] != 0.0 {
                        entry.2[slot] |= 4;
                    }
                    if row.snr[slot] != 0 {
                        entry.2[slot] |= 8;
                    }
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    for (order, (sys, codes, masks)) in systems {
        // fidelity: sort_obstype — frequency index first, then descending
        // default-signal priority. Conversion intentionally uses the default
        // signal plan, matching upstream convbin.
        let mut entries: Vec<_> = codes
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, code)| *code != 0 && !code2obs(*code).is_empty())
            .map(|(slot, code)| (slot, code, masks[slot]))
            .collect();
        let bits = sys_bits(sys);
        entries.sort_by_key(|(_, code, _)| {
            (
                code2freq_idx(bits, *code, None),
                -getcodepri(bits, *code, "", None),
            )
        });
        let mut types = Vec::new();
        for (slot, code, mask) in entries {
            if code2freq_idx(bits, code, None) < 0 {
                continue;
            }
            for (bit, kind) in [(1, 'C'), (2, 'L'), (4, 'D'), (8, 'S')] {
                if mask & bit != 0 {
                    types.push(ObsType { slot, code, kind });
                }
            }
        }
        out.insert(order, (sys, types));
    }
    out
}

fn padded80(s: String) -> String {
    if s.len() >= 80 {
        s[..80].to_string()
    } else {
        format!("{s:<80}")
    }
}

fn write_obs(path: &Path, epochs: &[Obs], opt: &Options) -> std::io::Result<usize> {
    let mut file = std::fs::File::create(path)?;
    writeln!(
        file,
        "{}",
        padded80(
            "     3.04           OBSERVATION DATA    M: Mixed            RINEX VERSION / TYPE"
                .to_string()
        )
    )?;
    writeln!(
        file,
        "{}",
        padded80(
            "mrtk-rs convert                                           PGM / RUN BY / DATE"
                .to_string()
        )
    )?;
    let types = collect_types(epochs);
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
    writeln!(
        file,
        "{}",
        padded80(
            "                                                            END OF HEADER".to_string()
        )
    )?;
    let mut written = 0usize;
    for epoch in epochs {
        let ep = epoch.data[0].time.epoch();
        let sec = ep[5];
        let rows: Vec<_> = epoch.data[..epoch.n]
            .iter()
            .filter_map(|row| sat_id(row.sat).map(|id| (id, row)))
            .collect();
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
                let value = match ty.kind {
                    'C' => row.p[ty.slot],
                    'L' => row.l[ty.slot],
                    'D' => row.d[ty.slot],
                    _ => row.snr[ty.slot] as f64 * SNR_UNIT,
                };
                if value == 0.0 {
                    line.push_str("                ");
                } else {
                    line.push_str(&format!("{value:14.3}"));
                    if ty.kind == 'L' {
                        let mut lli = row.lli[ty.slot];
                        // fidelity: the initial station-id transition in convobs
                        // marks every valid carrier-phase measurement with LLI_SLIP.
                        if written == 0 {
                            lli |= LLI_SLIP;
                        }
                        if lli & 0x07 != 0 {
                            line.push_str(&format!("{} ", lli & 0x07));
                        } else {
                            line.push_str("  ");
                        }
                    } else {
                        line.push_str("  ");
                    }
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

fn write_nav(path: &Path, records_in: &[NavRecord]) -> std::io::Result<usize> {
    let mut file = std::fs::File::create(path)?;
    writeln!(
        file,
        "{}",
        padded80(
            "     3.04           N: GNSS NAV DATA    M: Mixed            RINEX VERSION / TYPE"
                .to_string()
        )
    )?;
    writeln!(
        file,
        "{}",
        padded80(
            "mrtk-rs convert                                           PGM / RUN BY / DATE"
                .to_string()
        )
    )?;
    writeln!(
        file,
        "{}",
        padded80(
            "                                                            END OF HEADER".to_string()
        )
    )?;
    let mut written = 0usize;
    for record in records_in {
        match record {
            NavRecord::Eph(eph) => {
                if eph.sat <= 0 || eph.iode < 0 || eph.a <= 0.0 {
                    continue;
                }
                let Some((sys, _prn, id)) = sat_id(eph.sat) else {
                    continue;
                };
                write_eph_record(&mut file, eph, sys, &id)?;
            }
            NavRecord::Geph(geph) => {
                if geph.sat <= 0 || geph.iode < 0 {
                    continue;
                }
                let Some((_sys, _prn, id)) = sat_id(geph.sat) else {
                    continue;
                };
                write_geph_record(&mut file, geph, &id)?;
            }
        }
        written += 1;
    }
    Ok(written)
}

pub fn run(args: &[String]) -> i32 {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        eprintln!("usage: mrtk convert -r rtcm3|ubx|qgc [options] input");
        return 0;
    }
    let opt = match parse_args(args) {
        Ok(opt) => opt,
        Err(err) => {
            eprintln!("Error: {err}");
            return 1;
        }
    };
    let data = match std::fs::read(&opt.input) {
        Ok(data) => data,
        Err(_) => {
            eprintln!("Error: cannot open '{}'", opt.input);
            return 1;
        }
    };
    let scan = match opt.format.unwrap() {
        Format::Rtcm3 => scan_rtcm3(&data, opt.trtcm),
        format => scan_raw(&data, format),
    };
    let nav_records = scan.nav.clone();
    let epochs = filtered_epochs(scan.epochs, &opt);
    let nav_count = match write_nav(&opt.nav_path, &nav_records) {
        Ok(n) => n,
        Err(_) => {
            eprintln!("Error: cannot open '{}'", opt.nav_path.display());
            return 1;
        }
    };
    let obs_count = match write_obs(&opt.obs_path, &epochs, &opt) {
        Ok(n) => n,
        Err(_) => {
            eprintln!("Error: cannot open '{}'", opt.obs_path.display());
            return 1;
        }
    };
    let _ = nav_count;
    eprintln!("mrtk convert: {} obs epochs written", obs_count);
    0
}
