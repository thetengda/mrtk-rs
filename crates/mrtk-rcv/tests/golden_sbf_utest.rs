//! fidelity: utest_sbf_type2_doppler.c — type-2 Doppler derives from the
//! type-1 master scaled by the TRUE frequency ratio, independent of the
//! signal-plan slot layout: a GPS L2+L5 plan (no L1 band) must reproduce the
//! default-plan Doppler bit-exactly.

use mrtk_rcv::sbf::{input_sbf, sig2idx, svid2sat, Raw, SYS_GPS};
use mrtk_rtcm::msm::{set_obsdef, sigplan_default, SigPlan, MAXFREQ, NEXOBS, NFREQ};

fn blk_id(blk: &[u8]) -> u16 {
    ((blk[4] as u16) | ((blk[5] as u16) << 8)) & 0x1FFF
}
fn blk_len(blk: &[u8]) -> usize {
    (blk[6] as usize) | ((blk[7] as usize) << 8)
}

fn decode(blk: &[u8], plan: Option<&SigPlan>, raw: &mut Raw) -> i32 {
    *raw = Raw::default();
    if let Some(p) = plan {
        raw.sigplan = p.clone();
    }
    let mut ret = 0;
    for i in 0..blk_len(blk) {
        ret = input_sbf(raw, blk[i]);
    }
    ret
}

fn sys_of(sat: i32) -> i32 {
    match sat {
        1..=32 => SYS_GPS,
        _ => 0,
    }
}

#[test]
fn golden_sbf_type2_doppler() {
    let buf = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/sbfqzs_g5.sbf"
    ))
    .expect("sbfqzs_g5.sbf");
    let mut blk: Option<&[u8]> = None;
    let mut j = 0usize;
    while j + 8 <= buf.len() && blk.is_none() {
        let l = blk_len(&buf[j..]);
        if l < 8 {
            break;
        }
        if blk_id(&buf[j..]) == 4027 {
            blk = Some(&buf[j..j + l]);
        }
        j += l;
    }
    let blk = blk.expect("read the MeasEpoch of sbfqzs_g5.sbf");

    let mut plan = sigplan_default();
    let fn_l2l5: [i32; MAXFREQ] = [2, 5, 0, 0, 0, 0, 0];
    set_obsdef(&mut plan, SYS_GPS, &fn_l2l5);

    let mut def = Raw::default();
    assert_eq!(
        decode(blk, None, &mut def),
        1,
        "decoded with the default plan"
    );
    let mut sel = Raw::default();
    assert_eq!(
        decode(blk, Some(&plan), &mut sel),
        1,
        "decoded with the GPS L2+L5 plan"
    );

    let _ = (sig2idx, svid2sat);
    let mut n = 0;
    let mut nok = 0;
    for i in 0..sel.obs.n {
        let d = &sel.obs.data[i];
        if sys_of(d.sat) != SYS_GPS {
            continue;
        }
        for k in 0..NFREQ + NEXOBS {
            if d.code[k] == 0 || d.p[k] == 0.0 {
                continue;
            }
            /* the code must be in the L2/L5 plan to matter here */
            /* find the same sat+code in the default-plan decode */
            let mut dd = f64::NAN;
            for i2 in 0..def.obs.n {
                if def.obs.data[i2].sat != d.sat {
                    continue;
                }
                for j2 in 0..NFREQ + NEXOBS {
                    if def.obs.data[i2].code[j2] == d.code[k] && def.obs.data[i2].p[j2] != 0.0 {
                        dd = def.obs.data[i2].d[j2];
                    }
                }
            }
            if dd.is_nan() || dd == 0.0 {
                continue;
            }
            n += 1;
            if d.d[k] as f32 == dd as f32 {
                nok += 1;
            }
        }
    }
    assert!(n > 0, "GPS L2/L5 signals stored without the L1 band: {n}");
    assert_eq!(
        nok, n,
        "their Doppler equals the default-plan Doppler ({nok}/{n})"
    );
}
