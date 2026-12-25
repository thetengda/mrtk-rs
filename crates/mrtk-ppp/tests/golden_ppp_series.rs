//! Golden PPP-AR series regression — drives the pppseries example end-to-end on the
//! ECJ02 dataset and compares against the upstream C reference with OSB (Q=6 PPP-AR).
//!
//! Tolerances encode the CURRENT measured alignment state, not the final goal:
//! they exist to lock the achieved fidelity against regression while the remaining
//! Tolerances locked after the ppp_varerr polarity fix: mean3d 0.36, noise 0.18,
//! max 12.8 (first-epoch convergence transient). Margins ~1.6x. See ledger.md.
use std::process::Command;

#[ignore = "requires external IGS dataset; set MRTK_TEST_DATA and run cargo test -- --ignored"]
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

    // multi-GNSS lane: same run compared against the upstream navsys=31 reference.
    // tolerances lock the measured first-parity state (mean3d 0.297 / median 0.198) at ~1.6x margin
    let mut refr_m = std::collections::HashMap::new();
    for l in include_str!("ppp_multi_reference_c.pos").lines() {
        if l.starts_with("2026/") {
            let t: Vec<&str> = l.split_whitespace().collect();
            let sec = t[1][0..2].parse::<i64>().unwrap() * 3600
                + t[1][3..5].parse::<i64>().unwrap() * 60
                + t[1][6..12].parse::<f64>().unwrap() as i64;
            refr_m.insert(
                sec,
                (
                    t[2].parse::<f64>().unwrap(),
                    t[3].parse::<f64>().unwrap(),
                    t[4].parse::<f64>().unwrap(),
                ),
            );
        }
    }
    let mut diffs_m = Vec::new();
    for &(k, la, lo, h) in &rows {
        let kk = k - 432000;
        if let Some(&(rla, rlo, rh)) = refr_m.get(&kk) {
            let dlat = (la - rla) * 111320.0;
            let dlon = (lo - rlo) * 111320.0 * rla.to_radians().cos();
            let dh = h - rh;
            diffs_m.push((dlat * dlat + dlon * dlon + dh * dh).sqrt());
        }
    }
    assert!(
        diffs_m.len() >= 100,
        "multi aligned epochs {}",
        diffs_m.len()
    );
    let mean3d_m = diffs_m.iter().sum::<f64>() / diffs_m.len() as f64;
    let max3d_m = diffs_m.iter().cloned().fold(0.0f64, f64::max);
    eprintln!("multi-lane mean3d {:.3} max3d {:.3}", mean3d_m, max3d_m);
    // primary gate — multi lane vs multi reference (navsys=31). measured post
    // per-system-frequency fix: mean3d 0.019 / max3d 0.313; locked with ~2x margin
    assert!(
        mean3d_m < 0.05,
        "multi mean3d {:.3} regression (measured 0.019 post freq fix)",
        mean3d_m
    );
    assert!(
        max3d_m < 0.6,
        "multi max3d {:.3} regression (measured 0.313 post freq fix)",
        max3d_m
    );
    eprintln!("ppp golden: mean3d={mean3d:.3} max3d={max3d:.3} noise={noise:.3}");
    // inter-lane separation fidelity — the osb reference is upstream's GPS-ONLY
    // solution, so a correct multi lane MUST diverge from it by the amount
    // upstream's own lanes diverge: measured upstream inter-lane mean3d 0.347.
    // our multi-vs-osb separation must land in the same neighborhood; hugging the
    // GPS-only reference (separation ~0) would prove the multi lane is NOT multi
    assert!(
        mean3d > 0.25 && mean3d < 0.5,
        "inter-lane separation {mean3d} outside [0.25,0.5] (upstream separation 0.347)"
    );
    assert!(
        max3d < 2.5,
        "max3d {max3d} regression (upstream inter-lane max 1.947)"
    );
    assert!(noise < 0.4, "noise {noise} regression (locked at 0.18)");
}
