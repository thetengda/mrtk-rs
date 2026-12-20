//! satellite/signal health exclusion — fidelity: mrtklib src/clas/mrtk_clas_osr.c
//! clas_osr_healthexclude. non-QZS satellites are excluded wholesale on any
//! nonzero health flag; QZS is never excluded as a whole — instead the
//! unhealthy bands' L/P slots are zeroed (0x20=L1, 0x08=L2, 0x04=L5) and the
//! slot bitmask reported.

use mrtk_io::rinex_obs::Obs;
use mrtk_io::sigplan::code2freq_num;

/// canonical upstream satno() band layout — QZS occupies 96-105
fn is_qzs(sat: i32) -> bool {
    (96..=105).contains(&sat)
}

/// returns true when the satellite is excluded wholesale; otherwise zeroes
/// the unhealthy band slots in-place and reports them in `masked`
pub fn clas_osr_healthexclude(obs: &mut Obs, svh: i32, masked: &mut u32) -> bool {
    *masked = 0;
    if svh == 0 {
        return false;
    }
    if !is_qzs(obs.sat) {
        return true;
    }
    if svh & 0x2C == 0 {
        return false;
    }
    for j in 0..obs.code.len() {
        let band = if obs.code[j] != 0 {
            code2freq_num(obs.code[j] as u8)
        } else {
            0
        };
        if (band == 1 && (svh & 0x20) != 0)
            || (band == 2 && (svh & 0x08) != 0)
            || (band == 5 && (svh & 0x04) != 0)
        {
            obs.l[j] = 0.0;
            obs.p[j] = 0.0;
            *masked |= 1u32 << j;
        }
    }
    false
}
