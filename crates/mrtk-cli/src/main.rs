//! mrtk unified CLI — fidelity: apps/mrtk/mrtk_main.c + apps/rnx2rtkp/rnx2rtkp.c.
//! current scope: the `post`, `l6extract`, `convert`, `ssr2obs` and `ssr2osr` subcommands
//! are exposed. `post` drives the mrtk-post pipeline for the implemented
//! single/relative/PPP families with conf-file option loading. `run`, `relay`,
//! `bias`, `dump`, `cssr2rtcm3`, and `sim` are not implemented.

mod convert;
mod l6extract;
mod ssr2obs;
mod ssr2osr;

use mrtk_core::coord::pos2ecef;
use mrtk_core::time::epoch2time;
use mrtk_opt::conf::loadopts_str;
use mrtk_post::postpos::postpos_with_solopt;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!(
            "usage: mrtk [COMMAND] [OPTIONS]  (implemented: post, l6extract, convert, ssr2obs, ssr2osr)"
        );
        std::process::exit(1);
    }
    match args[1].as_str() {
        "post" => std::process::exit(post(&args[2..])),
        "l6extract" => std::process::exit(l6extract::run(&args[2..])),
        "convert" => std::process::exit(convert::run(&args[2..])),
        "ssr2obs" => std::process::exit(ssr2obs::run(&args[2..])),
        "ssr2osr" => std::process::exit(ssr2osr::run(&args[2..])),
        "--version" | "-v" => {
            eprintln!("mrtk-rs (mrtklib rust evolution) v0.1.0");
        }
        _ => {
            eprintln!("mrtk: unknown command '{}'", args[1]);
            std::process::exit(1);
        }
    }
}

/// fidelity: rnx2rtkp `-sys` parser. The mask uses upstream SYS bits
/// (GLONASS=0x04); rnx2rtkp has no SBAS `S` letter. Commas must be single
/// separators, although a trailing comma is accepted exactly as upstream's
/// pointer loop.
fn parse_navsys_mask(arg: &str) -> Result<i32, String> {
    let bytes = arg.as_bytes();
    let mut mask = 0i32;
    let mut i = 0usize;
    while i < bytes.len() {
        let bit = match bytes[i] {
            b'G' => 0x01,
            b'R' => 0x04,
            b'E' => 0x08,
            b'J' => 0x10,
            b'C' => 0x20,
            b'I' => 0x40,
            c => {
                return Err(format!(
                    "unknown navigation system '{}' in -sys {}",
                    c as char, arg
                ))
            }
        };
        mask |= bit;
        if i + 1 < bytes.len() && bytes[i + 1] != b',' {
            return Err(format!(
                "-sys {}: one letter per system, separated by commas",
                arg
            ));
        }
        if i + 1 >= bytes.len() {
            break;
        }
        i += 2;
    }
    Ok(mask)
}

fn union_navsys_override(current: Option<i32>, mask: i32) -> Option<i32> {
    Some(current.unwrap_or(0) | mask)
}

/// fidelity: rnx2rtkp mrtk_post — arg parsing, layered -k conf loading, then postpos
fn post(args: &[String]) -> i32 {
    // cli overrides start from prcopt_default-as-loaded-after-conf; the upstream
    // sequence is: hardcoded cli defaults → conf files → explicit flags. we mirror
    // by tracking explicit overrides separately where they differ in type.
    let mut outfile = String::new();
    let mut ts = mrtk_core::time::Gtime::default();
    let mut te = mrtk_core::time::Gtime::default();
    let mut tint = 0.0f64;
    let mut infile: Vec<String> = Vec::new();
    let mut confs: Vec<String> = Vec::new();
    // explicit cli overrides — fidelity: applied after conf loading in upstream order
    let mut mode: Option<i32> = None;
    let mut nf: Option<i32> = None;
    let mut navsys: Option<i32> = None;
    let mut elmin: Option<f64> = None;
    let mut sstat: Option<i32> = None;
    let mut thresar0: Option<f64> = None;
    let mut sep: Option<String> = None;
    let mut timeu: Option<i32> = None;
    let mut soltype: Option<i32> = None;
    let mut modear: Option<i32> = None;
    let mut timef: Option<i32> = None;
    let mut times: Option<i32> = None;
    let mut posf: Option<i32> = None;
    let mut degf: Option<i32> = None;
    let mut base_override: Option<[f64; 3]> = None;
    let mut l6mrg: Option<i32> = None;
    let mut ign_chierr = false;
    let mut staname: Option<String> = None;
    let mut trace_level: i32 = 0;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "-o" => {
                outfile = args.get(i + 1).cloned().unwrap_or_default();
                i += 1;
            }
            "-ts" => {
                let d: Vec<f64> = args[i + 1]
                    .split('/')
                    .filter_map(|s| s.parse().ok())
                    .collect();
                let t: Vec<f64> = args[i + 2]
                    .split(':')
                    .filter_map(|s| s.parse().ok())
                    .collect();
                ts = epoch2time(&[d[0], d[1], d[2], t[0], t[1], t[2]]);
                i += 2;
            }
            "-te" => {
                let d: Vec<f64> = args[i + 1]
                    .split('/')
                    .filter_map(|s| s.parse().ok())
                    .collect();
                let t: Vec<f64> = args[i + 2]
                    .split(':')
                    .filter_map(|s| s.parse().ok())
                    .collect();
                te = epoch2time(&[d[0], d[1], d[2], t[0], t[1], t[2]]);
                i += 2;
            }
            "-ti" => {
                tint = args[i + 1].parse().unwrap_or(0.0);
                i += 1;
            }
            "-k" => {
                confs.push(args.get(i + 1).cloned().unwrap_or_default());
                i += 1;
            }
            "-p" => {
                mode = args.get(i + 1).and_then(|s| s.parse().ok());
                i += 1;
            }
            "-f" | "--freq" => {
                nf = args.get(i + 1).and_then(|s| s.parse().ok());
                i += 1;
            }
            "-sys" => {
                let arg = args.get(i + 1).map(|s| s.as_str()).unwrap_or("");
                match parse_navsys_mask(arg) {
                    /* upstream keeps one local navsys accumulator while scanning
                    argv, so repeated -sys flags union their letters; the final
                    accumulated mask then replaces the config-file systems. */
                    Ok(mask) => navsys = union_navsys_override(navsys, mask),
                    Err(msg) => {
                        eprintln!("error : {msg}");
                        return -1;
                    }
                }
                i += 1;
            }
            "-m" => {
                elmin = args
                    .get(i + 1)
                    .and_then(|s| s.parse::<f64>().ok())
                    .map(|v| v.to_radians());
                i += 1;
            }
            "-x" => {
                trace_level = args
                    .get(i + 1)
                    .and_then(|v| v.parse::<i32>().ok())
                    .unwrap_or(0);
                i += 1;
            }
            "-y" => {
                sstat = args.get(i + 1).and_then(|v| v.parse::<i32>().ok());
                i += 1;
            }
            "-v" => {
                thresar0 = args.get(i + 1).and_then(|v| v.parse::<f64>().ok());
                i += 1;
            }
            "-s" => {
                sep = args.get(i + 1).cloned();
                i += 1;
            }
            "-d" => {
                timeu = args.get(i + 1).and_then(|v| v.parse::<i32>().ok());
                i += 1;
            }
            "-b" => soltype = Some(1),
            "-c" => soltype = Some(2),
            "-i" => modear = Some(2),
            "-h" => modear = Some(3),
            "-t" => timef = Some(1),
            "-u" => times = Some(1), // TIMES_UTC
            "-e" => posf = Some(1),  // SOLF_XYZ
            "-a" => posf = Some(2),  // SOLF_ENU
            "-n" => posf = Some(3),  // SOLF_NMEA
            "-g" => degf = Some(1),
            "-r" => {
                let mut pos = [0.0; 3];
                for (j, item) in pos.iter_mut().enumerate() {
                    *item = args
                        .get(i + 1 + j)
                        .and_then(|v| v.parse::<f64>().ok())
                        .unwrap_or(0.0);
                }
                base_override = Some(pos);
                i += 3;
            }
            "-l" => {
                let mut pos = [0.0; 3];
                for (j, item) in pos.iter_mut().enumerate() {
                    *item = args
                        .get(i + 1 + j)
                        .and_then(|v| v.parse::<f64>().ok())
                        .unwrap_or(0.0);
                }
                pos[0] = pos[0].to_radians();
                pos[1] = pos[1].to_radians();
                base_override = Some(pos2ecef(&pos));
                i += 3;
            }
            "-l6msg" => {
                l6mrg = args.get(i + 1).and_then(|v| v.parse::<i32>().ok());
                i += 1;
            }
            "-ign_chierr" => ign_chierr = true,
            "-sta" => {
                staname = args.get(i + 1).cloned();
                i += 1;
            }
            _ => {
                if !a.starts_with('-') {
                    infile.push(a.to_string());
                }
            }
        }
        i += 1;
    }

    // layered conf loading — fidelity: resetsysopts once, each -k layered in order
    let mut sys = mrtk_opt::legacy::SysOpts::default();
    for c in &confs {
        let text = match std::fs::read_to_string(c) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("error : cannot read config {}: {}", c, e);
                return -1;
            }
        };
        let is_toml = c.ends_with(".toml");
        let mut sweep = None;
        let out = loadopts_str(&text, is_toml, &mut sys, &mut sweep);
        if !out.ok {
            eprintln!("error : invalid config {}", c);
            return -1;
        }
    }
    mrtk_opt::legacy::finalize(&mut sys);
    let mut popt = sys.prcopt.clone();
    let mut solopt = sys.solopt.clone();

    /* fidelity: rnx2rtkp's hardcoded no-config baseline. These assignments are
    overwritten wholesale by getsysopts when any -k file is loaded, so they apply
    only without a config; explicit CLI flags still override them below. */
    if confs.is_empty() {
        popt.mode = 2; // PMODE_KINEMA
        popt.navsys = 0;
        popt.refpos = 1; // POSOPT_SINGLE
        popt.glomodear = 0;
        solopt.timef = 0;
    }

    // explicit flags last
    if let Some(m) = mode {
        popt.mode = m;
    }
    if let Some(f) = nf {
        // fidelity: nf outside 1..NFREQ is a usage error — the message text is
        // part of the CLI contract (utest_nf_reject matches "outside 1..")
        if !(1..=5).contains(&f) {
            eprintln!("error : number of frequencies {} is outside 1..{}", f, 5);
            return -1;
        }
        popt.nf = f;
    }
    if let Some(ns) = navsys {
        popt.navsys = ns;
    }
    /* fidelity: rnx2rtkp falls back to GPS+GLONASS only when the effective
    configuration still has no system mask. */
    if popt.navsys == 0 {
        popt.navsys = 0x01 | 0x04;
    }
    if let Some(el) = elmin {
        popt.elmin = el;
    }
    if let Some(v) = thresar0 {
        popt.thresar[0] = v;
    }
    if let Some(v) = soltype {
        popt.soltype = v;
    }
    if let Some(v) = modear {
        popt.modear = v;
    }
    if let Some(v) = l6mrg {
        popt.l6mrg = v;
    }
    if ign_chierr {
        popt.ign_chierr = 1;
    }
    if let Some(v) = staname {
        popt.staname = v;
    }
    if let Some(pos) = base_override {
        popt.refpos = 0;
        popt.rovpos = 0;
        popt.rb = pos;
        popt.ru = pos;
    }
    if let Some(v) = sep {
        solopt.sep = v;
    }
    if let Some(v) = timeu {
        solopt.timeu = v;
    }
    if let Some(v) = timef {
        solopt.timef = v;
    }
    if let Some(v) = times {
        solopt.times = v;
    }
    if let Some(v) = posf {
        solopt.posf = v;
    }
    if let Some(v) = degf {
        solopt.degf = v;
    }

    if infile.is_empty() {
        eprintln!("error : no input file");
        return -2;
    }
    /* fidelity: rnx2rtkp resolves and validates the correction source before
    mrtk_apply_obsdef. Direct postpos callers may still run broadcast-only PPP;
    this rejection is an application-level configuration gate, exactly as
    upstream. */
    if let Err(msg) = mrtk_opt::correction::resolve_correction(&mut popt) {
        eprintln!("error : {msg}");
        return -2;
    }
    /* fidelity: rnx2rtkp builds the run signal plan after config/CLI overrides.
    An explicit -f is MRTK_OBSDEF_NF_SET; otherwise the pppsig fallback remains
    enabled for non-IGS lanes. */
    let mut obsdef_flags = mrtk_opt::legacy::MRTK_OBSDEF_PPPSIG;
    if nf.is_some() {
        obsdef_flags |= mrtk_opt::legacy::MRTK_OBSDEF_NF_SET;
    }
    for info in mrtk_opt::legacy::apply_obsdef(&mut popt, obsdef_flags) {
        eprintln!("{info}");
    }

    let refs: Vec<&str> = infile.iter().map(|s| s.as_str()).collect();
    if let Some(level) = sstat {
        solopt.sstat = level;
    }
    let ret = if trace_level > 0 {
        /* fidelity: rnx2rtkp — -x writes `<outfile>.trace`; the CLI owns the
        process-global trace context used by NULL-context library traces. */
        let ctx = std::sync::Arc::new(mrtk_core::trace::TraceCtx::default());
        mrtk_core::trace::set_global_ctx(ctx);
        let tracefile = if outfile.is_empty() {
            sys.filopt.trace.clone()
        } else {
            format!("{outfile}.trace")
        };
        mrtk_core::trace::traceopen(None, &tracefile);
        mrtk_core::trace::tracelevel(None, trace_level);
        let r = postpos_with_solopt(
            ts,
            te,
            tint,
            0.0,
            &popt,
            &solopt,
            &sys.filopt,
            &refs,
            &outfile,
            "",
            "",
        );
        mrtk_core::trace::traceclose(None);
        r
    } else {
        postpos_with_solopt(
            ts,
            te,
            tint,
            0.0,
            &popt,
            &solopt,
            &sys.filopt,
            &refs,
            &outfile,
            "",
            "",
        )
    };
    ret
}

#[cfg(test)]
mod tests {
    use super::{parse_navsys_mask, union_navsys_override};

    #[test]
    fn navsys_mask_uses_upstream_system_bits() {
        assert_eq!(parse_navsys_mask("G").unwrap(), 0x01);
        assert_eq!(parse_navsys_mask("R").unwrap(), 0x04);
        assert_eq!(parse_navsys_mask("G,R,E,C,J,I").unwrap(), 0x7d);
        assert_eq!(
            parse_navsys_mask("S").unwrap_err(),
            "unknown navigation system 'S' in -sys S"
        );
    }

    #[test]
    fn repeated_sys_flags_union_like_upstream_argv_scan() {
        let mut navsys = None;
        for arg in ["G", "J"] {
            let mask = parse_navsys_mask(arg).unwrap();
            navsys = union_navsys_override(navsys, mask);
        }
        assert_eq!(navsys, Some(0x01 | 0x10));
    }

    #[test]
    fn navsys_parser_matches_upstream_separator_errors() {
        assert_eq!(
            parse_navsys_mask("GR").unwrap_err(),
            "-sys GR: one letter per system, separated by commas"
        );
        assert_eq!(
            parse_navsys_mask("G,,R").unwrap_err(),
            "unknown navigation system ',' in -sys G,,R"
        );
        assert_eq!(parse_navsys_mask("G,").unwrap(), 0x01);
    }
}
