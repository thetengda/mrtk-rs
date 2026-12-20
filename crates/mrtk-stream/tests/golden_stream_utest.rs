//! fidelity: utest_stream_bytes.c + utest_stream_ftp_path.c

use mrtk_stream::stream::{
    decodeftppath, strclose, strinit, stropen, strsum, Stream, STR_FTP, STR_HTTP, STR_MODE_R,
};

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
