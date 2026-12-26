//! Integration tests against real IGS data files (env-gated).
//! Run with MRTK_TEST_DATA=/path/to/dir containing BRDM/ECJ02 files.

use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use std::path::Path;

fn data_dir() -> Option<String> {
    std::env::var("MRTK_TEST_DATA").ok()
}

#[ignore = "requires external IGS dataset; set MRTK_TEST_DATA and run cargo test -- --ignored"]
#[test]
fn real_brdm_nav_parses() {
    let dir = data_dir().expect("MRTK_TEST_DATA must be set for ignored real-data tests");
    let path = Path::new(&dir).join("BRDM00DLR_S_20261210000_01D_MN.rnx");
    assert!(
        path.exists(),
        "required real-data file missing: {}",
        path.display()
    );
    let nav = read_rinex_nav(&path).unwrap();
    assert!(nav.eph.len() > 100, "eph count {}", nav.eph.len());
    let e = &nav.eph[0];
    assert!(e.a > 2.0e7 && e.a < 3.0e7, "a={}", e.a);
    assert!(e.e < 0.2, "e={}", e.e);
}

#[ignore = "requires external IGS dataset; set MRTK_TEST_DATA and run cargo test -- --ignored"]
#[test]
fn real_ecj02_obs_parses() {
    let dir = data_dir().expect("MRTK_TEST_DATA must be set for ignored real-data tests");
    let path = Path::new(&dir).join("ECJ02_26050100_01H.obs");
    assert!(
        path.exists(),
        "required real-data file missing: {}",
        path.display()
    );
    let obs = read_rinex_obs(&path).unwrap();
    assert!(obs.len() > 100, "obs count {}", obs.len());
    let valid_p = obs.iter().filter(|o| o.p[0] > 1e7 && o.p[0] < 4e7).count();
    assert!(valid_p > obs.len() / 2, "valid_p {valid_p}/{}", obs.len());
}

#[ignore = "requires external IGS dataset; set MRTK_TEST_DATA and run cargo test -- --ignored"]
#[test]
fn real_sp3_parses() {
    let dir = data_dir().expect("MRTK_TEST_DATA must be set for ignored real-data tests");
    let path = Path::new(&dir).join("COD0MGXFIN_20261210000_01D_05M_ORB.SP3");
    assert!(
        path.exists(),
        "required real-data file missing: {}",
        path.display()
    );
    let v = mrtk_io::sp3::read_sp3(&path).unwrap();
    assert!(v.len() > 1000, "sp3 records {}", v.len());
    let valid_clk = v.iter().filter(|p| p.clock.is_some()).count();
    assert!(valid_clk > 0);
    // positions are ECEF orbital radius scale
    let p0 = &v[0];
    let r = (p0.pos[0].powi(2) + p0.pos[1].powi(2) + p0.pos[2].powi(2)).sqrt();
    assert!(r > 2.0e7 && r < 4.3e7, "r={r}");
}

#[ignore = "requires external IGS dataset; set MRTK_TEST_DATA and run cargo test -- --ignored"]
#[test]
fn real_clk_and_osb_parse() {
    let dir = data_dir().expect("MRTK_TEST_DATA must be set for ignored real-data tests");
    let clk_path = Path::new(&dir).join("COD0MGXFIN_20261210000_01D_30S_CLK.CLK");
    assert!(
        clk_path.exists(),
        "required CLK file missing: {}",
        clk_path.display()
    );
    let v = mrtk_io::clk::read_clk(&clk_path).unwrap();
    assert!(v.len() > 1000, "clk records {}", v.len());
    assert!(v.iter().all(|c| c.clock.abs() < 1.0), "clock seconds sane");
    let bia_path = Path::new(&dir).join("COD0MGXFIN_20261210000_01D_01D_OSB.BIA");
    assert!(
        bia_path.exists(),
        "required OSB file missing: {}",
        bia_path.display()
    );
    let v = mrtk_io::bias_sinex::read_bias_sinex(&bia_path).unwrap();
    assert!(v.len() > 50, "osb records {}", v.len());
    assert!(v.iter().all(|b| b.bias.abs() < 100.0), "bias ns sane");
}
