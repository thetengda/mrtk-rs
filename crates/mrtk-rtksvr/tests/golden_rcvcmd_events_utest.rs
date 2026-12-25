//! Regression tests for the internal rcvcmd lifecycle scaffold. Upstream
//! `develop @ b9bf8206` contains `tests/utest/utest_rcvcmd_events.c`; the
//! earlier absence note came from the older `main @ 62f07aa` matrix. Only the
//! base lifecycle and reader-exclusion slices are represented here; errbuf,
//! holds, collector failure/bounds, and initialize/destroy edge cases remain
//! unaligned.

use mrtk_rtksvr::rcvcmd::*;
use std::sync::atomic::{AtomicUsize, Ordering};

static INSTANCES: AtomicUsize = AtomicUsize::new(0);
/* the singleton instance semantic forces serialization of the two cases */
static CASE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn create_instance() -> Option<std::sync::Arc<RcvCmd>> {
    /* fidelity: the sole-instance refusal */
    if INSTANCES.fetch_add(1, Ordering::SeqCst) != 0 {
        return None;
    }
    Some(RcvCmd::create())
}

const ST: (i32, i32, i32) = (0, 0, 0);
fn expect_status(
    events: &[mrtk_rtksvr::rcvevent::RcvEvent],
    expected: &[(i32, i32, i32)],
    msg: &str,
) {
    let _ = ST;
    assert_eq!(events.len(), expected.len(), "{msg} — count");
    for (ev, e) in events.iter().zip(expected) {
        assert!(
            ev.status.state == e.0 && ev.status.stop_reason == e.1 && ev.status.last_error == e.2,
            "{msg} — state {} stop {} err {} vs expected {:?}",
            ev.status.state,
            ev.status.stop_reason,
            ev.status.last_error,
            e
        );
    }
}

#[test]
fn golden_rcvcmd_events() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap();
}

fn run() {
    let _case = CASE_LOCK.lock().unwrap();
    let quiet: &dyn Fn(i32, &str, i32) = &|_, _, _| {};
    let cmd = create_instance().expect("first instance");
    assert!(create_instance().is_none(), "second instance refused");
    assert_eq!(cmd.last_seq(), 0, "empty boundary at create");
    /* hooks — upstream fixtures are shell commands that fail */
    let notices = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(i32, String, i32)>::new()));
    let nc = notices.clone();
    let on_notice: &dyn Fn(i32, &str, i32) = &move |code, text, status| {
        nc.lock().unwrap().push((code, text.to_string(), status));
    };
    /* start — claim seq 1, publishes STARTING+RUNNING */
    let r = cmd.start(on_notice);
    assert!(
        r.kind == KIND_SUCCESS && r.state == STATE_RUNNING && r.seq == 1,
        "start result carries claim seq (got kind {} state {} seq {})",
        r.kind,
        r.state,
        r.seq
    );
    assert_eq!(cmd.last_seq(), 2, "start publishes starting and running");
    let mut cursor = 0u64;
    let evs = cmd.read_status_events(&mut cursor, 8);
    expect_status(
        &evs,
        &[
            (STATE_STARTING, STOP_NONE, START_ERROR_NONE),
            (STATE_RUNNING, STOP_NONE, START_ERROR_NONE),
        ],
        "first start",
    );
    /* already running publishes nothing */
    let r = cmd.start(on_notice);
    assert!(
        r.kind == KIND_ALREADY_RUNNING && r.seq == 2 && cmd.last_seq() == 2,
        "already running"
    );
    std::thread::sleep(std::time::Duration::from_millis(1600));
    assert_eq!(cmd.last_seq(), 2, "time-less NONE solutions skipped");
    /* cursors advance over status events independently */
    let mut c1 = 0u64;
    let mut c2 = 0u64;
    assert!(
        cmd.read_solutions(&mut c1) == 0 && c1 == 2,
        "solution cursor advances over status"
    );
    assert!(
        cmd.read_solutions(&mut c2) == 0 && c2 == c1,
        "independent solution cursor"
    );
    let mut ce = 0u64;
    let (ne, _) = cmd.read_errors(&mut ce);
    assert!(ne == 0 && ce == 2, "error cursor advances over status");
    /* restart — four states */
    let r = cmd.restart(on_notice);
    assert!(
        r.kind == KIND_SUCCESS && r.seq == 3,
        "restart claim seq {}",
        r.seq
    );
    assert_eq!(cmd.last_seq(), 6, "restart publishes four states");
    let evs = cmd.read_status_events(&mut cursor, 8);
    expect_status(
        &evs,
        &[
            (STATE_STOPPING, STOP_REQUEST, START_ERROR_NONE),
            (STATE_STOPPED, STOP_REQUEST, START_ERROR_NONE),
            (STATE_STARTING, STOP_NONE, START_ERROR_NONE),
            (STATE_RUNNING, STOP_NONE, START_ERROR_NONE),
        ],
        "restart events",
    );
    /* stop */
    let r = cmd.stop(on_notice);
    assert!(r.kind == KIND_SUCCESS && r.seq == 7, "stop claim seq");
    assert_eq!(cmd.last_seq(), 8, "stop publishes stopping and stopped");
    let evs = cmd.read_status_events(&mut cursor, 8);
    expect_status(
        &evs,
        &[
            (STATE_STOPPING, STOP_REQUEST, START_ERROR_NONE),
            (STATE_STOPPED, STOP_REQUEST, START_ERROR_NONE),
        ],
        "stop events",
    );
    let r = cmd.stop(on_notice);
    assert!(
        r.kind == KIND_SUCCESS && r.seq == 8 && cmd.last_seq() == 8,
        "second stop publishes nothing"
    );
    /* correction failure */
    assert_eq!(
        cmd.set_option("pos1-correction", "bds-b2b"),
        0,
        "set option"
    );
    let r = cmd.start(on_notice);
    assert!(
        r.kind == KIND_START_FAILED && r.seq == 9,
        "failed start returns claim seq (got kind {} seq {})",
        r.kind,
        r.seq
    );
    assert_eq!(cmd.last_seq(), 10, "failed start publishes only two states");
    let evs = cmd.read_status_events(&mut cursor, 8);
    expect_status(
        &evs,
        &[
            (STATE_STARTING, STOP_NONE, START_ERROR_NONE),
            (STATE_STOPPED, STOP_ERROR, START_ERROR_CORRECTION),
        ],
        "correction failure events",
    );
    let mut ce = 8u64;
    let (ne, _) = cmd.read_errors(&mut ce);
    assert!(
        ne == 0 && ce == 10,
        "start notices do not become solver messages"
    );
    /* stream failure — input file missing; restart while stopped starts and
    fails at the server; the staged option mark is retained */
    assert_eq!(cmd.set_option("pos1-correction", "none"), 0);
    assert_eq!(cmd.set_option("inpstr1-type", "file"), 0);
    assert_eq!(cmd.set_option("inpstr1-path", "missing/observations"), 0);
    let r = cmd.restart(on_notice);
    assert!(
        r.kind == KIND_START_FAILED && r.seq == 11,
        "stream failure claim seq {} kind {}",
        r.seq,
        r.kind
    );
    {
        let g = cmd.inner.lock().unwrap();
        assert_eq!(
            g.modified.get("inpstr1-path"),
            Some(&true),
            "failed stream open retains the staged option mark"
        );
    }
    assert_eq!(
        cmd.last_seq(),
        12,
        "stream failure publishes only two states"
    );
    let evs = cmd.read_status_events(&mut cursor, 8);
    expect_status(
        &evs,
        &[
            (STATE_STARTING, STOP_NONE, START_ERROR_NONE),
            (STATE_STOPPED, STOP_ERROR, START_ERROR_SERVER),
        ],
        "restart after failure starts without its error",
    );
    /* recovery — input off, hooks fail: notices fire but start succeeds */
    assert_eq!(cmd.set_option("inpstr1-type", "off"), 0);
    assert_eq!(cmd.set_option("misc-startcmd", "exit 3 # start-secret"), 0);
    assert_eq!(
        cmd.set_option("misc-stopcmd", "kill -9 $$ # stop-secret"),
        0
    );
    let before = notices
        .lock()
        .unwrap()
        .iter()
        .filter(|n| n.0 == NOTICE_START_COMMAND_ERROR)
        .count();
    let r = cmd.start(on_notice);
    assert!(
        r.kind == KIND_SUCCESS && r.state == STATE_RUNNING && r.seq == 13,
        "recover after start failure despite failed start command"
    );
    assert_eq!(cmd.last_seq(), 14, "recovery publishes two states");
    assert_eq!(
        notices
            .lock()
            .unwrap()
            .iter()
            .filter(|n| n.0 == NOTICE_START_COMMAND_ERROR)
            .count(),
        before + 1,
        "start command notice fired once more"
    );
    let evs = cmd.read_status_events(&mut cursor, 8);
    expect_status(
        &evs,
        &[
            (STATE_STARTING, STOP_NONE, START_ERROR_NONE),
            (STATE_RUNNING, STOP_NONE, START_ERROR_NONE),
        ],
        "recovery runs without the previous error",
    );
    let bs = notices
        .lock()
        .unwrap()
        .iter()
        .filter(|n| n.0 == NOTICE_STOP_COMMAND_ERROR)
        .count();
    let r = cmd.stop(on_notice);
    assert!(
        r.kind == KIND_SUCCESS && r.state == STATE_STOPPED && r.seq == 15,
        "stop succeeds despite signaled stop command"
    );
    assert_eq!(cmd.last_seq(), 16);
    assert_eq!(
        notices
            .lock()
            .unwrap()
            .iter()
            .filter(|n| n.0 == NOTICE_STOP_COMMAND_ERROR)
            .count(),
        bs + 1,
        "stop command notice fired once more"
    );
    /* hooks cleared — clean start */
    assert_eq!(cmd.set_option("misc-startcmd", ""), 0);
    assert_eq!(cmd.set_option("misc-stopcmd", ""), 0);
    let r = cmd.start(on_notice);
    assert!(
        r.kind == KIND_SUCCESS && r.seq == 17 && cmd.last_seq() == 18,
        "start again with external commands cleared"
    );
    /* shutdown — refusal publishes nothing; shutdown itself uses stop events */
    cmd.request_shutdown();
    let last = cmd.last_seq();
    let r = cmd.restart(on_notice);
    assert!(
        r.kind == KIND_SHUTTING_DOWN && r.seq == last && cmd.last_seq() == last,
        "shutdown refusal publishes nothing"
    );
    cmd.run_lifecycle(3, on_notice);
    assert_eq!(cmd.last_seq(), 20, "shutdown uses stop events");
    let _ = quiet;
    cmd.close();
    /* repeated close joins only once — no panic, no hang */
    cmd.close();
    INSTANCES.store(0, Ordering::SeqCst);
}

/// fidelity: reader_exclusion — holds park the transition inside the server
/// start/stop; while parked, readers are busy, competing transitions and
/// processing options are refused, console options and event reads available
#[test]
fn golden_rcvcmd_reader_exclusion() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(run_exclusion)
        .unwrap()
        .join()
        .unwrap();
}

fn check_claimed(cmd: &std::sync::Arc<RcvCmd>, state: i32, step: &str) {
    let quiet: &dyn Fn(i32, &str, i32) = &|_, _, _| {};
    let boundary = cmd.last_seq();
    for run in [
        cmd.start(quiet).kind,
        cmd.stop(quiet).kind,
        cmd.restart(quiet).kind,
    ] {
        assert_eq!(run, KIND_BUSY, "{step}: competing transitions are busy");
    }
    assert_eq!(
        cmd.last_seq(),
        boundary,
        "{step}: competing transitions publish nothing"
    );
    assert_eq!(
        cmd.set_option("pos1-elmask", "25"),
        2,
        "{step}: processing options refused"
    );
    assert_eq!(cmd.load("events.conf"), 2, "{step}: load refused");
    assert_eq!(
        cmd.set_option("console-soltype", "deg"),
        0,
        "{step}: console options available"
    );
    assert_eq!(cmd.set_option("console-soltype", "dms"), 0);
    let mut cursor = 0u64;
    cmd.read_errors(&mut cursor);
    assert_eq!(cursor, boundary, "{step}: event reads stay available");
    let _ = state;
}

fn run_exclusion() {
    let _case = CASE_LOCK.lock().unwrap();
    INSTANCES.store(0, Ordering::SeqCst);
    let cmd = create_instance().expect("instance");
    let quiet: &dyn Fn(i32, &str, i32) = &|_, _, _| {};
    /* held start */
    cmd.start_hold.arm();
    let c2 = cmd.clone();
    let th = std::thread::spawn(move || {
        let q: &dyn Fn(i32, &str, i32) = &|_, _, _| {};
        c2.start(q).kind
    });
    cmd.start_hold.wait_until_entered();
    assert_eq!(
        cmd.display_readers_accepted(),
        0,
        "displays busy while the server starts"
    );
    check_claimed(&cmd, STATE_STARTING, "server start");
    cmd.start_hold.release();
    assert_eq!(
        th.join().unwrap(),
        KIND_SUCCESS,
        "held server start succeeds"
    );
    assert_eq!(
        cmd.display_readers_accepted(),
        6,
        "displays return after the start"
    );
    /* held stop with drain injection */
    cmd.stop_hold.arm();
    cmd.inject_at_stop.store(true, Ordering::SeqCst);
    let c2 = cmd.clone();
    let th = std::thread::spawn(move || {
        let q: &dyn Fn(i32, &str, i32) = &|_, _, _| {};
        c2.stop(q).kind
    });
    cmd.stop_hold.wait_until_entered();
    assert_eq!(
        cmd.display_readers_accepted(),
        0,
        "displays busy while the server stops"
    );
    check_claimed(&cmd, STATE_STOPPING, "server stop");
    cmd.stop_hold.release();
    assert_eq!(
        th.join().unwrap(),
        KIND_SUCCESS,
        "held server stop succeeds"
    );
    cmd.inject_at_stop.store(false, Ordering::SeqCst);
    assert_eq!(
        cmd.display_readers_accepted(),
        6,
        "displays return after the stop"
    );
    /* events: the injected drain lands between STOPPING and STOPPED */
    let mut cursor = 0u64;
    let evs = cmd.read_status_events(&mut cursor, 8);
    assert_eq!(evs.len(), 4, "start and stop publish their states in order");
    let last = cmd.last_seq();
    assert!(
        evs[3].seq == last && evs[3].seq > evs[2].seq + 1,
        "events collected at stop come between stopping and stopped (seqs {} {})",
        evs[2].seq,
        evs[3].seq
    );
    /* injected server start failure */
    cmd.fail_server_start.store(true, Ordering::SeqCst);
    assert_eq!(
        cmd.start(quiet).kind,
        KIND_START_FAILED,
        "injected server start failure"
    );
    cmd.fail_server_start.store(false, Ordering::SeqCst);
    assert_eq!(
        cmd.display_readers_accepted(),
        6,
        "a failed server start releases the readers"
    );
    let evs = cmd.read_status_events(&mut cursor, 8);
    expect_status(
        &evs,
        &[
            (STATE_STARTING, STOP_NONE, START_ERROR_NONE),
            (STATE_STOPPED, STOP_ERROR, START_ERROR_SERVER),
        ],
        "failed server start publishes its error",
    );
    cmd.close();
    INSTANCES.store(0, Ordering::SeqCst);
}
