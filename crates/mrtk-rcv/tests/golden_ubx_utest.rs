//! Source-derived UBX receiver behavioral lanes for upstream
//! `develop @ b9bf8206` `src/data/rcv/mrtk_rcv_ublox.c`. The RXM-RAW oracle is
//! generated from the upstream rcvraw corpus `ubx_20080526.ubx`.

use mrtk_rcv::ubx::{input_ubx, UbxInput};

fn format_obs(inp: &UbxInput) -> String {
    let raw = &inp.raw;
    let mut out = format!(
        "ret=1 n={} time={} {:.12}\n",
        raw.obs.n, raw.time.sec, raw.time.frac
    );
    for e in &raw.obs.data[..raw.obs.n] {
        out.push_str(&format!(
            "sat={} P={:.12} L={:.12} D={:.9} S={} I={} C={} lock={:.6}\n",
            e.sat,
            e.p[0],
            e.l[0],
            e.d[0],
            e.snr[0],
            e.lli[0],
            e.code[0],
            raw.lockt[(e.sat - 1) as usize][0]
        ));
    }
    out
}

fn feed_with_opt(path: &str, opt: &str) -> (Vec<i32>, UbxInput, String) {
    let bytes = std::fs::read(format!("{}/tests/data/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut inp = UbxInput::default();
    inp.opt = opt.to_string();
    let mut rets = Vec::new();
    let mut events = String::new();
    for &b in &bytes {
        let ret = input_ubx(&mut inp, b);
        if ret != 0 {
            rets.push(ret);
        }
        if ret == 1 {
            events.push_str(&format_obs(&inp));
        }
    }
    (rets, inp, events)
}

fn feed(path: &str) -> (Vec<i32>, UbxInput, String) {
    feed_with_opt(path, "")
}

#[test]
fn rxmraw_frames_return_observation_events() {
    let (rets, _inp, _) = feed("ubx_rxmraw_first3.ubx");
    assert_eq!(rets, [1, 1, 1]);
}

#[test]
fn rxmraw_first_three_epochs_match_b9bf_oracle_bitwise_display() {
    let (_, _, events) = feed("ubx_rxmraw_first3.ubx");
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/ubx_rxmraw_first3_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(events, oracle);
}

#[test]
fn rxmraw_invcp_and_tadj_options_match_b9bf_oracles() {
    for (opt, oracle_name) in [
        ("-INVCP", "ubx_rxmraw_one_invcp_b9bf_oracle.txt"),
        ("-TADJ=1", "ubx_rxmraw_one_tadj1_b9bf_oracle.txt"),
    ] {
        let (_, _, events) = feed_with_opt("ubx_rxmraw_one.ubx", opt);
        let oracle = std::fs::read_to_string(format!(
            "{}/tests/data/{oracle_name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        assert_eq!(events, oracle, "opt {opt}");
    }
}
