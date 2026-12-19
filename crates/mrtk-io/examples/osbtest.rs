fn main() {
    let obs = mrtk_io::rinex_obs::read_rinex_obs(std::path::Path::new(
        "/home/ubuntu/pppwork/ECJ02_26050100_01H.obs",
    ))
    .unwrap();
    for o in obs.iter().take(8) {
        println!(
            "sat{} code[0]={:04x} code[1]={:04x} p=[{:.2},{:.2}] l=[{:.2},{:.2}]",
            o.sat, o.code[0], o.code[1], o.p[0], o.p[1], o.l[0], o.l[1]
        );
    }
}
