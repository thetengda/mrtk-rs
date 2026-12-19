//! Golden PPP-AR series regression — drives the pppseries example end-to-end on the
//! ECJ02 dataset and compares against the upstream C reference with OSB (Q=6 PPP-AR).
//!
//! Tolerances encode the CURRENT measured alignment state, not the final goal:
//! they exist to lock the achieved fidelity against regression while the remaining
//! noise-parity and narrow-lane gaps are closed. Tighten as alignment improves.
//! Evidence: ledger.md — mean3d ~3.0m, noise ~1.2m, max <10m as of the AR port.
use std::process::Command;

#[test]
fn golden_ppp_series_alignment() {
    if !std::path::Path::new("/home/ubuntu/pppwork/ECJ02_26050100_01H.obs").exists() {
        eprintln!("test data absent — skipping");
        return;
    }
    let out = Command::new("cargo")
        .args(["run", "-q", "-p", "mrtk-ppp", "--example", "pppseries"])
        .env_remove("PPP_DEBUG")
        .env_remove("PPP_AR_DEBUG")
        .output()
        .expect("pppseries run");
    assert!(out.status.success(), "pppseries failed");
    let text = String::from_utf8_lossy(&out.stdout);
    let mut rows: Vec<(i64, f64, f64, f64)> = Vec::new();
    for l in text.lines() {
        if l.as_bytes().first().is_some_and(|c| c.is_ascii_digit()) {
            let t: Vec<&str> = l.split_whitespace().collect();
            if t.len() >= 4 {
                rows.push((
                    (t[0].parse::<f64>().unwrap()).round() as i64,
                    t[1].parse().unwrap(),
                    t[2].parse().unwrap(),
                    t[3].parse().unwrap(),
                ));
            }
        }
    }
    assert!(
        rows.len() >= 110,
        "epochs {} < 110 (regression: was 113)",
        rows.len()
    );

    // reference: upstream C PPP-AR with OSB, aligned by epoch second offset
    let mut refr = std::collections::HashMap::new();
    for l in include_str!("ppp_osb_reference_c.pos").lines() {
        if l.starts_with("2026/") {
            let t: Vec<&str> = l.split_whitespace().collect();
            let sec = t[1][0..2].parse::<i64>().unwrap() * 3600
                + t[1][3..5].parse::<i64>().unwrap() * 60
                + t[1][6..12].parse::<f64>().unwrap() as i64;
            refr.insert(
                sec,
                (
                    t[2].parse::<f64>().unwrap(),
                    t[3].parse::<f64>().unwrap(),
                    t[4].parse::<f64>().unwrap(),
                ),
            );
        }
    }
    let mut diffs = Vec::new();
    let mut heights = Vec::new();
    for &(k, la, lo, h) in &rows {
        heights.push(h);
        let kk = k - 432000;
        if let Some(&(rla, rlo, rh)) = refr.get(&kk) {
            let dlat = (la - rla) * 111320.0;
            let dlon = (lo - rlo) * 111320.0 * rla.to_radians().cos();
            let dh = h - rh;
            diffs.push((dlat * dlat + dlon * dlon + dh * dh).sqrt());
        }
    }
    assert!(diffs.len() >= 100, "aligned epochs {}", diffs.len());
    let mean3d = diffs.iter().sum::<f64>() / diffs.len() as f64;
    let max3d = diffs.iter().cloned().fold(0.0f64, f64::max);
    let noise =
        heights.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (heights.len() - 1) as f64;
    eprintln!("ppp golden: mean3d={mean3d:.3} max3d={max3d:.3} noise={noise:.3}");
    assert!(mean3d < 3.5, "mean3d {mean3d} regression (was 3.0)");
    assert!(max3d < 12.0, "max3d {max3d} regression (was 9)");
    assert!(noise < 1.5, "noise {noise} regression (was 1.23)");
}
