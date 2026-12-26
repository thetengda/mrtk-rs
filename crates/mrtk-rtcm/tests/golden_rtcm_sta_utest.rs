//! fidelity: RTCM3 1005/1006 stationary-reference-position and 1007/1008
//! antenna-descriptor station messages. Frames and decoded field expectations
//! are upstream encoder+decoder oracle rows.

fn hexbytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn rtcm3_station_messages_match_upstream_oracle() {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rtcm_sta_oracle.txt"),
    )
    .unwrap();
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        let cols: Vec<&str> = line.split('|').collect();
        let type_: i32 = cols[0].parse().unwrap();
        let frame = hexbytes(cols[1]);
        let mut rtcm = mrtk_rtcm::rtcm::Rtcm::default();
        let mut ret = 0;
        for b in frame {
            let r = mrtk_rtcm::rtcm::input_rtcm3(&mut rtcm, b);
            if r != 0 {
                ret = r;
            }
        }
        assert_eq!(ret, 5, "type {type_}");
        assert_eq!(rtcm.sta_name, "0123");
        match type_ {
            1005 | 1006 => {
                assert_eq!(rtcm.sta_itrf, 20);
                assert!((rtcm.sta_pos[0] + 3957021.1234).abs() < 5e-5);
                assert!((rtcm.sta_pos[1] - 3310222.9876).abs() < 5e-5);
                assert!((rtcm.sta_pos[2] - 4882422.5432).abs() < 5e-5);
                assert_eq!(rtcm.sta_del, [0.0; 3]);
                if type_ == 1005 {
                    assert_eq!(rtcm.sta_deltype, 0);
                    assert_eq!(rtcm.sta_hgt, 0.0);
                } else {
                    assert_eq!(rtcm.sta_deltype, 1);
                    assert!((rtcm.sta_hgt - 1.2345).abs() < 5e-5);
                }
            }
            1007 | 1008 => {
                assert_eq!(rtcm.sta_antsetup, 2);
                assert_eq!(rtcm.sta_antdes, "TRM59800.00");
                if type_ == 1007 {
                    assert_eq!(rtcm.sta_antsno, "");
                } else {
                    assert_eq!(rtcm.sta_antsno, "SN123");
                }
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn rtcm1230_glonass_code_phase_bias_matches_upstream_oracle() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/rtcm1230_glocp_oracle.txt"
    ))
    .unwrap();
    let cols: Vec<&str> = text.trim().split('|').collect();
    let hex = cols[1];
    let frame: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut rtcm = mrtk_rtcm::rtcm::Rtcm::default();
    let mut ret = 0;
    for b in frame {
        let r = mrtk_rtcm::rtcm::input_rtcm3(&mut rtcm, b);
        if r != 0 {
            ret = r;
        }
    }
    assert_eq!(ret, 5);
    assert_eq!(rtcm.staid, 7);
    assert_eq!(rtcm.sta_glo_cp_align, 1);
    assert!((rtcm.sta_glo_cp_bias[0] - 0.12).abs() < 1e-12);
    assert!((rtcm.sta_glo_cp_bias[1] + 0.34).abs() < 1e-12);
    assert!((rtcm.sta_glo_cp_bias[2] - 1.0).abs() < 1e-12);
    assert!((rtcm.sta_glo_cp_bias[3] + 2.0).abs() < 1e-12);
    assert_eq!(rtcm.nmsg3[230], 1);
}

#[test]
fn rtcm1230_encoder_matches_upstream_frame_bytes() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/rtcm1230_glocp_oracle.txt"
    ))
    .unwrap();
    let cols: Vec<&str> = text.trim().split('|').collect();
    let mut rtcm = mrtk_rtcm::rtcm::Rtcm::default();
    rtcm.staid = 7;
    rtcm.sta_glo_cp_align = 1;
    rtcm.sta_glo_cp_bias = [0.12, -0.34, 1.0, -2.0];
    assert_eq!(mrtk_rtcm::rtcm::gen_rtcm3(&mut rtcm, 1230), 1);
    let got = rtcm.buff[..rtcm.nbyte]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    assert_eq!(got, cols[1]);
}
