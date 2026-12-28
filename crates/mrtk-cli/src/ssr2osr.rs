//! `mrtk ssr2osr` — fidelity: apps/ssr2osr/ssr2osr.c.

use mrtk_core::time::epoch2time;
use mrtk_opt::conf::loadopts_str;
use mrtk_post::postpos::postpos_with_solopt;

fn parse_time(date: &str, time: &str) -> mrtk_core::time::Gtime {
    let d: Vec<f64> = date.split('/').filter_map(|s| s.parse().ok()).collect();
    let t: Vec<f64> = time.split(':').filter_map(|s| s.parse().ok()).collect();
    epoch2time(&[d[0], d[1], d[2], t[0], t[1], t[2]])
}

pub fn run(args: &[String]) -> i32 {
    let mut outfile = String::new();
    let mut ts = mrtk_core::time::Gtime::default();
    let mut te = mrtk_core::time::Gtime::default();
    let mut tint = 1.0;
    let mut infile: Vec<String> = Vec::new();
    let mut confs: Vec<String> = Vec::new();
    let mut trace_level = 0;

    let mut i = 0;
    while i < args.len() {
        let a = match args[i].as_str() {
            "--config" => "-k",
            "--output" => "-o",
            "--start" => "-ts",
            "--end" => "-te",
            "--interval" => "-ti",
            "--trace" => "-x",
            other => other,
        };
        match a {
            "-o" => {
                outfile = args.get(i + 1).cloned().unwrap_or_default();
                i += 1;
            }
            "-ts" => {
                ts = parse_time(&args[i + 1], &args[i + 2]);
                i += 2;
            }
            "-te" => {
                te = parse_time(&args[i + 1], &args[i + 2]);
                i += 2;
            }
            "-ti" => {
                tint = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(0.0);
                i += 1;
            }
            "-k" => {
                confs.push(args.get(i + 1).cloned().unwrap_or_default());
                i += 1;
            }
            "-x" => {
                trace_level = args
                    .get(i + 1)
                    .and_then(|v| v.parse::<i32>().ok())
                    .unwrap_or(0);
                i += 1;
            }
            "-h" | "--help" => {
                eprintln!("usage: mrtk ssr2osr [OPTIONS] FILE...");
                return 0;
            }
            _ => {
                if !a.starts_with('-') {
                    infile.push(args[i].clone());
                }
            }
        }
        i += 1;
    }

    let mut sys = mrtk_opt::legacy::SysOpts::default();
    for c in &confs {
        sys = mrtk_opt::legacy::SysOpts::default();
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

    /* fidelity: ssr2osr.c hardcoded application defaults. As upstream, these
    only survive when no configuration file rewrote the complete option set. */
    if confs.is_empty() {
        popt.mode = 10;
        popt.navsys = 0x01 | 0x10;
        popt.refpos = 1;
        popt.glomodear = 1;
        solopt.timef = 0;
    }

    for info in mrtk_opt::legacy::apply_obsdef(&mut popt, 0) {
        eprintln!("{info}");
    }

    if infile.is_empty() {
        eprintln!("error : no input file");
        return -2;
    }
    if outfile.is_empty() {
        eprintln!("error : ssr2osr stdout output is not implemented; use -o");
        return -2;
    }
    let refs: Vec<&str> = infile.iter().map(|s| s.as_str()).collect();
    if trace_level > 0 {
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
    }
}
