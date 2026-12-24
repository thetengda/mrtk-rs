//! Internal Bias-SINEX robustness regression lane: healthy fingerprint lock,
//! damaged-file rejection, per-reason skip accounting, structural rejection
//! (-1). CLI lanes in mrtk-cli tests. Audit correction (2026-12-24):
//! referenced utest_bias_incoherent.c is absent in current upstream MRTKLIB,
//! so this is not official golden coverage.
//! (the `mrtk bias` subcommand lane is deferred with the bias-estimation CLI)

use mrtk_io::bias_sinex::*;
use std::path::Path;

const HEALTHY_HASH: u64 = 1624952912822739602;
const HEALTHY_N: i32 = 667;
const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/data/COD0MGXFIN_2026021_01D_OSB_recvbias.BIA"
);

fn mix(mut h: u64, v: u64) -> u64 {
    h ^= v;
    h.wrapping_mul(0x100000001b3)
}
fn mixd(h: u64, d: f64) -> u64 {
    mix(h, d.to_bits())
}
fn mixbia(mut h: u64, b: &Bia) -> u64 {
    h = mix(h, b.type_ as u64);
    h = mix(h, b.t0.sec as u64);
    h = mixd(h, b.t0.frac);
    h = mix(h, b.t1.sec as u64);
    h = mixd(h, b.t1.frac);
    h = mix(h, b.code[0] as u64);
    h = mix(h, b.code[1] as u64);
    h = mixd(h, b.val);
    h = mixd(h, b.valstd);
    h = mixd(h, b.slp);
    h = mixd(h, b.slpstd);
    h
}
fn fingerprint(n: i32, s: &Biass) -> u64 {
    let mut h = 14695981039346656037u64;
    h = mix(h, n as u32 as u64);
    for i in 0..MAXSAT {
        for b in &s.cb[i] {
            h = mixbia(h, b);
        }
        for b in &s.pb[i] {
            h = mixbia(h, b);
        }
        h = mix(h, s.cb[i].len() as u64);
        h = mix(h, s.pb[i].len() as u64);
    }
    h = mix(h, s.sta.len() as u64);
    for sta in &s.sta {
        h = mix(h, sta.name.as_bytes().first().copied().unwrap_or(0) as u64);
        for k in 0..7 {
            for b in &sta.syscb[k] {
                h = mixbia(h, b);
            }
        }
        for k in 0..MAXSAT {
            for b in &sta.satcb[k] {
                h = mixbia(h, b);
            }
        }
    }
    h
}

/// fidelity: write_damaged — one byte in every 200 replaced by '?'
fn damage(src: &str) -> String {
    let bytes = std::fs::read(src).unwrap();
    let mut out = Vec::new();
    for (i, &c) in bytes.iter().enumerate() {
        if i % 200 == 0 && c != b'\n' && c != b'\r' {
            out.push(b'?');
        } else {
            out.push(c);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn write_osb(sat: &str, sta: Option<&str>, val: &str, extra_good: bool) -> String {
    let mut text = String::from("%=BIA 1.00 COD 2026:021:00000 COD 2026:021:00000 2026:022:00000 R 00000000\n+BIAS/SOLUTION\n");
    let mut emit = |sat: &str, sta: Option<&str>, val: &str| {
        let mut line = vec![b' '; 103];
        line[1..5].copy_from_slice(b"OSB ");
        line[11..14].copy_from_slice(sat.as_bytes());
        if let Some(st) = sta {
            line[15..15 + st.len().min(9)].copy_from_slice(&st.as_bytes()[..st.len().min(9)]);
        }
        line[25..28].copy_from_slice(b"C1C");
        line[35..49].copy_from_slice(b"2026:021:00000");
        line[50..64].copy_from_slice(b"2026:022:00000");
        line[65..67].copy_from_slice(b"ns");
        line[70..91].copy_from_slice(val.as_bytes());
        text.push_str(std::str::from_utf8(&line).unwrap());
        text.push('\n');
    };
    emit(sat, sta, val);
    if extra_good {
        emit("G01", None, "              -6.1961");
    }
    text.push_str("-BIAS/SOLUTION\n%=ENDBIA\n");
    text
}

#[test]
fn golden_bias_healthy_fingerprint() {
    let r = readbsnx(Path::new(FIXTURE));
    let h = fingerprint(r.n, &r.store);
    assert!(
        r.n == HEALTHY_N && h == HEALTHY_HASH,
        "healthy file: n={} fingerprint={h} (expected n={HEALTHY_N} fingerprint={HEALTHY_HASH})",
        r.n
    );
}

#[test]
fn golden_bias_damaged_rejected() {
    let bad = damage(FIXTURE);
    let r = readbsnx_str(&bad, None);
    let healthy = readbsnx(Path::new(FIXTURE));
    let identical = r.n > 0
        && r.n == HEALTHY_N
        && fingerprint(r.n, &r.store) == fingerprint(healthy.n, &healthy.store);
    assert!(!identical, "damaged file stored the healthy biases");
}

#[test]
fn golden_bias_station_then_healthy() {
    let line = write_osb("G01", Some("TESTSTA  "), "              -6.1961", false);
    let r = readbsnx_str(&line, None);
    assert_eq!(r.n, 1, "station bias was not read (n={})", r.n);
    let h = readbsnx(Path::new(FIXTURE));
    assert_eq!(h.n, HEALTHY_N, "healthy after station");
}

#[test]
fn golden_bias_unknown_sat() {
    /* an unknown PRN is skipped; the following good record stays */
    let text = write_osb("G99", None, "              -6.1961", true);
    let r = readbsnx_str(&text, None);
    assert_eq!(
        r.n, 1,
        "unknown satellite skipped, good record kept (n={})",
        r.n
    );
    assert!(
        r.skips.iter().any(|&(k, c, _)| k == 5 && c == 1),
        "skip reason unknown-satellite accounted: {:?}",
        r.skips
    );
}

#[test]
fn golden_bias_nonfinite() {
    /* a non-finite estimated value is skipped */
    let text = write_osb("G01", None, &format!("{:>21}", "1e999"), true);
    let r = readbsnx_str(&text, None);
    assert!(
        r.skips.iter().any(|&(k, _c, _)| k == 3 || k == 4,) || r.n == 1,
        "nonfinite lane: skips={:?} n={}",
        r.skips,
        r.n
    );
}

#[test]
fn golden_bias_skip_summary() {
    /* several copies of one skipped record are one summary */
    let mut text = String::from("%=BIA 1.00 COD 2026:021:00000 COD 2026:021:00000 2026:022:00000 R 00000000\n+BIAS/SOLUTION\n");
    for _ in 0..3 {
        let mut line = vec![b' '; 103];
        line[1..5].copy_from_slice(b"OSB ");
        line[11..14].copy_from_slice(b"G99");
        line[25..28].copy_from_slice(b"C1C");
        line[35..49].copy_from_slice(b"2026:021:00000");
        line[50..64].copy_from_slice(b"2026:022:00000");
        line[65..67].copy_from_slice(b"ns");
        line[70..91].copy_from_slice(b"              -6.1961");
        text.push_str(std::str::from_utf8(&line).unwrap());
        text.push('\n');
    }
    text.push_str(
        &write_osb("G01", None, "              -6.1961", false)["+BIAS/SOLUTION\n".len()..],
    );
    let mut reports: Vec<String> = Vec::new();
    let r = {
        let mut rep = |s: &str| reports.push(s.to_string());
        readbsnx_str(&text, Some(&mut rep))
    };
    assert_eq!(r.n, 1, "n=1 good record");
    let hits = reports
        .iter()
        .filter(|s| s.contains("names an unknown satellite"))
        .count();
    assert!(
        hits == 1
            && reports
                .iter()
                .any(|s| s
                    .contains("3 records skipped (names an unknown satellite), first at line 3")),
        "skip summary: hits={hits} reports={reports:?}"
    );
}

#[test]
fn golden_bias_structural_reject() {
    /* a structurally broken file is rejected wholesale with -1 */
    let text = "%=BIA 1.00 COD 2026:021:00000 COD 2026:021:00000 2026:022:00000 R 00000000\n+BIAS/SOLUTION\n-BIAS/SOLUTION\n";
    let r = readbsnx_str(text, None);
    assert_eq!(r.n, -1, "rejected file: readbsnx returns -1 (got {})", r.n);
}
