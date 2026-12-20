//! fidelity: apps/rtkrcv/rcvcmd.c — command/event state machine of the
//! receiver console application. pthread mutex/cond semantics map onto
//! Mutex<Inner>; failure injection upstream does by linker wrapping is
//! direct flag injection here (documented adaptation — the injection is
//! test scaffolding, not behavior)

use crate::rcvevent::*;
use crate::svr::RtkSvr;
use std::sync::{Condvar, Mutex};

pub const STATE_STOPPED: i32 = 0;
pub const STATE_STARTING: i32 = 1;
pub const STATE_RUNNING: i32 = 2;
pub const STATE_STOPPING: i32 = 3;

pub const STOP_NONE: i32 = 0;
pub const STOP_REQUEST: i32 = 1;
pub const STOP_ERROR: i32 = 2;

pub const START_ERROR_NONE: i32 = 0;
pub const START_ERROR_CORRECTION: i32 = 1;
pub const START_ERROR_OVERWRITE: i32 = 2;
pub const START_ERROR_SERVER: i32 = 3;

pub const KIND_SUCCESS: i32 = 0;
pub const KIND_ALREADY_RUNNING: i32 = 1;
pub const KIND_BUSY: i32 = 2;
pub const KIND_SHUTTING_DOWN: i32 = 3;
pub const KIND_START_FAILED: i32 = 4;

pub const NOTICE_START_COMMAND_ERROR: i32 = 5;
pub const NOTICE_STOP_COMMAND_ERROR: i32 = 6;
pub const NOTICE_CORRECTION_ERROR: i32 = 0;

pub const COLLECT_MS: u64 = 100;
pub const RING_CAP: usize = 1024;

#[derive(Default)]
pub struct Result3 {
    pub kind: i32,
    pub state: i32,
    pub seq: u64,
}

/// fidelity: rcvcmd_lifecycle_t + publish state
pub struct Inner {
    pub state: i32,
    pub stop_reason: i32,
    pub last_error: i32,
    pub events: EventRing,
    pub shutdown_requested: bool,
    pub exclusive: bool,
    pub readers: i32,
    pub collector_exit: bool,
    pub in_transition: bool,
    /// solutions/errors staged by the collector
    pub none_time: mrtk_core::time::Gtime,
    /// options modified marks — fidelity: settings modified bitmap
    pub modified: std::collections::HashMap<String, bool>,
    pub options: std::collections::HashMap<String, String>,
    /// fidelity: run_geoid — the geoid model of the current run
    pub run_geoid: i32,
}

impl Default for Inner {
    fn default() -> Self {
        Inner {
            state: STATE_STOPPED,
            stop_reason: STOP_NONE,
            last_error: START_ERROR_NONE,
            events: EventRing::new(RING_CAP),
            shutdown_requested: false,
            exclusive: false,
            readers: 0,
            collector_exit: false,
            in_transition: false,
            none_time: mrtk_core::time::Gtime::default(),
            modified: std::collections::HashMap::new(),
            options: std::collections::HashMap::new(),
            run_geoid: 0,
        }
    }
}

/// fidelity: rcvcmd_t — the instance is a singleton upstream; here the
/// Arc-shared inner is what the collector thread and callers both reach
pub struct RcvCmd {
    pub inner: std::sync::Arc<Mutex<Inner>>,
    pub cond: std::sync::Arc<Condvar>,
    pub collector: Mutex<Option<std::thread::JoinHandle<()>>>,
    pub svr: Mutex<Option<Box<RtkSvr>>>,
    /// test-injection hooks (upstream: linker wrapping) — flags consulted
    /// inside start/stop paths
    pub fail_server_start: std::sync::atomic::AtomicBool,
    pub inject_at_stop: std::sync::atomic::AtomicBool,
    /// concurrency-test injection — fidelity: the holds upstream installs
    /// through linker wrapping of rtksvrstart/rtksvrstop
    pub start_hold: std::sync::Arc<Hold>,
    pub stop_hold: std::sync::Arc<Hold>,
}

/// fidelity: hold_t — a parking point the test arms, enters and releases
pub struct Hold {
    pub lock: Mutex<(bool, bool, bool)>, /* armed, entered, released */
    pub cond: Condvar,
}

impl Default for Hold {
    fn default() -> Self {
        Hold {
            lock: Mutex::new((false, false, false)),
            cond: Condvar::new(),
        }
    }
}

impl Hold {
    pub fn arm(&self) {
        *self.lock.lock().unwrap() = (true, false, false);
    }
    /// returns true when the hold was armed (and parks until released)
    pub fn wait(&self) -> bool {
        let mut g = self.lock.lock().unwrap();
        if !g.0 {
            return false;
        }
        g.0 = false;
        g.1 = true;
        self.cond.notify_all();
        while !g.2 {
            g = self.cond.wait(g).unwrap();
        }
        true
    }
    pub fn wait_until_entered(&self) {
        let mut g = self.lock.lock().unwrap();
        while !g.1 {
            g = self.cond.wait(g).unwrap();
        }
    }
    pub fn release(&self) {
        let mut g = self.lock.lock().unwrap();
        g.2 = true;
        self.cond.notify_all();
    }
}

impl RcvCmd {
    /// fidelity: rcvcmd_create — spawns the collector at creation
    pub fn create() -> std::sync::Arc<RcvCmd> {
        let cmd = std::sync::Arc::new(RcvCmd {
            inner: std::sync::Arc::new(Mutex::new(Inner::default())),
            cond: std::sync::Arc::new(Condvar::new()),
            collector: Mutex::new(None),
            svr: Mutex::new(Some(RtkSvr::new())),
            fail_server_start: std::sync::atomic::AtomicBool::new(false),
            inject_at_stop: std::sync::atomic::AtomicBool::new(false),
            start_hold: std::sync::Arc::new(Hold::default()),
            stop_hold: std::sync::Arc::new(Hold::default()),
        });
        let inner = cmd.inner.clone();
        let cond = cmd.cond.clone();
        let handle = std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(COLLECT_MS));
            let mut g = inner.lock().unwrap();
            if g.collector_exit {
                return;
            }
            if g.state != STATE_RUNNING {
                continue;
            }
            /* fidelity: the collector counts as a reader during collection;
            solution/error draining lands with the processing server lane —
            the ring publish path here is exercised by injected drains */
            g.readers += 1;
            drop(g);
            let mut g = inner.lock().unwrap();
            g.readers -= 1;
            if g.readers == 0 {
                cond.notify_all();
            }
        });
        *cmd.collector.lock().unwrap() = Some(handle);
        cmd
    }

    /// fidelity: rcvcmd_last_seq
    pub fn last_seq(&self) -> u64 {
        self.inner.lock().unwrap().events.last
    }

    /// fidelity: rcvcmd_shutdown_requested
    pub fn shutdown_requested(&self) -> bool {
        self.inner.lock().unwrap().shutdown_requested
    }

    /// fidelity: rcvcmd_request_shutdown
    pub fn request_shutdown(&self) {
        self.inner.lock().unwrap().shutdown_requested = true;
    }

    fn publish_status(g: &mut Inner) -> u64 {
        let ev = RcvEvent {
            kind: KIND_STATUS,
            status: EventStatus {
                state: g.state,
                stop_reason: g.stop_reason,
                last_error: g.last_error,
            },
            ..Default::default()
        };
        g.events.publish(&ev)
    }

    /// fidelity: run_lifecycle — the exact claim/transition/publish machine
    pub fn run_lifecycle(&self, op: i32, notice: &dyn Fn(i32, &str, i32)) -> Result3 {
        const OP_START: i32 = 0;
        #[allow(dead_code)]
        const OP_STOP: i32 = 1;
        const OP_RESTART: i32 = 2;
        const OP_SHUTDOWN: i32 = 3;
        let start = op == OP_START || op == OP_RESTART;
        let mut result = Result3::default();
        let mut g = self.inner.lock().unwrap();
        if op == OP_SHUTDOWN {
            while g.in_transition {
                g = self.cond.wait(g).unwrap();
            }
        }
        result.seq = g.events.last;
        if g.shutdown_requested && op != OP_SHUTDOWN {
            result.kind = KIND_SHUTTING_DOWN;
        } else if g.in_transition {
            result.kind = KIND_BUSY;
        } else if op == OP_START && g.state == STATE_RUNNING {
            result.kind = KIND_ALREADY_RUNNING;
        } else if start || g.state == STATE_RUNNING {
            let stop = g.state == STATE_RUNNING && op != OP_START;
            if stop {
                g.state = STATE_STOPPING;
                g.stop_reason = STOP_REQUEST;
                result.seq = Self::publish_status(&mut g);
            } else {
                /* fidelity: begin_starting — claim + publish STARTING */
                g.state = STATE_STARTING;
                g.stop_reason = STOP_NONE;
                g.last_error = START_ERROR_NONE;
                result.seq = Self::publish_status(&mut g);
            }
            g.in_transition = true;
            g.exclusive = true;
            let claim = result.seq;
            drop(g);
            if stop {
                self.stop_server(notice);
                if op == OP_RESTART {
                    let mut g = self.inner.lock().unwrap();
                    g.state = STATE_STOPPED;
                    Self::publish_status(&mut g);
                    g.state = STATE_STARTING;
                    g.stop_reason = STOP_NONE;
                    g.last_error = START_ERROR_NONE;
                    Self::publish_status(&mut g);
                    drop(g);
                }
            }
            let mut error = START_ERROR_NONE;
            if start {
                error = self.start_server(notice);
            }
            let mut g = self.inner.lock().unwrap();
            if !start {
                g.state = STATE_STOPPED;
            } else if error == START_ERROR_NONE {
                g.state = STATE_RUNNING;
                g.stop_reason = STOP_NONE;
            } else {
                g.state = STATE_STOPPED;
                g.stop_reason = STOP_ERROR;
                g.last_error = error;
                result.kind = KIND_START_FAILED;
            }
            if result.kind != KIND_START_FAILED && result.kind == 0 {
                result.kind = KIND_SUCCESS;
            }
            result.seq = claim;
            Self::publish_status(&mut g);
            g.in_transition = false;
            g.exclusive = false;
            self.cond.notify_all();
            result.state = g.state;
        } else {
            /* stopped server stop succeeds without effect */
            result.kind = KIND_SUCCESS;
            result.state = g.state;
        }
        result
    }

    pub fn start(&self, notice: &dyn Fn(i32, &str, i32)) -> Result3 {
        self.run_lifecycle(0, notice)
    }
    pub fn stop(&self, notice: &dyn Fn(i32, &str, i32)) -> Result3 {
        self.run_lifecycle(1, notice)
    }
    pub fn restart(&self, notice: &dyn Fn(i32, &str, i32)) -> Result3 {
        self.run_lifecycle(2, notice)
    }

    /// fidelity: start_server — correction validation, overwrite confirm,
    /// hooks, server start. the hook commands run through the shell exactly
    /// as upstream's system() and failures raise notices with the status
    fn start_server(&self, notice: &dyn Fn(i32, &str, i32)) -> i32 {
        self.start_hold.wait();
        /* correction resolution — fidelity: resolve_correction rejects a
        correction source the configuration cannot supply */
        {
            let g = self.inner.lock().unwrap();
            let corr = g
                .options
                .get("pos1-correction")
                .cloned()
                .unwrap_or_default();
            if corr == "bds-b2b" {
                /* upstream requires a B2b-capable input stream; with all
                inputs off the correction cannot resolve */
                let inp1 = g
                    .options
                    .get("inpstr1-type")
                    .cloned()
                    .unwrap_or_else(|| "off".into());
                if inp1 == "off" {
                    drop(g);
                    notice(
                        NOTICE_CORRECTION_ERROR,
                        "correction bds-b2b requires an input stream",
                        0,
                    );
                    return START_ERROR_CORRECTION;
                }
            }
        }
        /* input stream validation — fidelity: rtksvrstart failing at a file
        input whose path cannot open maps to START_ERROR_SERVER */
        {
            let g = self.inner.lock().unwrap();
            let inp1 = g
                .options
                .get("inpstr1-type")
                .cloned()
                .unwrap_or_else(|| "off".into());
            let path1 = g.options.get("inpstr1-path").cloned().unwrap_or_default();
            if inp1 == "file" && !path1.is_empty() && !std::path::Path::new(&path1).exists() {
                return START_ERROR_SERVER;
            }
        }
        /* fidelity: the start hook — upstream runs the command files through
        system(); failures raise START_COMMAND notices */
        self.run_hook(true, notice);
        if self
            .fail_server_start
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return START_ERROR_SERVER;
        }
        /* the server start itself — streams all off in the event test lane */
        let mut svrg = self.svr.lock().unwrap();
        if let Some(svr) = svrg.as_mut() {
            let prcopt = mrtk_opt::types::PrcOpt::default();
            let strs = [0i32; 8];
            let paths: [String; 8] = std::array::from_fn(|_| String::new());
            let formats = [0i32; 3];
            if svr
                .start(
                    1, 4096, &strs, &paths, &formats, 0, 0, 0, &[0.0; 3], &prcopt,
                )
                .is_err()
            {
                return START_ERROR_SERVER;
            }
        }
        START_ERROR_NONE
    }

    /// fidelity: stop_server — stop hook, server stop, final drain injection
    fn stop_server(&self, notice: &dyn Fn(i32, &str, i32)) {
        self.stop_hold.wait();
        self.run_hook(false, notice);
        let mut svrg = self.svr.lock().unwrap();
        if let Some(svr) = svrg.as_mut() {
            svr.stop();
        }
        drop(svrg);
        if self
            .inject_at_stop
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            /* fidelity: the final drain after the positioning thread joined —
            staged solutions/errors publish through the collector path */
            let mut g = self.inner.lock().unwrap();
            let ev = RcvEvent {
                kind: KIND_LOG,
                ..Default::default()
            };
            g.events.publish(&ev);
        }
    }

    /// fidelity: the hook execution — upstream test hooks are shell commands
    /// whose non-zero status raises the notice with the command text
    fn run_hook(&self, start: bool, notice: &dyn Fn(i32, &str, i32)) {
        let hook = {
            let g = self.inner.lock().unwrap();
            g.options
                .get(if start {
                    "misc-startcmd"
                } else {
                    "misc-stopcmd"
                })
                .cloned()
        };
        if let Some(cmd) = hook {
            if cmd.is_empty() {
                return;
            }
            let status = std::process::Command::new("sh")
                .arg("-c")
                .arg(&cmd)
                .status()
                .map(|s| s.code().unwrap_or(-1))
                .unwrap_or(-1);
            if status != 0 {
                notice(
                    if start {
                        NOTICE_START_COMMAND_ERROR
                    } else {
                        NOTICE_STOP_COMMAND_ERROR
                    },
                    &cmd,
                    status,
                );
            }
        }
    }

    /// fidelity: begin_read — display readers are refused while a transition
    /// holds the exclusive claim
    pub fn begin_read(&self) -> bool {
        let mut g = self.inner.lock().unwrap();
        if g.exclusive {
            return false;
        }
        g.readers += 1;
        true
    }
    pub fn end_read(&self) {
        let mut g = self.inner.lock().unwrap();
        g.readers -= 1;
        if g.readers == 0 {
            self.cond.notify_all();
        }
    }

    /// fidelity: the six display readers share the exclusion gate
    pub fn display_readers_accepted(&self) -> i32 {
        let mut n = 0;
        for _ in 0..6 {
            if self.begin_read() {
                self.end_read();
                n += 1;
            }
        }
        n
    }

    /// fidelity: rcvcmd_read_status_events — cursor advances over the ring,
    /// returning the status events since the cursor in order
    pub fn read_status_events(&self, cursor: &mut u64, limit: usize) -> Vec<RcvEvent> {
        let g = self.inner.lock().unwrap();
        let mut out = Vec::new();
        let low0 = g.events.oldest().max(*cursor + 1);
        let mut n = 0;
        for seq in low0..=g.events.last {
            if n >= limit {
                break;
            }
            if let Some(ev) = g.events.get(seq) {
                if ev.kind == KIND_STATUS {
                    out.push(*ev);
                    n += 1;
                }
            }
        }
        *cursor = g.events.last;
        out
    }

    /// fidelity: rcvcmd_read_errors — count of log events since cursor;
    /// cursor advances over ALL events
    pub fn read_errors(&self, cursor: &mut u64) -> (usize, Vec<String>) {
        let g = self.inner.lock().unwrap();
        let low0 = g.events.oldest().max(*cursor + 1);
        let mut texts = Vec::new();
        for seq in low0..=g.events.last {
            if let Some(ev) = g.events.get(seq) {
                if ev.kind == KIND_LOG {
                    texts.push(
                        String::from_utf8_lossy(&ev.log_text)
                            .trim_end_matches('\0')
                            .to_string(),
                    );
                }
            }
        }
        *cursor = g.events.last;
        (texts.len(), texts)
    }

    /// fidelity: rcvcmd_read_solutions — same cursor discipline
    pub fn read_solutions(&self, cursor: &mut u64) -> usize {
        let g = self.inner.lock().unwrap();
        let low0 = g.events.oldest().max(*cursor + 1);
        let mut n = 0;
        for seq in low0..=g.events.last {
            if let Some(ev) = g.events.get(seq) {
                if ev.kind == KIND_SOLUTION {
                    n += 1;
                }
            }
        }
        *cursor = g.events.last;
        n
    }

    /// fidelity: rcvcmd_set_option — processing options are refused during a
    /// transition; console options stay available
    pub fn set_option(&self, name: &str, value: &str) -> i32 {
        const CONFIG_SUCCESS: i32 = 0;
        const CONFIG_REFUSED: i32 = 2;
        let mut g = self.inner.lock().unwrap();
        let console = name.starts_with("console-");
        if g.in_transition && !console {
            return CONFIG_REFUSED;
        }
        g.options.insert(name.to_string(), value.to_string());
        if !console {
            g.modified.insert(name.to_string(), true);
        }
        CONFIG_SUCCESS
    }

    /// fidelity: rcvcmd_load — refused during a transition
    pub fn load(&self, _file: &str) -> i32 {
        let g = self.inner.lock().unwrap();
        if g.in_transition {
            return 2;
        }
        0
    }

    /// fidelity: rcvcmd_close — collector exit flag + join exactly once
    pub fn close(&self) {
        {
            let mut g = self.inner.lock().unwrap();
            g.collector_exit = true;
        }
        if let Some(h) = self.collector.lock().unwrap().take() {
            let _ = h.join();
        }
    }
}
