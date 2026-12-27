//! ISB (inter-system bias) table — fidelity port of mrtk_clas_isb.c.
//!
//! Upstream corrects receiver-dependent inter-system biases directly on the
//! measurements in zdres: `meas[f] -= isb[f][0]` (phase) and
//! `meas[f+nf] -= isb[f][1]` (code). Table values are nanoseconds scaled by
//! 1e-9·CLIGHT into meters at read time. Rows key on receiver type, system
//! letter (G/J/E/R/C), frequency number, and observable type (P=code, L=phase).

use std::collections::HashMap;

pub const CLIGHT: f64 = 299792458.0;

pub const PHASE_CYCLE: f64 = -0.25;
pub const MAXRECTYP: usize = 100;

/// upstream nav->sfts table: receiver type exactly as stored by readL2C and
/// quarter-cycle shift in cycles. Entries intentionally preserve upstream's
/// short-line CRLF quirk instead of normalizing it away.
#[derive(Clone, Debug, Default)]
pub struct L2cShiftTable {
    pub entries: Vec<(String, f64)>,
}

fn scan_c_float(text: &str) -> f64 {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut digits = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return 0.0;
    }
    let mut end = i;
    if i < bytes.len()
        && (bytes[i] == b'e' || bytes[i] == b'E' || bytes[i] == b'd' || bytes[i] == b'D')
    {
        let exp_mark = i;
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let exp_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i > exp_start {
            end = i;
        } else {
            end = exp_mark;
        }
    }
    text[start..end]
        .replace(['d', 'D'], "E")
        .parse()
        .unwrap_or(0.0)
}

impl L2cShiftTable {
    /// fidelity: readL2C. Line lengths include the trailing newline exactly as
    /// upstream fgets/strlen sees them; malformed rows are errors, while rows
    /// shorter than 23 bytes receive the upstream default PHASE_CYCLE.
    pub fn parse(text: &str) -> Result<Self, String> {
        const TITLE: &[u8] = b"Quarter-Cycle Phase Shifts Table";
        let mut entries = Vec::new();
        for (count, raw) in text.split_inclusive('\n').enumerate() {
            let countheader = count + 1;
            let bytes = raw.as_bytes();
            if countheader == 1 && (bytes.len() < 32 || &bytes[..32] != TITLE) {
                return Err("l2c file title error".to_string());
            }
            if countheader <= 4 {
                continue;
            }
            let len_buf = bytes.len();
            let (rectyp, bias) = if len_buf > 22 && len_buf < 45 {
                let n = 20.min(len_buf);
                let rt = String::from_utf8_lossy(&bytes[..n]).trim_end().to_string();
                let bias = if len_buf > 21 {
                    scan_c_float(&raw[21..])
                } else {
                    0.0
                };
                (rt, bias)
            } else if len_buf < 23 && !raw.starts_with('\n') {
                let n = len_buf.saturating_sub(1);
                (
                    String::from_utf8_lossy(&bytes[..n]).into_owned(),
                    PHASE_CYCLE,
                )
            } else {
                return Err("l2c file format error".to_string());
            };
            entries.push((rectyp, bias));
            if entries.len() >= MAXRECTYP {
                return Err("l2c file size error".to_string());
            }
        }
        Ok(Self { entries })
    }

    /// quarter-cycle shift in cycles for a receiver type. Missing receiver
    /// rows are zero in upstream zdres; the -0.25 default applies only to a
    /// table row that itself omits the numeric field.
    pub fn bias(&self, rectype: &str) -> f64 {
        self.entries
            .iter()
            .find(|(rt, _)| rt == rectype)
            .map(|(_, bias)| *bias)
            .unwrap_or(0.0)
    }
}

/// fidelity: isL2C — CODE_L2S/L2L/L2X only.
pub fn is_l2c(code: u8) -> bool {
    code == mrtk_io::sigplan::obs2code("2S")
        || code == mrtk_io::sigplan::obs2code("2L")
        || code == mrtk_io::sigplan::obs2code("2X")
}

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
            if line.len() < 55 || line.starts_with(['-', '*']) {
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
    fn l2c_table_matches_upstream_edge_oracle() {
        let text = "Quarter-Cycle Phase Shifts Table                              2012/11/01\n\
                    ------------------------------------------------------------------------\n\
                    RECEIVER TYPE        BIAS\n\
                    ******************** **********************\n\
                    JAVAD TRE_G3T DELTA                0.25  \n\
                    Trimble NetR9                     -0.00  \n\
                    ShortType\n\
                    TrailType             0.25junk    \n";
        let table = L2cShiftTable::parse(text).unwrap();
        assert_eq!(table.entries.len(), 4);
        assert_eq!(table.bias("JAVAD TRE_G3T DELTA"), 0.25);
        assert_eq!(table.bias("Trimble NetR9"), 0.0);
        assert_eq!(table.bias("ShortType"), -0.25);
        assert_eq!(table.bias("TrailType"), 0.25);
        assert_eq!(table.bias("missing receiver"), 0.0);
    }

    #[test]
    fn l2c_table_preserves_upstream_length_and_crlf_edges() {
        let head = "Quarter-Cycle Phase Shifts Table                              2012/11/01\n\
                    ------------------------------------------------------------------------\n\
                    RECEIVER TYPE        BIAS\n\
                    ******************** **********************\n";
        let table = L2cShiftTable::parse(&format!("{head}CrType\r\n")).unwrap();
        assert_eq!(table.entries[0].0, "CrType\r");
        assert_eq!(table.entries[0].1, -0.25);
        assert!(L2cShiftTable::parse(&format!("{head}{}", "X".repeat(44) + "\n")).is_err());
        assert!(L2cShiftTable::parse("bad title\n").is_err());
        assert!(is_l2c(mrtk_io::sigplan::obs2code("2S")));
        assert!(is_l2c(mrtk_io::sigplan::obs2code("2L")));
        assert!(is_l2c(mrtk_io::sigplan::obs2code("2X")));
        assert!(!is_l2c(mrtk_io::sigplan::obs2code("2W")));
    }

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
