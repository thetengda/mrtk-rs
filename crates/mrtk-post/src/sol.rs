//! solution output — fidelity: mrtk_sol.c outsolheads/outpos (SOLF_LLH path),
//! default solopt: GPST, degf=0, sep=" ", timef=1 timeu=3.

use mrtk_core::coord::{covenu, ecef2pos};
use mrtk_core::time::Gtime;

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

#[cfg(test)]
mod tests {
    use super::*;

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
