//! fidelity: src/stream/mrtk_stream.c core — stream_t counters and FTP/HTTP
//! path decoding. Network thread machinery lands with the consumers that need it.

pub const STR_NONE: i32 = 0;
pub const STR_SERIAL: i32 = 1;
pub const STR_FILE: i32 = 2;
pub const STR_TCPSVR: i32 = 3;
pub const STR_TCPCLI: i32 = 4;
pub const STR_NTRIPSVR: i32 = 5;
pub const STR_NTRIPCLI: i32 = 6;
pub const STR_FTP: i32 = 7;
pub const STR_HTTP: i32 = 8;
pub const STR_NTRIPCAS: i32 = 9;
pub const STR_UDPSVR: i32 = 10;
pub const STR_UDPCLI: i32 = 11;
pub const STR_MEMBUF: i32 = 12;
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

pub const TIMETAGH_LEN: usize = 64;
static TICK_MASTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// fidelity: file_t replay state — time-tag paced file streams. Path keyword
/// expansion and swap-file rotation are application-layer deferrals; the
/// real-time replay semantics used by rtkrcv tests are complete here.
pub struct FilePort {
    pub file: std::fs::File,
    pub tag: Option<std::fs::File>,
    pub timetag: bool,
    pub repmode: i32,
    pub offset: i32,
    pub size_fpos: usize,
    pub time: mrtk_core::time::Gtime,
    pub wtime: mrtk_core::time::Gtime,
    pub tick: u32,
    pub tick_f: u32,
    pub tick_n: u32,
    pub fpos_n: u64,
    pub start: f64,
    pub speed: f64,
}

#[derive(Clone, Copy, Default)]
struct FileOpts {
    timetag: bool,
    start: f64,
    speed: f64,
    swapintv: f64,
    size_fpos: usize,
}

/// fidelity: openfile path options — filepath[::T[::+start][::xspeed]
/// [::S=swapintv][::P={4|8}]]
fn decode_file_path(path: &str) -> (String, FileOpts) {
    let mut opt = FileOpts {
        speed: 1.0,
        size_fpos: 4,
        ..FileOpts::default()
    };
    let Some(first) = path.find("::") else {
        return (path.to_string(), opt);
    };
    let openpath = path[..first].to_string();
    let mut rest = &path[first..];
    while let Some(stripped) = rest.strip_prefix("::") {
        let end = stripped.find("::").unwrap_or(stripped.len());
        let item = &stripped[..end];
        if item.starts_with('T') {
            opt.timetag = true;
        } else if let Some(v) = item.strip_prefix('+') {
            opt.start = v.parse().unwrap_or(0.0);
        } else if let Some(v) = item.strip_prefix('x') {
            opt.speed = v.parse().unwrap_or(1.0);
        } else if let Some(v) = item.strip_prefix("S=") {
            opt.swapintv = v.parse().unwrap_or(0.0);
        } else if let Some(v) = item.strip_prefix("P=") {
            opt.size_fpos = v.parse().unwrap_or(4);
        }
        rest = &stripped[end..];
    }
    if opt.start <= 0.0 {
        opt.start = 0.0;
    }
    if opt.swapintv <= 0.0 {
        opt.swapintv = 0.0;
    }
    if opt.size_fpos != 8 {
        opt.size_fpos = 4;
    }
    (openpath, opt)
}

fn read_exact_or_end(tag: &mut std::fs::File, buf: &mut [u8]) -> bool {
    use std::io::Read;
    tag.read_exact(buf).is_ok()
}

fn timeget_gpst() -> mrtk_core::time::Gtime {
    mrtk_core::time::timeget().utc2gpst()
}

/// fidelity: openfile_ time-tag header handling. The GPST calendar fields are
/// preserved for consumers, but replay ordering depends only on tick records.
fn open_file_port(path: &str, mode: i32, msg: &mut String) -> Option<FilePort> {
    use std::io::{Read, Seek, SeekFrom, Write};
    let (openpath, opt) = decode_file_path(path);
    let mut file = if mode & STR_MODE_R != 0 {
        std::fs::File::open(&openpath)
    } else {
        if let Some(parent) = std::path::Path::new(&openpath).parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        std::fs::File::create(&openpath)
    }
    .ok()?;

    let tick = tickget() as u32;
    let mut tick_f = tick;
    let mut time = timeget_gpst();
    let mut tag = None;
    if opt.timetag {
        let tagpath = format!("{openpath}.tag");
        if mode & STR_MODE_R != 0 {
            let mut tg = match std::fs::File::open(&tagpath) {
                Ok(tg) => tg,
                Err(_) => {
                    *msg = format!("tag open error: {tagpath}");
                    return None;
                }
            };
            let mut head = [0u8; TIMETAGH_LEN];
            let mut time_time = [0u8; 4];
            let mut time_sec = [0u8; 8];
            if tg.read_exact(&mut head).is_ok()
                && tg.read_exact(&mut time_time).is_ok()
                && tg.read_exact(&mut time_sec).is_ok()
            {
                tick_f =
                    u32::from_le_bytes(head[TIMETAGH_LEN - 4..TIMETAGH_LEN].try_into().unwrap());
                time = mrtk_core::time::Gtime {
                    sec: u32::from_le_bytes(time_time) as i64,
                    frac: f64::from_le_bytes(time_sec),
                };
            } else {
                tick_f = 0;
                let _ = tg.seek(SeekFrom::Start(TIMETAGH_LEN as u64 + 12));
            }
            /* fidelity: replay files reset the process-global UTC clock to the
            original capture time so consumers timestamp decoded data in the
            replayed time frame */
            mrtk_core::time::timeset(time.gpst2utc());
            tag = Some(tg);
        } else {
            let mut tg = match std::fs::File::create(&tagpath) {
                Ok(tg) => tg,
                Err(_) => {
                    *msg = format!("tag open error: {tagpath}");
                    return None;
                }
            };
            let mut head = [0u8; TIMETAGH_LEN];
            let label = b"TIMETAG mrtk-rs";
            head[..label.len()].copy_from_slice(label);
            head[TIMETAGH_LEN - 4..TIMETAGH_LEN].copy_from_slice(&tick_f.to_le_bytes());
            if tg.write_all(&head).is_err() {
                *msg = format!("tag write error: {tagpath}");
                return None;
            }
            let gpst = time;
            if tg
                .write_all(&(gpst.sec as u32).to_le_bytes())
                .and_then(|_| tg.write_all(&gpst.frac.to_le_bytes()))
                .is_err()
            {
                *msg = format!("tag write error: {tagpath}");
                return None;
            }
            tag = Some(tg);
        }
    } else if mode & STR_MODE_W != 0 && mode & STR_MODE_R == 0 {
        let _ = std::fs::remove_file(format!("{openpath}.tag"));
    }
    let _ = file.flush();
    Some(FilePort {
        file,
        tag,
        timetag: opt.timetag,
        repmode: 0,
        offset: 0,
        size_fpos: opt.size_fpos,
        time,
        wtime: time,
        tick,
        tick_f,
        tick_n: 0,
        fpos_n: 0,
        start: opt.start,
        speed: opt.speed,
    })
}

/// fidelity: readfile — time tags delimit the next write burst; reads are
/// nonblocking and stop at the first not-yet-due boundary
fn readfile(port: &mut FilePort, buff: &mut [u8], msg: &mut String) -> i32 {
    use std::io::{Read, Seek, SeekFrom};
    let mut nmax = buff.len() as u64;
    if port.tag.is_some() {
        let t = if port.repmode != 0 {
            TICK_MASTER
                .load(std::sync::atomic::Ordering::SeqCst)
                .wrapping_add(port.offset as u32)
        } else {
            let elapsed = (tickget() as u32).wrapping_sub(port.tick) as f64 * port.speed
                + port.start * 1000.0;
            let t = elapsed as u32;
            TICK_MASTER.store(t, std::sync::atomic::Ordering::SeqCst);
            t
        };
        while (port.tick_n.wrapping_sub(t) as i32) <= 0 {
            let mut tb = [0u8; 4];
            let mut fb = [0u8; 8];
            let Some(tag) = port.tag.as_mut() else { break };
            if !read_exact_or_end(tag, &mut tb)
                || !read_exact_or_end(tag, &mut fb[..port.size_fpos])
            {
                port.tick_n = u32::MAX;
                let pos = port.file.stream_position().unwrap_or(0);
                port.fpos_n = port.file.seek(SeekFrom::End(0)).unwrap_or(0);
                let _ = port.file.seek(SeekFrom::Start(pos));
                break;
            }
            port.tick_n = u32::from_le_bytes(tb);
            port.fpos_n = if port.size_fpos == 4 {
                u32::from_le_bytes(fb[..4].try_into().unwrap()) as u64
            } else {
                u64::from_le_bytes(fb)
            };
        }
        if port.tick_n == u32::MAX {
            *msg = "end".to_string();
        } else {
            *msg = format!("T{:+.1}s", t as f64 * 0.001);
            port.wtime = port.time.timeadd(t as i32 as f64 * 0.001);
            mrtk_core::time::timeset(
                port.time
                    .gpst2utc()
                    .timeadd(port.tick_n as i32 as f64 * 0.001),
            );
        }
        let pos = port.file.stream_position().unwrap_or(0);
        nmax = nmax.min(port.fpos_n.saturating_sub(pos));
    }
    if nmax == 0 {
        return 0;
    }
    let n = nmax.min(buff.len() as u64) as usize;
    match port.file.read(&mut buff[..n]) {
        Ok(nr) => nr as i32,
        Err(_) => 0,
    }
}

/// fidelity: writefile — bytes are flushed immediately and each write burst
/// appends a (tick,file-position) record when time tagging is enabled
fn writefile(port: &mut FilePort, buff: &[u8]) -> i32 {
    use std::io::{Seek, Write};
    if port.file.write_all(buff).is_err() {
        return 0;
    }
    let _ = port.file.flush();
    port.wtime = timeget_gpst();
    let fpos = port.file.stream_position().unwrap_or(0);
    if let Some(tag) = port.tag.as_mut() {
        let tick = (tickget() as u32).wrapping_sub(port.tick);
        let _ = tag.write_all(&tick.to_le_bytes());
        if port.size_fpos == 4 {
            let _ = tag.write_all(&(fpos as u32).to_le_bytes());
        } else {
            let _ = tag.write_all(&fpos.to_le_bytes());
        }
        let _ = tag.flush();
    }
    buff.len() as i32
}

/// fidelity: strgettime — a tagged/plain file stream reports its replay start
/// time; every other stream reports the current adjusted clock in GPST
pub fn strgettime(stream: &Stream) -> mrtk_core::time::Gtime {
    if stream.type_ == STR_FILE && stream.mode & STR_MODE_R != 0 {
        if let Some(fp) = stream.fp.as_ref() {
            return fp.time.timeadd(fp.start);
        }
    }
    timeget_gpst()
}

/// fidelity: strsync — the first tagged file is the replay master; the second
/// follows the process-global master tick plus the initial-tag offset
pub fn strsync(stream1: &mut Stream, stream2: &mut Stream) {
    if stream1.type_ != STR_FILE || stream2.type_ != STR_FILE {
        return;
    }
    let (Some(f1), Some(f2)) = (stream1.fp.as_mut(), stream2.fp.as_mut()) else {
        return;
    };
    if f1.tag.is_none() || f2.tag.is_none() {
        return;
    }
    f1.repmode = 0;
    f2.repmode = 1;
    f2.offset = f1.tick_f.wrapping_sub(f2.tick_f) as i32;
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
    /// fidelity: file_t — open file port of STR_FILE streams
    pub fp: Option<Box<FilePort>>,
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
        STR_FILE => match open_file_port(path, mode, &mut s.msg) {
            Some(fp) => {
                s.fp = Some(Box::new(fp));
                s.state = 1;
                true
            }
            None => {
                s.state = -1;
                false
            }
        },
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
    if s.fp.take().is_some() {
        /* fidelity: closefile — file-stream teardown resets the process-global
        replay clock even when several streams were opened */
        mrtk_core::time::timereset();
    }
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
        STR_FILE => match s.fp.as_mut() {
            Some(fp) => writefile(fp, buff),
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
        STR_FILE => match s.fp.as_mut() {
            Some(fp) => readfile(fp, buff, &mut s.msg),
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
        STR_FILE => {
            if s.fp.is_some() {
                2
            } else {
                s.state
            }
        }
        _ => 0,
    };
    if state == 2 && tickget() - s.tact <= TINTACT {
        state = 3;
    }
    state
}
