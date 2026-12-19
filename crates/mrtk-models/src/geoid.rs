//! Embedded EGM96 geoid heights (1x1 deg grid). fidelity: mrtk_geoid.c geoidh_emb —
//! bilinear interpolation over the 361x181 grid (lon x lat). egm96 file models and the
//! gsi japan grid are not ported (v1 embedded only, matching upstream default).
static GEOID: &[u8] = include_bytes!("data/geoid_emb.bin");

fn grid(i: usize, j: usize) -> f64 {
    let off = (i * 181 + j) * 4;
    f32::from_le_bytes([GEOID[off], GEOID[off + 1], GEOID[off + 2], GEOID[off + 3]]) as f64
}

fn interpb(y: &[f64; 4], a: f64, b: f64) -> f64 {
    y[0] * (1.0 - a) * (1.0 - b) + y[1] * a * (1.0 - b) + y[2] * (1.0 - a) * b + y[3] * a * b
}

/// geoid height (m) at pos {lat,lon} (rad). fidelity: geoidh_emb — range
/// {W,E,S,N} = {0,360,-90,90} deg, 1 deg cells, edge rows clamped (i2/j2 cap).
pub fn geoidh(pos: &[f64; 2]) -> f64 {
    // fidelity: geoidh wrapper — negative lon wraps by +360; the east boundary is
    // exclusive with a 1e-12 epsilon (lon=360 exactly is OUT, lon=-360 wraps to 0 IN)
    let mut lon = pos[1].to_degrees();
    let lat = pos[0].to_degrees();
    if lon < 0.0 {
        lon += 360.0;
    }
    if lon < 0.0 || 360.0 - 1e-12 < lon || lat < -90.0 || 90.0 < lat {
        return 0.0;
    }
    const RANGE: [f64; 4] = [0.0, 360.0, -90.0, 90.0];
    let mut a = (lon - RANGE[0]) / 1.0;
    let mut b = (lat - RANGE[2]) / 1.0;
    let i1 = a as usize;
    a -= i1 as f64;
    let i2 = if i1 < 360 { i1 + 1 } else { i1 };
    let j1 = b as usize;
    b -= j1 as f64;
    let j2 = if j1 < 180 { j1 + 1 } else { j1 };
    let y = [grid(i1, j1), grid(i2, j1), grid(i1, j2), grid(i2, j2)];
    interpb(&y, a, b)
}
