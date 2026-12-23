fn main() {
    let text = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    let mut sys = mrtk_opt::legacy::SysOpts::default();
    let mut sweep = None;
    let out = mrtk_opt::toml::loadopts_toml_str(&text, &mut sys, &mut sweep);
    println!(
        "ok={} count={} warnings={}",
        out.ok,
        out.count,
        out.warnings.len()
    );
    for w in out.warnings.iter().take(30) {
        println!("  W: {w}");
    }
    println!(
        "mode={} nf={} signals-elmin={}",
        sys.prcopt.mode, sys.prcopt.nf, sys.prcopt.elmin
    );
}
