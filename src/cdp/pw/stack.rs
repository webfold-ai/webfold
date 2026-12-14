//! The native stack under the interpreter.
//!
//! The evaluator is a tree walker: a JavaScript call is a chain of Rust frames, so the JavaScript call depth is bounded
//! by the native stack. Two things make a deep recursion safe.
//!
//! 1. **A big stack.** The threads that run page script (tokio workers, test threads) have the 2 MiB of an ordinary thread.
//!    Every top-level entry into the interpreter goes through [`on_big_stack`], which runs it on a thread with
//!    [`BIG_STACK`] bytes of *virtual* stack (the kernel commits a page only when it is touched, so an idle entry costs
//!    nothing but the address space). If such a thread cannot be had (a container with a tight address-space limit) a
//!    smaller one is tried, and last of all the entry runs where it is, with a guard computed from that thread's real stack.
//! 2. **A guard that reads the stack pointer.** Every place that can recurse on data a page controls (the evaluator at
//!    every step, the parser, `JSON`, `toString`, `flat`, the value converters) asks [`low`] whether the stack pointer is
//!    within [`reserve`] of the end of the stack and, if so, stops with a `RangeError` (or a `SyntaxError` in the parser).
//!    So a hostile page can lower the depth the engine reaches but can never overflow the native stack.
//!
//! The JavaScript call-depth limit (`MAX_CALL_DEPTH` in `eval.rs`) is derived from the measured cost of a call level, see
//! the numbers there and in `docs/interpreter-limits.md`.

use std::cell::Cell;

/// The virtual stack of the thread an entry runs on.
pub(super) const BIG_STACK: usize = 512 << 20;
/// Smaller stacks tried when [`BIG_STACK`] cannot be mapped.
const FALLBACK_STACKS: [usize; 2] = [64 << 20, 16 << 20];
/// A stack at least this big is "big": a nested entry runs on it as it is.
const BIG_ENOUGH: usize = 8 << 20;

thread_local! {
    /// The lowest address recursion may reach on this thread (`0`: unknown, no guard).
    static FLOOR: Cell<usize> = const { Cell::new(0) };
    /// The size of the stack the floor was derived from.
    static SIZE: Cell<usize> = const { Cell::new(0) };
}

/// An address in the current frame.
#[inline(always)]
pub(super) fn sp() -> usize {
    let marker = 0u8;
    std::hint::black_box(&marker) as *const u8 as usize
}

/// How much of a stack of `size` bytes is kept free below the guard for the code between two checks (a builtin, a
/// sort, a regex step) and for raising the error: a quarter of a small stack, at most 4 MiB.
fn reserve_for(size: usize) -> usize {
    (size / 4).min(4 << 20)
}

/// The lowest address the guard allows on this thread (`0`: unknown).
#[inline]
pub(super) fn floor() -> usize {
    FLOOR.with(Cell::get)
}

/// Is the stack about to run out? (Always `false` where the stack's extent is unknown.)
#[inline]
pub(super) fn low() -> bool {
    let f = floor();
    f != 0 && sp() < f
}

/// Bytes of stack left above the guard (`usize::MAX` where unknown).
pub(super) fn headroom() -> usize {
    let f = floor();
    if f == 0 {
        usize::MAX
    } else {
        sp().saturating_sub(f)
    }
}

/// The floor for a stack of `size` bytes whose lowest usable address is `limit` (a coroutine's stack, `coro.rs`).
#[cfg(feature = "js-coroutines")]
pub(super) fn floor_for(limit: usize, size: usize) -> usize {
    limit.saturating_add(reserve_for(size))
}

/// Make `floor` the guard of this thread for a coroutine that is about to run on a stack of `size` bytes; returns the guard
/// it replaces, to be put back when the coroutine parks. Not inlined: the thread-local addresses are never held across a switch.
#[cfg(feature = "js-coroutines")]
#[inline(never)]
pub(super) fn swap_floor(floor: usize, size: usize) -> (usize, usize) {
    let old = (FLOOR.with(Cell::get), SIZE.with(Cell::get));
    FLOOR.with(|c| c.set(floor));
    SIZE.with(|c| c.set(size));
    old
}

/// Install the guard for a thread whose stack is `size` bytes and whose top is about here.
fn install(size: usize) {
    let top = sp();
    FLOOR.with(|c| c.set(top.saturating_sub(size).saturating_add(reserve_for(size))));
    SIZE.with(|c| c.set(size));
}

/// The extent of the stack of the thread this runs on, if the platform says.
#[cfg(target_os = "linux")]
fn native_stack_size() -> Option<usize> {
    #[repr(C, align(8))]
    struct Attr([u64; 16]);
    extern "C" {
        fn pthread_self() -> usize;
        fn pthread_getattr_np(thread: usize, attr: *mut Attr) -> i32;
        fn pthread_attr_getstack(attr: *const Attr, addr: *mut *mut u8, size: *mut usize) -> i32;
        fn pthread_attr_destroy(attr: *mut Attr) -> i32;
    }
    let mut attr = Attr([0; 16]);
    let mut addr: *mut u8 = std::ptr::null_mut();
    let mut size = 0usize;
    // SAFETY: `attr` is larger than any `pthread_attr_t`; the calls only fill it and read it back.
    let ok = unsafe {
        if pthread_getattr_np(pthread_self(), &mut attr) != 0 {
            return None;
        }
        let r = pthread_attr_getstack(&attr, &mut addr, &mut size);
        pthread_attr_destroy(&mut attr);
        r == 0
    };
    // the usable part is what lies between the stack's low end and where this frame is
    let low = addr as usize;
    (ok && size > 0 && sp() > low).then(|| sp() - low)
}

#[cfg(not(target_os = "linux"))]
fn native_stack_size() -> Option<usize> {
    None
}

/// Make sure this thread has a guard: one derived from its real stack when the platform tells, else a conservative
/// 512 KiB below the current frame.
pub(super) fn ensure_guard() {
    if floor() != 0 {
        return;
    }
    install(native_stack_size().unwrap_or(512 << 10));
}

/// A closure that may cross to the scoped thread: the caller blocks until the thread is done, so nothing runs on two
/// threads at once, and the reference counts inside are never touched concurrently.
struct Handoff<T>(T);
// SAFETY: see above; the interpreter's values are `Rc`s used by one thread at a time, with a join in between.
unsafe impl<T> Send for Handoff<T> {}

/// Run `f`, a top-level entry into the interpreter, on a thread with a big stack (or on this one when it already is on
/// one, or when no such thread can be had). Panics inside `f` are carried back to the caller.
pub(in crate::cdp) fn on_big_stack<R>(f: impl FnOnce() -> R) -> R {
    if floor() != 0 && SIZE.with(Cell::get) >= BIG_ENOUGH && headroom() >= BIG_ENOUGH {
        return f();
    }
    let live = super::bytes::live_now();
    let mut slot = Some(Handoff(f));
    for size in std::iter::once(BIG_STACK).chain(FALLBACK_STACKS) {
        let taken = &mut slot;
        let out = std::thread::scope(|s| {
            let job = Handoff((taken, live));
            let spawned = std::thread::Builder::new()
                .name("webfold-js".into())
                .stack_size(size)
                .spawn_scoped(s, move || {
                    let job = job;
                    let (taken, live) = job.0;
                    let f = taken.take().expect("the entry is run once").0;
                    install(size);
                    super::bytes::set_live_now(live);
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
                    let live = super::bytes::live_now();
                    Handoff((r, live))
                });
            match spawned {
                Ok(h) => Some(h.join()),
                Err(_) => None,
            }
        });
        match out {
            Some(Ok(Handoff((Ok(r), live)))) => {
                super::bytes::set_live_now(live);
                return r;
            }
            Some(Ok(Handoff((Err(panic), live)))) => {
                super::bytes::set_live_now(live);
                std::panic::resume_unwind(panic);
            }
            Some(Err(panic)) => std::panic::resume_unwind(panic),
            None => continue,
        }
    }
    // no thread to be had: run here, guarded by this thread's own stack
    ensure_guard();
    (slot.take().expect("the entry was not run").0)()
}
