//! fidelity: mrtk_peph.c peph2pos opt=1 — satellite antenna phase-center
//! correction enters both position and relativistic clock correction.
use mrtk_io::sigplan::{SigPlan, SYS_GPS};
use mrtk_io::sp3::read_sp3;
use mrtk_models::antenna::Pcv;
use mrtk_models::satant::peph2pos_apc;
use std::path::Path;

#[test]
fn peph2pos_apc_matches_b9bf_oracle() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-io/tests/data/igs15904.sp3");
    let peph = read_sp3(&path).unwrap();
    let mut sat4: Vec<_> = peph.iter().copied().filter(|p| p.sat == 4).collect();
    sat4.sort_by_key(|p| (p.time.sec, (p.time.frac * 1e9) as i64));
    let mut pcv = Pcv::default();
    pcv.off[0][2] = 1.18575;
    pcv.off[1][2] = 0.68161;
    pcv.off[2][2] = 0.45;
    let plan = SigPlan::default_layout();
    let t0 = sat4[0].time;
    let cases = [
        (
            0.0,
            [
                -8.564044136290018e6,
                -1.817674921898272e7,
                -1.736247009723658e7,
            ],
            1.152702838828219e-4,
            8.233349982691984e-12,
            1.790552174111277e-4,
        ),
        (
            450.0,
            [
                -8.243389425819812e6,
                -1.909006148571142e7,
                -1.649150999444686e7,
            ],
            1.152739128473016e-4,
            8.233363535219140e-12,
            2.026337596865897e-1,
        ),
        (
            900.0,
            [
                -7.954605795687181e6,
                -1.996150612116224e7,
                -1.554935994903378e7,
            ],
            1.152774531331608e-4,
            7.907791175348899e-12,
            1.642718771720347e-4,
        ),
    ];
    for (off, ers, edts, edrift, evar) in cases {
        let (rs, dts, var) =
            peph2pos_apc(t0.timeadd(off), &sat4, None, SYS_GPS, &pcv, Some(&plan)).unwrap();
        for i in 0..3 {
            assert!(
                (rs[i] - ers[i]).abs() < 2e-5,
                "off{off} rs{i} {} vs {}",
                rs[i],
                ers[i]
            );
        }
        assert!(
            (dts[0] - edts).abs() < 2e-10,
            "off{off} dts {} vs {edts}",
            dts[0]
        );
        assert!(
            (dts[1] - edrift).abs() < 2e-13,
            "off{off} drift {} vs {edrift}",
            dts[1]
        );
        assert!((var - evar).abs() < 1e-10, "off{off} var {var} vs {evar}");
    }
}
