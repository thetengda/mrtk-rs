//! fidelity: NTRIP server/client response classification — mrtk_stream.c
//! rspntrip_s + ntrip_chunk.h http helpers. Socket side effects (discontcp)
//! reduce to state transitions: the harness classifies buffers, no io.

pub const NTRIP_MAXRSP: usize = 32768;
pub const NTRIP_RSP_OK_SVR: &[u8] = b"OK\r\n";
pub const NTRIP_RSP_ERROR: &[u8] = b"ERROR";
pub const NTRIP_VER_1: i32 = 1;
pub const NTRIP_VER_2: i32 = 2;

/// fidelity: ntrip_t response-side state (subset — server lane)
pub struct NtripS {
    pub state: i32,
    pub ver: i32,
    pub ver_neg: i32,
    pub req_v2: i32,
    pub nb: usize,
    pub buff: Vec<u8>,
    pub mntpnt: String,
    pub saddr: String,
    /// disconnected flag — fidelity: discontcp side effect observable in tests
    pub disconnected: bool,
}

impl Default for NtripS {
    fn default() -> Self {
        NtripS {
            state: 1,
            ver: 0,
            ver_neg: 0,
            req_v2: 0,
            nb: 0,
            buff: vec![0; NTRIP_MAXRSP],
            mntpnt: String::new(),
            saddr: String::new(),
            disconnected: false,
        }
    }
}

/// fidelity: http_header_end — offset past the empty line or 0 when incomplete
pub fn http_header_end(buff: &[u8], nb: usize) -> usize {
    if nb < 4 {
        return 0;
    }
    for i in 0..=(nb - 4) {
        if buff[i] == b'\r' && buff[i + 1] == b'\n' && buff[i + 2] == b'\r' && buff[i + 3] == b'\n'
        {
            return i + 4;
        }
    }
    0
}

/// fidelity: http_status_code — three digits after the first space of an
/// HTTP/ first line, 0 when absent
pub fn http_status_code(buff: &[u8], nb: usize) -> i32 {
    if nb < 12 {
        return 0;
    }
    if &buff[..5] != b"HTTP/" {
        return 0;
    }
    for i in 5..nb {
        if buff[i] == b' ' {
            if i + 3 >= nb {
                return 0;
            }
            if buff[i + 1].is_ascii_digit()
                && buff[i + 2].is_ascii_digit()
                && buff[i + 3].is_ascii_digit()
            {
                return (buff[i + 1] - b'0') as i32 * 100
                    + (buff[i + 2] - b'0') as i32 * 10
                    + (buff[i + 3] - b'0') as i32;
            }
            return 0;
        }
    }
    0
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// fidelity: rspntrip_s — classify the caster response to a server SOURCE.
/// returns 1 when the stream is accepted (state 2), 0 otherwise.
pub fn rspntrip_s(ntrip: &mut NtripS, msg: &mut String) -> i32 {
    let buff = ntrip.buff[..ntrip.nb].to_vec();
    /* v1 ok — but only when the response is not HTTP (header text may contain
    "OK\r\n" too; the HTTP parser wins) */
    if !buff.starts_with(b"HTTP/") && contains(&buff, NTRIP_RSP_OK_SVR) {
        let pos = buff
            .windows(NTRIP_RSP_OK_SVR.len())
            .position(|w| w == NTRIP_RSP_OK_SVR)
            .unwrap()
            + NTRIP_RSP_OK_SVR.len();
        let rest = ntrip.nb - pos;
        ntrip.buff.copy_within(pos..ntrip.nb, 0);
        ntrip.nb = rest;
        ntrip.state = 2;
        ntrip.ver_neg = NTRIP_VER_1;
        *msg = format!("{}/{}", ntrip.saddr, ntrip.mntpnt);
        return 1;
    }
    /* HTTP/1.1 response (NTRIP v2 caster) */
    let body_off = http_header_end(&ntrip.buff, ntrip.nb);
    if body_off > 0 {
        let status = http_status_code(&ntrip.buff, ntrip.nb);
        if status == 200 {
            /* chunked output only if the request advertised it: a v1 SOURCE
            answered with an HTTP status line stays v1 (raw body) */
            ntrip.state = 2;
            ntrip.ver_neg = if ntrip.req_v2 != 0 {
                NTRIP_VER_2
            } else {
                NTRIP_VER_1
            };
            ntrip.nb -= body_off;
            if ntrip.nb > 0 {
                ntrip.buff.copy_within(body_off..body_off + ntrip.nb, 0);
            }
            *msg = format!("{}/{}", ntrip.saddr, ntrip.mntpnt);
            return 1;
        }
        /* HTTP error response */
        *msg = String::from_utf8_lossy(&ntrip.buff[..ntrip.nb]).into_owned();
        ntrip.nb = 0;
        ntrip.buff[0] = 0;
        ntrip.state = 0;
        ntrip.disconnected = true;
        return 0;
    }
    if contains(&buff, NTRIP_RSP_ERROR) {
        /* v1 error */
        *msg = String::from_utf8_lossy(&ntrip.buff[..ntrip.nb.min(128)]).into_owned();
        ntrip.nb = 0;
        ntrip.buff[0] = 0;
        ntrip.state = 0;
        ntrip.disconnected = true;
    } else if ntrip.nb >= NTRIP_MAXRSP {
        /* buffer overflow */
        *msg = "response overflow".into();
        ntrip.nb = 0;
        ntrip.buff[0] = 0;
        ntrip.state = 0;
        ntrip.disconnected = true;
    }
    0
}
