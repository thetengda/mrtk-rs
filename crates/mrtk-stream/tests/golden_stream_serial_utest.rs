//! fidelity: utest_stream_serial.c — serial lane over a pty: non-blocking
//! writes, exact byte counters, EAGAIN is not failure, state 3 while active

use mrtk_stream::stream::*;
use std::os::unix::io::RawFd;

const NWRITE: usize = 10;
const NBYTE: usize = 100;
const NBUSY: usize = 4096;
const MAXBUSY: usize = 4096;

fn pty_open() -> Option<(RawFd, String)> {
    unsafe {
        let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        if master < 0 || libc::grantpt(master) != 0 || libc::unlockpt(master) != 0 {
            return None;
        }
        let name = libc::ptsname(master);
        if name.is_null() {
            return None;
        }
        let s = std::ffi::CStr::from_ptr(name).to_string_lossy().to_string();
        Some((master, s))
    }
}

fn drain(master: RawFd) -> i64 {
    let mut got = 0i64;
    let mut rbuf = [0u8; 8192];
    loop {
        let mut pfd = libc::pollfd {
            fd: master,
            events: libc::POLLIN,
            revents: 0,
        };
        let r = unsafe { libc::poll(&mut pfd, 1, 500) };
        if r <= 0 {
            break;
        }
        let n = unsafe { libc::read(master, rbuf.as_mut_ptr() as *mut libc::c_void, rbuf.len()) };
        if n <= 0 {
            break;
        }
        got += n as i64;
    }
    got
}

#[test]
fn golden_stream_serial() {
    let (master, name) = pty_open().expect("pty setup");
    assert!(name.starts_with("/dev/"), "ptsname {name}");
    let path = format!("{}:115200:8:n:1:off", &name[5..]); /* stropen adds /dev/ */
    let mut s = Stream::default();
    strinit(&mut s);
    assert!(
        stropen(&mut s, STR_SERIAL, STR_MODE_RW, &path),
        "stropen {path}: {}",
        s.msg
    );

    let buf = [b'A'; NBYTE];
    let mut sum = 0i64;
    for _ in 0..NWRITE {
        sum += strwrite(&mut s, &buf) as i64;
    }
    let (_inb, _inr, outb, _outr) = strsum(&s);
    let stat = strstat(&s, None);
    let got = drain(master);

    /* busy port: fill the pty buffer */
    let outb0 = outb;
    let bbuf = [b'B'; NBUSY];
    let mut bsum = 0i64;
    let mut nshort = 0;
    let mut nzero = 0;
    for _ in 0..MAXBUSY {
        if nzero >= 3 {
            break;
        }
        let ret = strwrite(&mut s, &bbuf);
        if ret < 0 {
            break;
        }
        if ret == 0 {
            nzero += 1;
        }
        if ret > 0 && ret < NBUSY as i32 {
            nshort += 1;
        }
        bsum += ret as i64;
    }
    let stat2 = strstat(&s, None);
    let (_i2, _ir2, outb2, _o2) = strsum(&s);
    let got2 = drain(master);
    println!("busy: written={bsum} short={nshort} eagain={nzero} strstat={stat2} outb={outb2} received={got2}");
    assert!(nzero > 0, "busy: the pty buffer filled up (EAGAIN reached)");
    assert_eq!(
        bsum, got2,
        "busy: strwrite returned {bsum}, master received {got2}"
    );
    assert_eq!(outb2, outb0 + bsum as u64, "busy: strsum outb");
    assert!(
        stat2 >= 0,
        "busy: a full buffer must not mark the port failed ({stat2})"
    );

    /* the port keeps working once drained */
    let ret = strwrite(&mut s, &buf);
    let stat3 = strstat(&s, None);
    let got3 = drain(master);
    assert!(
        ret == NBYTE as i32 && stat3 == 3 && got3 == NBYTE as i64,
        "after drain: ret={ret} stat={stat3} got={got3}"
    );

    strclose(&mut s);
    unsafe { libc::close(master) };
    assert_eq!(
        got,
        NWRITE as i64 * NBYTE as i64,
        "pty received {got}, expected {}",
        NWRITE * NBYTE
    );
    assert_eq!(sum, got, "strwrite total {sum}");
    assert_eq!(outb, got as u64, "strsum outb={outb}");
    assert_eq!(stat, 3, "strstat after writes, expected 3 (active)");
}
