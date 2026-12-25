//! fidelity: synthetic positive SkyTraq stream — measurement epoch + legacy
//! raw + extended rawx measurements exact-match the upstream b9bf oracle.
//! ACK/NACK and GLOE framing are present in the stream but return no event.

use mrtk_core::time::Gtime;
use mrtk_rcv::sbf::Raw;
use mrtk_rcv::stq::input_stq;
use mrtk_rtcm::msm::SNR_UNIT;

fn c_e15(v: f64) -> String {
    let s = format!("{v:.15e}");
    let (mantissa, exp) = s.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    format!(
        "{}e{}{:02}",
        mantissa,
        if exp < 0 { "-" } else { "+" },
        exp.abs()
    )
}

fn gpst(t: Gtime) -> f64 {
    t.sec as f64 + t.frac
}

#[test]
fn stq_positive_raw_and_rawx_match_b9bf_oracle() {
    let bytes = std::fs::read(format!(
        "{}/tests/data/stq_positive.bin",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let oracle = std::fs::read_to_string(format!(
        "{}/tests/data/stq_positive_b9bf_oracle.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut raw = Raw::default();
    let mut lines = String::new();
    for (i, &byte) in bytes.iter().enumerate() {
        let bc = i + 1;
        let ret = input_stq(&mut raw, byte);
        if ret == 1 {
            lines.push_str(&format!(
                "bc={bc} ret=1 time={:.12} n={}",
                raw.time.tow(),
                raw.obs.n
            ));
            for d in raw.obs.data.iter().take(raw.obs.n) {
                lines.push_str(&format!(
                    " sat={} code={} P={} L={} D={} SNR={} LLI={}",
                    d.sat,
                    d.code[0],
                    c_e15(d.p[0]),
                    c_e15(d.l[0]),
                    c_e15(d.d[0]),
                    c_e15(d.snr[0] as f64 * SNR_UNIT),
                    d.lli[0]
                ));
            }
            lines.push('\n');
        } else if ret == 2 && (33..=59).contains(&raw.ephsat) {
            let g = raw.nav_geph[(raw.ephsat - 33) as usize];
            lines.push_str(&format!(
                "bc={bc} ret=2 Geph sat={} iode={} frq={} svh={} age={} toe={:.12} tof={:.12} pos={} {} {} vel={} {} {} acc={} {} {} gamn={} taun={}\n",
                g.sat,
                g.iode,
                g.frq,
                g.svh,
                g.age,
                gpst(g.toe),
                gpst(g.tof),
                c_e15(g.pos[0]),
                c_e15(g.pos[1]),
                c_e15(g.pos[2]),
                c_e15(g.vel[0]),
                c_e15(g.vel[1]),
                c_e15(g.vel[2]),
                c_e15(g.acc[0]),
                c_e15(g.acc[1]),
                c_e15(g.acc[2]),
                c_e15(g.gamn),
                c_e15(g.taun)
            ));
        } else if ret == 2 {
            let e = raw.nav_eph[(raw.ephsat - 1) as usize];
            lines.push_str(&format!(
                "bc={bc} ret=2 Eph sat={} set={} iode={} iodc={} svh={} sva={} week={} toe={:.12} toc={:.12} ttr={:.12} A={:.12} e={} i0={} OMG0={} omg={} M0={} deln={} OMGd={} idot={} crc={} crs={} cuc={} cus={} cic={} cis={} af0={} af1={} af2={} tgd0={} tgd1={} flag={} code={} fit={:.1} type={}\n",
                e.sat,
                raw.ephset,
                e.iode,
                e.iodc,
                e.svh,
                e.sva,
                e.week,
                gpst(e.toe),
                gpst(e.toc),
                gpst(e.ttr),
                e.a,
                c_e15(e.e),
                c_e15(e.i0),
                c_e15(e.omg0),
                c_e15(e.omg),
                c_e15(e.m0),
                c_e15(e.deln),
                c_e15(e.omgd),
                c_e15(e.idot),
                c_e15(e.crc),
                c_e15(e.crs),
                c_e15(e.cuc),
                c_e15(e.cus),
                c_e15(e.cic),
                c_e15(e.cis),
                c_e15(e.f0),
                c_e15(e.f1),
                c_e15(e.f2),
                c_e15(e.tgd[0]),
                c_e15(e.tgd[1]),
                e.flag,
                e.code,
                e.fit,
                e.type_
            ));
        } else if ret == 9 {
            lines.push_str(&format!("bc={bc} ret=9 ion="));
            for (i, v) in raw.ion_gps.iter().enumerate() {
                if i != 0 {
                    lines.push(' ');
                }
                lines.push_str(&c_e15(*v));
            }
            lines.push_str(" utc=");
            for (i, v) in raw.utc_gps.iter().enumerate() {
                if i != 0 {
                    lines.push(' ');
                }
                lines.push_str(&c_e15(*v));
            }
            lines.push('\n');
        } else if ret != 0 {
            lines.push_str(&format!("bc={bc} ret={ret}\n"));
        }
    }
    assert_eq!(lines, oracle);
}
