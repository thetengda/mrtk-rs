//! realtime observation conversion into the postprocessing PPP observation
//! shape. fidelity: upstream engines read obsd_t directly through
//! mrtk_sigplan_resolve/obsP/obsL/obscode; current upstream resolve is the
//! identity over engine slots, so the slot order is preserved exactly here.

use mrtk_io::rinex_obs::{Obs as PppObs, NOBSSLOT};
use mrtk_io::sigplan::code2obs;
use mrtk_rtcm::msm::{Obsd, SNR_UNIT};

fn pack_obscode(code: u8) -> u16 {
    let s = code2obs(code).as_bytes();
    if s.len() >= 2 {
        (s[0] as u16) << 8 | s[1] as u16
    } else {
        0
    }
}

/// Convert one realtime rover/base row into the RINEX-facing PPP row. `nf`
/// is the processing-option frequency count: upstream corr_meas loops the
/// first nf engine slots, independent of how many extended slots the receiver
/// decoder populated.
pub fn obsd_to_ppp_obs(d: &Obsd, nf: usize) -> PppObs {
    let mut out = PppObs {
        time: d.time,
        sat: d.sat,
        rcv: d.rcv.max(0) as u8,
        ..PppObs::default()
    };
    for f in 0..nf.min(NOBSSLOT) {
        out.code[f] = pack_obscode(d.code[f]);
        out.l[f] = d.l[f];
        out.p[f] = d.p[f];
        out.d[f] = d.d[f];
        out.snr[f] = d.snr[f] as f64 * SNR_UNIT;
        out.lli[f] = d.lli[f];
    }
    out
}
