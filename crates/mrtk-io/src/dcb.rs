//! CODE-style DCB reader. fidelity: mrtk_peph.c readdcb/readdcbf.
use mrtk_core::coord::CLIGHT;
use mrtk_core::time::str2num;
use mrtk_core::MrtkError;
use std::path::Path;

use crate::bias_sinex::{satid2no, MAXSAT};
use crate::ionex::expand_path;

pub const MAXRCV: usize = 64;

/// satellite and receiver differential code biases in metres. fidelity:
/// nav_t cbias/rbias lane; owned Rust result replaces in-place nav allocation
#[derive(Debug, Clone)]
pub struct Dcb {
    pub cbias: [[f64; 3]; MAXSAT],
    pub rbias: [[[f64; 3]; 2]; MAXRCV],
}

impl Default for Dcb {
    fn default() -> Self {
        Self {
            cbias: [[0.0; 3]; MAXSAT],
            rbias: [[[0.0; 3]; 2]; MAXRCV],
        }
    }
}

fn read_dcb_file(path: &Path, dcb: &mut Dcb, stations: Option<&[&str]>) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let mut typ = 0usize;
    let mut str2 = String::new();
    for line in text.lines() {
        if line.contains("DIFFERENTIAL (P1-P2) CODE BIASES") {
            typ = 1;
        } else if line.contains("DIFFERENTIAL (P1-C1) CODE BIASES") {
            typ = 2;
        } else if line.contains("DIFFERENTIAL (P2-C2) CODE BIASES") {
            typ = 3;
        }
        let mut fields = line.split_whitespace();
        let Some(str1) = fields.next() else {
            continue;
        };
        if let Some(second) = fields.next() {
            str2.clear();
            str2.push_str(second);
        }
        if typ == 0 {
            continue;
        }
        let cbias = str2num(line, 26, 9);
        if cbias == 0.0 {
            continue;
        }
        if let Some(sta) = stations.filter(|_| str1 == "G" || str1 == "R") {
            if let Some(i) = sta.iter().position(|name| *name == str2) {
                if i < MAXRCV {
                    let j = usize::from(str1 == "R");
                    dcb.rbias[i][j][typ - 1] = cbias * 1e-9 * CLIGHT;
                }
            }
        } else {
            let sat = satid2no(str1);
            if sat > 0 {
                dcb.cbias[(sat - 1) as usize][typ - 1] = cbias * 1e-9 * CLIGHT;
            }
        }
    }
}

/// fidelity: readdcb — wildcard-expanded files processed in expansion order;
/// satellite cbias starts zeroed for each result, missing files are skipped
/// and the API still succeeds. Stations are optional receiver-name import.
pub fn readdcb(pattern: &str, stations: Option<&[&str]>) -> Result<Dcb, MrtkError> {
    let mut dcb = Dcb::default();
    for path in expand_path(pattern) {
        read_dcb_file(&path, &mut dcb, stations);
    }
    Ok(dcb)
}
