fn main() {
    let pcvs =
        mrtk_models::antenna::read_antex(std::path::Path::new("upstream_replay/igs14_L5copy.atx"))
            .unwrap_or_default();
    eprintln!("parsed {} antennas", pcvs.len());
    if let Some(p) = pcvs.iter().find(|p| p.atype.starts_with("TRM59800")) {
        eprintln!("TRM59800 atype={}", p.atype);
        for i in 0..5 {
            eprintln!(
                "slot{}: off=({:.2},{:.2},{:.2}) var0={:.5} var5={:.5} var10={:.5}",
                i,
                p.off[i][0],
                p.off[i][1],
                p.off[i][2],
                p.var[i].first().copied().unwrap_or(0.0),
                p.var[i].get(5).copied().unwrap_or(0.0),
                p.var[i].get(10).copied().unwrap_or(0.0)
            );
        }
    } else {
        eprintln!("TRM59800 NOT FOUND");
    }
}
