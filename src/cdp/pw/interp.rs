//! The interpreter's state: scopes, control flow, the run environment and `Interp` itself (the evaluator is `eval.rs`).

use super::value::*;
use crate::engine::Engine;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub(super) struct Scope {
    pub(super) vars: RefCell<HashMap<Rc<str>, V>>,
    pub(super) parent: Option<ScopeRef>,
    /// A function (or global) scope: where `var` declarations land.
    pub(super) is_fn: std::cell::Cell<bool>,
    /// Module import bindings: a name here reads the named variable of another module's scope each time (a live
    /// binding), and cannot be assigned.
    pub(super) aliases: RefCell<HashMap<Rc<str>, (ScopeRef, Rc<str>)>>,
}

pub(super) type ScopeRef = Rc<Scope>;

impl Drop for Scope {
    /// A scope does not free what it holds recursively (see `value.rs`, "freeing deep structures").
    fn drop(&mut self) {
        let mut queued = false;
        for v in self.vars.get_mut().values_mut() {
            queued |= doom_value(v);
        }
        if let Some(p) = self.parent.as_mut() {
            queued |= doom_scope(p);
        }
        if queued {
            drain_doomed();
        }
    }
}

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
    /// Function coverage is on: each call of a page-script function is recorded (see `coverage.rs`).
    pub(super) coverage_on: bool,
    /// The step count at which the clock is looked at next (`0`: every step, once the run is aborted).
    pub(super) next_check: u64,
    /// The instant this run's budget runs out (`None`: no limit).
    pub(super) deadline: Option<std::time::Instant>,
    /// The budget of one entry, in milliseconds (`0`: no limit).
    pub(super) budget_ms: u64,
    /// The trace flags (`Engine::js_trace`) of this run.
    pub(super) trace: u8,
    /// The budget ran out: every further step fails at once.
    pub(super) aborted: bool,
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

/// The JavaScript call depth at which a call throws `RangeError: Maximum call stack size exceeded` (Chrome's is about
/// 10,800 frames for a trivial function).
///
/// Measured native stack per JavaScript call level (`measure_stack_cost` in `tests/interp_limits.rs`, which lifts this
/// limit and counts how deep a recursion gets before the stack guard stops it on the 512 MiB entry stack, `stack.rs`):
///
/// | shape of the recursion      | debug build  | optimised build |
/// |-----------------------------|--------------|-----------------|
/// | `function f(){f()}`         | ~23 KB/level | (see below)     |
/// | arrow with an argument      | ~32 KB/level |                 |
/// | method call `this.m()`      | ~26 KB/level |                 |
/// | through `[1].map(cb)`       | ~43 KB/level |                 |
/// | through `new C()`           | ~29 KB/level |                 |
///
/// The worst shape, 43 KB, times 10,000 levels is 430 MB of the 508 MB below the guard, so 10,000 levels fit with a
/// margin of about 18% even for the fattest recursion measured in a debug build. A recursion through still fatter
/// frames is stopped earlier by the guard (`tick`), as a `RangeError` like this limit. The stack is virtual: only the
/// levels a script really reaches are committed.
pub(super) const MAX_CALL_DEPTH: usize = 10_000;
/// How deep native recursion on page data may go (`toString` of nested arrays, a `JSON` reviver, `flat`).
pub(super) const MAX_NEST: usize = 5000;
/// The most frames an `Error.stack` lists (Chrome's `Error.stackTraceLimit`).
pub(super) const STACK_LIMIT: usize = 10;
/// Statement positions of module code (and of classic scripts while tracing) carry a tag from this base up, so they
/// never collide with the script ids the Debugger domain hands out.
pub(super) const SCRIPT_TAG_BASE: u32 = 1 << 30;

impl Scope {
    pub(super) fn new(parent: Option<ScopeRef>) -> ScopeRef {
        Rc::new(Scope {
            vars: RefCell::new(HashMap::new()),
            parent,
            is_fn: std::cell::Cell::new(false),
            aliases: RefCell::new(HashMap::new()),
        })
    }

    /// The variable `name` of this scope finally stands for: itself, or (an import binding) the variable it is an alias
    /// of, followed through any chain of re-imports.
    pub(super) fn resolve_alias(self: &Rc<Scope>, name: &Rc<str>) -> (ScopeRef, Rc<str>) {
        let mut scope = self.clone();
        let mut name = name.clone();
        for _ in 0..64 {
            let next = scope.aliases.borrow().get(&name).cloned();
            match next {
                Some((s, n)) => {
                    scope = s;
                    name = n;
                }
                None => break,
            }
        }
        (scope, name)
    }

    /// Bind `name` here to the variable `target` of `scope`, read live.
    pub(super) fn alias(&self, name: &str, scope: ScopeRef, target: &str) {
        self.aliases
            .borrow_mut()
            .insert(Rc::from(name), (scope, Rc::from(target)));
    }

    /// The function or global scope enclosing this one.
    pub(super) fn var_scope(self: &Rc<Scope>) -> ScopeRef {
        let mut cur = self.clone();
        loop {
            if cur.is_fn.get() {
                return cur;
            }
            match cur.parent.clone() {
                Some(p) => cur = p,
                None => return cur,
            }
        }
    }

    pub(super) fn has_own(&self, name: &str) -> bool {
        self.vars.borrow().contains_key(name) || self.aliases.borrow().contains_key(name)
    }

    pub(super) fn declare(&self, name: &str, v: V) {
        self.vars.borrow_mut().insert(Rc::from(name), v);
    }

    /// The bindings declared directly in this scope.
    pub(super) fn snapshot(&self) -> Vec<(Rc<str>, V)> {
        self.vars
            .borrow()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    pub(super) fn lookup(&self, name: &str) -> Option<V> {
        if let Some(v) = self.vars.borrow().get(name) {
            return Some(v.clone());
        }
        let alias = self.aliases.borrow().get(name).cloned();
        if let Some((scope, target)) = alias {
            return scope.vars.borrow().get(&*target).cloned();
        }
        self.parent.as_ref().and_then(|p| p.lookup(name))
    }

    pub(super) fn parent_scope(&self) -> Option<ScopeRef> {
        self.parent.clone()
    }

    pub(super) fn assign(&self, name: &str, v: V) -> bool {
        if let Some(slot) = self.vars.borrow_mut().get_mut(name) {
            *slot = v;
            return true;
        }
        match &self.parent {
            Some(p) => p.assign(name, v),
            None => false,
        }
    }
}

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
        let coverage_on = world.coverage.is_some();
        let dbg_active = world.dbg.enabled && !world.dbg.skip_all && engine.has_pause_hub();
        super::stack::ensure_guard();
        let budget_ms = engine.js_budget_ms();
        let engine_trace = engine.js_trace();
        let deadline = super::budget::deadline_after(budget_ms);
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
            coverage_on,
            next_check: super::budget::CHECK_EVERY,
            deadline,
            budget_ms,
            trace: engine_trace,
            aborted: false,
            stack_floor: super::stack::floor(),
            nest: 0,
            deferred: None,
            join_stack: Vec::new(),
            co_stack: Vec::new(),
        };
        // SAFETY: the slot is allocated for an `Interp` and holds none now (the last one was dropped in place when its
        // guard went); the lifetime is erased in the slot and put back by the guard's `Deref`.
        unsafe { std::ptr::write(slot as *mut Interp<'a>, it) };
        InterpGuard {
            ptr: slot,
            _engine: std::marker::PhantomData,
        }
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
        self.next_check = self.steps + super::budget::CHECK_EVERY;
    }

    pub(super) fn aborted(&self) -> bool {
        self.aborted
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
        v.set_own(
            "stack",
            V::str(&format!("{name}: {msg}{}", self.stack_frames())),
        );
        v
    }

    /// The `    at name (script:line)` lines of the calls in progress, innermost first, at most [`STACK_LIMIT`]. A
    /// position is known for module code (and for classic scripts while tracing); other frames are `at name`.
    pub(super) fn stack_frames(&self) -> String {
        let n = self.fn_stack.len();
        let mut out = String::new();
        let mut shown = 0;
        for d in (0..=n).rev() {
            if shown == STACK_LIMIT {
                break;
            }
            let pos = if d == n {
                Some(self.cur_pos)
            } else {
                self.call_pos.get(d).copied()
            };
            let at = match pos {
                Some((tag, line)) if tag != 0 => match self
                    .world
                    .as_ref()
                    .and_then(|w| w.script_names.get(tag.wrapping_sub(SCRIPT_TAG_BASE) as usize))
                {
                    Some(name) => format!(" ({name}:{})", line + 1),
                    None => format!(" (script {tag}:{})", line + 1),
                },
                _ => String::new(),
            };
            let name = if d == 0 {
                if at.is_empty() {
                    continue;
                }
                "<script>".to_string()
            } else {
                match super::debug::func_name(&self.fn_stack[d - 1]) {
                    n if n.is_empty() => "<anonymous>".to_string(),
                    n => n,
                }
            };
            out.push_str(&format!("\n    at {name}{at}"));
            shown += 1;
        }
        out
    }

    /// `new Error(message, { cause })`, and `new AggregateError(errors, message, { cause })`.
    pub(super) fn error_construct(&mut self, name: &str, args: &[V]) -> R {
        let (msg_at, opts_at) = if name == "AggregateError" {
            (1, 2)
        } else {
            (0, 1)
        };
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
            match self.deadline {
                Some(d) if std::time::Instant::now() >= d => self.trip_budget(),
                _ => return Ok(()),
            }
        }
        Err(Ctl::Abort(super::budget::ABORT_MESSAGE))
    }
}

impl Drop for Interp<'_> {
    fn drop(&mut self) {
        super::budget::set_thread_deadline(None);
        if let Some(world) = self.world.take() {
            self.engine
                .put_world(self.env.page, crate::cdp::WorldBox(Box::new(world)));
        }
    }
}
