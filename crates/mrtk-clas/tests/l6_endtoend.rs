//! end-to-end decode verification against real CLAS L6 data (2019239Q.l6 —
//! 3600 raw frames with RS parity). the sync hunt absorbs parity bytes naturally.

use mrtk_clas::dispatch::{decode_available, ChannelState};

#[test]
fn real_l6_decodes_messages() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/2019239Q.l6");
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(_) => {
            eprintln!("test data not present — skipping");
            return;
        }
    };
    let mut ch = ChannelState::default();
    // load the real grid definition for trop/stec network decodes
    let gdef_path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/clas_grid.def");
    if let Ok(text) = std::fs::read_to_string(gdef_path) {
        if let Some(gp) = mrtk_clas::griddef::read_grid_def(&text) {
            ch.grid_pos = gp;
        }
    }
    let week = 2068i32;
    for &b in data.iter().take(250 * 200) {
        // first 200 frames — enough for several message sets
        mrtk_clas::dispatch::feed_byte(&mut ch, b, week);
    }
    // drain remaining decode state
    decode_available(&mut ch, week);
    let decoded: usize = ch.nmsg.iter().sum();
    eprintln!(
        "decoded per subtype: mask={} oc={} cc={} (total {})",
        ch.nmsg[1], ch.nmsg[2], ch.nmsg[3], decoded
    );
    assert!(
        ch.nmsg[1] > 0,
        "ST1 mask messages must decode from real data"
    );
    assert!(
        decoded >= 3,
        "expect multiple messages from 200 frames, got {decoded}"
    );
    // mask must carry GPS satellites
    assert!(ch.mask.svmask[0] != 0, "GPS svmask populated");
}

/* upstream oracle: mrtk_clas.c byte-by-byte decode of the first 29 raw
250-byte frames of this file. The exact tuples are
(l6.time, used orbit slots, used clock slots, used trop slots, used bias slots).
This catches the realtime boundary cases together: per-subtype bit-width
pre-checks, per-subtype l6.time references, and ST11 network bank writes. */
#[test]
fn real_l6_frame_boundary_bank_schedule_matches_upstream() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/2019239Q.l6");
    let data = std::fs::read(path).unwrap();
    let gdef_path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/clas_grid.def");
    let mut ch = ChannelState::default();
    if let Ok(text) = std::fs::read_to_string(gdef_path) {
        if let Some(gp) = mrtk_clas::griddef::read_grid_def(&text) {
            ch.grid_pos = gp;
        }
    }
    let expected = [
        (1566921600, 1, 1, 0, 1),
        (1566921600, 1, 2, 0, 2),
        (1566921600, 1, 2, 1, 3),
        (1566921600, 1, 2, 1, 3),
        (1566921600, 1, 2, 1, 3),
        (1566921600, 1, 4, 1, 4),
        (1566921605, 1, 4, 1, 4),
        (1566921605, 1, 4, 2, 4),
        (1566921605, 1, 4, 2, 5),
        (1566921605, 1, 4, 2, 5),
        (1566921600, 1, 6, 2, 6),
        (1566921610, 1, 6, 3, 6),
        (1566921610, 1, 6, 3, 7),
        (1566921610, 1, 6, 3, 7),
        (1566921610, 1, 6, 3, 7),
        (1566921600, 1, 8, 3, 8),
        (1566921615, 1, 8, 3, 8),
        (1566921615, 1, 8, 4, 9),
        (1566921615, 1, 8, 4, 9),
        (1566921615, 1, 8, 4, 9),
        (1566921600, 1, 10, 4, 10),
        (1566921620, 1, 10, 4, 10),
        (1566921620, 1, 10, 5, 11),
        (1566921620, 1, 10, 5, 11),
        (1566921620, 1, 10, 5, 11),
        (1566921600, 2, 12, 5, 12),
        (1566921625, 2, 12, 5, 12),
        (1566921625, 2, 12, 6, 13),
        (1566921625, 2, 12, 6, 13),
    ];
    let week = 2068i32;
    for frame in 0..expected.len() {
        for &b in &data[frame * 250..(frame + 1) * 250] {
            mrtk_clas::dispatch::feed_byte(&mut ch, b, week);
        }
        let got = (
            ch.l6.time as i64,
            ch.bank.orbits.iter().filter(|e| e.in_use).count(),
            ch.bank.clocks.iter().filter(|e| e.in_use).count(),
            ch.bank.trop.iter().filter(|e| e.in_use).count(),
            ch.bank.bias.iter().filter(|e| e.in_use).count(),
        );
        assert_eq!(got, expected[frame], "frame {}", frame + 1);
    }
}
