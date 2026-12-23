//! CSSR grid definition file reader — fidelity port of clas_read_grid_def.
//! two formats: legacy `<Network%d>` blocks with deg/min/sec columns, and the
//! QZSS "Compact Network ID GRID No." flat format (deg decimal).

use crate::atmos::CLAS_MAX_GP;

// fidelity: upstream CLAS_MAX_NETWORK is 13 — covers networks 1-12;
// network 14+ has no bank row home (the net14 utest semantics)
pub const CLAS_MAX_NETWORK: usize = 13;

#[derive(Clone)]
pub struct GridPos {
    /// [network][gridpoint] = {lat_deg, lon_deg, alt_m}; sentinel -1.0 marks end
    pub pos: Vec<Vec<[f64; 3]>>,
    pub gridsel: i32,
}

impl Default for GridPos {
    fn default() -> Self {
        let mut pos = vec![vec![[0.0f64; 3]; CLAS_MAX_GP]; CLAS_MAX_NETWORK];
        for net in pos.iter_mut() {
            net[0] = [-1.0, -1.0, -1.0];
        }
        GridPos { pos, gridsel: 0 }
    }
}

/// fidelity: clas_read_grid_def — returns Err on unrecognized file
pub fn read_grid_def(text: &str) -> Option<GridPos> {
    let mut gp = GridPos::default();
    let isqzss = text.contains("Compact Network ID    GRID No.");
    let legacy = text.contains("<CSSR Grid Definition>") || text.contains("<Network");
    if !isqzss && !legacy {
        return None;
    }
    let mut grid = [0usize; CLAS_MAX_NETWORK];
    if isqzss {
        gp.gridsel = 3;
        for line in text.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 5 {
                continue;
            }
            let (Ok(inet), Ok(_no), Ok(lat), Ok(lon), Ok(alt)) = (
                f[0].parse::<usize>(),
                f[1].parse::<i32>(),
                f[2].parse::<f64>(),
                f[3].parse::<f64>(),
                f[4].parse::<f64>(),
            ) else {
                continue;
            };
            if inet < CLAS_MAX_NETWORK && grid[inet] < CLAS_MAX_GP {
                gp.pos[inet][grid[inet]] = [lat, lon, alt];
                grid[inet] += 1;
                if grid[inet] < CLAS_MAX_GP {
                    gp.pos[inet][grid[inet]] = [-1.0, -1.0, -1.0];
                }
            }
        }
    } else {
        let mut cur_net: i32 = -1;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("<Network") {
                if let Some(end) = rest.find('>') {
                    cur_net = rest[..end].trim().parse().unwrap_or(-1);
                }
                continue;
            }
            if cur_net < 0 {
                continue;
            }
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 8 {
                continue;
            }
            let vals: Vec<f64> = f.iter().filter_map(|x| x.parse::<f64>().ok()).collect();
            if vals.len() < 8 {
                continue;
            }
            let (lath, latm, lats, lonh, lonm, lons, alt) = (
                vals[1], vals[2], vals[3], vals[4], vals[5], vals[6], vals[7],
            );
            let inet = cur_net as usize;
            if inet < CLAS_MAX_NETWORK && grid[inet] < CLAS_MAX_GP {
                gp.pos[inet][grid[inet]] = [
                    lath + latm / 60.0 + lats / 3600.0,
                    lonh + lonm / 60.0 + lons / 3600.0,
                    alt,
                ];
                grid[inet] += 1;
                if grid[inet] < CLAS_MAX_GP {
                    gp.pos[inet][grid[inet]] = [-1.0, -1.0, -1.0];
                }
            }
        }
    }
    Some(gp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qzss_format_parses() {
        let text = "Compact Network ID    GRID No.  Latitude     Longitude   Ellipsoidal height\n\
                    \u{20}                1           1     24.75        125.37                0.00\n\
                    \u{20}                1           2     24.83        125.17                0.00\n";
        let gp = read_grid_def(text).unwrap();
        assert_eq!(gp.gridsel, 3);
        assert!((gp.pos[1][0][0] - 24.75).abs() < 1e-9);
        assert!((gp.pos[1][0][1] - 125.37).abs() < 1e-9);
        assert!((gp.pos[1][1][0] - 24.83).abs() < 1e-9);
    }
}
