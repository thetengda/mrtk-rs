//! CLAS grid ocean-loading BLQ reader.
//!
//! fidelity: mrtk_clas_grid.c readblqgrid. The file is the standard BLQ
//! layout with site names `net-gridno`; each record stores three comment
//! lines followed by six rows of eleven constituents. The harmonic array is
//! row-major in the six BLQ rows and constituent-major in stride six, exactly
//! as upstream readblqrecord.

use crate::atmos::CLAS_MAX_GP;
use crate::griddef::CLAS_MAX_NETWORK;

#[derive(Clone)]
pub struct ClasOload {
    /// gridpoint lon/lat degrees parsed from the BLQ comment line
    pub pos: Vec<[f64; 2]>,
    /// per-gridpoint 11 constituents × 6 BLQ rows
    pub odisp: Vec<[f64; 66]>,
    pub gridnum: usize,
}

impl Default for ClasOload {
    fn default() -> Self {
        Self {
            pos: vec![[0.0; 2]; CLAS_MAX_GP],
            odisp: vec![[0.0; 66]; CLAS_MAX_GP],
            gridnum: 0,
        }
    }
}

fn numbers(line: &str) -> Vec<f64> {
    line.split_whitespace()
        .filter_map(|v| v.parse::<f64>().ok())
        .collect()
}

/// fidelity: readblqgrid — Err on open/record failure upstream; this API takes
/// text and therefore returns None on malformed or empty input.
pub fn read_blq_grid(text: &str) -> Option<Vec<ClasOload>> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<ClasOload> = (0..CLAS_MAX_NETWORK)
        .map(|_| ClasOload::default())
        .collect();
    let mut i = 0usize;
    let mut loaded = false;
    while i < lines.len() {
        let line = lines[i].trim_end();
        if line.starts_with("$$") || line.len() < 2 {
            i += 1;
            continue;
        }
        let mut parts = line.trim().split('-');
        let (Some(net_s), Some(grid_s)) = (parts.next(), parts.next()) else {
            i += 1;
            continue;
        };
        let Ok(net) = net_s.trim().parse::<usize>() else {
            i += 1;
            continue;
        };
        let Ok(gridno) = grid_s
            .split_whitespace()
            .next()
            .unwrap_or("")
            .parse::<usize>()
        else {
            i += 1;
            continue;
        };
        if !(1..=CLAS_MAX_NETWORK).contains(&net) || !(1..=CLAS_MAX_GP).contains(&gridno) {
            i += 1;
            continue;
        }
        if i + 3 >= lines.len() {
            break;
        }
        let coord_line = lines[i + 3];
        let tail = coord_line
            .split_once("lon/lat:")
            .map(|(_, tail)| tail)
            .unwrap_or(coord_line);
        let coord = numbers(tail);
        if coord.len() >= 2 {
            out[net - 1].pos[gridno - 1] = [coord[0], coord[1]];
        }

        let mut rows = Vec::new();
        let mut j = i + 4;
        while j < lines.len() && rows.len() < 6 {
            let rec = lines[j];
            if !rec.trim_start().starts_with("$$") {
                let vals = numbers(rec);
                if vals.len() >= 11 {
                    rows.push(vals[..11].to_vec());
                }
            }
            j += 1;
        }
        if rows.len() != 6 {
            return None;
        }
        for (row, vals) in rows.iter().enumerate() {
            for (c, v) in vals.iter().enumerate() {
                out[net - 1].odisp[gridno - 1][row + c * 6] = *v;
            }
        }
        out[net - 1].gridnum += 1;
        loaded = true;
        i = j;
    }
    loaded.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_network_grid_keyed_blq_record() {
        let text = "$$ header\n\
                    7-17\n\
                    $$ c1\n\
                    $$ c2\n\
                    $$ 7-17, RADI TANG lon/lat:  140.0300 35.8500 0.000\n\
                    1 2 3 4 5 6 7 8 9 10 11\n\
                    12 13 14 15 16 17 18 19 20 21 22\n\
                    23 24 25 26 27 28 29 30 31 32 33\n\
                    34 35 36 37 38 39 40 41 42 43 44\n\
                    45 46 47 48 49 50 51 52 53 54 55\n\
                    56 57 58 59 60 61 62 63 64 65 66\n";
        let oload = read_blq_grid(text).unwrap();
        assert_eq!(oload[6].gridnum, 1);
        assert_eq!(oload[6].pos[16], [140.03, 35.85]);
        assert_eq!(oload[6].odisp[16][0], 1.0);
        assert_eq!(oload[6].odisp[16][6], 2.0);
        assert_eq!(oload[6].odisp[16][1], 12.0);
        assert_eq!(oload[6].odisp[16][65], 66.0);
    }
}
