//! ISB (inter-system bias) table — fidelity port of mrtk_clas_isb.c.
//!
//! Upstream corrects receiver-dependent inter-system biases directly on the
//! measurements in zdres: `meas[f] -= isb[f][0]` (phase) and
//! `meas[f+nf] -= isb[f][1]` (code). Table values are nanoseconds scaled by
//! 1e-9·CLIGHT into meters at read time. Rows key on receiver type, system
//! letter (G/J/E/R/C), frequency number, and observable type (P=code, L=phase).

use std::collections::HashMap;

pub const CLIGHT: f64 = 299792458.0;

/// (sys-letter, freq-number, type-letter) -> bias in meters
pub struct IsbTable {
    pub entries: HashMap<(char, u8, char), f64>,
}

impl IsbTable {
    /// parse the upstream isb.tbl format — whitespace-aligned columns:
    /// `RECEIVER TYPE(20) RECEIVER TYPE (BASE)(20) S F O  BIAS(ns)` — the
    /// receiver-type field is fixed-width 20 chars; system/freq/type follow.
    pub fn parse(text: &str, rectype: &str) -> Self {
        let mut entries = HashMap::new();
        for line in text.lines() {
            if line.len() < 55 || line.starts_with(|c: char| c == '-' || c == '*') {
                continue;
            }
            let rt = line.get(0..20).unwrap_or("").trim();
            if rt != rectype.trim() {
                continue;
            }
            let rest = &line[40..];
            let mut it = rest.split_whitespace();
            let (Some(sys), Some(freq), Some(typ), Some(bias)) =
                (it.next(), it.next(), it.next(), it.next())
            else {
                continue;
            };
            if let Ok(ns) = bias.parse::<f64>() {
                let key = (
                    sys.chars().next().unwrap_or(' '),
                    freq.parse().unwrap_or(0),
                    typ.chars().next().unwrap_or(' '),
                );
                entries.insert(key, ns * 1e-9 * CLIGHT);
            }
        }
        IsbTable { entries }
    }

    /// bias in meters for (sys letter, frequency number, type) — type 'P' code,
    /// 'L' phase; absent entries are zero per upstream default
    pub fn bias(&self, sys: char, freq: u8, typ: char) -> f64 {
        self.entries.get(&(sys, freq, typ)).copied().unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_trimble_netr9() {
        let text = "Trimble NetR9        CLAS                 J 1 P            -4.369897330\n\
                    Trimble NetR9        CLAS                 J 2 P            -11.340486950\n\
                    Trimble NetR9        CLAS                 G 1 P            0.000000000\n";
        let tbl = IsbTable::parse(text, "Trimble NetR9");
        assert!((tbl.bias('J', 1, 'P') - (-4.369897330e-9 * CLIGHT)).abs() < 1e-6);
        assert!((tbl.bias('J', 2, 'P') - (-11.340486950e-9 * CLIGHT)).abs() < 1e-6);
        assert_eq!(tbl.bias('G', 1, 'P'), 0.0);
        assert_eq!(tbl.bias('J', 1, 'L'), 0.0);
    }
}
