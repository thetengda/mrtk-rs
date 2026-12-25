//! fidelity: upstream SBF PVTGeodetic(4007) receiver-position lane. The
//! fixture is the first valid 96-byte PVT block in the MALIB SBF corpus.

use mrtk_rcv::sbf::{input_sbf, Raw};

fn c_e15(v: f64) -> String {
    let s = format!("{v:.15e}");
    let (mantissa, exp) = s.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    format!(
        "{}e{}{:02}",
        mantissa,
        if exp < 0 { "-" } else { "+" },
        exp.abs()
    )
}

#[test]
fn sbf_pvtgeodetic_position_matches_b9bf_oracle() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/sbf_pvt4007.bin"
    ))
    .unwrap();
    let oracle = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/sbf_pvt4007_b9bf_oracle.txt"
    ))
    .unwrap();

    let mut raw = Raw::default();
    let mut lines = String::new();
    let mut bc = 0usize;
    for &byte in &bytes {
        bc += 1;
        if input_sbf(&mut raw, byte) == 5 {
            lines.push_str(&format!(
                "bc={bc} ret=5 pos={} {} {}\n",
                c_e15(raw.sta_pos[0]),
                c_e15(raw.sta_pos[1]),
                c_e15(raw.sta_pos[2])
            ));
        }
    }
    assert_eq!(lines, oracle);
}
