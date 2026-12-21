fn main() {
    // upstream receiver approx position 157U (from RINEX header — fetch at runtime is overkill; use golden mean ECEF approx)
    // 35.85N 140.03E — convert quickly inside
    let lat = 35.850f64.to_radians();
    let lon = 140.030f64.to_radians();
    let h = 71.0f64;
    let a = 6378137.0f64;
    let e2 = 6.69437999014e-3;
    let n = a / (1.0 - e2 * lat.sin() * lat.sin()).sqrt();
    let rr = [
        (n + h) * lat.cos() * lon.cos(),
        (n + h) * lat.cos() * lon.sin(),
        (n * (1.0 - e2) + h) * lat.sin(),
    ];
    // 2025-06-06 20:00:17 UTC and 20:52:12 UTC
    for (h_, m, s) in [(20u8, 0u8, 17u8), (20, 52, 12)] {
        let ep = [2025.0, 6.0, 6.0, h_ as f64, m as f64, s as f64];
        let t = mrtk_core::time::Gtime::from_epoch(&ep).unwrap();
        let erpv = [0.0f64; 3];
        let d = mrtk_models::tides::tidedisp_solid(t, &rr, 5, &erpv);
        println!("{}:{}:{} dr={:.4} {:.4} {:.4}", h_, m, s, d[0], d[1], d[2]);
    }
}
