//! golden: upstream `malib_ppp_twin` post-processing lane — broadcast+SSR APC
//! MADOCA L6E PPP-AR over the MALIB hour. This is the post counterpart of the
//! realtime `rtkrcv_rt` oracle and uses the upstream twin `.pos` as reference.
//!
//! Ignored by default: the converted RINEX hour is large and the PPP filter is
//! expensive. The upstream-converted artifacts are bundled under
//! `data/rtksvr_rt/malib_post`; MRTK_MALIB_POST_DIR can override that directory.

use mrtk_core::time::Gtime;
use mrtk_rtksvr::config::load_config_str;
use std::path::{Path, PathBuf};

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rtksvr_rt")
}

fn artifact_dir() -> PathBuf {
    std::env::var("MRTK_MALIB_POST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| data_dir().join("malib_post"))
}

struct PosRow {
    key: String,
    lat: f64,
    lon: f64,
    h: f64,
    q: i32,
}

fn read_pos(path: &Path) -> Vec<PosRow> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
        .filter_map(|l| {
            let p: Vec<&str> = l.split_whitespace().collect();
            (p.len() >= 6).then(|| PosRow {
                key: format!("{} {}", p[0], p[1]),
                lat: p[2].parse().unwrap_or(f64::NAN),
                lon: p[3].parse().unwrap_or(f64::NAN),
                h: p[4].parse().unwrap_or(f64::NAN),
                q: p[5].parse().unwrap_or(0),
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

fn compare_with_oracle(out: &Path, oracle: &Path) -> (usize, usize, usize, f64, f64, f64) {
    use std::collections::BTreeMap;
    let got = read_pos(out);
    let want_rows = read_pos(oracle);
    let want: BTreeMap<_, _> = want_rows.iter().map(|r| (r.key.clone(), r)).collect();
    let mut matched = Vec::new();
    for g in &got {
        if let Some(w) = want.get(&g.key) {
            matched.push((g, *w));
        }
    }
    let skip = 600usize;
    let mut se = 0.0;
    let mut n = 0usize;
    let mut got_q1 = 0usize;
    let mut want_q1 = 0usize;
    let mut q_mismatch = 0usize;
    for (idx, (g, w)) in matched.iter().enumerate() {
        q_mismatch += usize::from(g.q != w.q);
        if idx < skip {
            continue;
        }
        let ge = llh2ecef(g.lat.to_radians(), g.lon.to_radians(), g.h);
        let we = llh2ecef(w.lat.to_radians(), w.lon.to_radians(), w.h);
        se += (ge[0] - we[0]).powi(2) + (ge[1] - we[1]).powi(2) + (ge[2] - we[2]).powi(2);
        n += 1;
        got_q1 += usize::from(g.q == 1);
        want_q1 += usize::from(w.q == 1);
    }
    let missing = want_rows.len().saturating_sub(got.len());
    let rms = if n > 0 {
        (se / n as f64).sqrt()
    } else {
        f64::INFINITY
    };
    let qrate = |x: usize, total: usize| 100.0 * x as f64 / total.max(1) as f64;
    (
        missing,
        n,
        q_mismatch,
        rms,
        qrate(got_q1, n),
        qrate(want_q1, n),
    )
}

#[test]
#[ignore = "full-hour MADOCA SSR PPP post matrix; run explicitly in release mode"]
fn post_madoca_l6e_matches_upstream_twin_behavioral_gates() {
    let artifacts = artifact_dir();
    let obs_gz = artifacts.join("rover.obs.gz");
    let obs = if obs_gz.exists() {
        obs_gz
    } else {
        artifacts.join("rover.obs")
    };
    let nav = artifacts.join("rover.nav");
    let l6e = artifacts.join("mdc.204.l6e");
    for path in [&obs, &nav, &l6e] {
        assert!(
            path.exists(),
            "missing converted artifact {}",
            path.display()
        );
    }
    let dir = data_dir();
    let template = std::fs::read_to_string(dir.join("rtkrcv_rt.template.toml")).unwrap();
    let text = template.replace(
        "{{ATX}}",
        dir.join("igs14_20230719_KMD_add.atx").to_str().unwrap(),
    );
    let cfg = load_config_str(&text, true).unwrap();
    let out = std::env::temp_dir().join("mrtk_post_madoca_l6e.pos");
    let _ = std::fs::remove_file(&out);
    let input = [
        obs.to_str().unwrap(),
        nav.to_str().unwrap(),
        l6e.to_str().unwrap(),
    ];
    let stat = mrtk_post::postpos::postpos(
        Gtime::default(),
        Gtime::default(),
        0.0,
        0.0,
        &cfg.sys.prcopt,
        &cfg.sys.filopt,
        &input,
        out.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, 0, "postpos returned {stat}");
    let rows = read_pos(&out);
    eprintln!(
        "post rows={} first={:?}",
        rows.len(),
        rows.first().map(|r| (&r.key, r.lat, r.lon, r.h, r.q))
    );
    let (missing, matched, q_mismatch, rms, got_q1, want_q1) =
        compare_with_oracle(&out, &dir.join("upstream_twin_oracle.pos"));
    eprintln!("oracle compare missing={missing} matched={matched} qmis={q_mismatch} rms={rms:.4} q1={got_q1:.2}/{want_q1:.2}");
    assert!(matched > 3000, "matched oracle epochs {matched}");
    assert_eq!(missing, 0, "missing oracle epochs");
    assert!(rms < 0.02, "skip-600 3D RMS {rms}");
    assert_eq!(q_mismatch, 0, "solution-quality sequence mismatches");
    assert!(
        (want_q1 - got_q1).abs() <= 2.0,
        "Q1 rate drop got {got_q1} want {want_q1}"
    );
}
