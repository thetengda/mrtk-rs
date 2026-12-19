//! fidelity: tests/utest/t_sigplan.c — the reader places every observation at its
//! plan-band slot: for each stored code, its frequency number equals the slot's band.
//! synthetic file identical to upstream; default-plan invariant (the clas-layout
//! variant awaits plan injection into the reader api).
use mrtk_io::rinex_obs::read_rinex_obs_str;
use mrtk_io::sigplan::*;

fn synth_file() -> String {
    let mut s = String::new();
    let hdr = [
        "     3.04           OBSERVATION DATA    M                   RINEX VERSION / TYPE",
        "G    3 C1C C2W C5Q                                          SYS / # / OBS TYPES",
        "R    2 C1C C2C                                              SYS / # / OBS TYPES",
        "E    5 C1C C5Q C7Q C6C C8Q                                  SYS / # / OBS TYPES",
        "J    4 C1C C5Q C2L C6L                                      SYS / # / OBS TYPES",
        "S    2 C1C C5I                                              SYS / # / OBS TYPES",
        "C    6 C2I C6I C7I C1P C5P C8X                              SYS / # / OBS TYPES",
        "I    2 C5A C9A                                              SYS / # / OBS TYPES",
        "  2026     1     1     0     0    0.0000000     GPS         TIME OF FIRST OBS",
        "                                                            END OF HEADER",
    ];
    for h in hdr {
        s.push_str(h);
        s.push('\n');
    }
    s.push_str("> 2026 01 01 00 00  0.0000000  0  8\n");
    // one line per satellite, values all nonzero so every surviving type is stored
    for (id, nval) in [
        ("G01", 3),
        ("R01", 2),
        ("E01", 5),
        ("J01", 4),
        ("S20", 2),
        ("C19", 6),
        ("C09", 3),
        ("I01", 2),
    ] {
        let mut line = String::from(id);
        for k in 0..nval {
            line.push_str(&format!("{:14.3}  ", 2.1e7 + k as f64));
        }
        line.push('\n');
        s.push_str(&line);
    }
    s
}

#[test]
fn sigplan_invariant() {
    let obs = read_rinex_obs_str(&synth_file()).unwrap();
    assert_eq!(obs.len(), 8, "8 satellite records");
    let plan = SigPlan::default_layout();
    let mut nchk = 0;
    for o in &obs {
        let (sys, _prn) = mrtk_io::sig::satno2sysprn(o.sat).unwrap();
        let bits = match sys {
            mrtk_io::NavSys::Gps => SYS_GPS,
            mrtk_io::NavSys::Glo => SYS_GLO,
            mrtk_io::NavSys::Gal => SYS_GAL,
            mrtk_io::NavSys::Qzs => SYS_QZS,
            mrtk_io::NavSys::Sbs => SYS_SBS,
            mrtk_io::NavSys::Cmp => SYS_CMP,
            mrtk_io::NavSys::Irn => SYS_IRN,
        };
        for f in 0..mrtk_io::sig::NFREQ {
            let rawcode = o.code[f];
            if rawcode == 0 {
                continue;
            }
            // my packed code u16 -> obs string -> sigplan code
            let cl = format!(
                "{}{}",
                (rawcode >> 8) as u8 as char,
                (rawcode & 0xFF) as u8 as char
            );
            let code = obs2code(&cl);
            assert!(code != 0, "code string {cl} resolves");
            // invariant: the stored code's band frequency number IS the slot's band
            let fn_code = code2freq_num(code);
            let fn_slot = freq_idx2freq_num(bits, f, Some(&plan));
            assert_eq!(fn_code, fn_slot, "sat {} slot {} code {}", o.sat, f, cl);
            nchk += 1;
        }
    }
    assert!(nchk >= 2 * 8, "enough invariant checks: {nchk}");
}

#[test]
fn sigplan_freq_num_vectors() {
    let def = SigPlan::default_layout();
    // upstream: gal slot1 = E5a(5); clas layout moves it out
    assert_eq!(freq_idx2freq_num(SYS_GAL, 1, Some(&def)), 5);
    assert_eq!(
        freq_idx2freq_num(SYS_GAL, 1, None),
        5,
        "null plan = default"
    );
    let mut clas = def;
    apply_claslib_ppprtk_obsdef(&mut clas);
    assert_eq!(
        freq_idx2freq_num(SYS_GAL, 1, Some(&clas)),
        0,
        "clas gal slot1 empty"
    );
    assert_eq!(
        freq_idx2freq_num(SYS_QZS, 1, Some(&clas)),
        2,
        "clas qzs slot1 = L2"
    );
    assert_eq!(
        freq_idx2freq_num(SYS_GAL, 2, Some(&clas)),
        5,
        "clas gal slot2 = E5a"
    );
}
