//! golden: upstream `igsrts_ppp` post-processing lane — GPS+Galileo float PPP
//! using broadcast ephemeris corrected by IGS-RTS RTCM SSR records.

use flate2::read::GzDecoder;
use mrtk_opt::conf::loadopts_str;
use mrtk_opt::legacy::{apply_obsdef, finalize, SysOpts, MRTK_OBSDEF_PPPSIG};
use mrtk_post::postpos::postpos;
use std::io::Read;
use std::path::{Path, PathBuf};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/igsrts")
}

fn octal(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .take_while(|&&b| b != 0 && b != b' ')
        .fold(0usize, |v, b| v * 8 + usize::from(b - b'0'))
}

fn extract_upstream_archive(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    let gz = std::fs::read(fixture_dir().join("igsrts_testdata.tar.gz")).unwrap();
    let mut tar = Vec::new();
    GzDecoder::new(&gz[..]).read_to_end(&mut tar).unwrap();
    let wanted = [
        "igsrts_aira.obs",
        "igsrts_brdc.nav",
        "igsrts_ssr.rtcm3",
        "igs20_aira.atx",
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

fn data_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn post_igsrts_ppp_matches_upstream_oracle() {
    let data = std::env::temp_dir().join(format!("mrtk_igsrts_data_{}", std::process::id()));
    extract_upstream_archive(&data);
    let text = std::fs::read_to_string(fixture_dir().join("rnx2rtkp_igsrts_test.toml"))
        .unwrap()
        .replace("./tests/data/igs", data.to_str().unwrap());
    let mut sys = SysOpts::default();
    let mut sweep = None;
    let out = loadopts_str(&text, true, &mut sys, &mut sweep);
    assert!(out.ok, "config load warnings: {:?}", out.warnings);
    finalize(&mut sys);
    apply_obsdef(&mut sys.prcopt, MRTK_OBSDEF_PPPSIG);

    let input = [
        data.join("igsrts_aira.obs"),
        data.join("igsrts_brdc.nav"),
        data.join("igsrts_ssr.rtcm3"),
    ];
    let input: Vec<&str> = input.iter().map(|p| p.to_str().unwrap()).collect();
    let out_path = std::env::temp_dir().join(format!("mrtk_igsrts_{}.pos", std::process::id()));
    let _ = std::fs::remove_file(&out_path);
    let stat = postpos(
        mrtk_core::time::Gtime::default(),
        mrtk_core::time::Gtime::default(),
        0.0,
        0.0,
        &sys.prcopt,
        &sys.filopt,
        &input,
        out_path.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, 0, "postpos returned {stat}");
    assert_eq!(
        data_lines(&out_path),
        data_lines(&fixture_dir().join("upstream_igsrts_ppp.pos")),
        "solution data rows differ from upstream oracle"
    );
}

#[test]
fn post_igsrts_ppp_swaps_time_keyed_rtcm_inputs() {
    let data = std::env::temp_dir().join(format!("mrtk_igsrts_swap_data_{}", std::process::id()));
    extract_upstream_archive(&data);
    /* upstream oracle lane: the 14h fragment is deliberately absent and the
    15h fragment is a byte copy of the full correction archive. Upstream writes
    no solution before the swap because brdc+ssrapc has no usable SSR correction;
    after the 15:00 path swap it emits seven rows. A implementation that only
    expands the first path without swapping produces zero rows. */
    std::fs::copy(
        data.join("igsrts_ssr.rtcm3"),
        data.join("igsrts_ssr_2026052215.rtcm3"),
    )
    .unwrap();
    let text = std::fs::read_to_string(fixture_dir().join("rnx2rtkp_igsrts_test.toml"))
        .unwrap()
        .replace("./tests/data/igs", data.to_str().unwrap());
    let mut sys = SysOpts::default();
    let mut sweep = None;
    let out = loadopts_str(&text, true, &mut sys, &mut sweep);
    assert!(out.ok, "config load warnings: {:?}", out.warnings);
    finalize(&mut sys);
    apply_obsdef(&mut sys.prcopt, MRTK_OBSDEF_PPPSIG);

    let input = [
        data.join("igsrts_aira.obs"),
        data.join("igsrts_brdc.nav"),
        data.join("igsrts_ssr_%Y%m%d%h.rtcm3"),
    ];
    let input: Vec<&str> = input.iter().map(|p| p.to_str().unwrap()).collect();
    let out_path =
        std::env::temp_dir().join(format!("mrtk_igsrts_swap_{}.pos", std::process::id()));
    let _ = std::fs::remove_file(&out_path);
    let stat = postpos(
        mrtk_core::time::Gtime::default(),
        mrtk_core::time::Gtime::default(),
        0.0,
        0.0,
        &sys.prcopt,
        &sys.filopt,
        &input,
        out_path.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, 0, "postpos returned {stat}");
    assert_eq!(
        data_lines(&out_path),
        data_lines(&fixture_dir().join("upstream_igsrts_ppp_rtcm_swap.pos")),
        "time-keyed correction-input solution rows differ from upstream swap oracle"
    );
}
