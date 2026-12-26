//! golden: upstream `igs_ppp` post-processing lane — conventional IGS precise
//! products, GPS+Galileo float PPP, combined forward/backward solution.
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
}

fn load_prcopt(data: &Path) -> (mrtk_opt::types::PrcOpt, mrtk_opt::types::FilOpt) {
    let text = std::fs::read_to_string(fixture_dir().join("rnx2rtkp_ppp.toml"))
        .unwrap()
        .replace("./tests/data/igs", data.to_str().unwrap());
    let mut sys = SysOpts::default();
    let mut sweep = None;
    let out = loadopts_str(&text, true, &mut sys, &mut sweep);
    assert!(out.ok, "config load warnings: {:?}", out.warnings);
    finalize(&mut sys);
    apply_obsdef(&mut sys.prcopt, MRTK_OBSDEF_PPPSIG);
    (sys.prcopt, sys.filopt)
}

#[test]
#[ignore = "two-hour IGS precise-products PPP post matrix; run explicitly in release mode"]
fn post_igs_precise_ppp_matches_upstream_behavioral_gates() {
    let data = std::env::temp_dir().join(format!("mrtk_igs_ppp_data_{}", std::process::id()));
    extract_upstream_archive(&data);
    let (popt, fopt) = load_prcopt(&data);
    let input = [
        data.join("30340210.26o"),
        data.join("BRDC00IGS_2026021_GE.rnx"),
        data.join("COD0MGXFIN_2026021_05M_ORB.SP3"),
        data.join("COD0MGXFIN_2026021_30S_CLK.CLK"),
    ];
    let input: Vec<&str> = input.iter().map(|p| p.to_str().unwrap()).collect();
    let out_path =
        std::env::temp_dir().join(format!("mrtk_post_igs_ppp_{}.pos", std::process::id()));
    let _ = std::fs::remove_file(&out_path);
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
    assert_eq!(stat, 0, "postpos returned {stat}");

    let data_lines = |path: &Path| {
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        data_lines(&out_path),
        data_lines(&fixture_dir().join("upstream_igs_ppp.pos")),
        "solution data rows differ from upstream oracle"
    );
    let got = read_pos(&out_path);
    let want_rows = read_pos(&fixture_dir().join("upstream_igs_ppp.pos"));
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
        "rows got/want={}/{} matched={matched} missing={missing} qmis={qmis} nsmis={nsmis} rms={rms:.6} max={maxerr:.6}",
        got.len(),
        want_rows.len()
    );
    assert_eq!(missing, 0, "missing oracle epochs");
    assert!(matched >= 200, "matched oracle epochs {matched}");
    assert_eq!(qmis, 0, "solution-quality sequence mismatches");
    assert_eq!(nsmis, 0, "satellite-count sequence mismatches");
    assert!(rms < 0.01, "skip-30 3D RMS {rms}");
}

fn load_prcopt_snrmask(data: &Path) -> (mrtk_opt::types::PrcOpt, mrtk_opt::types::FilOpt) {
    let text = std::fs::read_to_string(fixture_dir().join("rnx2rtkp_ppp.toml"))
        .unwrap()
        .replace("./tests/data/igs", data.to_str().unwrap());
    let mask = r#"
[positioning.snr_mask]
rover_enabled = true
base_enabled = false
L1 = [35, 35, 35, 35, 35, 35, 35, 35, 35]
L2 = [35, 35, 35, 35, 35, 35, 35, 35, 35]
L5 = [35, 35, 35, 35, 35, 35, 35, 35, 35]

[positioning.corrections]
"#;
    let text = text.replace("[positioning.corrections]\n", mask);
    let mut sys = SysOpts::default();
    let mut sweep = None;
    let out = loadopts_str(&text, true, &mut sys, &mut sweep);
    assert!(out.ok, "config load warnings: {:?}", out.warnings);
    finalize(&mut sys);
    apply_obsdef(&mut sys.prcopt, MRTK_OBSDEF_PPPSIG);
    (sys.prcopt, sys.filopt)
}

#[test]
#[ignore = "two-hour IGS precise-products PPP SNR-mask oracle; run explicitly in release mode"]
fn post_igs_precise_ppp_snrmask_matches_upstream_oracle() {
    /* oracle evidence: upstream b9bf `mrtk post` with a flat 35 dB-Hz rover
    mask. G10/G16-class measurements have healthy L1 C/N0 but semicodeless
    L2W below threshold, so upstream's SPP seed rejects the whole satellite
    before PPP can use the high-SNR L5 fallback. This makes the lane sensitive
    to the upstream ordering `pntpos SNR gate -> ssat.vs -> PPP corr_meas`. */
    let data = std::env::temp_dir().join(format!("mrtk_igs_ppp_snr_data_{}", std::process::id()));
    extract_upstream_archive(&data);
    let (popt, fopt) = load_prcopt_snrmask(&data);
    let input = [
        data.join("30340210.26o"),
        data.join("BRDC00IGS_2026021_GE.rnx"),
        data.join("COD0MGXFIN_2026021_05M_ORB.SP3"),
        data.join("COD0MGXFIN_2026021_30S_CLK.CLK"),
    ];
    let input: Vec<&str> = input.iter().map(|p| p.to_str().unwrap()).collect();
    let out_path = std::env::temp_dir().join(format!(
        "mrtk_post_igs_ppp_snrmask_{}.pos",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&out_path);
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
    assert_eq!(stat, 0, "postpos returned {stat}");

    let data_lines = |path: &Path| {
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        data_lines(&out_path),
        data_lines(&fixture_dir().join("upstream_igs_ppp_snrmask.pos")),
        "SNR-masked PPP solution data rows differ from upstream oracle"
    );
    let got = read_pos(&out_path);
    assert_eq!(got.len(), 241, "SNR-masked oracle row count");
    assert!(
        got.iter().any(|r| r.ns <= 10),
        "flat 35 dB-Hz mask did not exercise upstream satellite rejection"
    );
}

/// Build the upstream #135 discriminator: remove every GPS L2 observation
/// field while keeping the L5 fields and the original RINEX header layout.
/// RINEX 3 observations are fixed-width 16-byte fields after the satellite id.
fn write_gps_nol2_variant(src: &Path, dst: &Path) {
    let mut out = Vec::new();
    for line in std::fs::read(src).unwrap().split_inclusive(|&b| b == b'\n') {
        if line.len() > 100 && line[0] == b'G' && line[1].is_ascii_digit() {
            let mut row = line.to_vec();
            let content_len = row.len() - usize::from(row.ends_with(b"\n"));
            for field in 4..12 {
                let start = 3 + field * 16;
                let end = (start + 16).min(content_len);
                if start < end {
                    row[start..end].fill(b' ');
                }
            }
            out.extend_from_slice(&row);
        } else {
            out.extend_from_slice(line);
        }
    }
    std::fs::write(dst, out).unwrap();
}

#[test]
#[ignore = "two-hour IGS precise-products PPP L5 fallback oracle; run explicitly in release mode"]
fn post_igs_precise_ppp_iflc_l5_fallback_matches_upstream_oracle() {
    /* oracle evidence: upstream b9bf `mrtk post` over the archived IGS fixture
    with all GPS L2 observation fields blanked. Upstream iflc_freq2_idx then
    selects the first computable higher slot (L5 here) for CORR_IGS instead of
    dropping the satellite in the SPP seed; first-epoch ns is 9 rather than 5. */
    let data = std::env::temp_dir().join(format!("mrtk_igs_ppp_l5fb_data_{}", std::process::id()));
    extract_upstream_archive(&data);
    let obs = data.join("30340210_nol2.26o");
    write_gps_nol2_variant(&data.join("30340210.26o"), &obs);
    let (popt, fopt) = load_prcopt(&data);
    let input = [
        obs,
        data.join("BRDC00IGS_2026021_GE.rnx"),
        data.join("COD0MGXFIN_2026021_05M_ORB.SP3"),
        data.join("COD0MGXFIN_2026021_30S_CLK.CLK"),
    ];
    let input: Vec<&str> = input.iter().map(|p| p.to_str().unwrap()).collect();
    let out_path =
        std::env::temp_dir().join(format!("mrtk_post_igs_ppp_l5fb_{}.pos", std::process::id()));
    let _ = std::fs::remove_file(&out_path);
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
    assert_eq!(stat, 0, "postpos returned {stat}");

    let data_lines = |path: &Path| {
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        data_lines(&out_path),
        data_lines(&fixture_dir().join("upstream_igs_ppp_iflc_l5fallback.pos")),
        "L5-fallback PPP solution data rows differ from upstream oracle"
    );
    let got = read_pos(&out_path);
    assert_eq!(got.len(), 241, "L5-fallback oracle row count");
    assert_eq!(
        got[0].ns, 9,
        "upstream fallback admits GPS L5-only satellites"
    );
}
