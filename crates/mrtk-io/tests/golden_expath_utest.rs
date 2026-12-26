//! fidelity: mrtk_sys.c expath — `*` is the only wildcard; exact paths do not
//! substring-match longer names because upstream anchors both sides.
use mrtk_io::ionex::{expand_path, expand_path_limited};

#[test]
fn expath_exact_and_star_matching_match_b9bf_oracle() {
    let dir = std::env::temp_dir().join(format!("mrtk_expath_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["o.obs", "o.obs.gz", "xo.obsx"] {
        std::fs::write(dir.join(name), b"").unwrap();
    }
    let names = |pattern: String| {
        expand_path(&pattern)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(format!("{}/o.obs", dir.display())), ["o.obs"]);
    assert_eq!(names(format!("{}/o.obs.gz", dir.display())), ["o.obs.gz"]);
    assert_eq!(names(format!("{}/*.obs", dir.display())), ["o.obs"]);
    assert_eq!(
        names(format!("{}/o*", dir.display())),
        ["o.obs", "o.obs.gz"]
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn expath_omits_results_that_do_not_fit_upstream_1024_output() {
    /* fidelity: t_misc.c utest_expath_long — upstream output rows are fixed
    1024-byte buffers, so a matched dir+name of exactly 1024 bytes is omitted. */
    let mut dirname = format!("mrtk_expath_long_{}", std::process::id());
    if dirname.len() % 2 == 0 {
        dirname.push('x');
    }
    while dirname.len() < 31 {
        dirname.push('x');
    }
    std::fs::create_dir(&dirname).unwrap();
    std::fs::write(format!("{dirname}/t_misc.c"), b"").unwrap();
    let dirlen = dirname.len() + 1;
    for target_prefix in [1014usize, 1016] {
        assert_eq!((target_prefix - dirlen) % 2, 0);
        let pattern = format!(
            "{}{dirname}/t_misc.c",
            "./".repeat((target_prefix - dirlen) / 2)
        );
        let got = expand_path_limited(&pattern, 1, 1024);
        let expected = usize::from(target_prefix + 8 < 1024);
        assert_eq!(
            got.len(),
            expected,
            "target_prefix={target_prefix} pattern_len={}",
            pattern.len()
        );
        if expected == 1 {
            assert_eq!(got[0].as_os_str().len(), target_prefix + 8);
        }
    }
    let _ = std::fs::remove_dir_all(&dirname);
}
