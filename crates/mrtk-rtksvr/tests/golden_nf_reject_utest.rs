//! fidelity: utest_nf_reject.c rtksvrstart library lane — nf outside
//! 1..NFREQ is rejected before stream/thread setup and reported in errmsg.

use mrtk_opt::types::PrcOpt;
use mrtk_rtksvr::svr::RtkSvr;

#[test]
fn golden_nf_reject_rtksvrstart_library() {
    for bad in [0, -1, 6] {
        let mut prcopt = PrcOpt::default();
        prcopt.nf = bad;
        let mut svr = RtkSvr::new();
        let strs = [0i32; 8];
        let paths: [String; 8] = std::array::from_fn(|_| String::new());
        let formats = [0i32; 3];
        let err = svr
            .start(
                1, 4096, &strs, &paths, &formats, 0, 0, 0, &[0.0; 3], &prcopt,
            )
            .expect_err("invalid nf must reject");
        assert!(
            err.contains("outside 1.."),
            "nf={bad}: unexpected error '{err}'"
        );
        assert_eq!(svr.state(), 0, "nf={bad}: server state after rejection");
    }
}
