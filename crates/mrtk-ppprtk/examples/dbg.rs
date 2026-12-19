use mrtk_core::coord::ecef2pos;
fn main() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests");
    let grid_text = std::fs::read_to_string(format!("{dir}/clas_grid.def")).unwrap();
    let grid_def = mrtk_clas::griddef::read_grid_def(&grid_text).unwrap();
    let rr0 = [-3957240.1233, 3310370.8778, 3737527.7041];
    let pos0 = ecef2pos(&rr0);
    println!("receiver llh rad: {:.4} {:.4}", pos0[0], pos0[1]);
    println!(
        "receiver llh deg: {:.2} {:.2}",
        pos0[0].to_degrees(),
        pos0[1].to_degrees()
    );
    // what does the grid contain for network 1
    for net in 1..=3usize {
        let pts: Vec<[f64; 3]> = grid_def.pos[net].iter().take(4).cloned().collect();
        println!("net{net} first points: {pts:?}");
    }
    let empty: Vec<Vec<i32>> = Vec::new();
    for net in 1..=30 {
        let cands =
            mrtk_clas::gridsel::pickup_candidates(&grid_def.pos, &empty, net, [pos0[0], pos0[1]]);
        println!("net{net}: {} candidates", cands.len());
        if !cands.is_empty() {
            let sel = mrtk_clas::gridsel::find_grid_surround(&cands);
            println!("  surround indices: {sel:?} (of {})", cands.len());
        }
    }
}
