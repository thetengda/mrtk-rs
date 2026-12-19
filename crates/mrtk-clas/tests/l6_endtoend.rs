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
