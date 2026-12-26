//! Golden multi-GNSS SPP validation — GPS+GLO+GAL+BDS+QZS against upstream C
//! with the same system mask. Evidence at creation: mean 3D 0.08m, ns mean 33.5
//! identical on both sides. GLONASS participates through geph RK4 positions and
//! FDMA channel frequencies. Reference: mrtk post -k spp_reference.conf -sys G,R,E,C,J
use mrtk_core::coord::ecef2pos;
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_io::sig::satno2sysprn;
use mrtk_nav::satpos::NavSys;
use mrtk_spp::{pntpos_with_init, SppObs, SppOptions};
use std::collections::BTreeMap;
use std::path::Path;

#[ignore = "requires external IGS dataset; set MRTK_TEST_DATA and run cargo test -- --ignored"]
#[test]
fn golden_multignss_spp() {
    let dir = std::env::var("MRTK_TEST_DATA").unwrap_or_else(|_| "/home/ubuntu/pppwork".into());
    let obsf = Path::new(&dir).join("ECJ02_26050100_01H.obs");
    assert!(
        obsf.exists(),
        "external multi-GNSS dataset missing: {}",
        obsf.display()
    );
    let nav = read_rinex_nav(&Path::new(&dir).join("BRDM00DLR_S_20261210000_01D_MN.rnx")).unwrap();
    let obs = read_rinex_obs(&obsf).unwrap();
    let mut epochs: BTreeMap<(i64, i64), Vec<SppObs>> = BTreeMap::new();
    for o in &obs {
        let Some((sys, _)) = satno2sysprn(o.sat) else {
            continue;
        };
        if sys == NavSys::Irn || sys == NavSys::Sbs {
            continue;
        }
        if o.p[0] == 0.0 {
            continue;
        }
        let key = (o.time.sec, (o.time.frac * 1e9) as i64);
        epochs.entry(key).or_default().push(SppObs {
            time: o.time,
            sat: o.sat,
            sys,
            p: o.p[0],
            snr: o.snr[0],
            snr2: 0.0,
            freq2_idx: 1,
            code: 0,
            code2: 0,
            p2: 0.0,
            l: o.l[0],
            d: o.d[0],
            lli: o.lli[0],
        });
    }
    let opt = SppOptions {
        use_iflc: false,
        ..SppOptions::default()
    };
    let ion = nav.ion_gps;
    let mut x0 = [0.0f64; 10];
    x0[0] = -3961912.6242;
    x0[1] = 3349002.1820;
    x0[2] = 3698221.9955;

    // reference: upstream C, same systems
    let mut refr = std::collections::HashMap::new();
    for l in include_str!("../../../tests/reference/spp_multignss_reference_c.pos").lines() {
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
    let mut ns_pairs = Vec::new();
    for ((_sec, _nanos), epobs) in epochs.iter() {
        if epobs.len() < 5 {
            continue;
        }
        let Some(sol) = pntpos_with_init(epobs, &nav, &opt, &ion, &mut x0) else {
            continue;
        };
        let pos = ecef2pos(&sol.rr);
        let (_, tow) = sol.time.time2gpst();
        let key = (tow as i64) % 86400;
        if let Some(&(rla, rlo, rh)) = refr.get(&key) {
            let dlat = (pos[0].to_degrees() - rla) * 111320.0;
            let dlon = (pos[1].to_degrees() - rlo) * 111320.0 * rla.to_radians().cos();
            let dh = pos[2] - rh;
            diffs.push((dlat * dlat + dlon * dlon + dh * dh).sqrt());
            ns_pairs.push(sol.ns);
        }
    }
    assert!(diffs.len() >= 110, "aligned epochs {}", diffs.len());
    let mean3d = diffs.iter().sum::<f64>() / diffs.len() as f64;
    let max3d = diffs.iter().cloned().fold(0.0f64, f64::max);
    let mean_ns = ns_pairs.iter().sum::<usize>() as f64 / ns_pairs.len() as f64;
    eprintln!("multignss spp: mean3d={mean3d:.3} max={max3d:.3} ns={mean_ns:.1}");
    // creation evidence: mean3d 0.08m max 0.12m — tolerance locks the achieved alignment
    assert!(mean3d < 0.3, "mean3d {mean3d} regression (was 0.08)");
    assert!(max3d < 1.0, "max3d {max3d} regression (was 0.12)");
    assert!(
        mean_ns > 25.0,
        "ns {mean_ns} regression — GLO/multi-GNSS dropped out"
    );
}
