//! upstream oracle lanes for the current partial `mrtk convert` application
//! surface: qgc_tools embedded-RTCM equivalence, synthetic UBX X20 RAWX signal
//! mapping, and receiver-native raw input conversion oracles.

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::Path;
use std::process::Command;

fn run_convert(args: &[String], dir: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .arg("convert")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn body_lines(path: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap();
    let pos = text.find("END OF HEADER").unwrap();
    text[pos..].lines().skip(1).map(str::to_string).collect()
}

fn gz_bytes(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/convert")
        .join(name);
    let mut out = Vec::new();
    GzDecoder::new(std::fs::File::open(path).unwrap())
        .read_to_end(&mut out)
        .unwrap();
    out
}

fn body_bytes(path: &Path) -> Vec<u8> {
    let data = std::fs::read(path).unwrap();
    let pos = data
        .windows(b"END OF HEADER".len())
        .position(|w| w == b"END OF HEADER")
        .unwrap();
    data[data[pos..].iter().position(|&b| b == b'\n').unwrap() + pos + 1..].to_vec()
}

fn oracle_body_bytes(name: &str) -> Vec<u8> {
    let data = gz_bytes(name);
    let pos = data
        .windows(b"END OF HEADER".len())
        .position(|w| w == b"END OF HEADER")
        .unwrap();
    data[data[pos..].iter().position(|&b| b == b'\n').unwrap() + pos + 1..].to_vec()
}

fn header_lines_without_date(path: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap();
    let end = text.find("END OF HEADER").unwrap();
    let line_end = text[end..].find('\n').unwrap() + end;
    text[..=line_end]
        .lines()
        .enumerate()
        .map(|(i, line)| {
            if i == 1 {
                format!("{}{}", &line[..40], &line[60..])
            } else {
                line.to_string()
            }
        })
        .collect()
}

fn oracle_header_lines_without_date(name: &str) -> Vec<String> {
    let data = gz_bytes(name);
    let text = String::from_utf8(data).unwrap();
    let end = text.find("END OF HEADER").unwrap();
    let line_end = text[end..].find('\n').unwrap() + end;
    text[..=line_end]
        .lines()
        .enumerate()
        .map(|(i, line)| {
            if i == 1 {
                format!("{}{}", &line[..40], &line[60..])
            } else {
                line.to_string()
            }
        })
        .collect()
}

fn checksum_ubx(message: &[u8]) -> (u8, u8) {
    let mut a = 0u8;
    let mut b = 0u8;
    for &x in message {
        a = a.wrapping_add(x);
        b = b.wrapping_add(a);
    }
    (a, b)
}

fn push_rawx_meas(
    payload: &mut Vec<u8>,
    index: usize,
    epoch: usize,
    system: u8,
    satellite: u8,
    signal: u8,
    carrier: f64,
) {
    let pr = 24_000_000.0 + 100.0 * index as f64 + epoch as f64;
    payload.extend_from_slice(&pr.to_le_bytes());
    payload.extend_from_slice(&carrier.to_le_bytes());
    payload.extend_from_slice(&(-1000.0f32).to_le_bytes());
    payload.extend_from_slice(&[system, satellite, signal, 7]);
    payload.extend_from_slice(&2000u16.to_le_bytes());
    payload.extend_from_slice(&[45, 0, 0, 0, 7, 0]);
}

fn rawx_fixture() -> Vec<u8> {
    let signals = [
        (0, 1, 0),
        (3, 20, 4),
        (3, 20, 5),
        (3, 20, 7),
        (2, 10, 8),
        (3, 21, 15),
    ];
    let mut frames = Vec::new();
    for epoch in 0..3 {
        let mut payload = Vec::new();
        payload.extend_from_slice(&(259_000.0 + epoch as f64).to_le_bytes());
        payload.extend_from_slice(&2440u16.to_le_bytes());
        payload.extend_from_slice(&[18, signals.len() as u8, 1, 1, 0, 0]);
        for (index, &(system, satellite, signal)) in signals.iter().enumerate() {
            push_rawx_meas(
                &mut payload,
                index,
                epoch,
                system,
                satellite,
                signal,
                120_000_000.0 + epoch as f64,
            );
        }
        let mut message = vec![0x02, 0x15];
        message.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        message.extend_from_slice(&payload);
        let (a, b) = checksum_ubx(&message);
        frames.extend_from_slice(&[0xB5, 0x62]);
        frames.extend_from_slice(&message);
        frames.extend_from_slice(&[a, b]);
    }
    frames
}

fn rawx_scan_types_fixture() -> Vec<u8> {
    let signals = [
        (0, 1, 0),
        (3, 20, 4),
        (3, 20, 5),
        (3, 20, 7),
        (2, 10, 8),
        (3, 21, 15),
    ];
    let mut frames = Vec::new();
    for epoch in 0..3 {
        let mut payload = Vec::new();
        payload.extend_from_slice(&(259_000.0 + epoch as f64).to_le_bytes());
        payload.extend_from_slice(&2440u16.to_le_bytes());
        payload.extend_from_slice(&[18, signals.len() as u8, 1, 1, 0, 0]);
        for (index, &(system, satellite, signal)) in signals.iter().enumerate() {
            push_rawx_meas(
                &mut payload,
                index,
                epoch,
                system,
                satellite,
                signal,
                if epoch == 1 {
                    120_000_000.0 + epoch as f64
                } else {
                    0.0
                },
            );
        }
        let mut message = vec![0x02, 0x15];
        message.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        message.extend_from_slice(&payload);
        let (a, b) = checksum_ubx(&message);
        frames.extend_from_slice(&[0xB5, 0x62]);
        frames.extend_from_slice(&message);
        frames.extend_from_slice(&[a, b]);
    }
    frames
}

fn obs_types(
    path: &Path,
) -> (
    std::collections::BTreeMap<char, Vec<String>>,
    Vec<(String, Vec<String>)>,
) {
    let mut types: std::collections::BTreeMap<char, Vec<String>> = Default::default();
    let mut system = ' ';
    let mut header = true;
    let mut rows = Vec::new();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        if header {
            if line.contains("SYS / # / OBS TYPES") {
                if !line.starts_with(' ') {
                    system = line.chars().next().unwrap();
                    types.insert(system, Vec::new());
                }
                let vals: Vec<String> = line[7..60.min(line.len())]
                    .split_whitespace()
                    .map(str::to_string)
                    .collect();
                types.get_mut(&system).unwrap().extend(vals);
            }
            if line.contains("END OF HEADER") {
                header = false;
            }
        } else if line.starts_with('>') {
            rows.push((line.to_string(), Vec::new()));
        } else if let Some((_, satellites)) = rows.last_mut() {
            if line.len() >= 3 {
                satellites.push(line.to_string());
            }
        }
    }
    (types, rows)
}

#[test]
fn convert_ubx_x20_rawx_matches_upstream_signal_mapping_check() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_x20_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let raw = dir.join("synthetic.ubx");
    let obs = dir.join("synthetic.obs");
    std::fs::write(&raw, rawx_fixture()).unwrap();
    let args = vec![
        "-r".into(),
        "ubx".into(),
        "-v".into(),
        "3.04".into(),
        "-od".into(),
        "-os".into(),
        "-o".into(),
        obs.to_string_lossy().into_owned(),
        "synthetic.ubx".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        header_lines_without_date(&obs),
        oracle_header_lines_without_date("upstream_ubx_x20.obs.gz"),
        "X20 observation header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&obs),
        oracle_body_bytes("upstream_ubx_x20.obs.gz"),
        "X20 observation body differs from upstream convert oracle"
    );
    let override_obs = dir.join("override.obs");
    let override_args = vec![
        "-r".into(),
        "ubx".into(),
        "-v".into(),
        "3.04".into(),
        "-od".into(),
        "-os".into(),
        "-hc".into(),
        "test comment".into(),
        "-hm".into(),
        "MARK".into(),
        "-hn".into(),
        "1234".into(),
        "-ht".into(),
        "GEODETIC".into(),
        "-ho".into(),
        "OBSERVER/AGENCY".into(),
        "-hr".into(),
        "RNO/RTYPE/RVER".into(),
        "-ha".into(),
        "ANO/ATYPE/ASET".into(),
        "-hp".into(),
        "1/2/3".into(),
        "-hd".into(),
        "4/5/6".into(),
        "-o".into(),
        override_obs.to_string_lossy().into_owned(),
        "synthetic.ubx".into(),
    ];
    let override_out = run_convert(&override_args, &dir);
    assert!(
        override_out.status.success(),
        "{}",
        String::from_utf8_lossy(&override_out.stderr)
    );
    assert_eq!(
        header_lines_without_date(&override_obs),
        oracle_header_lines_without_date("upstream_ubx_x20_headers.obs.gz"),
        "X20 header overrides differ from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&override_obs),
        oracle_body_bytes("upstream_ubx_x20_headers.obs.gz"),
        "X20 override observation body differs from upstream convert oracle"
    );
    let (types, rows) = obs_types(&obs);
    assert_eq!(rows.len(), 3, "epoch count");
    assert!(types.get(&'C').unwrap().iter().any(|x| x == "C6I"));
    assert!(types.get(&'C').unwrap().iter().any(|x| x == "C1P"));
    assert!(types.get(&'C').unwrap().iter().any(|x| x == "C5P"));
    assert!(types.get(&'E').unwrap().iter().any(|x| x == "C6B"));
    for (epoch, (_, sats)) in rows.iter().enumerate() {
        let expected = [
            ("G01", "C1C", 24_000_000.0 + epoch as f64),
            ("C20", "C6I", 24_000_100.0 + epoch as f64),
            ("C20", "C1P", 24_000_200.0 + epoch as f64),
            ("C20", "C5P", 24_000_300.0 + epoch as f64),
            ("E10", "C6B", 24_000_400.0 + epoch as f64),
        ];
        for (sat, code, want) in expected {
            let line = sats
                .iter()
                .find(|line| line.starts_with(sat))
                .unwrap_or_else(|| panic!("missing {sat}"));
            let sysc = sat.chars().next().unwrap();
            let ix = types[&sysc].iter().position(|x| x == code).unwrap();
            let start = 3 + 16 * ix;
            let got: f64 = line[start..start + 14].trim().parse().unwrap();
            assert_eq!(got, want, "{sat}/{code}");
        }
        assert!(!sats.iter().any(|line| line.starts_with("C21")));
    }
}

fn fletcher(data: &[u8]) -> [u8; 2] {
    let mut c1 = 0u8;
    let mut c2 = 0u8;
    for &b in data {
        c1 = c1.wrapping_add(b);
        c2 = c2.wrapping_add(c1);
    }
    [c1, c2]
}

fn qgc_frames(data: &[u8]) -> Vec<(u8, u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 8 <= data.len() {
        if data[i] != 0x51 || data[i + 1] != 0x47 {
            i += 1;
            continue;
        }
        let length = data[i + 4] as usize | ((data[i + 5] as usize) << 8);
        let end = i + 8 + length;
        if end <= data.len() && fletcher(&data[i + 2..end - 2]) == data[end - 2..end] {
            out.push((data[i + 2], data[i + 3], data[i..end].to_vec()));
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

fn navtime(template: &[u8], week: u16, tow_ms: u32) -> Vec<u8> {
    let mut payload = template[6..template.len() - 2].to_vec();
    payload[1] = 2;
    payload[10..12].copy_from_slice(&week.to_le_bytes());
    payload[12..16].copy_from_slice(&tow_ms.to_le_bytes());
    let mut body = template[2..6].to_vec();
    body.extend_from_slice(&payload);
    let checksum = fletcher(&body);
    let mut out = template[..2].to_vec();
    out.extend_from_slice(&body);
    out.extend_from_slice(&checksum);
    out
}

fn rtcm3_frames(data: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 6 <= data.len() && data[i] == 0xD3 {
        let end = i + ((((data[i + 1] & 3) as usize) << 8) | data[i + 2] as usize) + 6;
        out.push((
            ((data[i + 3] as u16) << 4) | ((data[i + 4] as u16) >> 4),
            data[i..end.min(data.len())].to_vec(),
        ));
        i = end;
    }
    out
}

fn rtcm3_frame_offsets(data: &[u8]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 6 <= data.len() && data[i] == 0xD3 {
        let end = i + ((((data[i + 1] & 3) as usize) << 8) | data[i + 2] as usize) + 6;
        if end > data.len() {
            break;
        }
        out.push((i, end));
        i = end;
    }
    out
}

fn msm_tow_ms(frame: &[u8]) -> u32 {
    let bits = frame[3..10].iter().fold(0u64, |v, &b| (v << 8) | b as u64);
    ((bits >> 2) & 0x3FFF_FFFF) as u32
}

fn build_mixed_qgc_stream(rtcm_data: &[u8], qgc_data: &[u8]) -> Vec<u8> {
    let frames = qgc_frames(qgc_data);
    let template = frames
        .iter()
        .find(|(g, n, _)| (*g, *n) == (0x08, 0x21))
        .unwrap()
        .2
        .clone();
    let mut head = Vec::new();
    let mut seconds: Vec<Vec<Vec<u8>>> = Vec::new();
    let mut current = None;
    for (g, n, frame) in frames {
        if (g, n) == (0x08, 0x21) {
            seconds.push(Vec::new());
            current = Some(seconds.len() - 1);
        } else if let Some(ix) = current {
            seconds[ix].push(frame);
        } else {
            head.push(frame);
        }
    }
    let rtcm = rtcm3_frames(rtcm_data);
    let mut out = head.concat();
    let mut inserted = 0usize;
    let mut week = 1709u16;
    let mut last = None;
    for (i, (msgtype, frame)) in rtcm.iter().enumerate() {
        let bds = rtcm[i..(i + 5).min(rtcm.len())]
            .iter()
            .find(|(t, _)| *t == 1127)
            .map(|(_, f)| f);
        if *msgtype == 1077 && bds.is_some_and(|f| f.len() >= 10) {
            let tow = (msm_tow_ms(bds.unwrap()) + 14000) % 604800000;
            if last.is_some_and(|last| tow < last) {
                week += 1;
            }
            last = Some(tow);
            out.extend_from_slice(b"$GQGSV,1,1,00,1*65\r\n");
            out.extend_from_slice(&navtime(&template, week, tow));
            if inserted < seconds.len() {
                out.extend_from_slice(&seconds[inserted].concat());
                inserted += 1;
            }
        }
        out.extend_from_slice(frame);
    }
    out
}

#[test]
fn convert_ubx_x20_retains_scan_types_filtered_by_tint() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_scan_types_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("synthetic.ubx"), rawx_scan_types_fixture()).unwrap();
    let obs = dir.join("out.obs");
    let args = vec![
        "-r".into(),
        "ubx".into(),
        "-v".into(),
        "3.04".into(),
        "-ti".into(),
        "2".into(),
        "-od".into(),
        "-os".into(),
        "-o".into(),
        "out.obs".into(),
        "synthetic.ubx".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        header_lines_without_date(&obs),
        oracle_header_lines_without_date("upstream_ubx_x20_scan_types.obs.gz"),
        "scan-pass observation type header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&obs),
        oracle_body_bytes("upstream_ubx_x20_scan_types.obs.gz"),
        "scan-pass observation type body differs from upstream convert oracle"
    );
}

#[test]
fn convert_sbf_fuet_matches_upstream_obs_nav() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_sbf_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../mrtk-rtksvr/tests/data/rtksvr_empty/FUET284f_200s.sbf");
    std::fs::write(dir.join("input.sbf"), std::fs::read(input).unwrap()).unwrap();
    let obs = dir.join("out.obs");
    let nav = dir.join("out.nav");
    let args = vec![
        "-r".into(),
        "sbf".into(),
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input.sbf".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        header_lines_without_date(&obs),
        oracle_header_lines_without_date("upstream_sbf_fuet.obs.gz"),
        "SBF obs header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&obs),
        oracle_body_bytes("upstream_sbf_fuet.obs.gz"),
        "SBF obs body differs from upstream convert oracle"
    );
    assert_eq!(
        header_lines_without_date(&nav),
        oracle_header_lines_without_date("upstream_sbf_fuet.nav.gz"),
        "SBF nav header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&nav),
        oracle_body_bytes("upstream_sbf_fuet.nav.gz"),
        "SBF nav body differs from upstream convert oracle"
    );
}

#[test]
fn convert_rinex_input_matches_upstream_obs_oracle() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_rinex_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/vrs/vrs2019239Q_120epoch.obs");
    std::fs::write(dir.join("input.obs"), std::fs::read(input).unwrap()).unwrap();
    let obs = dir.join("out.obs");
    let nav = dir.join("out.nav");
    let args = vec![
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input.obs".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        header_lines_without_date(&obs),
        oracle_header_lines_without_date("upstream_rinex_input_convert.obs.gz"),
        "RINEX-input obs header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&obs),
        oracle_body_bytes("upstream_rinex_input_convert.obs.gz"),
        "RINEX-input obs body differs from upstream convert oracle"
    );
    assert!(
        !nav.exists(),
        "upstream removes the empty RINEX-input nav output"
    );
}

#[test]
fn convert_rinex_multi_input_handover_matches_upstream() {
    let dir = std::env::temp_dir().join(format!(
        "mrtk_convert_rinex_handover_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/vrs/vrs2019239Q_120epoch.obs");
    let text = std::fs::read_to_string(source).unwrap();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let hend = lines
        .iter()
        .position(|l| l.contains("END OF HEADER"))
        .unwrap()
        + 1;
    let body = &lines[hend..];
    let epoch_starts: Vec<usize> = body
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with('>'))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(epoch_starts.len(), 120);
    let mid = epoch_starts[60];
    let part1: String = lines[..hend]
        .iter()
        .copied()
        .chain(body[..mid].iter().copied())
        .collect();
    let part2: String = lines[..hend]
        .iter()
        .copied()
        .chain(body[mid..].iter().copied())
        .collect();
    std::fs::write(dir.join("input1.obs"), part1).unwrap();
    std::fs::write(dir.join("input2.obs"), part2).unwrap();
    let args = vec![
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input*.obs".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let obs = dir.join("out.obs");
    assert_eq!(
        header_lines_without_date(&obs),
        oracle_header_lines_without_date("upstream_rinex_handover_convert.obs.gz"),
        "RINEX multi-input obs header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&obs),
        oracle_body_bytes("upstream_rinex_handover_convert.obs.gz"),
        "RINEX multi-input obs body differs from upstream convert oracle"
    );
    assert!(
        !dir.join("out.nav").exists(),
        "upstream removes the empty RINEX multi-input nav output"
    );
}

#[test]
fn convert_rinex_nav_multi_input_handover_matches_upstream() {
    let dir = std::env::temp_dir().join(format!(
        "mrtk_convert_rinex_nav_handover_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/vrs/sept_2019239.nav");
    let text = std::fs::read_to_string(source).unwrap();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let hend = lines
        .iter()
        .position(|l| l.contains("END OF HEADER"))
        .unwrap()
        + 1;
    let body = &lines[hend..];
    let starts: Vec<usize> = body
        .iter()
        .enumerate()
        .filter(|(_, l)| l.as_bytes().first().is_some_and(|c| b"GREJCSI".contains(c)))
        .map(|(i, _)| i)
        .collect();
    let mid = starts[starts.len() / 2];
    let part1: String = lines[..hend]
        .iter()
        .copied()
        .chain(body[..mid].iter().copied())
        .collect();
    let part2: String = lines[..hend]
        .iter()
        .copied()
        .chain(body[mid..].iter().copied())
        .collect();
    std::fs::write(dir.join("input1.nav"), part1).unwrap();
    std::fs::write(dir.join("input2.nav"), part2).unwrap();
    let args = vec![
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input*.nav".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let nav = dir.join("out.nav");
    assert_eq!(
        header_lines_without_date(&nav),
        oracle_header_lines_without_date("upstream_rinex_nav_handover_convert.nav.gz"),
        "RINEX nav multi-input header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&nav),
        oracle_body_bytes("upstream_rinex_nav_handover_convert.nav.gz"),
        "RINEX nav multi-input body differs from upstream convert oracle"
    );
}

#[test]
fn convert_rinex_mixed_nav_input_matches_upstream_order_oracle() {
    let dir = std::env::temp_dir().join(format!(
        "mrtk_convert_rinex_mixed_nav_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../mrtk-rtksvr/tests/data/rtksvr_rt/malib_post/rover.nav");
    std::fs::write(dir.join("input.nav"), std::fs::read(input).unwrap()).unwrap();
    let args = vec![
        "-r".into(),
        "rinex".into(),
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input.nav".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!dir.join("out.obs").exists());
    assert_eq!(
        header_lines_without_date(&dir.join("out.nav")),
        oracle_header_lines_without_date("upstream_rinex_mixed_nav_input_convert.nav.gz"),
        "mixed RINEX nav input header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&dir.join("out.nav")),
        oracle_body_bytes("upstream_rinex_mixed_nav_input_convert.nav.gz"),
        "mixed RINEX nav input record order/content differs from upstream convert oracle"
    );
}

#[test]
fn convert_rinex_nav_input_applies_upstream_time_window() {
    let dir = std::env::temp_dir().join(format!(
        "mrtk_convert_rinex_nav_window_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../mrtk-rtksvr/tests/data/rtksvr_rt/malib_post/rover.nav");
    std::fs::write(dir.join("input.nav"), std::fs::read(input).unwrap()).unwrap();
    let args = vec![
        "-r".into(),
        "rinex".into(),
        "-ts".into(),
        "2024/08/22".into(),
        "12:00:00".into(),
        "-te".into(),
        "2024/08/22".into(),
        "13:00:00".into(),
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input.nav".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!dir.join("out.obs").exists());
    assert!(dir.join("out.nav").exists());
    assert_eq!(
        header_lines_without_date(&dir.join("out.nav")),
        oracle_header_lines_without_date("upstream_rinex_nav_window_convert.nav.gz"),
        "time-windowed RINEX nav header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&dir.join("out.nav")),
        oracle_body_bytes("upstream_rinex_nav_window_convert.nav.gz"),
        "time-windowed RINEX nav records differ from upstream convert oracle"
    );
}

fn assert_single_file_convert_oracle(
    test_name: &str,
    input: &Path,
    input_name: &str,
    option_args: &[&str],
    output_name: &str,
    oracle_name: &str,
) {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_{test_name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(input_name), std::fs::read(input).unwrap()).unwrap();
    let mut args = vec!["-r".into(), "rinex".into()];
    args.extend(option_args.iter().map(|arg| (*arg).to_string()));
    args.extend([
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        input_name.into(),
    ]);
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let output = dir.join(output_name);
    assert!(output.exists());
    assert_eq!(
        header_lines_without_date(&output),
        oracle_header_lines_without_date(oracle_name),
        "{test_name} header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&output),
        oracle_body_bytes(oracle_name),
        "{test_name} body differs from upstream convert oracle"
    );
}

#[test]
fn convert_rinex_obs_input_applies_upstream_system_exclusion() {
    assert_single_file_convert_oracle(
        "system_exclusion",
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../mrtk-cli/tests/data/vrs/vrs2019239Q_120epoch.obs"),
        "input.obs",
        &["-y", "J"],
        "out.obs",
        "upstream_rinex_obs_excl_system_convert.obs.gz",
    );
}

#[test]
fn convert_rinex_obs_input_applies_upstream_satellite_exclusion() {
    assert_single_file_convert_oracle(
        "satellite_exclusion",
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../mrtk-cli/tests/data/vrs/vrs2019239Q_120epoch.obs"),
        "input.obs",
        &["-x", "J01", "-x", "G01"],
        "out.obs",
        "upstream_rinex_obs_excl_sat_convert.obs.gz",
    );
}

#[test]
fn convert_rinex_nav_input_applies_upstream_system_exclusion() {
    assert_single_file_convert_oracle(
        "nav_system_exclusion",
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../mrtk-rtksvr/tests/data/rtksvr_rt/malib_post/rover.nav"),
        "input.nav",
        &["-y", "R", "-y", "S"],
        "out.nav",
        "upstream_rinex_nav_excl_system_convert.nav.gz",
    );
}

#[test]
fn convert_rinex_nav_input_applies_upstream_satellite_exclusion() {
    assert_single_file_convert_oracle(
        "nav_satellite_exclusion",
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../mrtk-rtksvr/tests/data/rtksvr_rt/malib_post/rover.nav"),
        "input.nav",
        &["-x", "G01", "-x", "E18"],
        "out.nav",
        "upstream_rinex_nav_excl_sat_convert.nav.gz",
    );
}

#[test]
fn convert_rinex_obs_input_applies_upstream_time_tolerance() {
    assert_single_file_convert_oracle(
        "time_tolerance",
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../mrtk-cli/tests/data/vrs/vrs2019239Q_120epoch.obs"),
        "input.obs",
        &["-tt", "0.005", "-ts", "2019/08/27", "16:00:20.004"],
        "out.obs",
        "upstream_rinex_obs_ttol_convert.obs.gz",
    );
}

#[test]
fn convert_rinex_input_blank_slip_matches_upstream_stream_semantics() {
    let dir = std::env::temp_dir().join(format!(
        "mrtk_convert_rinex_blank_slip_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let field = |value: &str, lli: char| format!("{value:>14}{lli} ");
    let epoch1 = format!("G01{}{}", field("22345678.123", ' '), field("", '1'));
    let epoch2 = format!(
        "G01{}{}",
        field("22345778.223", ' '),
        field("123456.789", ' ')
    );
    let text = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n",
        "     3.04           OBSERVATION DATA    M                   RINEX VERSION / TYPE",
        "G    2 C1C L1C                                                SYS / # / OBS TYPES",
        "                                                            END OF HEADER       ",
        "> 2024 03 15 02 00 00.0000000  0  1                     ",
        epoch1,
        "> 2024 03 15 02 00 30.0000000  0  1                     ",
        epoch2,
    );
    std::fs::write(dir.join("input.obs"), text).unwrap();
    let args = vec![
        "-r".into(),
        "rinex".into(),
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input.obs".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        body_bytes(&dir.join("out.obs")),
        oracle_body_bytes("upstream_rinex_blank_slip_convert.obs.gz"),
        "blank-phase slip streaming behavior differs from upstream convert oracle"
    );
}

#[test]
fn convert_rinex2_input_matches_upstream_obs_oracle() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_rinex2_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-io/tests/data/30400920.05o");
    std::fs::write(dir.join("input.05o"), std::fs::read(input).unwrap()).unwrap();
    let obs = dir.join("out.obs");
    let nav = dir.join("out.nav");
    let args = vec![
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input.05o".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        header_lines_without_date(&obs),
        oracle_header_lines_without_date("upstream_rinex2_input_convert.obs.gz"),
        "RINEX2-input obs header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&obs),
        oracle_body_bytes("upstream_rinex2_input_convert.obs.gz"),
        "RINEX2-input obs body differs from upstream convert oracle"
    );
    assert!(
        !nav.exists(),
        "upstream removes the empty RINEX2-input nav output"
    );
}

// fidelity: upstream input_rnxctr passes SYS_NONE for RINEX 2 type-N input and
// readrnxnavb never backfills `sys` for prefixless GPS records, so the system
// mask rejects every record. This is an upstream empty-output quirk, not proof
// that typed RINEX 2 G/H/L/J navigation input is unsupported.
#[test]
fn convert_rinex2_nav_input_matches_upstream_empty_output() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_rinex2_nav_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-io/tests/data/30400920.05n");
    std::fs::write(dir.join("input.05n"), std::fs::read(input).unwrap()).unwrap();
    let args = vec![
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input.05n".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !dir.join("out.obs").exists() && !dir.join("out.nav").exists(),
        "upstream RINEX2 nav conversion produces no valid records and removes both empty outputs"
    );
}

#[test]
fn convert_rinex2_glonass_nav_input_matches_upstream_positive_oracle() {
    let dir = std::env::temp_dir().join(format!(
        "mrtk_convert_rinex2_glonass_nav_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-io/tests/data/brdc0910.09g");
    std::fs::write(dir.join("input.09g"), std::fs::read(input).unwrap()).unwrap();
    let args = vec![
        "-r".into(),
        "rinex".into(),
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input.09g".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!dir.join("out.obs").exists());
    assert!(dir.join("out.nav").exists());
    assert_eq!(
        header_lines_without_date(&dir.join("out.nav")),
        oracle_header_lines_without_date("upstream_rinex2_glonass_nav_input_convert.nav.gz"),
        "RINEX2 GLONASS nav input header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&dir.join("out.nav")),
        oracle_body_bytes("upstream_rinex2_glonass_nav_input_convert.nav.gz"),
        "RINEX2 GLONASS nav input record content differs from upstream convert oracle"
    );
}

#[test]
fn convert_rinex_nav_input_matches_upstream_nav_oracle() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_rinex_nav_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/vrs/sept_2019239.nav");
    std::fs::write(dir.join("input.nav"), std::fs::read(input).unwrap()).unwrap();
    let obs = dir.join("out.obs");
    let nav = dir.join("out.nav");
    let args = vec![
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input.nav".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !obs.exists(),
        "upstream removes the empty RINEX-nav-input obs output"
    );
    assert_eq!(
        header_lines_without_date(&nav),
        oracle_header_lines_without_date("upstream_rinex_nav_input_convert.nav.gz"),
        "RINEX nav-input nav header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&nav),
        oracle_body_bytes("upstream_rinex_nav_input_convert.nav.gz"),
        "RINEX nav-input nav body differs from upstream convert oracle"
    );
}

fn write_iono_nav_input(dir: &Path) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/vrs/sept_2019239.nav");
    let text = std::fs::read_to_string(source).unwrap();
    let line60 = |body: &str, label: &str| format!("{:<60}{:<20}\n", body, label);
    let gpsa = format!(
        "GPSA {}",
        [1.30385e-8f64, 2.23517e-8, -5.96046e-8, 1.19209e-7]
            .iter()
            .map(|v| format!("{:12.5E}", v).replace('E', "D"))
            .collect::<String>()
    );
    let gpsb = format!(
        "GPSB {}",
        [90112.0f64, 49152.0, -65536.0, -327680.0]
            .iter()
            .map(|v| format!("{:12.5E}", v).replace('E', "D"))
            .collect::<String>()
    );
    let gput = format!(
        "GPUT {}{}{:7}{:5}",
        format!("{:17.10E}", -9.3132257e-10f64).replace('E', "D"),
        format!("{:16.10E}", 1.7763568e-15f64).replace('E', "D"),
        393216,
        1673
    );
    let leap = format!("{:6}{:6}{:6}{:6}", 18, 18, 377, 5);
    let mut out = String::new();
    for line in text.lines() {
        if line.contains("END OF HEADER") {
            out.push_str(&line60(&gpsa, "IONOSPHERIC CORR"));
            out.push_str(&line60(&gpsb, "IONOSPHERIC CORR"));
            out.push_str(&line60(&gput, "TIME SYSTEM CORR"));
            out.push_str(&line60(&leap, "LEAP SECONDS"));
        }
        out.push_str(line);
        out.push('\n');
    }
    std::fs::write(dir.join("input.nav"), out).unwrap();
}

#[test]
fn convert_rinex_nav_input_iono_time_leap_options_match_upstream() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_nav_iono_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_iono_nav_input(&dir);
    let args = vec![
        "-oi".into(),
        "-ot".into(),
        "-ol".into(),
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input.nav".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let nav = dir.join("out.nav");
    assert_eq!(
        header_lines_without_date(&nav),
        oracle_header_lines_without_date("upstream_rinex_nav_iono_convert.nav.gz"),
        "iono/time/leap nav header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&nav),
        oracle_body_bytes("upstream_rinex_nav_iono_convert.nav.gz"),
        "iono/time/leap nav body differs from upstream convert oracle"
    );
}

#[test]
fn convert_receiver_fileinput_formats_match_upstream_oracles() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-rcv/tests/data");
    for (tag, source, input, format, has_obs, has_nav) in [
        (
            "hemis",
            "cres_head19932.bin",
            "input.bin",
            "hemis",
            true,
            true,
        ),
        ("stq", "stq_positive.bin", "input.stq", "stq", true, true),
        (
            "rt17",
            "rt17_positive.bin",
            "input.rt17",
            "rt17",
            true,
            true,
        ),
        ("nvs", "nvs_positive.bin", "input.nvs", "nvs", false, true),
        (
            "rtcm2",
            "testglo.rtcm2",
            "input.rtcm2",
            "rtcm2",
            true,
            false,
        ),
        (
            "ubx_full",
            "ubx_20080526.ubx",
            "input.ubx",
            "ubx",
            true,
            true,
        ),
        (
            "javad_full",
            "javad_20110115.jps",
            "input.jps",
            "javad",
            true,
            true,
        ),
    ] {
        let dir = std::env::temp_dir().join(format!("mrtk_convert_{}_{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(input), std::fs::read(base.join(source)).unwrap()).unwrap();
        let mut args = Vec::new();
        if tag != "hemis" && tag != "rtcm2" {
            args.extend(["-r".into(), format.into()]);
        }
        if tag == "rtcm2" {
            args.extend(["-tr".into(), "2020/01/01".into(), "00:00:00".into()]);
        }
        args.extend([
            "-o".into(),
            "out.obs".into(),
            "-n".into(),
            "out.nav".into(),
            input.into(),
        ]);
        let out = run_convert(&args, &dir);
        assert!(
            out.status.success(),
            "{tag}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let obs = dir.join("out.obs");
        let nav = dir.join("out.nav");
        assert_eq!(obs.exists(), has_obs, "{tag}: obs existence");
        if has_obs {
            assert_eq!(
                header_lines_without_date(&obs),
                oracle_header_lines_without_date(&format!("upstream_{tag}_convert.obs.gz")),
                "{tag}: obs header differs from upstream convert oracle"
            );
            assert_eq!(
                body_bytes(&obs),
                oracle_body_bytes(&format!("upstream_{tag}_convert.obs.gz")),
                "{tag}: obs body differs from upstream convert oracle"
            );
        }
        assert_eq!(nav.exists(), has_nav, "{tag}: nav existence");
        if has_nav {
            assert_eq!(
                header_lines_without_date(&nav),
                oracle_header_lines_without_date(&format!("upstream_{tag}_convert.nav.gz")),
                "{tag}: nav header differs from upstream convert oracle"
            );
            assert_eq!(
                body_bytes(&nav),
                oracle_body_bytes(&format!("upstream_{tag}_convert.nav.gz")),
                "{tag}: nav body differs from upstream convert oracle"
            );
        }
    }
}

#[test]
fn convert_rtcm3_input_applies_upstream_event_time_window() {
    let dir =
        std::env::temp_dir().join(format!("mrtk_convert_rtcm3_window_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-rcv/tests/data/GMSD7_20121014.rtcm3");
    std::fs::write(dir.join("input.rtcm3"), std::fs::read(input).unwrap()).unwrap();
    let args = vec![
        "-r".into(),
        "rtcm3".into(),
        "-tr".into(),
        "2012/10/14".into(),
        "00:00:00".into(),
        "-ts".into(),
        "2012/10/14".into(),
        "00:00:00".into(),
        "-te".into(),
        "2012/10/14".into(),
        "00:03:00".into(),
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input.rtcm3".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for (output, oracle) in [
        ("out.obs", "upstream_rtcm3_window_convert.obs.gz"),
        ("out.nav", "upstream_rtcm3_window_convert.nav.gz"),
    ] {
        let output = dir.join(output);
        assert!(output.exists());
        assert_eq!(
            header_lines_without_date(&output),
            oracle_header_lines_without_date(oracle),
            "{oracle} header differs from upstream convert oracle"
        );
        assert_eq!(
            body_bytes(&output),
            oracle_body_bytes(oracle),
            "{oracle} body differs from upstream convert oracle"
        );
    }
}

#[test]
fn convert_ubx_input_applies_upstream_event_time_window() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_ubx_window_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-rcv/tests/data/ubx_20080526.ubx");
    std::fs::write(dir.join("input.ubx"), std::fs::read(input).unwrap()).unwrap();
    let args = vec![
        "-r".into(),
        "ubx".into(),
        "-ts".into(),
        "2008/05/26".into(),
        "06:00:00".into(),
        "-te".into(),
        "2008/05/26".into(),
        "06:02:00".into(),
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input.ubx".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for (output, oracle) in [
        ("out.obs", "upstream_ubx_window_convert.obs.gz"),
        ("out.nav", "upstream_ubx_window_convert.nav.gz"),
    ] {
        let output = dir.join(output);
        assert!(output.exists());
        assert_eq!(
            header_lines_without_date(&output),
            oracle_header_lines_without_date(oracle),
            "{oracle} header differs from upstream convert oracle"
        );
        assert_eq!(
            body_bytes(&output),
            oracle_body_bytes(oracle),
            "{oracle} body differs from upstream convert oracle"
        );
    }
}

#[test]
fn convert_rtcm3_multi_input_handover_matches_upstream() {
    let dir = std::env::temp_dir().join(format!(
        "mrtk_convert_rtcm3_handover_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-rcv/tests/data/GMSD7_20121014.rtcm3");
    let data = std::fs::read(input).unwrap();
    let offsets = rtcm3_frame_offsets(&data);
    let split = offsets[572].1;
    let overlap_start = offsets[560].0;
    std::fs::write(dir.join("input1.rtcm3"), &data[..split]).unwrap();
    std::fs::write(dir.join("input2.rtcm3"), &data[overlap_start..]).unwrap();
    let args = vec![
        "-r".into(),
        "rtcm3".into(),
        "-tr".into(),
        "2012/10/14".into(),
        "00:00:00".into(),
        "-tt".into(),
        "0.5".into(),
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "input*.rtcm3".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for (output, oracle) in [
        ("out.obs", "upstream_rtcm3_handover_convert.obs.gz"),
        ("out.nav", "upstream_rtcm3_handover_convert.nav.gz"),
    ] {
        let output = dir.join(output);
        assert!(output.exists());
        assert_eq!(
            header_lines_without_date(&output),
            oracle_header_lines_without_date(oracle),
            "{oracle} header differs from upstream convert oracle"
        );
        assert_eq!(
            body_bytes(&output),
            oracle_body_bytes(oracle),
            "{oracle} body differs from upstream convert oracle"
        );
    }
}

#[test]
fn convert_positional_input_replacement_matches_upstream() {
    let dir = std::env::temp_dir().join(format!(
        "mrtk_convert_positional_replacement_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-rcv/tests/data/GMSD7_20121014.rtcm3");
    std::fs::write(dir.join("in.rtcm3"), std::fs::read(input).unwrap()).unwrap();
    let args = vec![
        "-r".into(),
        "rtcm3".into(),
        "-tr".into(),
        "2012/10/14".into(),
        "00:00:00".into(),
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "missing-first.rtcm3".into(),
        "in.rtcm3".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        body_bytes(&dir.join("out.obs")),
        oracle_body_bytes("upstream_qgc_rtcm3.obs.gz")
    );
    assert!(header_lines_without_date(&dir.join("out.obs"))
        .iter()
        .any(|line| line.starts_with("log: in.rtcm3")));
}

#[test]
fn convert_rtcm3_signal_masks_match_upstream() {
    for (case, option, value, obs_oracle, nav_oracle) in [
        (
            "nomask",
            "-nomask",
            "CL2I",
            "upstream_rtcm3_nomask_convert.obs.gz",
            "upstream_rtcm3_nomask_convert.nav.gz",
        ),
        (
            "mask",
            "-mask",
            "CL6I",
            "upstream_rtcm3_mask_convert.obs.gz",
            "upstream_rtcm3_mask_convert.nav.gz",
        ),
    ] {
        let dir =
            std::env::temp_dir().join(format!("mrtk_convert_rtcm3_{case}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let input = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../mrtk-rcv/tests/data/GMSD7_20121014.rtcm3");
        std::fs::write(dir.join("in.rtcm3"), std::fs::read(input).unwrap()).unwrap();
        let args = vec![
            "-r".into(),
            "rtcm3".into(),
            "-tr".into(),
            "2012/10/14".into(),
            "00:00:00".into(),
            option.into(),
            value.into(),
            "-o".into(),
            "out.obs".into(),
            "-n".into(),
            "out.nav".into(),
            "in.rtcm3".into(),
        ];
        let out = run_convert(&args, &dir);
        assert!(
            out.status.success(),
            "{case}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        for (output, oracle) in [("out.obs", obs_oracle), ("out.nav", nav_oracle)] {
            let output = dir.join(output);
            assert!(output.exists());
            assert_eq!(
                header_lines_without_date(&output),
                oracle_header_lines_without_date(oracle),
                "{case} {oracle} header differs from upstream convert oracle"
            );
            assert_eq!(
                body_bytes(&output),
                oracle_body_bytes(oracle),
                "{case} {oracle} body differs from upstream convert oracle"
            );
        }
    }
}

#[test]
fn convert_rtcm3_frequency_count_matches_upstream() {
    for (nf, obs_oracle, nav_oracle) in [
        (
            "1",
            "upstream_rtcm3_f1_convert.obs.gz",
            "upstream_rtcm3_f1_convert.nav.gz",
        ),
        (
            "2",
            "upstream_rtcm3_f2_convert.obs.gz",
            "upstream_rtcm3_f2_convert.nav.gz",
        ),
    ] {
        let dir =
            std::env::temp_dir().join(format!("mrtk_convert_rtcm3_f{nf}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let input = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../mrtk-rcv/tests/data/GMSD7_20121014.rtcm3");
        std::fs::write(dir.join("in.rtcm3"), std::fs::read(input).unwrap()).unwrap();
        let args = vec![
            "-r".into(),
            "rtcm3".into(),
            "-tr".into(),
            "2012/10/14".into(),
            "00:00:00".into(),
            "-f".into(),
            nf.into(),
            "-o".into(),
            "out.obs".into(),
            "-n".into(),
            "out.nav".into(),
            "in.rtcm3".into(),
        ];
        let out = run_convert(&args, &dir);
        assert!(
            out.status.success(),
            "-f {nf}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        for (output, oracle) in [("out.obs", obs_oracle), ("out.nav", nav_oracle)] {
            let output = dir.join(output);
            assert!(output.exists());
            assert_eq!(
                header_lines_without_date(&output),
                oracle_header_lines_without_date(oracle),
                "-f {nf} {oracle} header differs from upstream convert oracle"
            );
            assert_eq!(
                body_bytes(&output),
                oracle_body_bytes(oracle),
                "-f {nf} {oracle} body differs from upstream convert oracle"
            );
        }
    }
}

#[test]
fn convert_rtcm3_default_output_naming_matches_upstream() {
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-rcv/tests/data/GMSD7_20121014.rtcm3");
    for (tag, extra, obs_name, nav_name) in [
        (
            "default",
            vec![],
            "GMSD7_20121014.obs",
            "GMSD7_20121014.nav",
        ),
        ("staid", vec!["-c", "0627"], "06272870.12O", "06272870.12P"),
    ] {
        let dir = std::env::temp_dir().join(format!(
            "mrtk_convert_autoname_{}_{}",
            tag,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("GMSD7_20121014.rtcm3"),
            std::fs::read(&input).unwrap(),
        )
        .unwrap();
        let mut args: Vec<String> = vec![
            "-r".into(),
            "rtcm3".into(),
            "-tr".into(),
            "2012/10/14".into(),
            "00:00:00".into(),
        ];
        args.extend(extra.iter().map(|v| v.to_string()));
        args.push("GMSD7_20121014.rtcm3".into());
        let out = run_convert(&args, &dir);
        assert!(
            out.status.success(),
            "{tag}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        for (output, oracle) in [
            (obs_name, "upstream_rtcm3_autoname_convert.obs.gz"),
            (nav_name, "upstream_rtcm3_autoname_convert.nav.gz"),
        ] {
            let output = dir.join(output);
            assert!(
                output.exists(),
                "{tag}: missing output {}",
                output.display()
            );
            assert_eq!(
                header_lines_without_date(&output),
                oracle_header_lines_without_date(oracle),
                "{tag} {oracle} header differs from upstream convert oracle"
            );
            assert_eq!(
                body_bytes(&output),
                oracle_body_bytes(oracle),
                "{tag} {oracle} body differs from upstream convert oracle"
            );
        }
    }
}

#[test]
fn convert_rtcm3_output_directory_matches_upstream() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_outdir_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-rcv/tests/data/GMSD7_20121014.rtcm3");
    std::fs::write(
        dir.join("GMSD7_20121014.rtcm3"),
        std::fs::read(input).unwrap(),
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("out")).unwrap();
    let args = vec![
        "-r".into(),
        "rtcm3".into(),
        "-tr".into(),
        "2012/10/14".into(),
        "00:00:00".into(),
        "-d".into(),
        "out".into(),
        "GMSD7_20121014.rtcm3".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for (output, oracle) in [
        (
            "out/GMSD7_20121014.obs",
            "upstream_rtcm3_autoname_convert.obs.gz",
        ),
        (
            "out/GMSD7_20121014.nav",
            "upstream_rtcm3_autoname_convert.nav.gz",
        ),
    ] {
        let output = dir.join(output);
        assert!(output.exists(), "missing output {}", output.display());
        assert_eq!(
            body_bytes(&output),
            oracle_body_bytes(oracle),
            "{oracle} body differs from upstream convert oracle"
        );
    }
}

#[test]
fn convert_ubx_default_outputs_include_sbas_log_matching_upstream() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_ubx_sbs_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-rcv/tests/data/ubx_20080526.ubx");
    std::fs::write(dir.join("in.ubx"), std::fs::read(input).unwrap()).unwrap();
    let args = vec!["-r".into(), "ubx".into(), "in.ubx".into()];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for (output, oracle) in [
        ("in.obs", "upstream_ubx_default_convert.obs.gz"),
        ("in.nav", "upstream_ubx_default_convert.nav.gz"),
    ] {
        let output = dir.join(output);
        assert!(output.exists(), "missing output {}", output.display());
        assert_eq!(
            header_lines_without_date(&output),
            oracle_header_lines_without_date(oracle),
            "{oracle} header differs from upstream convert oracle"
        );
        assert_eq!(
            body_bytes(&output),
            oracle_body_bytes(oracle),
            "{oracle} body differs from upstream convert oracle"
        );
    }
    let sbs = dir.join("in.sbs");
    assert!(
        sbs.exists(),
        "upstream writes the default .sbs SBAS message log"
    );
    let oracle = gz_bytes("upstream_ubx_default_convert.sbs.gz");
    assert_eq!(
        std::fs::read(&sbs).unwrap(),
        oracle,
        ".sbs SBAS message log differs from upstream convert oracle"
    );
}

// PGM / RUN BY / DATE records embed the runtime clock; normalize the
// `YYYYMMDD HHMMSS` digits so outputs compare across runs.
fn normalize_convert_date(bytes: &[u8]) -> Vec<u8> {
    let digit = |b: u8| b.is_ascii_digit();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if i + 15 <= bytes.len()
            && bytes[i..i + 8].iter().all(|&b| digit(b))
            && bytes[i + 8] == b' '
            && bytes[i + 9..i + 15].iter().all(|&b| digit(b))
        {
            out.extend_from_slice(b"00000000 000000");
            i += 15;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

fn inject_ver2_iono_lines(text: &str) -> String {
    // ver2 ION ALPHA/BETA/DELTA-UTC header lines, fixed-width per upstream
    // decode_navh str2num columns.
    let fld = |v: f64| format!("{:>12}", format!("{:.4E}", v).replace('E', "D"));
    let alpha = format!(
        "  {}{}{}{}",
        fld(1.0e-8),
        fld(2.0e-8),
        fld(-3.0e-8),
        fld(-4.0e-8)
    );
    let beta = format!(
        "  {}{}{}{}",
        fld(1.0e5),
        fld(2.0e5),
        fld(-3.0e5),
        fld(-4.0e5)
    );
    let delta = format!(
        "   {:>19}{:>19}{:>9}{:>9}",
        format!("{:.12E}", 1.5e-9).replace('E', "D"),
        format!("{:.12E}", 2.5e-12).replace('E', "D"),
        1024,
        15
    );
    let mkline = |content: &str, label: &str| {
        format!(
            "{:<60}{}
",
            content, label
        )
    };
    let mut out = String::new();
    for line in text.lines() {
        if line.contains("END OF HEADER") {
            out.push_str(&mkline(&alpha, "ION ALPHA"));
            out.push_str(&mkline(&beta, "ION BETA"));
            out.push_str(&mkline(&delta, "DELTA-UTC: A0,A1,T,W"));
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[test]
fn convert_rinex_ver2_iono_input_matches_upstream() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_ver2iono_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/vrs/sept_2019239.nav");
    let injected = inject_ver2_iono_lines(&std::fs::read_to_string(input).unwrap());
    std::fs::write(dir.join("input.nav"), injected).unwrap();
    let args = vec![
        "input.nav".into(),
        "-n".into(),
        "out.nav".into(),
        "-oi".into(),
        "-ot".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let nav = dir.join("out.nav");
    assert!(nav.exists(), "missing output {}", nav.display());
    assert_eq!(
        normalize_convert_date(&std::fs::read(&nav).unwrap()),
        normalize_convert_date(&gz_bytes("upstream_ver2iono_rinex_nav.gz")),
        "ver2 ION ALPHA/BETA/DELTA-UTC input conversion differs from upstream oracle"
    );
}

#[test]
fn convert_rtcm3_timetag_inference_matches_upstream() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_timetag_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-rcv/tests/data/GMSD7_20121014.rtcm3");
    std::fs::write(dir.join("in.rtcm3"), std::fs::read(&input).unwrap()).unwrap();
    let tag = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/convert/timetag_20121014.tag");
    std::fs::write(dir.join("in.rtcm3.tag"), std::fs::read(&tag).unwrap()).unwrap();
    // no -tr: the reference time must come from the .tag sidecar upstream.
    let args = vec!["-r".into(), "rtcm3".into(), "in.rtcm3".into()];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for (output, oracle) in [
        ("in.obs", "upstream_timetag_rtcm3_obs.gz"),
        ("in.nav", "upstream_timetag_rtcm3_nav.gz"),
    ] {
        let output = dir.join(output);
        assert!(output.exists(), "missing output {}", output.display());
        assert_eq!(
            normalize_convert_date(&std::fs::read(&output).unwrap()),
            normalize_convert_date(&gz_bytes(oracle)),
            "{oracle} differs from upstream time-tag convert oracle"
        );
    }
}

#[test]
fn convert_rtcm3_span_window_matches_upstream() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_span_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-rcv/tests/data/GMSD7_20121014.rtcm3");
    std::fs::write(dir.join("in.rtcm3"), std::fs::read(&input).unwrap()).unwrap();
    let args = vec![
        "-r".into(),
        "rtcm3".into(),
        "-tr".into(),
        "2012/10/14".into(),
        "00:00:00".into(),
        "-ts".into(),
        "2012/10/14".into(),
        "00:00:00".into(),
        "-span".into(),
        "1".into(),
        "in.rtcm3".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for (output, oracle) in [
        ("in.obs", "upstream_span_rtcm3_obs.gz"),
        ("in.nav", "upstream_span_rtcm3_nav.gz"),
    ] {
        let output = dir.join(output);
        assert!(output.exists(), "missing output {}", output.display());
        assert_eq!(
            normalize_convert_date(&std::fs::read(&output).unwrap()),
            normalize_convert_date(&gz_bytes(oracle)),
            "{oracle} differs from upstream -span convert oracle"
        );
    }
}

#[test]
fn convert_ubx_ephall_receiver_option_matches_upstream() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_ubx_ephall_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-rcv/tests/data/ubx_20080526.ubx");
    std::fs::write(dir.join("in.ubx"), std::fs::read(input).unwrap()).unwrap();
    let args = vec![
        "-r".into(),
        "ubx".into(),
        "-ro".into(),
        "-EPHALL".into(),
        "in.ubx".into(),
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let nav = dir.join("out.nav");
    assert!(nav.exists(), "missing output {}", nav.display());
    assert_eq!(
        normalize_convert_date(&std::fs::read(&nav).unwrap()),
        normalize_convert_date(&gz_bytes("upstream_ephall_ubx_nav.gz")),
        "-ro -EPHALL nav output differs from upstream convert oracle"
    );
}

#[test]
fn convert_ubx_rinex2_writer_matches_upstream() {
    for (ver, prefix) in [
        ("2.11", "upstream_rnx2_ubx"),
        ("2.12", "upstream_rnx212_ubx"),
    ] {
        let dir = std::env::temp_dir().join(format!(
            "mrtk_convert_ubx_rnx2_{ver}_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let input =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-rcv/tests/data/ubx_20080526.ubx");
        std::fs::write(dir.join("in.ubx"), std::fs::read(input).unwrap()).unwrap();
        let args = vec![
            "-r".into(),
            "ubx".into(),
            "-v".into(),
            ver.into(),
            "in.ubx".into(),
        ];
        let out = run_convert(&args, &dir);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        for (output, suffix) in [
            ("in.obs", "obs.gz"),
            ("in.nav", "nav.gz"),
            ("in.hnav", "hnav.gz"),
            ("in.sbs", "sbs.gz"),
        ] {
            let oracle = format!("{prefix}_{suffix}");
            let output = dir.join(output);
            assert!(output.exists(), "missing output {}", output.display());
            assert_eq!(
                normalize_convert_date(&std::fs::read(&output).unwrap()),
                normalize_convert_date(&gz_bytes(&oracle)),
                "{oracle} differs from upstream RINEX2 convert oracle"
            );
        }
    }
}

#[test]
fn convert_rtcm3_rinex2_writer_matches_upstream() {
    for (ver, prefix) in [
        ("2.11", "upstream_rnx2_rtcm3"),
        ("2.12", "upstream_rnx212_rtcm3"),
    ] {
        let dir = std::env::temp_dir().join(format!(
            "mrtk_convert_rtcm3_rnx2_{ver}_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let input = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../mrtk-rcv/tests/data/GMSD7_20121014.rtcm3");
        std::fs::write(dir.join("in.rtcm3"), std::fs::read(&input).unwrap()).unwrap();
        let args = vec![
            "-v".into(),
            ver.into(),
            "-r".into(),
            "rtcm3".into(),
            "-tr".into(),
            "2012/10/14".into(),
            "00:00:00".into(),
            "in.rtcm3".into(),
        ];
        let out = run_convert(&args, &dir);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        for (output, suffix) in [
            ("in.obs", "obs.gz"),
            ("in.nav", "nav.gz"),
            ("in.gnav", "gnav.gz"),
        ] {
            let oracle = format!("{prefix}_{suffix}");
            let output = dir.join(output);
            assert!(output.exists(), "missing output {}", output.display());
            assert_eq!(
                normalize_convert_date(&std::fs::read(&output).unwrap()),
                normalize_convert_date(&gz_bytes(&oracle)),
                "{oracle} differs from upstream RINEX2 convert oracle"
            );
        }
    }
}

#[test]
fn convert_ubx_half_cycle_resolution_matches_upstream() {
    let dir = std::env::temp_dir().join(format!("mrtk_convert_ubx_halfc_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-rcv/tests/data/ubx_20080526.ubx");
    std::fs::write(dir.join("in.ubx"), std::fs::read(input).unwrap()).unwrap();
    let args = vec![
        "-r".into(),
        "ubx".into(),
        "-halfc".into(),
        "-o".into(),
        "out.obs".into(),
        "-n".into(),
        "out.nav".into(),
        "in.ubx".into(),
    ];
    let out = run_convert(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for (output, oracle) in [
        ("out.obs", "upstream_ubx_halfc_convert.obs.gz"),
        ("out.nav", "upstream_ubx_halfc_convert.nav.gz"),
    ] {
        let output = dir.join(output);
        assert!(output.exists());
        assert_eq!(
            header_lines_without_date(&output),
            oracle_header_lines_without_date(oracle),
            "{oracle} header differs from upstream convert oracle"
        );
        assert_eq!(
            body_bytes(&output),
            oracle_body_bytes(oracle),
            "{oracle} body differs from upstream convert oracle"
        );
    }
}

#[test]
fn convert_qgc_mixed_stream_matches_direct_rtcm3_bodies() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-rcv/tests/data");
    let rtcm = std::fs::read(base.join("GMSD7_20121014.rtcm3")).unwrap();
    let qgc = std::fs::read(base.join("qgc_lg290p.bin")).unwrap();
    let mixed = build_mixed_qgc_stream(&rtcm, &qgc);
    let dir = std::env::temp_dir().join(format!("mrtk_convert_qgc_{}", std::process::id()));
    let reference = dir.join("ref");
    let embedded = dir.join("qgc");
    std::fs::create_dir_all(&reference).unwrap();
    std::fs::create_dir_all(&embedded).unwrap();
    std::fs::write(reference.join("in.rtcm3"), &rtcm).unwrap();
    std::fs::write(embedded.join("mixed.qgc"), &mixed).unwrap();
    for (sub, format, input, extra) in [
        (
            &reference,
            "rtcm3",
            "in.rtcm3",
            vec![
                "-tr".to_string(),
                "2012/10/14".to_string(),
                "00:00:00".to_string(),
            ],
        ),
        (&embedded, "qgc", "mixed.qgc", Vec::new()),
    ] {
        let mut args = vec!["-r".to_string(), format.to_string()];
        args.extend(extra);
        args.extend([
            "-o".to_string(),
            "x.obs".to_string(),
            "-n".to_string(),
            "x.nav".to_string(),
            input.to_string(),
        ]);
        let out = run_convert(&args, sub);
        assert!(
            out.status.success(),
            "{}: {}",
            sub.display(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    for name in ["x.obs", "x.nav"] {
        let a = body_lines(&reference.join(name));
        let b = body_lines(&embedded.join(name));
        assert!(!a.is_empty(), "reference {name} has no records");
        assert_eq!(a, b, "{name} body differs");
    }
    assert_eq!(
        header_lines_without_date(&reference.join("x.obs")),
        oracle_header_lines_without_date("upstream_qgc_rtcm3.obs.gz"),
        "QGC/RTCM3 observation header differs from upstream convert oracle"
    );
    assert_eq!(
        header_lines_without_date(&reference.join("x.nav")),
        oracle_header_lines_without_date("upstream_qgc_rtcm3.nav.gz"),
        "QGC/RTCM3 navigation header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&reference.join("x.obs")),
        oracle_body_bytes("upstream_qgc_rtcm3.obs.gz"),
        "QGC/RTCM3 observation body differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&reference.join("x.nav")),
        oracle_body_bytes("upstream_qgc_rtcm3.nav.gz"),
        "QGC/RTCM3 navigation body differs from upstream convert oracle"
    );
    assert_eq!(
        header_lines_without_date(&embedded.join("x.obs")),
        oracle_header_lines_without_date("upstream_qgc_mixed.obs.gz"),
        "embedded QGC observation header differs from upstream convert oracle"
    );
    assert_eq!(
        header_lines_without_date(&embedded.join("x.nav")),
        oracle_header_lines_without_date("upstream_qgc_mixed.nav.gz"),
        "embedded QGC navigation header differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&embedded.join("x.obs")),
        oracle_body_bytes("upstream_qgc_mixed.obs.gz"),
        "embedded QGC observation body differs from upstream convert oracle"
    );
    assert_eq!(
        body_bytes(&embedded.join("x.nav")),
        oracle_body_bytes("upstream_qgc_mixed.nav.gz"),
        "embedded QGC navigation body differs from upstream convert oracle"
    );
    let late_args = vec![
        "-r".into(),
        "qgc".into(),
        "-te".into(),
        "2012/10/15".into(),
        "00:00:00".into(),
        "-o".into(),
        "late.obs".into(),
        "-n".into(),
        "late.nav".into(),
        "mixed.qgc".into(),
    ];
    let late = run_convert(&late_args, &embedded);
    assert!(
        late.status.success(),
        "{}",
        String::from_utf8_lossy(&late.stderr)
    );
    assert_eq!(
        body_lines(&embedded.join("late.obs")),
        body_lines(&embedded.join("x.obs"))
    );
}
