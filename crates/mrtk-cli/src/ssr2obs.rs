//! `mrtk ssr2obs` — generation-side Compact SSR to VRS pseudo-observations.
//!
//! fidelity: apps/ssr2obs/ssr2obs.c, including the RINEX3 observation, CSV
//! component diagnostic, and RTCM3 MSM4 binary output lanes.

use mrtk_core::coord::{geodist, pos2ecef};
use mrtk_core::time::{epoch2time, timeget, Gtime};
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::sigplan::code2obs;
use mrtk_io::NavSys;
use mrtk_nav::satpos::satpos_eph;
use mrtk_opt::conf::loadopts_str;
use mrtk_post::claspost::PostClasRuntime;
use mrtk_post::postpos::ClasInputPlan;
use mrtk_ppprtk::meas::{MeasAssembler, MeasObs, TideCfg};
use mrtk_rtcm::msm::{Obs, Obsd, MAXOBS, SNR_UNIT};
use std::io::Write;
use std::path::{Path, PathBuf};

const CLIGHT: f64 = 299_792_458.0;
const SYS_GPS: i32 = 0x01;
const SYS_GAL: i32 = 0x08;
const SYS_QZS: i32 = 0x10;
const OSR_SYS: i32 = SYS_GPS | SYS_QZS | SYS_GAL;
const PMODE_SSR2OSR: i32 = 10;

fn parse_time(date: &str, time: &str) -> Option<Gtime> {
    let d: Vec<f64> = date.split('/').filter_map(|v| v.parse().ok()).collect();
    let t: Vec<f64> = time.split(':').filter_map(|v| v.parse().ok()).collect();
    if d.len() != 3 || t.len() != 3 {
        return None;
    }
    Some(epoch2time(&[d[0], d[1], d[2], t[0], t[1], t[2]]))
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
        field20("ssr2obs 1.0"),
        field20(""),
        field20(&rinex_date()),
        field20("PGM / RUN BY / DATE")
    )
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

fn sys_letter(bits: i32) -> char {
    match bits {
        SYS_GPS => 'G',
        SYS_GAL => 'E',
        SYS_QZS => 'J',
        _ => ' ',
    }
}

fn phase_reference(bits: i32, obs: &str) -> bool {
    match bits {
        SYS_GPS => matches!(obs, "1C" | "2P" | "5I"),
        SYS_GAL => matches!(obs, "1B" | "5I" | "7I" | "8I" | "6B"),
        SYS_QZS => matches!(obs, "1C" | "2S" | "5I" | "5D" | "6S"),
        _ => false,
    }
}

fn write_phase_shift_header(
    file: &mut impl Write,
    types: &[(i32, Vec<String>)],
) -> std::io::Result<()> {
    for (sys, names) in types {
        for name in names {
            if !name.starts_with('L') {
                continue;
            }
            let code = &name[1..];
            if phase_reference(*sys, code) {
                writeln!(
                    file,
                    "{} {:>3} {:54}{}",
                    sys_letter(*sys),
                    name,
                    "",
                    field20("SYS / PHASE SHIFT")
                )?;
            } else {
                writeln!(
                    file,
                    "{} {:>3} {:8.5}{:46}{}",
                    sys_letter(*sys),
                    name,
                    0.0,
                    "",
                    field20("SYS / PHASE SHIFT")
                )?;
            }
        }
    }
    Ok(())
}

fn write_glo_channel_header(file: &mut impl Write) -> std::io::Result<()> {
    writeln!(
        file,
        "{:3}{} {}",
        0,
        " ".repeat(8 * 7),
        field20("GLONASS SLOT / FRQ #")
    )?;
    writeln!(file, "{}{}", " ".repeat(60), field20("GLONASS COD/PHS/BIS"))
}

fn measurement_slot(row: &Obsd, code: u8) -> Option<usize> {
    row.code.iter().position(|existing| *existing == code)
}

fn write_rinex3(
    path: &Path,
    epochs: &[Obs],
    types: &[(i32, Vec<String>)],
    inputs: &[String],
    approx_pos: [f64; 3],
) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    writeln!(
        file,
        "     3.02           OBSERVATION DATA    M: Mixed            RINEX VERSION / TYPE"
    )?;
    writeln!(file, "{}", program_line())?;
    for input in inputs {
        writeln!(file, "{}", comment_line(&format!("infile: {input}")))?;
    }
    writeln!(
        file,
        "{}{}",
        fit_width("CLAS_FOR_VRS", 60),
        field20("MARKER NAME")
    )?;
    writeln!(
        file,
        "{}{}{}",
        field20(""),
        fit_width("", 40),
        field20("MARKER NUMBER")
    )?;
    writeln!(
        file,
        "{}{}{}",
        field20(""),
        fit_width("", 40),
        field20("MARKER TYPE")
    )?;
    writeln!(
        file,
        "{}{}{}",
        field20(""),
        fit_width("", 40),
        field20("OBSERVER / AGENCY")
    )?;
    writeln!(
        file,
        "{}{}{}{}",
        field20(""),
        field20(""),
        field20(""),
        field20("REC # / TYPE / VERS")
    )?;
    writeln!(
        file,
        "{}{}{}{}",
        field20(""),
        field20(""),
        field20(""),
        field20("ANT # / TYPE")
    )?;
    writeln!(
        file,
        "{:14.4}{:14.4}{:14.4}{:18}{}",
        approx_pos[0],
        approx_pos[1],
        approx_pos[2],
        "",
        field20("APPROX POSITION XYZ")
    )?;
    writeln!(
        file,
        "{:14.4}{:14.4}{:14.4}{:18}{}",
        0.0,
        0.0,
        0.0,
        "",
        field20("ANTENNA: DELTA H/E/N")
    )?;
    for (sys, names) in types {
        for (chunk_ix, chunk) in names.chunks(13).enumerate() {
            let mut line = if chunk_ix == 0 {
                format!("{}{:>5} ", sys_letter(*sys), names.len())
            } else {
                "       ".to_string()
            };
            for name in chunk {
                line.push_str(&format!("{name:<4}"));
            }
            line = fit_width(&line, 80);
            line.replace_range(60..80, &format!("{:<20}", "SYS / # / OBS TYPES"));
            writeln!(file, "{line}")?;
        }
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
    write_glo_channel_header(&mut file)?;
    writeln!(file, "{}{}", fit_width("", 60), field20("END OF HEADER"))?;

    for epoch in epochs {
        let ep = epoch.data[0].time.epoch();
        let rows: Vec<&Obsd> = epoch.data[..epoch.n]
            .iter()
            .filter(|row| row.sat > 0)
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
            ep[5],
            rows.len()
        )?;
        for row in rows {
            let Some((sys, _prn)) = mrtk_io::sig::satno2sysprn(row.sat) else {
                continue;
            };
            let bits = match sys {
                NavSys::Gps => SYS_GPS,
                NavSys::Gal => SYS_GAL,
                NavSys::Qzs => SYS_QZS,
                _ => 0,
            };
            let Some((_, names)) = types.iter().find(|(s, _)| *s == bits) else {
                continue;
            };
            let mut line = match sys {
                NavSys::Gps => format!("G{_prn:02}"),
                NavSys::Gal => format!("E{_prn:02}"),
                NavSys::Qzs => format!("J{:02}", _prn - 192),
                _ => continue,
            };
            for name in names {
                let kind = name.as_bytes()[0] as char;
                let code = mrtk_io::sigplan::obs2code(&name[1..]);
                let slot = measurement_slot(row, code);
                let value = slot
                    .map(|slot| {
                        if kind == 'C' {
                            row.p[slot]
                        } else {
                            row.l[slot]
                        }
                    })
                    .unwrap_or(0.0);
                if value == 0.0 || value <= -1e9 || value >= 1e9 {
                    line.push_str("              ");
                } else {
                    line.push_str(&format!("{value:14.3}"));
                }
                line.push_str("  ");
            }
            writeln!(file, "{line}")?;
        }
    }
    Ok(())
}

fn write_rtcm3(
    path: &Path,
    epochs: &[Obs],
    sigplan: &mrtk_io::sigplan::SigPlan,
    approx_pos: [f64; 3],
) -> std::io::Result<()> {
    use mrtk_rtcm::msm::{
        SYS_GAL as RTCM_SYS_GAL, SYS_GLO as RTCM_SYS_GLO, SYS_GPS as RTCM_SYS_GPS,
        SYS_QZS as RTCM_SYS_QZS,
    };
    let mut file = std::fs::File::create(path)?;
    for epoch in epochs {
        if epoch.n == 0 {
            continue;
        }
        let mut rtcm = mrtk_rtcm::rtcm::Rtcm::default();
        mrtk_rtcm::rtcm::init_rtcm(&mut rtcm);
        rtcm.time = epoch.data[0].time;
        rtcm.sigplan.freq_num = sigplan.freq_num;
        rtcm.sigplan.set = sigplan.set;
        rtcm.sigplan.qzs_l1_claslib = sigplan.qzs_l1_claslib;
        rtcm.sta_pos = approx_pos;

        // fidelity: upstream ssr2obs writes type1005 before the per-epoch MSM4
        // constellation messages and before loading rows into rtcm->obs. Its
        // constellation indicators therefore use the empty-observation
        // fallback (GPS only), even when Galileo MSM follows.
        rtcm.obs.n = 0;
        if mrtk_rtcm::rtcm::gen_rtcm3_sync(&mut rtcm, 1005, 1) != 0 {
            file.write_all(&rtcm.buff[..rtcm.nbyte])?;
        }

        let lanes = [
            (1074, RTCM_SYS_GPS),
            (1084, RTCM_SYS_GLO),
            (1094, RTCM_SYS_GAL),
            (1114, RTCM_SYS_QZS),
        ];
        let sys_of = |sat: i32| match mrtk_nav::satpos::satsys(sat).0 {
            mrtk_nav::satpos::NavSys::Gps => RTCM_SYS_GPS,
            mrtk_nav::satpos::NavSys::Glo => RTCM_SYS_GLO,
            mrtk_nav::satpos::NavSys::Gal => RTCM_SYS_GAL,
            mrtk_nav::satpos::NavSys::Qzs => RTCM_SYS_QZS,
            _ => 0,
        };
        for (lane_ix, (msg_type, sys)) in lanes.iter().enumerate() {
            rtcm.obs.n = 0;
            for row in epoch.data[..epoch.n].iter() {
                if rtcm.obs.n >= MAXOBS {
                    break;
                }
                if sys_of(row.sat) == *sys {
                    rtcm.obs.data[rtcm.obs.n] = *row;
                    rtcm.obs.n += 1;
                }
            }
            if rtcm.obs.n == 0 {
                continue;
            }
            let sync = lanes[lane_ix + 1..].iter().any(|(_, later)| {
                epoch.data[..epoch.n]
                    .iter()
                    .any(|row| sys_of(row.sat) == *later)
            }) as i32;
            if mrtk_rtcm::rtcm::gen_rtcm3_sync(&mut rtcm, *msg_type, sync) != 0 {
                file.write_all(&rtcm.buff[..rtcm.nbyte])?;
            }
        }
    }
    Ok(())
}

fn rinex_types(
    corr: &mrtk_clas::corr::ClasCorr,
    navsys: i32,
    posopt: &[i32; 13],
    rnxopt: &str,
    plan: &mrtk_io::sigplan::SigPlan,
) -> Vec<(i32, Vec<String>)> {
    let mut out = Vec::new();
    for (bits, sys_enum) in [
        (SYS_GPS, NavSys::Gps),
        (SYS_GAL, NavSys::Gal),
        (SYS_QZS, NavSys::Qzs),
    ] {
        if navsys & bits == 0 {
            continue;
        }
        let mut names: Vec<String> = Vec::new();
        for sat in 1..=mrtk_clas::ssr::MAXSAT as i32 {
            let Some((sys, _)) = mrtk_io::sig::satno2sysprn(sat) else {
                continue;
            };
            if sys != sys_enum {
                continue;
            }
            let isat = (sat - 1) as usize;
            let sysc = match sys {
                NavSys::Gps => 0x01,
                NavSys::Gal => 0x08,
                NavSys::Qzs => 0x10,
                _ => 0,
            };
            let (codes, ns, _) =
                mrtk_ppprtk::meas::osr_vrs_codes(corr, isat, sysc, posopt, rnxopt, Some(plan));
            for code in codes.iter().take(ns) {
                if *code == 0 {
                    continue;
                }
                let obs = code2obs(*code);
                for kind in ['C', 'L'] {
                    let name = format!("{kind}{obs}");
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
        }
        if !names.is_empty() {
            out.push((bits, names));
        }
    }
    out
}

fn actualdist(
    time: Gtime,
    nav: &mrtk_nav::Nav,
    ssr: &[mrtk_nav::has::Ssr],
    rr: [f64; 3],
) -> Vec<(i32, f64)> {
    let mut out = Vec::new();
    for sat in 1..=mrtk_clas::ssr::MAXSAT as i32 {
        let isat = (sat - 1) as usize;
        let Some(row) = ssr.get(isat) else {
            continue;
        };
        if row.t0[0].sec == 0 || row.t0[1].sec == 0 {
            continue;
        }
        let mut dt = 0.08;
        let mut dt_p;
        loop {
            let tg = time.timeadd(-dt);
            let Some(eph) = nav.seleph(time, sat, -1) else {
                break;
            };
            let sp = satpos_eph(tg, eph);
            if sp.rs.iter().all(|&v| v == 0.0) {
                break;
            }
            let (r, _) = geodist(&sp.rs, &rr);
            if r <= 0.0 {
                break;
            }
            dt_p = dt;
            dt = r / CLIGHT;
            if (dt - dt_p).abs() < 1e-12 {
                out.push((sat, r + CLIGHT * (-sp.dts)));
                break;
            }
        }
    }
    out
}

fn merge_nav(dst: &mut mrtk_nav::Nav, src: mrtk_nav::Nav) {
    dst.eph.extend(src.eph);
    dst.geph.extend(src.geph);
    dst.seph.extend(src.seph);
    dst.ion_gps = src.ion_gps;
    dst.ion_gal = src.ion_gal;
    dst.ion_qzs = src.ion_qzs;
    dst.utc_gps = src.utc_gps;
    dst.utc_gal = src.utc_gal;
    dst.utc_qzs = src.utc_qzs;
}

fn read_nav_input(path: &Path) -> Option<mrtk_nav::Nav> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let version = text
        .lines()
        .next()
        .and_then(|line| line[..9.min(line.len())].trim().parse::<f64>().ok())
        .unwrap_or(0.0);
    if version < 3.0 {
        mrtk_io::rinex2_nav::read_rinex2_nav(path).ok()
    } else {
        read_rinex_nav(path).ok()
    }
}

#[allow(clippy::too_many_lines)]
pub fn run(args: &[String]) -> i32 {
    let mut ts = None;
    let mut te = None;
    let mut ti = 1.0;
    let mut conf = None;
    let mut outfile = "out.txt".to_string();
    let mut csvfile: Option<String> = None;
    let mut pos_override: Option<[f64; 3]> = None;
    let mut inputs = Vec::new();
    let mut mode_rinex = true;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "-ts" | "--start" if i + 2 < args.len() => {
                ts = parse_time(&args[i + 1], &args[i + 2]);
                i += 2;
            }
            "-te" | "--end" if i + 2 < args.len() => {
                te = parse_time(&args[i + 1], &args[i + 2]);
                i += 2;
            }
            "-ti" | "--interval" if i + 1 < args.len() => {
                ti = args[i + 1].parse().unwrap_or(1.0);
                i += 1;
            }
            "-p" if i + 1 < args.len() => {
                let vals: Vec<f64> = args[i + 1]
                    .split(',')
                    .filter_map(|v| v.parse().ok())
                    .collect();
                if vals.len() == 3 {
                    pos_override = Some([vals[0], vals[1], vals[2]]);
                }
                i += 1;
            }
            "-k" | "--config" if i + 1 < args.len() => {
                conf = Some(args[i + 1].clone());
                i += 1;
            }
            "-o" | "--output" if i + 1 < args.len() => {
                outfile = args[i + 1].clone();
                i += 1;
            }
            "-r" => {}
            "-b" => mode_rinex = false,
            "-x" | "--trace" if i + 1 < args.len() => {
                i += 1;
            }
            "-c" if i + 1 < args.len() => {
                csvfile = Some(args[i + 1].clone());
                i += 1;
            }
            "-h" | "--help" => return 0,
            a if !a.starts_with('-') => inputs.push(a.to_string()),
            _ => {}
        }
        i += 1;
    }
    let Some(ts) = ts else {
        eprintln!("error : no start time");
        return -1;
    };
    let te = te.unwrap_or_else(|| ts.timeadd(3600.0));
    if inputs.is_empty() {
        eprintln!("error : no input file");
        return -1;
    }

    let mut sys = mrtk_opt::legacy::SysOpts::default();
    // fidelity: ssr2obs seeds these application defaults into sysopts before
    // the optional config sweep; unspecified config keys inherit them.
    sys.prcopt.mode = PMODE_SSR2OSR;
    sys.prcopt.nf = 4;
    sys.prcopt.navsys = OSR_SYS;
    sys.prcopt.elmin = 0.0;
    sys.prcopt.tidecorr = 1;
    sys.prcopt.posopt[2] = 1;
    sys.prcopt.posopt[7] = 1;
    sys.solopt.timef = 0;
    if let Some(conf) = conf {
        let text = match std::fs::read_to_string(&conf) {
            Ok(text) => text,
            Err(e) => {
                eprintln!("error : cannot read config {conf}: {e}");
                return -1;
            }
        };
        let mut sweep = None;
        let out = loadopts_str(&text, conf.ends_with(".toml"), &mut sys, &mut sweep);
        if !out.ok {
            eprintln!("error : invalid config {conf}");
            return -1;
        }
    }
    mrtk_opt::legacy::finalize(&mut sys);
    let mut popt = sys.prcopt.clone();
    for info in mrtk_opt::legacy::apply_obsdef(&mut popt, 0) {
        eprintln!("{info}");
    }
    if let Some(llh) = pos_override {
        popt.ru = pos2ecef(&[llh[0].to_radians(), llh[1].to_radians(), llh[2]]);
    }
    if popt.ru.iter().all(|&v| v == 0.0) {
        eprintln!("No user position specified.");
        return -1;
    }

    let mut nav = mrtk_nav::Nav::default();
    let mut l6file = None;
    for input in &inputs {
        let path = PathBuf::from(input);
        if input.ends_with(".l6") || input.ends_with(".L6") {
            l6file = Some(input.clone());
            continue;
        }
        let Some(one) = read_nav_input(&path) else {
            eprintln!("error : navigation data read error {input}");
            return -1;
        };
        merge_nav(&mut nav, one);
    }
    mrtk_nav::eph::uniqnav(&mut nav);
    if nav.eph.is_empty() {
        eprintln!("No navigation data.");
        return -1;
    }
    let Some(l6file) = l6file else {
        eprintln!("No L6 message file in input files.");
        return -1;
    };

    let grid_text = match std::fs::read_to_string(&sys.filopt.grid) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("error : grid file open error {}: {e}", sys.filopt.grid);
            return -1;
        }
    };
    let Some(gridpos) = mrtk_clas::griddef::read_grid_def(&grid_text) else {
        eprintln!("error : grid file read error {}", sys.filopt.grid);
        return -1;
    };
    let oloads = if popt.tidecorr == 3 {
        std::fs::read_to_string(&sys.filopt.blq)
            .ok()
            .and_then(|text| mrtk_clas::oload::read_blq_grid(&text))
    } else {
        None
    };
    // fidelity: apps/ssr2obs never reads the configured ERP file into nav.
    // tidedisp still applies the pole tide because nav.erp is an embedded
    // non-NULL object in upstream, but geterp() leaves zero ERP values.
    let erp = mrtk_io::erp::Erp::default();

    let plan = ClasInputPlan {
        seq_on: false,
        files: [l6file.clone(), String::new()],
        seqs: vec![
            mrtk_clas::l6seq::L6Seq::default(),
            mrtk_clas::l6seq::L6Seq::default(),
        ],
    };
    let mut runtime = PostClasRuntime::new(plan, gridpos);
    let mut assembler = MeasAssembler::default();
    let pos_llh = {
        let llh = mrtk_core::coord::ecef2pos(&popt.ru);
        [llh[0], llh[1]]
    };
    let nt = if ti <= 0.0 {
        0
    } else {
        (te.timediff(&ts) / ti) as usize + 1
    };
    let mut epochs: Vec<Obs> = Vec::new();
    let mut csv_rows: Vec<String> = Vec::new();
    let mut first_corr_types = None;
    for ie in 0..nt {
        let time = ts.timeadd(ti * ie as f64);
        runtime.update_ssr2obs(time);
        let nav_before_osr = runtime.nav_ssr_ch.clone();
        let unix = time.sec as f64 + time.frac;
        if !runtime.prepare_corrections(pos_llh, unix, 1, popt.gridsel) {
            continue;
        }
        // fidelity: actualdist runs before the per-epoch correction refetch in
        // clas_ssr2osr, so it sees only subtype-10/bootstrap SSR state.
        let sats = actualdist(time, &nav, &nav_before_osr, popt.ru);
        if sats.is_empty() {
            continue;
        }
        let mut rows = Vec::new();
        for (sat, pr) in sats {
            let mut row = MeasObs::default();
            row.time = time;
            row.sat = sat;
            row.p[0] = pr;
            rows.push(row);
        }
        let corr = runtime.channels[0].current.clone();
        let grid = runtime.channels[0].grid;
        let tidecfg = TideCfg {
            mode: popt.tidecorr,
            station_odisp: None,
            oloads: oloads.as_deref(),
            erp: Some(&erp),
        };
        let Some(vrs) = assembler.assemble_vrs_epoch(
            &rows,
            &corr,
            &grid,
            &nav,
            &popt.sigplan,
            popt.ru,
            popt.elmin,
            &tidecfg,
            popt.posopt,
            &popt.rnxopt[0],
            None,
        ) else {
            continue;
        };
        if csvfile.is_some() {
            let tow = time.tow();
            for sat in &vrs.sats {
                let Some((_, prn)) = mrtk_io::sig::satno2sysprn(sat.sat) else {
                    continue;
                };
                csv_rows.push(format!(
                    "OSRRES,{tow:.1},{},{prn},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3}",
                    sat.sys,
                    sat.pbias[0], sat.pbias[1], sat.pbias[2],
                    sat.cbias[0], sat.cbias[1], sat.cbias[2],
                    sat.trop, sat.iono,
                    sat.cpc_corr[0], sat.cpc_corr[1], sat.cpc_corr[2],
                    sat.prc_corr[0], sat.prc_corr[1], sat.prc_corr[2],
                    sat.sis
                ));
            }
        }
        if first_corr_types.is_none() {
            first_corr_types = Some(corr.clone());
        }
        let mut epoch = Obs::default();
        for sat in &vrs.sats {
            if epoch.n >= epoch.data.len() {
                break;
            }
            let mut row = Obsd::default();
            row.time = time;
            row.sat = sat.sat;
            row.rcv = 1;
            for j in 0..sat.ns {
                row.code[j] = sat.code[j];
                row.p[j] = sat.p[j];
                row.l[j] = if sat.lam[j] > 0.0 {
                    sat.c[j] / sat.lam[j] + sat.pbias_ofst[j]
                } else {
                    0.0
                };
                if row.p[j] == 0.0 && row.l[j] == 0.0 {
                    row.code[j] = 0;
                    row.snr[j] = 0;
                } else {
                    let snr_db = if popt.posopt[11] > 0 {
                        popt.posopt[11] as f64
                    } else {
                        25.0 + 20.0 * sat.azel[1].sin()
                    };
                    row.snr[j] = (snr_db / SNR_UNIT) as u16;
                }
            }
            epoch.data[epoch.n] = row;
            epoch.n += 1;
        }
        if epoch.n > 0 {
            epochs.push(epoch);
        }
    }

    if epochs.is_empty() {
        eprintln!("error : no osr output");
        return -1;
    }
    if let Some(csvfile) = csvfile {
        let mut text = String::from("msg,tow,sys,prn,pbias0,pbias1,pbias2,cbias0,cbias1,cbias2,trop,iono,CPC0,CPC1,CPC2,PRC0,PRC1,PRC2,sis\n");
        for row in &csv_rows {
            text.push_str(row);
            text.push('\n');
        }
        if let Err(e) = std::fs::write(&csvfile, text) {
            eprintln!("CSV file open error. {csvfile}: {e}");
            return -1;
        }
    }
    let types = rinex_types(
        first_corr_types.as_ref().unwrap(),
        popt.navsys,
        &popt.posopt,
        &popt.rnxopt[0],
        &popt.sigplan,
    );
    let result = if mode_rinex {
        write_rinex3(Path::new(&outfile), &epochs, &types, &inputs, popt.ru)
    } else {
        write_rtcm3(Path::new(&outfile), &epochs, &popt.sigplan, popt.ru)
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Output file open error. {outfile}: {e}");
            -1
        }
    }
}
