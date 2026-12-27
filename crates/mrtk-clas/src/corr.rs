//! correction snapshot assembly — fidelity port of clas_bank_get_close and the
//! stec/zwd grid data helpers (mrtk_clas.c). the corr struct is the positioning-
//! time view: per-satellite orbit/clock/bias corrections plus per-grid trop/stec.

use crate::atmos::CLAS_MAX_GP;
use crate::bank::{
    add_base_value, corr_bias_slot, sub_get_close_cssr, sub_get_close_cssr_realtime, BankCtrl,
};
use crate::ssr::{MAXCODE, MAXSAT};

pub const CLAS_CSSRINVALID: f64 = -10000.0;

#[derive(Clone, Copy, Default)]
pub struct StecData {
    pub flag: u8,
    pub time_gps_s: f64,
    pub sat: u8,
    pub slip: u8,
    pub iono: f32,
    pub rate: f32,
    pub rms: f32,
    pub quality: f32,
}

#[derive(Clone, Copy, Default)]
pub struct ZwdData {
    pub time_gps_s: f64,
    pub valid: u8,
    pub zwd: f32,
    pub ztd: f32,
    pub quality: f32,
    pub rms: f32,
}

/// per-grid stec series + position
#[derive(Clone)]
pub struct StecGrid {
    pub pos: [f64; 3],
    pub data: Vec<StecData>,
}

impl Default for StecGrid {
    fn default() -> Self {
        StecGrid {
            pos: [0.0; 3],
            data: Vec::new(),
        }
    }
}

#[derive(Clone, Default)]
pub struct ZwdGrid {
    pub pos: [f32; 3],
    pub data: Option<ZwdData>,
}

/// fidelity: clas_corr_t — assembled correction snapshot
#[derive(Clone)]
pub struct ClasCorr {
    pub stec: Vec<StecGrid>,
    pub zwd: Vec<ZwdGrid>,
    pub cbias: Box<[[f64; MAXCODE]; MAXSAT]>,
    pub pbias: Box<[[f64; MAXCODE]; MAXSAT]>,
    pub discnt: Box<[[u8; MAXCODE]; MAXSAT]>,
    pub smode: Box<[[i32; MAXCODE]; MAXSAT]>,
    pub deph0: [f64; MAXSAT],
    pub deph1: [f64; MAXSAT],
    pub deph2: [f64; MAXSAT],
    pub iode: [i32; MAXSAT],
    pub c0: [f64; MAXSAT],
    pub time: [[f64; 6]; MAXSAT],
    pub udi: [[f64; 6]; MAXSAT],
    pub iod: [[i32; 6]; MAXSAT],
    pub prn: [[i32; 6]; MAXSAT],
    pub flag: [i32; MAXSAT],
    pub update_time: f64,
    pub orbit_time: f64,
    pub clock_time: f64,
    pub bias_time: f64,
    pub trop_time: f64,
    pub facility: i32,
    pub l6prn: i32,
    pub gridnum: i32,
    pub network: i32,
    pub in_use: bool,
}

impl Default for ClasCorr {
    fn default() -> Self {
        ClasCorr {
            stec: vec![StecGrid::default(); CLAS_MAX_GP],
            zwd: vec![ZwdGrid::default(); CLAS_MAX_GP],
            cbias: Box::new([[-10000.0; MAXCODE]; MAXSAT]),
            pbias: Box::new([[-10000.0; MAXCODE]; MAXSAT]),
            discnt: Box::new([[0; MAXCODE]; MAXSAT]),
            smode: Box::new([[0; MAXCODE]; MAXSAT]),
            deph0: [0.0; MAXSAT],
            deph1: [0.0; MAXSAT],
            deph2: [0.0; MAXSAT],
            iode: [0; MAXSAT],
            c0: [0.0; MAXSAT],
            time: [[0.0; 6]; MAXSAT],
            udi: [[0.0; 6]; MAXSAT],
            iod: [[0; 6]; MAXSAT],
            prn: [[0; 6]; MAXSAT],
            flag: [0; MAXSAT],
            update_time: 0.0,
            orbit_time: 0.0,
            clock_time: 0.0,
            bias_time: 0.0,
            trop_time: 0.0,
            facility: 0,
            l6prn: 0,
            gridnum: 0,
            network: 0,
            in_use: false,
        }
    }
}

const R2D: f64 = 180.0 / std::f64::consts::PI;

/// fidelity: clas_bank_get_close — assemble the correction snapshot from the
/// temporally-aligned bank set. bias merge uses corr_bias_slot with the sflag
/// validity bits (&0x01 code, &0x02 phase).
pub fn bank_get_close(bank: &BankCtrl, time: f64, network: i32, fastfix: bool) -> Option<ClasCorr> {
    bank_get_close_impl(bank, time, network, fastfix, false)
}

/// realtime/rtksvr retrieval lane: same snapshot assembly, but the temporal
/// chain uses upstream's unshifted orbit epoch rather than the post-harness
/// vintage experiment. Bias base-composition remains the documented exception
/// shared by both lanes until the realtime positioning oracle adjudicates it.
pub fn bank_get_close_realtime(
    bank: &BankCtrl,
    time: f64,
    network: i32,
    fastfix: bool,
) -> Option<ClasCorr> {
    bank_get_close_impl(bank, time, network, fastfix, true)
}

fn bank_get_close_impl(
    bank: &BankCtrl,
    time: f64,
    network: i32,
    fastfix: bool,
    realtime: bool,
) -> Option<ClasCorr> {
    if !bank.in_use {
        return None;
    }
    let set = if realtime {
        sub_get_close_cssr_realtime(bank, time, network, fastfix)?
    } else {
        sub_get_close_cssr(bank, time, network, fastfix)?
    };
    let mut corr = ClasCorr::default();
    // fidelity: upstream sub_get_close_cssr composes compact delta rows with
    // the counterpart-network absolute base before snapshot assembly.
    let pb_comp = add_base_value(bank, set.pbias, 0x02, network);
    let cb_comp = add_base_value(bank, set.cbias, 0x01, network);
    let pb = &pb_comp;
    let cb = &cb_comp;
    let ob = &bank.orbits[set.orbit];
    let ck = &bank.clocks[set.clock];
    let tr = &bank.trop[set.trop];
    for i in 0..MAXSAT {
        if pb.prn[i] != 0 {
            for j in 0..MAXCODE {
                if pb.smode[i][j] != 0 && (pb.sflag[i][j] & 0x02) != 0 {
                    if let Some(k) = corr_bias_slot(&corr.smode[i], pb.smode[i][j]) {
                        corr.pbias[i][k] = pb.pbias[i][j];
                        corr.discnt[i][k] = pb.discnt[i][j];
                        corr.smode[i][k] = pb.smode[i][j];
                    }
                }
            }
        }
        if cb.prn[i] != 0 {
            for j in 0..MAXCODE {
                if cb.smode[i][j] != 0 && (cb.sflag[i][j] & 0x01) != 0 {
                    if let Some(k) = corr_bias_slot(&corr.smode[i], cb.smode[i][j]) {
                        corr.cbias[i][k] = cb.cbias[i][j];
                        corr.smode[i][k] = cb.smode[i][j];
                    }
                }
            }
        }
        corr.time[i][4] = cb.time_gps_s;
        corr.prn[i][4] = cb.prn[i];
        corr.udi[i][4] = cb.udi[i];
        corr.iod[i][4] = cb.iod[i];
        corr.time[i][5] = pb.time_gps_s;
        corr.prn[i][5] = pb.prn[i];
        corr.udi[i][5] = pb.udi[i];
        corr.iod[i][5] = pb.iod[i];
        corr.flag[i] |= 0x04;
    }
    for i in 0..MAXSAT {
        if ob.prn[i] != 0 {
            corr.time[i][0] = ob.time_gps_s;
            corr.prn[i][0] = ob.prn[i];
            corr.udi[i][0] = ob.udi[i];
            corr.iod[i][0] = ob.iod[i];
            corr.iode[i] = ob.iode[i];
            corr.deph0[i] = ob.deph0[i];
            corr.deph1[i] = ob.deph1[i];
            corr.deph2[i] = ob.deph2[i];
            corr.flag[i] |= 0x01;
        }
    }
    let nui = (network - 1).max(0) as usize;
    corr.gridnum = tr.gridnum[nui];
    for gi in 0..corr.gridnum.max(0) as usize {
        if gi >= CLAS_MAX_GP {
            break;
        }
        let pos = tr.gridpos[nui][gi];
        corr.stec[gi].pos = [pos[0] * R2D, pos[1] * R2D, pos[2]];
        corr.stec[gi].data.clear();
        corr.zwd[gi].pos = [(pos[0] * R2D) as f32, (pos[1] * R2D) as f32, pos[2] as f32];
        for j in 0..tr.satnum[nui][gi].max(0) as usize {
            if j >= crate::atmos::CSSR_MAX_LOCAL_SV {
                break;
            }
            let iono = tr.iono[nui][gi][j];
            if iono != CLAS_CSSRINVALID {
                corr.stec[gi].data.push(StecData {
                    flag: 1,
                    time_gps_s: tr.time_gps_s,
                    sat: tr.prn[nui][gi][j] as u8,
                    slip: 0,
                    iono: iono as f32,
                    rate: 0.0,
                    rms: 0.0,
                    quality: 0.0,
                });
            }
        }
        corr.zwd[gi].data = Some(ZwdData {
            time_gps_s: tr.time_gps_s,
            valid: 1,
            zwd: tr.wet[nui][gi] as f32,
            ztd: tr.total[nui][gi] as f32,
            quality: 9999.0,
            rms: 0.0,
        });
    }
    for i in 0..MAXSAT {
        if ck.prn[i] != 0 {
            corr.time[i][1] = ck.time_gps_s;
            corr.prn[i][1] = ck.prn[i];
            corr.udi[i][1] = ck.udi[i];
            corr.iod[i][1] = ck.iod[i];
            corr.c0[i] = ck.c0[i];
            corr.flag[i] |= 0x02;
        }
    }
    corr.orbit_time = ob.time_gps_s;
    corr.clock_time = ck.time_gps_s;
    corr.bias_time = cb.time_gps_s;
    corr.trop_time = tr.time_gps_s;
    corr.l6prn = ck.l6prn;
    corr.facility = bank.facility;
    corr.update_time = time;
    corr.network = network;
    corr.in_use = true;
    Some(corr)
}

// ---------------------------------------------------------------------------
// fidelity: clas backup mechanism — snapshot the assembled correction so
// stream gaps up to 180s stay covered. backup_usable requires matching
// facility and freshness; restore re-anchors the snapshot into the bank view

#[derive(Clone, Default)]
pub struct BackupSlot {
    pub corr: ClasCorr,
    pub in_use: bool,
    pub facility: i32,
    pub time_gps_s: f64,
}

pub fn backup_current(slot: &mut BackupSlot, corr: &ClasCorr, facility: i32, time: f64) {
    slot.corr = corr.clone();
    slot.facility = facility;
    slot.time_gps_s = time;
    slot.in_use = true;
}

// fidelity: backup_usable — 180s freshness, matching facility, both live
pub fn backup_usable(slot: &BackupSlot, bank_in_use: bool, bank_facility: i32, time: f64) -> bool {
    bank_in_use
        && slot.in_use
        && slot.facility == bank_facility
        && (time - slot.time_gps_s) <= 180.0
}

#[cfg(test)]
mod backup_tests {
    use super::*;

    #[test]
    fn freshness_window() {
        let mut slot = BackupSlot::default();
        backup_current(&mut slot, &ClasCorr::default(), 5, 1000.0);
        assert!(backup_usable(&slot, true, 5, 1100.0), "within 180s");
        assert!(!backup_usable(&slot, true, 5, 1200.0), "beyond 180s");
        assert!(!backup_usable(&slot, true, 6, 1100.0), "facility mismatch");
        assert!(!backup_usable(&slot, false, 5, 1100.0), "bank dead");
    }
}
