//! The wall-clock budget of a script run.
//!
//! Every top-level entry into the interpreter (a `Runtime.evaluate` or `callFunctionOn`, one script of a document, one
//! timer or event callback, one microtask drain) gets a time budget, 30 s by default. The interpreter counts steps in a
//! plain `u64` and looks at the clock only every [`CHECK_EVERY`] steps, so the cost per step is one increment and one
//! compare. When the clock passes the deadline the run is aborted with `Ctl::Abort`: an abort is not a JavaScript
//! exception, so no `try/catch` in the page can swallow it (a `finally` block still runs, but it is aborted at its first
//! step because the abort is sticky). The page and the CDP session stay usable: the next entry starts a fresh budget.
//!
//! The regular-expression engine (`jsre.rs`) does not run steps of the interpreter, so it reads the same deadline from a
//! thread-local slot. It keeps its own generous step cap too, against a pattern that backtracks catastrophically.
//!
//! Memory is bounded the same way: every [`CHECK_EVERY`] times 8 steps the resident set of the process is compared with
//! what it was when the entry began, and a run that grew it by more than the allowance (3 GiB, `WEBFOLD_JS_MEMORY_MB`) is
//! aborted with [`MEMORY_ABORT_MESSAGE`]. That is the backstop under the length caps and under the reference cycles
//! `cycles.rs` does not reclaim (an object that points to itself): without it a runaway loop that allocates would be
//! bounded by the clock only, which is gigabytes.
//!
//! Configuration: [`ENV_VAR`] (`WEBFOLD_JS_BUDGET_MS`, read when an engine is created) and
//! `Engine::set_js_budget_ms`. `0` means no limit.

use std::cell::Cell;
use std::time::{Duration, Instant};

/// The default budget of one entry, in milliseconds.
pub const DEFAULT_BUDGET_MS: u64 = 30_000;
/// The environment variable that overrides [`DEFAULT_BUDGET_MS`] for engines created afterwards.
pub const ENV_VAR: &str = "WEBFOLD_JS_BUDGET_MS";
/// How many interpreter steps pass between two looks at the clock.
pub(super) const CHECK_EVERY: u64 = 4096;
/// The message of the abort (and of the error the CDP client sees).
pub const ABORT_MESSAGE: &str = "Script execution budget exceeded";

/// The message of the abort when a run grew the process past its memory allowance.
pub const MEMORY_ABORT_MESSAGE: &str = "Script execution memory limit exceeded";
/// How much the resident set of the process may grow during one entry, in MiB, by default.
pub const DEFAULT_MEMORY_MB: u64 = 3072;
/// The environment variable that overrides [`DEFAULT_MEMORY_MB`] (`0`: no limit).
pub const MEMORY_ENV_VAR: &str = "WEBFOLD_JS_MEMORY_MB";

/// The memory allowance of one entry, in bytes (`0`: none): [`MEMORY_ENV_VAR`], else the default.
pub(super) fn initial_memory_limit() -> u64 {
    let mb = std::env::var(MEMORY_ENV_VAR).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(DEFAULT_MEMORY_MB);
    mb.saturating_mul(1 << 20)
}

/// The resident set of this process in bytes, where the platform tells (Linux: `/proc/self/statm`); `None` elsewhere,
/// where the memory allowance is not enforced.
pub(super) fn resident_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let s = std::fs::read_to_string("/proc/self/statm").ok()?;
        let pages: u64 = s.split_whitespace().nth(1)?.parse().ok()?;
        Some(pages * 4096)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// The budget a new engine starts with: [`ENV_VAR`] when it holds a number of milliseconds, else the default.
pub fn initial_budget_ms() -> u64 {
    std::env::var(ENV_VAR).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(DEFAULT_BUDGET_MS)
}

thread_local! {
    /// The deadline of the run in progress on this thread, for code that has no interpreter in hand (the regex engine).
    static DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
    /// Set by the regex engine when it stopped on the deadline; taken by the interpreter right after the call.
    static REGEX_TIMED_OUT: Cell<bool> = const { Cell::new(false) };
    /// Set by the regex engine when it stopped because the native stack was nearly used up.
    static REGEX_STACK: Cell<bool> = const { Cell::new(false) };
}

/// Publish (or clear) the deadline of this thread's run.
pub(super) fn set_thread_deadline(d: Option<Instant>) {
    DEADLINE.with(|c| c.set(d));
}

/// The deadline published for this thread's run, if any.
pub(super) fn thread_deadline() -> Option<Instant> {
    DEADLINE.with(Cell::get)
}

/// The deadline in `ms` milliseconds from now (`None` for `0`: no limit).
pub(super) fn deadline_after(ms: u64) -> Option<Instant> {
    (ms != 0).then(|| Instant::now() + Duration::from_millis(ms))
}

/// Has this thread's run passed its deadline?
pub(super) fn thread_deadline_passed() -> bool {
    DEADLINE.with(|c| c.get()).is_some_and(|d| Instant::now() >= d)
}

/// Note that the regex engine gave up on the deadline.
pub(super) fn note_regex_timeout() {
    REGEX_TIMED_OUT.with(|c| c.set(true));
}

/// Did the regex engine give up on the deadline since the last call? (Clears the flag.)
pub(super) fn take_regex_timeout() -> bool {
    REGEX_TIMED_OUT.with(|c| c.replace(false))
}

/// Note that the regex engine gave up because the native stack was nearly used up.
pub(super) fn note_regex_stack() {
    REGEX_STACK.with(|c| c.set(true));
}

/// Did the regex engine give up on the stack since the last call? (Clears the flag.)
pub(super) fn take_regex_stack() -> bool {
    REGEX_STACK.with(|c| c.replace(false))
}
