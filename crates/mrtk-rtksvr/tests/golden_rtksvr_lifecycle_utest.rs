//! Internal rtksvr lifecycle regression lane: six cases, with start/stop
//! repeated 200x to hunt thread races. Upstream `develop @ b9bf8206` contains
//! `tests/utest/utest_rtksvr_lifecycle.c`; the earlier absence note came from
//! the older `main @ 62f07aa` matrix. This is a grouped partial equivalent,
//! not an assertion-by-assertion port. The allocation-size lane
//! (malloc_usable_size) is glibc-internal — documented exception
//! (category 1); the effective-size semantics (4096 floor + buffer presence)
//! is reproduced

use mrtk_opt::types::PrcOpt;
use mrtk_rtksvr::svr::*;
use mrtk_stream::stream::{
    strclose, stropen, Stream, STR_FILE, STR_MODE_R, STR_MODE_W, TIMETAGH_LEN,
};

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

fn write_tag(path: &std::path::Path, tick_f: u32) {
    let mut tag = Vec::new();
    let mut head = [0u8; TIMETAGH_LEN];
    head[..7].copy_from_slice(b"TIMETAG");
    head[TIMETAGH_LEN - 4..].copy_from_slice(&tick_f.to_le_bytes());
    tag.extend_from_slice(&head);
    tag.extend_from_slice(&0u32.to_le_bytes());
    tag.extend_from_slice(&0.0f64.to_le_bytes());
    tag.extend_from_slice(&0u32.to_le_bytes());
    tag.extend_from_slice(&1u32.to_le_bytes());
    std::fs::write(format!("{}.tag", path.display()), tag).unwrap();
}

#[test]
fn start_transfers_preloaded_antenna_tables_into_ppp_engine() {
    let mut svr = RtkSvr::new();
    let (mut prcopt, strs, paths, formats) = opts();
    prcopt.mode = 6;
    let mut sat_pcv = mrtk_models::antenna::Pcv::default();
    sat_pcv.off[0][2] = 1.25;
    svr.satpcv = vec![None; mrtk_ppp::ppp::MAXSAT];
    svr.satpcv[9] = Some(sat_pcv);
    let mut rcv_pcv = mrtk_models::antenna::Pcv::default();
    rcv_pcv.off[0][2] = 0.125;
    svr.rcv_pcv = Some(rcv_pcv);

    start(&mut svr, &prcopt, &strs, &paths, &formats).expect("start");
    let observed = svr
        .with_worker(|w| {
            let ppp = w.ppp_engine.as_ref().expect("ppp engine");
            (
                ppp.satpcv[9].as_ref().map(|pcv| pcv.off[0][2]),
                ppp.rcv_pcv.as_ref().map(|pcv| pcv.off[0][2]),
            )
        })
        .expect("running worker");
    svr.stop();

    assert_eq!(
        observed,
        (Some(1.25), Some(0.125)),
        "antenna tables loaded before rtksvrstart must already be present in the PPP engine"
    );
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
        for (i, stream) in svr.stream.iter().enumerate().take(8) {
            let expected = if i == 3 { -1 } else { 0 };
            assert_eq!(stream.state, expected, "stream[{i}].state");
        }
        assert!(svr.stream[3].fp.is_none(), "failed stream holds no file");
        assert!(svr.obsdata.is_empty(), "obsdata released");
        for i in 0..3 {
            assert!(
                svr.buff[i].is_empty() && svr.pbuf[i].is_empty(),
                "buff/pbuf released"
            );
        }
        for sbuf in svr.sbuf.iter().take(2) {
            assert!(sbuf.is_empty(), "sbuf released");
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
        let sizes = svr
            .with_worker(|w| {
                (
                    w.buffsize,
                    (0..3)
                        .map(|i| (w.buff[i].len(), w.pbuf[i].len()))
                        .collect::<Vec<_>>(),
                    (0..2).map(|i| w.sbuf[i].len()).collect::<Vec<_>>(),
                )
            })
            .expect("live worker");
        assert_eq!(sizes.0, 4096, "effective buffer size floor");
        for (blen, plen) in sizes.1 {
            assert!(blen >= 4096 && plen >= 4096, "buffer sizes");
        }
        for slen in sizes.2 {
            assert!(slen >= 4096, "sbuf sizes");
        }
        svr.stop();
        assert_eq!(svr.state(), 0);
    }
    /* case input_sync: rtksvrstart assigns rover=master and both correction
    inputs slave roles with the upstream initial-tag tick offsets */
    {
        let dir = std::env::temp_dir().join(format!("rtksvr_sync_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let names = ["rover.bin", "corr1.bin", "corr2.bin"];
        let tickfs = [100u32, 40, 120];
        for (name, tickf) in names.iter().zip(tickfs) {
            let path = dir.join(name);
            std::fs::write(&path, b"x").unwrap();
            write_tag(&path, tickf);
        }
        let mut svr = RtkSvr::new();
        let (prcopt, mut strs, mut paths, formats) = opts();
        for i in 0..3 {
            strs[i] = STR_FILE;
            paths[i] = format!("{}::T", dir.join(names[i]).display());
        }
        start(&mut svr, &prcopt, &strs, &paths, &formats).expect("start");
        let sync = svr
            .with_worker(|w| {
                (
                    w.stream[0].fp.as_ref().unwrap().repmode,
                    w.stream[1].fp.as_ref().unwrap().repmode,
                    w.stream[2].fp.as_ref().unwrap().repmode,
                    w.stream[1].fp.as_ref().unwrap().offset,
                    w.stream[2].fp.as_ref().unwrap().offset,
                )
            })
            .expect("live worker");
        assert_eq!(sync.0, 0, "rover master");
        assert_eq!(sync.1, 1, "corr1 slave");
        assert_eq!(sync.2, 1, "corr2 slave");
        assert_eq!(sync.3, 60, "corr1 offset");
        assert_eq!(sync.4, -20, "corr2 wrapping signed offset");
        svr.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
