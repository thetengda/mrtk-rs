//! fidelity: src/stream/mrtk_stream.c core — stream_t counters and FTP/HTTP
//! path decoding. Network thread machinery lands with the consumers that need it.

pub const STR_FTP: i32 = 11;
pub const STR_HTTP: i32 = 12;
pub const STR_MODE_R: i32 = 1;

/// fidelity: ftp_t — FTP/HTTP download control state
pub struct Ftp {
    pub state: i32,
    pub user: String,
    pub passwd: String,
    pub addr: String,
    pub file: String,
    pub topts: [i32; 4],
}

/// fidelity: stream_t (counter/path subset — port object is a trait object
/// keyed by stream type as the consumers are ported)
pub struct Stream {
    pub type_: i32,
    pub mode: i32,
    pub state: i32,
    pub inb: u64,
    pub inr: i32,
    pub outb: u64,
    pub outr: i32,
    pub path: String,
    pub msg: String,
    pub ftp: Option<Box<Ftp>>,
}

impl Default for Stream {
    fn default() -> Self {
        Stream {
            type_: 0,
            mode: 0,
            state: 0,
            inb: 0,
            inr: 0,
            outb: 0,
            outr: 0,
            path: String::new(),
            msg: String::new(),
            ftp: None,
        }
    }
}

/// fidelity: strinit
pub fn strinit(s: &mut Stream) {
    *s = Stream::default();
}

/// fidelity: strsum — byte counters beyond 2^32 returned exactly (#368), rates int
pub fn strsum(s: &Stream) -> (u64, i32, u64, i32) {
    (s.inb, s.inr, s.outb, s.outr)
}

/// fidelity: decodeftppath — user[:passwd]@addr/file[::T=t0,tint,toff,retry];
/// passwordless and credential-free forms must not fail
pub fn decodeftppath(path: &str) -> (String, String, String, String, [i32; 4]) {
    let mut topts = [0, 3600, 0, 0];
    let mut buff = path.to_string();
    let mut file = String::new();
    if let Some(slash) = buff.find('/') {
        let rest = buff[slash + 1..].to_string();
        if let Some(dc) = rest.find("::") {
            let optstr = &rest[dc + 2..];
            if let Some(stripped) = optstr.strip_prefix('T') {
                let stripped = stripped.strip_prefix('=').unwrap_or(stripped);
                for (i, part) in stripped.split(',').enumerate().take(4) {
                    if let Ok(v) = part.trim().parse::<i32>() {
                        topts[i] = v;
                    }
                }
            }
            file = rest[..dc].to_string();
        } else {
            file = rest;
        }
        buff.truncate(slash);
    }
    let mut user = String::new();
    let mut passwd = String::new();
    let addr;
    if let Some(at) = buff.rfind('@') {
        addr = buff[at + 1..].to_string();
        let creds = buff[..at].to_string();
        if let Some(colon) = creds.find(':') {
            user = creds[..colon].to_string();
            passwd = creds[colon + 1..].to_string();
        } else {
            user = creds;
        }
    } else {
        addr = buff;
    }
    (addr, file, user, passwd, topts)
}

/// fidelity: stropen for STR_FTP/STR_HTTP — the upstream open parses the path
/// and returns success immediately (the download runs on its own thread);
/// the connection machinery lands with its consumers
pub fn stropen(s: &mut Stream, type_: i32, mode: i32, path: &str) -> bool {
    s.type_ = type_;
    s.mode = mode;
    s.path = path.to_string();
    s.inb = 0;
    s.inr = 0;
    s.outb = 0;
    s.outr = 0;
    s.msg.clear();
    match type_ {
        STR_FTP | STR_HTTP => {
            let (addr, file, user, passwd, topts) = decodeftppath(path);
            if addr.is_empty() {
                s.state = -1;
                return false;
            }
            s.ftp = Some(Box::new(Ftp {
                state: 0,
                user,
                passwd,
                addr,
                file,
                topts,
            }));
            s.state = 1;
            true
        }
        _ => {
            s.state = 0;
            true
        }
    }
}

/// fidelity: strclose
pub fn strclose(s: &mut Stream) {
    s.ftp = None;
    s.state = 0;
}
