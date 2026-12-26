//! fidelity: osb_sel_code valid-value semantics — upstream keeps only the
//! latest record per code in its copied valid arrays. A later zero-valued
//! record overwrites an earlier nonzero one and is itself invalid.

use mrtk_core::time::{epoch2time, Gtime};
use mrtk_io::bias_sinex::{Bia, Biass};
use mrtk_io::sigplan::obs2code;
use mrtk_ppp::ppp::{Ppp, PppOptions};

fn time() -> Gtime {
    epoch2time(&[2026.0, 1.0, 21.0, 1.0, 0.0, 0.0])
}

fn bia(code: &str, val: f64) -> Bia {
    Bia {
        type_: 2,
        code: [obs2code(code), 0],
        t0: epoch2time(&[2026.0, 1.0, 21.0, 0.0, 0.0, 0.0]),
        t1: epoch2time(&[2026.0, 1.0, 22.0, 0.0, 0.0, 0.0]),
        val,
        valstd: 0.0,
        slp: 0.0,
        slpstd: 0.0,
    }
}

fn packed(label: &str) -> u16 {
    let b = label.as_bytes();
    (u16::from(b[0]) << 8) | u16::from(b[1])
}

#[test]
fn latest_zero_record_overwrites_earlier_same_code_bias() {
    let sat = 63; // E04 in the canonical satellite numbering
    let mut store = Biass::new();
    store.cb[sat as usize - 1].push(bia("1C", 2.0));
    store.cb[sat as usize - 1].push(bia("1C", 0.0));
    let mut ppp = Ppp::new(PppOptions::default());
    ppp.bias_store = Some(store);

    assert_eq!(
        ppp.osb_corr_strict(sat, packed("1X"), false, time()),
        None,
        "latest zero-valued C1C must invalidate the fallback instead of exposing the older nonzero record"
    );
}

#[test]
fn latest_nonzero_same_signal_record_is_selected() {
    let sat = 63;
    let mut store = Biass::new();
    store.cb[sat as usize - 1].push(bia("1C", 0.0));
    store.cb[sat as usize - 1].push(bia("1C", 2.0));
    let mut ppp = Ppp::new(PppOptions::default());
    ppp.bias_store = Some(store);

    assert_eq!(
        ppp.osb_corr_strict(sat, packed("1X"), false, time()),
        Some(-2.0),
        "latest nonzero C1C is the same-signal fallback for missing C1X"
    );
}
