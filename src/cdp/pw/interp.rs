//! The interpreter's state: scopes, control flow, the run environment and `Interp` itself (the evaluator is `eval.rs`).

use super::objects::Found;
use super::value::*;
use crate::engine::Engine;
use std::rc::Rc;

pub(super) enum Ctl {
    Throw(V),
    Return(V),
    Break(Option<Rc<str>>),
    Continue(Option<Rc<str>>),
    /// Syntax or a host feature the interpreter does not implement. Never a silent success.
    Unsupported(String),
    /// The run was stopped by the host (the time budget, see `budget.rs`). Not a JavaScript exception: no `catch` sees it.
    Abort(&'static str),
}

pub(super) type R<T = V> = Result<T, Ctl>;

pub(super) enum Step {
    Next,
    Break,
    Fail(Ctl),
}

/// What a loop does with the outcome of one pass over its body: `continue` and `break` aimed at it (unlabelled, or
/// labelled with one of its own labels) are its business; anything else leaves it.
pub(super) fn loop_step(labels: &[Rc<str>], r: R<()>) -> Step {
    match r {
        Ok(()) | Err(Ctl::Continue(None)) => Step::Next,
        Err(Ctl::Continue(Some(l))) if labels.contains(&l) => Step::Next,
        Err(Ctl::Break(None)) => Step::Break,
        Err(Ctl::Break(Some(l))) if labels.contains(&l) => Step::Break,
        Err(e) => Step::Fail(e),
    }
}

/// Page-level facts the host objects need, gathered before the script runs.
pub(in crate::cdp) struct Env {
    pub(in crate::cdp) page: u64,
    pub(in crate::cdp) viewport: (i64, i64),
    pub(in crate::cdp) scroll: (i64, i64),
    pub(in crate::cdp) media: crate::css::MediaFeatures,
    pub(in crate::cdp) url: String,
    pub(in crate::cdp) device_scale_factor: f64,
    pub(in crate::cdp) user_agent: String,
    /// `document.hasFocus()`.
    pub(in crate::cdp) has_focus: bool,
}

pub(super) struct Interp<'a> {
    /// The running code is strict (the innermost function's or the script's `'use strict'`).
    pub strict: bool,
    pub engine: &'a mut Engine,
    pub env: Env,
    pub global: ScopeRef,
    /// The page's persistent world, lent for this run (returned to the page on drop).
    pub world: Option<super::world::World>,
    /// A `confirm`/`prompt` may stop this run to be replayed once the client answers (event dispatches only).
    pub can_suspend: bool,
    pub(super) steps: u64,
    pub(super) depth: usize,
    /// Rich layout, computed on first use and dropped when the document changes.
    pub layout: Option<(Vec<crate::layout::ElementRect>, (i64, i64))>,
    /// Scroll offset the script asked for (written back to the page state by the caller).
    pub scroll_request: Option<(i64, i64)>,
    /// Element whose whole value the script selected (`input.select()`); written back to the page.
    pub selection_request: Option<Option<usize>>,
    /// Functions being run, innermost last (`fn.caller`).
    pub fn_stack: Vec<V>,
    /// The scope each of those functions runs in (for the debugger's call frames).
    pub scope_stack: Vec<ScopeRef>,
    /// A debugger client is attached: statements are checked for pauses.
    pub dbg_active: bool,
    /// Where the running statement is: `(script tag, line)`.
    pub cur_pos: (u32, u32),
    /// `cur_pos` of each caller at the time of its call, outermost first.
    pub call_pos: Vec<(u32, u32)>,
    /// Labels written on the loop statement about to run (`outer: for (...)`).
    pub(super) pending_labels: Vec<Rc<str>>,
    /// A CPU profile is running: the call stack is sampled as steps go by.
    pub profiling: bool,
    /// The step count at which the clock is looked at next (`0`: every step, once the run is aborted).
    pub(super) next_check: u64,
    /// The instant this run's budget runs out (`None`: no limit).
    pub(super) deadline: Option<std::time::Instant>,
    /// The deadline of the run this one is nested in (an interpreter for another window), put back when this one ends.
    pub(super) outer_deadline: Option<std::time::Instant>,
    /// The budget of one entry, in milliseconds (`0`: no limit).
    pub(super) budget_ms: u64,
    /// The budget ran out: every further step fails at once.
    pub(super) aborted: bool,
    /// What the abort says: the time budget, or the memory allowance.
    pub(super) abort_msg: &'static str,
    /// How much the resident set may grow in one entry (`0`: no limit), the size it had when the entry began, and a
    /// count of clock looks (memory is looked at every eighth).
    pub(super) memory_limit: u64,
    pub(super) memory_base: u64,
    pub(super) mem_looks: u8,
    /// The lowest stack address recursion may reach (`0`: no guard): below it a step throws `RangeError`.
    pub(super) stack_floor: usize,
    /// Levels of native recursion on page data in progress (see `MAX_NEST`).
    pub(super) nest: usize,
    /// An exception a builtin could not return at once (the regex engine ran out of stack); thrown when it returns.
    pub(super) deferred: Option<V>,
    /// The arrays `toString` is inside of, so a cycle joins as an empty string instead of recursing for ever.
    pub(super) join_stack: Vec<*const Obj>,
    /// The coroutines running, innermost last (a generator body or async function between its `resume` and its next park).
    pub(super) co_stack: Vec<Rc<super::coro::CoCell>>,
}

/// An interpreter for one run. It lives in a slot of the page's world (`world::Slot`) rather than on the caller's stack:
/// a generator or async function that parked in an earlier run keeps its Rust frames, and those frames hold `&mut Interp`.
/// They stay valid because every run builds its interpreter in that same slot.
pub(super) struct InterpGuard<'a> {
    ptr: *mut Interp<'static>,
    _engine: std::marker::PhantomData<&'a mut Engine>,
}

impl<'a> std::ops::Deref for InterpGuard<'a> {
    type Target = Interp<'a>;
    fn deref(&self) -> &Interp<'a> {
        // SAFETY: the slot holds a live `Interp` from `Interp::new` until this guard drops.
        unsafe { &*(self.ptr as *const Interp<'a>) }
    }
}

impl<'a> std::ops::DerefMut for InterpGuard<'a> {
    fn deref_mut(&mut self) -> &mut Interp<'a> {
        // SAFETY: as in `deref`; the guard is the only handle on the interpreter between runs.
        unsafe { &mut *(self.ptr as *mut Interp<'a>) }
    }
}

impl Drop for InterpGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: the slot holds a live `Interp` (written by `Interp::new`), dropped here exactly once; the slot's memory
        // stays allocated for the next run.
        unsafe { std::ptr::drop_in_place(self.ptr) };
    }
}

/// How deep native recursion on page data may go (`toString` of nested arrays, a `JSON` reviver, `flat`).
pub(super) const MAX_NEST: usize = 5000;

pub(super) use super::scope::{Scope, ScopeRef};
pub(super) use super::coerce::{num_binop, plain_own};

pub(super) fn throw<T>(interp: &Interp<'_>, name: &str, msg: &str) -> R<T> {
    Err(Ctl::Throw(interp.make_error(name, msg)))
}

impl<'a> Interp<'a> {
    pub(super) fn new(engine: &'a mut Engine, env: Env) -> InterpGuard<'a> {
        let world = engine
            .take_world(env.page)
            .map(|b| *b.0)
            .unwrap_or_else(super::world::World::new);
        let global = world.global.clone();
        let profiling = world.profile.is_some();
        let dbg_active = world.dbg.enabled && !world.dbg.skip_all && engine.has_pause_hub();
        super::stack::ensure_guard();
        let budget_ms = engine.js_budget_ms();
        let memory_limit = super::budget::initial_memory_limit();
        let deadline = super::budget::deadline_after(budget_ms);
        let outer_deadline = super::budget::thread_deadline();
        super::budget::set_thread_deadline(deadline);
        // the interpreter is built in the world's own slot, so a suspended coroutine finds it at the same address on
        // the next entry (see `coro.rs`)
        let slot = world.slot.ptr();
        let it = Interp {
            strict: false,
            engine,
            env,
            global,
            world: Some(world),
            can_suspend: false,
            steps: 0,
            depth: 0,
            fn_stack: Vec::new(),
            scope_stack: Vec::new(),
            dbg_active,
            cur_pos: (0, 0),
            call_pos: Vec::new(),
            layout: None,
            scroll_request: None,
            selection_request: None,
            pending_labels: Vec::new(),
            profiling,
            next_check: super::budget::CHECK_EVERY,
            deadline,
            outer_deadline,
            budget_ms,
            aborted: false,
            abort_msg: super::budget::ABORT_MESSAGE,
            memory_limit,
            memory_base: if memory_limit == 0 { 0 } else { super::budget::resident_bytes().unwrap_or(0) },
            mem_looks: 0,
            stack_floor: super::stack::floor(),
            nest: 0,
            deferred: None,
            join_stack: Vec::new(),
            co_stack: Vec::new(),
        };
        // SAFETY: the slot is allocated for an `Interp` and holds none now (the last one was dropped in place when its
        // guard went); the lifetime is erased in the slot and put back by the guard's `Deref`.
        unsafe { std::ptr::write(slot as *mut Interp<'a>, it) };
        InterpGuard { ptr: slot, _engine: std::marker::PhantomData }
    }

    /// Enter one level of native recursion on page data; `RangeError` when it is too deep or the stack nearly used up.
    pub(super) fn nest_enter(&mut self) -> R<()> {
        self.nest += 1;
        if self.nest > MAX_NEST || super::stack::low() {
            self.nest -= 1;
            return throw(self, "RangeError", "Maximum call stack size exceeded");
        }
        Ok(())
    }

    pub(super) fn nest_leave(&mut self) {
        self.nest -= 1;
    }

    /// Start a fresh budget: a new entry (the next script of a document, the next timer callback) after a run that may
    /// have used the old one up.
    pub(super) fn reset_budget(&mut self) {
        self.deadline = super::budget::deadline_after(self.budget_ms);
        super::budget::set_thread_deadline(self.deadline);
        self.aborted = false;
        self.abort_msg = super::budget::ABORT_MESSAGE;
        if self.memory_limit != 0 {
            self.memory_base = super::budget::resident_bytes().unwrap_or(0);
        }
        self.next_check = self.steps + super::budget::CHECK_EVERY;
    }

    pub(super) fn aborted(&self) -> bool {
        self.aborted
    }

    /// An outcome that is `Ok` although the run was stopped inside a builtin (a regex past the deadline or the stack)
    /// is the stop, not the value.
    pub(super) fn stopped_outcome(&mut self, outcome: R) -> R {
        if outcome.is_ok() {
            if self.aborted {
                return Err(Ctl::Abort(self.abort_msg));
            }
            if let Some(e) = self.deferred.take() {
                return Err(Ctl::Throw(e));
            }
        }
        outcome
    }

    /// Stop the run: this step and every later one fails with `Ctl::Abort` until the budget is reset.
    pub(super) fn trip_budget(&mut self) {
        self.aborted = true;
        self.next_check = 0;
    }

    pub(super) fn make_error(&self, name: &str, msg: &str) -> V {
        let o = Obj::new(Kind::Error);
        let v = V::Obj(o);
        v.set_own("name", V::str(name));
        v.set_own("message", V::str(msg));
        v.set_own("stack", V::str(&format!("{name}: {msg}")));
        v
    }

    /// `new Error(message, { cause })`, and `new AggregateError(errors, message, { cause })`.
    pub(super) fn error_construct(&mut self, name: &str, args: &[V]) -> R {
        let (msg_at, opts_at) = if name == "AggregateError" { (1, 2) } else { (0, 1) };
        let msg = match args.get(msg_at) {
            Some(v) if !matches!(v, V::Undef) => self.to_str(v)?,
            _ => String::new(),
        };
        let e = self.make_error(name, &msg);
        if let Some(cause) = args.get(opts_at).and_then(|o| o.own("cause")) {
            e.set_own("cause", cause);
        }
        if name == "AggregateError" {
            let errors = match args.first() {
                Some(v) if !v.is_nullish() => self.iterate(v)?,
                _ => vec![],
            };
            e.set_own("errors", V::array(errors));
        }
        Ok(e)
    }

    pub(super) fn type_error<T>(&self, msg: &str) -> R<T> {
        throw(self, "TypeError", msg)
    }

    /// One step of the evaluator: the step counter (kept for the CPU profiler) and, every `CHECK_EVERY` steps, the clock.
    #[inline]
    pub(super) fn tick(&mut self) -> R<()> {
        self.steps += 1;
        if self.profiling {
            self.profile_tick();
        }
        if self.steps >= self.next_check {
            return self.slow_tick();
        }
        // the native stack: a deep recursion ends in a RangeError, never in a crash
        if super::stack::sp() < self.stack_floor {
            return throw(self, "RangeError", "Maximum call stack size exceeded");
        }
        Ok(())
    }

    #[cold]
    #[inline(never)]
    pub(super) fn slow_tick(&mut self) -> R<()> {
        if !self.aborted {
            self.next_check = self.steps + super::budget::CHECK_EVERY;
            if matches!(self.deadline, Some(d) if std::time::Instant::now() >= d) {
                self.trip_budget();
            } else if self.memory_limit != 0 {
                self.mem_looks = self.mem_looks.wrapping_add(1);
                if self.mem_looks % 8 == 0 && super::budget::resident_bytes().is_some_and(|r| r > self.memory_base + self.memory_limit) {
                    self.abort_msg = super::budget::MEMORY_ABORT_MESSAGE;
                    self.trip_budget();
                }
            }
            if !self.aborted {
                return Ok(());
            }
        }
        Err(Ctl::Abort(self.abort_msg))
    }
}

impl Drop for Interp<'_> {
    fn drop(&mut self) {
        super::budget::set_thread_deadline(self.outer_deadline);
        if let Some(world) = self.world.take() {
            self.engine
                .put_world(self.env.page, crate::cdp::WorldBox(Box::new(world)));
        }
    }
}

