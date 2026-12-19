//! fidelity: tests/utest/t_rinex.c utest1 — parse classic RTK dataset, epoch-merge count parity.
//! upstream sortobs merges the two receivers' epochs within DTTOL=0.025s into exactly 120.
//! utest3+ exercise the rinex writer, unported (no writer in mrtk-rs).
use mrtk_io::rinex2_obs::read_rinex2_obs;
use std::path::Path;

fn data(f: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(f)
}

#[test]
fn utest1_epoch_merge_120() {
    let rover = read_rinex2_obs(&data("07590920.05o")).unwrap();
    let base = read_rinex2_obs(&data("30400920.05o")).unwrap();
    assert!(!rover.is_empty() && !base.is_empty());
    // merge epochs within DTTOL — fidelity: upstream sortobs/uniqobs semantics
    let dttol = 0.025;
    let mut times: Vec<f64> = rover
        .iter()
        .chain(base.iter())
        .map(|o| o.time.sec as f64 + o.time.frac)
        .collect();
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut n = 0usize;
    let mut last = f64::NEG_INFINITY;
    for t in times {
        if t - last > dttol {
            n += 1;
            last = t;
        }
    }
    assert_eq!(n, 120, "merged epochs");
}
