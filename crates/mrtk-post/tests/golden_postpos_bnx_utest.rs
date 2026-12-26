//! utest parity lane: BINEX input accepted by postpos readobsnav dispatch.
//! upstream oracle: b9bf rnx2rtkp on 0627239Q.bnx (+ optional sept_2019239.nav),
//! ts=2019-08-27 16:00:00, te=16:10:00, PMODE_SINGLE/GPS. FNV hashes cover every
//! solution row; sample rows pin the human-readable oracle text.

use mrtk_core::time::epoch2time;
use mrtk_opt::types::PrcOpt;
use mrtk_post::postpos::postpos;
use std::path::Path;

fn data_file(rel: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(rel)
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

fn fnv_rows(rows: &[String]) -> u64 {
    let mut h = 14695981039346656037u64;
    for row in rows {
        for b in row.as_bytes().iter().chain(b"\n".iter()) {
            h ^= *b as u64;
            h = h.wrapping_mul(1099511628211);
        }
    }
    h
}

fn run_case(inputs: &[&str], outfile: &str) -> (i32, String, Vec<String>) {
    let popt = PrcOpt::default();
    std::env::set_current_dir("/tmp").ok();
    let _ = std::fs::remove_file(outfile);
    let stat = postpos(
        epoch2time(&[2019.0, 8.0, 27.0, 16.0, 0.0, 0.0]),
        epoch2time(&[2019.0, 8.0, 27.0, 16.0, 10.0, 0.0]),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        inputs,
        outfile,
        "",
        "",
    );
    let text = std::fs::read_to_string(outfile).unwrap();
    let rows: Vec<String> = text
        .lines()
        .filter(|l| l.starts_with("2019/"))
        .map(str::to_string)
        .collect();
    (stat, text, rows)
}

#[test]
fn golden_postpos_bnx_spp_input_with_rinex_nav() {
    let bnx = data_file("../mrtk-rtksvr/tests/data/clas239_full/0627239Q.bnx");
    let nav = data_file("../mrtk-ppprtk/tests/sept_2019239.nav");
    let (stat, text, rows) = run_case(&[&bnx, &nav], "post_bnx.pos");
    assert_eq!(stat, 0);
    assert!(
        text.contains("% obs end   : 2019/08/27 16:10:00.0 GPST (week2068 231000.0s)"),
        "upstream readbnxt time screen determines the output header span"
    );
    assert_eq!(rows.len(), 581, "one row per upstream 1Hz epoch");
    assert_eq!(fnv_rows(&rows), 0x1f50a5fe0f92f67d);
    assert_eq!(
        rows[0],
        "2019/08/27 16:00:20.000   36.103635183  140.086327917    76.0737   5   6   7.5323   5.7041  20.7186  -3.2223  -3.1700   2.1314   0.00    0.0"
    );
    assert_eq!(
        rows.last().map(String::as_str),
        Some("2019/08/27 16:10:00.000   36.103633242  140.086325177    75.5734   5   6   7.7147   5.8623  22.2835  -3.7279   1.7179   5.8132   0.00    0.0")
    );
}

#[test]
fn golden_postpos_bnx_spp_self_contained_nav() {
    let bnx = data_file("../mrtk-rtksvr/tests/data/clas239_full/0627239Q.bnx");
    let (stat, text, rows) = run_case(&[&bnx], "post_bnx_only.pos");
    assert_eq!(stat, 0);
    assert!(text.contains("% obs end   : 2019/08/27 16:10:00.0 GPST"));
    assert_eq!(rows.len(), 581);
    assert_eq!(fnv_rows(&rows), 0x63dcb4a3651f7cde);
    assert_eq!(
        rows[0],
        "2019/08/27 16:00:20.000   36.103632278  140.086324868    74.6345   5   6   7.5323   5.7041  20.7186  -3.2223  -3.1700   2.1314   0.00    0.0"
    );
    assert_eq!(
        rows[2],
        "2019/08/27 16:00:22.000   36.103629425  140.086323083    72.8727   5   6   7.5328   5.7045  20.7240  -3.2247  -3.1643   2.1574   0.00    0.0"
    );
}
