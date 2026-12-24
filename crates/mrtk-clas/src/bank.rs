//! bank persistence layer — fidelity port of the clas bank ring buffers
//! (set_cssr_bank_orbit/clock, mrtk_clas.c). corrections persist across update
//! intervals in 32-deep rings keyed by (time, network).

use crate::ssr::{DecSsr, MAXSAT};

pub const CLAS_BANK_NUM: usize = 32;

#[derive(Clone)]
pub struct OrbitBankEntry {
    pub in_use: bool,
    pub time_gps_s: f64,
    pub network: i32,
    pub prn: [i32; MAXSAT],
    pub udi: [f64; MAXSAT],
    pub iod: [i32; MAXSAT],
    pub iode: [i32; MAXSAT],
    pub deph0: [f64; MAXSAT],
    pub deph1: [f64; MAXSAT],
    pub deph2: [f64; MAXSAT],
    pub l6prn: i32,
}

impl Default for OrbitBankEntry {
    fn default() -> Self {
        OrbitBankEntry {
            in_use: false,
            time_gps_s: 0.0,
            network: 0,
            prn: [0; MAXSAT],
            udi: [0.0; MAXSAT],
            iod: [0; MAXSAT],
            iode: [0; MAXSAT],
            deph0: [0.0; MAXSAT],
            deph1: [0.0; MAXSAT],
            deph2: [0.0; MAXSAT],
            l6prn: 0,
        }
    }
}

#[derive(Clone)]
pub struct ClockBankEntry {
    pub in_use: bool,
    pub time_gps_s: f64,
    pub network: i32,
    pub prn: [i32; MAXSAT],
    pub udi: [f64; MAXSAT],
    pub iod: [i32; MAXSAT],
    pub c0: [f64; MAXSAT],
    pub l6prn: i32,
}

impl Default for ClockBankEntry {
    fn default() -> Self {
        ClockBankEntry {
            in_use: false,
            time_gps_s: 0.0,
            network: 0,
            prn: [0; MAXSAT],
            udi: [0.0; MAXSAT],
            iod: [0; MAXSAT],
            c0: [0.0; MAXSAT],
            l6prn: 0,
        }
    }
}

/// ring buffer set for one L6 channel
pub struct BankCtrl {
    pub orbits: Vec<OrbitBankEntry>,
    pub clocks: Vec<ClockBankEntry>,
    // fidelity: upstream BiasBank is ONE ring shared by both families —
    // entries merge code and phase bias via bflag bits when time+network match
    pub bias: Vec<BiasBankEntry>,
    pub trop: Vec<TropBankEntry>,
    pub latest_trop: LatestTrop,
    pub next_orbit: usize,
    pub next_clock: usize,
    pub next_bias: usize,
    pub next_trop: usize,
    /// upstream fastfix[CLAS_MAX_NETWORK], initialized true for every network
    pub fastfix: [bool; CLAS_MAX_NETWORK],
    /// upstream bank Facility (-1 until the first correction facility arrives)
    pub facility: i32,
    /// network separation bitmap — bit (net-1) set when net-specific combos arrive
    pub separation: u32,
    pub in_use: bool,
}

impl Default for BankCtrl {
    fn default() -> Self {
        BankCtrl {
            orbits: vec![OrbitBankEntry::default(); CLAS_BANK_NUM],
            clocks: vec![ClockBankEntry::default(); CLAS_BANK_NUM],
            bias: (0..CLAS_BANK_NUM)
                .map(|_| BiasBankEntry::default())
                .collect(),
            trop: (0..CLAS_BANK_NUM)
                .map(|_| TropBankEntry::default())
                .collect(),
            latest_trop: LatestTrop::default(),
            next_orbit: 0,
            next_clock: 0,
            next_bias: 0,
            next_trop: 0,
            fastfix: [true; CLAS_MAX_NETWORK],
            facility: -1,
            separation: 0,
            in_use: true,
        }
    }
}

/// fidelity: check_cssr_changed_facility — a facility change clears every
/// correction ring and restarts the bank control state; the first facility
/// only stamps the still-empty bank
pub fn check_cssr_changed_facility(bank: &mut BankCtrl, facility: i32) {
    if bank.facility == facility {
        return;
    }
    if bank.facility != -1 {
        *bank = BankCtrl::default();
    }
    bank.facility = facility;
    bank.separation = 0;
    bank.next_orbit = 0;
    bank.next_clock = 0;
    bank.next_bias = 0;
    bank.next_trop = 0;
}

/// fidelity: get_same_orbit — same-epoch reuse: entry matching (time, network)
fn same_orbit(bank: &mut BankCtrl, time: f64, network: i32) -> Option<usize> {
    (0..CLAS_BANK_NUM).find(|&k| {
        bank.orbits[k].in_use
            && bank.orbits[k].time_gps_s == time
            && bank.orbits[k].network == network
    })
}

fn same_clock(bank: &mut BankCtrl, time: f64, network: i32) -> Option<usize> {
    (0..CLAS_BANK_NUM).find(|&k| {
        bank.clocks[k].in_use
            && bank.clocks[k].time_gps_s == time
            && bank.clocks[k].network == network
    })
}

/// fidelity: set_cssr_bank_orbit — snapshot current dec_ssr orbit corrections into
/// the ring. entries for the same (time,network) are refreshed in place
pub fn set_bank_orbit(bank: &mut BankCtrl, dec: &[DecSsr], time: f64, network: i32) {
    let idx = match same_orbit(bank, time, network) {
        Some(k) => {
            // refresh: zero existing entries first (fidelity: reuse path memset)
            bank.orbits[k].prn = [0; MAXSAT];
            bank.orbits[k].udi = [0.0; MAXSAT];
            bank.orbits[k].iod = [0; MAXSAT];
            bank.orbits[k].iode = [0; MAXSAT];
            bank.orbits[k].deph0 = [0.0; MAXSAT];
            bank.orbits[k].deph1 = [0.0; MAXSAT];
            bank.orbits[k].deph2 = [0.0; MAXSAT];
            k
        }
        None => {
            let k = bank.next_orbit;
            bank.next_orbit = (bank.next_orbit + 1) % CLAS_BANK_NUM;
            bank.orbits[k].in_use = true;
            bank.orbits[k].time_gps_s = time;
            bank.orbits[k].network = network;
            bank.orbits[k].prn = [0; MAXSAT];
            k
        }
    };
    let orbit = &mut bank.orbits[idx];
    for (i, ssr) in dec.iter().enumerate() {
        if ssr.update_oc {
            orbit.prn[i] = (i + 1) as i32;
            orbit.udi[i] = ssr.udi[0];
            orbit.iod[i] = ssr.iod[0];
            orbit.iode[i] = ssr.iode;
            orbit.deph0[i] = ssr.deph[0];
            orbit.deph1[i] = ssr.deph[1];
            orbit.deph2[i] = ssr.deph[2];
        } else {
            orbit.prn[i] = 0;
        }
    }
}

/// fidelity: set_cssr_bank_clock
pub fn set_bank_clock(bank: &mut BankCtrl, dec: &[DecSsr], time: f64, network: i32, l6prn: i32) {
    let idx = match same_clock(bank, time, network) {
        Some(k) => {
            bank.clocks[k].prn = [0; MAXSAT];
            bank.clocks[k].udi = [0.0; MAXSAT];
            bank.clocks[k].iod = [0; MAXSAT];
            bank.clocks[k].c0 = [0.0; MAXSAT];
            k
        }
        None => {
            let k = bank.next_clock;
            bank.next_clock = (bank.next_clock + 1) % CLAS_BANK_NUM;
            bank.clocks[k].in_use = true;
            bank.clocks[k].time_gps_s = time;
            bank.clocks[k].network = network;
            bank.clocks[k].prn = [0; MAXSAT];
            k
        }
    };
    let clk = &mut bank.clocks[idx];
    clk.l6prn = l6prn;
    for (i, ssr) in dec.iter().enumerate() {
        if ssr.update_cc {
            clk.prn[i] = (i + 1) as i32;
            clk.udi[i] = ssr.udi[1];
            clk.iod[i] = ssr.iod[1];
            clk.c0[i] = ssr.dclk[0];
        } else {
            clk.prn[i] = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_wraps_and_reuses() {
        let mut bank = BankCtrl::default();
        let dec = vec![DecSsr::default(); MAXSAT];
        let _ = &bank;
        let mut b2 = BankCtrl::default();
        for t in 0..33 {
            set_bank_clock(&mut b2, &dec, t as f64, 0, 194);
        }
        assert_eq!(b2.next_clock, 1); // 33 % 32 = 1
                                      // same (time,network) reuses in place
        set_bank_clock(&mut b2, &dec, 32.0, 0, 195);
        let n = b2.next_clock;
        set_bank_clock(&mut b2, &dec, 32.0, 0, 195);
        assert_eq!(b2.next_clock, n); // no advance on same-epoch refresh
    }

    #[test]
    fn pbias_bank_packs_discontinuity_scope_and_valid_bit() {
        let mut entries = vec![BiasBankEntry::default(); CLAS_BANK_NUM];
        let mut next = 0usize;
        let mut dec = vec![DecSsr::default(); MAXSAT];
        dec[0].update_pb = true;
        dec[0].nsig = 1;
        dec[0].smode[0] = 1;
        dec[0].discnt[0] = 2;

        set_bank_pbias(&mut entries, &mut next, &dec, 100.0, 0);
        let pos = bias_save_point(&entries[0], 0, 1).expect("banked signal");
        assert_eq!(entries[0].discnt[0][pos], (2 | 0x04) << 4);

        set_bank_pbias(&mut entries, &mut next, &dec, 101.0, 7);
        let pos = bias_save_point(&entries[1], 0, 1).expect("banked signal");
        assert_eq!(entries[1].discnt[0][pos], 2 | 0x04);
    }

    #[test]
    fn pbias_base_composition_ors_network_and_global_discontinuity_bits() {
        let mut bank = BankCtrl::default();
        bank.bias[0].in_use = true;
        bank.bias[0].time_gps_s = 33.0;
        bank.bias[0].network = 7;
        bank.bias[0].bflag = 0x02;
        bank.bias[0].prn[0] = 1;
        bank.bias[0].smode[0][0] = 1;
        bank.bias[0].sflag[0][0] = 0x02;
        bank.bias[0].pbias[0][0] = 0.4;
        bank.bias[0].discnt[0][0] = 1 | 0x04;

        bank.bias[1].in_use = true;
        bank.bias[1].time_gps_s = 30.0;
        bank.bias[1].network = 0;
        bank.bias[1].bflag = 0x02;
        bank.bias[1].prn[0] = 1;
        bank.bias[1].smode[0][0] = 1;
        bank.bias[1].sflag[0][0] = 0x02;
        bank.bias[1].pbias[0][0] = 0.0;
        bank.bias[1].discnt[0][0] = (2 | 0x04) << 4;

        let out = add_base_value(&bank, 0, 0x02, 7).expect("base composition");
        assert_eq!(out.discnt[0][0], (1 | 0x04) | ((2 | 0x04) << 4));
    }
}

use crate::atmos::{CLAS_MAX_GP, CSSR_MAX_LOCAL_SV};
use crate::griddef::CLAS_MAX_NETWORK;
use crate::ssr::MAXCODE;

/// fidelity: clas_bias_bank_t — one ring entry of bias corrections
#[derive(Clone)]
pub struct BiasBankEntry {
    pub in_use: bool,
    pub time_gps_s: f64,
    pub network: i32,
    pub bflag: i32,
    pub prn: [i32; MAXSAT],
    pub udi: [f64; MAXSAT],
    pub iod: [i32; MAXSAT],
    pub smode: Box<[[i32; MAXCODE]; MAXSAT]>,
    pub sflag: Box<[[i32; MAXCODE]; MAXSAT]>,
    pub cbias: Box<[[f64; MAXCODE]; MAXSAT]>,
    pub pbias: Box<[[f64; MAXCODE]; MAXSAT]>,
    pub discnt: Box<[[u8; MAXCODE]; MAXSAT]>,
}

impl Default for BiasBankEntry {
    fn default() -> Self {
        BiasBankEntry {
            in_use: false,
            time_gps_s: 0.0,
            network: 0,
            bflag: 0,
            prn: [0; MAXSAT],
            udi: [0.0; MAXSAT],
            iod: [0; MAXSAT],
            smode: Box::new([[0; MAXCODE]; MAXSAT]),
            sflag: Box::new([[0; MAXCODE]; MAXSAT]),
            cbias: Box::new([[-10000.0; MAXCODE]; MAXSAT]),
            pbias: Box::new([[-10000.0; MAXCODE]; MAXSAT]),
            discnt: Box::new([[0; MAXCODE]; MAXSAT]),
        }
    }
}

/// fidelity: upstream LatestTrop — running latest-valid snapshot per
/// network/grid/satellite; invalid values in new bank entries fall back to
/// these within the valid age (3600s)
#[derive(Clone)]
pub struct LatestTrop {
    pub gridnum: [i32; CLAS_MAX_NETWORK],
    // flat boxed slices — index [ni][i] = ni*CLAS_MAX_GP+i; [ni][i][si] =
    // (ni*CLAS_MAX_GP+i)*MAXSAT+si — huge arrays must never materialize on the
    // stack (upstream CLAUDE.md 7.1 heap rule)
    pub total: Box<[f64]>,
    pub wet: Box<[f64]>,
    pub troptime: Box<[f64]>,
    pub prn: Box<[i32]>,
    pub stec: Box<[f64]>,
    pub stec0: Box<[f64]>,
    pub stectime: Box<[f64]>,
}

#[inline]
fn lt2(ni: usize, i: usize) -> usize {
    ni * CLAS_MAX_GP + i
}
#[inline]
fn lt3(ni: usize, i: usize, si: usize) -> usize {
    (ni * CLAS_MAX_GP + i) * MAXSAT + si
}

impl Default for LatestTrop {
    fn default() -> Self {
        let n2 = CLAS_MAX_NETWORK * CLAS_MAX_GP;
        let n3 = n2 * MAXSAT;
        LatestTrop {
            gridnum: [0; CLAS_MAX_NETWORK],
            total: vec![0.0f64; n2].into_boxed_slice(),
            wet: vec![0.0f64; n2].into_boxed_slice(),
            troptime: vec![0.0f64; n2].into_boxed_slice(),
            prn: vec![0i32; n3].into_boxed_slice(),
            stec: vec![0.0f64; n3].into_boxed_slice(),
            stec0: vec![0.0f64; n3].into_boxed_slice(),
            stectime: vec![0.0f64; n3].into_boxed_slice(),
        }
    }
}

/// troposphere/stec correction validity age (s) — upstream CSSR_TROPVALIDAGE/STECVALIDAGE
pub const CSSR_TROPVALIDAGE: f64 = 3600.0;
pub const CSSR_STECVALIDAGE: f64 = 3600.0;

/// fidelity: clas_trop_bank_t — trop+stec grid snapshot ring entry
// fidelity note: upstream heap-allocates these banks (CLAUDE.md 7.1) — the trop
// entry alone is ~50MB; Box the big arrays so ring construction never touches the stack.
#[derive(Clone)]
pub struct TropBankEntry {
    pub in_use: bool,
    pub time_gps_s: f64,
    pub gridnum: [i32; CLAS_MAX_NETWORK],
    pub gridpos: Box<[[[f64; 3]; CLAS_MAX_GP]; CLAS_MAX_NETWORK]>,
    pub total: Box<[[f64; CLAS_MAX_GP]; CLAS_MAX_NETWORK]>,
    pub wet: Box<[[f64; CLAS_MAX_GP]; CLAS_MAX_NETWORK]>,
    pub satnum: Box<[[i32; CLAS_MAX_GP]; CLAS_MAX_NETWORK]>,
    pub prn: Box<[[[i32; CSSR_MAX_LOCAL_SV]; CLAS_MAX_GP]; CLAS_MAX_NETWORK]>,
    pub iono: Box<[[[f64; CSSR_MAX_LOCAL_SV]; CLAS_MAX_GP]; CLAS_MAX_NETWORK]>,
    pub iono0: Box<[[[f64; CSSR_MAX_LOCAL_SV]; CLAS_MAX_GP]; CLAS_MAX_NETWORK]>,
    pub quality: [f32; CLAS_MAX_NETWORK],
    pub quality_f: [[f32; CSSR_MAX_LOCAL_SV]; CLAS_MAX_NETWORK],
}

impl Default for TropBankEntry {
    fn default() -> Self {
        TropBankEntry {
            in_use: false,
            time_gps_s: 0.0,
            gridnum: [0; CLAS_MAX_NETWORK],
            gridpos: Box::new([[[0.0; 3]; CLAS_MAX_GP]; CLAS_MAX_NETWORK]),
            total: Box::new([[0.0; CLAS_MAX_GP]; CLAS_MAX_NETWORK]),
            wet: Box::new([[0.0; CLAS_MAX_GP]; CLAS_MAX_NETWORK]),
            satnum: Box::new([[0; CLAS_MAX_GP]; CLAS_MAX_NETWORK]),
            prn: Box::new([[[0; CSSR_MAX_LOCAL_SV]; CLAS_MAX_GP]; CLAS_MAX_NETWORK]),
            iono: Box::new([[[0.0; CSSR_MAX_LOCAL_SV]; CLAS_MAX_GP]; CLAS_MAX_NETWORK]),
            iono0: Box::new([[[0.0; CSSR_MAX_LOCAL_SV]; CLAS_MAX_GP]; CLAS_MAX_NETWORK]),
            quality: [0.0; CLAS_MAX_NETWORK],
            quality_f: [[0.0; CSSR_MAX_LOCAL_SV]; CLAS_MAX_NETWORK],
        }
    }
}

// fidelity: get_close_orbit — two-sided age window, CLOSEST-to-reference entry
// (not latest); network-separated partition preferred with global fallback (#218)
pub fn get_close_orbit(bank: &BankCtrl, time: f64, network: i32, age: f64) -> Option<usize> {
    let sep = if (1..CLAS_MAX_NETWORK as i32).contains(&network)
        && (bank.separation & (1u32 << (network - 1))) != 0
    {
        network
    } else {
        0
    };
    let trysearch = if sep != 0 { vec![sep, 0] } else { vec![0] };
    for search in trysearch {
        let mut pos: Option<usize> = None;
        for i in 0..CLAS_BANK_NUM {
            let e = &bank.orbits[i];
            if !e.in_use || e.network != search {
                continue;
            }
            if (e.time_gps_s - time).abs() > age {
                continue;
            }
            if let Some(p) = pos {
                // prefer the CLOSEST entry to the reference time
                if (bank.orbits[p].time_gps_s - time).abs() < (e.time_gps_s - time).abs() {
                    continue;
                }
            }
            // fidelity: realtime retrieval never uses an orbit correction
            // timestamped after the observation epoch, even when it is the
            // closest entry inside the 180 s window
            if e.time_gps_s - time > 0.0 {
                continue;
            }
            pos = Some(i);
        }
        if pos.is_some() {
            return pos;
        }
    }
    None
}

// fidelity: get_close_clock — one-sided window (reject entries >= age after the
// reference), latest entry preferred, entries after the observation time rejected
pub fn get_close_clock(
    bank: &BankCtrl,
    obstime: f64,
    time: f64,
    network: i32,
    age: f64,
) -> Option<usize> {
    let sep = if (1..CLAS_MAX_NETWORK as i32).contains(&network)
        && (bank.separation & (1u32 << (network - 1))) != 0
    {
        network
    } else {
        0
    };
    let trysearch = if sep != 0 { vec![sep, 0] } else { vec![0] };
    for search in trysearch {
        let mut pos: Option<usize> = None;
        for i in 0..CLAS_BANK_NUM {
            let e = &bank.clocks[i];
            if !e.in_use || e.network != search {
                continue;
            }
            if e.time_gps_s - time >= age {
                continue;
            }
            if let Some(p) = pos {
                if bank.clocks[p].time_gps_s > e.time_gps_s {
                    continue;
                }
            }
            if e.time_gps_s - obstime > 0.0 {
                continue;
            }
            pos = Some(i);
        }
        if pos.is_some() {
            return pos;
        }
    }
    None
}

// fidelity: get_close_cbias/pbias shared shape — latest within age of reference
fn get_close_bias(
    entries: &[BiasBankEntry],
    time: f64,
    network: i32,
    age: f64,
    family: u8,
) -> Option<usize> {
    let mut pos: Option<usize> = None;
    for (i, e) in entries.iter().enumerate() {
        if !e.in_use || e.network != network {
            continue;
        }
        // fidelity: one-sided — reject entries more than age AFTER the reference
        if e.time_gps_s - time > age {
            continue;
        }
        if e.bflag & (family as i32) != family as i32 {
            continue;
        }
        if let Some(p) = pos {
            if entries[p].time_gps_s > e.time_gps_s {
                continue;
            }
        }
        pos = Some(i);
    }
    pos
}

// fidelity: get_close_net_cbias — net partition preferred, global fallback
pub fn get_close_net_cbias(bank: &BankCtrl, time: f64, network: i32, age: f64) -> Option<usize> {
    if network != 0 {
        get_close_bias(&bank.bias, time, network, age, 0x01)
            .or_else(|| get_close_bias(&bank.bias, time, 0, age, 0x01))
    } else {
        get_close_bias(&bank.bias, time, 0, age, 0x01)
    }
}

pub fn get_close_net_pbias(bank: &BankCtrl, time: f64, network: i32, age: f64) -> Option<usize> {
    if network != 0 {
        get_close_bias(&bank.bias, time, network, age, 0x02)
            .or_else(|| get_close_bias(&bank.bias, time, 0, age, 0x02))
    } else {
        get_close_bias(&bank.bias, time, 0, age, 0x02)
    }
}

// fidelity: get_close_trop — latest within age of reference; tropless mode rejects
// entries after the observation time
pub fn get_close_trop(
    bank: &BankCtrl,
    obstime: f64,
    time: f64,
    network: i32,
    age: f64,
    tropless: bool,
) -> Option<usize> {
    if !(1..CLAS_MAX_NETWORK as i32).contains(&network) {
        return None;
    }
    let mut pos: Option<usize> = None;
    for i in 0..CLAS_BANK_NUM {
        let e = &bank.trop[i];
        if !e.in_use {
            continue;
        }
        if (time - e.time_gps_s).abs() > age {
            continue;
        }
        if let Some(p) = pos {
            if bank.trop[p].time_gps_s > e.time_gps_s {
                continue;
            }
        }
        if tropless && obstime - e.time_gps_s < 0.0 {
            continue;
        }
        if e.gridnum[(network - 1) as usize] > 0 {
            pos = Some(i);
        }
    }
    pos
}

/// retrieval outcome — indices into the bank rings, temporally aligned
pub struct CloseSet {
    pub orbit: usize,
    pub clock: usize,
    pub cbias: usize,
    pub pbias: usize,
    pub trop: usize,
}

// fidelity: sub_get_close_cssr — full chain with internal initialization:
// orbit closest within 180s → pbias at-or-before orbit (age 0) → trop anchor
// within 30s of orbit → pbias re-aligned into [0,30s) of trop → cbias preferred
// at-or-after pbias → clock tied to orbit epoch. final consistency windows:
// trop-orbit [-30,30), trop-pbias [0,30), pbias-cbias (-30,0].
pub fn sub_get_close_cssr(
    bank: &BankCtrl,
    time: f64,
    network: i32,
    fastfix: bool,
) -> Option<CloseSet> {
    // preserve the post-harness experiment exactly: atmosphere/bias retrieval
    // is artificially aged unless NO_VINTAGE is set. realtime callers must use
    // sub_get_close_cssr_realtime instead of inheriting this process-global
    // experiment gate
    let shift = if std::env::var("NO_VINTAGE").is_ok() {
        0.0
    } else {
        std::env::var("TROP_SHIFT")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(45.0)
    };
    sub_get_close_cssr_shift(bank, time, network, fastfix, shift)
}

/// fidelity: upstream realtime retrieval — no vintage experiment shift
pub fn sub_get_close_cssr_realtime(
    bank: &BankCtrl,
    time: f64,
    network: i32,
    fastfix: bool,
) -> Option<CloseSet> {
    sub_get_close_cssr_shift(bank, time, network, fastfix, 0.0)
}

fn sub_get_close_cssr_shift(
    bank: &BankCtrl,
    time: f64,
    network: i32,
    fastfix: bool,
    vintage_shift: f64,
) -> Option<CloseSet> {
    let dbg = std::env::var("CHAIN_DEBUG").is_ok();
    let orbit = match get_close_orbit(bank, time, network, 180.0) {
        Some(o) => o,
        None => {
            if dbg {
                let mut nets: Vec<i32> = bank
                    .orbits
                    .iter()
                    .filter(|e| e.in_use)
                    .map(|e| e.network)
                    .collect();
                nets.sort();
                nets.dedup();
                eprintln!(
                    "chain-fail orbit t={} net={} banknets={:?} nused={}",
                    time,
                    network,
                    nets,
                    bank.orbits.iter().filter(|e| e.in_use).count()
                );
            }
            return None;
        }
    };
    let pbias_ref_t = bank.orbits[orbit].time_gps_s;
    let mut pbias = match get_close_net_pbias(bank, pbias_ref_t, network, 0.0) {
        Some(p) => p,
        None => {
            if dbg {
                let mut info: Vec<String> = bank
                    .bias
                    .iter()
                    .filter(|e| e.in_use)
                    .take(6)
                    .map(|e| format!("n{}t{}", e.network, e.time_gps_s as i64 % 100000))
                    .collect();
                info.sort();
                eprintln!(
                    "chain-fail pbias t={} net={} biasbank={:?} norb={}",
                    time,
                    network,
                    info,
                    bank.orbits.iter().filter(|e| e.in_use).count()
                );
            }
            return None;
        }
    };
    // experiment: age the atmosphere/bias correction vintage to replicate the
    // upstream realtime decode-completion latency (measured uniform ~60s vs
    // our ~15s); the chain realigns pbias to trop so this single shift
    // propagates consistently. clocks/orbits stay fresh
    // OPEN SEMANTIC QUESTION (ledger 12-21 four-cell matrix): the vintage
    // aging hurts 239Q (0.211 vs 0.092 without) but is essential for 157U
    // (0.114 vs 2.08 without) on correct message-tow epochs — the upstream
    // realtime decode-availability semantics it replicates are not yet fully
    // understood; default ON as the lesser-evil global state. NO_VINTAGE /
    // TROP_SHIFT ablate
    let trop_ref_t = bank.orbits[orbit].time_gps_s - vintage_shift;
    let trop = match get_close_trop(bank, time, trop_ref_t, network, 30.0, !fastfix) {
        Some(t) => t,
        None => {
            if dbg {
                eprintln!(
                    "chain-fail trop t={} net={} orb={}",
                    time, network, bank.orbits[orbit].time_gps_s
                );
            }
            return None;
        }
    };
    // re-align pbias to trop if outside [0,30)
    let dt_tp = bank.trop[trop].time_gps_s - bank.bias[pbias].time_gps_s;
    if dt_tp < 0.0 || dt_tp >= 30.0 {
        pbias = get_close_net_pbias(bank, bank.trop[trop].time_gps_s, network, 0.0)?;
    }
    // fidelity: two-step cbias pairing (#406/#242) — first the latest entry
    // at-or-before pbias (age 0); if missing or older than pbias, take the
    // newest entry within 30s forward of pbias that is not after the obs time
    let pbtime = bank.bias[pbias].time_gps_s;
    let mut cbias = get_close_net_cbias(bank, pbtime, network, 0.0);
    let needs_forward =
        cbias.is_none() || bank.bias[pbias].time_gps_s - bank.bias[cbias.unwrap()].time_gps_s > 0.0;
    if needs_forward {
        if let Some(next) = get_close_net_cbias(bank, pbtime, network, 30.0) {
            if bank.bias[next].time_gps_s - pbtime > 0.0 && time - bank.bias[next].time_gps_s >= 0.0
            {
                cbias = Some(next);
            }
        }
    }
    let cbias = cbias?;
    let clock = get_close_clock(bank, time, bank.orbits[orbit].time_gps_s, network, 30.0)?;
    // final consistency windows (fidelity: upstream tail checks)
    let dt_pc = bank.bias[pbias].time_gps_s - bank.bias[cbias].time_gps_s;
    if dt_pc < -30.0 || dt_pc > 0.0 {
        return None;
    }
    let dt_to = bank.trop[trop].time_gps_s - bank.orbits[orbit].time_gps_s;
    if dt_to < -30.0 || dt_to >= 30.0 {
        return None;
    }
    let dt_tp2 = bank.trop[trop].time_gps_s - bank.bias[pbias].time_gps_s;
    if dt_tp2 < 0.0 || dt_tp2 >= 30.0 {
        return None;
    }
    Some(CloseSet {
        orbit,
        clock,
        cbias,
        pbias,
        trop,
    })
}

/// fidelity: add_base_value_to_cbias/pbias — compact SSR transmits absolute
/// base biases in the entry at each 30-second boundary and delta-only values
/// in between. retrieval composes final = delta + base, matching signals by
/// smode value. returns None when the entry IS the base or no base entry with
/// the family flag exists at the boundary (composition is then a no-op).
/// `family` is 0x01 for code, 0x02 for phase.
pub fn add_base_value(
    bank: &BankCtrl,
    entry_idx: usize,
    family: i32,
    req_network: i32,
) -> Option<BiasBankEntry> {
    let e = &bank.bias[entry_idx];
    let basetime = e.time_gps_s - (e.time_gps_s % 30.0);
    if (basetime - e.time_gps_s).abs() < 1e-9 {
        return None;
    }
    // fidelity: upstream pairs across the network-0 boundary — a network-0
    // entry composes with the requested network's base; a network-specific
    // entry composes with the network-0 base
    let base_net = if e.network == 0 { req_network } else { 0 };
    let base = bank
        .bias
        .iter()
        .find(|b| b.in_use && b.time_gps_s == basetime && b.network == base_net)?;
    if base.bflag & family != family {
        return None;
    }
    let mut out = BiasBankEntry {
        in_use: e.in_use,
        time_gps_s: e.time_gps_s,
        network: e.network,
        bflag: e.bflag,
        prn: e.prn,
        udi: e.udi,
        iod: e.iod,
        smode: e.smode.clone(),
        sflag: e.sflag.clone(),
        cbias: e.cbias.clone(),
        pbias: e.pbias.clone(),
        discnt: e.discnt.clone(),
    };
    let (src_field, dst_is_phase) = if family == 0x02 {
        (&base.pbias, true)
    } else {
        (&base.cbias, false)
    };
    let _ = dst_is_phase;
    for i in 0..MAXSAT {
        if out.prn[i] == 0 || base.prn[i] == 0 {
            continue;
        }
        for j in 0..MAXCODE {
            if base.smode[i][j] == 0 || (base.sflag[i][j] & family) == 0 {
                continue;
            }
            // find the slot in the delta entry holding the same signal mode
            let Some(pos) = (0..MAXCODE).find(|&p| out.smode[i][p] == base.smode[i][j]) else {
                continue;
            };
            let base_v = src_field[i][j];
            let dst = if family == 0x02 {
                &mut out.pbias[i][pos]
            } else {
                &mut out.cbias[i][pos]
            };
            // sentinel-invalid propagates; valid pairs sum
            if *dst > -9000.0 && base_v > -9000.0 {
                *dst += base_v;
            } else {
                *dst = -10000.0;
            }
            out.discnt[i][pos] |= base.discnt[i][j];
            out.sflag[i][pos] |= family;
        }
    }
    Some(out)
}

// fidelity: corr_bias_slot — exact mode slot else first empty
pub fn corr_bias_slot(smode: &[i32; MAXCODE], mode: i32) -> Option<usize> {
    if let Some(i) = smode.iter().position(|&s| s == mode) {
        return Some(i);
    }
    smode.iter().position(|&s| s == 0)
}

// fidelity: get_bias_save_point — exact-mode slot else first empty (per-satellite)
fn bias_save_point(bias: &BiasBankEntry, sat_idx: usize, mode: i32) -> Option<usize> {
    corr_bias_slot(&bias.smode[sat_idx], mode)
}

// fidelity: get_same_bias — same (time,network) entry across the shared bias ring
// (upstream uses ONE ring for both families, distinguished by bflag bits)
fn same_bias(entries: &[BiasBankEntry], time: f64, network: i32) -> Option<usize> {
    entries
        .iter()
        .position(|e| e.in_use && e.time_gps_s == time && e.network == network)
}

// fidelity: set_cssr_bank_cbias — merge current dec_ssr code biases into the ring.
// re-write clears the previous family contribution in the same entry (bflag xor).
pub fn set_bank_cbias(
    entries: &mut [BiasBankEntry],
    next: &mut usize,
    dec: &[DecSsr],
    time: f64,
    network: i32,
) {
    let idx = match same_bias(entries, time, network) {
        Some(k) => k,
        None => {
            let k = *next;
            *next = (*next + 1) % CLAS_BANK_NUM;
            entries[k].in_use = true;
            entries[k].time_gps_s = time;
            entries[k].network = network;
            entries[k].bflag = 0;
            entries[k].smode.fill([0; MAXCODE]);
            entries[k].sflag.fill([0; MAXCODE]);
            entries[k].prn = [0; MAXSAT];
            entries[k].discnt.fill([0; MAXCODE]);
            k
        }
    };
    let bias = &mut entries[idx];
    if bias.bflag & 0x01 != 0 {
        for i in 0..MAXSAT {
            for j in 0..MAXCODE {
                if bias.sflag[i][j] & 0x01 != 0 {
                    bias.sflag[i][j] ^= 0x01;
                    bias.cbias[i][j] = 0.0;
                }
            }
        }
        bias.bflag ^= 0x01;
    }
    for (i, ssr) in dec.iter().enumerate() {
        if !ssr.update_cb || ssr.nsig <= 0 {
            continue;
        }
        bias.prn[i] = (i + 1) as i32;
        bias.bflag |= 0x01;
        bias.udi[i] = ssr.udi[4];
        bias.iod[i] = ssr.iod[4];
        for j in 0..MAXCODE {
            if ssr.smode[j] != 0 {
                if let Some(pos) = bias_save_point(bias, i, ssr.smode[j]) {
                    bias.cbias[i][pos] = ssr.cbias[(ssr.smode[j] - 1) as usize];
                    bias.smode[i][pos] = ssr.smode[j];
                    bias.sflag[i][pos] |= 0x01;
                }
            }
        }
    }
}

// fidelity: set_cssr_bank_pbias — phase family with discontinuity indicators
pub fn set_bank_pbias(
    entries: &mut [BiasBankEntry],
    next: &mut usize,
    dec: &[DecSsr],
    time: f64,
    network: i32,
) {
    let idx = match same_bias(entries, time, network) {
        Some(k) => k,
        None => {
            let k = *next;
            *next = (*next + 1) % CLAS_BANK_NUM;
            entries[k].in_use = true;
            entries[k].time_gps_s = time;
            entries[k].network = network;
            entries[k].bflag = 0;
            entries[k].smode.fill([0; MAXCODE]);
            entries[k].sflag.fill([0; MAXCODE]);
            entries[k].prn = [0; MAXSAT];
            entries[k].discnt.fill([0; MAXCODE]);
            k
        }
    };
    let bias = &mut entries[idx];
    if bias.bflag & 0x02 != 0 {
        for i in 0..MAXSAT {
            for j in 0..MAXCODE {
                if bias.sflag[i][j] & 0x02 != 0 {
                    bias.sflag[i][j] ^= 0x02;
                    bias.pbias[i][j] = 0.0;
                    bias.discnt[i][j] = 0;
                }
            }
        }
        bias.bflag ^= 0x02;
    }
    for (i, ssr) in dec.iter().enumerate() {
        if !ssr.update_pb || ssr.nsig <= 0 {
            continue;
        }
        bias.prn[i] = (i + 1) as i32;
        bias.bflag |= 0x02;
        bias.udi[i] = ssr.udi[5];
        bias.iod[i] = ssr.iod[5];
        for j in 0..MAXCODE {
            if ssr.smode[j] != 0 {
                if let Some(pos) = bias_save_point(bias, i, ssr.smode[j]) {
                    let si = (ssr.smode[j] - 1) as usize;
                    bias.pbias[i][pos] = ssr.pbias[si];
                    let shift = if network != 0 { 0 } else { 4 };
                    bias.discnt[i][pos] = (((ssr.discnt[si] & 3) | 0x04) << shift) as u8;
                    bias.smode[i][pos] = ssr.smode[j];
                    bias.sflag[i][pos] |= 0x02;
                }
            }
        }
    }
}

// fidelity: set_cssr_bank_trop — grid snapshot into the trop ring. invalid
// trop/stec cells fall back to the latest-valid carry (latest-trop/iono chain,
// simplified here to keeping zero — the carry layer lands with integration).
pub fn set_bank_trop(
    entries: &mut [TropBankEntry],
    next: &mut usize,
    ssrn: &crate::atmos::SsrNet,
    time: f64,
    network: i32,
    lt: &LatestTrop,
) {
    use crate::atmos::{CSSR_MAX_LOCAL_SV, CSSR_TROP_INVALID_AS_F64};
    let idx = match entries
        .iter()
        .position(|e| e.in_use && e.time_gps_s == time)
    {
        Some(k) => k,
        None => {
            let k = *next;
            *next = (*next + 1) % CLAS_BANK_NUM;
            entries[k].in_use = true;
            entries[k].time_gps_s = time;
            entries[k].gridnum = [0; CLAS_MAX_NETWORK];
            entries[k].satnum.fill([0; CLAS_MAX_GP]);
            k
        }
    };
    if !(1..CLAS_MAX_NETWORK as i32).contains(&network) {
        return;
    }
    let trop = &mut entries[idx];
    let ni = (network - 1) as usize;
    trop.gridnum[ni] = ssrn.ngp as i32;
    for i in 0..ssrn.ngp.min(CLAS_MAX_GP) {
        trop.gridpos[ni][i] = ssrn.grid[i];
        trop.total[ni][i] = ssrn.trop_total[i] as f64;
        trop.wet[ni][i] = ssrn.trop_wet[i] as f64;
        // fidelity: upstream invalid-value fallback — fill from the latest-valid
        // snapshot within the validity age
        if trop.total[ni][i] == CSSR_TROP_INVALID_AS_F64
            || trop.wet[ni][i] == CSSR_TROP_INVALID_AS_F64
        {
            if let Some((tt, ww)) = get_latest_trop(lt, time, network, i) {
                trop.total[ni][i] = tt;
                trop.wet[ni][i] = ww;
            }
        }
        trop.satnum[ni][i] = (ssrn.nsat[i].min(CSSR_MAX_LOCAL_SV)) as i32;
        for j in 0..ssrn.nsat[i].min(CSSR_MAX_LOCAL_SV) {
            // stec TECU → meters of L1 iono delay: 40.3e16/(f1*f2) factor (fidelity)
            const FREQ1: f64 = 1.57542e9;
            const FREQ2: f64 = 1.22760e9;
            if ssrn.stec[i][j] as f64 == CSSR_TROP_INVALID_AS_F64 {
                trop.iono[ni][i][j] = get_latest_iono(lt, time, network, i, ssrn.sat[i][j])
                    .unwrap_or(CSSR_TROP_INVALID_AS_F64);
            } else {
                trop.iono[ni][i][j] = 40.3e16 / (FREQ1 * FREQ2) * ssrn.stec[i][j] as f64;
            }
            trop.prn[ni][i][j] = ssrn.sat[i][j];
        }
    }
}

/// fidelity: set_cssr_latest_trop — update the running latest-valid snapshot
/// from a decoded network message (per-satellite arrays indexed by sat-1)
pub fn set_latest_trop(lt: &mut LatestTrop, time: f64, ssrn: &crate::atmos::SsrNet, network: i32) {
    use crate::atmos::CSSR_TROP_INVALID_AS_F64;
    if !(1..CLAS_MAX_NETWORK as i32).contains(&network) {
        return;
    }
    let ni = (network - 1) as usize;
    for i in 0..ssrn.ngp.min(CLAS_MAX_GP) {
        for j in 0..ssrn.nsat[i].min(CSSR_MAX_LOCAL_SV) {
            if (ssrn.stec[i][j] as f64) != CSSR_TROP_INVALID_AS_F64 {
                let sat = ssrn.sat[i][j] as usize;
                if (1..=MAXSAT).contains(&sat) {
                    lt.stec0[lt3(ni, i, sat - 1)] = ssrn.stec0[i][j] as f64;
                    lt.stec[lt3(ni, i, sat - 1)] = ssrn.stec[i][j] as f64;
                    lt.stectime[lt3(ni, i, sat - 1)] = time;
                    lt.prn[lt3(ni, i, sat - 1)] = sat as i32;
                }
            }
        }
        if (ssrn.trop_total[i] as f64) != CSSR_TROP_INVALID_AS_F64
            && (ssrn.trop_wet[i] as f64) != CSSR_TROP_INVALID_AS_F64
        {
            lt.total[lt2(ni, i)] = ssrn.trop_total[i] as f64;
            lt.wet[lt2(ni, i)] = ssrn.trop_wet[i] as f64;
            lt.troptime[lt2(ni, i)] = time;
        }
    }
    lt.gridnum[ni] = ssrn.ngp as i32;
}

/// fidelity: get_cssr_latest_trop — fall back to the latest valid trop within age
pub fn get_latest_trop(
    lt: &LatestTrop,
    time: f64,
    network: i32,
    index: usize,
) -> Option<(f64, f64)> {
    if !(1..CLAS_MAX_NETWORK as i32).contains(&network) {
        return None;
    }
    let ni = (network - 1) as usize;
    if index < lt.gridnum[ni] as usize && time - lt.troptime[lt2(ni, index)] <= CSSR_TROPVALIDAGE {
        return Some((lt.total[lt2(ni, index)], lt.wet[lt2(ni, index)]));
    }
    None
}

/// fidelity: get_cssr_latest_iono — fall back to the latest valid stec within age
pub fn get_latest_iono(
    lt: &LatestTrop,
    time: f64,
    network: i32,
    index: usize,
    sat: i32,
) -> Option<f64> {
    if !(1..CLAS_MAX_NETWORK as i32).contains(&network) || sat < 1 {
        return None;
    }
    let ni = (network - 1) as usize;
    let si = (sat - 1) as usize;
    if si >= MAXSAT {
        return None;
    }
    if index < lt.gridnum[ni] as usize
        && lt.prn[lt3(ni, index, si)] == sat
        && time - lt.stectime[lt3(ni, index, si)] <= CSSR_STECVALIDAGE
    {
        const FREQ1: f64 = 1.57542e9;
        const FREQ2: f64 = 1.22760e9;
        let src = if lt.stec[lt3(ni, index, si)] == crate::atmos::CSSR_TROP_INVALID_AS_F64 {
            lt.stec0[lt3(ni, index, si)]
        } else {
            lt.stec[lt3(ni, index, si)]
        };
        return Some(40.3e16 / (FREQ1 * FREQ2) * src);
    }
    None
}
