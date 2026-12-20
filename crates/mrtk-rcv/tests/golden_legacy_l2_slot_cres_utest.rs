//! fidelity: utest_legacy_l2_slot.c crescent bin 76 segment — G05 L1C/A+L2P
//! decodes under default/moved/dropped signal plans with exact slot moves.
//! (The RTCM 1004/1012 segment is reproduced in golden_legacy_rtcm_utest)

use mrtk_rcv::cres::*;
use mrtk_rcv::sbf::Raw;
use mrtk_rtcm::msm::{sigplan_default, SigPlan, MAXFREQ};

const CRES_PAYLOAD: usize = 448;
const CRES_LEN: usize = CRES_PAYLOAD + 12;
const CODE_L1C: u8 = 1;
const CODE_L2P: u8 = 19;
const NFREQ: usize = 5;

fn put_u4(p: &mut [u8], off: usize, v: u32) {
    p[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
fn put_u2(p: &mut [u8], off: usize, v: u16) {
    p[off..off + 2].copy_from_slice(&v.to_le_bytes());
}

fn cres_frame() -> [u8; CRES_LEN] {
    let mut buff = [0u8; CRES_LEN];
    let tow = 302400.0f64;
    let week = 2447u16;
    let pr1msb = 21000000u32 / 256;
    buff[0..4].copy_from_slice(b"$BIN");
    put_u2(&mut buff, 4, 76);
    put_u2(&mut buff, 6, CRES_PAYLOAD as u16);
    buff[8..16].copy_from_slice(&tow.to_le_bytes());
    put_u2(&mut buff, 16, week);
    let p = 8 + 16; /* payload base + 16 header fields */
    /* satellite 0: G05, L1 C/A in L1CASatObs[0], L2P in L2PSatObs[0] */
    put_u4(&mut buff, p + 324, 5 | (pr1msb << 13));
    put_u4(&mut buff, p + 144, 0x00000300); /* SNR count, no slip */
    put_u4(&mut buff, p + 148, 0x00000400); /* doppler */
    put_u4(&mut buff, p + 152, 0x12340040); /* phase bits | pseudorange fraction (0.25 m) */
    put_u4(&mut buff, p + 0, 0x00000200);
    put_u4(&mut buff, p + 4, 0x00000400);
    put_u4(&mut buff, p + 8, 0x567804C0); /* pseudorange fraction 4.75 m */
    let mut sum = 0u16;
    for i in 8..CRES_LEN - 4 {
        sum = sum.wrapping_add(buff[i] as u16);
    }
    buff[CRES_LEN - 4] = (sum & 0xFF) as u8;
    buff[CRES_LEN - 3] = (sum >> 8) as u8;
    buff[CRES_LEN - 2] = 0x0D;
    buff[CRES_LEN - 1] = 0x0A;
    buff
}

const PLAN_DEFAULT: usize = 0;
const PLAN_MOVED: usize = 1;
const PLAN_DROPPED: usize = 2;

fn set_plan(which: usize) -> SigPlan {
    let gps_moved: [u8; MAXFREQ] = [1, 5, 2, 0, 0, 0, 0];
    let gps_dropped: [u8; MAXFREQ] = [1, 5, 0, 0, 0, 0, 0];
    let mut plan = sigplan_default();
    if which == PLAN_MOVED {
        plan.freq_num[0] = gps_moved;
    } else if which == PLAN_DROPPED {
        plan.freq_num[0] = gps_dropped;
    }
    plan
}

fn cres_decode(which: usize) -> Option<mrtk_rtcm::msm::Obsd> {
    let mut raw = Raw::default();
    raw.sigplan = set_plan(which);
    let frame = cres_frame();
    let mut ret = 0;
    for &b in frame.iter() {
        ret = input_cres(&mut raw, b);
    }
    if ret == 1 {
        raw.obs
            .data
            .iter()
            .take(raw.obs.n)
            .find(|d| d.sat == 5)
            .cloned()
    } else {
        None
    }
}

#[test]
fn golden_cres_bin76_slot_moves() {
    let want: [[i32; 2]; 3] = [[0, 1], [0, 2], [0, -1]];
    let label = ["default", "L2 moved", "L2 dropped"];
    let refd = cres_decode(PLAN_DEFAULT).expect("bin 76 decodes G05 under the default plan");
    assert!(
        refd.code[0] == CODE_L1C
            && refd.code[1] == CODE_L2P
            && refd.p[0] != 0.0
            && refd.p[1] != 0.0,
        "default plan: L1C in slot 0 and L2P in slot 1"
    );
    for w in PLAN_MOVED..=PLAN_DROPPED {
        let d = cres_decode(w).unwrap_or_else(|| panic!("bin 76 decodes G05 ({})", label[w]));
        for k in 0..NFREQ {
            let mut f: i32 = -1;
            for j in 0..2 {
                if want[w][j] == k as i32 {
                    f = j as i32;
                }
            }
            if f >= 0 {
                let f = f as usize;
                assert!(
                    d.code[k] == refd.code[f]
                        && d.p[k] == refd.p[f]
                        && d.l[k] == refd.l[f]
                        && d.snr[k] == refd.snr[f],
                    "{}: slot {k} holds {} as decoded under the default plan",
                    label[w],
                    mrtk_rtcm::msm::code2obs(refd.code[f])
                );
            } else {
                assert!(
                    d.code[k] == 0 && d.p[k] == 0.0 && d.l[k] == 0.0 && d.snr[k] == 0,
                    "{}: slot {k} empty (no band in the plan)",
                    label[w]
                );
            }
        }
    }
}
