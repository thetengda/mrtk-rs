//! solution output — fidelity: mrtk_sol.c outsolheads/outsols for the LLH,
//! XYZ, ENU, and primary NMEA lanes. Default solopt: GPST, degf=0, sep=" ",
//! timef=1 timeu=3.

use mrtk_core::coord::{covenu, ecef2enu, ecef2pos};
use mrtk_core::time::Gtime;
use mrtk_models::geoid::geoidh;
use mrtk_opt::SolOpt;
use std::sync::atomic::{AtomicU64, Ordering};

/// one solution — the fields the implemented writers need (fidelity: sol_t subset)
#[derive(Clone, Copy, Debug, Default)]
pub struct Sol {
    pub time: Gtime,
    pub rr: [f64; 6],
    pub qr: [f64; 6],
    /// ECEF velocity covariance in upstream sol_t::qv order: xx, yy, zz, xy, yz, zx
    pub qv: [f64; 6],
    pub stat: i32,
    pub ns: i32,
    pub age: f64,
    pub ratio: f64,
    /// differential reference station id (NMEA GGA, 0-1023)
    pub refid: i32,
}

fn sqrtv(x: f64) -> f64 {
    // fidelity: upstream SQRT(x) clamp — zero for negative or NaN input
    if x <= 0.0 || x.is_nan() {
        0.0
    } else {
        x.sqrt()
    }
}

fn sqvar(x: f64) -> f64 {
    if x < 0.0 {
        -(x.abs().sqrt())
    } else {
        x.sqrt()
    }
}

/// postpos file preamble — fidelity: outheader. Input paths are the
/// processing unit's reppath-expanded patterns, matching upstream outheader's
/// `ifile` list; shell wildcards remain literal. Upstream datum selection is
/// only a header label (not a coordinate conversion) and is implemented here.
/// The remaining documented output-management gap is the `outopt`
/// processing-option echo.
pub fn postheader(
    infile: &[&str],
    obs: &[mrtk_io::rinex_obs::Obs],
    ref_pos: Option<[f64; 3]>,
    opt: &SolOpt,
) -> String {
    if opt.posf == 3 || opt.posf == 4 {
        return String::new();
    }
    let mut s = String::new();
    if opt.outhead != 0 {
        s.push_str("% program   : rnx2rtkp(MRTKLIB ver.0.7.20)\n");
        for file in infile {
            s.push_str(&format!("% inp file  : {file}\n"));
        }
        let first = obs.iter().position(|o| o.rcv == 1);
        let last = obs.iter().rposition(|o| o.rcv == 1);
        let (Some(i), Some(j)) = (first, last) else {
            s.push_str("\n% no rover obs data\n");
            return s;
        };
        if j < i {
            s.push_str("\n% no rover obs data\n");
            return s;
        }
        let ts0 = obs[i].time;
        let te0 = obs[j].time;
        let (w1, t1) = ts0.time2gpst();
        let (w2, t2) = te0.time2gpst();
        let times = ["GPST", "UTC", "JST"][opt.times.clamp(0, 2) as usize];
        for (label, t0, w, tow) in [("obs start", ts0, w1, t1), ("obs end  ", te0, w2, t2)] {
            let mut t = t0;
            if opt.times >= 1 {
                t = t.gpst2utc();
            }
            if opt.times == 2 {
                t = t.timeadd(9.0 * 3600.0);
            }
            // fidelity: time2str(...,1) rounds and carries a fractional second
            if 1.0 - t.frac < 0.05 {
                t.sec += 1;
                t.frac = 0.0;
            }
            let ep = mrtk_core::time::time2epoch(t);
            s.push_str(&format!(
                "% {} : {:04.0}/{:02.0}/{:02.0} {:02.0}:{:02.0}:{:04.1} {} (week{:04} {:8.1}s)\n",
                label, ep[0], ep[1], ep[2], ep[3], ep[4], ep[5], times, w, tow
            ));
        }
    }
    if let Some(rb) = ref_pos {
        // fidelity: outrpos uses opt->sep verbatim here, not opt2sep
        let sep = opt.sep.as_str();
        s.push_str("% ref pos   :");
        if opt.posf == 1 {
            s.push_str(&format!(
                "{:14.4}{sep}{:14.4}{sep}{:14.4}",
                rb[0], rb[1], rb[2]
            ));
        } else {
            let pos = mrtk_core::coord::ecef2pos(&rb);
            if opt.degf != 0 {
                let dms1 = deg2dms(pos[0].to_degrees(), 5);
                let dms2 = deg2dms(pos[1].to_degrees(), 5);
                s.push_str(&format!(
                    "{:3.0}{sep}{:02.0}{sep}{:08.5}{sep}{:4.0}{sep}{:02.0}{sep}{:08.5}{sep}{:10.4}",
                    dms1[0], dms1[1], dms1[2], dms2[0], dms2[1], dms2[2], pos[2]
                ));
            } else {
                s.push_str(&format!(
                    "{:13.9}{sep}{:14.9}{sep}{:10.4}",
                    pos[0].to_degrees(),
                    pos[1].to_degrees(),
                    pos[2]
                ));
            }
        }
        s.push('\n');
    }
    if opt.outhead != 0 || opt.outopt != 0 {
        s.push_str("%\n");
    }
    s
}

/// solution file header — fidelity: outsolheads default SOLF_LLH branch.
pub fn solhead() -> String {
    outsolheads(&SolOpt::default())
}

/// output headers dispatcher — fidelity: outsolheads. Velocity columns remain
/// a documented output-management gap because Sol does not yet carry qv.
pub fn outsolheads(opt: &SolOpt) -> String {
    if opt.posf == 3 || opt.posf == 4 {
        return String::new();
    }
    let sep = opt2sep(opt);
    let mut out = String::new();
    if opt.outhead != 0 {
        let kind = if opt.posf == 1 {
            "x/y/z-ecef=WGS84".to_string()
        } else if opt.posf == 2 {
            "e/n/u-baseline=WGS84".to_string()
        } else {
            let datum = if opt.datum == 1 { "Tokyo" } else { "WGS84" };
            let height = if opt.height == 1 {
                "geodetic"
            } else {
                "ellipsoidal"
            };
            format!("lat/lon/height={datum}/{height}")
        };
        out.push_str(&format!(
            "% ({kind},Q=1:fix,2:float,3:sbas,4:dgps,5:single,6:ppp,ns=# of satellites)\r\n"
        ));
    }
    let timeu = opt.timeu.clamp(0, 20) as usize;
    let time_width = (if opt.timef != 0 { 16usize } else { 8usize }) + timeu + 1;
    let times = ["GPST", "UTC ", "JST "][opt.times.clamp(0, 2) as usize];
    out.push_str(&format!("%  {:<width$}{sep}", times, width = time_width));
    let (first, fields) = if opt.posf == 1 {
        (
            14usize,
            vec![
                "x-ecef(m)",
                "y-ecef(m)",
                "z-ecef(m)",
                "Q",
                "ns",
                "sdx(m)",
                "sdy(m)",
                "sdz(m)",
                "sdxy(m)",
                "sdyz(m)",
                "sdzx(m)",
                "age(s)",
                "ratio",
            ],
        )
    } else if opt.posf == 2 {
        (
            14usize,
            vec![
                "e-baseline(m)",
                "n-baseline(m)",
                "u-baseline(m)",
                "Q",
                "ns",
                "sde(m)",
                "sdn(m)",
                "sdu(m)",
                "sden(m)",
                "sdnu(m)",
                "sdue(m)",
                "age(s)",
                "ratio",
            ],
        )
    } else if opt.degf != 0 {
        (
            16usize,
            vec![
                "latitude(d'\")",
                "longitude(d'\")",
                "height(m)",
                "Q",
                "ns",
                "sdn(m)",
                "sde(m)",
                "sdu(m)",
                "sdne(m)",
                "sdeu(m)",
                "sdue(m)",
                "age(s)",
                "ratio",
            ],
        )
    } else {
        (
            14usize,
            vec![
                "latitude(deg)",
                "longitude(deg)",
                "height(m)",
                "Q",
                "ns",
                "sdn(m)",
                "sde(m)",
                "sdu(m)",
                "sdne(m)",
                "sdeu(m)",
                "sdun(m)",
                "age(s)",
                "ratio",
            ],
        )
    };
    let second = if opt.posf == 0 && opt.degf != 0 {
        first
    } else {
        14
    };
    let third = if opt.posf == 0 { 10 } else { 14 };
    let widths = [first, second, third, 3, 3, 8, 8, 8, 8, 8, 8, 6, 6];
    for (i, field) in fields.iter().enumerate() {
        if i > 0 {
            out.push_str(sep);
        }
        out.push_str(&format!("{:>width$}", field, width = widths[i]));
    }
    if opt.outvel != 0 && opt.posf <= 1 {
        let vfields: &[&str] = if opt.posf == 1 {
            &[
                "vx(m/s)", "vy(m/s)", "vz(m/s)", "sdvx", "sdvy", "sdvz", "sdvxy", "sdvyz", "sdvzx",
            ]
        } else {
            &[
                "vn(m/s)", "ve(m/s)", "vu(m/s)", "sdvn", "sdve", "sdvu", "sdvne", "sdveu", "sdvun",
            ]
        };
        let vwidths = [10usize, 10, 10, 9, 8, 8, 8, 8, 8];
        for (i, field) in vfields.iter().enumerate() {
            out.push_str(sep);
            out.push_str(&format!("{:>width$}", field, width = vwidths[i]));
        }
    }
    out.push_str("\r\n");
    out
}

/// solution-time prefix and body rows — fidelity: outsols/outpos
/// fidelity: opt2sep — an empty configured separator is a single space and the
/// two-character literal `\t` is a tab.
pub fn opt2sep(opt: &SolOpt) -> &str {
    if opt.sep.is_empty() {
        " "
    } else if opt.sep == "\\t" {
        "\t"
    } else {
        &opt.sep
    }
}

/// calendar/week time prefix shared by the non-NMEA solution formats —
/// fidelity: the time setup in outsols.
fn sol_time_string(sol: &Sol, opt: &SolOpt) -> String {
    let timeu = opt.timeu.clamp(0, 20);
    let mut t = sol.time;
    if opt.times >= 1 {
        t = t.gpst2utc();
    }
    if opt.times == 2 {
        t = t.timeadd(9.0 * 3600.0);
    }
    if opt.timef != 0 {
        // fidelity: time2str(...,timeu), including the rounding carry when the
        // fractional second would print as the next integer second
        if 1.0 - t.frac < 0.5 * 10f64.powi(-timeu) {
            t.sec += 1;
            t.frac = 0.0;
        }
        let ep = t.epoch();
        if timeu == 3 {
            format!(
                "{:04}/{:02}/{:02} {:02}:{:02}:{:06.3}",
                ep[0] as i32, ep[1] as i32, ep[2] as i32, ep[3] as i32, ep[4] as i32, ep[5]
            )
        } else {
            let width = 3 + timeu as usize;
            format!(
                "{:04}/{:02}/{:02} {:02}:{:02}:{:0width$.prec$}",
                ep[0] as i32,
                ep[1] as i32,
                ep[2] as i32,
                ep[3] as i32,
                ep[4] as i32,
                ep[5],
                width = width,
                prec = timeu as usize
            )
        }
    } else {
        /* fidelity: week+tow — the carry rolls into the next week when gpst
        rounds to the week end */
        let (mut week, mut gpst) = t.time2gpst();
        if 86400.0 * 7.0 - gpst < 0.5 / 10f64.powi(timeu) {
            week += 1;
            gpst = 0.0;
        }
        let width = 6 + if timeu <= 0 { 0 } else { timeu as usize + 1 };
        format!(
            "{:4}{}{:width$.prec$}",
            week,
            opt2sep(opt),
            gpst,
            width = width,
            prec = timeu.max(0) as usize
        )
    }
}

fn velocity_cov_enu(pos: &[f64; 3], qv: &[f64; 6]) -> [f64; 9] {
    let p = [
        qv[0], qv[3], qv[5], qv[3], qv[1], qv[4], qv[5], qv[4], qv[2],
    ];
    covenu(pos, &p)
}

fn velocity_suffix_llh(sol: &Sol, pos: &[f64; 3], sep: &str) -> String {
    let vel = ecef2enu(pos, &sol.rr[3..6].try_into().unwrap());
    let q = velocity_cov_enu(pos, &sol.qv);
    format!(
        "{sep}{:10.5}{sep}{:10.5}{sep}{:10.5}{sep}{:9.5}{sep}{:8.5}{sep}{:8.5}{sep}{:8.5}{sep}{:8.5}{sep}{:8.5}",
        vel[1],
        vel[0],
        vel[2],
        sqrtv(q[4]),
        sqrtv(q[0]),
        sqrtv(q[8]),
        sqvar(q[1]),
        sqvar(q[2]),
        sqvar(q[5])
    )
}

fn velocity_suffix_ecef(sol: &Sol, sep: &str) -> String {
    format!(
        "{sep}{:10.5}{sep}{:10.5}{sep}{:10.5}{sep}{:9.5}{sep}{:8.5}{sep}{:8.5}{sep}{:8.5}{sep}{:8.5}{sep}{:8.5}",
        sol.rr[3],
        sol.rr[4],
        sol.rr[5],
        sqrtv(sol.qv[0]),
        sqrtv(sol.qv[1]),
        sqrtv(sol.qv[2]),
        sqvar(sol.qv[3]),
        sqvar(sol.qv[4]),
        sqvar(sol.qv[5])
    )
}

/// LLH solution row — fidelity: outpos.
pub fn outpos(sol: &Sol, opt: &SolOpt) -> String {
    let mut pos = ecef2pos(&sol.rr[0..3].try_into().unwrap());
    // fidelity: soltocov + covenu — qr is ECEF covariance in upstream
    // xx,yy,zz,xy,yz,zx order; output standard deviations are ENU
    let p = [
        sol.qr[0], sol.qr[3], sol.qr[5], sol.qr[3], sol.qr[1], sol.qr[4], sol.qr[5], sol.qr[4],
        sol.qr[2],
    ];
    let q = covenu(&pos, &p);
    let (sdn, sde, sdu) = (sqrtv(q[4]), sqrtv(q[0]), sqrtv(q[8]));
    let sdne = sqvar(q[1]);
    let sdeu = sqvar(q[2]);
    let sdun = sqvar(q[5]);
    if opt.height == 1 {
        pos[2] -= geoidh(&[pos[0], pos[1]]);
    }
    let times = sol_time_string(sol, opt);
    let sep = opt2sep(opt);
    let first = if opt.degf != 0 {
        let dms1 = deg2dms(pos[0].to_degrees(), 5);
        let dms2 = deg2dms(pos[1].to_degrees(), 5);
        format!(
            "{}{sep}{:4.0}{sep}{:02.0}{sep}{:08.5}{sep}{:4.0}{sep}{:02.0}{sep}{:08.5}",
            times, dms1[0], dms1[1], dms1[2], dms2[0], dms2[1], dms2[2]
        )
    } else {
        format!(
            "{}{sep}{:14.9}{sep}{:14.9}",
            times,
            pos[0].to_degrees(),
            pos[1].to_degrees()
        )
    };
    let mut out = format!(
        "{}{sep}{:10.4}{sep}{:3}{sep}{:3}{sep}{:8.4}{sep}{:8.4}{sep}{:8.4}{sep}{:8.4}{sep}{:8.4}{sep}{:8.4}{sep}{:6.2}{sep}{:6.1}",
        first, pos[2], sol.stat, sol.ns, sdn, sde, sdu, sdne, sdeu, sdun, sol.age, sol.ratio
    );
    if opt.outvel != 0 {
        out.push_str(&velocity_suffix_llh(sol, &pos, sep));
    }
    out.push_str("\r\n");
    out
}

/// ECEF solution row — fidelity: outecef.
fn outecef(sol: &Sol, opt: &SolOpt, times: &str) -> String {
    let sep = opt2sep(opt);
    let mut out = format!(
        "{}{sep}{:14.4}{sep}{:14.4}{sep}{:14.4}{sep}{:3}{sep}{:3}{sep}{:8.4}{sep}{:8.4}{sep}{:8.4}{sep}{:8.4}{sep}{:8.4}{sep}{:8.4}{sep}{:6.2}{sep}{:6.1}",
        times,
        sol.rr[0],
        sol.rr[1],
        sol.rr[2],
        sol.stat,
        sol.ns,
        sqrtv(sol.qr[0]),
        sqrtv(sol.qr[1]),
        sqrtv(sol.qr[2]),
        sqvar(sol.qr[3]),
        sqvar(sol.qr[4]),
        sqvar(sol.qr[5]),
        sol.age,
        sol.ratio
    );
    if opt.outvel != 0 {
        out.push_str(&velocity_suffix_ecef(sol, sep));
    }
    out.push_str("\r\n");
    out
}

/// ENU-baseline solution row — fidelity: outenu covariance ordering.
fn outenu(sol: &Sol, rb: &[f64; 3], opt: &SolOpt, times: &str) -> String {
    let sep = opt2sep(opt);
    let rr = [sol.rr[0] - rb[0], sol.rr[1] - rb[1], sol.rr[2] - rb[2]];
    let pos = ecef2pos(rb);
    let enu = ecef2enu(&pos, &rr);
    let p = [
        sol.qr[0], sol.qr[3], sol.qr[5], sol.qr[3], sol.qr[1], sol.qr[4], sol.qr[5], sol.qr[4],
        sol.qr[2],
    ];
    let q = covenu(&pos, &p);
    format!(
        "{}{sep}{:14.4}{sep}{:14.4}{sep}{:14.4}{sep}{:3}{sep}{:3}{sep}{:8.4}{sep}{:8.4}{sep}{:8.4}{sep}{:8.4}{sep}{:8.4}{sep}{:8.4}{sep}{:6.2}{sep}{:6.1}\r\n",
        times,
        enu[0],
        enu[1],
        enu[2],
        sol.stat,
        sol.ns,
        sqrtv(q[0]),
        sqrtv(q[4]),
        sqrtv(q[8]),
        sqvar(q[1]),
        sqvar(q[5]),
        sqvar(q[2]),
        sol.age,
        sol.ratio
    )
}

/// fixed-default LLH line — the pre-outpos signature of the legacy postpos
/// path. Equivalent to outpos with the upstream default solopt.
pub fn outsol(sol: &Sol) -> String {
    // fidelity: upstream outsol writes only outsols bytes, including SOLQ_NONE
    // suppression; do not bypass the dispatcher gates.
    outsols(sol, &SolOpt::default())
}

/// solution body dispatcher with the upstream base position — fidelity: outsols.
/// Extended GSA/GSV/stat output remains a separate output-management lane.
pub fn outsols_rb(sol: &Sol, rb: &[f64; 3], opt: &SolOpt) -> String {
    if opt.maxsolstd > 0.0 {
        let std = if sol.qr[0] > sol.qr[1] && sol.qr[0] > sol.qr[2] {
            sqrtv(sol.qr[0])
        } else if sol.qr[1] > sol.qr[2] {
            sqrtv(sol.qr[1])
        } else {
            sqrtv(sol.qr[2])
        };
        if std > opt.maxsolstd {
            return String::new();
        }
    }
    if opt.posf == 3 {
        if opt.nmeaintv[0] < 0.0 {
            return String::new();
        }
        let (_, tow) = sol.time.time2gpst();
        const DTTOL: f64 = 0.025;
        if opt.nmeaintv[0] > 0.0 && (tow + DTTOL) % opt.nmeaintv[0] > DTTOL * 2.0 {
            return String::new();
        }
    }
    if sol.stat <= 0 || (opt.posf == 2 && rb.iter().all(|v| *v == 0.0)) {
        return String::new();
    }
    match opt.posf {
        1 => outecef(sol, opt, &sol_time_string(sol, opt)),
        2 => outenu(sol, rb, opt, &sol_time_string(sol, opt)),
        3 => {
            let mut out = outnmea_rmc(sol);
            if opt.clasrefid != 0 {
                out.push_str(&outnmea_gga(sol));
            } else {
                let mut sol0 = *sol;
                sol0.refid = 0;
                out.push_str(&outnmea_gga(&sol0));
            }
            out
        }
        _ => outpos(sol, opt),
    }
}

/// compatibility wrapper for callers whose lane has no base position yet.
pub fn outsols(sol: &Sol, opt: &SolOpt) -> String {
    outsols_rb(sol, &[0.0; 3], opt)
}

const KNOT2M: f64 = 0.514444444;
static RMC_DIRP: AtomicU64 = AtomicU64::new(0);

fn deg2dms(deg: f64, ndec: i32) -> [f64; 3] {
    let sign = if deg < 0.0 { -1.0 } else { 1.0 };
    let mut a = deg.abs();
    let unit = 0.1f64.powi(ndec);
    let mut dms = [0.0; 3];
    dms[0] = a.floor();
    a = (a - dms[0]) * 60.0;
    dms[1] = a.floor();
    a = (a - dms[1]) * 60.0;
    dms[2] = ((a / unit) + 0.5).floor() * unit;
    if dms[2] >= 60.0 {
        dms[2] = 0.0;
        dms[1] += 1.0;
        if dms[1] >= 60.0 {
            dms[1] = 0.0;
            dms[0] += 1.0;
        }
    }
    dms[0] *= sign;
    dms
}

fn nmea_time(sol: &Sol) -> [f64; 6] {
    let mut time = sol.time.gpst2utc();
    if time.frac >= 0.995 {
        time.sec += 1;
        time.frac = 0.0;
    }
    time.epoch()
}

fn nmea_finish(body: String) -> String {
    let sum = body.bytes().skip(1).fold(0u8, |a, b| a ^ b);
    format!("{}*{:02X}\r\n", body, sum)
}

/// satellite status input for NMEA extended sentences — the fields upstream
/// outnmea_gsa/outnmea_gsv consume from ssat_t, indexed by sat-1. SNR is the
/// semantic L1 signal strength in dB-Hz (upstream ssat.snr[0] * SNR_UNIT).
#[derive(Clone, Copy, Debug, Default)]
pub struct NmeaSsat {
    pub vs: bool,
    pub azel: [f64; 2],
    pub snr: f64,
}

fn nmea_prn(sat: i32) -> i32 {
    let (sys, mut prn) = mrtk_nav::satpos::satsys(sat);
    match sys {
        mrtk_nav::satpos::NavSys::Sbs => prn -= 87,
        mrtk_nav::satpos::NavSys::Glo => prn += 64,
        mrtk_nav::satpos::NavSys::Qzs => prn -= 192,
        _ => {}
    }
    prn
}

/// NMEA system groups in upstream emission order: GPS+SBS, GLO, GAL, BDS, QZS, IRN
fn nmea_group(sys: mrtk_nav::satpos::NavSys) -> usize {
    use mrtk_nav::satpos::NavSys::*;
    match sys {
        Gps | Sbs => 0,
        Glo => 1,
        Gal => 2,
        Cmp => 3,
        Qzs => 4,
        Irn => 5,
    }
}

const NMEA_TID: [&str; 6] = ["GP", "GL", "GA", "GB", "GQ", "GI"];
const NMEA_SID: [i32; 6] = [1, 2, 3, 4, 5, 6];

/// output solution in the form of NMEA GSA sentences — fidelity: outnmea_gsa
pub fn outnmea_gsa(sol: &Sol, ssat: &[NmeaSsat]) -> String {
    // fidelity: nsys counts distinct systems among valid-single satellites;
    // the dop geometry uses every valid-single satellite regardless of system
    let mut mask = [false; 6];
    let mut nsys = 0;
    let mut azel = Vec::new();
    for (sat0, s) in ssat.iter().enumerate() {
        if !s.vs {
            continue;
        }
        let (sys, _) = mrtk_nav::satpos::satsys(sat0 as i32 + 1);
        let g = nmea_group(sys);
        if !mask[g] {
            nsys += 1;
        }
        mask[g] = true;
        azel.push([s.azel[0], s.azel[1]]);
    }
    let dop = mrtk_core::coord::dops(&azel, 0.0);
    let mut out = String::new();
    for (g, (gtid, gsid)) in NMEA_TID.iter().zip(NMEA_SID.iter()).enumerate() {
        let mut sats = Vec::new();
        for (sat0, s) in ssat.iter().enumerate() {
            if sats.len() >= 12 {
                break;
            }
            let (sys, _) = mrtk_nav::satpos::satsys(sat0 as i32 + 1);
            if nmea_group(sys) != g || !s.vs {
                continue;
            }
            sats.push(sat0 as i32 + 1);
        }
        if sats.is_empty() {
            continue;
        }
        let tid = if nsys > 1 { "GN" } else { gtid };
        let mut body = format!("${}GSA,A,{}", tid, if sol.stat != 0 { 3 } else { 1 });
        for j in 0..12 {
            if j < sats.len() {
                body.push_str(&format!(",{:02}", nmea_prn(sats[j])));
            } else {
                body.push(',');
            }
        }
        body.push_str(&format!(
            ",{:3.1},{:3.1},{:3.1},{}",
            dop[1], dop[2], dop[3], gsid
        ));
        out.push_str(&nmea_finish(body));
    }
    out
}

/// output solution in the form of NMEA GSV sentences — fidelity: outnmea_gsv
pub fn outnmea_gsv(_sol: &Sol, ssat: &[NmeaSsat]) -> String {
    let mut out = String::new();
    for (g, gtid) in NMEA_TID.iter().enumerate() {
        let mut sats = Vec::new();
        for (sat0, s) in ssat.iter().enumerate() {
            if sats.len() >= 36 {
                break;
            }
            let (sys, _) = mrtk_nav::satpos::satsys(sat0 as i32 + 1);
            if nmea_group(sys) != g || s.azel[1] <= 0.0 {
                continue;
            }
            sats.push(sat0 as i32 + 1);
        }
        let nsat = sats.len();
        let nmsg = nsat.div_ceil(4);
        for j in 0..nmsg {
            let mut body = format!("${}GSV,{},{},{:02}", gtid, nmsg, j + 1, nsat);
            for k in 0..4 {
                let n = j * 4 + k;
                if n < nsat {
                    let s = &ssat[(sats[n] - 1) as usize];
                    let mut az = s.azel[0].to_degrees();
                    if az < 0.0 {
                        az += 360.0;
                    }
                    let el = s.azel[1].to_degrees();
                    body.push_str(&format!(
                        ",{:02},{:02.0},{:03.0},{:02.0}",
                        nmea_prn(sats[n]),
                        el,
                        az,
                        s.snr
                    ));
                } else {
                    body.push_str(",,,,");
                }
            }
            // fidelity: trailing signal-id field is upstream's fixed ",0" (all signals)
            body.push_str(",0");
            out.push_str(&nmea_finish(body));
        }
    }
    out
}

/// output extended solution — fidelity: outsolexs gates (NMEA-only lane).
/// upstream emits GSA/GSV independent of sol.stat and never applies the
/// primary writer's stat gate here.
pub fn outsolexs(sol: &Sol, ssat: &[NmeaSsat], opt: &SolOpt) -> String {
    if opt.maxsolstd > 0.0 {
        let std = if sol.qr[0] > sol.qr[1] && sol.qr[0] > sol.qr[2] {
            sqrtv(sol.qr[0])
        } else if sol.qr[1] > sol.qr[2] {
            sqrtv(sol.qr[1])
        } else {
            sqrtv(sol.qr[2])
        };
        if std > opt.maxsolstd {
            return String::new();
        }
    }
    if opt.posf == 3 {
        if opt.nmeaintv[1] < 0.0 {
            return String::new();
        }
        let (_, tow) = sol.time.time2gpst();
        const DTTOL: f64 = 0.025;
        // fidelity: screent with empty ts/te — interval grid alignment only
        if opt.nmeaintv[1] > 0.0 && (tow + DTTOL) % opt.nmeaintv[1] > DTTOL * 2.0 {
            return String::new();
        }
        let mut out = outnmea_gsa(sol, ssat);
        out.push_str(&outnmea_gsv(sol, ssat));
        return out;
    }
    String::new()
}

/// output solution in the form of NMEA RMC sentence — fidelity: outnmea_rmc
pub fn outnmea_rmc(sol: &Sol) -> String {
    if sol.stat <= 0 {
        return nmea_finish("$GNRMC,,,,,,,,,,,,,".to_string());
    }
    let ep = nmea_time(sol);
    let pos = ecef2pos(&sol.rr[..3].try_into().unwrap());
    let enuv = ecef2enu(&pos, &sol.rr[3..6].try_into().unwrap());
    let vel = (enuv[0] * enuv[0] + enuv[1] * enuv[1] + enuv[2] * enuv[2]).sqrt();
    let dir = if vel >= 1.0 {
        let mut d = enuv[0].atan2(enuv[1]).to_degrees();
        if d < 0.0 {
            d += 360.0;
        }
        RMC_DIRP.store(d.to_bits(), Ordering::Relaxed);
        d
    } else {
        f64::from_bits(RMC_DIRP.load(Ordering::Relaxed))
    };
    let mode = if sol.stat == 3 || sol.stat == 4 {
        "D"
    } else if sol.stat == 1 || sol.stat == 2 {
        "R"
    } else if sol.stat == 6 {
        "P"
    } else {
        "A"
    };
    let dms1 = deg2dms(pos[0].abs().to_degrees(), 7);
    let dms2 = deg2dms(pos[1].abs().to_degrees(), 7);
    let body = format!(
        "$GNRMC,{:02.0}{:02.0}{:05.2},A,{:02.0}{:010.7},{},{:03.0}{:010.7},{},{:4.2},{:4.2},{:02.0}{:02.0}{:02},0.0,E,{},V",
        ep[3],
        ep[4],
        ep[5],
        dms1[0],
        dms1[1] + dms1[2] / 60.0,
        if pos[0] >= 0.0 { "N" } else { "S" },
        dms2[0],
        dms2[1] + dms2[2] / 60.0,
        if pos[1] >= 0.0 { "E" } else { "W" },
        vel / KNOT2M,
        dir,
        ep[2],
        ep[1],
        (ep[0] as i32) % 100,
        mode
    );
    nmea_finish(body)
}

/// output solution in the form of NMEA GGA sentence — fidelity: outnmea_gga
pub fn outnmea_gga(sol: &Sol) -> String {
    if sol.stat <= 0 {
        return nmea_finish("$GNGGA,,,,,,,,,,,,,,".to_string());
    }
    const NMEA_SOLQ: [i32; 10] = [0, 5, 4, 6, 1, 2, 7, 0, 0, 0];
    let mut solq = 0;
    for (i, &q) in NMEA_SOLQ.iter().take(8).enumerate() {
        if q == sol.stat {
            solq = i;
            break;
        }
    }
    let ep = nmea_time(sol);
    let pos = ecef2pos(&sol.rr[..3].try_into().unwrap());
    let h = mrtk_models::geoid::geoidh(&[pos[0], pos[1]]);
    let dms1 = deg2dms(pos[0].abs().to_degrees(), 7);
    let dms2 = deg2dms(pos[1].abs().to_degrees(), 7);
    let body = format!(
        "$GNGGA,{:02.0}{:02.0}{:05.2},{:02.0}{:010.7},{},{:03.0}{:010.7},{},{},{:02},1.0,{:.3},M,{:.3},M,{:.1},{:04}",
        ep[3],
        ep[4],
        ep[5],
        dms1[0],
        dms1[1] + dms1[2] / 60.0,
        if pos[0] >= 0.0 { "N" } else { "S" },
        dms2[0],
        dms2[1] + dms2[2] / 60.0,
        if pos[1] >= 0.0 { "E" } else { "W" },
        solq,
        sol.ns,
        pos[2] - h,
        h,
        sol.age,
        sol.refid
    );
    nmea_finish(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nmea_rmc_gga_match_direct_upstream_oracle() {
        let mut sol = Sol {
            time: mrtk_core::time::Gtime {
                sec: 1749240018,
                frac: 0.0,
            },
            rr: [
                -3961911.0755610503,
                3348999.2628501812,
                3698215.0416781060,
                0.12,
                -0.34,
                0.56,
            ],
            stat: 6,
            ns: 14,
            age: 1.2,
            refid: 452,
            ..Sol::default()
        };
        assert_eq!(
            outnmea_rmc(&sol),
            "$GNRMC,200000.00,A,3539.9789092,N,13947.5319072,E,1.29,0.00,060625,0.0,E,P,V*44\r\n"
        );
        assert_eq!(
            outnmea_gga(&sol),
            "$GNGGA,200000.00,3539.9789092,N,13947.5319072,E,3,14,1.0,30.822,M,37.540,M,1.2,0452*6D\r\n"
        );
        sol = Sol::default();
        assert_eq!(outnmea_rmc(&sol), "$GNRMC,,,,,,,,,,,,,*79\r\n");
        assert_eq!(outnmea_gga(&sol), "$GNGGA,,,,,,,,,,,,,,*48\r\n");
    }

    fn nmea_sat_fixture() -> Vec<NmeaSsat> {
        // oracle: /tmp/nmeasatprobe.c embedding upstream mrtk_sol.c (probe not
        // committed). Same sky: G03/07/15/20/25/30 spread, R05, E11 negative
        // elevation, J195. Satellite numbers use upstream internal numbering.
        let mut ssat = vec![NmeaSsat::default(); 231];
        let mut put = |sat: usize, az: f64, el: f64, snr: f64| {
            ssat[sat - 1] = NmeaSsat {
                vs: true,
                azel: [az.to_radians(), el.to_radians()],
                snr,
            };
        };
        put(3, 0.0, 60.0, 41.0);
        put(7, 28.6, 34.4, 45.6);
        put(15, 200.5, 55.2, 38.1);
        put(20, 90.0, 45.0, 39.0);
        put(25, 180.0, 50.0, 36.0);
        put(30, 270.0, 40.0, 43.0);
        put(32 + 5, 100.0, 20.0, 30.0); // R05
        put(59 + 11, 250.0, -5.0, 25.0); // E11, el<0 -> GSA yes GSV no
        put(95 + 3, 10.0, 70.0, 49.9); // J195
        ssat
    }

    #[test]
    fn nmea_gsa_matches_direct_upstream_oracle() {
        let sol = Sol {
            time: mrtk_core::time::Gtime {
                sec: 1749240000,
                frac: 0.0,
            },
            stat: 1,
            ..Sol::default()
        };
        let ssat = nmea_sat_fixture();
        assert_eq!(
            outnmea_gsa(&sol, &ssat),
            concat!(
                "$GNGSA,A,3,03,07,15,20,25,30,,,,,,,2.6,1.2,2.3,1*31\r\n",
                "$GNGSA,A,3,69,,,,,,,,,,,,2.6,1.2,2.3,2*3B\r\n",
                "$GNGSA,A,3,11,,,,,,,,,,,,2.6,1.2,2.3,3*35\r\n",
                "$GNGSA,A,3,03,,,,,,,,,,,,2.6,1.2,2.3,5*30\r\n"
            )
        );
    }

    #[test]
    fn nmea_gsv_matches_direct_upstream_oracle() {
        let sol = Sol {
            time: mrtk_core::time::Gtime {
                sec: 1749240000,
                frac: 0.0,
            },
            stat: 1,
            ..Sol::default()
        };
        let ssat = nmea_sat_fixture();
        assert_eq!(
            outnmea_gsv(&sol, &ssat),
            concat!(
                "$GPGSV,2,1,06,03,60,000,41,07,34,029,46,15,55,200,38,20,45,090,39,0*64\r\n",
                "$GPGSV,2,2,06,25,50,180,36,30,40,270,43,,,,,,,,,0*68\r\n",
                "$GLGSV,1,1,01,69,20,100,30,,,,,,,,,,,,,0*47\r\n",
                "$GQGSV,1,1,01,03,70,010,50,,,,,,,,,,,,,0*55\r\n"
            )
        );
    }

    #[test]
    fn outsolexs_gates_follow_upstream_interval_and_std_suppression() {
        let sol = Sol {
            time: mrtk_core::time::Gtime::gpst(2100, 100.0),
            stat: 1,
            qr: [4.0, 1.0, 1.0, 0.0, 0.0, 0.0],
            ..Sol::default()
        };
        let ssat = nmea_sat_fixture();
        /* non-NMEA posf emits nothing */
        let opt = SolOpt::default();
        assert!(outsolexs(&sol, &ssat, &opt).is_empty());
        /* NMEA with negative extended interval emits nothing */
        let mut opt = SolOpt {
            posf: 3,
            ..SolOpt::default()
        };
        opt.nmeaintv[1] = -1.0;
        assert!(outsolexs(&sol, &ssat, &opt).is_empty());
        /* aligned zero interval emits GSA+GSV even though stat gating belongs
        to the primary writer only */
        opt.nmeaintv[1] = 0.0;
        let out = outsolexs(&sol, &ssat, &opt);
        assert!(out.starts_with("$GNGSA"));
        assert!(out.contains("$GQGSV"));
        /* 5s interval: tow=100.0 is aligned, tow=101.0 is not */
        opt.nmeaintv[1] = 5.0;
        assert!(!outsolexs(&sol, &ssat, &opt).is_empty());
        let mut sol2 = sol;
        sol2.time = mrtk_core::time::Gtime::gpst(2100, 101.0);
        assert!(outsolexs(&sol2, &ssat, &opt).is_empty());
        /* maxsolstd suppression consumes the largest axis std-dev */
        opt.nmeaintv[1] = 0.0;
        opt.maxsolstd = 1.5;
        assert!(outsolexs(&sol, &ssat, &opt).is_empty());
        opt.maxsolstd = 2.5;
        assert!(!outsolexs(&sol, &ssat, &opt).is_empty());
    }

    #[test]
    fn outpos_tow_timeform_matches_upstream_oracle_layout() {
        /* oracle: rtkrcv_rt_dgs_clas upstream out.pos rows —
        `2446 281170.000   34.691874723  135.545733769    53.0293   5   8 ...`
        week width 4, sep, tow width 10 with timeu=3 decimals */
        let mut sol = Sol::default();
        sol.time = mrtk_core::time::Gtime::gpst(2446, 281170.0);
        sol.rr[0] = -3747516.0;
        sol.rr[1] = 3676765.0;
        sol.rr[2] = 3609853.0;
        sol.stat = 5;
        sol.ns = 8;
        let opt = SolOpt {
            timef: 0,
            ..SolOpt::default()
        };
        let line = outpos(&sol, &opt);
        assert!(
            line.starts_with("2446 281170.000 "),
            "tow row must open with week+sep+tow, got {:?}",
            &line[..24]
        );
        /* default solopt stays calendar — conservation of the legacy path */
        let cal = outsol(&sol);
        assert!(
            cal.starts_with("2026/11/25 "),
            "calendar default must be unchanged, got {:?}",
            &cal[..16]
        );
        /* week carry: tow one microsecond before the week end rolls forward */
        let mut sol2 = sol;
        sol2.time = mrtk_core::time::Gtime::gpst(2446, 604799.9999999);
        let line2 = outpos(&sol2, &opt);
        assert!(
            line2.starts_with("2447      0.000 "),
            "week-end carry must roll to the next week, got {:?}",
            &line2[..20]
        );
    }

    #[test]
    fn default_llh_header_matches_upstream_column_widths() {
        let head = solhead();
        let lines: Vec<&str> = head.split("\r\n").collect();
        assert_eq!(
            lines[1],
            "%  GPST                  latitude(deg) longitude(deg)  height(m)   Q  ns   sdn(m)   sde(m)   sdu(m)  sdne(m)  sdeu(m)  sdun(m) age(s)  ratio"
        );
    }
}
