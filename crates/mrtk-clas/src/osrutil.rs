//! OSR signal-matching utilities.
//!
//! fidelity: mrtklib src/clas/mrtk_clas_osr.c — code_on_same_freq/count_nsig/
//! clas_osr_bias_smode/osr_l1idx/osr_l1_pri. exact-match-first then same-
//! frequency fallback for bias slot resolution.

/// frequency index of an obs code within its system (fidelity: code2freq_idx
/// simplified to the CLAS-relevant systems — band of the code letter digit)
pub fn code_freq_idx(sys: i32, code: i32) -> i32 {
    if code <= 0 {
        return -1;
    }
    // OBSCODES digit encodes the band: 1x=L1/E1, 2x=L2, 5x=L5/E5a, 6x=E6/L6,
    // 7x=E5b, 8x=E5ab, 3x=BDS B1? — upstream maps per-system; the band digit
    // suffices for same-frequency equality which is all this port needs
    let band = code % 100 / 10; // hmm — fallback below
    let _ = band;
    // actual band: the first character of the obs designator — in the integer
    // table the tens digit of (code%100) is not reliable; use the well-known
    // ranges from the OBSCODES ordering instead
    let c = code;
    // L1 family
    if matches!(c, 1..=13) {
        return match sys {
            s if s == sys_gps() || s == sys_qzs() => 1,
            _ => 1,
        };
    }
    if matches!(c, 14..=23) {
        return 2;
    }
    if matches!(c, 24..=26) {
        return 5;
    }
    if matches!(c, 27..=29) {
        return 7;
    }
    // fidelity-fix: 30..=36 are all E6/L6-family codes (6A/6B/6C/6X/6Z/6S/6L
    // per the OBSCODES table) — the earlier split mapped 6X/6Z/6S/6L to band 8
    // (E5ab), corrupting same-frequency fallback for any E6-involved lane
    if matches!(c, 30..=36) {
        return 6;
    }
    if matches!(c, 37..=39) {
        return 8;
    }
    if matches!(c, 40..=41) {
        return 2; // BDS B1? — 2I/2Q are B1 band in CSSR ordering
    }
    if matches!(c, 42..=43) {
        return 6;
    }
    if matches!(c, 44..=46) {
        return 3;
    }
    -1
}

fn sys_gps() -> i32 {
    1
}
fn sys_qzs() -> i32 {
    5
}

// fidelity: code_on_same_freq — equality or same frequency index
pub fn code_on_same_freq(sys: i32, code1: i32, code2: i32) -> bool {
    if code1 == code2 {
        return true;
    }
    if code1 == 0 || code2 == 0 {
        return false;
    }
    let f1 = code_freq_idx(sys, code1);
    let f2 = code_freq_idx(sys, code2);
    f1 >= 0 && f1 == f2
}

// fidelity: count_nsig
pub fn count_nsig(smode: &[i32]) -> usize {
    smode.iter().filter(|&&m| m != 0).count()
}

// fidelity: clas_osr_bias_smode — exact code match wins when its phase bias is
// valid; otherwise the first smode on the same frequency; exact is the fallback
pub fn bias_smode(smode_row: &[i32], sys: i32, code: i32, pbias: &[f64], invalid: f64) -> i32 {
    let nsig = count_nsig(smode_row).min(crate::ssr::MAXCODE);
    let mut exact = 0i32;
    for &smode in smode_row.iter().take(nsig) {
        if smode != 0 && code == smode {
            exact = smode;
            break;
        }
    }
    if exact != 0 && pbias.get((exact - 1) as usize).copied().unwrap_or(invalid) != invalid {
        return exact;
    }
    // experiment BIAS_EXACT: disable the same-frequency substitution — the
    // fallback applies biases across signal types (L2W bias onto L2C
    // observations); upstream-valid for matching-type receivers but a
    // systematic-error suspect for mixed-signal receivers like the F9P
    if std::env::var("BIAS_EXACT").is_err() {
        for &smode in smode_row.iter().take(nsig) {
            if smode != 0 && code_on_same_freq(sys, code, smode) {
                return smode;
            }
        }
    }
    exact
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_match_with_valid_pbias() {
        // smode row: L1C=1 at slot 0, L2W=20 at slot 1
        let smode = [1, 20, 0, 0];
        let pbias = [0.2, 0.3];
        assert_eq!(bias_smode(&smode, sys_gps(), 1, &pbias, -10000.0), 1);
        assert_eq!(bias_smode(&smode, sys_gps(), 20, &pbias, -10000.0), 20);
    }

    #[test]
    fn same_freq_fallback() {
        // ask for L1P(2) but only L1C(1) in row — same L1 frequency
        let smode = [1, 20, 0, 0];
        let pbias = [-10000.0, 0.3];
        assert_eq!(
            bias_smode(&smode, sys_gps(), 2, &pbias, -10000.0),
            1,
            "L1P falls back to L1C same freq"
        );
    }

    #[test]
    fn count() {
        assert_eq!(count_nsig(&[1, 20, 0, 25]), 3);
        assert_eq!(count_nsig(&[0, 0, 0]), 0);
    }
}
