//! Shared upstream check_sat_usage gates for realtime `$SAT` matrix tests.

use flate2::read::GzDecoder;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

pub type SatKey = (char, usize, String);
pub type SatCount = BTreeMap<SatKey, usize>;
pub type SatUsage = BTreeMap<(String, String), SatCount>;

#[derive(Clone, Copy)]
pub struct UsageGate {
    min_share: f64,
    min_count: usize,
    tolerance: f64,
    min_common: f64,
    min_sys_coverage: f64,
    require_code: bool,
}

impl Default for UsageGate {
    fn default() -> Self {
        Self {
            min_share: 0.02,
            min_count: 30,
            tolerance: 0.05,
            min_common: 0.80,
            min_sys_coverage: 0.90,
            require_code: true,
        }
    }
}

/// fidelity: check_sat_usage.parse — every satellite with a `$SAT` row gets
/// an entry; only rows with vsat=1 count their (system,slot,code) key.
pub fn parse_sat_usage(text: &str) -> SatUsage {
    let mut sats = SatUsage::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split(',').collect();
        if f.first().copied() != Some("$SAT") || f.len() < 10 {
            continue;
        }
        let entry = sats
            .entry((format!("{},{}", f[1], f[2]), f[3].to_string()))
            .or_default();
        if f[9] == "1" {
            let Some(sys) = f[3].chars().next() else {
                continue;
            };
            let Ok(slot) = f[4].parse::<usize>() else {
                continue;
            };
            let code = f.get(17).copied().unwrap_or("").trim().to_string();
            *entry.entry((sys, slot, code)).or_insert(0) += 1;
        }
    }
    sats
}

fn in_use(count: &SatCount, min_share: f64, min_count: usize) -> BTreeSet<SatKey> {
    let mut per_slot: BTreeMap<(char, usize), usize> = BTreeMap::new();
    for ((sys, slot, _), n) in count {
        *per_slot.entry((*sys, *slot)).or_insert(0) += n;
    }
    count
        .iter()
        .filter(|(key, n)| {
            **n >= min_count
                && **n as f64
                    >= min_share * per_slot.get(&(key.0, key.1)).copied().unwrap_or(0) as f64
        })
        .map(|(key, _)| key.clone())
        .collect()
}

/// fidelity: check_sat_usage.compare. Returns the upstream-shaped report and
/// its final PASS/FAIL verdict.
pub fn compare_sat_usage(rt: &SatUsage, post: &SatUsage, gate: UsageGate) -> (bool, String) {
    let epochs_rt: BTreeSet<String> = rt.keys().map(|(epoch, _)| epoch.clone()).collect();
    let epochs_post: BTreeSet<String> = post.keys().map(|(epoch, _)| epoch.clone()).collect();
    let epochs: BTreeSet<_> = epochs_rt.intersection(&epochs_post).cloned().collect();
    let mut ok = true;
    let ratio = if epochs_post.is_empty() {
        0.0
    } else {
        epochs.len() as f64 / epochs_post.len() as f64
    };
    let mut report = format!(
        "epochs: rt {}, post {}, common {} ({ratio:.3}, >= {:.2})\n",
        epochs_rt.len(),
        epochs_post.len(),
        epochs.len(),
        gate.min_common
    );
    if ratio < gate.min_common {
        ok = false;
    }

    let mut used: BTreeMap<char, usize> = BTreeMap::new();
    let mut covered: BTreeMap<char, usize> = BTreeMap::new();
    for (key, count) in post {
        if epochs.contains(&key.0) && !count.is_empty() {
            let sys = key.1.chars().next().unwrap_or('\0');
            *used.entry(sys).or_insert(0) += 1;
            if rt.contains_key(key) {
                *covered.entry(sys).or_insert(0) += 1;
            }
        }
    }
    for (sys, nused) in &used {
        let cov = covered.get(sys).copied().unwrap_or(0) as f64 / *nused as f64;
        let good = cov >= gate.min_sys_coverage;
        ok &= good;
        report.push_str(&format!(
            "system {sys}: satellite-epochs used by post {nused}, with rt records {} ({cov:.3}, >= {:.2}) {}\n",
            covered.get(sys).copied().unwrap_or(0),
            gate.min_sys_coverage,
            if good { "ok" } else { "FAIL" }
        ));
    }

    let mut count_rt = SatCount::new();
    let mut count_post = SatCount::new();
    for key in rt.keys().filter(|key| post.contains_key(*key)) {
        for (k, n) in &rt[key] {
            *count_rt.entry(k.clone()).or_insert(0) += n;
        }
        for (k, n) in &post[key] {
            *count_post.entry(k.clone()).or_insert(0) += n;
        }
    }
    let use_rt = in_use(&count_rt, gate.min_share, gate.min_count);
    let use_post = in_use(&count_post, gate.min_share, gate.min_count);

    report.push_str(&format!(
        "{:>3} {:>4} {:>5} {:>7} {:>7} {:>7}  gate\n",
        "sys", "slot", "code", "rt", "post", "diff"
    ));
    let keys: BTreeSet<_> = count_rt.keys().chain(count_post.keys()).cloned().collect();
    for key in keys {
        let n_rt = count_rt.get(&key).copied().unwrap_or(0);
        let n_post = count_post.get(&key).copied().unwrap_or(0);
        let diff = if n_post != 0 {
            (n_rt as f64 - n_post as f64) / n_post as f64
        } else {
            f64::INFINITY
        };
        let (good, gate_text) = if use_rt.contains(&key) && use_post.contains(&key) {
            if key.2.is_empty() && gate.require_code {
                (false, "FAIL no code".to_string())
            } else {
                let good = diff.abs() <= gate.tolerance;
                (good, if good { "ok" } else { "FAIL count" }.to_string())
            }
        } else if use_rt.contains(&key) || use_post.contains(&key) {
            (
                false,
                format!(
                    "FAIL in use by {} only",
                    if use_rt.contains(&key) { "rt" } else { "post" }
                ),
            )
        } else {
            (true, "rare".to_string())
        };
        ok &= good;
        report.push_str(&format!(
            "{:>3} {:>4} {:>5} {:>7} {:>7} {:>+7.3}  {}\n",
            key.0,
            key.1,
            if key.2.is_empty() { "-" } else { &key.2 },
            n_rt,
            n_post,
            diff,
            gate_text
        ));
    }
    if use_post.is_empty() {
        report.push_str("no key in use in the twin\n");
        ok = false;
    }
    report.push_str(if ok { "PASS\n" } else { "FAIL\n" });
    (ok, report)
}

#[allow(dead_code)] // per-lane oracle variant used by the clas239 lane binary only
pub fn upstream_post_usage() -> SatUsage {
    upstream_post_usage_at("tests/data/clas239_full/claslib_ppp_rtk_post_2019239.stat.gz")
}

pub fn upstream_post_usage_at(rel: &str) -> SatUsage {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    let mut text = String::new();
    GzDecoder::new(std::fs::File::open(path).unwrap())
        .read_to_string(&mut text)
        .unwrap();
    parse_sat_usage(&text)
}

#[allow(dead_code)] // per-lane oracle variant used by the clas239 lane binary only
pub fn compare_rt_stat_with_upstream_post(stat_text: &str) -> (bool, String) {
    compare_sat_usage(
        &parse_sat_usage(stat_text),
        &upstream_post_usage(),
        UsageGate::default(),
    )
}

#[allow(dead_code)] // shared helper is used only by a subset of integration crates
pub fn compare_rt_stat_with_upstream_post_at(stat_text: &str, rel: &str) -> (bool, String) {
    compare_sat_usage(
        &parse_sat_usage(stat_text),
        &upstream_post_usage_at(rel),
        UsageGate::default(),
    )
}
