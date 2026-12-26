//! fidelity: upstream rtkpos AR gate — modear=off must never invoke LAMBDA or
//! promote fixed solutions; continuous mode enables the existing AR lane.

use mrtk_io::rinex2_nav::read_rinex2_nav;
use mrtk_io::rinex2_obs::read_rinex2_obs;
use mrtk_nav::satpos::NavSys;
use mrtk_rtk::rtk::{process_epoch, Rtk, RtkOptions, RtkSppSeed, RtkSppSeedSat};
use mrtk_spp::{pntpos, SppObs, SppOptions};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/rinex3")
}

fn run_series(modear: i32, mode: i32, epochs: usize) -> Vec<bool> {
    let dir = data_dir();
    let rover = read_rinex2_obs(&dir.join("07590920.05o")).unwrap();
    let base = read_rinex2_obs(&dir.join("30400920.05o")).unwrap();
    let nav = read_rinex2_nav(&dir.join("07590920.05n")).unwrap();
    let text = std::fs::read_to_string(dir.join("30400920.05o")).unwrap();
    let mut rb = [0.0; 3];
    for line in text.lines() {
        if line.contains("APPROX POSITION XYZ") {
            for (i, x) in rb.iter_mut().enumerate() {
                *x = line[i * 14..(i * 14 + 14).min(line.len())]
                    .trim()
                    .parse()
                    .unwrap();
            }
            break;
        }
    }
    let mut re: BTreeMap<(i64, i64), Vec<_>> = BTreeMap::new();
    for o in &rover {
        re.entry((o.time.sec, (o.time.frac * 1e6) as i64))
            .or_default()
            .push(o);
    }
    let mut be: BTreeMap<(i64, i64), Vec<_>> = BTreeMap::new();
    for o in &base {
        be.entry((o.time.sec, (o.time.frac * 1e6) as i64))
            .or_default()
            .push(o);
    }
    let mut opt = RtkOptions::default();
    opt.modear = modear;
    opt.mode = mode;
    let mut rtk = Rtk::new(rb, opt);
    let spopt = SppOptions {
        use_iflc: false,
        ..SppOptions::default()
    };
    let mut fixed = Vec::new();
    for (robs, bobs) in re.values().zip(be.values()).take(epochs) {
        let spobs: Vec<SppObs> = robs
            .iter()
            .map(|o| SppObs {
                time: o.time,
                sat: o.sat,
                sys: NavSys::Gps,
                p: o.p[0],
                code: 0,
                code2: 0,
                p2: o.p[1],
                snr: o.snr[0],
                snr2: o.snr[1],
                freq2_idx: 1,
                l: o.l[0],
                d: o.d[0],
                lli: o.lli[0],
            })
            .collect();
        let Some(spp) = pntpos(&spobs, &nav, &spopt, &nav.ion_gps) else {
            continue;
        };
        let rv: Vec<&mrtk_io::rinex_obs::Obs> = (*robs).clone();
        let bv: Vec<&mrtk_io::rinex_obs::Obs> = (*bobs).clone();
        let seed = RtkSppSeed {
            time: spp.time,
            rr: spp.rr,
            vel: spp.vel,
            dtr: spp.dtr,
            sats: spobs
                .iter()
                .zip(spp.azels.iter().copied())
                .zip(spp.vsat.iter().copied())
                .map(|((o, azel), valid)| RtkSppSeedSat::new(o.sat, azel, valid, o.snr))
                .collect(),
        };
        if let Some((_rr, is_fixed)) = process_epoch(&mut rtk, robs[0].time, &rv, &bv, &nav, &seed)
        {
            fixed.push(is_fixed);
        }
    }
    fixed
}

#[test]
fn modear_off_never_fixes() {
    let fixed = run_series(0, 2, 20);
    assert_eq!(fixed.len(), 20, "fixture should produce float solutions");
    assert!(
        fixed.iter().all(|&f| !f),
        "upstream ARMODE_OFF must skip LAMBDA even when the same lane fixes"
    );
}

#[test]
fn modear_continuous_enables_existing_ar_lane() {
    let fixed = run_series(1, 2, 120);
    assert_eq!(fixed.len(), 120);
    assert!(
        fixed.iter().filter(|&&f| f).count() >= 115,
        "continuous AR should preserve the existing reference lane"
    );
}

#[test]
fn dgps_mode_never_fixes_even_with_modear_continuous() {
    let fixed = run_series(1, 1, 20);
    assert_eq!(fixed.len(), 20);
    assert!(
        fixed.iter().all(|&f| !f),
        "upstream manage_amb skips AR for mode <= PMODE_DGPS"
    );
}
