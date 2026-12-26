//! golden: upstream `igs_pppar_ge`/`igs_pppar_gps` post-processing lanes —
//! conventional IGS precise products plus Bias-SINEX OSB, uncombined PPP-AR.
//! Ignored by default because the two-hour precise-products filter is expensive.

use flate2::read::GzDecoder;
use mrtk_opt::conf::loadopts_str;
use mrtk_opt::legacy::{apply_obsdef, finalize, SysOpts, MRTK_OBSDEF_PPPSIG};
use mrtk_post::postpos::postpos;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone)]
struct PosRow {
    key: String,
    lat: f64,
    lon: f64,
    h: f64,
    q: i32,
    ns: i32,
}

fn read_pos(path: &Path) -> Vec<PosRow> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
        .filter_map(|l| {
            let p: Vec<&str> = l.split_whitespace().collect();
            (p.len() >= 7).then(|| PosRow {
                key: format!("{} {}", p[0], p[1]),
                lat: p[2].parse().unwrap_or(f64::NAN),
                lon: p[3].parse().unwrap_or(f64::NAN),
                h: p[4].parse().unwrap_or(f64::NAN),
                q: p[5].parse().unwrap_or(0),
                ns: p[6].parse().unwrap_or(0),
            })
        })
        .filter(|r| r.lat.is_finite())
        .collect()
}

fn llh2ecef(lat: f64, lon: f64, h: f64) -> [f64; 3] {
    let a = 6378137.0f64;
    let f = 1.0 / 298.257223563;
    let e2 = f * (2.0 - f);
    let (sl, cl) = (lat.sin(), lat.cos());
    let n = a / (1.0 - e2 * sl * sl).sqrt();
    [
        (n + h) * cl * lon.cos(),
        (n + h) * cl * lon.sin(),
        (n * (1.0 - e2) + h) * sl,
    ]
}

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/igs")
}

fn octal(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .take_while(|&&b| b != 0 && b != b' ')
        .fold(0usize, |v, b| v * 8 + usize::from(b - b'0'))
}

/// Extract the upstream igs_testdata.tar.gz fixture without relying on a
/// system tar binary. The archive contains only simple regular-file entries
/// for the names used here; Apple metadata and pax headers are skipped.
fn extract_upstream_archive(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    let gz = std::fs::read(fixture_dir().join("igs_testdata.tar.gz")).unwrap();
    let mut tar = Vec::new();
    GzDecoder::new(&gz[..]).read_to_end(&mut tar).unwrap();
    let wanted = [
        "30340210.26o",
        "BRDC00IGS_2026021_GE.rnx",
        "COD0MGXFIN_2026021_05M_ORB.SP3",
        "COD0MGXFIN_2026021_30S_CLK.CLK",
        "COD0MGXFIN_2026021_01D_OSB.BIA",
        "igs20_trim.atx",
        "93034.26.pos",
    ];
    let mut off = 0usize;
    while off + 512 <= tar.len() {
        let head = &tar[off..off + 512];
        if head.iter().all(|&b| b == 0) {
            break;
        }
        let size = octal(&head[124..136]);
        let dataoff = off + 512;
        let typeflag = head[156];
        let name_end = head[..100].iter().position(|&b| b == 0).unwrap_or(100);
        let name = std::str::from_utf8(&head[..name_end]).unwrap_or("");
        if (typeflag == b'0' || typeflag == 0) && wanted.contains(&name) {
            std::fs::write(dir.join(name), &tar[dataoff..dataoff + size]).unwrap();
        }
        off = dataoff + size.div_ceil(512) * 512;
    }
    for name in wanted {
        assert!(dir.join(name).exists(), "archive member {name} missing");
    }
    /* receiver-OSB regression fixture is permanently tracked beside the
    archive upstream rather than inside igs_testdata.tar.gz. */
    std::fs::copy(
        fixture_dir().join("COD0MGXFIN_2026021_01D_OSB_recvbias.BIA"),
        dir.join("COD0MGXFIN_2026021_01D_OSB_recvbias.BIA"),
    )
    .unwrap();
    /* cqbias regression (#483): remove every Galileo combined-signal X OSB
    from the product so exact-code lookup misses and the reference/pilot-code
    fallback is the only correction path. */
    let bia = std::fs::read(dir.join("COD0MGXFIN_2026021_01D_OSB.BIA")).unwrap();
    let mut cqbias = Vec::new();
    let lines: Vec<&[u8]> = bia.split(|&b| b == b'\n').collect();
    for (i, line) in lines.iter().enumerate() {
        if i + 1 == lines.len() && line.is_empty() {
            continue;
        }
        let fields: Vec<&[u8]> = line
            .split(|&b| b == b' ')
            .filter(|f| !f.is_empty())
            .collect();
        if !(fields.len() >= 4
            && fields[0] == b"OSB"
            && fields[1].starts_with(b"E")
            && fields[3].ends_with(b"X"))
        {
            cqbias.extend_from_slice(line);
            cqbias.push(b'\n');
        }
    }
    std::fs::write(dir.join("COD0MGXFIN_2026021_01D_OSB_cqbias.BIA"), cqbias).unwrap();
}

fn shift_freq(system: char, band: char) -> f64 {
    match (system, band) {
        ('G', '1') | ('E', '1') | ('J', '1') => 1575.42e6,
        ('G', '2') | ('J', '2') => 1227.60e6,
        ('G', '5') | ('E', '5') | ('J', '5') => 1176.45e6,
        ('E', '6') | ('J', '6') => 1278.75e6,
        ('E', '7') => 1207.14e6,
        ('E', '8') => 1191.795e6,
        _ => panic!("no carrier frequency for {system} {band}"),
    }
}

/// shift one RINEX 3 satellite record. fidelity: upstream
/// scripts/tests/shift_rinex_obs.py — code shifts in metres, phase in cycles,
/// blank/zero observations stay missing.
fn shift_record(line: &str, codes: &[String], system: char, offset: f64, iono: f64) -> String {
    let width = 3 + 16 * codes.len();
    let mut body = line.trim_end_matches(['\r', '\n']).as_bytes().to_vec();
    body.resize(width, b' ');
    let mut out = body[..3].to_vec();
    for (k, code) in codes.iter().enumerate() {
        let start = 3 + 16 * k;
        let field = &body[start..start + 16];
        let mut value = field[..14].to_vec();
        let text = std::str::from_utf8(&value).unwrap().trim();
        if matches!(code.as_bytes()[0], b'C' | b'L') && !text.is_empty() {
            let raw: f64 = text.parse().unwrap();
            if raw != 0.0 {
                let band = code.as_bytes()[1] as char;
                let freq = shift_freq(system, band);
                let delay = iono * (shift_freq(system, '1') / freq).powi(2);
                let shift = if code.as_bytes()[0] == b'C' {
                    offset + delay
                } else {
                    (offset - delay) * freq / 299792458.0
                };
                value = format!("{:14.3}", raw + shift).into_bytes();
            }
        }
        out.extend_from_slice(&value);
        out.extend_from_slice(&field[14..16]);
    }
    format!("{}\n", String::from_utf8(out).unwrap().trim_end())
}

fn rinex_epoch_time(line: &str) -> mrtk_core::time::Gtime {
    let f: Vec<&str> = line[1..].split_whitespace().collect();
    mrtk_core::time::epoch2time(&[
        f[0].parse().unwrap(),
        f[1].parse().unwrap(),
        f[2].parse().unwrap(),
        f[3].parse().unwrap(),
        f[4].parse().unwrap(),
        f[5].parse().unwrap(),
    ])
}

/// write a shifted copy of the extracted rover RINEX. fidelity: upstream
/// shift_rinex_obs.py main loop, including SYS / # / OBS TYPES continuation lines.
fn shift_rinex_obs(input: &Path, output: &Path, systems: &str, offset: f64, iono_rate: f64) {
    let text = std::fs::read_to_string(input).unwrap();
    let mut types: std::collections::HashMap<char, Vec<String>> = std::collections::HashMap::new();
    let mut cur = '\0';
    let mut header = true;
    let mut shifted = 0usize;
    let mut out = String::new();
    let mut t0 = None;
    let mut tt = 0.0;
    for line in text.split_inclusive('\n') {
        if header {
            if line.contains("SYS / # / OBS TYPES") {
                if line.as_bytes()[0] != b' ' {
                    cur = line.as_bytes()[0] as char;
                    types.insert(cur, Vec::new());
                }
                types
                    .get_mut(&cur)
                    .unwrap()
                    .extend(line[7..60].split_whitespace().map(str::to_owned));
            }
            header = !line.contains("END OF HEADER");
            out.push_str(line);
            continue;
        }
        if line.starts_with('>') {
            let time = rinex_epoch_time(line);
            if t0.is_none() {
                t0 = Some(time);
            }
            tt = time.timediff(&t0.unwrap());
        }
        let system = line.as_bytes()[0] as char;
        if !systems.contains(system) {
            out.push_str(line);
            continue;
        }
        out.push_str(&shift_record(
            line,
            &types[&system],
            system,
            offset,
            iono_rate * tt,
        ));
        shifted += 1;
    }
    assert!(
        shifted > 0,
        "no {systems} observation in {}",
        input.display()
    );
    std::fs::write(output, out).unwrap();
}

fn load_prcopt(
    data: &Path,
    configs: &[&str],
) -> (mrtk_opt::types::PrcOpt, mrtk_opt::types::FilOpt) {
    let mut sys = SysOpts::default();
    for config in configs {
        let text = std::fs::read_to_string(fixture_dir().join(config))
            .unwrap()
            .replace("./tests/data/igs", data.to_str().unwrap());
        let mut sweep = None;
        let out = loadopts_str(&text, true, &mut sys, &mut sweep);
        assert!(out.ok, "config load warnings: {:?}", out.warnings);
    }
    finalize(&mut sys);
    apply_obsdef(&mut sys.prcopt, MRTK_OBSDEF_PPPSIG);
    (sys.prcopt, sys.filopt)
}

fn run_lane(configs: &[&str], oracle: &str, tag: &str, exact_data_rows: bool) {
    run_lane_with_input(
        configs,
        oracle,
        tag,
        "30340210.26o",
        0.0,
        if exact_data_rows { 0 } else { 1 },
        false,
    );
}

fn run_lane_with_input(
    configs: &[&str],
    oracle: &str,
    tag: &str,
    input_obs: &str,
    tint: f64,
    max_bytediffs: usize,
    open_end: bool,
) {
    let data = std::env::temp_dir().join(format!(
        "mrtk_igs_pppar_data_{}_{}",
        tag,
        std::process::id()
    ));
    extract_upstream_archive(&data);
    let (popt, fopt) = load_prcopt(&data, configs);
    let input = [
        data.join(input_obs),
        data.join("BRDC00IGS_2026021_GE.rnx"),
        data.join("COD0MGXFIN_2026021_05M_ORB.SP3"),
        data.join("COD0MGXFIN_2026021_30S_CLK.CLK"),
    ];
    let input: Vec<&str> = input.iter().map(|p| p.to_str().unwrap()).collect();
    let out_path = std::env::temp_dir().join(format!(
        "mrtk_post_igs_pppar_{}_{}.pos",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_file(&out_path);
    let trace_path = format!("{}.trace", out_path.display());
    let capture_trace = matches!(tag, "cqbias" | "ti120");
    if capture_trace {
        let ctx = std::sync::Arc::new(mrtk_core::trace::TraceCtx::default());
        mrtk_core::trace::set_global_ctx(ctx);
        mrtk_core::trace::traceopen(None, &trace_path);
        mrtk_core::trace::tracelevel(None, 2);
    }
    let ts = mrtk_core::time::epoch2time(&[2026.0, 1.0, 21.0, 0.0, 0.0, 0.0]);
    let te = if open_end {
        mrtk_core::time::Gtime::default()
    } else {
        mrtk_core::time::epoch2time(&[2026.0, 1.0, 21.0, 2.0, 0.0, 0.0])
    };
    let stat = postpos(
        ts,
        te,
        tint,
        0.0,
        &popt,
        &fopt,
        &input,
        out_path.to_str().unwrap(),
        "",
        "",
    );
    if capture_trace {
        mrtk_core::trace::traceclose(None);
    }
    assert_eq!(stat, 0, "postpos returned {stat}");
    if capture_trace {
        let trace = std::fs::read_to_string(&trace_path).unwrap();
        if tag == "cqbias" {
            let warnings = trace
                .lines()
                .filter(|line| line.starts_with("warning : Bias-SINEX has no "))
                .count();
            assert_eq!(
                warnings, 36,
                "cqbias fallback warning count differs from upstream"
            );
            assert!(trace.contains(
                "warning : Bias-SINEX has no phase bias L1X for E04, the bias of L1C is used"
            ));
            assert!(trace.contains(
                "warning : Bias-SINEX has no code bias C5X for E04, the bias of C5Q is used"
            ));
        }
        if tag == "ti120" {
            let slips: Vec<&str> = trace
                .lines()
                .filter_map(|line| {
                    line.strip_prefix("detslip_gf: slip detected ")
                        .and_then(|rest| rest.split_whitespace().next())
                })
                .collect();
            assert_eq!(
                slips,
                [
                    "G10", "G25", "G28", "G29", "G31", "G32", "E04", "E05", "E06", "E09", "E23",
                    "E31", "G10", "G10", "G03", "G16", "G03", "G03", "G03", "G03", "G03", "G18",
                    "G18", "G27", "G04",
                ],
                "ti120 geometry-free slip sequence differs from upstream"
            );
        }
    }

    let data_lines = |path: &Path| {
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let got_lines = data_lines(&out_path);
    let oracle_lines = data_lines(&fixture_dir().join(oracle));
    let bytediffs = got_lines
        .iter()
        .zip(oracle_lines.iter())
        .filter(|(g, w)| g != w)
        .count();
    if max_bytediffs == 0 {
        assert_eq!(
            got_lines, oracle_lines,
            "solution data rows differ from upstream oracle"
        );
    } else {
        /* documented residuals are regression ceilings, not claims of byte-level
        upstream parity: one 0.1 mm row for GPS-only semicodeless, and the
        sub-millimetre ti120 tail documented in ledger. */
        assert!(
            bytediffs <= max_bytediffs,
            "{tag} byte-difference count regressed: {bytediffs} > {max_bytediffs}"
        );
    }
    let got = read_pos(&out_path);
    let want_rows = read_pos(&fixture_dir().join(oracle));
    let want: std::collections::BTreeMap<_, _> =
        want_rows.iter().map(|r| (r.key.clone(), r)).collect();
    let mut se = 0.0;
    let mut n = 0usize;
    let mut matched = 0usize;
    let mut qmis = 0usize;
    let mut nsmis = 0usize;
    let mut maxerr = 0.0f64;
    for g in &got {
        let Some(w) = want.get(&g.key).copied() else {
            continue;
        };
        matched += 1;
        qmis += usize::from(g.q != w.q);
        nsmis += usize::from(g.ns != w.ns);
        if matched <= 30 {
            continue;
        }
        let ge = llh2ecef(g.lat.to_radians(), g.lon.to_radians(), g.h);
        let we = llh2ecef(w.lat.to_radians(), w.lon.to_radians(), w.h);
        let e2 = (ge[0] - we[0]).powi(2) + (ge[1] - we[1]).powi(2) + (ge[2] - we[2]).powi(2);
        se += e2;
        n += 1;
        maxerr = maxerr.max(e2.sqrt());
    }
    let missing = want_rows.len().saturating_sub(got.len());
    let rms = if n > 0 {
        (se / n as f64).sqrt()
    } else {
        f64::INFINITY
    };
    eprintln!(
        "rows got/want={}/{} matched={matched} missing={missing} qmis={qmis} nsmis={nsmis} bytediffs={bytediffs} rms={rms:.6} max={maxerr:.6}",
        got.len(),
        want_rows.len()
    );
    assert_eq!(missing, 0, "missing oracle epochs");
    assert_eq!(matched, want_rows.len(), "matched oracle epochs {matched}");
    assert_eq!(qmis, 0, "solution-quality sequence mismatches");
    assert_eq!(nsmis, 0, "satellite-count sequence mismatches");
    assert!(rms < 0.01, "skip-30 3D RMS {rms}");
}

fn run_missing_unbias_lane() {
    let data = std::env::temp_dir().join(format!(
        "mrtk_igs_pppar_data_missing_{}",
        std::process::id()
    ));
    extract_upstream_archive(&data);
    let (popt, fopt) = load_prcopt(
        &data,
        &[
            "rnx2rtkp_igspppar_gps.toml",
            "rnx2rtkp_igspppar_unbias.toml",
            "igs_3034_antenna.toml",
        ],
    );
    assert!(
        popt.unbias != 0,
        "overlay did not enable drop_uncorrected_code"
    );
    let input = [
        data.join("30340210.26o"),
        data.join("BRDC00IGS_2026021_GE.rnx"),
        data.join("COD0MGXFIN_2026021_05M_ORB.SP3"),
        data.join("COD0MGXFIN_2026021_30S_CLK.CLK"),
    ];
    let input: Vec<&str> = input.iter().map(|p| p.to_str().unwrap()).collect();
    let out_path = std::env::temp_dir().join(format!(
        "mrtk_post_igs_pppar_missing_{}.pos",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&out_path);
    let ctx = std::sync::Arc::new(mrtk_core::trace::TraceCtx::default());
    mrtk_core::trace::set_global_ctx(ctx);
    mrtk_core::trace::traceopen(None, &format!("{}.trace", out_path.display()));
    mrtk_core::trace::tracelevel(None, 4);
    let ts = mrtk_core::time::epoch2time(&[2026.0, 1.0, 21.0, 0.0, 0.0, 0.0]);
    let te = mrtk_core::time::epoch2time(&[2026.0, 1.0, 21.0, 2.0, 0.0, 0.0]);
    let stat = postpos(
        ts,
        te,
        0.0,
        0.0,
        &popt,
        &fopt,
        &input,
        out_path.to_str().unwrap(),
        "",
        "",
    );
    mrtk_core::trace::traceclose(None);
    assert_eq!(stat, 0, "empty rejected session must succeed like upstream");
    let text = std::fs::read_to_string(&out_path).unwrap();
    assert!(
        text.lines()
            .all(|l| l.starts_with('%') || l.trim().is_empty()),
        "unbias missing coverage emitted a solution row"
    );
    let trace = std::fs::read_to_string(format!("{}.trace", out_path.display())).unwrap();
    assert!(
        trace.contains("receiver code bias does not exist"),
        "receiver-bias rejection missing from trace"
    );
    /* documented residual: upstream also logs satellite-code misses for the
    unused third-band C5X slots because corr_meas prepares all compiled NFREQ
    slots for CORR_IGS. Rust's measurement correction remains demand-driven in
    the used slots, so that trace-only diagnostic is not reproduced yet. */
}

fn run_isb_lane() {
    let data = std::env::temp_dir().join(format!("mrtk_igs_pppar_data_isb_{}", std::process::id()));
    extract_upstream_archive(&data);
    shift_rinex_obs(
        &data.join("30340210.26o"),
        &data.join("igs_pppar_ge_isb.obs"),
        "E",
        50.0,
        0.0,
    );
    run_lane_with_input(
        &["rnx2rtkp_igspppar.toml", "igs_3034_antenna.toml"],
        "upstream_igs_pppar_ge_isb.pos",
        "isb",
        "igs_pppar_ge_isb.obs",
        0.0,
        0,
        false,
    );
}

fn run_ti120_lane() {
    let data =
        std::env::temp_dir().join(format!("mrtk_igs_pppar_data_ti120_{}", std::process::id()));
    extract_upstream_archive(&data);
    shift_rinex_obs(
        &data.join("30340210.26o"),
        &data.join("igs_pppar_ge_ti120.obs"),
        "GE",
        0.0,
        0.001,
    );
    run_lane_with_input(
        &["rnx2rtkp_igspppar.toml", "igs_3034_antenna.toml"],
        "upstream_igs_pppar_ge_ti120.pos",
        "ti120",
        "igs_pppar_ge_ti120.obs",
        120.0,
        25,
        false,
    );
}

fn run_tsonly_lane() {
    run_lane_with_input(
        &["rnx2rtkp_igspppar.toml", "igs_3034_antenna.toml"],
        "upstream_igs_pppar_ge_tsonly.pos",
        "tsonly",
        "30340210.26o",
        0.0,
        0,
        true,
    );
}

#[test]
#[ignore = "two-hour ts-only IGS precise-products PPP-AR oracle; run explicitly in release mode"]
fn post_igs_precise_pppar_tsonly_matches_upstream_oracle() {
    run_tsonly_lane();
}

#[test]
#[ignore = "two-hour IGS precise-products PPP-AR post matrix; run explicitly in release mode"]
fn post_igs_precise_pppar_matches_upstream_oracles() {
    run_lane(
        &["rnx2rtkp_igspppar.toml", "igs_3034_antenna.toml"],
        "upstream_igs_pppar_ge.pos",
        "ge",
        true,
    );
    run_lane(
        &[
            "rnx2rtkp_igspppar_gps.toml",
            "igs_pppar_semicodeless.toml",
            "igs_3034_antenna.toml",
        ],
        "upstream_igs_pppar_gps.pos",
        "gps",
        false,
    );
    run_lane(
        &[
            "rnx2rtkp_igspppar_gps_recvbias.toml",
            "igs_pppar_semicodeless.toml",
            "igs_3034_antenna.toml",
        ],
        "upstream_igs_pppar_gps_recvbias.pos",
        "recvbias",
        true,
    );
    run_lane(
        &[
            "rnx2rtkp_igspppar_gps_unbias.toml",
            "igs_pppar_semicodeless.toml",
            "igs_3034_antenna.toml",
        ],
        "upstream_igs_pppar_gps_recvbias.pos",
        "unbias",
        true,
    );
    run_lane(
        &[
            "rnx2rtkp_igspppar.toml",
            "rnx2rtkp_igspppar_ge_cqbias.toml",
            "igs_3034_antenna.toml",
        ],
        "upstream_igs_pppar_ge_cqbias.pos",
        "cqbias",
        true,
    );
    run_isb_lane();
    run_ti120_lane();
    run_tsonly_lane();
    run_missing_unbias_lane();
}
