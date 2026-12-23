//! fidelity: rtksvr QGC embedded-RTCM3 mirror. A QGC byte stream interleaves
//! proprietary QGC frames with a raw RTCM3 stream; upstream input_qgc copies
//! decoded RTCM observations/time and ephemerides back into the receiver-raw
//! state consumed by decoderaw/update_svr.

use mrtk_rcv::STRFMT_QGC;
use mrtk_rtksvr::svr::RtkSvr;

fn qgc_frame(group: u8, number: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 8);
    out.extend_from_slice(&[0x51, 0x47, group, number]);
    out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    out.extend_from_slice(payload);
    let mut c1 = 0u8;
    let mut c2 = 0u8;
    for &b in &out[2..] {
        c1 = c1.wrapping_add(b);
        c2 = c2.wrapping_add(c1);
    }
    out.push(c1);
    out.push(c2);
    out
}

fn navtime_frame(week: i32, tow_ms: u32) -> Vec<u8> {
    let mut payload = vec![0u8; 48];
    payload[0] = 1;
    payload[1] = 2; // synchronized
    payload[10..12].copy_from_slice(&(week as u16).to_le_bytes());
    payload[12..16].copy_from_slice(&tow_ms.to_le_bytes());
    qgc_frame(0x08, 0x21, &payload)
}

fn fixture() -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/qgc_rtcm3_prefix.rtcm3"),
    )
    .unwrap()
}

#[test]
fn golden_rtksvr_qgc_embedded_rtcm_obs_eph_mirror() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let mut bytes = navtime_frame(1710, 3_600_000);
            bytes.extend_from_slice(&fixture());

            let mut svr = RtkSvr::new();
            svr.format = [STRFMT_QGC, 0, 0];
            // the RTCM prefix's first completed epoch is GLONASS; include all
            // systems so update_obs does not filter the mirrored epoch away
            svr.prcopt.navsys = 0x7f;
            svr.buff[0] = vec![0u8; bytes.len().max(8192)];
            svr.buff[0][..bytes.len()].copy_from_slice(&bytes);
            svr.nb[0] = bytes.len() as i32;

            let fobs = svr.decoderaw(0);
            assert!(
                fobs >= 1,
                "embedded RTCM observation epoch decoded, got {fobs}"
            );
            let total_obs: usize = svr.obs.iter().take(8).map(|o| o.n).sum();
            assert!(
                total_obs > 0,
                "embedded RTCM observations must reach the rtksvr rover buffers"
            );
            assert_eq!(
                svr.raw[0].time, svr.qgc[0].rtcm.time,
                "receiver-raw rover clock mirrors the embedded RTCM observation time"
            );
            assert!(
                svr.nav_eph.iter().any(|e| e.sat != 0),
                "embedded RTCM ephemeris must reach the rtksvr navigation table"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}
