fn main() {
    let b = mrtk_models::tides::read_blq(std::path::Path::new("upstream_replay/clas_grid.blq"));
    match b {
        Some(blq) => {
            println!("entries: {}", blq.entries.len());
            if let Some(e) = blq.entries.first() {
                println!(
                    "first: lat={} lon={} odisp0={:.5}",
                    e.lat, e.lon, e.odisp[0]
                );
            }
        }
        None => println!("parse failed"),
    }
}
