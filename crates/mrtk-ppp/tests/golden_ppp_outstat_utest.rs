//! Direct upstream pppoutstat oracles for the realtime MADOCA PPP layout.
//! fidelity oracle: upstream MRTKLIB b9bf pppoutstat harnesses; the seven-clock
//! PPP-mode record is anchored to a direct linked-C probe.

use mrtk_core::time::Gtime;
use mrtk_ppp::outstat::{
    ppp_outstat, ppp_satstat, IONOOPT_EST, IONOOPT_IFLC, TROPOPT_EST, TROPOPT_ESTG,
};
use mrtk_ppp::ppp::{ic, igrad_e, igrad_n, it, Ppp, PppOptions, NX};

const SOLQ_FIX: i32 = 1;
const SOLQ_PPP: i32 = 6;

fn fixture() -> (Ppp, Gtime) {
    let mut ppp = Ppp::new(PppOptions::default());
    ppp.x[0] = -3957235.1234;
    ppp.x[1] = 3310368.5678;
    ppp.x[2] = 3737529.9876;
    for i in 0..3 {
        let sigma = 0.01 * (i + 1) as f64;
        ppp.p[i + i * NX] = sigma * sigma;
    }
    let c0 = ic(0);
    ppp.x[c0] = 0.001;
    ppp.x[c0 + 1] = 0.002;
    ppp.p[c0 + c0 * NX] = 0.000001;
    ppp.p[(c0 + 1) + (c0 + 1) * NX] = 0.000002;
    let t = it();
    ppp.x[t] = 0.2234;
    ppp.p[t + t * NX] = 0.0025;
    let time = Gtime::from_epoch(&[2019.0, 8.0, 27.0, 16.0, 2.0, 3.25]).unwrap();
    (ppp, time)
}

#[test]
fn ppp_outstat_matches_upstream_nonfixed_state_records() {
    let (ppp, time) = fixture();
    assert_eq!(
        ppp_outstat(
            &ppp,
            time,
            SOLQ_PPP,
            [0.0; 6],
            false,
            TROPOPT_EST,
            IONOOPT_IFLC
        ),
        concat!(
            "$POS,2068,230523.250,6,-3957235.1234,3310368.5678,3737529.9876,0.0100,0.0200,0.0300\n",
            "$CLK,2068,230523.250,6,1,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000\n",
            "$TROP,2068,230523.250,6,1,0.2234,0.0500\n"
        )
    );
}

#[test]
fn ppp_outstat_writes_all_seven_receiver_clocks_for_ppp_modes() {
    let (mut ppp, time) = fixture();
    let c0 = ic(0);
    for k in 0..7 {
        ppp.x[c0 + k] = 0.001 * (k + 1) as f64;
        let sigma = 0.001 * (k + 1) as f64;
        ppp.p[(c0 + k) + (c0 + k) * NX] = sigma * sigma;
    }
    /* upstream clk_used is driven by vsat: GPS sat7, Galileo sat61, QZSS sat97 */
    ppp.ssat[6].vsat[0] = 1;
    ppp.ssat[60].vsat[0] = 1;
    ppp.ssat[96].vsat[0] = 1;
    let out = ppp_outstat(
        &ppp,
        time,
        SOLQ_PPP,
        [0.0; 6],
        false,
        TROPOPT_EST,
        IONOOPT_EST,
    );
    let clk = out.lines().find(|line| line.starts_with("$CLK,")).unwrap();
    assert_eq!(
        clk,
        "$CLK,2068,230523.250,6,1,0.003,0.000,0.010,0.000,0.000,0.020,0.000,0.003,0.000,0.010,0.000,0.000,0.020,0.000"
    );
}

#[test]
fn ppp_outstat_estg_writes_upstream_trpg_gradient_record() {
    let mut opt = PppOptions::default();
    opt.tropopt = TROPOPT_ESTG;
    let mut ppp = Ppp::new(opt);
    let time = Gtime::from_epoch(&[2019.0, 8.0, 27.0, 16.0, 2.0, 3.25]).unwrap();
    let n = ppp.x.len();
    let t = it();
    ppp.x[t] = 0.2234;
    ppp.p[t + t * n] = 0.0025;
    let gn = igrad_n();
    let ge = igrad_e();
    ppp.x[gn] = 0.000123;
    ppp.x[ge] = -0.000456;
    ppp.p[gn + gn * n] = 1e-8;
    ppp.p[ge + ge * n] = 4e-8;
    let out = ppp_outstat(
        &ppp,
        time,
        SOLQ_PPP,
        [0.0; 6],
        false,
        TROPOPT_ESTG,
        IONOOPT_EST,
    );
    let trpg = out.lines().find(|line| line.starts_with("$TRPG,"));
    assert_eq!(
        trpg,
        Some("$TRPG,2068,230523.250,6,1,0.00012,-0.00046,0.00010,0.00020")
    );
}

#[test]
fn ppp_outstat_fixed_uses_xa_and_pa_like_upstream() {
    let (mut ppp, time) = fixture();
    for i in 0..3 {
        ppp.xa[i] = ppp.x[i] + 10.0 * (i + 1) as f64;
        let sigma = 0.1 * (i + 1) as f64;
        ppp.pa[i + i * NX] = sigma * sigma;
    }
    let c0 = ic(0);
    ppp.xa[c0] = ppp.x[c0] + 0.001;
    ppp.pa[c0 + c0 * NX] = 0.01;
    let t = it();
    ppp.xa[c0 + 1] = ppp.x[c0 + 1] + 0.002;
    ppp.pa[(c0 + 1) + (c0 + 1) * NX] = 0.02;
    ppp.xa[t] = ppp.x[t] + 0.01;
    ppp.pa[t + t * NX] = 0.04;
    assert_eq!(
        ppp_outstat(
            &ppp,
            time,
            SOLQ_FIX,
            [0.0; 6],
            false,
            TROPOPT_EST,
            IONOOPT_IFLC
        ),
        concat!(
            "$POS,2068,230523.250,1,-3957225.1234,3310388.5678,3737559.9876,0.1000,0.2000,0.3000\n",
            "$CLK,2068,230523.250,1,1,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000\n",
            "$TROP,2068,230523.250,1,1,0.2334,0.2000\n"
        )
    );
}

#[test]
fn ppp_outstat_matches_upstream_ionosphere_state_record() {
    let (mut ppp, time) = fixture();
    let sat = 7;
    let j = mrtk_ppp::ppp::ii(sat);
    ppp.x[j] = 0.1234;
    ppp.p[j + j * NX] = 0.0025;
    let ssat = &mut ppp.ssat[(sat - 1) as usize];
    ssat.vs = true;
    ssat.azel = [0.5, 0.6];
    assert_eq!(
        ppp_outstat(
            &ppp,
            time,
            SOLQ_PPP,
            [0.0; 6],
            false,
            TROPOPT_EST,
            IONOOPT_EST
        ),
        concat!(
            "$POS,2068,230523.250,6,-3957235.1234,3310368.5678,3737529.9876,0.0100,0.0200,0.0300\n",
            "$CLK,2068,230523.250,6,1,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000\n",
            "$TROP,2068,230523.250,6,1,0.2234,0.0500\n",
            "$ION,2068,230523.250,6,G07,28.6,34.4,0.1234,0.0500\n"
        )
    );
}

fn only_sat7_visible(ppp: &mut Ppp) {
    for ssat in &mut ppp.ssat {
        ssat.vs = false;
    }
    ppp.ssat[6].vs = true;
}

fn fill_sat7_status(ppp: &mut Ppp) {
    only_sat7_visible(ppp);
    let ssat = &mut ppp.ssat[6];
    ssat.azel = [0.5, 0.6];
    ssat.code[0] = mrtk_io::sigplan::obs2code("1C");
    ssat.resp[0] = 1.2345;
    ssat.resc[0] = -0.0567;
    ssat.vsat[0] = 1;
    ssat.snr[0] = 456;
    ssat.fix[0] = 2;
    ssat.slip[0] = 3;
    ssat.lock[0] = 123;
    ssat.outc[0] = 4;
    ssat.slipc[0] = 1;
    ssat.rejc[0] = 2;
    ssat.code[1] = mrtk_io::sigplan::obs2code("2W");
    ssat.resp[1] = 2.3456;
    ssat.resc[1] = -0.0678;
    ssat.vsat[1] = 0;
    ssat.snr[1] = 345;
    ssat.fix[1] = 1;
    ssat.slip[1] = 1;
    ssat.lock[1] = 23;
    ssat.outc[1] = 5;
    ssat.slipc[1] = 0;
    ssat.rejc[1] = 1;
}

#[test]
fn ppp_satstat_matches_upstream_uncombined_status_rows() {
    let (mut ppp, time) = fixture();
    fill_sat7_status(&mut ppp);
    assert_eq!(
        ppp_satstat(&ppp, time, 2, false),
        concat!(
            "$SAT,2068,230523.250,G07,1,28.6,34.4,1.2345,-0.0567,1,0.5,2,3,123,4,1,2,1C\n",
            "$SAT,2068,230523.250,G07,2,28.6,34.4,2.3456,-0.0678,0,0.3,1,1,23,5,0,1,2W\n"
        )
    );
}

#[test]
fn ppp_satstat_matches_upstream_iflc_combined_code_row() {
    let (mut ppp, time) = fixture();
    fill_sat7_status(&mut ppp);
    assert_eq!(
        ppp_satstat(&ppp, time, 1, true),
        "$SAT,2068,230523.250,G07,1,28.6,34.4,1.2345,-0.0567,1,0.5,2,3,123,4,1,2,1C+2W\n"
    );
}
