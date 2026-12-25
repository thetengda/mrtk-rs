//! fidelity: upstream `develop @ b9bf8206` `utest_stream_bytes.c` plus the
//! behavioral slice of `utest_stream_ftp_path.c`. The Rust API returns the
//! decoded fields as a tuple, so C's optional-null-output case has no direct
//! Rust equivalent here.

use mrtk_stream::stream::{
    decodeftppath, strclose, strinit, stropen, strread, strsum, strsync, strwrite, tickget, Stream,
    STR_FILE, STR_FTP, STR_HTTP, STR_MODE_R, STR_MODE_W, TIMETAGH_LEN,
};

/* tick_master is process-global by upstream design; tests that depend on its
value serialize against one another */
static TICK_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn golden_stream_bytes() {
    // 64-bit byte counters beyond 2^32 returned exactly (#368), rates as int
    let mut s = Stream::default();
    strinit(&mut s);
    s.inb = 5000000000u64;
    s.outb = 4294967296u64 + 123;
    s.inr = 110110;
    s.outr = 2400;
    let (inb, inr, outb, outr) = strsum(&s);
    assert_eq!(inb, 5000000000u64, "input bytes beyond 2^32 exact");
    assert_eq!(outb, 4294967296u64 + 123, "output bytes beyond 2^32 exact");
    assert_eq!((inr, outr), (110110, 2400), "rates unchanged");
}

fn check_decode(path: &str, addr: &str, file: &str, user: &str, passwd: &str, t0: i32) {
    let (a, f, u, p, topts) = decodeftppath(path);
    assert_eq!(
        (a.as_str(), f.as_str(), u.as_str(), p.as_str()),
        (addr, file, user, passwd),
        "decode {path}"
    );
    assert_eq!(topts[0], t0, "time offset of {path}");
}

#[test]
fn golden_stream_ftp_path() {
    // passwordless user@host previously dereferenced NULL
    check_decode(
        "anonymous@127.0.0.1/pub/file.gz",
        "127.0.0.1",
        "pub/file.gz",
        "anonymous",
        "",
        0,
    );
    check_decode("anonymous@127.0.0.1", "127.0.0.1", "", "anonymous", "", 0);
    check_decode("@127.0.0.1/file", "127.0.0.1", "file", "", "", 0);
    check_decode(
        "user:secret@127.0.0.1/pub/file.gz::T=10,1800,60,300",
        "127.0.0.1",
        "pub/file.gz",
        "user",
        "secret",
        10,
    );
    check_decode(
        "127.0.0.1/pub/file.gz",
        "127.0.0.1",
        "pub/file.gz",
        "",
        "",
        0,
    );
    // stropen for both FTP and HTTP
    for type_ in [STR_FTP, STR_HTTP] {
        let mut s = Stream::default();
        strinit(&mut s);
        assert!(
            stropen(&mut s, type_, STR_MODE_R, "anonymous@127.0.0.1/pub/file.gz"),
            "stropen type {type_}"
        );
        assert_eq!(s.state, 1);
        let ftp = s.ftp.as_ref().expect("ftp state allocated");
        assert_eq!(ftp.user, "anonymous");
        assert_eq!(ftp.passwd, "");
        assert_eq!(ftp.addr, "127.0.0.1");
        assert_eq!(ftp.file, "pub/file.gz");
        strclose(&mut s);
    }
}

fn tempdir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mrtk_stream_{name}_{}_{}",
        std::process::id(),
        tickget()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_tag_timed(
    path: &std::path::Path,
    tick_f: u32,
    records: &[(u32, u32)],
    time_time: u32,
    time_sec: f64,
) {
    let mut tag = Vec::new();
    let mut head = [0u8; TIMETAGH_LEN];
    head[..7].copy_from_slice(b"TIMETAG");
    head[TIMETAGH_LEN - 4..].copy_from_slice(&tick_f.to_le_bytes());
    tag.extend_from_slice(&head);
    tag.extend_from_slice(&time_time.to_le_bytes());
    tag.extend_from_slice(&time_sec.to_le_bytes());
    for &(tick, fpos) in records {
        tag.extend_from_slice(&tick.to_le_bytes());
        tag.extend_from_slice(&fpos.to_le_bytes());
    }
    std::fs::write(path, tag).unwrap();
}

fn write_tag(path: &std::path::Path, tick_f: u32, records: &[(u32, u32)]) {
    write_tag_timed(path, tick_f, records, 0, 0.0);
}

#[test]
fn golden_stream_file_plain_rw() {
    let _guard = TICK_TEST_LOCK.lock().unwrap();
    let dir = tempdir("plain");
    let path = dir.join("data.bin");
    let spath = path.to_string_lossy().to_string();
    let mut out = Stream::default();
    assert!(stropen(&mut out, STR_FILE, STR_MODE_W, &spath));
    assert_eq!(strwrite(&mut out, b"abcdef"), 6);
    strclose(&mut out);

    let mut input = Stream::default();
    assert!(stropen(&mut input, STR_FILE, STR_MODE_R, &spath));
    let mut buf = [0u8; 16];
    assert_eq!(strread(&mut input, &mut buf), 6);
    assert_eq!(&buf[..6], b"abcdef");
    assert_eq!(strread(&mut input, &mut buf), 0);
    let (inb, _, _, _) = strsum(&input);
    assert_eq!(inb, 6);
    strclose(&mut input);
}

#[test]
fn golden_stream_file_timetag_windows() {
    let _guard = TICK_TEST_LOCK.lock().unwrap();
    let dir = tempdir("timetag");
    let path = dir.join("replay.bin");
    std::fs::write(&path, vec![b'x'; 30]).unwrap();
    let capture = mrtk_core::time::Gtime::gpst(2300, 123.25);
    write_tag_timed(
        &path.with_extension("bin.tag"),
        0,
        &[(1000, 10), (2000, 20), (3000, 30)],
        capture.sec as u32,
        capture.frac,
    );
    let spath = format!("{}::T", path.to_string_lossy());
    let mut s = Stream::default();
    assert!(
        stropen(&mut s, STR_FILE, STR_MODE_R, &spath),
        "open timed file"
    );
    assert_eq!(s.fp.as_ref().unwrap().time.sec, capture.sec);
    assert!((s.fp.as_ref().unwrap().time.frac - capture.frac).abs() < 1e-9);
    assert!(
        mrtk_core::time::timeget()
            .timediff(&capture.gpst2utc())
            .abs()
            < 0.2,
        "opening a replay resets the process clock to capture time"
    );
    let mut buf = [0u8; 64];

    /* upstream's zero sentinel loads the first tag record immediately: the
    first write burst is available at replay start */
    assert_eq!(strread(&mut s, &mut buf), 10);
    assert_eq!(strread(&mut s, &mut buf), 0, "second burst gated");

    s.fp.as_mut().unwrap().tick = (tickget() as u32).wrapping_sub(1500);
    assert_eq!(
        strread(&mut s, &mut buf),
        10,
        "1.5s opens the 2s boundary only"
    );
    assert_eq!(strread(&mut s, &mut buf), 0);

    s.fp.as_mut().unwrap().tick = (tickget() as u32).wrapping_sub(3500);
    assert_eq!(strread(&mut s, &mut buf), 10, "eof tag releases the tail");
    assert_eq!(strread(&mut s, &mut buf), 0);
    assert_eq!(s.inb, 30);
    strclose(&mut s);
    assert!(
        mrtk_core::time::timeget().sec > 1_700_000_000,
        "closing the file stream resets the replay clock"
    );
}

#[test]
fn golden_stream_file_start_offset() {
    let _guard = TICK_TEST_LOCK.lock().unwrap();
    let dir = tempdir("start");
    let path = dir.join("replay.bin");
    std::fs::write(&path, vec![b'x'; 30]).unwrap();
    write_tag(
        &path.with_extension("bin.tag"),
        0,
        &[(1000, 10), (2000, 20), (3000, 30)],
    );
    let spath = format!("{}::T::+1", path.to_string_lossy());
    let mut s = Stream::default();
    assert!(stropen(&mut s, STR_FILE, STR_MODE_R, &spath));
    let mut buf = [0u8; 64];
    assert_eq!(
        strread(&mut s, &mut buf),
        20,
        "+1s starts after the second burst"
    );
    strclose(&mut s);
}

#[test]
fn golden_stream_file_sync_roles() {
    let _guard = TICK_TEST_LOCK.lock().unwrap();
    let dir = tempdir("sync");
    let master = dir.join("master.bin");
    let slave = dir.join("slave.bin");
    std::fs::write(&master, b"m").unwrap();
    std::fs::write(&slave, b"s").unwrap();
    write_tag(&master.with_extension("bin.tag"), 100, &[(0, 1)]);
    write_tag(&slave.with_extension("bin.tag"), 40, &[(0, 1)]);
    let mut a = Stream::default();
    let mut b = Stream::default();
    assert!(stropen(
        &mut a,
        STR_FILE,
        STR_MODE_R,
        &format!("{}::T", master.to_string_lossy())
    ));
    assert!(stropen(
        &mut b,
        STR_FILE,
        STR_MODE_R,
        &format!("{}::T", slave.to_string_lossy())
    ));
    strsync(&mut a, &mut b);
    assert_eq!(a.fp.as_ref().unwrap().repmode, 0, "first stream is master");
    assert_eq!(b.fp.as_ref().unwrap().repmode, 1, "second stream is slave");
    assert_eq!(
        b.fp.as_ref().unwrap().offset,
        60,
        "initial tag tick difference"
    );
    strclose(&mut a);
    strclose(&mut b);
}

#[test]
fn golden_stream_file_timetag_write_layout() {
    let _guard = TICK_TEST_LOCK.lock().unwrap();
    let dir = tempdir("write");
    let path = dir.join("out.bin");
    let spath = format!("{}::T::P=8", path.to_string_lossy());
    let mut s = Stream::default();
    assert!(stropen(&mut s, STR_FILE, STR_MODE_W, &spath));
    assert_eq!(strwrite(&mut s, b"abc"), 3);
    strclose(&mut s);
    assert_eq!(std::fs::read(&path).unwrap(), b"abc");
    let tag = std::fs::read(path.with_extension("bin.tag")).unwrap();
    assert!(tag.starts_with(b"TIMETAG"), "time-tag header");
    assert_eq!(
        tag.len(),
        TIMETAGH_LEN + 12 + 12,
        "header plus one 8-byte-position record"
    );
    let fpos = u64::from_le_bytes(tag[tag.len() - 8..].try_into().unwrap());
    assert_eq!(fpos, 3, "tag records the post-write file position");
}

#[test]
fn golden_stream_file_synced_replay_windows() {
    let _guard = TICK_TEST_LOCK.lock().unwrap();
    let dir = tempdir("synced");
    let master = dir.join("master.bin");
    let slave = dir.join("slave.bin");
    std::fs::write(&master, vec![b'm'; 20]).unwrap();
    std::fs::write(&slave, vec![b's'; 20]).unwrap();
    for path in [&master, &slave] {
        write_tag(
            &path.with_extension("bin.tag"),
            0,
            &[(1000, 10), (2000, 20)],
        );
    }
    let mut a = Stream::default();
    let mut b = Stream::default();
    assert!(stropen(
        &mut a,
        STR_FILE,
        STR_MODE_R,
        &format!("{}::T", master.to_string_lossy())
    ));
    assert!(stropen(
        &mut b,
        STR_FILE,
        STR_MODE_R,
        &format!("{}::T", slave.to_string_lossy())
    ));
    strsync(&mut a, &mut b);
    let mut buf = [0u8; 32];

    assert_eq!(strread(&mut a, &mut buf), 10, "master first burst");
    assert_eq!(
        strread(&mut b, &mut buf),
        10,
        "slave follows same master tick"
    );
    assert_eq!(strread(&mut b, &mut buf), 0, "slave second burst gated");

    a.fp.as_mut().unwrap().tick = (tickget() as u32).wrapping_sub(1500);
    assert_eq!(
        strread(&mut a, &mut buf),
        10,
        "master advances the shared tick"
    );
    assert_eq!(strread(&mut b, &mut buf), 10, "slave unlocks after master");
    strclose(&mut a);
    strclose(&mut b);
}
