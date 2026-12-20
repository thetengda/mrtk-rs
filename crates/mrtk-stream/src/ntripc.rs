//! fidelity: rsp_ntripc — NTRIP client request classification (server-side
//! client lane, mrtk_stream.c). Socket sends and disconnects reduce to state;
//! the level-2 trace text is the tested output and never carries credentials.

/// fidelity: ntripc connection state (subset)
pub struct NtripcCon {
    pub nb: usize,
    pub buff: Vec<u8>,
}

/// fidelity: ntripc_t request-side state (subset)
pub struct Ntripc {
    pub mntpnt: String,
    pub user: String,
    pub passwd: String,
    pub con: Vec<NtripcCon>,
    /// disconnect flags per connection — fidelity: discon_ntripc observable
    pub disconnected: Vec<bool>,
    /// responses that would go to the socket (source table / error responses)
    pub sent: Vec<String>,
}

impl Ntripc {
    pub fn new(mntpnt: &str) -> Self {
        Ntripc {
            mntpnt: mntpnt.into(),
            user: String::new(),
            passwd: String::new(),
            con: vec![NtripcCon {
                nb: 0,
                buff: vec![0; 32768],
            }],
            disconnected: vec![false],
            sent: Vec::new(),
        }
    }
}

/// sscanf("GET %255s %255s") semantics: whitespace-delimited tokens truncated
/// to 255 chars; a url longer than 255 continues into proto
fn sscanf_get(p: &[u8]) -> Option<(String, String)> {
    /* fidelity: sscanf("GET %255s %255s") — each conversion skips leading
    whitespace then reads at most 255 non-whitespace chars; a token longer
    than 255 is CUT MID-TOKEN and its remainder satisfies the next
    conversion (the long-url case lands the tail in proto) */
    let s = String::from_utf8_lossy(p);
    let s = s.strip_prefix("GET")?;
    let bytes = s.as_bytes();
    let mut pos = 0;
    let mut read_tok = |pos: &mut usize| -> Option<String> {
        while *pos < bytes.len() && bytes[*pos].is_ascii_whitespace() {
            *pos += 1;
        }
        let start = *pos;
        let mut end = start;
        while end < bytes.len() && !bytes[end].is_ascii_whitespace() && end - start < 255 {
            end += 1;
        }
        if end == start {
            return None;
        }
        *pos = end;
        Some(String::from_utf8_lossy(&bytes[start..end]).into_owned())
    };
    let url = read_tok(&mut pos)?;
    let proto = read_tok(&mut pos).unwrap_or_default();
    Some((url, proto))
}

fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// fidelity: rsp_ntripc — trace lines are appended to `trace` (level 2 only,
/// matching the harness sink); never include the request buffer contents.
pub fn rsp_ntripc(ntripc: &mut Ntripc, i: usize, trace: &mut String) {
    let nb = ntripc.con[i].nb;
    if nb >= 32768 - 1 {
        trace.push_str("rsp_ntripc: request buffer overflow\n");
        ntripc.disconnected[i] = true;
        return;
    }
    let buff = ntripc.con[i].buff[..nb].to_vec();
    /* test GET and User-Agent */
    let get_ok = find_sub(&buff, b"GET").and_then(|p| {
        let q = find_sub(&buff[p..], b"\r\n").map(|x| x + p)?;
        let q2 = find_sub(&buff[q..], b"User-Agent:").map(|x| x + q)?;
        find_sub(&buff[q2..], b"\r\n").map(|x| x + q2)
    });
    if get_ok.is_none() {
        trace.push_str("rsp_ntripc: NTRIP request error\n");
        ntripc.disconnected[i] = true;
        return;
    }
    /* test protocol */
    let getpos = find_sub(&buff, b"GET").unwrap();
    let (url, proto) = match sscanf_get(&buff[getpos..]) {
        Some((u, pr)) if pr == "HTTP/1.0" || pr == "HTTP/1.1" => (u, pr),
        _ => {
            /* A URL longer than url[] continues into proto, with any query */
            trace.push_str("rsp_ntripc: NTRIP request error: no HTTP/1.0 or HTTP/1.1\n");
            ntripc.disconnected[i] = true;
            return;
        }
    };
    /* NTRIP version (clamp to 1 or 2) */
    let mut ver = 1;
    if let Some(p) = find_sub(&buff, b"Ntrip-Version:") {
        let s = String::from_utf8_lossy(&buff[p + 14..]);
        if let Some(v) = s
            .trim_start()
            .strip_prefix("Ntrip/")
            .and_then(|r| r.chars().next())
            .and_then(|c| c.to_digit(10))
        {
            ver = v as i32;
        }
        if !(1..=2).contains(&ver) {
            ver = 1;
        }
    }
    /* mountpoint: after the first '/' of the url */
    let mntpnt = match url.find('/') {
        Some(p) => url[p + 1..].to_string(),
        None => String::new(),
    };
    /* source table request */
    if mntpnt.is_empty() {
        ntripc.sent.push(format!("srctbl ver{ver}"));
        ntripc.disconnected[i] = true;
        return;
    }
    /* test mountpoint */
    if mntpnt != ntripc.mntpnt {
        ntripc.sent.push(format!("rsp err 404 ver{ver}"));
        ntripc.disconnected[i] = true;
        /* The request text may carry a client's credentials; the trace must not. */
        trace.push_str("rsp_ntripc: no mountpoint\n");
        return;
    }
    /* authentication lane deferred with the caster server subsystem */
    let _ = (&ntripc.user, &ntripc.passwd);
}
