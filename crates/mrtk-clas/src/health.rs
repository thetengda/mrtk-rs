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

/// reference-station id encoding for NMEA output — fidelity: mrtk_clas.c
/// clas_nmea_refid. one decimal digit per channel (CLAS L6 PRNs 193-199 map
/// to digits 1-7) at the hundreds/tens place plus the facility digit; a
/// facility mismatch across channels yields 9 in the units place.
pub fn clas_nmea_refid(channels: &[(bool, i32, i32)], nch: usize) -> i32 {
    // channels: (use, l6prn, facility) per channel
    let mut fac: i32 = -1;
    let mut id = 0;
    for (ch, &(use_, l6prn, facility)) in channels.iter().enumerate().take(nch.min(2)) {
        if !use_ {
            continue;
        }
        let digit = l6prn - 192;
        if (1..=7).contains(&digit) {
            id += digit * if ch == 0 { 100 } else { 10 };
        }
        if facility >= 0 {
            fac = if fac < 0 || fac == facility + 1 {
                facility + 1
            } else {
                9
            };
        }
    }
    if id != 0 {
        id + if fac < 0 { 0 } else { fac }
    } else {
        0
    }
}
