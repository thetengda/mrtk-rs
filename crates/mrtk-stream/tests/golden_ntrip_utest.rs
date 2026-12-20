//! fidelity: utest_ntrip_server_response.c — caster response classification

use mrtk_stream::ntrip::{rspntrip_s, NtripS, NTRIP_VER_1, NTRIP_VER_2};

fn check(response: &str, req_v2: i32, accepted: i32, version: i32, state: i32) {
    let mut ntrip = NtripS::default();
    ntrip.state = 1;
    ntrip.ver = 0; /* NTRIP_VER_AUTO */
    ntrip.req_v2 = req_v2;
    ntrip.nb = response.len();
    ntrip.buff[..ntrip.nb].copy_from_slice(response.as_bytes());
    let mut msg = String::new();
    let ret = rspntrip_s(&mut ntrip, &mut msg);
    let ok = ret == accepted
        && (accepted == 0 || ntrip.ver_neg == version)
        && ntrip.state == state
        && (state != 1 || ntrip.nb == response.len())
        && (state != 0 || ntrip.nb == 0);
    assert!(
        ok,
        "classification of {:?}: ret={} ver_neg={} state={} nb={}",
        response, ret, ntrip.ver_neg, ntrip.state, ntrip.nb
    );
}

#[test]
fn golden_ntrip_server_response() {
    check("OK\r\n", 1, 1, NTRIP_VER_1, 2);
    check("ICY 200 OK\r\n", 1, 1, NTRIP_VER_1, 2);
    check(
        "HTTP/1.1 200 OK\r\nServer: fixture\r\n\r\n",
        1,
        1,
        NTRIP_VER_2,
        2,
    );
    /* incomplete HTTP headers: keep waiting, do not disconnect */
    check("HTTP/1.1 200 OK\r\n", 1, 0, 0, 1);
    check(
        "HTTP/1.1 200 Success\r\nX-Test: OK\r\n\r\n",
        1,
        1,
        NTRIP_VER_2,
        2,
    );
    /* HTTP error: disconnect */
    check("HTTP/1.1 401 Not OK\r\n\r\n", 1, 0, 0, 0);
    /* v1 SOURCE answered with an HTTP status line: no chunked output */
    check("HTTP/1.1 200 OK\r\n\r\n", 0, 1, NTRIP_VER_1, 2);
}
