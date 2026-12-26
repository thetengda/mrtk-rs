use mrtk_core::coord::ecef2pos;
use mrtk_io::rinex2_nav::read_rinex2_nav;
use mrtk_io::rinex2_obs::read_rinex2_obs;
use mrtk_nav::satpos::NavSys;
use mrtk_rtk::rtk::{process_epoch, Rtk, RtkOptions, RtkSppSeed, RtkSppSeedSat};
use mrtk_spp::{pntpos, SppObs, SppOptions};
use std::collections::BTreeMap;
use std::path::Path;

fn main() {
    let dir = "/home/ubuntu/repos/mrtklib/tests/data/rtklib/rinex";
    let rover = read_rinex2_obs(&Path::new(dir).join("07590920.05o")).unwrap();
    let base = read_rinex2_obs(&Path::new(dir).join("30400920.05o")).unwrap();
    let nav = read_rinex2_nav(&Path::new(dir).join("07590920.05n")).unwrap();
    // group by epoch preserving order; pair rover/base by sequence index since
    // receiver clock drift can push timestamps across integer-second boundaries
    // (upstream postpos pairs within maxtdiff tolerance)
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
    let repochs: Vec<_> = re.values().collect();
    let bepochs: Vec<_> = be.values().collect();
    // base position from RINEX header (30400920.05o): -3976219.5082 3382372.5671 3652512.9849 is ROVER's; base header:
    let rb = read_base_pos(dir);
    let mut ropt = RtkOptions::default();
    ropt.modear = 1;
    ropt.mode = 2;
    let mut rtk = Rtk::new(rb, ropt);
    let opt = SppOptions::default();
    println!("# tow lat lon h q nsat ratio");
    for (robs, bobs) in repochs.iter().zip(bepochs.iter()) {
        // spp for rover initial position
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
        let Some(spp) = pntpos(&spobs, &nav, &opt, &nav.ion_gps) else {
            continue;
        };
        let rv: Vec<&mrtk_io::rinex_obs::Obs> = (*robs).clone();
        let bv: Vec<&mrtk_io::rinex_obs::Obs> = (*bobs).clone();
        let time = robs[0].time;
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
        if let Some((rr, fixed)) = process_epoch(&mut rtk, time, &rv, &bv, &nav, &seed) {
            let pos = ecef2pos(&rr);
            let (_w, tow) = time.time2gpst();
            println!(
                "{:.1} {:.9} {:.9} {:.4} {} {} {:.2}",
                tow,
                pos[0].to_degrees(),
                pos[1].to_degrees(),
                pos[2],
                if fixed { 1 } else { 2 },
                rv.len(),
                rtk.ratio
            );
        }
    }
}

fn read_base_pos(dir: &str) -> [f64; 3] {
    let text = std::fs::read_to_string(Path::new(dir).join("30400920.05o")).unwrap();
    for line in text.lines() {
        if line.contains("APPROX POSITION XYZ") {
            let mut v = [0.0; 3];
            for (i, x) in v.iter_mut().enumerate() {
                *x = line[i * 14..(i * 14 + 14).min(line.len())]
                    .trim()
                    .parse()
                    .unwrap_or(0.0);
            }
            return v;
        }
        if line.contains("END OF HEADER") {
            break;
        }
    }
    [0.0; 3]
}
