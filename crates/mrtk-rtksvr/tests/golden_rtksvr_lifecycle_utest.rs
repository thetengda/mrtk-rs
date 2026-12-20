//! fidelity: utest_rtksvr_lifecycle.c — six cases. upstream repeats start/stop
//! 200x hunting thread races; the same count is reproduced. allocation-size
//! lane (malloc_usable_size) is glibc-internal — documented exception
//! (category 1); the effective-size semantics (4096 floor + buffer presence)
//! is reproduced

use mrtk_opt::types::PrcOpt;
use mrtk_rtksvr::svr::*;
use mrtk_stream::stream::{strclose, strinit, stropen, Stream, STR_FILE, STR_MODE_R, STR_MODE_W};

fn opts() -> (PrcOpt, [i32; 8], [String; 8], [i32; 3]) {
    let prcopt = PrcOpt::default();
    let strs = [0i32; 8];
    let paths: [String; 8] = std::array::from_fn(|_| String::new());
    let formats = [0i32; 3];
    (prcopt, strs, paths, formats)
}

fn start(
    svr: &mut RtkSvr,
    prcopt: &PrcOpt,
    strs: &[i32; 8],
    paths: &[String; 8],
    formats: &[i32; 3],
) -> Result<(), String> {
    svr.start(1, 4096, strs, paths, formats, 0, 0, 0, &[0.0; 3], prcopt)
}

fn wait_running(svr: &RtkSvr) {
    while svr.state() == 0 {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn golden_rtksvr_lifecycle() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap();
}

fn run() {
    /* case start_state: state 1 after start, second start rejected, 0 after stop */
    {
        let mut svr = RtkSvr::new();
        let (prcopt, strs, paths, formats) = opts();
        for _ in 0..200 {
            start(&mut svr, &prcopt, &strs, &paths, &formats).expect("start");
            assert_eq!(svr.state(), 1, "state immediately after start");
            let second = start(&mut svr, &prcopt, &strs, &paths, &formats);
            assert!(second.is_err(), "second start accepted");
            assert_eq!(
                second.unwrap_err(),
                "server already started",
                "second start error"
            );
            svr.stop();
            assert_eq!(svr.state(), 0, "state after stop");
        }
    }
    /* case stop_after_start */
    {
        let mut svr = RtkSvr::new();
        let (prcopt, strs, paths, formats) = opts();
        for _ in 0..200 {
            start(&mut svr, &prcopt, &strs, &paths, &formats).expect("start");
            svr.stop();
            assert_eq!(svr.state(), 0, "state after stop");
        }
    }
    /* case start_failure_cleanup: invalid output path unwinds everything */
    {
        let mut svr = RtkSvr::new();
        let (prcopt, mut strs, mut paths, formats) = opts();
        /* an existing regular file as the input; output inside it must fail */
        let dir = std::env::temp_dir().join("rtksvr_lifecycle_probe");
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("input.dat");
        std::fs::write(&input, b"x").unwrap();
        let badpath = format!("{}/sub/out.pos", input.display());
        /* probe the file open semantics themselves */
        let mut probe = Stream::default();
        strinit(&mut probe);
        assert!(
            stropen(&mut probe, STR_FILE, STR_MODE_R, &input.to_string_lossy()),
            "existing input opens"
        );
        strclose(&mut probe);
        assert!(
            !stropen(&mut probe, STR_FILE, STR_MODE_W, &badpath),
            "output through regular file fails"
        );
        strclose(&mut probe);
        strs[0] = STR_FILE;
        strs[3] = STR_FILE;
        paths[0] = input.to_string_lossy().to_string();
        paths[3] = badpath.clone();
        let r = start(&mut svr, &prcopt, &strs, &paths, &formats);
        assert!(r.is_err(), "start with invalid output path succeeded");
        assert_eq!(
            r.unwrap_err(),
            format!("str4 open error path={badpath}"),
            "failure at output stream 3"
        );
        assert_eq!(svr.state(), 0, "state after failed start");
        for i in 0..8 {
            let expected = if i == 3 { -1 } else { 0 };
            assert_eq!(svr.stream[i].state, expected, "stream[{i}].state");
        }
        assert!(svr.stream[3].fp.is_none(), "failed stream holds no file");
        assert!(svr.obsdata.is_empty(), "obsdata released");
        for i in 0..3 {
            assert!(
                svr.buff[i].is_empty() && svr.pbuf[i].is_empty(),
                "buff/pbuf released"
            );
        }
        for i in 0..2 {
            assert!(svr.sbuf[i].is_empty(), "sbuf released");
        }
        /* valid restart after the failure */
        strs[0] = 0;
        strs[3] = 0;
        paths[0] = String::new();
        paths[3] = String::new();
        start(&mut svr, &prcopt, &strs, &paths, &formats).expect("restart");
        wait_running(&svr);
        svr.stop();
        assert_eq!(svr.state(), 0, "state after restart/stop");
    }
    /* case stop_without_start */
    {
        let mut svr = RtkSvr::new();
        assert_eq!(svr.state(), 0, "initial state");
        svr.stop();
        assert_eq!(svr.state(), 0, "state after stop without start");
    }
    /* case double_stop */
    {
        let mut svr = RtkSvr::new();
        let (prcopt, strs, paths, formats) = opts();
        start(&mut svr, &prcopt, &strs, &paths, &formats).expect("start");
        wait_running(&svr);
        svr.stop();
        assert_eq!(svr.state(), 0);
        svr.stop();
        assert_eq!(svr.state(), 0, "state after second stop");
        start(&mut svr, &prcopt, &strs, &paths, &formats).expect("restart");
        wait_running(&svr);
        svr.stop();
        assert_eq!(svr.state(), 0);
    }
    /* case small_buffer: 1024 request floors to 4096 */
    {
        let mut svr = RtkSvr::new();
        let (prcopt, strs, paths, formats) = opts();
        svr.start(
            1, 1024, &strs, &paths, &formats, 0, 0, 0, &[0.0; 3], &prcopt,
        )
        .expect("start");
        assert_eq!(svr.buffsize, 4096, "effective buffer size floor");
        for i in 0..3 {
            assert!(
                svr.buff[i].len() >= 4096 && svr.pbuf[i].len() >= 4096,
                "buffer sizes"
            );
        }
        for i in 0..2 {
            assert!(svr.sbuf[i].len() >= 4096, "sbuf sizes");
        }
        svr.stop();
        assert_eq!(svr.state(), 0);
    }
}
