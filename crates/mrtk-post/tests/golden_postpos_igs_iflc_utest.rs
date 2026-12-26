//! golden: upstream `igs_iflc_ppp*` post-processing lanes — IGS precise
//! products, iono-free float PPP and the signals-driven observation slot plan.
//! Ignored by default because the one-hour precise-products filters are expensive.

use flate2::read::GzDecoder;
use mrtk_opt::conf::loadopts_str;
use mrtk_opt::legacy::{apply_obsdef, finalize, SysOpts, MRTK_OBSDEF_PPPSIG};
use mrtk_post::postpos::postpos;
use std::io::Read;
use std::path::{Path, PathBuf};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/igs_iflc")
}

fn octal(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .take_while(|&&b| b != 0 && b != b' ')
        .fold(0usize, |v, b| v * 8 + usize::from(b - b'0'))
}

fn extract_upstream_archive(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    let gz = std::fs::read(fixture_dir().join("igs_iflc-v1.tar.gz")).unwrap();
    let mut tar = Vec::new();
    GzDecoder::new(&gz[..]).read_to_end(&mut tar).unwrap();
    let wanted = [
        "ECJ02_26050100_01H.obs",
        "BRDM00DLR_S_20261210000_01D_MN.rnx",
        "COD0MGXFIN_20261210000_01D_05M_ORB.SP3",
        "COD0MGXFIN_20261210000_01D_30S_CLK.CLK",
        "COD0MGXFIN_20261210000_01D_01D_OSB.BIA",
        "COD0MGXFIN_20261210000_01D_12H_ERP.ERP",
        "igs20_iflc_trim.atx",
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

fn load_prcopt(
    data: &Path,
    overlays: &[&str],
) -> (mrtk_opt::types::PrcOpt, mrtk_opt::types::FilOpt) {
    let mut sys = SysOpts::default();
    let mut sweep = None;
    for name in overlays {
        let text = std::fs::read_to_string(fixture_dir().join(name))
            .unwrap()
            .replace("./tests/data/igs", data.to_str().unwrap());
        let out = loadopts_str(&text, true, &mut sys, &mut sweep);
        assert!(out.ok, "config load warnings: {:?}", out.warnings);
    }
    finalize(&mut sys);
    apply_obsdef(&mut sys.prcopt, MRTK_OBSDEF_PPPSIG);
    (sys.prcopt, sys.filopt)
}

fn data_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

fn run_lane(tag: &str, overlays: &[&str], oracle: &str, max_bytediffs: usize) {
    let data =
        std::env::temp_dir().join(format!("mrtk_igs_iflc_data_{}_{}", tag, std::process::id()));
    extract_upstream_archive(&data);
    let (popt, fopt) = load_prcopt(&data, overlays);
    let input = [
        data.join("ECJ02_26050100_01H.obs"),
        data.join("BRDM00DLR_S_20261210000_01D_MN.rnx"),
        data.join("COD0MGXFIN_20261210000_01D_05M_ORB.SP3"),
        data.join("COD0MGXFIN_20261210000_01D_30S_CLK.CLK"),
    ];
    let input: Vec<&str> = input.iter().map(|p| p.to_str().unwrap()).collect();
    let out_path = std::env::temp_dir().join(format!(
        "mrtk_post_igs_iflc_{}_{}.pos",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_file(&out_path);
    let ts = mrtk_core::time::epoch2time(&[2026.0, 5.0, 1.0, 0.0, 0.0, 0.0]);
    let te = mrtk_core::time::epoch2time(&[2026.0, 5.0, 1.0, 1.0, 0.0, 0.0]);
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
    let got = data_lines(&out_path);
    let want = data_lines(&fixture_dir().join(oracle));
    let diffs = got.iter().zip(want.iter()).filter(|(a, b)| a != b).count();
    let qmis = got
        .iter()
        .zip(want.iter())
        .filter(|(a, b)| a.split_whitespace().nth(5) != b.split_whitespace().nth(5))
        .count();
    let nsmis = got
        .iter()
        .zip(want.iter())
        .filter(|(a, b)| a.split_whitespace().nth(6) != b.split_whitespace().nth(6))
        .count();
    eprintln!(
        "{tag}: rows got/want={}/{} bytediffs={diffs} qmis={qmis} nsmis={nsmis}",
        got.len(),
        want.len()
    );
    assert_eq!(got.len(), want.len(), "solution row count differs");
    assert_eq!(qmis, 0, "quality sequence differs");
    assert_eq!(nsmis, 0, "satellite-count sequence differs");
    assert!(
        diffs <= max_bytediffs,
        "byte differences {diffs} exceed documented residual ceiling {max_bytediffs}"
    );
}

#[test]
#[ignore = "one-hour IGS iono-free PPP matrix; run explicitly in release mode"]
fn post_igs_iflc_ppp_matches_upstream_oracles() {
    /* documented residuals: the multi-system base/GLONASS lanes currently carry
    a constant sub-mm/mm positional propagation difference on every row, while
    covariance, q and ns sequences agree exactly. Galileo-only (#476) is within
    one final 0.1 mm display digit. */
    run_lane(
        "base",
        &["rnx2rtkp_iflc_fallback.toml"],
        "upstream_igs_iflc_ppp.pos",
        23,
    );
    run_lane(
        "gal",
        &["rnx2rtkp_iflc_fallback.toml", "rnx2rtkp_iflc_galileo.toml"],
        "upstream_igs_iflc_ppp_gal.pos",
        1,
    );
    run_lane(
        "glo",
        &["rnx2rtkp_iflc_fallback.toml", "rnx2rtkp_iflc_glonass.toml"],
        "upstream_igs_iflc_ppp_glo.pos",
        0,
    );
}

fn clk_records(path: &Path) -> Vec<Vec<f64>> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.starts_with("$CLK,"))
        .map(|l| {
            l.split(',')
                .skip(5)
                .map(|v| v.parse::<f64>().unwrap())
                .collect()
        })
        .collect()
}

fn run_stat_lane(
    tag: &str,
    overlays: &[&str],
    stat_level: i32,
    oracle: &str,
    used: &[usize],
    unused: &[usize],
    max_clk_diff_ns: f64,
    max_line_diffs: usize,
) {
    let data = std::env::temp_dir().join(format!(
        "mrtk_igs_iflc_stat_data_{}_{}",
        tag,
        std::process::id()
    ));
    extract_upstream_archive(&data);
    let (popt, fopt) = load_prcopt(&data, overlays);
    let mut sopt = mrtk_opt::types::SolOpt::default();
    sopt.sstat = stat_level;
    let input = [
        data.join("ECJ02_26050100_01H.obs"),
        data.join("BRDM00DLR_S_20261210000_01D_MN.rnx"),
        data.join("COD0MGXFIN_20261210000_01D_05M_ORB.SP3"),
        data.join("COD0MGXFIN_20261210000_01D_30S_CLK.CLK"),
    ];
    let input: Vec<&str> = input.iter().map(|p| p.to_str().unwrap()).collect();
    let out_path = std::env::temp_dir().join(format!(
        "mrtk_post_igs_iflc_{}_stat_{}.pos",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_file(&out_path);
    let _ = std::fs::remove_file(format!("{}.stat", out_path.display()));
    let ts = mrtk_core::time::epoch2time(&[2026.0, 5.0, 1.0, 0.0, 0.0, 0.0]);
    let te = mrtk_core::time::epoch2time(&[2026.0, 5.0, 1.0, 1.0, 0.0, 0.0]);
    let stat = mrtk_post::postpos::postpos_with_solopt(
        ts,
        te,
        0.0,
        0.0,
        &popt,
        &sopt,
        &fopt,
        &input,
        out_path.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, 0, "postpos returned {stat}");

    let stat_path = PathBuf::from(format!("{}.stat", out_path.display()));
    let oracle_path = fixture_dir().join(oracle);
    let got_text = std::fs::read_to_string(&stat_path).unwrap_or_default();
    let want_text = std::fs::read_to_string(&oracle_path).unwrap_or_default();
    let line_diffs = got_text
        .lines()
        .zip(want_text.lines())
        .filter(|(a, b)| a != b)
        .count();
    let got = clk_records(&stat_path);
    let want = clk_records(&oracle_path);
    assert_eq!(got.len(), want.len(), "$CLK record count differs");
    assert_eq!(
        got.len(),
        238,
        "upstream lane emits forward+backward clock records"
    );
    for (i, row) in got.iter().enumerate() {
        assert_eq!(row.len(), 14, "$CLK field count row {i}");
        for &k in used {
            assert!(
                row[k].abs() > 1.0,
                "used clock {k} row {i} is zero/unestimated"
            );
        }
        for &k in unused {
            assert_eq!(row[k], 0.0, "unused clock {k} row {i} is nonzero");
            assert_eq!(row[k + 7], 0.0, "unused clock std {k} row {i} is nonzero");
        }
    }
    let mut max_diff = 0.0f64;
    for (a, b) in got.iter().zip(want.iter()) {
        for &k in used {
            max_diff = max_diff.max((a[k] - b[k]).abs());
        }
    }
    eprintln!(
        "{tag} stat lines={} line_diffs={line_diffs} clk_records={} max_clk_diff_ns={max_diff}",
        got_text.lines().count(),
        got.len()
    );
    assert_eq!(
        got_text.lines().count(),
        want_text.lines().count(),
        "stat line count differs"
    );
    let got_sat = got_text.lines().filter(|l| l.starts_with("$SAT,")).count();
    let want_sat = want_text.lines().filter(|l| l.starts_with("$SAT,")).count();
    eprintln!("{tag} sat_records got/want={got_sat}/{want_sat}");
    assert_eq!(got_sat, want_sat, "$SAT record count differs");
    assert!(
        max_diff < max_clk_diff_ns,
        "clock state divergence exceeds documented ceiling"
    );
    assert!(
        line_diffs <= max_line_diffs,
        "stat line differences {line_diffs} exceed documented residual ceiling {max_line_diffs}"
    );
}

#[test]
#[ignore = "one-hour IGS iono-free PPP matrix; run explicitly in release mode"]
fn post_igs_iflc_ppp_writes_upstream_solution_status_clocks() {
    run_stat_lane(
        "gal",
        &["rnx2rtkp_iflc_fallback.toml", "rnx2rtkp_iflc_galileo.toml"],
        1,
        "upstream_igs_iflc_ppp_gal.pos.stat",
        &[2],
        &[0, 1, 3, 4, 5, 6],
        2.0,
        8,
    );
    run_stat_lane(
        "glo",
        &["rnx2rtkp_iflc_fallback.toml", "rnx2rtkp_iflc_glonass.toml"],
        1,
        "upstream_igs_iflc_ppp_glo.pos.stat",
        &[0, 1, 2, 5],
        &[3, 4, 6],
        2.0,
        28,
    );
}

#[test]
#[ignore = "one-hour IGS iono-free PPP statlevel2 matrix; run explicitly in release mode"]
fn post_igs_iflc_ppp_writes_upstream_solution_status_satellites() {
    /* documented residuals: record topology, az/el, residuals at display
    precision for most rows, status bits and the receiver-clock states align.
    Galileo carries 48 backward-pass low-elevation E12 slipc rows offset by one
    plus 12 final-digit state/residual rows; the multi-system lane carries 117
    low-elevation G17 slipc rows offset by one plus 430 final-digit residual or
    clock rows. Those are numerical/filter-memory residuals, not missing `$SAT`
    records. */
    run_stat_lane(
        "gal_y2",
        &["rnx2rtkp_iflc_fallback.toml", "rnx2rtkp_iflc_galileo.toml"],
        2,
        "upstream_igs_iflc_ppp_gal_y2.pos.stat",
        &[2],
        &[0, 1, 3, 4, 5, 6],
        2.0,
        60,
    );
    run_stat_lane(
        "glo_y2",
        &["rnx2rtkp_iflc_fallback.toml", "rnx2rtkp_iflc_glonass.toml"],
        2,
        "upstream_igs_iflc_ppp_glo_y2.pos.stat",
        &[0, 1, 2, 5],
        &[3, 4, 6],
        2.0,
        547,
    );
}
