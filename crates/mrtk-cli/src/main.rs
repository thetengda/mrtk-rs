//! mrtk unified CLI — fidelity: apps/mrtk/mrtk_main.c + apps/rnx2rtkp/rnx2rtkp.c.
//! current scope: only the `post` subcommand is exposed. It drives the
//! mrtk-post pipeline for the implemented single/relative/PPP families with
//! conf-file option loading. `run`, `relay`, `convert`, `ssr2obs`, `ssr2osr`,
//! `bias`, `dump`, `cssr2rtcm3`, `l6extract`, and `sim` are not implemented.

use mrtk_core::time::epoch2time;
use mrtk_opt::conf::loadopts_str;
use mrtk_post::postpos::postpos_with_solopt;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: mrtk [COMMAND] [OPTIONS]  (implemented: post only)");
        std::process::exit(1);
    }
    match args[1].as_str() {
        "post" => std::process::exit(post(&args[2..])),
        "--version" | "-v" => {
            eprintln!("mrtk-rs (mrtklib rust evolution) v0.1.0");
        }
        _ => {
            eprintln!("mrtk: unknown command '{}'", args[1]);
            std::process::exit(1);
        }
    }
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
            "-f" => {
                nf = args.get(i + 1).and_then(|s| s.parse().ok());
                i += 1;
            }
            "-sys" => {
                // fidelity: one letter per system, commas as separators
                let mut mask = 0i32;
                for c in args.get(i + 1).map(|s| s.as_str()).unwrap_or("").chars() {
                    match c {
                        'G' => mask |= 0x01,
                        'R' => mask |= 0x02,
                        'S' => mask |= 0x04,
                        'E' => mask |= 0x08,
                        'J' => mask |= 0x10,
                        'C' => mask |= 0x20,
                        'I' => mask |= 0x40,
                        ',' => {}
                        _ => {
                            eprintln!("error : unknown navigation system '{}'", c);
                            return -1;
                        }
                    }
                }
                navsys = Some(mask);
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
            "-s" | "-d" | "-v" => {
                i += 1; // accepted but not applied yet; see the comment below
            }
            "-b" | "-c" | "-i" | "-h" | "-t" | "-u" | "-e" | "-a" | "-n" | "-g" | "-ign_chierr" => {
                // Accepted for command-line compatibility but intentionally not
                // applied yet. Do not read this as upstream feature parity.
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

    if infile.is_empty() {
        eprintln!("error : no input files");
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
