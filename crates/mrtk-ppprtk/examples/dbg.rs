// verdict probe: at a fixed query time, compare bank-newest vs retrieval-returned
use mrtk_clas::dispatch::{feed_byte, ChannelState};
fn main() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests");
    let l6 = std::fs::read(format!("{dir}/2019239Q.l6")).unwrap();
    let grid_text = std::fs::read_to_string(format!("{dir}/clas_grid.def")).unwrap();
    let mut ch = ChannelState {
        grid_pos: mrtk_clas::griddef::read_grid_def(&grid_text).unwrap(),
        ..Default::default()
    };
    let frames = l6.len() / 250;
    for fi in 0..2200.min(frames) {
        for &b in &l6[fi * 250..(fi + 1) * 250] {
            feed_byte(&mut ch, b, 2068);
        }
    }
    for t in [1566923900.0, 1566924100.0] {
        let newest_clk = ch
            .bank
            .clocks
            .iter()
            .filter(|e| e.in_use)
            .map(|e| e.time_gps_s)
            .fold(0.0f64, f64::max);
        let newest_orb = ch
            .bank
            .orbits
            .iter()
            .filter(|e| e.in_use)
            .map(|e| e.time_gps_s)
            .fold(0.0f64, f64::max);
        println!("t={t:.0}: bank newest clk={newest_clk:.1} orb={newest_orb:.1}");
        if let Some(corr) = mrtk_clas::corr::bank_get_close(&ch.bank, t, 7, false) {
            println!(
                "  retrieval returned: clk_t0={:.1} orb_t0={:.1}",
                corr.time[25][1], corr.time[25][0]
            );
        } else {
            println!("  retrieval returned NONE");
        }
    }
}
