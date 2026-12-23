//! grid-point selection around the user position.
//!
//! fidelity: mrtklib src/clas/mrtk_clas_grid.c — pickup_candidates_of_grid/
//! find_grid_surround_pos/calc_3points_weight. nearest-first cache limited to
//! MAX_GRID_CACHE, same-network triangle/quad selection with 0.04-degree
//! rectangularity test, barycentric weights via 2x2 inverse.

const MAX_GRID_CACHE: usize = 8;
const MAX_DIST_KM: f64 = 100.0;
const RE_WGS84: f64 = 6_378_137.0;
const D2R: f64 = std::f64::consts::PI / 180.0;
const R2D: f64 = 180.0 / std::f64::consts::PI;

/// fidelity: clas_grid_t — selected surrounding gridpoints and interpolation
/// weights/matrices. Arrays keep upstream's fixed four-point capacity.
#[derive(Clone, Copy, Default)]
pub struct ClasGrid {
    pub gmat: [[f64; 4]; 4],
    pub weight: [f64; 4],
    pub emat: [f64; 4],
    pub index: [usize; 4],
    pub network: i32,
    pub num: usize,
}

/// one candidate grid point
#[derive(Clone, Copy, Default)]
pub struct GridInfo {
    pub pos: [f64; 3],
    pub network: i32,
    /// scratch: distance during pickup, interpolation weight after calc
    pub weight: f64,
    pub index: usize,
}

// fidelity: pickup_candidates_of_grid — sea-level points (height==0) within
// MAX_DIST, insertion-sorted nearest-first, cache-capped
pub fn pickup_candidates(
    grid_pos: &[Vec<[f64; 3]>],
    grid_stat: &[Vec<i32>],
    network: i32,
    pos_llh: [f64; 2],
) -> Vec<GridInfo> {
    let start = if network > 0 { network as usize } else { 1 };
    let end = if network > 0 {
        (network + 1) as usize
    } else {
        grid_pos.len().min(64)
    };
    let mut out: Vec<GridInfo> = Vec::new();
    for inet in start..end {
        if inet >= grid_pos.len() {
            break;
        }
        for (i, gp) in grid_pos[inet].iter().enumerate() {
            if (gp[0] + 1.0).abs() < 1e-4
                && (gp[1] + 1.0).abs() < 1e-4
                && (gp[2] + 1.0).abs() < 1e-4
            {
                break; // sentinel-terminated list
            }
            if gp[2].abs() > 1e-4
                || grid_stat
                    .get(inet)
                    .and_then(|s| s.get(i))
                    .copied()
                    .unwrap_or(1)
                    == 0
            {
                continue;
            }
            let dd0 = RE_WGS84 * (pos_llh[0] - gp[0] * D2R);
            let dd1 = RE_WGS84 * (pos_llh[1] - gp[1] * D2R) * pos_llh[0].cos();
            let d = (dd0 * dd0 + dd1 * dd1).sqrt().max(1.0);
            if d > MAX_DIST_KM * 1000.0 {
                continue;
            }
            let cand = GridInfo {
                pos: *gp,
                network: inet as i32,
                weight: d,
                index: i,
            };
            let j = out.iter().position(|g| d < g.weight).unwrap_or(out.len());
            if j >= MAX_GRID_CACHE {
                continue;
            }
            out.insert(j.min(out.len()), cand);
            out.truncate(MAX_GRID_CACHE);
        }
    }
    out
}

// fidelity: find_grid_surround_pos — pick 3 or 4 same-network points forming
// the cell around the user: first + rectangular second/third + closing fourth
// (angle orthogonality + 0.04-degree alignment test)
pub fn find_grid_surround(cands: &[GridInfo]) -> Vec<usize> {
    if cands.len() < 2 {
        return Vec::new();
    }
    let first = if cands.len() > 2
        && cands[1].network == cands[2].network
        && cands[0].network != cands[1].network
    {
        1
    } else {
        0
    };
    let fnet = cands[first].network;
    let fpos = cands[first].pos;
    let mut picked = vec![first];
    // second point
    let mut second: Option<usize> = None;
    for (i, c) in cands.iter().enumerate().skip(1) {
        if i != first && c.network == fnet {
            second = Some(i);
            break;
        }
    }
    let Some(s2) = second else { return picked };
    picked.push(s2);
    let dd12 = [
        (cands[s2].pos[0] - fpos[0]) * D2R,
        (cands[s2].pos[1] - fpos[1]) * D2R,
    ];
    // third point: orthogonal to the first edge
    let mut third: Option<usize> = None;
    let mut dd13 = [0.0; 2];
    for (i, c) in cands.iter().enumerate().skip(1) {
        if i == first || i == s2 || c.network != fnet {
            continue;
        }
        let d = [(c.pos[0] - fpos[0]) * D2R, (c.pos[1] - fpos[1]) * D2R];
        let n12 = (dd12[0] * dd12[0] + dd12[1] * dd12[1]).sqrt();
        let nd = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if n12 > 0.0 && nd > 0.0 {
            let cosv = (dd12[0] * d[0] + dd12[1] * d[1]) / (n12 * nd);
            // fidelity: upstream accepts any non-perfectly-collinear third
            // grid (cos < 1.0) — a stricter threshold rejects valid lattice
            // triples and shifts the interpolation geometry
            if cosv.abs() < 1.0 {
                third = Some(i);
                dd13 = d;
                break;
            }
        }
    }
    let Some(s3) = third else {
        // upstream falls back to the single nearest point when no surround
        // triangle exists; the first+second pair is not interpolable
        return vec![first];
    };
    picked.push(s3);
    // fourth point: closes the rectangle
    for (i, c) in cands.iter().enumerate().skip(1) {
        if i == first || i == s2 || i == s3 || c.network != fnet {
            continue;
        }
        let d = [(c.pos[0] - fpos[0]) * D2R, (c.pos[1] - fpos[1]) * D2R];
        let n12 = (dd12[0] * dd12[0] + dd12[1] * dd12[1]).sqrt();
        let n13 = (dd13[0] * dd13[0] + dd13[1] * dd13[1]).sqrt();
        let nd = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if n12 > 0.0 && n13 > 0.0 && nd > 0.0 {
            let c1 = ((dd12[0] * d[0] + dd12[1] * d[1]) / (n12 * nd)).abs();
            let c2 = ((dd13[0] * d[0] + dd13[1] * d[1]) / (n13 * nd)).abs();
            let aligned = (cands[s2].pos[1] - c.pos[1]).abs() < 0.04
                && (cands[s3].pos[0] - c.pos[0]).abs() < 0.04
                || (cands[s2].pos[0] - c.pos[0]).abs() < 0.04
                    && (cands[s3].pos[1] - c.pos[1]).abs() < 0.04;
            if c1 < 1.0 && c2 < 1.0 && aligned {
                picked.push(i);
                break;
            }
        }
    }
    picked
}

// fidelity: calc_3points_weight — barycentric weights via inverse of the edge
// matrix (user position in degrees)
pub fn calc_3points_weight(pos_llh_deg: [f64; 2], sel: &[GridInfo]) -> [f64; 3] {
    let u00 = sel[1].pos[0] - sel[0].pos[0];
    let u01 = sel[1].pos[1] - sel[0].pos[1];
    let u10 = sel[2].pos[0] - sel[0].pos[0];
    let u11 = sel[2].pos[1] - sel[0].pos[1];
    let det = u00 * u11 - u01 * u10;
    if det.abs() < 1e-12 {
        return [1.0, 0.0, 0.0];
    }
    let e0 = pos_llh_deg[0] - sel[0].pos[0];
    let e1 = pos_llh_deg[1] - sel[0].pos[1];
    let dd0 = (u11 * e0 - u01 * e1) / det;
    let dd1 = (-u10 * e0 + u00 * e1) / det;
    [1.0 - dd0 - dd1, dd0, dd1]
}

// fidelity: mrtk_clas_grid.c — bilinear interpolation matrix construction.
// U rows per grid relative to grid0: [dlat, dlon, dlat*dlon, 1] (degrees);
// Gmat = inverse(U); Emat = same basis at the user position. returns None on
// singular geometry.
pub fn bilinear_gmat_emat(
    sel: &[GridInfo],
    user_lat_deg: f64,
    user_lon_deg: f64,
) -> Option<(Vec<Vec<f64>>, [f64; 4])> {
    if sel.len() != 4 {
        return None;
    }
    let mut u = [[0.0f64; 4]; 4];
    for (i, g) in sel.iter().enumerate() {
        let dlat = g.pos[0] - sel[0].pos[0];
        let dlon = g.pos[1] - sel[0].pos[1];
        u[0][i] = dlat;
        u[1][i] = dlon;
        u[2][i] = dlat * dlon;
        u[3][i] = 1.0;
    }
    // fidelity: upstream Gmat equals the inverse of the per-grid-rows basis
    // matrix M (verified against trace Gmat values) — i.e. the transpose of
    // the basis-rows layout; build M directly and invert
    let mut m = [[0.0f64; 4]; 4];
    for j in 0..4 {
        for r in 0..4 {
            m[j][r] = u[r][j];
        }
    }
    let inv = matinv4(m)?;
    let dlat = user_lat_deg - sel[0].pos[0];
    let dlon = user_lon_deg - sel[0].pos[1];
    let emat = [dlat, dlon, dlat * dlon, 1.0];
    Some((inv, emat))
}

/// fidelity: clas_get_grid_index — scan both channels, keep the sticky network
/// once chosen, select one/three/four surrounding points and compute upstream
/// inverse-distance or barycentric weights. `pos_llh` is radians as in upstream.
pub fn select_grid(
    channels: &[crate::dispatch::ChannelState],
    grid: &mut ClasGrid,
    pos_llh: [f64; 2],
    gridsel: i32,
) -> usize {
    let mut by_ch = Vec::new();
    for ch in channels {
        by_ch.push(pickup_candidates(
            &ch.grid_pos.pos,
            &ch.grid_stat,
            grid.network,
            pos_llh,
        ));
    }
    if by_ch.is_empty() {
        return 0;
    }
    let ch = if by_ch.len() > 1 && by_ch[1].len() > by_ch[0].len() {
        1
    } else {
        0
    };
    let cands = &by_ch[ch];
    if cands.is_empty() {
        return 0;
    }
    let picked = if cands.len() >= 3 && cands[0].network <= 12 {
        if gridsel == 0 || cands[0].weight > gridsel as f64 {
            find_grid_surround(cands)
        } else {
            vec![0]
        }
    } else {
        vec![0]
    };
    if picked.is_empty() {
        return 0;
    }
    let n = picked.len().min(4);
    let sel: Vec<GridInfo> = picked.iter().take(n).map(|&i| cands[i]).collect();
    if n == 3 {
        grid.weight[..3].copy_from_slice(&calc_3points_weight(
            [pos_llh[0] * R2D, pos_llh[1] * R2D],
            &sel,
        ));
    } else {
        let sum: f64 = sel.iter().map(|g| 1.0 / g.weight).sum();
        for (i, g) in sel.iter().enumerate() {
            grid.weight[i] = 1.0 / (g.weight * sum);
        }
    }
    if n == 4 {
        if let Some((gmat, _)) = bilinear_gmat_emat(&sel, pos_llh[0] * R2D, pos_llh[1] * R2D) {
            for r in 0..4 {
                for c in 0..4 {
                    grid.gmat[r][c] = gmat[r][c];
                }
            }
        }
    }
    let dlat = pos_llh[0] * R2D - sel[0].pos[0];
    let dlon = pos_llh[1] * R2D - sel[0].pos[1];
    grid.emat = [dlat, dlon, dlat * dlon, 1.0];
    if grid.network == 0 {
        grid.network = sel[0].network;
    }
    for i in 0..4 {
        grid.index[i] = if i < n { sel[i].index } else { 0 };
        if i >= n {
            grid.weight[i] = 0.0;
        }
    }
    grid.num = n;
    n
}

// 4x4 inverse by Gauss-Jordan with partial pivoting — matches matinv semantics
// closely enough at this size (f64, well-conditioned lattice geometry)
fn matinv4(mut a: [[f64; 4]; 4]) -> Option<Vec<Vec<f64>>> {
    let mut inv = [[0.0f64; 4]; 4];
    for (i, row) in inv.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    for col in 0..4 {
        let mut piv = col;
        for r in (col + 1)..4 {
            if a[r][col].abs() > a[piv][col].abs() {
                piv = r;
            }
        }
        if a[piv][col].abs() < 1e-14 {
            return None;
        }
        if piv != col {
            a.swap(piv, col);
            inv.swap(piv, col);
        }
        let d = a[col][col];
        for j in 0..4 {
            a[col][j] /= d;
            inv[col][j] /= d;
        }
        for r in 0..4 {
            if r == col {
                continue;
            }
            let f = a[r][col];
            for j in 0..4 {
                a[r][j] -= f * a[col][j];
                inv[r][j] -= f * inv[col][j];
            }
        }
    }
    Some(inv.iter().map(|row| row.to_vec()).collect())
}
