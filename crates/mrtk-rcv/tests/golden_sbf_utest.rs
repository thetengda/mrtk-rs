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

/// fidelity: upstream C decode of the first MeasEpoch of sbfqzs_g5.sbf. The
/// oracle is generated with MRTKLIB b9bf input_raw(STRFMT_SEPT) and stores
/// round-trip decimal floating-point fields, so the comparison is exact for
/// pseudorange/carrier and for the upstream float-quantized Doppler values.
#[test]
fn golden_sbf_first_measepoch_exact_upstream_oracle() {
    use std::collections::BTreeMap;

    let buf = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/sbfqzs_g5.sbf"
    ))
    .expect("sbfqzs_g5.sbf");
    let oracle = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/sbfqzs_g5_first_measepoch_upstream.txt"
    ))
    .expect("upstream first-epoch oracle");

    let mut expected_n = None;
    let mut expected = BTreeMap::new();
    for line in oracle.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        let sat: i32 = f[1].strip_prefix("sat=").unwrap().parse().unwrap();
        let k: usize = f[2].strip_prefix("k=").unwrap().parse().unwrap();
        let code: u8 = f[3].strip_prefix("code=").unwrap().parse().unwrap();
        let p: f64 = f[4].strip_prefix("P=").unwrap().parse().unwrap();
        let l: f64 = f[5].strip_prefix("L=").unwrap().parse().unwrap();
        let d: f64 = f[6].strip_prefix("D=").unwrap().parse().unwrap();
        let snr: u16 = f[7].strip_prefix("SNR=").unwrap().parse().unwrap();
        let lli: u8 = f[8].strip_prefix("LLI=").unwrap().parse().unwrap();
        expected.insert((sat, k, code), (p, l, d, snr, lli));
    }
    for line in oracle.lines().take(1) {
        expected_n = Some(
            line.split_whitespace()
                .find_map(|x| x.strip_prefix("n="))
                .unwrap()
                .parse::<usize>()
                .unwrap(),
        );
    }

    let mut raw = Raw::default();
    let mut ret = 0;
    for &b in &buf {
        ret = input_sbf(&mut raw, b);
        if ret == 1 {
            break;
        }
    }
    assert_eq!(ret, 1, "decode first MeasEpoch");
    assert_eq!(raw.obs.n, expected_n.unwrap(), "decoded satellite count");

    let actual: BTreeMap<(i32, usize, u8), (f64, f64, f64, u16, u8)> = (0..raw.obs.n)
        .flat_map(|i| {
            let d = &raw.obs.data[i];
            (0..NFREQ + NEXOBS).filter_map(move |k| {
                (d.code[k] != 0).then_some((
                    (d.sat, k, d.code[k]),
                    (d.p[k], d.l[k], d.d[k], d.snr[k], d.lli[k]),
                ))
            })
        })
        .collect();
    assert_eq!(
        actual.len(),
        expected.len(),
        "decoded nonzero measurement row count"
    );
    let missing: Vec<_> = expected
        .keys()
        .filter(|k| !actual.contains_key(*k))
        .collect();
    let extra: Vec<_> = actual
        .keys()
        .filter(|k| !expected.contains_key(*k))
        .collect();
    assert!(missing.is_empty(), "missing upstream rows: {missing:?}");
    assert!(extra.is_empty(), "rows absent upstream: {extra:?}");
    for (key, expected_row) in &expected {
        assert_eq!(
            actual[key], *expected_row,
            "measurement mismatch at {key:?}"
        );
    }
}

/// fidelity: upstream MAXOBS=96 capacity in decode_measepoch. The synthetic
/// frame carries 66 valid satellites (32 GPS + 24 GLONASS + 10 QZSS); upstream
/// accepts all 66 while a 64-slot shared observation buffer truncates the tail.
#[test]
fn sbf_measepoch_accepts_more_than_64_satellites() {
    use mrtk_rcv::sbf::rtk_crc16;

    fn le_u16(v: u16, out: &mut [u8]) {
        out.copy_from_slice(&v.to_le_bytes());
    }
    fn le_u32(v: u32, out: &mut [u8]) {
        out.copy_from_slice(&v.to_le_bytes());
    }

    let mut svs = Vec::new();
    for sv in 1..=32 {
        svs.push((sv, 0u8)); /* GPS L1C/A */
    }
    for sv in 38..=61 {
        svs.push((sv, 8u8)); /* GLO L1C/A */
    }
    for sv in 181..=190 {
        svs.push((sv, 6u8)); /* QZS L1C/A */
    }
    assert_eq!(svs.len(), 66);

    let len = 14 + 6 + svs.len() * 20;
    let mut blk = vec![0u8; len];
    blk[0] = 0x24;
    blk[1] = 0x40;
    le_u16(4027, &mut blk[4..6]);
    le_u16(len as u16, &mut blk[6..8]);
    le_u32(1000, &mut blk[8..12]);
    le_u16(2328, &mut blk[12..14]);
    blk[14] = svs.len() as u8;
    blk[15] = 20;
    blk[16] = 0;
    let mut p = 20;
    for (i, (sv, sig)) in svs.iter().enumerate() {
        blk[p + 1] = *sig;
        blk[p + 2] = *sv;
        let ms = 3_000_000_000u32 + (i as u32) * 1000;
        le_u32(ms, &mut blk[p + 4..p + 8]);
        le_u32(100000, &mut blk[p + 8..p + 12]);
        blk[p + 15] = 200;
        le_u16(1, &mut blk[p + 16..p + 18]);
        blk[p + 19] = 0;
        p += 20;
    }
    let crc = rtk_crc16(&blk[4..]);
    le_u16(crc, &mut blk[2..4]);

    let mut raw = Raw::default();
    let mut ret = 0;
    for &b in &blk {
        ret = input_sbf(&mut raw, b);
    }
    assert_eq!(ret, 1, "synthetic MeasEpoch decode");
    assert_eq!(
        raw.obs.n, 66,
        "upstream MAXOBS=96 accepts the 66th satellite"
    );
    assert_eq!(raw.obs.data[65].sat, 105, "last QZSS satellite retained");
}

/// fidelity: utest_glo_l2_pri.c — GLONASS L2 code priority: default L2C/A in
/// slot 1 else L2P; -RL2P/-RL2C receiver options and sigcfg override
mod glo_l2_pri {
    use mrtk_rcv::sbf::{
        input_sbf, obs_selcode, raw_glol2code, raw_selglol2, Raw, CODE_L1C, CODE_L2C, CODE_L2P,
    };
    use mrtk_rtcm::msm::{sigplan_default, NEXOBS, NFREQ};

    const NSLOT: usize = NFREQ + NEXOBS;
    const LLI_SLIP: u8 = 1;

    fn blk_id(blk: &[u8]) -> u16 {
        ((blk[4] as u16) | ((blk[5] as u16) << 8)) & 0x1FFF
    }
    fn blk_len(blk: &[u8]) -> usize {
        (blk[6] as usize) | ((blk[7] as usize) << 8)
    }
    fn decode(blk: &[u8], opt: &str) -> Raw {
        let mut raw = Raw::default();
        raw.opt = opt.to_string();
        let mut ret = 0;
        for i in 0..blk_len(blk) {
            ret = input_sbf(&mut raw, blk[i]);
        }
        assert_eq!(ret, 1, "decode ret opt={opt}");
        raw
    }
    fn slot_of(d: &mrtk_rtcm::msm::Obsd, code: u8) -> i32 {
        for k in 0..NSLOT {
            if d.code[k] == code {
                return k as i32;
            }
        }
        -1
    }
    fn pr(raw: &Raw, sat: i32, code: u8) -> f64 {
        for i in 0..raw.obs.n {
            if raw.obs.data[i].sat != sat {
                continue;
            }
            let k = slot_of(&raw.obs.data[i], code);
            if k >= 0 {
                return raw.obs.data[i].p[k as usize];
            }
        }
        0.0
    }
    fn glo_sat(prn: i32) -> i32 {
        32 + prn
    }
    fn is_glo(sat: i32) -> bool {
        (33..=59).contains(&sat)
    }

    #[test]
    fn golden_glo_l2_pri() {
        /* part1 — real capture: default L2C/A in slot 1, options force choice */
        let buf = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/sbfqzs_g5.sbf"
        ))
        .unwrap();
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
        let blk = blk.expect("read the MeasEpoch");
        let def = decode(blk, "");
        let legacy = decode(blk, "-RL2P");
        let conly = decode(blk, "-RL2C");
        let mut nglo = 0;
        let mut ok_def = 0;
        let mut ok_val = 0;
        let mut ok_p = 0;
        let mut ok_c = 0;
        for i in 0..def.obs.n {
            let d = &def.obs.data[i];
            let sat = d.sat;
            if !is_glo(sat) {
                continue;
            }
            nglo += 1;
            if slot_of(d, CODE_L2C) == 1 || (slot_of(d, CODE_L2C) < 0 && slot_of(d, CODE_L2P) == 1)
            {
                ok_def += 1;
            }
            if pr(&def, sat, CODE_L2C) == pr(&legacy, sat, CODE_L2C)
                && pr(&def, sat, CODE_L2P) == pr(&legacy, sat, CODE_L2P)
            {
                ok_val += 1;
            }
            for j2 in 0..legacy.obs.n {
                if legacy.obs.data[j2].sat != sat {
                    continue;
                }
                if slot_of(&legacy.obs.data[j2], CODE_L2P) == 1
                    || slot_of(&legacy.obs.data[j2], CODE_L2P) < 0
                {
                    ok_p += 1;
                }
            }
            let mut has_p = false;
            for j2 in 0..conly.obs.n {
                if conly.obs.data[j2].sat != sat {
                    continue;
                }
                if slot_of(&conly.obs.data[j2], CODE_L2P) >= 0 {
                    has_p = true;
                }
            }
            if !has_p {
                ok_c += 1;
            }
        }
        assert!(nglo > 0, "GLONASS satellites present");
        assert_eq!(
            ok_def, nglo,
            "default: slot 1 holds L2C/A, or L2P without L2C/A"
        );
        assert_eq!(
            ok_val, nglo,
            "default: P of 2C/2P equal to the -RL2P decode"
        );
        assert_eq!(ok_p, nglo, "-RL2P: slot 1 holds L2P where tracked");
        assert_eq!(ok_c, nglo, "-RL2C: no L2P stored");

        /* part1b — mosaic-CLAS capture: L2C/A only, legacy slot stays empty */
        let blk2 = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/sbfglo_mcla.sbf"
        ))
        .unwrap();
        assert!(
            blk2.len() > 8 && blk_id(&blk2) == 4027,
            "mcla is one MeasEpoch"
        );
        let def2 = decode(&blk2, "");
        let legacy2 = decode(&blk2, "-RL2P");
        let mut nglo2 = 0;
        let mut ok_def2 = 0;
        let mut ok_p2 = 0;
        for i in 0..def2.obs.n {
            let d = &def2.obs.data[i];
            if !is_glo(d.sat) || slot_of(d, CODE_L2C) < 0 {
                continue;
            }
            nglo2 += 1;
            if slot_of(d, CODE_L2C) == 1 && slot_of(d, CODE_L2P) < 0 {
                ok_def2 += 1;
            }
        }
        for i in 0..legacy2.obs.n {
            let d = &legacy2.obs.data[i];
            if !is_glo(d.sat) || slot_of(d, CODE_L2C) < 0 {
                continue;
            }
            if d.code[1] == 0 {
                ok_p2 += 1;
            }
        }
        assert!(nglo2 > 0, "mcla GLONASS with L2C/A: {nglo2}");
        assert_eq!(ok_def2, nglo2, "mcla default: L2C/A in slot 1");
        assert_eq!(ok_p2, nglo2, "mcla -RL2P: slot 1 empty, single-frequency");

        /* part2/3/4 — synthetic obs_selcode / selglol2 unit semantics */
        part23();
        part4();
    }

    fn legacy_rec(d: &mut mrtk_rtcm::msm::Obsd, sat: i32, has_c: bool, has_p: bool) {
        *d = mrtk_rtcm::msm::Obsd::default();
        d.sat = sat;
        d.code[0] = CODE_L1C;
        d.p[0] = 1.0;
        if has_p {
            d.code[1] = CODE_L2P;
            d.p[1] = 10.0;
        }
        if has_c {
            d.code[NFREQ + 1] = CODE_L2C;
            d.p[NFREQ + 1] = 20.0;
        }
    }

    fn part23() {
        let glo = glo_sat(5);
        let gps = 5i32;
        let plan = sigplan_default();
        let mut prev: Option<[[u8; NSLOT]; 256]> = None;
        /* part2 — selcode arbitration moves values with their codes */
        let mut d: Vec<mrtk_rtcm::msm::Obsd> = vec![mrtk_rtcm::msm::Obsd::default(); 3];
        d[0].sat = glo;
        d[0].code[0] = CODE_L1C;
        d[0].p[0] = 1.0;
        d[0].code[NFREQ + 2] = CODE_L2P;
        d[0].p[NFREQ + 2] = 2.0;
        d[0].l[NFREQ + 2] = 3.0;
        d[0].d[NFREQ + 2] = 4.0;
        d[0].snr[NFREQ + 2] = 5;
        d[0].lli[NFREQ + 2] = 1;
        d[1].sat = glo;
        d[1].code[1] = CODE_L2P;
        d[1].p[1] = 10.0;
        d[1].code[NFREQ + 1] = CODE_L2C;
        d[1].p[NFREQ + 1] = 20.0;
        d[1].lli[NFREQ + 1] = 2;
        d[2].sat = gps;
        d[2].code[1] = mrtk_rtcm::msm::CODE_L2W;
        d[2].p[1] = 30.0;
        d[2].code[NFREQ + 1] = mrtk_rtcm::msm::CODE_L2W - 3; /* L2L=17 */
        d[2].p[NFREQ + 1] = 40.0;
        obs_selcode(&mut d, 3, 1, "", &plan, &mut prev);
        assert!(
            d[0].code[1] == CODE_L2P && d[0].code[NFREQ + 2] == 0,
            "L2P alone moves into the empty slot 1"
        );
        assert!(
            d[0].p[1] == 2.0 && d[0].l[1] == 3.0 && d[0].snr[1] == 5 && d[0].lli[1] == 1,
            "values move with it"
        );
        assert!(
            d[0].code[0] == CODE_L1C && d[0].p[0] == 1.0,
            "slot 0 untouched"
        );
        assert!(
            d[1].code[1] == CODE_L2C && d[1].p[1] == 20.0 && d[1].lli[1] == 2,
            "L2C/A swapped into slot 1"
        );
        assert!(
            d[1].code[NFREQ + 1] == CODE_L2P && d[1].p[NFREQ + 1] == 10.0,
            "L2P swapped into the extended slot"
        );
        assert!(
            d[2].code[1] == mrtk_rtcm::msm::CODE_L2W && d[2].p[1] == 30.0,
            "GPS untouched"
        );
        obs_selcode(&mut d, 3, 1, "-RL2P", &plan, &mut prev);
        assert!(
            d[1].code[1] == CODE_L2P && d[1].p[1] == 10.0,
            "-RL2P: L2P back in slot 1"
        );
        assert!(d[0].code[1] == CODE_L2P, "-RL2P: lone L2P stays");

        /* part3 — code changes epoch LLI slips through the prev tracking */
        let sat = glo_sat(7);
        let mut prev = Some([[0u8; NSLOT]; 256]);
        let mut d = mrtk_rtcm::msm::Obsd::default();
        let one = |d: &mut mrtk_rtcm::msm::Obsd, prev: &mut Option<[[u8; NSLOT]; 256]>| {
            let mut arr = vec![*d];
            obs_selcode(&mut arr, 1, 1, "", &plan, prev);
            *d = arr[0];
        };
        legacy_rec(&mut d, sat, true, true);
        one(&mut d, &mut prev);
        assert!(
            d.code[1] == CODE_L2C && (d.lli[1] & LLI_SLIP) == 0,
            "epoch 1: L2C/A in slot 1, no slip"
        );
        legacy_rec(&mut d, sat, true, true);
        one(&mut d, &mut prev);
        assert!(
            (d.lli[1] & LLI_SLIP) == 0 && (d.lli[NFREQ + 1] & LLI_SLIP) == 0,
            "epoch 2: same codes, no slip"
        );
        legacy_rec(&mut d, sat, false, true);
        one(&mut d, &mut prev);
        assert!(
            d.code[1] == CODE_L2P && (d.lli[1] & LLI_SLIP) != 0,
            "epoch 3: L2P takes slot 1 with LLI_SLIP"
        );
        assert!((d.lli[0] & LLI_SLIP) == 0, "epoch 3: slot 0 not flagged");
        legacy_rec(&mut d, sat, false, true);
        one(&mut d, &mut prev);
        assert!(
            d.code[1] == CODE_L2P && (d.lli[1] & LLI_SLIP) == 0,
            "epoch 4: L2P stays, no slip"
        );
        legacy_rec(&mut d, sat, true, true);
        one(&mut d, &mut prev);
        assert!(
            d.code[1] == CODE_L2C && (d.lli[1] & LLI_SLIP) != 0,
            "epoch 5: L2C/A back with LLI_SLIP"
        );
        assert!(
            d.code[NFREQ + 1] == CODE_L2P && (d.lli[NFREQ + 1] & LLI_SLIP) == 0,
            "epoch 5: L2P back in extended slot, no slip"
        );
    }

    fn part4() {
        let sat = glo_sat(9);
        let mut raw = Raw::default();
        raw.obs.n = 1;
        legacy_rec(&mut raw.obs.data[0], sat, true, true);
        raw_selglol2(&mut raw);
        assert_eq!(
            raw.obs.data[0].code[1], CODE_L2C,
            "no signals: L2C/A in slot 1"
        );
        raw.sigcfg_set = true;
        raw.sigcfg_glo_g2_pref = CODE_L2P;
        legacy_rec(&mut raw.obs.data[0], sat, true, true);
        raw.obs.n = 1;
        raw_selglol2(&mut raw);
        assert_eq!(
            raw.obs.data[0].code[1], CODE_L2P,
            "signals R2P: L2P stays in slot 1"
        );
        assert_eq!(raw_glol2code(&raw), CODE_L2P, "glol2code R2P");
        raw.opt = "-RL2C".into();
        legacy_rec(&mut raw.obs.data[0], sat, true, true);
        raw_selglol2(&mut raw);
        assert_eq!(
            raw.obs.data[0].code[1], CODE_L2P,
            "signals R2P over -RL2C: L2P stays"
        );
        raw.sigcfg_glo_g2_pref = CODE_L2C;
        raw.opt = "-RL2P".into();
        legacy_rec(&mut raw.obs.data[0], sat, true, true);
        raw_selglol2(&mut raw);
        assert_eq!(
            raw.obs.data[0].code[1], CODE_L2C,
            "signals R2C over -RL2P: L2C/A in slot 1"
        );
    }
}
