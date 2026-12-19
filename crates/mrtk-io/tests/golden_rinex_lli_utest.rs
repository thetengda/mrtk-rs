//! utest parity: t_rinex_lli — blank-phase slip carried to the first valid phase (#504),
//! plus the readrnxt time-window variant. fixture byte-identical to upstream write_input;
//! assertions replicated verbatim. the "-JL6L" opt is a signal-priority override
//! (getcodepri exact match), threaded through as upstream does.

use mrtk_core::time::{epoch2time, Gtime};
use mrtk_io::rinex_obs::read_rinex_obs_opt;

fn fld(val: f64, lli: i32) -> String {
    let mut s = if val == 0.0 {
        "              ".to_string()
    } else {
        format!("{:14.3}", val)
    };
    if lli < 0 {
        s.push_str("  ");
    } else {
        s.push_str(&format!("{} ", lli));
    }
    s
}

fn write_input() -> String {
    let sec = [0.0f64, 30.0, 60.0, 90.0];
    let mut out = String::new();
    let hdr = |body: &str, label: &str| format!("{:<60}{:<20}\n", body, label);
    out.push_str(&hdr(
        "     3.04           OBSERVATION DATA    M",
        "RINEX VERSION / TYPE",
    ));
    out.push_str(&hdr("GABO", "MARKER NAME"));
    out.push_str(&hdr(
        "  -4420000.0000  2650000.0000 -3870000.0000",
        "APPROX POSITION XYZ",
    ));
    out.push_str(&hdr("G    2 C1C L1C", "SYS / # / OBS TYPES"));
    out.push_str(&hdr("J    4 C1C L1C C6L L6L", "SYS / # / OBS TYPES"));
    out.push_str(&hdr(
        "  2026    11     8    10    18    0.0000000     GPS",
        "TIME OF FIRST OBS",
    ));
    out.push_str(&hdr("", "END OF HEADER"));
    for (i, &sc) in sec.iter().enumerate() {
        out.push_str(&format!(
            "> 2026 11 08 10 {:02} {:10.7}  0  2\n",
            18 + (sc / 60.0) as i32,
            sc - 60.0 * (sc / 60.0).floor()
        ));
        out.push_str("G01");
        out.push_str(&fld(21000000.0 + i as f64, -1));
        out.push_str(&fld(if i == 0 { 0.0 } else { 110000000.0 + i as f64 }, -1));
        out.push('\n');
        out.push_str("J02");
        out.push_str(&fld(38000000.0 + i as f64, -1));
        out.push_str(&fld(200000000.0 + i as f64, 0));
        out.push_str(&fld(44080420.0 + i as f64, -1));
        out.push_str(&fld(
            if i < 2 { 0.0 } else { 180727180.0 + i as f64 },
            if i == 0 { 1 } else { 0 },
        ));
        out.push('\n');
    }
    out
}

/// upstream lli_of: find the slot whose code matches; -2 when L==0, -1 when absent.
/// my slots: QZS L1C->slot0, L6L->slot3 (C6L is code-only so phase uses the L labels).
fn lli_of(o: &mrtk_io::rinex_obs::Obs, want_l6: bool) -> i32 {
    // my reader stores lli per slot; identify by the phase bearing slots:
    // slot0 = L1C phase, slot3 = L6 phase under the default QZS plan
    let slot = if want_l6 { 3 } else { 0 };
    if o.l[slot] != 0.0 {
        o.lli[slot] as i32
    } else {
        -2
    }
}

fn find<'a>(
    obs: &'a [mrtk_io::rinex_obs::Obs],
    sat: i32,
    sec: f64,
) -> Option<&'a mrtk_io::rinex_obs::Obs> {
    let ep = [2026.0, 11.0, 8.0, 10.0, 18.0, 0.0];
    let t = epoch2time(&ep).timeadd(sec);
    obs.iter()
        .find(|o| o.sat == sat && o.time.timediff(&t).abs() < 1e-3)
}

fn check_obs(tag: &str, obs: &[mrtk_io::rinex_obs::Obs], t0: f64, slip0: bool) {
    let j02 = mrtk_io::sig::satno(mrtk_io::NavSys::Qzs, 194);
    let g01 = mrtk_io::sig::satno(mrtk_io::NavSys::Gps, 1);
    let mut t = t0;
    while t <= 90.0 {
        let o =
            find(obs, j02, t).unwrap_or_else(|| panic!("{}: J02 epoch +{:.0} s present", tag, t));
        assert_eq!(
            lli_of(o, false),
            if slip0 && t == t0 { 1 } else { 0 },
            "{}: J02 L1C LLI unchanged at +{:.0} s",
            tag,
            t
        );
        if t == 60.0 {
            assert!(
                lli_of(o, true) >= 0 && (lli_of(o, true) & 1) != 0,
                "{}: blank-phase slip carried to first valid L6L",
                tag
            );
        }
        if t == 90.0 {
            assert_eq!(
                lli_of(o, true),
                0,
                "{}: slip not repeated on the second valid L6L",
                tag
            );
        }
        t += 30.0;
    }
    let o = find(obs, g01, 30.0).expect("G01 epoch +30 s present");
    assert_eq!(
        lli_of(o, false),
        0,
        "{}: G01 L1C after a blank without LLI has no slip",
        tag
    );
}

#[test]
fn golden_rinex_lli_utest() {
    let text = write_input();
    // readrnx path: full window
    let obs = read_rinex_obs_opt(&text, "-JL6L", None, None).unwrap();
    assert_eq!(obs.len(), 8, "readrnx: 8 observation records");
    check_obs("readrnx", &obs, 0.0, false);

    // readrnxt: ts = epoch+30 — the blank+LLI epoch falls outside the window but the
    // slip cache must still carry (upstream reads the whole file and screens after caching)
    let ep = [2026.0, 11.0, 8.0, 10.0, 18.0, 30.0];
    let ts = epoch2time(&ep);
    let obs2 = read_rinex_obs_opt(&text, "-JL6L", Some(ts), None).unwrap();
    assert_eq!(obs2.len(), 6, "readrnxt: 6 observation records");
    check_obs("readrnxt", &obs2, 30.0, false);
    let _ = Gtime::default();
}
