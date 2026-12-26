// VRS-RTK consumption-side harness — reproduces upstream claslib_vrs_rtk tests:
// standard RTK positioning of a real rover against a virtual reference station
// observation set generated from CLAS corrections (ssr2obs artifact).
// upstream reference: tests/data/claslib/ref_VRS.nmea (rnx2rtkp_vrs.toml config)
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::read_rinex_obs;
use mrtk_nav::satpos::NavSys;
use mrtk_rtk::rtk::{process_epoch, Rtk, RtkOptions, RtkSppSeed, RtkSppSeedSat, NX};
use mrtk_spp::{pntpos, SppObs, SppOptions};
use std::collections::BTreeMap;
use std::path::Path;

fn main() {
    let data = std::env::var("DATA_DIR").unwrap_or_else(|_| ".".into());
    let rover_file = std::env::var("ROVER_FILE").unwrap_or_else(|_| "conv239.obs".into());
    let base_file = std::env::var("BASE_FILE").unwrap_or_else(|_| "vrs2019239Q.obs".into());
    let nav_file = std::env::var("NAV_FILE").unwrap_or_else(|_| "sept_2019239.nav".into());
    let rover = read_rinex_obs(Path::new(&format!("{data}/{rover_file}"))).expect("rover obs");
    let base = read_rinex_obs(Path::new(&format!("{data}/{base_file}"))).expect("base obs");
    let nav = read_rinex_nav(Path::new(&format!("{data}/{nav_file}"))).expect("nav");
    eprintln!(
        "loaded: rover={} base={} epochs r/b pending",
        rover.len(),
        base.len()
    );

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
    // fidelity: upstream postpos pairs rover/base epochs by TIME within maxtdiff
    // (the integer-second key); index-zip misaligns receivers with different
    // start times (rover 16:00:20 vs base 16:00:01 — 19s constant offset, the
    // zero-AR-attempt run of the first campaign)
    let keys: Vec<_> = re.keys().filter(|k| be.contains_key(*k)).cloned().collect();
    let repochs: Vec<_> = keys.iter().map(|k| &re[k]).collect();
    let bepochs: Vec<_> = keys.iter().map(|k| &be[k]).collect();
    eprintln!("epochs: paired={}", repochs.len());

    // base position from the VRS rinex header APPROX POSITION XYZ
    let rb = read_base_pos(&format!("{data}/{base_file}"));
    eprintln!("base pos: {rb:?}");
    let mut opts = RtkOptions::default();
    opts.modear = 1;
    opts.mode = 12; // PMODE_VRS_RTK in upstream numbering
    opts.dynamics = true; // upstream rnx2rtkp_vrs.toml dynamics=true
    opts.alphaar = 4; // upstream alpha=10% row — nb-dependent F-table validation
    opts.armaxdelsat = 4; // upstream partial_ar max_excluded_sats=4
                          // chi-validation gate implemented but NOT enabled: the vv sum uses the
                          // measurement covariance diagonal only — missing the H P H' innovation term —
                          // which inflates chi ~3x even for correct fixes (probe: median 3.14 p90 18.7),
                          // over-rejecting legitimate fixes (fixed 3313->2022, RMS no better). The full
                          // innovation covariance is the remaining work; upstream covariance chain in
                          // filter2. Mechanism verified end-to-end otherwise (NFREQ3_PLAN.md 12-23).
    opts.fixchi = 5.0; // upstream fix_chi_square=5.0 — calibrated with the upstream error model
                       // fidelity: upstream rnx2rtkp_vrs.toml ambiguity_resolution thresholds —
                       // lock_count=5, AR elevation mask 20deg (rising), hold elevation handled by
                       // the hold-mode ticket; these were unmapped until 12-23
    opts.minlock = 5;
    // fidelity: upstream vrs conf ionosphere="est-adaptive" — per-satellite
    // ionosphere states (the architectural root cause of the float-quality gap,
    // NFREQ3_PLAN.md 12-23); process noise prn[1]=0.001 iono_max=0.05 per conf
    opts.iono_est = true;
    opts.prn[1] = 0.001;
    opts.std[1] = 0.01; // upstream conf initial-state std iono 0.01m
    opts.prnionomax = 0.05;
    // fidelity: upstream vrs conf iono_time_const=10.0 — Gauss-Markov decay
    opts.beta = 10.0;
    // fix-and-hold: upstream vrs default (minfix=1). pre-iono-state activation
    // poisoned the filter (fixed 3460->89 — premature wrong-lane fixes anchored
    // forever); post float-quality cure the same configuration is bit-identical
    // to no-hold on this dataset (12-23 experiment) — the upstream default is
    // now enabled in force. VRS_NOFIXHOLD reverses for forensics.
    if std::env::var("VRS_NOFIXHOLD").is_err() {
        opts.modear = 3;
        opts.fixhold = true;
        opts.minfix = std::env::var("MINFIX")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        opts.elmaskhold = 30.0f64.to_radians();
    }
    opts.elmaskar = 20.0f64.to_radians();
    // fidelity: upstream rnx2rtkp_vrs.toml positioning.snr_mask — rover mask
    // enabled, base/virtual-reference mask absent (therefore off). The L5 row
    // is retained even though this harness's legacy engine is NFREQ=2.
    opts.snrmask.ena[0] = true;
    let snr_row = [10.0, 10.0, 10.0, 10.0, 30.0, 30.0, 30.0, 30.0, 30.0];
    opts.snrmask.mask[0] = snr_row;
    opts.snrmask.mask[1] = snr_row;
    opts.snrmask.mask[2] = snr_row;
    if std::env::var("NO_POSVAR_GATE").is_ok() {
        opts.thresar1 = 0.0;
    }
    // fidelity: upstream rnx2rtkp_vrs.toml kalman_filter values — measurement
    // phase 0.01m, elevation-dependent 0.005, code/phase ratio 50, initial bias
    // std 100 cycles — these are the upstream config defaults, not an experiment;
    // the chi-validation calibration depends on them (12-23 verdict)
    opts.eratio = [50.0, 50.0, 50.0];
    opts.err[1] = 0.01;
    opts.err[2] = 0.005;
    opts.std[0] = 100.0;
    opts.std[2] = 100.0;
    let mut rtk = Rtk::new(rb, opts);
    // fidelity: upstream rnx2rtkp_vrs.toml — receiver_antenna=true, rover type
    // TRM59800.80 from the conf; base type "*" resolves to the rinex header,
    // which is blank in vrs2019239Q.obs — upstream zeroes unfound types, so the
    // base correctly gets no correction
    {
        use mrtk_models::antenna::{read_antex, searchpcv};
        let atx_path = format!("{data}/igs14_L5copy.atx");
        if let Ok(pcvs) = read_antex(std::path::Path::new(&atx_path)) {
            let t = mrtk_core::time::Gtime::default();
            rtk.pcv_rover = searchpcv(0, "TRM59800.80", t, &pcvs).cloned();
            eprintln!(
                "rover pcv: {}",
                if rtk.pcv_rover.is_some() {
                    "TRM59800.80 loaded"
                } else {
                    "NOT FOUND"
                }
            );
        } else {
            eprintln!("atx load failed");
        }
    }
    let opt = SppOptions::default();

    let mut out = String::new();
    out.push_str("# sec x y z type ratio\n");
    let mut nf = 0usize;
    let mut nflt = 0usize;
    let mut nep = 0usize;
    for (robs, bobs) in repochs.iter().zip(bepochs.iter()) {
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
            nep += 1;
            if fixed {
                nf += 1;
            } else {
                nflt += 1;
            }
            let posvar = (rtk.p[0] + rtk.p[1 + NX] + rtk.p[2 + 2 * NX]) / 3.0;
            out.push_str(&format!(
                "{:.3} {:.4} {:.4} {:.4} {} {:.2} {:.4}\n",
                time.sec as f64 + time.frac,
                rr[0],
                rr[1],
                rr[2],
                if fixed { 1 } else { 2 },
                rtk.ratio,
                posvar
            ));
        }
    }
    std::fs::write("/tmp/vrs_rtk.pos", &out).expect("pos write");
    eprintln!("epochs run: {nep} fixed: {nf} float: {nflt}");
    println!("done");
}

fn read_base_pos(path: &str) -> [f64; 3] {
    let text = std::fs::read_to_string(path).unwrap_or_default();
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
