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
    pub next_orbit: usize,
    pub next_clock: usize,
}

impl Default for BankCtrl {
    fn default() -> Self {
        BankCtrl {
            orbits: vec![OrbitBankEntry::default(); CLAS_BANK_NUM],
            clocks: vec![ClockBankEntry::default(); CLAS_BANK_NUM],
            next_orbit: 0,
            next_clock: 0,
        }
    }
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
}
