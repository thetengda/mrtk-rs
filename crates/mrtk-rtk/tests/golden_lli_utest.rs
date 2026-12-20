//! fidelity: mrtklib tests/utest/utest_rtk_lli.c — RTK cycle-slip state under
//! LLI bits above LLI_HALFC (#160, upstream RTKLIB #673). the packed slip byte
//! layout: 0x03 epoch slip/half-cycle flags, 0xC0 rover previous LLI, 0x30
//! base previous LLI. each case checks the whole byte after both receivers.

use mrtk_rtk::detslp_ll::detslp_ll;

const FWD: f64 = 1.0;
const BWD: f64 = -1.0;

struct Ep {
    rover: u8,
    base: u8,
    tt: f64,
    expected: u8,
}

fn run(name: &str, eps: &[Ep]) {
    let mut slip: u8 = 0;
    let mut half = false;
    let mut pt = [0.0f64; 2];
    let mut t = 50000.0f64;
    for (i, ep) in eps.iter().enumerate() {
        t += ep.tt;
        // as udbias() does: clear the epoch flags, rover pass, base pass,
        // then save the phase time
        slip &= 0xFC;
        let (b1, h1) = detslp_ll(slip, half, pt[0], ep.rover, t, ep.tt, 1);
        slip = b1;
        half = h1;
        let (b2, h2) = detslp_ll(slip, half, pt[1], ep.base, t, ep.tt, 2);
        slip = b2;
        half = h2;
        pt[0] = t;
        pt[1] = t;
        assert_eq!(
            slip,
            ep.expected,
            "{name}: epoch {i} rover={:02x} base={:02x} {} slip={:02x} expected={:02x}",
            ep.rover,
            ep.base,
            if ep.tt > 0.0 { "fwd" } else { "bwd" },
            slip,
            ep.expected
        );
    }
}

#[test]
fn golden_lli_utest() {
    run(
        "rover LLI_HALFS constant",
        &[
            Ep {
                rover: 0x80,
                base: 0x00,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x80,
                base: 0x00,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x80,
                base: 0x00,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x80,
                base: 0x00,
                tt: FWD,
                expected: 0x00,
            },
        ],
    );
    run(
        "base LLI_HALFS constant",
        &[
            Ep {
                rover: 0x00,
                base: 0x80,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x00,
                base: 0x80,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x00,
                base: 0x80,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x00,
                base: 0x80,
                tt: FWD,
                expected: 0x00,
            },
        ],
    );
    run(
        "rover and base LLI_HALFS constant",
        &[
            Ep {
                rover: 0x80,
                base: 0x80,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x80,
                base: 0x80,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x80,
                base: 0x80,
                tt: FWD,
                expected: 0x00,
            },
        ],
    );
    run(
        "rover slip under LLI_HALFS",
        &[
            Ep {
                rover: 0x80,
                base: 0x00,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x81,
                base: 0x00,
                tt: FWD,
                expected: 0x41,
            },
            Ep {
                rover: 0x80,
                base: 0x00,
                tt: FWD,
                expected: 0x00,
            },
        ],
    );
    run(
        "rover half-cycle transition under LLI_HALFS",
        &[
            Ep {
                rover: 0x80,
                base: 0x00,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x82,
                base: 0x00,
                tt: FWD,
                expected: 0x83,
            },
            Ep {
                rover: 0x82,
                base: 0x00,
                tt: FWD,
                expected: 0x82,
            },
            Ep {
                rover: 0x80,
                base: 0x00,
                tt: FWD,
                expected: 0x01,
            },
        ],
    );
    run(
        "base slip and half-cycle transition under LLI_HALFS",
        &[
            Ep {
                rover: 0x00,
                base: 0x80,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x00,
                base: 0x81,
                tt: FWD,
                expected: 0x11,
            },
            Ep {
                rover: 0x00,
                base: 0x82,
                tt: FWD,
                expected: 0x23,
            },
            Ep {
                rover: 0x00,
                base: 0x80,
                tt: FWD,
                expected: 0x01,
            },
        ],
    );
    run(
        "rover LLI_HALFA forward then backward",
        &[
            Ep {
                rover: 0x40,
                base: 0x00,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x40,
                base: 0x00,
                tt: BWD,
                expected: 0x00,
            },
        ],
    );
    run(
        "base LLI_HALFA forward then backward",
        &[
            Ep {
                rover: 0x00,
                base: 0x40,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x00,
                base: 0x40,
                tt: BWD,
                expected: 0x00,
            },
        ],
    );
    run(
        "rover slip forward then backward",
        &[
            Ep {
                rover: 0x41,
                base: 0x00,
                tt: FWD,
                expected: 0x41,
            },
            Ep {
                rover: 0x40,
                base: 0x00,
                tt: BWD,
                expected: 0x01,
            },
        ],
    );
    run(
        "base slip forward then backward",
        &[
            Ep {
                rover: 0x00,
                base: 0x41,
                tt: FWD,
                expected: 0x11,
            },
            Ep {
                rover: 0x00,
                base: 0x40,
                tt: BWD,
                expected: 0x01,
            },
        ],
    );
    run(
        "LLI_BOCTRK and unused bits",
        &[
            Ep {
                rover: 0x04,
                base: 0x04,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x05,
                base: 0x04,
                tt: FWD,
                expected: 0x41,
            },
            Ep {
                rover: 0x04,
                base: 0x04,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0xFC,
                base: 0xFC,
                tt: FWD,
                expected: 0x00,
            },
        ],
    );
    run(
        "no upper bits",
        &[
            Ep {
                rover: 0x00,
                base: 0x00,
                tt: FWD,
                expected: 0x00,
            },
            Ep {
                rover: 0x01,
                base: 0x00,
                tt: FWD,
                expected: 0x41,
            },
            Ep {
                rover: 0x00,
                base: 0x02,
                tt: FWD,
                expected: 0x23,
            },
            Ep {
                rover: 0x02,
                base: 0x02,
                tt: FWD,
                expected: 0xA3,
            },
            Ep {
                rover: 0x02,
                base: 0x00,
                tt: FWD,
                expected: 0x83,
            },
            Ep {
                rover: 0x00,
                base: 0x00,
                tt: FWD,
                expected: 0x01,
            },
            Ep {
                rover: 0x00,
                base: 0x00,
                tt: FWD,
                expected: 0x00,
            },
        ],
    );
}
