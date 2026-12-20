//! fidelity: mrtk_stream.c serial lane
#![allow(
    clippy::unnecessary_box_returns,
    clippy::needless_pass_by_value,
    clippy::redundant_allocation,
    clippy::boxed_local
)] // Box mirrors the upstream heap port object — non-blocking termios device with
//! EAGAIN-tolerant writes (a full output buffer is not a device error)

use std::os::unix::io::RawFd;

pub struct Serial {
    pub dev: RawFd,
    pub error: bool,
}

const BR: [i32; 11] = [
    300, 600, 1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400,
];
const BS: [libc::speed_t; 11] = [
    libc::B300,
    libc::B600,
    libc::B1200,
    libc::B2400,
    libc::B4800,
    libc::B9600,
    libc::B19200,
    libc::B38400,
    libc::B57600,
    libc::B115200,
    libc::B230400,
];

pub const STR_MODE_R: i32 = 1;
pub const STR_MODE_W: i32 = 2;

/// fidelity: openserial — path "port:brate:bsize:parity:stopb:fctr"
pub fn openserial(path: &str, mode: i32, msg: &mut String) -> Option<Box<Serial>> {
    let mut brate = 9600i32;
    let mut bsize = 8i32;
    let mut parity = 'N';
    let mut stopb = 1i32;
    let mut fctr = String::new();
    let port = if let Some(p) = path.find(':') {
        let (head, tail) = path.split_at(p);
        /* sscanf ":%d:%d:%c:%d:%s" — permissive numeric scan */
        let mut it = tail[1..].splitn(5, ':');
        if let Some(v) = it.next() {
            brate = v.parse().unwrap_or(brate);
        }
        if let Some(v) = it.next() {
            bsize = v.parse().unwrap_or(bsize);
        }
        if let Some(v) = it.next() {
            parity = v.chars().next().unwrap_or('N');
        }
        if let Some(v) = it.next() {
            stopb = v.parse().unwrap_or(stopb);
        }
        if let Some(v) = it.next() {
            fctr = v.to_string();
        }
        head.to_string()
    } else {
        path.to_string()
    };
    let idx = BR.iter().position(|&b| b == brate);
    if idx.is_none() {
        *msg = format!("bitrate error ({brate})");
        return None;
    }
    let i = idx.unwrap();
    let devpath = format!("/dev/{port}");
    let rw = if mode & STR_MODE_R != 0 && mode & STR_MODE_W != 0 {
        libc::O_RDWR
    } else if mode & STR_MODE_R != 0 {
        libc::O_RDONLY
    } else {
        libc::O_WRONLY
    };
    let cpath = std::ffi::CString::new(devpath.clone()).unwrap();
    let dev = unsafe { libc::open(cpath.as_ptr(), rw | libc::O_NOCTTY | libc::O_NONBLOCK) };
    if dev < 0 {
        *msg = format!(
            "{devpath} open error ({})",
            std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
        );
        return None;
    }
    unsafe {
        let mut ios: libc::termios = std::mem::zeroed();
        libc::tcgetattr(dev, &mut ios);
        ios.c_iflag = 0;
        ios.c_oflag = 0;
        ios.c_lflag = 0;
        ios.c_cc[libc::VMIN] = 0;
        ios.c_cc[libc::VTIME] = 0;
        libc::cfsetospeed(&mut ios, BS[i]);
        libc::cfsetispeed(&mut ios, BS[i]);
        ios.c_cflag |= if bsize == 7 { libc::CS7 } else { libc::CS8 };
        let parity = parity.to_ascii_uppercase();
        if parity == 'O' {
            ios.c_cflag |= libc::PARENB | libc::PARODD;
        } else if parity == 'E' {
            ios.c_cflag |= libc::PARENB;
        }
        if stopb == 2 {
            ios.c_cflag |= libc::CSTOPB;
        }
        if fctr == "rts" {
            ios.c_cflag |= libc::CRTSCTS;
        }
        libc::tcsetattr(dev, libc::TCSANOW, &ios);
        libc::tcflush(dev, libc::TCIOFLUSH);
    }
    *msg = devpath;
    Some(Box::new(Serial { dev, error: false }))
}

/// fidelity: closeserial
pub fn closeserial(serial: Box<Serial>) {
    unsafe {
        libc::close(serial.dev);
    }
}

/// fidelity: readserial
pub fn readserial(serial: &Serial, buff: &mut [u8]) -> i32 {
    let n = unsafe {
        libc::read(
            serial.dev,
            buff.as_mut_ptr() as *mut libc::c_void,
            buff.len(),
        )
    };
    if n < 0 {
        0
    } else {
        n as i32
    }
}

/// fidelity: writeserial — EAGAIN / short writes are not device errors; the
/// unsent part is not resent
pub fn writeserial(serial: &mut Serial, buff: &[u8]) -> i32 {
    let ns = unsafe { libc::write(serial.dev, buff.as_ptr() as *const libc::c_void, buff.len()) };
    if ns < 0 {
        let e = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if e != libc::EAGAIN && e != libc::EWOULDBLOCK {
            serial.error = true;
        }
        return 0;
    }
    ns as i32
}

/// fidelity: stateserial — 2 connected, -1 error (3 active is layered above)
pub fn stateserial(serial: &Serial) -> i32 {
    if serial.error {
        -1
    } else {
        2
    }
}
