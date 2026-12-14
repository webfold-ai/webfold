//! Stackful coroutines under generators and async functions.
//!
//! The evaluator is a tree walker: a JavaScript call is a chain of Rust frames. A generator that stops at `yield`, or an
//! async function that stops at `await`, has to keep those frames while the rest of the program runs, so each such body runs
//! on a coroutine of its own: a separate native stack that `resume` switches to and `suspend` switches back from, on the same
//! thread, in a few instructions.
//!
//! Three things make that safe here.
//!
//! 1. **The interpreter has one address per world.** The parked frames hold `&mut Interp`, and a later run builds a new
//!    interpreter. Every run builds it in the same slot of the page's world (`world::Slot`, `InterpGuard`), so the references
//!    stay valid and each frame sees the new run's `engine`, `env` and `world` the next time it looks. A coroutine remembers
//!    the slot it was made in and refuses to resume under another one (the world was replaced).
//! 2. **The stack guard follows the stack.** Recursion is stopped by a floor address (`Interp::stack_floor`, `stack.rs`).
//!    `resume` installs the coroutine's own floor and puts the caller's back when the coroutine parks or finishes, so deep
//!    recursion inside a generator is a `RangeError` and never a fault on the guard page.
//! 3. **Nothing of a run crosses a park.** At a `yield` or `await` the coroutine's Rust frames hold only evaluator state
//!    (scopes, partial results); the interpreter's stacks (`fn_stack`, `scope_stack`, `call_pos`, `depth`) are pushed and
//!    popped by the callers around the body, never by frames inside it.
//!
//! A body runs from its first `resume` to its first park inside the call that started it, as JavaScript requires; what
//! happens after a park is the business of `generators.rs` (the `next`/`return`/`throw` protocol) and `async_fn.rs`
//! (promise reactions and the async generator's request queue).

use super::eval::*;
use super::value::*;
#[cfg(feature = "js-coroutines")]
use corosensei::stack::{DefaultStack, Stack};
#[cfg(feature = "js-coroutines")]
use corosensei::{Coroutine, CoroutineResult, Yielder};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
#[cfg(feature = "js-coroutines")]
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(feature = "js-coroutines")]
use std::sync::Mutex;

/// Virtual size of a coroutine's stack (committed as it is touched). A smaller one is tried when this cannot be mapped.
#[cfg(feature = "js-coroutines")]
const CO_STACK: usize = 64 << 20;
#[cfg(feature = "js-coroutines")]
const CO_STACK_SMALL: usize = 4 << 20;
/// Coroutines alive at once: a page that parks more than this many bodies gets a `RangeError` for the next one.
#[cfg(feature = "js-coroutines")]
const MAX_LIVE: usize = 6_000;
/// Finished coroutines' stacks kept for the next body.
#[cfg(feature = "js-coroutines")]
const POOL_MAX: usize = 16;

#[cfg(feature = "js-coroutines")]
static LIVE: AtomicUsize = AtomicUsize::new(0);

#[cfg(feature = "js-coroutines")]
struct PooledStack(DefaultStack);
// SAFETY: a stack is plain memory; it is used by one coroutine at a time, under the engine's lock.
#[cfg(feature = "js-coroutines")]
unsafe impl Send for PooledStack {}
#[cfg(feature = "js-coroutines")]
static POOL: Mutex<Vec<PooledStack>> = Mutex::new(Vec::new());

/// What a `resume` hands to the parked body.
pub(super) enum Wake {
    /// `next(v)`, or the value an awaited promise fulfilled with.
    Next(V),
    /// `throw(e)`, or the reason an awaited promise was rejected for.
    Throw(V),
    /// `return(v)`: the body unwinds through its `finally` blocks.
    Return(V),
}

/// Why a body stopped.
pub(super) enum Park {
    /// A `yield`.
    Yield(V),
    /// An `await`: the reactions that resume it are already registered.
    Await,
}

/// What a `resume` came back with.
pub(super) enum Resumed {
    #[cfg_attr(not(feature = "js-coroutines"), allow(dead_code))]
    Parked(Park),
    Done(R),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum CoKind {
    Async,
    Generator,
    AsyncGenerator,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum CoState {
    /// Made, not yet resumed.
    Start,
    /// Parked at a `yield` (or an `await`).
    #[cfg_attr(not(feature = "js-coroutines"), allow(dead_code))]
    Suspended,
    /// Between a `resume` and the next park.
    Running,
    Done,
}

#[cfg(feature = "js-coroutines")]
type Co = Coroutine<Wake, Park, R, DefaultStack>;

#[cfg(not(feature = "js-coroutines"))]
type BodyFn = Box<dyn FnOnce(&mut Interp<'static>, Wake) -> R>;

#[cfg(feature = "js-coroutines")]
pub(super) struct CoCell {
    co: RefCell<Option<Co>>,
    yielder: Cell<*const Yielder<Wake, Park>>,
    pub(super) state: Cell<CoState>,
    pub(super) kind: CoKind,
    /// The body is strict code.
    strict: bool,
    /// The interpreter slot the frames use.
    slot: *const (),
    /// The recursion floor of this coroutine's stack, and its size.
    floor: usize,
    size: usize,
    /// An async function's result promise.
    pub(super) promise: RefCell<V>,
    /// An async generator: the requests not yet answered `(wake, promise)`, and whether the body is running or awaiting.
    pub(super) queue: RefCell<std::collections::VecDeque<(Wake, V)>>,
    pub(super) busy: Cell<bool>,
}

/// Without `js-coroutines`, `corosensei` is not compiled in: synchronous async functions still run to completion on the
/// caller's stack, while any `yield` or `await` that tries to suspend returns `Ctl::Unsupported`.
#[cfg(not(feature = "js-coroutines"))]
pub(super) struct CoCell {
    body: RefCell<Option<BodyFn>>,
    pub(super) state: Cell<CoState>,
    pub(super) kind: CoKind,
    strict: bool,
    pub(super) promise: RefCell<V>,
    pub(super) queue: RefCell<std::collections::VecDeque<(Wake, V)>>,
    pub(super) busy: Cell<bool>,
}

impl CoCell {
    /// Drop the coroutine: a body that has not finished is unwound, running its frames' destructors (never its JavaScript).
    pub(super) fn take_coroutine(&self) {
        #[cfg(feature = "js-coroutines")]
        {
            let co = self.co.borrow_mut().take();
            drop(co);
        }
        #[cfg(not(feature = "js-coroutines"))]
        {
            let body = self.body.borrow_mut().take();
            drop(body);
        }
    }
}

#[cfg(feature = "js-coroutines")]
impl Drop for CoCell {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::Relaxed);
        // a body that never finished is unwound (its frames' destructors run) when the coroutine drops; its stack is
        // freed rather than pooled, being in an unknown state
    }
}

#[cfg(feature = "js-coroutines")]
fn stack_take() -> Option<DefaultStack> {
    if let Some(PooledStack(s)) = POOL.lock().ok().and_then(|mut p| p.pop()) {
        return Some(s);
    }
    DefaultStack::new(CO_STACK)
        .or_else(|_| DefaultStack::new(CO_STACK_SMALL))
        .ok()
}

#[cfg(feature = "js-coroutines")]
fn stack_give(s: DefaultStack) {
    if let Ok(mut p) = POOL.lock() {
        if p.len() < POOL_MAX {
            p.push(PooledStack(s));
        }
    }
}

impl Interp<'_> {
    /// A coroutine that will run `body` (given the first wake) on a stack of its own (or synchronously without `js-coroutines`).
    #[cfg(feature = "js-coroutines")]
    pub(super) fn co_new(
        &mut self,
        kind: CoKind,
        strict: bool,
        body: impl FnOnce(&mut Interp<'static>, Wake) -> R + 'static,
    ) -> R<Rc<CoCell>> {
        if LIVE.load(Ordering::Relaxed) >= MAX_LIVE {
            return throw(self, "RangeError", "Maximum call stack size exceeded");
        }
        let Some(stack) = stack_take() else {
            return throw(self, "RangeError", "Maximum call stack size exceeded");
        };
        let limit = stack.limit().get();
        let size = stack.base().get() - limit;
        let floor = super::stack::floor_for(limit, size);
        let slot = self as *mut Interp<'_> as *mut Interp<'static>;
        let cell = Rc::new(CoCell {
            co: RefCell::new(None),
            yielder: Cell::new(std::ptr::null()),
            state: Cell::new(CoState::Start),
            kind,
            strict,
            slot: slot as *const (),
            floor,
            size,
            promise: RefCell::new(V::Undef),
            queue: RefCell::new(std::collections::VecDeque::new()),
            busy: Cell::new(false),
        });
        LIVE.fetch_add(1, Ordering::Relaxed);
        let me = Rc::as_ptr(&cell);
        let co: Co = Coroutine::with_stack(stack, move |y: &Yielder<Wake, Park>, first: Wake| {
            // SAFETY: the cell outlives its coroutine (the coroutine is a field of it and is dropped with it), and the
            // yielder lives as long as the body runs.
            unsafe { (*me).yielder.set(y as *const _) };
            // SAFETY: `slot` is the interpreter of this world, built in the same place for every run (see the module docs).
            let it = unsafe { &mut *slot };
            body(it, first)
        });
        *cell.co.borrow_mut() = Some(co);
        Ok(cell)
    }

    #[cfg(not(feature = "js-coroutines"))]
    pub(super) fn co_new(
        &mut self,
        kind: CoKind,
        strict: bool,
        body: impl FnOnce(&mut Interp<'static>, Wake) -> R + 'static,
    ) -> R<Rc<CoCell>> {
        Ok(Rc::new(CoCell {
            body: RefCell::new(Some(Box::new(body))),
            state: Cell::new(CoState::Start),
            kind,
            strict,
            promise: RefCell::new(V::Undef),
            queue: RefCell::new(std::collections::VecDeque::new()),
            busy: Cell::new(false),
        }))
    }

    /// Run the body until it parks or finishes. `Err` only when the body cannot be resumed (it is running, or belongs to
    /// another interpreter slot).
    #[cfg(feature = "js-coroutines")]
    pub(super) fn co_resume(&mut self, cell: &Rc<CoCell>, wake: Wake) -> R<Resumed> {
        match cell.state.get() {
            CoState::Running => return self.type_error("Generator is already running"),
            CoState::Done => return Ok(Resumed::Done(Ok(V::Undef))),
            CoState::Start | CoState::Suspended => {}
        }
        if cell.slot != self as *mut Interp<'_> as *const () {
            cell.state.set(CoState::Done);
            cell.co.borrow_mut().take();
            return throw(
                self,
                "Error",
                "this generator or async function belongs to a document that was replaced",
            );
        }
        let Some(mut co) = cell.co.borrow_mut().take() else {
            return Ok(Resumed::Done(Ok(V::Undef)));
        };
        cell.state.set(CoState::Running);
        let saved_floor = std::mem::replace(&mut self.stack_floor, cell.floor);
        let saved_guard = super::stack::swap_floor(cell.floor, cell.size);
        let saved_strict = std::mem::replace(&mut self.strict, cell.strict);
        self.co_stack.push(cell.clone());
        let out = co.resume(wake);
        self.co_stack.pop();
        self.strict = saved_strict;
        super::stack::swap_floor(saved_guard.0, saved_guard.1);
        self.stack_floor = saved_floor;
        std::hint::black_box(&mut *self);
        match out {
            CoroutineResult::Yield(p) => {
                cell.state.set(CoState::Suspended);
                *cell.co.borrow_mut() = Some(co);
                Ok(Resumed::Parked(p))
            }
            CoroutineResult::Return(r) => {
                cell.state.set(CoState::Done);
                stack_give(co.into_stack());
                Ok(Resumed::Done(r))
            }
        }
    }

    #[cfg(not(feature = "js-coroutines"))]
    pub(super) fn co_resume(&mut self, cell: &Rc<CoCell>, wake: Wake) -> R<Resumed> {
        match cell.state.get() {
            CoState::Running => return self.type_error("Generator is already running"),
            CoState::Done => return Ok(Resumed::Done(Ok(V::Undef))),
            CoState::Start | CoState::Suspended => {}
        }
        let Some(body) = cell.body.borrow_mut().take() else {
            cell.state.set(CoState::Done);
            return Ok(Resumed::Done(Ok(V::Undef)));
        };
        cell.state.set(CoState::Running);
        let saved_strict = std::mem::replace(&mut self.strict, cell.strict);
        self.co_stack.push(cell.clone());
        // SAFETY: `body` runs synchronously to completion before returning here and never parks (`co_suspend` returns
        // `Ctl::Unsupported`), so `it` does not outlive `self`.
        let it = unsafe { &mut *(self as *mut Interp<'_> as *mut Interp<'static>) };
        let r = body(it, wake);
        self.co_stack.pop();
        self.strict = saved_strict;
        cell.state.set(CoState::Done);
        Ok(Resumed::Done(r))
    }

    /// Park the running body, handing `p` to whoever resumed it; returns what it is resumed with.
    #[cfg(feature = "js-coroutines")]
    #[inline(never)]
    pub(super) fn co_suspend(&mut self, p: Park) -> R<Wake> {
        let Some(cell) = self.co_stack.last().cloned() else {
            return Err(Ctl::Unsupported(
                "yield or await outside a generator or async function".into(),
            ));
        };
        let y = cell.yielder.get();
        // the frames above this one keep running on a later run's interpreter: nothing is cached across the switch
        std::hint::black_box(&mut *self);
        // SAFETY: `y` is the yielder of the coroutine this code runs on (set when its body started, `co_new`).
        let w = unsafe { (*y).suspend(p) };
        std::hint::black_box(&mut *self);
        Ok(w)
    }

    #[cfg(not(feature = "js-coroutines"))]
    pub(super) fn co_suspend(&mut self, _p: Park) -> R<Wake> {
        if self.co_stack.is_empty() {
            return Err(Ctl::Unsupported(
                "yield or await outside a generator or async function".into(),
            ));
        }
        Err(Ctl::Unsupported(
            "suspending generators and async functions require the js-coroutines feature".into(),
        ))
    }

    /// The coroutine the running code is the body of.
    pub(super) fn co_current(&self) -> Option<Rc<CoCell>> {
        self.co_stack.last().cloned()
    }
}
