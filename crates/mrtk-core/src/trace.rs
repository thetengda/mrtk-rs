//! fidelity: mrtk_trace.c — per-context trace routing: file sink (level-gated,
//! mutex-serialized writes) + user sink callback (atomic level, truncation to
//! MSGLEN-1). NULL ctx resolves to the process-global fallback context.

use std::fs::File;
use std::io::Write;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

pub const MRTK_TRACE_SINK_MSGLEN: usize = 1024;
pub const MRTK_TRACE_VERBOSE: i32 = 5;

pub type SinkCb = Box<dyn FnMut(i32, &str) + Send>;

pub struct Sink {
    pub cb: SinkCb,
    pub level: AtomicI32,
}

static TICK0: OnceLock<Instant> = OnceLock::new();

/// fidelity: tickget — ms since an arbitrary epoch
pub fn tickget() -> f64 {
    TICK0.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

pub struct TraceCtx {
    /// fidelity: trace_fp — the file handle; the mutex serializes every write
    pub file: Mutex<Option<File>>,
    pub trace_level: AtomicI32,
    pub sink: Mutex<Option<Sink>>,
    pub tick_trace: Mutex<f64>,
}

impl Default for TraceCtx {
    fn default() -> Self {
        TraceCtx {
            file: Mutex::new(None),
            trace_level: AtomicI32::new(0),
            sink: Mutex::new(None),
            tick_trace: Mutex::new(0.0),
        }
    }
}

/* fidelity: the global fallback context — set by the application once */
static GLOBAL_CTX: OnceLock<std::sync::Arc<TraceCtx>> = OnceLock::new();
static mut GLOBAL_PTR: Option<std::sync::Arc<TraceCtx>> = None;
static GLOBAL_LOCK: Mutex<()> = Mutex::new(());

pub fn set_global_ctx(ctx: std::sync::Arc<TraceCtx>) {
    let _g = GLOBAL_LOCK.lock().unwrap();
    unsafe {
        GLOBAL_PTR = Some(ctx);
    }
}

fn global_ctx() -> Option<std::sync::Arc<TraceCtx>> {
    let _g = GLOBAL_LOCK.lock().unwrap();
    unsafe { GLOBAL_PTR.clone() }
}

/// fidelity: CTX(ctx) — NULL resolves to the global fallback
fn resolve(ctx: Option<&std::sync::Arc<TraceCtx>>) -> Option<std::sync::Arc<TraceCtx>> {
    match ctx {
        Some(c) => Some(c.clone()),
        None => global_ctx(),
    }
}

/// fidelity: tracesink — registers at most one sink per context
pub fn tracesink(ctx: Option<&std::sync::Arc<TraceCtx>>, cb: SinkCb) -> bool {
    let Some(c) = resolve(ctx) else {
        return false;
    };
    let mut guard = c.sink.lock().unwrap();
    if guard.is_some() {
        return false;
    }
    *guard = Some(Sink {
        cb,
        level: AtomicI32::new(0),
    });
    true
}

/// fidelity: tracesinklevel — 0..=VERBOSE accepted; anything else rejected
pub fn tracesinklevel(ctx: Option<&std::sync::Arc<TraceCtx>>, level: i32) -> bool {
    let Some(c) = resolve(ctx) else {
        return false;
    };
    if !(0..=MRTK_TRACE_VERBOSE).contains(&level) {
        return false;
    }
    let guard = c.sink.lock().unwrap();
    match guard.as_ref() {
        None => false,
        Some(s) => {
            s.level.store(level, Ordering::Relaxed);
            true
        }
    }
}

/// fidelity: traceopen — the old handle detaches before the new file truncates
pub fn traceopen(ctx: Option<&std::sync::Arc<TraceCtx>>, file: &str) {
    let Some(c) = resolve(ctx) else {
        return;
    };
    {
        let mut guard = c.file.lock().unwrap();
        *guard = None; /* closes the old file */
    }
    let fp = if !file.is_empty() {
        File::create(file).ok()
    } else {
        None
    };
    let mut guard = c.file.lock().unwrap();
    *guard = fp;
    *c.tick_trace.lock().unwrap() = tickget();
}

/// fidelity: traceclose
pub fn traceclose(ctx: Option<&std::sync::Arc<TraceCtx>>) {
    let Some(c) = resolve(ctx) else {
        return;
    };
    let mut guard = c.file.lock().unwrap();
    *guard = None;
}

/// fidelity: tracelevel
pub fn tracelevel(ctx: Option<&std::sync::Arc<TraceCtx>>, level: i32) {
    if let Some(c) = resolve(ctx) {
        c.trace_level.store(level, Ordering::Relaxed);
    }
}

/// fidelity: vtrace — formats once when the text fits the sink buffer; longer
/// text is formatted again for the file in full (sink truncated)
pub fn vtrace(c: &TraceCtx, level: i32, timed: bool, text: &str) {
    let sink_on = {
        let guard = c.sink.lock().unwrap();
        guard
            .as_ref()
            .is_some_and(|s| level <= s.level.load(Ordering::Relaxed))
    };
    let file_on = level <= c.trace_level.load(Ordering::Relaxed);
    let mut truncated: Option<String> = None;
    if !file_on && !sink_on {
        return;
    }
    /* sink truncation — the file gets the full text */
    let sink_text: &str = if text.len() >= MRTK_TRACE_SINK_MSGLEN {
        truncated = Some(text.chars().take(MRTK_TRACE_SINK_MSGLEN - 1).collect());
        truncated.as_deref().unwrap()
    } else {
        text
    };
    if file_on {
        let mut guard = c.file.lock().unwrap();
        if let Some(fp) = guard.as_mut() {
            if timed {
                let elapsed = (tickget() - *c.tick_trace.lock().unwrap()) / 1000.0;
                let _ = write!(fp, "{level} {elapsed:9.3}: ");
            }
            let _ = fp.write_all(text.as_bytes());
            let _ = fp.flush();
        }
    }
    if sink_on {
        let mut guard = c.sink.lock().unwrap();
        if let Some(s) = guard.as_mut() {
            (s.cb)(level, sink_text);
        }
    }
}

/// fidelity: trace — level < 1 dropped at the gate
pub fn trace(ctx: Option<&std::sync::Arc<TraceCtx>>, level: i32, text: &str) {
    if level < 1 {
        return;
    }
    let Some(c) = resolve(ctx) else {
        return;
    };
    vtrace(&c, level, false, text);
}

/// fidelity: tracet — file lines carry the `%d %9.3f: ` elapsed-time prefix
pub fn tracet(ctx: Option<&std::sync::Arc<TraceCtx>>, level: i32, text: &str) {
    if level < 1 {
        return;
    }
    let Some(c) = resolve(ctx) else {
        return;
    };
    vtrace(&c, level, true, text);
}
