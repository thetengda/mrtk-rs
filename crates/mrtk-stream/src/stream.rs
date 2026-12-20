//! fidelity: src/stream/mrtk_stream.c core — stream_t counters and FTP/HTTP
//! path decoding. Network thread machinery lands with the consumers that need it.

pub const STR_SERIAL: i32 = 1;
pub const STR_FILE: i32 = 2;
pub const STR_FTP: i32 = 11;
pub const STR_HTTP: i32 = 12;
pub const STR_MODE_R: i32 = 1;
pub const STR_MODE_W: i32 = 2;
pub const STR_MODE_RW: i32 = 3;

/// fidelity: TINTACT — active-state expiry window (ms)
pub const TINTACT: u64 = 2000;

/// fidelity: tickget — milliseconds since process start (monotonic)
pub fn tickget() -> u64 {
    use std::sync::OnceLock;
    static T0: OnceLock<std::time::Instant> = OnceLock::new();
    let t0 = T0.get_or_init(std::time::Instant::now);
    t0.elapsed().as_millis() as u64
}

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
#[derive(Default)]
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
    pub serial: Option<Box<crate::serial::Serial>>,
    /// fidelity: file_t — open file handle of STR_FILE streams
    pub fp: Option<std::fs::File>,
    pub tact: u64,
    pub tick_i: u64,
    pub tick_o: u64,
    pub inbt: u64,
    pub outbt: u64,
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
        STR_SERIAL => match crate::serial::openserial(path, mode, &mut s.msg) {
            Some(ser) => {
                s.serial = Some(ser);
                s.state = 1;
                s.tact = 0;
                true
            }
            None => {
                s.state = -1;
                false
            }
        },
        STR_FILE => {
            /* fidelity: openfile — read needs an existing file; write creates
            (fails through a non-directory parent, e.g. regular-file/sub) */
            let r = if mode & STR_MODE_R != 0 {
                std::fs::File::open(path)
            } else {
                std::fs::File::create(path)
            };
            match r {
                Ok(f) => {
                    s.fp = Some(f);
                    s.state = 1;
                    true
                }
                Err(_) => {
                    s.state = -1;
                    false
                }
            }
        }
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
    if let Some(ser) = s.serial.take() {
        crate::serial::closeserial(ser);
    }
    s.ftp = None;
    s.fp = None;
    s.state = 0;
}

/// fidelity: strwrite — counters beyond 2^32 exact; rate averaged over 1 s
pub fn strwrite(s: &mut Stream, buff: &[u8]) -> i32 {
    if s.mode & STR_MODE_W == 0 {
        return 0;
    }
    let tick = tickget();
    let ns = match s.type_ {
        STR_SERIAL => match s.serial.as_mut() {
            Some(ser) => crate::serial::writeserial(ser, buff),
            None => return 0,
        },
        _ => return 0,
    };
    if ns > 0 {
        s.outb += ns as u64;
        s.tact = tick;
    }
    let tt = tick - s.tick_o;
    if tt > 1000 {
        s.outr = (((s.outb - s.outbt) * 8) as f64 / (tt as f64 * 0.001)) as i32;
        s.tick_o = tick;
        s.outbt = s.outb;
    }
    ns
}

/// fidelity: strread
pub fn strread(s: &mut Stream, buff: &mut [u8]) -> i32 {
    if s.mode & STR_MODE_R == 0 {
        return 0;
    }
    let tick = tickget();
    let nr = match s.type_ {
        STR_SERIAL => match s.serial.as_ref() {
            Some(ser) => crate::serial::readserial(ser, buff),
            None => return 0,
        },
        _ => return 0,
    };
    if nr > 0 {
        s.inb += nr as u64;
        s.tact = tick;
    }
    let tt = tick - s.tick_i;
    if tt >= 1000 {
        s.inr = (((s.inb - s.inbt) * 8) as f64 / (tt as f64 * 0.001)) as i32;
        s.tick_i = tick;
        s.inbt = s.inb;
    }
    nr
}

/// fidelity: strstat — 3 = connected and active within TINTACT
pub fn strstat(s: &Stream, msg: Option<&mut String>) -> i32 {
    if let Some(m) = msg {
        *m = s.msg.clone();
    }
    if s.type_ == 0 {
        return s.state;
    }
    let mut state = match s.type_ {
        STR_SERIAL => match s.serial.as_ref() {
            Some(ser) => crate::serial::stateserial(ser),
            None => return s.state,
        },
        _ => 0,
    };
    if state == 2 && tickget() - s.tact <= TINTACT {
        state = 3;
    }
    state
}
