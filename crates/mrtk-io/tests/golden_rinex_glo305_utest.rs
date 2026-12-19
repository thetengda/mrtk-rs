//! fidelity: tests/utest/t_rinex_glo305.c — synthetic 3.05 GLO nav with optional
//! BROADCAST ORBIT-4 row and mixed GPS records.
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::sig::satno2sysprn;
use std::path::Path;

const HDR: &str = "     3.05           N: GNSS NAV DATA    M: MIXED            RINEX VERSION / TYPE\n                                                            END OF HEADER\n";

const GLO: [[&str; 4]; 3] = [
    [
        "R01 2022 03 01 00 15 00 7.145106792450E-06-0.000000000000E+00 1.728000000000E+05\n",
        "    -2.035722656250E+03 2.404670715332E+00-9.313225746155E-10 0.000000000000E+00\n",
        "    -1.203031152344E+04-1.903871536255E+00 1.862645149231E-09 1.000000000000E+00\n",
        "    -2.239498242188E+04 8.049907684326E-01 1.862645149231E-09 0.000000000000E+00\n",
    ],
    [
        "R02 2022 03 01 00 15 00 5.110967904329E-04 0.000000000000E+00 1.728000000000E+05\n",
        "    -1.768408300781E+04 2.083477020264E+00-5.587935447693E-09 0.000000000000E+00\n",
        "     2.292668945312E+03-1.386788368225E+00 1.862645149231E-09-4.000000000000E+00\n",
        "    -1.816517919922E+04-2.203665733337E+00 0.000000000000E+00 0.000000000000E+00\n",
    ],
    [
        "R03 2022 03 01 00 15 00 5.232449620962E-05 0.000000000000E+00 1.728000000000E+05\n",
        "    -2.116166259766E+04 4.309415817261E-01-5.587935447693E-09 0.000000000000E+00\n",
        "     1.386005029297E+04-1.184549331665E-01 0.000000000000E+00 5.000000000000E+00\n",
        "    -2.992396484375E+03-3.545931816101E+00-1.862645149231E-09 0.000000000000E+00\n",
    ],
];
const ORBIT4: &str =
    "     1.830000000000E+02 9.313225746155E-09 2.000000000000E+00 3.000000000000E+00\n";
const GPS: [&str; 8] = [
    "G01 2022 03 01 00 00 00 4.199589602650E-04-9.322320693170E-12 0.000000000000E+00\n",
    "     4.600000000000E+01 9.162500000000E+01 4.273035131920E-09 1.487053806450E+00\n",
    "     4.719942808150E-06 1.146077807060E-02 3.010034561160E-06 5.153669487000E+03\n",
    "     1.728000000000E+05-2.663582563400E-07-2.161205555320E+00 1.303851604460E-07\n",
    "     9.868948483830E-01 3.374062500000E+02 8.835485616070E-01-8.292845430300E-09\n",
    "     2.296524230880E-10 1.000000000000E+00 2.199000000000E+03 0.000000000000E+00\n",
    "     2.000000000000E+00 0.000000000000E+00 5.122274160390E-09 4.600000000000E+01\n",
    "     1.656060000000E+05 4.000000000000E+00 0.000000000000E+00 0.000000000000E+00\n",
];

fn write_nav(with_orbit4: bool, gps_mid: bool) -> std::path::PathBuf {
    let mut body = String::from(HDR);
    for (i, rec) in GLO.iter().enumerate() {
        for line in rec {
            body.push_str(line);
        }
        if with_orbit4 {
            body.push_str(ORBIT4);
        }
        if gps_mid && i == 1 {
            for line in GPS {
                body.push_str(line);
            }
        }
    }
    let f = std::env::temp_dir().join(format!("t_glo305_{}_{}.nav", with_orbit4, gps_mid));
    std::fs::write(&f, body).unwrap();
    f
}

fn run_case(with_orbit4: bool, gps_mid: bool) {
    let nav = read_rinex_nav(&write_nav(with_orbit4, gps_mid)).unwrap();
    let frq = [1, -4, 5];
    assert_eq!(nav.geph.len(), 3, "ng orbit4={with_orbit4} gps={gps_mid}");
    assert_eq!(nav.eph.len(), if gps_mid { 1 } else { 0 });
    for (i, g) in nav.geph.iter().take(3).enumerate() {
        let (_, prn) = satno2sysprn(g.sat).unwrap();
        assert_eq!(prn, i as i32 + 1);
        assert_eq!(g.frq, frq[i], "frq rec {i}");
        if with_orbit4 {
            // fidelity: health 0 | flags 3 << 1 = 6; flags 183; sva 2
            assert_eq!(g.svh, 6, "svh rec {i}");
            assert_eq!(g.flags, 183, "flags rec {i}");
            assert_eq!(g.sva, 2, "sva rec {i}");
        } else {
            assert_eq!(g.svh, 0, "svh rec {i}");
            assert_eq!(g.flags, 0);
            assert_eq!(g.sva, 0);
        }
    }
}

#[test]
fn glo305_cases() {
    run_case(false, false);
    run_case(false, true);
    run_case(true, false);
    run_case(true, true);
}
