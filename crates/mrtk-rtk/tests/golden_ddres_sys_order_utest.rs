//! golden reproduction of upstream ddres constellation ordering: the outer
//! loop is constellation group (m), then observation type/frequency. Within a
//! mixed GPS/QZSS epoch all GPS DD rows therefore precede all QZSS rows, and
//! each group differences only against its own reference satellite.

use mrtk_io::rinex_obs::Obs;
use mrtk_rtk::rtk::{ddres_x, ib, Rtk, RtkOptions, NFREQ, NX};

#[test]
fn ddres_orders_rows_by_upstream_constellation_group_then_frequency() {
    let pos = [-3961904.0, 3348994.0, 3698211.0];
    let mut rtk = Rtk::new(pos, RtkOptions::default());
    let sat = [1i32, 2, 96, 97];
    let sysbits = [1u8, 1, 16, 16];
    let ns = sat.len();
    let iu = [0usize, 1, 2, 3];
    let ir = iu;
    let nf = NFREQ;
    let mut y = vec![0.0f64; ns * 2 * nf * 2];
    let mut e = vec![0.0f64; ns * 2 * 3];
    let mut azel = vec![0.0f64; ns * 2 * 2];
    let freq = vec![1.57542e9f64; ns * 2 * nf];
    let elevations = [80.0f64, 50.0, 70.0, 40.0];
    for i in 0..ns {
        rtk.ssat[sat[i] as usize - 1].sys = sysbits[i];
        for r in 0..2 {
            let o = i + r * ns;
            for k in 0..nf * 2 {
                y[k + o * nf * 2] = 1.0;
            }
            // this ordering oracle exercises the legacy dual-frequency rows;
            // keep the widened third frequency absent like an empty obs slot.
            y[2 + o * nf * 2] = 0.0;
            y[5 + o * nf * 2] = 0.0;
            azel[1 + o * 2] = elevations[i].to_radians();
            e[2 + o * 3] = 1.0;
        }
    }
    for (i, offsets) in [
        (1usize, [0.125, 0.25, 0.5, 1.0]),
        (3usize, [2.0, 4.0, 8.0, 16.0]),
    ] {
        // phase L1/L2 then code L1/L2 in the widened nf=3 layout.
        for (k, offset) in [0usize, 1, nf, nf + 1].into_iter().zip(offsets) {
            y[k + iu[i] * nf * 2] += offset;
        }
    }

    let mut x = vec![0.0f64; NX];
    x[0] = pos[0] + 10.0;
    x[1] = pos[1] + 10.0;
    x[2] = pos[2] + 10.0;
    let mut p = vec![0.0f64; NX * NX];
    for &s in &sat {
        for f in 0..nf {
            let b = ib(s, f);
            p[b + b * NX] = 1.0;
        }
    }
    let rover_vec: Vec<Obs> = sat
        .iter()
        .map(|&s| Obs {
            sat: s,
            ..Default::default()
        })
        .collect();
    let rover: Vec<&Obs> = rover_vec.iter().collect();
    let base: Vec<&Obs> = rover.clone();
    rtk.ssat[2].resp[0] = 9.0;
    rtk.ssat[2].resc[0] = 9.0;
    let (v, _h, _r, nv, nb, _vflg) = ddres_x(
        &mut rtk,
        &rover,
        &base,
        0.0,
        &x,
        Some(&p),
        &y,
        &e,
        &azel,
        &freq,
        &sat,
        &iu,
        &ir,
        ns,
    );

    assert_eq!(rtk.ssat[0].resp, [0.0; NFREQ]);
    assert_eq!(rtk.ssat[0].resc, [0.0; NFREQ]);
    assert_eq!(rtk.ssat[1].resc, [-0.125, -0.25, 0.0]);
    assert_eq!(rtk.ssat[1].resp, [-0.5, -1.0, 0.0]);
    assert_eq!(rtk.ssat[96].resc, [-2.0, -4.0, 0.0]);
    assert_eq!(rtk.ssat[96].resp, [-8.0, -16.0, 0.0]);
    assert_eq!(rtk.ssat[2].resp[0], 0.0, "ddres clears stale residuals");
    assert_eq!(rtk.ssat[2].resc[0], 0.0, "ddres clears stale residuals");
    assert_eq!(nv, 8);
    assert_eq!(nb, [2, 2, 0, 2, 2, 0]);
    assert_eq!(
        &v[..8],
        &[-0.125, -0.25, -0.5, -1.0, -2.0, -4.0, -8.0, -16.0],
        "upstream orders GPS rows (all frequencies/types) before QZSS rows"
    );
}
