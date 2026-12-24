//! solution output — fidelity: mrtk_sol.c outsolheads/outpos (SOLF_LLH path),
//! default solopt: GPST, degf=0, sep=" ", timef=1 timeu=3.

use mrtk_core::coord::{covenu, ecef2enu, ecef2pos};
use mrtk_core::time::Gtime;
use mrtk_opt::SolOpt;
use std::sync::atomic::{AtomicU64, Ordering};

/// one solution — the fields the LLH writer needs (fidelity: sol_t subset)
#[derive(Clone, Copy, Debug, Default)]
pub struct Sol {
    pub time: Gtime,
    pub rr: [f64; 6],
    pub qr: [f64; 6],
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

/// solution file header — fidelity: outsolheads LLH/GPST/degf=0 branch
pub fn solhead() -> String {
    let mut s = String::new();
    s.push_str("% (lat/lon/height=WGS84/ellipsoidal,Q=1:fix,2:float,3:sbas,4:dgps,5:single,6:ppp,ns=# of satellites)\r\n");
    s.push_str(&format!(
        "%  {:<20} {:>14} {:>14} {:>10} {:>3} {:>3} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8} {:>6} {:>6}\r\n",
        "GPST",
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
        "ratio"
    ));
    s
}

/// one solution body line — fidelity: outpos LLH/degf=0 branch
pub fn outsol(sol: &Sol) -> String {
    let pos = ecef2pos(&sol.rr[0..3].try_into().unwrap());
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
    // fidelity: time2str(...,timeu=3), including the rounding carry when the
    // fractional second would print as the next integer second
    let mut t = sol.time;
    if 1.0 - t.frac < 0.0005 {
        t.sec += 1;
        t.frac = 0.0;
    }
    let ep = t.epoch();
    let times = format!(
        "{:04}/{:02}/{:02} {:02}:{:02}:{:06.3}",
        ep[0] as i32, ep[1] as i32, ep[2] as i32, ep[3] as i32, ep[4] as i32, ep[5]
    );
    format!(
        "{} {:14.9} {:14.9} {:10.4} {:3} {:3} {:8.4} {:8.4} {:8.4} {:8.4} {:8.4} {:8.4} {:6.2} {:6.1}\r\n",
        times,
        pos[0].to_degrees(),
        pos[1].to_degrees(),
        pos[2],
        sol.stat,
        sol.ns,
        sdn,
        sde,
        sdu,
        sdne,
        sdeu,
        sdun,
        sol.age,
        sol.ratio
    )
}

/// solution body dispatcher — fidelity: outsols for the implemented LLH and
/// NMEA primary-sentence lanes. XYZ/ENU and extended GSA/GSV/stat output are
/// documented later output-format lanes rather than silently approximated here.
pub fn outsols(sol: &Sol, opt: &SolOpt) -> String {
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
    if sol.stat <= 0 {
        return String::new();
    }
    if opt.posf == 3 {
        let mut out = outnmea_rmc(sol);
        if opt.clasrefid != 0 {
            out.push_str(&outnmea_gga(sol));
        } else {
            let mut sol0 = *sol;
            sol0.refid = 0;
            out.push_str(&outnmea_gga(&sol0));
        }
        out
    } else {
        outsol(sol)
    }
}

/// output headers dispatcher — fidelity: outsolheads suppression for NMEA/stat
pub fn outsolheads(opt: &SolOpt) -> String {
    if opt.posf == 3 || opt.posf == 4 {
        String::new()
    } else {
        solhead()
    }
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
