//! The conformance suite every [`ExecBackend`] must pass.
//!
//! A tier supplies its backend and a [`Fixtures`] (how to ask *its* programs to echo, spin, flood
//! and so on: a WASM tier hands back digests of tiny modules, the container tier hands back
//! `/bin/sh -c` style argv). The suite supplies the judgement. Each check returns `Ok(Pass)`,
//! `Ok(Skipped(why))` for a fixture the tier cannot express, or `Err(why)`.
//!
//! ```ignore
//! computer_exec::exec_conformance!(my_backend(), MyFixtures);
//! ```
#![allow(clippy::panic)]

use crate::backend::{ExecBackend, ExecContext, ExecHandle};
use crate::event::{CancelReason, ExecEvent, ExecEventBody};
use crate::log::{EventLog, LogConfig};
use crate::request::{ExecError, ExecId, ExecRequest, MAX_ARGS, MAX_ARG_LEN, MAX_ENV, MAX_STDIN};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How a tier asks for each behaviour. `None` means "this tier cannot express it".
pub trait Fixtures: Send + Sync {
    /// Writes its stdin to stdout unchanged and exits 0.
    fn echo(&self, input: &[u8]) -> Option<ExecRequest>;
    /// Exits with `code`.
    fn exit_code(&self, code: i32) -> Option<ExecRequest>;
    /// Writes `one` to stdout, `two` to stderr, `three` to stdout, in that order, exits 0.
    fn mixed(&self) -> Option<ExecRequest>;
    /// Runs until stopped, silently.
    fn spin(&self) -> Option<ExecRequest>;
    /// Writes to stdout until stopped.
    fn flood(&self) -> Option<ExecRequest>;
    /// Tries to use far more memory than `limit_mib` (the request carries that limit).
    fn memory_hog(&self, limit_mib: u32) -> Option<ExecRequest>;
    /// Prints the tag the previous probe stored (`none` if there was none), then stores `tag`.
    fn state_probe(&self, tag: &str) -> Option<ExecRequest>;
}

/// The outcome of one check.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Passed.
    Pass,
    /// Not applicable to this tier, with the reason.
    Skipped(String),
}

/// How long the suite waits for things that must be prompt.
#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// Cancel to terminal event.
    pub cancel: Duration,
    /// Anything else to finish.
    pub finish: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            cancel: Duration::from_secs(3),
            finish: Duration::from_secs(15),
        }
    }
}

type Check = Result<Verdict, String>;

fn ctx() -> Result<ExecContext, String> {
    Ok(ExecContext {
        tenant: "conformance".into(),
        exec_id: ExecId::random().map_err(|e| e.to_string())?,
        token_id: "tok".into(),
        computer: None,
        epoch: 0,
    })
}

struct Run {
    log: Arc<EventLog>,
    handle: Box<dyn ExecHandle>,
}

fn start_with(b: &dyn ExecBackend, req: ExecRequest, cfg: LogConfig) -> Result<Run, ExecError> {
    let log = EventLog::new(cfg);
    let c = ctx().map_err(ExecError::Internal)?;
    let handle = b.start(&c, req, log.clone())?;
    Ok(Run { log, handle })
}

fn start(b: &dyn ExecBackend, req: ExecRequest) -> Result<Run, String> {
    start_with(b, req, LogConfig::default()).map_err(|e| format!("start refused: {e}"))
}

fn events_of(log: &EventLog) -> Vec<ExecEvent> {
    let mut all = Vec::new();
    let mut seq = 0;
    loop {
        let r = log.read_from(seq, 4096);
        seq = r.next;
        let empty = r.events.is_empty();
        all.extend(r.events);
        if empty || r.done {
            break;
        }
    }
    all
}

fn finish(run: &Run, within: Duration) -> Result<Vec<ExecEvent>, String> {
    let t = run
        .log
        .wait_done(within)
        .ok_or_else(|| format!("no terminal event within {within:?}"))?;
    let _ = t;
    if !run.handle.wait(within) {
        return Err("the handle did not release its resources".into());
    }
    let ev = events_of(&run.log);
    well_formed(&ev)?;
    Ok(ev)
}

/// The stream rules every exec obeys.
pub fn well_formed(ev: &[ExecEvent]) -> Result<(), String> {
    if ev.is_empty() {
        return Err("no events".into());
    }
    if ev[0].body != ExecEventBody::Started {
        return Err(format!(
            "first event is {:?}, not started",
            ev[0].body.kind()
        ));
    }
    let mut last_at = 0;
    let mut truncs = 0;
    for (i, e) in ev.iter().enumerate() {
        if e.seq != i as u64 {
            return Err(format!("event {i} has seq {}", e.seq));
        }
        if e.at_ms < last_at {
            return Err("time went backwards".into());
        }
        last_at = e.at_ms;
        if i > 0 && e.body == ExecEventBody::Started {
            return Err("a second started".into());
        }
        if matches!(e.body, ExecEventBody::Truncated { .. }) {
            truncs += 1;
        }
        if e.body.is_terminal() != (i + 1 == ev.len()) {
            return Err(format!(
                "terminal events must be exactly the last one (event {i}: {})",
                e.body.kind()
            ));
        }
    }
    if truncs > 1 {
        return Err("more than one truncated".into());
    }
    Ok(())
}

fn terminal(ev: &[ExecEvent]) -> Result<&ExecEventBody, String> {
    ev.last()
        .map(|e| &e.body)
        .ok_or_else(|| "no events".to_string())
}

fn stream(ev: &[ExecEvent], err: bool) -> Vec<u8> {
    let mut out = Vec::new();
    for e in ev {
        match &e.body {
            ExecEventBody::Stdout { data } if !err => out.extend_from_slice(data),
            ExecEventBody::Stderr { data } if err => out.extend_from_slice(data),
            _ => {}
        }
    }
    out
}

fn skip(what: &str) -> Check {
    Ok(Verdict::Skipped(format!("no fixture for {what}")))
}

/// Events arrive as `started`, output in program order, then one terminal event.
pub fn check_ordering(b: &dyn ExecBackend, f: &dyn Fixtures, p: Patience) -> Check {
    let Some(req) = f.mixed() else {
        return skip("mixed");
    };
    let run = start(b, req)?;
    let ev = finish(&run, p.finish)?;
    // Collapse adjacent same-stream chunks into runs.
    let mut runs: Vec<(bool, Vec<u8>)> = Vec::new();
    for e in &ev {
        let (err, d) = match &e.body {
            ExecEventBody::Stdout { data } => (false, data),
            ExecEventBody::Stderr { data } => (true, data),
            _ => continue,
        };
        match runs.last_mut() {
            Some((s, buf)) if *s == err => buf.extend_from_slice(d),
            _ => runs.push((err, d.clone())),
        }
    }
    let want = vec![
        (false, b"one".to_vec()),
        (true, b"two".to_vec()),
        (false, b"three".to_vec()),
    ];
    if runs != want {
        return Err(format!("output order was {runs:?}"));
    }
    match terminal(&ev)? {
        ExecEventBody::Exit { code: Some(0), .. } => Ok(Verdict::Pass),
        other => Err(format!("ended with {other:?}")),
    }
}

/// Bytes in equal bytes out (binary, empty, and larger than one chunk); exit codes are carried.
pub fn check_io_and_exit_codes(b: &dyn ExecBackend, f: &dyn Fixtures, p: Patience) -> Check {
    let Some(_) = f.echo(b"") else {
        return skip("echo");
    };
    let big: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    let all_bytes: Vec<u8> = (0..=255u8).collect();
    for input in [Vec::new(), b"hello".to_vec(), all_bytes, big] {
        let Some(req) = f.echo(&input) else {
            return skip("echo");
        };
        let run = start(b, req)?;
        let ev = finish(&run, p.finish)?;
        if stream(&ev, false) != input {
            return Err(format!("echo of {} bytes came back different", input.len()));
        }
        if !matches!(terminal(&ev)?, ExecEventBody::Exit { code: Some(0), .. }) {
            return Err("echo did not exit 0".into());
        }
    }
    for code in [0, 1, 7, 42] {
        let Some(req) = f.exit_code(code) else {
            return skip("exit_code");
        };
        let run = start(b, req)?;
        let ev = finish(&run, p.finish)?;
        if !matches!(terminal(&ev)?, ExecEventBody::Exit { code: Some(c), .. } if *c == code) {
            return Err(format!(
                "exit code {code} not carried: {:?}",
                terminal(&ev)?
            ));
        }
    }
    Ok(Verdict::Pass)
}

/// Output past the budget is cut once, marked, and the exec is stopped.
pub fn check_output_cap(b: &dyn ExecBackend, f: &dyn Fixtures, p: Patience) -> Check {
    let Some(req) = f.flood() else {
        return skip("flood");
    };
    let cap: u64 = 64 * 1024;
    let run = start_with(
        b,
        req,
        LogConfig {
            max_output_bytes: cap,
            retain_bytes: 8 << 20,
        },
    )
    .map_err(|e| e.to_string())?;
    let ev = finish(&run, p.finish)?;
    let got = (stream(&ev, false).len() + stream(&ev, true).len()) as u64;
    if got > cap {
        return Err(format!("{got} output bytes delivered, cap {cap}"));
    }
    let truncs = ev
        .iter()
        .filter(|e| matches!(e.body, ExecEventBody::Truncated { .. }))
        .count();
    if truncs != 1 {
        return Err(format!("{truncs} truncated events, wanted 1"));
    }
    match terminal(&ev)? {
        ExecEventBody::Cancelled {
            reason: CancelReason::OutputLimit,
        } => Ok(Verdict::Pass),
        other => Err(format!(
            "flood ended with {other:?}, wanted cancelled output_limit"
        )),
    }
}

/// Cancel stops a running exec promptly, is idempotent, and is harmless after the end.
pub fn check_cancellation(b: &dyn ExecBackend, f: &dyn Fixtures, p: Patience) -> Check {
    let Some(req) = f.spin() else {
        return skip("spin");
    };
    let run = start(b, req.with_timeout_ms(120_000))?;
    std::thread::sleep(Duration::from_millis(50));
    let t = Instant::now();
    run.handle.cancel(CancelReason::Client);
    run.handle.cancel(CancelReason::Client);
    let ev = finish(&run, p.cancel)?;
    if t.elapsed() > p.cancel {
        return Err("cancellation was not prompt".into());
    }
    if !matches!(
        terminal(&ev)?,
        ExecEventBody::Cancelled {
            reason: CancelReason::Client
        }
    ) {
        return Err(format!("cancel ended with {:?}", terminal(&ev)?));
    }
    run.handle.cancel(CancelReason::Client);
    if events_of(&run.log).len() != ev.len() {
        return Err("an event arrived after the terminal event".into());
    }
    // Cancelling an exec that already exited by itself changes nothing.
    if let Some(req) = f.exit_code(0) {
        let run = start(b, req)?;
        let ev = finish(&run, p.finish)?;
        run.handle.cancel(CancelReason::Client);
        if events_of(&run.log).len() != ev.len()
            || !matches!(terminal(&ev)?, ExecEventBody::Exit { .. })
        {
            return Err("cancel after exit changed the outcome".into());
        }
    }
    Ok(Verdict::Pass)
}

/// The request's wall-clock limit ends a runaway as `cancelled timeout`.
pub fn check_timeout(b: &dyn ExecBackend, f: &dyn Fixtures, p: Patience) -> Check {
    let Some(req) = f.spin() else {
        return skip("spin");
    };
    let run = start(b, req.with_timeout_ms(300))?;
    let ev = finish(&run, p.finish)?;
    match terminal(&ev)? {
        ExecEventBody::Cancelled {
            reason: CancelReason::Timeout,
        } => Ok(Verdict::Pass),
        other => Err(format!("timeout ended with {other:?}")),
    }
}

/// A memory hog trips its limit (an `error limit_memory`, or a kill) and the tier stays usable.
pub fn check_memory_limit(b: &dyn ExecBackend, f: &dyn Fixtures, p: Patience) -> Check {
    let Some(req) = f.memory_hog(16) else {
        return skip("memory_hog");
    };
    let run = start(b, req.with_timeout_ms(20_000))?;
    let ev = finish(&run, p.finish)?;
    let ok = match terminal(&ev)? {
        ExecEventBody::Error { code } => code == crate::codes::LIMIT_MEMORY,
        ExecEventBody::Exit {
            signal: Some(_), ..
        } => true,
        _ => false,
    };
    if !ok {
        return Err(format!("memory hog ended with {:?}", terminal(&ev)?));
    }
    if let Some(req) = f.echo(b"still alive") {
        let run = start(b, req)?;
        let ev = finish(&run, p.finish)?;
        if stream(&ev, false) != b"still alive" {
            return Err("the tier is unusable after a memory trip".into());
        }
    }
    Ok(Verdict::Pass)
}

/// One exec leaves nothing the next can see.
pub fn check_no_state_bleed(b: &dyn ExecBackend, f: &dyn Fixtures, p: Patience) -> Check {
    if !b.caps().fresh_state_per_exec {
        return Ok(Verdict::Skipped("tier declares shared state".into()));
    }
    let Some(_) = f.state_probe("x") else {
        return skip("state_probe");
    };
    for tag in ["first-secret", "second", "third"] {
        let Some(req) = f.state_probe(tag) else {
            return skip("state_probe");
        };
        let run = start(b, req.with_stdin(tag))?;
        let ev = finish(&run, p.finish)?;
        let seen = stream(&ev, false);
        if seen != b"none" {
            return Err(format!(
                "exec {tag:?} saw state from an earlier exec: {:?}",
                String::from_utf8_lossy(&seen)
            ));
        }
    }
    Ok(Verdict::Pass)
}

/// Invalid requests are refused by `start` itself with nothing emitted.
pub fn check_hostile_inputs(b: &dyn ExecBackend, f: &dyn Fixtures, _p: Patience) -> Check {
    let Some(base) = f.echo(b"") else {
        return skip("echo");
    };
    let caps = b.caps();
    let mut bad: Vec<(&str, ExecRequest)> = Vec::new();
    let mut with = |name: &'static str, edit: &dyn Fn(&mut ExecRequest)| {
        let mut r = base.clone();
        edit(&mut r);
        bad.push((name, r));
    };
    with("empty argv", &|r| r.argv.clear());
    with("too many args", &|r| {
        r.argv = vec![r.argv[0].clone(); MAX_ARGS + 1]
    });
    with("huge arg", &|r| r.argv.push("a".repeat(MAX_ARG_LEN + 1)));
    with("NUL in arg", &|r| r.argv.push("a\0b".into()));
    with("relative program", &|r| r.argv[0] = "bin/sh".into());
    with("shell string program", &|r| {
        r.argv[0] = "/bin/sh -c id".into()
    });
    with("oversize stdin", &|r| r.stdin = vec![0; MAX_STDIN + 1]);
    with("bad env name", &|r| {
        r.env.insert("A=B".into(), "x".into());
    });
    with("digit env name", &|r| {
        r.env.insert("1A".into(), "x".into());
    });
    with("too many env", &|r| {
        for i in 0..=MAX_ENV {
            r.env.insert(format!("V{i}"), "x".into());
        }
    });
    with("NUL env value", &|r| {
        r.env.insert("A".into(), "x\0".into());
    });
    with("relative cwd", &|r| r.cwd = Some("tmp".into()));
    with("zero timeout", &|r| r.timeout_ms = Some(0));
    with("zero limit", &|r| r.limits.memory_mib = Some(0));
    with("bad client_ref", &|r| r.client_ref = Some("a b".into()));
    with("bad profile", &|r| r.profile = Some("../etc".into()));
    if !caps.display {
        with("display on a headless tier", &|r| r.display = true);
    }
    if !caps.cwd {
        with("cwd on a tier without one", &|r| {
            r.cwd = Some("/tmp".into())
        });
    }
    let c = &caps.limit_ceilings;
    for (name, field) in [
        ("cpu", 0usize),
        ("memory", 1),
        ("pids", 2),
        ("file size", 3),
    ] {
        let ceiling = [c.cpu_seconds, c.memory_mib, c.pids, c.file_size_mib][field];
        let over = ceiling.map_or(1, |v| v.saturating_add(1));
        let label: &'static str = match name {
            "cpu" => "cpu limit past the ceiling",
            "memory" => "memory limit past the ceiling",
            "pids" => "pids limit past the ceiling",
            _ => "file size limit past the ceiling",
        };
        with(label, &|r| match field {
            0 => r.limits.cpu_seconds = Some(over),
            1 => r.limits.memory_mib = Some(over),
            2 => r.limits.pids = Some(over),
            _ => r.limits.file_size_mib = Some(over),
        });
    }
    for (name, req) in bad {
        let log = EventLog::new(LogConfig::default());
        let c = ctx()?;
        match b.start(&c, req, log.clone()) {
            Err(_) => {}
            Ok(h) => {
                h.cancel(CancelReason::Client);
                return Err(format!("accepted a hostile request: {name}"));
            }
        }
        if log.stats().next_seq != 0 {
            return Err(format!("{name}: refused, but events were emitted"));
        }
    }
    Ok(Verdict::Pass)
}

/// Many execs at once do not see each other's input or output.
pub fn check_concurrency_isolation(b: &dyn ExecBackend, f: &dyn Fixtures, p: Patience) -> Check {
    let Some(_) = f.echo(b"") else {
        return skip("echo");
    };
    let n = 32usize;
    let mut runs = Vec::new();
    for i in 0..n {
        let input = format!("payload-{i}-{}", "z".repeat(i * 37)).into_bytes();
        let Some(req) = f.echo(&input) else {
            return skip("echo");
        };
        runs.push((input, start(b, req)?));
    }
    for (input, run) in &runs {
        let ev = finish(run, p.finish)?;
        if stream(&ev, false) != *input {
            return Err("an exec saw another exec's data".into());
        }
    }
    Ok(Verdict::Pass)
}

/// A runaway does not stop a neighbour from finishing.
pub fn check_no_head_of_line_blocking(b: &dyn ExecBackend, f: &dyn Fixtures, p: Patience) -> Check {
    let (Some(spin), Some(_)) = (f.spin(), f.echo(b"")) else {
        return skip("spin/echo");
    };
    let hog = start(b, spin.with_timeout_ms(60_000))?;
    let Some(req) = f.echo(b"neighbour") else {
        return skip("echo");
    };
    let run = start(b, req)?;
    let ev = finish(&run, p.cancel)?;
    hog.handle.cancel(CancelReason::Client);
    finish(&hog, p.cancel)?;
    if stream(&ev, false) != b"neighbour" {
        return Err("neighbour output wrong".into());
    }
    Ok(Verdict::Pass)
}

/// Runs every check.
pub fn run_all(b: &dyn ExecBackend, f: &dyn Fixtures, p: Patience) -> Vec<(&'static str, Check)> {
    type CheckFn = fn(&dyn ExecBackend, &dyn Fixtures, Patience) -> Check;
    let all: [(&'static str, CheckFn); 10] = [
        ("ordering", check_ordering),
        ("io_and_exit_codes", check_io_and_exit_codes),
        ("output_cap", check_output_cap),
        ("cancellation", check_cancellation),
        ("timeout", check_timeout),
        ("memory_limit", check_memory_limit),
        ("no_state_bleed", check_no_state_bleed),
        ("hostile_inputs", check_hostile_inputs),
        ("concurrency_isolation", check_concurrency_isolation),
        ("no_head_of_line_blocking", check_no_head_of_line_blocking),
    ];
    all.iter().map(|(n, c)| (*n, c(b, f, p))).collect()
}

/// Panics with every failure listed; skipped checks are printed, not hidden.
pub fn assert_conforms(b: &dyn ExecBackend, f: &dyn Fixtures) {
    let mut failures = Vec::new();
    for (name, r) in run_all(b, f, Patience::default()) {
        match r {
            Ok(Verdict::Pass) => println!("exec conformance: {name}: pass"),
            Ok(Verdict::Skipped(why)) => println!("exec conformance: {name}: SKIPPED ({why})"),
            Err(e) => failures.push(format!("{name}: {e}")),
        }
    }
    assert!(
        failures.is_empty(),
        "exec conformance failures:\n{}",
        failures.join("\n")
    );
}

/// Generates one `#[test]` per check for a backend expression and a fixtures expression.
#[macro_export]
macro_rules! exec_conformance {
    ($backend:expr, $fixtures:expr) => {
        mod exec_conformance {
            use super::*;
            use $crate::conformance as c;
            fn run(
                check: fn(
                    &dyn $crate::ExecBackend,
                    &dyn c::Fixtures,
                    c::Patience,
                ) -> Result<c::Verdict, String>,
            ) {
                let b = $backend;
                let f = $fixtures;
                match check(&b, &f, c::Patience::default()) {
                    Ok(_) => {}
                    Err(e) => panic!("{e}"),
                }
            }
            #[test]
            fn ordering() {
                run(c::check_ordering)
            }
            #[test]
            fn io_and_exit_codes() {
                run(c::check_io_and_exit_codes)
            }
            #[test]
            fn output_cap() {
                run(c::check_output_cap)
            }
            #[test]
            fn cancellation() {
                run(c::check_cancellation)
            }
            #[test]
            fn timeout() {
                run(c::check_timeout)
            }
            #[test]
            fn memory_limit() {
                run(c::check_memory_limit)
            }
            #[test]
            fn no_state_bleed() {
                run(c::check_no_state_bleed)
            }
            #[test]
            fn hostile_inputs() {
                run(c::check_hostile_inputs)
            }
            #[test]
            fn concurrency_isolation() {
                run(c::check_concurrency_isolation)
            }
            #[test]
            fn no_head_of_line_blocking() {
                run(c::check_no_head_of_line_blocking)
            }
        }
    };
}
