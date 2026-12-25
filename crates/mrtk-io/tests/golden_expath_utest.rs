//! fidelity: mrtk_sys.c expath — `*` is the only wildcard; exact paths do not
//! substring-match longer names because upstream anchors both sides.
use mrtk_io::ionex::expand_path;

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
