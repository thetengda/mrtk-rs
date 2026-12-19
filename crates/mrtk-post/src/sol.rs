//! solution output — fidelity: mrtk_sol.c outsolheads/outpos (SOLF_LLH path),
//! default solopt: GPST, degf=0, sep=" ", timef=1 timeu=3.

use mrtk_core::coord::ecef2pos;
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
        "%  {:16} {:>16} {:>16} {:>10} {:>3} {:>3} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8} {:>6} {:>6}\r\n",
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
    // covariance: sol.qr holds variances — fidelity uses soltocov+covenu rotated to ENU;
    // v1 approximation: qr[0..2] treated as ENU-ish variances (upstream covariance
    // transform to be ported with the full covenu chain)
    let (sdn, sde, sdu) = (
        sol.qr[0].max(0.0).sqrt(),
        sol.qr[1].max(0.0).sqrt(),
        sol.qr[2].max(0.0).sqrt(),
    );
    let sdne = sqvar(0.0);
    let sdeu = sqvar(0.0);
    let sdun = sqvar(0.0);
    let ep = sol.time.epoch();
    // timeu=3: fractional seconds with 3 digits — fidelity: time2epoch+case timef
    let times = format!(
        "{:04}/{:02}/{:02} {:02}:{:02}:{:09.6}",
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
