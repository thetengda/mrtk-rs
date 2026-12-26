//! upstream-oracle enhanced-SPP TDCP regression.
//!
//! Oracle: MRTKLIB `/tmp/tdcp_cprobe` linked against libmrtklib.a, PMODE_PPP_RTK,
//! broadcast ephemeris, rejethres=20, rejeminsat=7, err[5]=50, err[6]=0.5,
//! tdcp=1, tdcpjump=5, thresdop=1. The RINEX oracle lane is GPS-only: the
//! fixture's RINEX navigation health/availability does not represent the
//! realtime QZSS navigation arrival lane, so the bitwise oracle uses the GPS
//! satellites accepted by upstream.

use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::rinex_obs::{read_rinex_obs, Obs as RinexObs};
use mrtk_io::sig::satno2sysprn;
use mrtk_io::sigplan::obs2code;
use mrtk_nav::satpos::NavSys;
use mrtk_spp::spp::{pntpos_with_init_tdcp, SppObs, SppOptions, SppPrevSolution, SppTdcpState, NX};
use std::collections::BTreeMap;
use std::path::Path;

fn default_layout_gps(o: &RinexObs) -> ([f64; 3], [f64; 3], [f64; 3], [u8; 3]) {
    let (mut p, mut l, mut d, mut lli) = ([0.0; 3], [0.0; 3], [0.0; 3], [0u8; 3]);
    for slot in 0..mrtk_io::sig::NFREQ {
        let packed = o.code[slot];
        if packed == 0 {
            continue;
        }
        let label = [(packed >> 8) as u8 as char, (packed & 0xff) as u8 as char]
            .iter()
            .collect::<String>();
        let code = obs2code(label.trim());
        if code == 0 {
            continue;
        }
        // upstream default GPS layout: L1/L2/L5 at slots 0/1/2
        let dst = match mrtk_io::sigplan::code2freq_num(code) {
            1 => 0,
            2 => 1,
            5 => 2,
            _ => continue,
        };
        p[dst] = o.p[slot];
        l[dst] = o.l[slot];
        d[dst] = o.d[slot];
        lli[dst] = o.lli[slot];
    }
    (p, l, d, lli)
}

#[test]
fn tdcp_velocity_and_jump_rejection_match_upstream_gps_oracle() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../mrtk-ppprtk/tests");
    let rinex = read_rinex_obs(Path::new(&format!("{dir}/0627239Q.obs"))).unwrap();
    let nav = read_rinex_nav(Path::new(&format!("{dir}/sept_2019239.nav"))).unwrap();
    let mut epochs: BTreeMap<i64, Vec<SppObs>> = BTreeMap::new();
    for o in &rinex {
        let Some((sys, _)) = satno2sysprn(o.sat) else {
            continue;
        };
        if sys != NavSys::Gps {
            continue;
        }
        let (p, l, d, lli) = default_layout_gps(o);
        if p[0] == 0.0 {
            continue;
        }
        epochs.entry(o.time.sec).or_default().push(SppObs {
            time: o.time,
            sat: o.sat,
            sys,
            p: p[0],
            snr: o.snr[0],
            snr2: 0.0,
            freq2_idx: 1,
            code: 0,
            code2: 0,
            p2: p[1],
            l: l[0],
            d: d[0],
            lli: lli[0],
        });
    }

    let mut opt = SppOptions {
        use_iflc: true,
        tdcp: true,
        tdcpjump: 5.0,
        thresdop: 1.0,
        rejethres: 20.0,
        rejeminsat: 7,
        ..Default::default()
    };
    opt.err[5] = 50.0;
    opt.err[6] = 0.5;
    let ion = nav.ion_gps;
    let mut x0 = [0.0; NX];
    let mut state = SppTdcpState::default();
    let mut prev = SppPrevSolution::default();

    let expected = [
        (
            1,
            -3957237.289,
            3310368.828,
            3737529.987,
            -0.0379,
            0.0251,
            0.0239,
        ),
        (
            1,
            -3957234.146,
            3310366.710,
            3737528.628,
            -0.0569,
            0.0293,
            0.0108,
        ),
        (
            1,
            -3957234.571,
            3310366.830,
            3737526.556,
            -0.0553,
            0.0314,
            0.0060,
        ),
        (
            1,
            -3957236.698,
            3310368.600,
            3737529.460,
            -0.0581,
            0.0263,
            0.0101,
        ),
        (
            1,
            -3957237.072,
            3310369.633,
            3737529.449,
            -0.0584,
            0.0342,
            0.0066,
        ),
        (
            1,
            -3957238.733,
            3310370.752,
            3737532.646,
            -0.0608,
            0.0304,
            0.0102,
        ),
        (
            0,
            -3957236.268,
            3310367.838,
            3737529.392,
            -0.0540,
            0.0311,
            0.0057,
        ),
        (
            1,
            -3957235.529,
            3310368.611,
            3737528.090,
            -0.0675,
            0.0348,
            0.0118,
        ),
        (
            1,
            -3957235.043,
            3310367.240,
            3737527.538,
            -0.0562,
            0.0291,
            0.0080,
        ),
        (
            1,
            -3957233.478,
            3310368.188,
            3737527.596,
            -0.0555,
            0.0310,
            0.0087,
        ),
    ];

    for (k, ((_, obs), exp)) in epochs.iter().take(expected.len()).zip(expected).enumerate() {
        let sol = pntpos_with_init_tdcp(obs, &nav, &opt, &ion, &mut x0, &mut state, &prev)
            .unwrap_or_else(|| panic!("epoch {k} solver failure"));
        assert_eq!(!sol.rejected, exp.0 == 1, "epoch {k} acceptance");
        assert_eq!(sol.ns, 6, "epoch {k} satellite count");
        for (got, want) in [(sol.rr[0], exp.1), (sol.rr[1], exp.2), (sol.rr[2], exp.3)] {
            assert!((got - want).abs() < 5e-4, "epoch {k} pos {got} vs {want}");
        }
        for (got, want) in [
            (sol.vel[0], exp.4),
            (sol.vel[1], exp.5),
            (sol.vel[2], exp.6),
        ] {
            assert!((got - want).abs() < 2e-4, "epoch {k} vel {got} vs {want}");
        }
        // upstream snapshots sol->time after receiver-clock correction, even
        // when the epoch is subsequently rejected by the jump gate
        prev = SppPrevSolution {
            time: sol.time,
            rr: sol.rr,
            valid: true,
        };
    }
}
