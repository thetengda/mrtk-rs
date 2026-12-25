//! Internal trace-sink regression lanes: levels with/without file, level
//! change, register rules, tracet formatting, truncation, NUL bytes, threaded
//! writers. Upstream `develop @ b9bf8206` does contain
//! `tests/utest/utest_trace_sink.c`; the earlier note that it was absent came
//! from comparing against the older `main @ 62f07aa` test matrix. These lanes
//! are partial behavioral equivalents, not yet an assertion-by-assertion port.
//! Deferral (ledger-noted): the FTP/execcmd lanes belong to the application
//! stream layer.

use mrtk_core::trace::*;
use std::sync::{Arc, Mutex};

const THREADS: usize = 8;
const CALLS: usize = 20000;

struct Capture {
    messages: Vec<(i32, String)>,
    levels: [usize; 3],
}

impl Capture {
    fn new() -> Self {
        Capture {
            messages: Vec::new(),
            levels: [0; 3],
        }
    }
    fn capture(&mut self, level: i32, msg: &str) {
        self.messages.push((level, msg.to_string()));
        if (1..=2).contains(&level) {
            self.levels[level as usize] += 1;
        }
    }
}

fn enable(ctx: &Arc<TraceCtx>, c: Arc<Mutex<Capture>>, level: i32) {
    assert!(
        tracesink(Some(ctx), {
            let c = c.clone();
            Box::new(move |level, msg| c.lock().unwrap().capture(level, msg))
        }),
        "tracesink failed"
    );
    assert!(tracesinklevel(Some(ctx), level), "tracesinklevel failed");
}

#[test]
fn golden_trace_levels_without_file() {
    let ctx = Arc::new(TraceCtx::default());
    let cap = Arc::new(Mutex::new(Capture::new()));
    enable(&ctx, cap.clone(), 2);
    for level in -1..=3 {
        trace(Some(&ctx), level, &format!("trace {level}\n"));
        tracet(Some(&ctx), level, &format!("tracet {level}\n"));
    }
    let c = cap.lock().unwrap();
    assert_eq!(c.messages.len(), 4, "expected four level-1/2 messages");
    assert_eq!(c.messages[0], (1, "trace 1\n".to_string()));
    assert_eq!(c.messages[1], (1, "tracet 1\n".to_string()));
    assert_eq!(c.messages[2], (2, "trace 2\n".to_string()));
    assert_eq!(c.messages[3], (2, "tracet 2\n".to_string()));
}

#[test]
fn golden_trace_levels_with_file() {
    let dir = std::env::temp_dir();
    let path = dir.join(format!("mrtk_trace_test_{}.log", std::process::id()));
    let path = path.to_str().unwrap().to_string();
    let ctx = Arc::new(TraceCtx::default());
    let cap = Arc::new(Mutex::new(Capture::new()));
    enable(&ctx, cap.clone(), 2);
    traceopen(Some(&ctx), &path);
    assert!(ctx.file.lock().unwrap().is_some(), "traceopen failed");
    tracelevel(Some(&ctx), 1);
    trace(Some(&ctx), 2, "sink only\n");
    traceclose(Some(&ctx));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.is_empty(), "file level 1 received level 2");
    assert_eq!(
        cap.lock().unwrap().messages.len(),
        1,
        "sink missed level 2 with file level 1"
    );
    assert!(tracesinklevel(Some(&ctx), 1), "cannot set sink level 1");
    traceopen(Some(&ctx), &path);
    tracelevel(Some(&ctx), 5);
    for level in 1..=3 {
        trace(Some(&ctx), level, &format!("file {level}\n"));
    }
    tracet(Some(&ctx), 2, "timed 42\n");
    traceclose(Some(&ctx));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.starts_with("file 1\nfile 2\nfile 3\n"),
        "file text changed: {text:?}"
    );
    let rest = &text[21..];
    /* parse "2 %9.3f: " prefix */
    assert!(rest.starts_with("2 "), "tracet prefix missing: {rest:?}");
    let colon = rest.find(": ").expect("prefix colon");
    let elapsed: f64 = rest[2..colon].trim().parse().expect("elapsed parse");
    assert!(elapsed >= 0.0, "elapsed parseable");
    let expected = format!("2 {:9.3}: timed 42\n", elapsed);
    assert_eq!(rest, expected, "tracet prefix/text format changed");
    let c = cap.lock().unwrap();
    assert_eq!(
        c.messages.len(),
        2,
        "sink with level 1 received other levels"
    );
    assert_eq!(c.messages[1], (1, "file 1\n".to_string()));
    drop(c);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn golden_trace_level_change() {
    let ctx = Arc::new(TraceCtx::default());
    let cap = Arc::new(Mutex::new(Capture::new()));
    enable(&ctx, cap.clone(), 1);
    trace(Some(&ctx), 2, "disabled\n");
    assert_eq!(
        cap.lock().unwrap().messages.len(),
        0,
        "level 1 delivered level 2"
    );
    /* NULL ctx resolves to the global fallback */
    set_global_ctx(ctx.clone());
    assert!(tracesinklevel(None, 2), "cannot enable level 2");
    trace(Some(&ctx), 2, "enabled\n");
    assert_eq!(
        cap.lock().unwrap().messages.len(),
        1,
        "level 2 was not enabled immediately"
    );
    assert!(tracesinklevel(Some(&ctx), 0), "cannot turn sink off");
    trace(Some(&ctx), 2, "off\n");
    assert_eq!(
        cap.lock().unwrap().messages.len(),
        1,
        "off sink delivered messages"
    );
}

#[test]
fn golden_trace_register_rules() {
    let ctx = Arc::new(TraceCtx::default());
    let cap = Arc::new(Mutex::new(Capture::new()));
    assert!(
        !tracesinklevel(Some(&ctx), 1),
        "level accepted without a sink"
    );
    enable(&ctx, cap.clone(), 0);
    assert!(tracesinklevel(Some(&ctx), 1), "cannot enable first sink");
    assert!(
        !tracesink(Some(&ctx), Box::new(|_, _| {})),
        "second registration accepted"
    );
    assert!(tracesinklevel(Some(&ctx), 5), "level 5 rejected");
    assert!(!tracesinklevel(Some(&ctx), 6), "above-range level accepted");
    assert!(!tracesinklevel(Some(&ctx), -1), "negative level accepted");
    assert!(tracesinklevel(Some(&ctx), 1), "cannot restore level 1");
    trace(Some(&ctx), 1, "one\n");
    assert_eq!(
        cap.lock().unwrap().messages.len(),
        1,
        "rejected settings changed the sink"
    );
    assert!(!tracesinklevel(None, 99), "missing context level accepted");
}

#[test]
fn golden_trace_tracet_no_prefix() {
    let ctx = Arc::new(TraceCtx::default());
    let cap = Arc::new(Mutex::new(Capture::new()));
    enable(&ctx, cap.clone(), 2);
    tracet(Some(&ctx), 2, "value=42 1.25 text\n");
    let c = cap.lock().unwrap();
    assert_eq!(c.messages.len(), 1);
    assert_eq!(
        c.messages[0],
        (2, "value=42 1.25 text\n".to_string()),
        "sink text carries no time prefix"
    );
}

#[test]
fn golden_trace_truncation() {
    let ctx = Arc::new(TraceCtx::default());
    let cap = Arc::new(Mutex::new(Capture::new()));
    enable(&ctx, cap.clone(), 2);
    let text: String = (0..3000).map(|i| (b'a' + (i % 26) as u8) as char).collect();
    trace(Some(&ctx), 1, &text);
    tracet(Some(&ctx), 2, &text);
    let c = cap.lock().unwrap();
    assert_eq!(c.messages.len(), 2, "long messages not delivered");
    for (_, msg) in c.messages.iter().take(2) {
        assert_eq!(
            msg.len(),
            MRTK_TRACE_SINK_MSGLEN - 1,
            "wrong truncated length"
        );
        assert!(
            msg.as_bytes() == &text.as_bytes()[..MRTK_TRACE_SINK_MSGLEN - 1],
            "wrong truncated bytes"
        );
    }
}

#[test]
fn golden_trace_long_with_file() {
    let dir = std::env::temp_dir();
    let path = dir.join(format!("mrtk_trace_long_{}.log", std::process::id()));
    let path = path.to_str().unwrap().to_string();
    let ctx = Arc::new(TraceCtx::default());
    let cap = Arc::new(Mutex::new(Capture::new()));
    enable(&ctx, cap.clone(), 5);
    traceopen(Some(&ctx), &path);
    tracelevel(Some(&ctx), 5);
    let text: String = (0..3000).map(|i| (b'a' + (i % 26) as u8) as char).collect();
    trace(Some(&ctx), 1, &text);
    tracet(Some(&ctx), 2, &text);
    traceclose(Some(&ctx));
    assert_eq!(
        cap.lock().unwrap().messages.len(),
        2,
        "long messages not delivered to sink"
    );
    let buf = std::fs::read(&path).unwrap();
    assert!(
        buf.len() > 3000 && &buf[..3000] == text.as_bytes(),
        "file lost the untruncated level-1 text"
    );
    assert!(
        buf[3000] == b'2' && buf[3001] == b' ',
        "tracet prefix missing after level-1 text"
    );
    let body = &buf[3000..];
    let pos = body
        .windows(2)
        .position(|w| w == b": ")
        .expect("prefix colon")
        + 2;
    let rest = &body[pos..];
    assert_eq!(rest.len(), 3000, "file length wrong");
    assert!(
        rest == text.as_bytes(),
        "file lost the untruncated tracet text"
    );
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn golden_trace_nul_in_message() {
    let dir = std::env::temp_dir();
    let path = dir.join(format!("mrtk_trace_nul_{}.log", std::process::id()));
    let path = path.to_str().unwrap().to_string();
    let ctx = Arc::new(TraceCtx::default());
    traceopen(Some(&ctx), &path);
    tracelevel(Some(&ctx), 1);
    trace(Some(&ctx), 1, "a\0b\n");
    traceclose(Some(&ctx));
    let buf = std::fs::read(&path).unwrap();
    assert!(
        buf.len() == 4 && buf[3] == b'\n',
        "newline written: {buf:?}"
    );
    assert!(
        buf.len() >= 3 && buf[0] == b'a' && buf[1] == 0 && buf[2] == b'b',
        "NUL byte not written"
    );
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn golden_trace_threads() {
    let ctx = Arc::new(TraceCtx::default());
    let cap = Arc::new(Mutex::new(Capture::new()));
    enable(&ctx, cap.clone(), 1);
    let mut handles = Vec::new();
    for w in 0..THREADS {
        let ctx = ctx.clone();
        handles.push(std::thread::spawn(move || {
            for i in 0..CALLS {
                if i % 100 == 0 {
                    tracet(Some(&ctx), 2, &format!("w{w} {i}\n"));
                }
                trace(Some(&ctx), 1, &format!("w{w} {i}\n"));
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let c = cap.lock().unwrap();
    assert_eq!(
        c.levels[1],
        THREADS * CALLS,
        "expected exactly {} level-1 messages",
        THREADS * CALLS
    );
    assert_eq!(
        c.messages.len(),
        c.levels[1] + c.levels[2],
        "unexpected message levels"
    );
}

#[test]
fn golden_trace_file_threads() {
    let dir = std::env::temp_dir();
    let path = dir.join(format!("mrtk_trace_ft_{}.log", std::process::id()));
    let path = path.to_str().unwrap().to_string();
    let ctx = Arc::new(TraceCtx::default());
    traceopen(Some(&ctx), &path);
    tracelevel(Some(&ctx), 1);
    let mut handles = Vec::new();
    for w in 0..4usize {
        let ctx = ctx.clone();
        handles.push(std::thread::spawn(move || {
            for i in 0..2000 {
                tracet(Some(&ctx), 1, &format!("w{w} {i}\n"));
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    traceclose(Some(&ctx));
    let text = std::fs::read_to_string(&path).unwrap();
    let mut lines = 0;
    for line in text.lines() {
        /* valid form: "1 <elapsed>: w<0-3> <index>" */
        let mut parts = line.splitn(2, ": ");
        let head = parts.next().unwrap();
        assert!(head.starts_with("1 "), "trace line malformed: {line:?}");
        let body = parts.next().unwrap_or("");
        assert!(body.starts_with('w'), "trace line interleaved: {line:?}");
        lines += 1;
    }
    assert!(lines > 0, "trace file has no lines");
    std::fs::remove_file(&path).unwrap();
}
