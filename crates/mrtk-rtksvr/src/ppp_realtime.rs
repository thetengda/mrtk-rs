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

/// fidelity: rtksvrstart's prcopt→rtk.opt consumption for the PPP subset.
/// The existing postprocessing default remains untouched; realtime ownership
/// copies the configured solver values explicitly.
pub fn ppp_options_from_prcopt(prc: &mrtk_opt::types::PrcOpt) -> mrtk_ppp::ppp::PppOptions {
    let mut opt = mrtk_ppp::ppp::PppOptions {
        elmin: prc.elmin,
        semicodeless_fact: prc.semicodeless_fact,
        armaxiter: prc.armaxiter.max(0) as usize,
        elmaskar: prc.elmaskar,
        ar: prc.modear >= 1,
        arsys: prc.arsys,
        ionocorr: prc.ionocorr != 0,
        pppopt: prc.pppopt.clone(),
        correction: prc.correction,
        ionoopt: prc.ionoopt,
        unbias: prc.unbias != 0,
        maxbiasdt: prc.maxbiasdt as f64,
        sigplan: prc.sigplan,
        maxinno: prc.maxinno,
        thresslip: prc.thresslip,
        maxout: prc.maxout.max(0) as u32,
        thresdop: prc.thresdop,
        sateph: prc.sateph,
        tidecorr: prc.tidecorr != 0,
        tidecorr_mode: prc.tidecorr,
        tropopt: prc.tropopt,
        mode: prc.mode,
        dynamics: prc.dynamics != 0,
        ru: prc.ru,
        phase_windup: prc.posopt[2] != 0,
        exclude_eclipse: prc.posopt[3] != 0,
        satellite_pcv: prc.posopt[0] != 0,
        receiver_pcv: prc.posopt[1] != 0,
        snrmask: mrtk_core::misc::SnrMask {
            ena: [prc.snrmask.ena[0] != 0, prc.snrmask.ena[1] != 0],
            mask: prc.snrmask.mask,
        },
        ..Default::default()
    };
    opt.err = prc.err;
    opt.eratio = prc.eratio;
    opt.uraratio = prc.uraratio;
    opt.prn.copy_from_slice(&prc.prn[..6]);
    opt.thresar = [prc.thresar[0], prc.thresar[1]];
    opt
}
