//! Tree-walking evaluator for the interpreted JavaScript subset.

use super::objects::Found;
use super::value::*;
use crate::engine::Engine;
use super::vars::{same_name, Vars};
use std::cell::RefCell;
use std::rc::Rc;

pub(super) struct Scope {
    vars: RefCell<Vars>,
    parent: Option<ScopeRef>,
    /// A function (or global) scope: where `var` declarations land.
    pub(super) is_fn: std::cell::Cell<bool>,
}

pub(super) type ScopeRef = Rc<Scope>;

impl Drop for Scope {
    /// A scope does not free what it holds recursively without a bound (see `value.rs`, "freeing deep structures").
    fn drop(&mut self) {
        let vars = std::mem::take(self.vars.get_mut());
        let parent = self.parent.take();
        match drop_enter() {
            Some(level) => {
                drop(vars);
                drop(parent);
                drop_leave(level);
            }
            None => defer_values(
                vars.into_values()
                    .into_iter()
                    .map(Doomed::V)
                    .chain(parent.map(Doomed::Scope)),
            ),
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
    yield_stack: Vec<Vec<V>>,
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
    pending_labels: Vec<Rc<str>>,
    /// A CPU profile is running: the call stack is sampled as steps go by.
    pub profiling: bool,
    /// The step count at which the clock is looked at next (`0`: every step, once the run is aborted).
    next_check: u64,
    /// The instant this run's budget runs out (`None`: no limit).
    deadline: Option<std::time::Instant>,
    /// The deadline of the run this one is nested in (an interpreter for another window), put back when this one ends.
    outer_deadline: Option<std::time::Instant>,
    /// The budget of one entry, in milliseconds (`0`: no limit).
    budget_ms: u64,
    /// The budget ran out: every further step fails at once.
    aborted: bool,
    /// The lowest stack address recursion may reach (`0`: no guard): below it a step throws `RangeError`.
    stack_floor: usize,
    /// Levels of native recursion on page data in progress (see `MAX_NEST`).
    nest: usize,
    /// An exception a builtin could not return at once (the regex engine ran out of stack); thrown when it returns.
    pub(super) deferred: Option<V>,
    /// The arrays `toString` is inside of, so a cycle joins as an empty string instead of recursing for ever.
    join_stack: Vec<*const Obj>,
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
const MAX_CALL_DEPTH: usize = 10_000;
/// How deep native recursion on page data may go (`toString` of nested arrays, a `JSON` reviver, `flat`).
pub(super) const MAX_NEST: usize = 5000;

impl Scope {
    pub(super) fn new(parent: Option<ScopeRef>) -> ScopeRef {
        Rc::new(Scope {
            vars: RefCell::new(Vars::default()),
            parent,
            is_fn: std::cell::Cell::new(false),
        })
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
        self.vars.borrow().has(name)
    }

    pub(super) fn declare(&self, name: &str, v: V) {
        self.vars.borrow_mut().set(name, v);
    }

    /// `declare` with a name that is already an `Rc`: no allocation.
    pub(super) fn declare_rc(&self, name: &Rc<str>, v: V) {
        self.vars.borrow_mut().set_rc(name, v);
    }

    /// The value of the identifier `id`: the binding the last lookup of this identifier found is tried first (the
    /// frame slot is checked against the name), then the scopes are searched by name, and where the binding is is
    /// remembered on the identifier for next time.
    #[inline]
    pub(super) fn lookup_id(&self, id: &Ident) -> Option<V> {
        let hint = id.slot.get();
        if hint != Ident::UNRESOLVED {
            let mut s = self;
            let mut hops = hint >> 16;
            while hops > 0 {
                match s.parent.as_deref() {
                    Some(p) => s = p,
                    None => break,
                }
                hops -= 1;
            }
            if hops == 0 {
                if let Some((k, v)) = s.vars.borrow().at((hint & 0xFFFF) as usize) {
                    if same_name(k, &id.name) {
                        return Some(v.clone());
                    }
                }
            }
        }
        self.lookup_id_slow(id)
    }

    #[inline(never)]
    fn lookup_id_slow(&self, id: &Ident) -> Option<V> {
        let mut s = self;
        let mut hops = 0u32;
        loop {
            {
                let vars = s.vars.borrow();
                if let Some(i) = vars.find(&id.name) {
                    if hops < 0x1_0000 && i < 0x1_0000 {
                        id.slot.set(hops << 16 | i as u32);
                    }
                    return vars.at(i).map(|(_, v)| v.clone());
                }
            }
            match s.parent.as_deref() {
                Some(p) => {
                    s = p;
                    hops += 1;
                }
                None => return None,
            }
        }
    }

    /// Assign to the binding `id` names, wherever it is; the value comes back when there is none.
    #[inline]
    pub(super) fn assign_id(&self, id: &Ident, v: V) -> Result<(), V> {
        let hint = id.slot.get();
        if hint != Ident::UNRESOLVED {
            let mut s = self;
            let mut hops = hint >> 16;
            while hops > 0 {
                match s.parent.as_deref() {
                    Some(p) => s = p,
                    None => break,
                }
                hops -= 1;
            }
            if hops == 0 {
                if let Some((k, slot)) = s.vars.borrow_mut().at_mut((hint & 0xFFFF) as usize) {
                    if same_name(k, &id.name) {
                        *slot = v;
                        return Ok(());
                    }
                }
            }
        }
        self.assign_id_slow(id, v)
    }

    #[inline(never)]
    fn assign_id_slow(&self, id: &Ident, v: V) -> Result<(), V> {
        let mut s = self;
        let mut hops = 0u32;
        loop {
            {
                let mut vars = s.vars.borrow_mut();
                if let Some(i) = vars.find(&id.name) {
                    if hops < 0x1_0000 && i < 0x1_0000 {
                        id.slot.set(hops << 16 | i as u32);
                    }
                    if let Some((_, slot)) = vars.at_mut(i) {
                        *slot = v;
                    }
                    return Ok(());
                }
            }
            match s.parent.as_deref() {
                Some(p) => {
                    s = p;
                    hops += 1;
                }
                None => return Err(v),
            }
        }
    }

    /// The bindings declared directly in this scope.
    pub(super) fn snapshot(&self) -> Vec<(Rc<str>, V)> {
        self.vars.borrow().entries()
    }

    pub(super) fn lookup(&self, name: &str) -> Option<V> {
        if let Some(v) = self.vars.borrow().get(name) {
            return Some(v.clone());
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
    pub(super) fn new(engine: &'a mut Engine, env: Env) -> Self {
        let world = engine
            .take_world(env.page)
            .map(|b| *b.0)
            .unwrap_or_else(super::world::World::new);
        let global = world.global.clone();
        let profiling = world.profile.is_some();
        let dbg_active = world.dbg.enabled && !world.dbg.skip_all && engine.has_pause_hub();
        super::stack::ensure_guard();
        let budget_ms = engine.js_budget_ms();
        let deadline = super::budget::deadline_after(budget_ms);
        let outer_deadline = super::budget::thread_deadline();
        super::budget::set_thread_deadline(deadline);
        Interp {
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
            yield_stack: Vec::new(),
            pending_labels: Vec::new(),
            profiling,
            next_check: super::budget::CHECK_EVERY,
            deadline,
            outer_deadline,
            budget_ms,
            aborted: false,
            stack_floor: super::stack::floor(),
            nest: 0,
            deferred: None,
            join_stack: Vec::new(),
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

    /// An outcome that is `Ok` although the run was stopped inside a builtin (a regex past the deadline or the stack)
    /// is the stop, not the value.
    pub(super) fn stopped_outcome(&mut self, outcome: R) -> R {
        if outcome.is_ok() {
            if self.aborted {
                return Err(Ctl::Abort(super::budget::ABORT_MESSAGE));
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
    fn tick(&mut self) -> R<()> {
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
    fn slow_tick(&mut self) -> R<()> {
        if !self.aborted {
            self.next_check = self.steps + super::budget::CHECK_EVERY;
            match self.deadline {
                Some(d) if std::time::Instant::now() >= d => self.trip_budget(),
                _ => return Ok(()),
            }
        }
        Err(Ctl::Abort(super::budget::ABORT_MESSAGE))
    }

    // ─────────────────────────────── bindings ───────────────────────────────

    pub(super) fn bind_pat(&mut self, pat: &Pat, v: V, scope: &ScopeRef, declare: bool) -> R<()> {
        match pat {
            Pat::Ident(n) => {
                let v = if declare {
                    scope.declare_rc(&n.name, v);
                    return Ok(());
                } else {
                    match scope.assign_id(n, v) {
                        Ok(()) => return Ok(()),
                        Err(v) => v,
                    }
                };
                // an undeclared name: a sloppy write creates it; strict code refuses, and the read-only globals too
                if self.strict {
                    if matches!(&*n.name, "NaN" | "undefined" | "Infinity") {
                        return self.type_error(&format!("Cannot assign to read only property '{n}' of object '#<Window>'"));
                    }
                    return throw(self, "ReferenceError", &format!("{n} is not defined"));
                }
                scope.declare_rc(&n.name, v);
                Ok(())
            }
            Pat::Target(e) => self.assign_target(e, v, scope),
            Pat::Object(props, rest) => {
                if v.is_nullish() {
                    return self.type_error("Cannot destructure a nullish value");
                }
                let mut used: Vec<String> = Vec::new();
                for p in props {
                    let key = match &p.key {
                        PropKey::Name(n) => n.to_string(),
                        PropKey::Computed(e) => {
                            let k = self.eval(e, scope)?;
                            self.to_str(&k)?
                        }
                    };
                    let mut val = self.get_member(&v, &key)?;
                    if matches!(val, V::Undef) {
                        if let Some(d) = &p.default {
                            val = self.eval(d, scope)?;
                        }
                    }
                    used.push(key);
                    self.bind_pat(&p.pat, val, scope, declare)?;
                }
                if let Some(r) = rest {
                    let out = V::object(vec![]);
                    for (k, val) in self.own_entries(&v) {
                        if !used.contains(&k) {
                            out.set_own(&k, val);
                        }
                    }
                    scope.declare_rc(r, out);
                }
                Ok(())
            }
            Pat::Array(elems, rest) => {
                let items = self.iterate(&v)?;
                for (i, el) in elems.iter().enumerate() {
                    let Some((p, d)) = el else { continue };
                    let mut val = items.get(i).cloned().unwrap_or(V::Undef);
                    if matches!(val, V::Undef) {
                        if let Some(d) = d {
                            val = self.eval(d, scope)?;
                        }
                    }
                    self.bind_pat(p, val, scope, declare)?;
                }
                if let Some(r) = rest {
                    let tail = items.get(elems.len()..).unwrap_or(&[]).to_vec();
                    self.bind_pat(r, V::array(tail), scope, declare)?;
                }
                Ok(())
            }
        }
    }

    fn assign_target(&mut self, target: &Expr, v: V, scope: &ScopeRef) -> R<()> {
        match target {
            Expr::Ident(n) => {
                if let Err(v) = scope.assign_id(n, v) {
                    self.global.declare_rc(&n.name, v);
                }
                Ok(())
            }
            Expr::Member {
                obj,
                prop,
                computed,
                ..
            } => {
                let o = self.eval(obj, scope)?;
                if !*computed {
                    if let Expr::Str(name) = &**prop {
                        return self.set_member(&o, name, v);
                    }
                }
                let kv = self.eval(prop, scope)?;
                // `a[i] = v` on an element the array has
                if let (V::Obj(ob), V::Num(n)) = (&o, &kv) {
                    if let Kind::Array(a) = &mut *ob.kind.borrow_mut() {
                        let i = *n as usize;
                        if i as f64 == *n && i < a.len() {
                            a[i] = v;
                            return Ok(());
                        }
                    }
                }
                let key = self.to_prop_key(&kv)?;
                self.set_member(&o, &key, v)
            }
            _ => Err(Ctl::Unsupported("assignment target".into())),
        }
    }

    fn member_key(&mut self, prop: &Expr, computed: bool, scope: &ScopeRef) -> R<String> {
        if !computed {
            if let Expr::Str(s) = prop {
                return Ok(s.to_string());
            }
        }
        let k = self.eval(prop, scope)?;
        self.to_prop_key(&k)
    }

    // ─────────────────────────────── statements ───────────────────────────────

    fn hoist(&mut self, stmts: &[Stmt], scope: &ScopeRef) {
        // `var` names exist (as undefined) from the start of their function
        if scope.is_fn.get() {
            let mut names: Vec<Rc<str>> = Vec::new();
            collect_vars(stmts, &mut names);
            for n in names {
                if !scope.has_own(&n) {
                    scope.declare_rc(&n, V::Undef);
                }
            }
        }
        for s in stmts {
            if let Stmt::FuncDecl(n, def) = bare(s) {
                let f = self.make_closure(def.clone(), scope);
                scope.declare_rc(n, f);
            }
        }
    }

    /// Run a script's statements and return its completion value: the value of the last statement when that is an
    /// expression, `undefined` otherwise (what `Runtime.evaluate` reports).
    pub(super) fn run_script(&mut self, stmts: &[Stmt], scope: &ScopeRef) -> R {
        self.hoist(stmts, scope);
        let Some((last, init)) = stmts.split_last() else {
            return Ok(V::Undef);
        };
        for s in init {
            self.exec(s, scope)?;
        }
        if let Stmt::At(tag, line, inner) = last {
            self.at_hook(*tag, *line, scope)?;
            return match &**inner {
                Stmt::Expr(e) => self.eval(e, scope),
                other => {
                    self.exec(other, scope)?;
                    Ok(V::Undef)
                }
            };
        }
        match last {
            Stmt::Expr(e) => self.eval(e, scope),
            other => {
                self.exec(other, scope)?;
                Ok(V::Undef)
            }
        }
    }

    /// A function's body: `exec_block` with the `var` names taken from the function's definition, where they were
    /// collected on its first call.
    fn exec_fn_body(&mut self, def: &FuncDef, stmts: &[Stmt], scope: &ScopeRef) -> R<()> {
        let names = def.hoisted.get_or_init(|| {
            let mut names = Vec::new();
            collect_vars(stmts, &mut names);
            names
        });
        for n in names {
            if !scope.has_own(n) {
                scope.declare_rc(n, V::Undef);
            }
        }
        for s in stmts {
            if let Stmt::FuncDecl(n, d) = bare(s) {
                let f = self.make_closure(d.clone(), scope);
                scope.declare_rc(n, f);
            }
        }
        for s in stmts {
            self.exec(s, scope)?;
        }
        Ok(())
    }

    pub(super) fn exec_block(&mut self, stmts: &[Stmt], scope: &ScopeRef) -> R<()> {
        self.hoist(stmts, scope);
        for s in stmts {
            self.exec(s, scope)?;
        }
        Ok(())
    }

    fn exec(&mut self, s: &Stmt, scope: &ScopeRef) -> R<()> {
        self.tick()?;
        if let Stmt::At(tag, line, inner) = s {
            self.at_hook(*tag, *line, scope)?;
            return self.exec(inner, scope);
        }
        if self.dbg_active {
            self.dbg_stmt(s, scope)?;
        }
        match s {
            Stmt::Var(decls, is_var) => {
                let target = if *is_var { scope.var_scope() } else { scope.clone() };
                for (pat, init) in decls {
                    // `var x;` leaves an earlier `x` alone
                    if *is_var && init.is_none() {
                        if let Pat::Ident(n) = pat {
                            if target.has_own(n) {
                                continue;
                            }
                        }
                    }
                    let v = match init {
                        Some(e) => self.eval(e, scope)?,
                        None => V::Undef,
                    };
                    self.bind_pat(pat, v, &target, true)?;
                }
                Ok(())
            }
            Stmt::Expr(e) => self.eval(e, scope).map(|_| ()),
            Stmt::If(c, t, e) => {
                if self.eval(c, scope)?.truthy() {
                    self.exec(t, scope)
                } else if let Some(e) = e {
                    self.exec(e, scope)
                } else {
                    Ok(())
                }
            }
            Stmt::Block(b) if block_declares(b) => self.exec_block(b, &Scope::new(Some(scope.clone()))),
            // a block with no `let`, `const`, `class` or function declaration has nothing to put in a scope of its own
            Stmt::Block(b) => {
                for s in b {
                    self.exec(s, scope)?;
                }
                Ok(())
            }
            Stmt::For {
                init,
                test,
                update,
                body,
            } => {
                let labels = std::mem::take(&mut self.pending_labels);
                let mut inner = Scope::new(Some(scope.clone()));
                if let Some(i) = init {
                    self.exec(i, &inner)?;
                }
                loop {
                    if let Some(t) = test {
                        if !self.eval(t, &inner)?.truthy() {
                            break;
                        }
                    }
                    match loop_step(&labels, self.exec(body, &inner)) {
                        Step::Next => {}
                        Step::Break => break,
                        Step::Fail(e) => return Err(e),
                    }
                    // `for (let ...)`: each iteration has its own copy of the loop's bindings (CreatePerIterationEnvironment),
                    // so a closure made in the body keeps the value of its own iteration
                    // (nothing holds `inner` but this loop unless a closure captured it: then the next iteration needs a copy)
                    if Rc::strong_count(&inner) > 1 {
                        let bindings = inner.snapshot();
                        if !bindings.is_empty() {
                            let next = Scope::new(Some(scope.clone()));
                            for (k, v) in bindings {
                                next.declare_rc(&k, v);
                            }
                            inner = next;
                        }
                    }
                    if let Some(u) = update {
                        self.eval(u, &inner)?;
                    }
                }
                Ok(())
            }
            Stmt::ForOf {
                is_await,
                pat,
                iter,
                body,
                is_in,
            } => {
                let labels = std::mem::take(&mut self.pending_labels);
                let it = self.eval(iter, scope)?;
                let items = if *is_in {
                    self.for_in_keys(&it)
                } else {
                    self.iterate(&it)?
                };
                let mut inner = Scope::new(Some(scope.clone()));
                for item in items {
                    let item = if *is_await { self.await_value(item)? } else { item };
                    // a fresh scope per item only when a closure captured the last one
                    if Rc::strong_count(&inner) > 1 {
                        inner = Scope::new(Some(scope.clone()));
                    }
                    self.bind_pat(pat, item, &inner, true)?;
                    match loop_step(&labels, self.exec(body, &inner)) {
                        Step::Next => {}
                        Step::Break => break,
                        Step::Fail(e) => return Err(e),
                    }
                }
                Ok(())
            }
            Stmt::While(c, body) => {
                let labels = std::mem::take(&mut self.pending_labels);
                while self.eval(c, scope)?.truthy() {
                    match loop_step(&labels, self.exec(body, scope)) {
                        Step::Next => {}
                        Step::Break => break,
                        Step::Fail(e) => return Err(e),
                    }
                }
                Ok(())
            }
            Stmt::DoWhile(body, c) => {
                let labels = std::mem::take(&mut self.pending_labels);
                loop {
                    match loop_step(&labels, self.exec(body, scope)) {
                        Step::Next => {}
                        Step::Break => break,
                        Step::Fail(e) => return Err(e),
                    }
                    if !self.eval(c, scope)?.truthy() {
                        break;
                    }
                }
                Ok(())
            }
            Stmt::Return(e) => {
                let v = match e {
                    Some(e) => self.eval(e, scope)?,
                    None => V::Undef,
                };
                Err(Ctl::Return(v))
            }
            Stmt::Break(l) => Err(Ctl::Break(l.clone())),
            Stmt::Continue(l) => Err(Ctl::Continue(l.clone())),
            Stmt::Throw(e) => {
                let v = self.eval(e, scope)?;
                Err(Ctl::Throw(v))
            }
            Stmt::Try {
                block,
                param,
                handler,
                finalizer,
            } => {
                let mut result = self.exec_block(block, &Scope::new(Some(scope.clone())));
                if let (Err(Ctl::Throw(exc)), Some(h)) = (&result, handler) {
                    let inner = Scope::new(Some(scope.clone()));
                    if let Some(p) = param {
                        self.bind_pat(p, exc.clone(), &inner, true)?;
                    }
                    result = self.exec_block(h, &inner);
                }
                if let Some(f) = finalizer {
                    self.exec_block(f, &Scope::new(Some(scope.clone())))?;
                }
                result
            }
            Stmt::Switch(d, cases) => {
                let disc = self.eval(d, scope)?;
                let inner = Scope::new(Some(scope.clone()));
                let mut matched = None;
                for (i, (test, _)) in cases.iter().enumerate() {
                    if let Some(t) = test {
                        let tv = self.eval(t, &inner)?;
                        if strict_eq(&disc, &tv) {
                            matched = Some(i);
                            break;
                        }
                    }
                }
                let start = matched.or_else(|| cases.iter().position(|(t, _)| t.is_none()));
                if let Some(start) = start {
                    for (_, body) in &cases[start..] {
                        match self.exec_block(body, &inner) {
                            Ok(()) => {}
                            Err(Ctl::Break(None)) => return Ok(()),
                            Err(e) => return Err(e),
                        }
                    }
                }
                Ok(())
            }
            Stmt::Labeled(label, inner) => {
                if matches!(**inner, Stmt::For { .. } | Stmt::ForOf { .. } | Stmt::While(..) | Stmt::DoWhile(..)) {
                    self.pending_labels.push(label.clone());
                }
                match self.exec(inner, scope) {
                    Err(Ctl::Break(Some(l))) if l == *label => Ok(()),
                    other => other,
                }
            }
            Stmt::ClassDecl(name, def) => {
                let c = self.eval_class(def, scope)?;
                scope.declare_rc(name, c);
                Ok(())
            }
            Stmt::FuncDecl(..) | Stmt::Empty | Stmt::Debugger | Stmt::At(..) => Ok(()),
        }
    }

    // ─────────────────────────────── functions ───────────────────────────────

    pub(super) fn make_closure(&self, def: Rc<FuncDef>, scope: &ScopeRef) -> V {
        let this = scope.lookup("this").unwrap_or(V::Undef);
        V::Obj(Obj::new(Kind::Func(Closure {
            def,
            scope: scope.clone(),
            this,
            home: None,
            class: None,
        })))
    }

    /// Call a closure from the object model (constructors): `this` as given, nothing captured.
    pub(super) fn call_closure_pub(
        &mut self,
        def: &Rc<FuncDef>,
        cscope: &ScopeRef,
        callee_this: (&V, V),
        args: Vec<V>,
    ) -> R {
        self.call_closure(def, cscope, V::Undef, callee_this, args)
    }

    pub(super) fn call(&mut self, f: &V, this: V, args: Vec<V>) -> R {
        let V::Obj(o) = f else {
            return self.type_error("value is not a function");
        };
        // `Function.prototype` is itself callable and returns undefined
        if matches!(&*o.kind.borrow(), Kind::Host(Host::Proto("Function"))) {
            return Ok(V::Undef);
        }
        enum Target {
            Closure(Rc<FuncDef>, ScopeRef, V),
            Bound(V, Rc<str>),
            BoundFn(V, V, Vec<V>),
            Proxy(V, V),
            Global(&'static str),
            Other,
        }
        let target = match &*o.kind.borrow() {
            Kind::Func(c) => Target::Closure(c.def.clone(), c.scope.clone(), c.this.clone()),
            Kind::Bound(t, n) => Target::Bound(t.clone(), n.clone()),
            Kind::BoundFn(t, th, a) => Target::BoundFn(t.clone(), th.clone(), a.clone()),
            Kind::Proxy(t, h) => Target::Proxy(t.clone(), h.clone()),
            Kind::Host(Host::Global(g)) => Target::Global(g),
            _ => Target::Other,
        };
        match target {
            Target::Closure(def, cscope, cthis) => {
                self.call_closure(&def, &cscope, cthis, (f, this), args)
            }
            Target::Proxy(t, h) => {
                let trap = self.get_member(&h, "apply")?;
                if trap.is_function() {
                    return self.call(&trap, h, vec![t, this, V::array(args)]);
                }
                self.call(&t, this, args)
            }
            Target::BoundFn(t, th, mut a) => {
                a.extend(args);
                self.call(&t, th, a)
            }
            // `Array.prototype.slice.call(x)`: the method of a built-in prototype runs on the receiver it is given
            Target::Bound(t, n) if matches!(t.host_kind(), Some(Host::Proto(_))) => {
                self.call_proto_method(&t, &n, this, args)
            }
            Target::Bound(t, n) => self.call_method(&t, &n, args),
            Target::Global(g) => self.call_global(g, args),
            Target::Other => self.type_error("value is not a function"),
        }
    }

    fn call_closure(
        &mut self,
        def: &Rc<FuncDef>,
        cscope: &ScopeRef,
        captured_this: V,
        callee_this: (&V, V),
        args: Vec<V>,
    ) -> R {
        self.depth += 1;
        if self.depth > MAX_CALL_DEPTH {
            self.depth -= 1;
            return throw(self, "RangeError", "Maximum call stack size exceeded");
        }
        let saved_strict = std::mem::replace(&mut self.strict, def.strict);
        self.fn_stack.push(callee_this.0.clone());
        let scope_mark = self.scope_stack.len();
        self.call_pos.push(self.cur_pos);
        let pos_mark = self.call_pos.len();
        let my_depth = self.depth;
        // only a debugger can ask for this call to be run again (`Debugger.restartFrame`): keep its inputs only then
        let retry = self.dbg_active.then(|| (captured_this.clone(), callee_this.1.clone(), args.clone()));
        let mut r = self.call_closure_inner(def, cscope, captured_this, callee_this.clone(), args);
        // `Debugger.restartFrame` aimed at this call: run it again, pausing at its first statement
        while let Some((ct, th, a)) = retry.as_ref().filter(|_| matches!(&r, Err(Ctl::Unsupported(m)) if *m == format!("\u{3}restart:{my_depth}"))) {
            self.scope_stack.truncate(scope_mark);
            self.w().dbg.step = Some((super::debug::StepKind::Into, 0));
            r = self.call_closure_inner(def, cscope, ct.clone(), (callee_this.0, th.clone()), a.clone());
        }
        self.scope_stack.truncate(scope_mark);
        // back in the caller, at the statement that made the call
        if let Some(p) = self.call_pos.get(pos_mark - 1).copied() {
            self.cur_pos = p;
        }
        self.call_pos.truncate(pos_mark - 1);
        self.fn_stack.pop();
        self.depth -= 1;
        self.strict = saved_strict;
        if self.dbg_active {
            self.dbg_return()?;
        }
        if def.is_async && !def.generator {
            // an async function reports its outcome through a promise
            return match r {
                Ok(v) => Ok(self.promise_resolved(v)),
                Err(Ctl::Throw(e)) => Ok(self.promise_rejected(e)),
                Err(other) => Err(other),
            };
        }
        r
    }

    fn call_closure_inner(
        &mut self,
        def: &Rc<FuncDef>,
        cscope: &ScopeRef,
        captured_this: V,
        (callee, this): (&V, V),
        args: Vec<V>,
    ) -> R {
        let scope = Scope::new(Some(cscope.clone()));
        scope.is_fn.set(true);
        self.scope_stack.push(scope.clone());
        let this = if def.arrow || def.strict { this } else { self.sloppy_this(this)? };
        super::vars::THIS.with(|t| scope.declare_rc(t, if def.arrow { captured_this } else { this }));
        if !def.arrow {
            // the `arguments` object is made only for a body that mentions it
            if def.uses_arguments {
                let arguments = V::array(args.clone());
                arguments.set_own("callee", callee.clone());
                if let V::Obj(o) = &arguments {
                    o.nonenum.borrow_mut().push(Rc::from("callee"));
                }
                super::vars::ARGUMENTS.with(|a| scope.declare_rc(a, arguments));
            }
            if let V::Obj(o) = callee {
                if let Kind::Func(c) = &*o.kind.borrow() {
                    if let Some(h) = &c.home {
                        scope.declare("%home", h.clone());
                    }
                    if c.class.is_some() {
                        scope.declare("%class", callee.clone());
                    }
                }
            }
        }
        if let Some(n) = def.name.as_ref().filter(|_| !def.arrow) {
            // a named function expression sees its own name; parameters and locals declared
            // below shadow it
            scope.declare_rc(n, callee.clone());
        }
        let mut args = args.into_iter();
        for (pat, default) in def.params.iter() {
            let mut v = args.next().unwrap_or(V::Undef);
            if matches!(v, V::Undef) {
                if let Some(d) = default {
                    v = self.eval(d, &scope)?;
                }
            }
            self.bind_pat(pat, v, &scope, true)?;
        }
        if let Some(r) = &def.rest {
            let tail: Vec<V> = args.collect();
            self.bind_pat(r, V::array(tail), &scope, true)?;
        }
        if def.generator {
            // Generators run eagerly: every yielded value is collected, then handed out one
            // `next()` at a time. Enough for finite generators (what the clients send).
            self.yield_stack.push(Vec::new());
            let ran = match &def.body {
                Body::Expr(e) => self.eval(e, &scope).map(|_| ()),
                Body::Block(b) => match self.exec_fn_body(def, b, &scope) {
                    Ok(()) | Err(Ctl::Return(_)) => Ok(()),
                    Err(e) => Err(e),
                },
            };
            let items = self.yield_stack.pop().unwrap_or_default();
            ran?;
            let kind = if def.is_async { "AsyncGenerator" } else { "Generator" };
            return Ok(V::object(vec![
                ("%gen_items", V::array(items)),
                ("%gen_pos", V::Num(0.0)),
                ("%tag", V::str(kind)),
            ]));
        }
        match &def.body {
            Body::Expr(e) => self.eval(e, &scope),
            Body::Block(b) => match self.exec_fn_body(def, b, &scope) {
                Ok(()) => Ok(V::Undef),
                Err(Ctl::Return(v)) => Ok(v),
                Err(e) => Err(e),
            },
        }
    }

    fn eval_args(&mut self, items: &[ArrayItem], scope: &ScopeRef) -> R<Vec<V>> {
        let mut out = Vec::with_capacity(items.len());
        for it in items {
            match it {
                ArrayItem::Item(e) => out.push(self.eval(e, scope)?),
                ArrayItem::Spread(e) => {
                    let v = self.eval(e, scope)?;
                    out.extend(self.iterate(&v)?);
                    self.array_len(out.len() as f64)?;
                }
                ArrayItem::Hole => out.push(V::Undef),
            }
        }
        Ok(out)
    }

    // ─────────────────────────────── expressions ───────────────────────────────

    pub(super) fn eval(&mut self, e: &Expr, scope: &ScopeRef) -> R {
        self.tick()?;
        match e {
            Expr::Num(n) => Ok(V::Num(*n)),
            Expr::BigInt(b) => Ok(V::BigInt(b.clone())),
            Expr::Str(s) => Ok(V::Str(s.clone())),
            Expr::Bool(b) => Ok(V::Bool(*b)),
            Expr::Null => Ok(V::Null),
            Expr::Undefined => Ok(V::Undef),
            Expr::This => Ok(match scope.lookup("this") {
                Some(V::Undef) | None => V::host(Host::Window),
                Some(v) => v,
            }),
            Expr::Ident(n) => self.lookup_ident(n, scope),
            Expr::Template(strs, exprs) => {
                let mut out = String::new();
                for (i, s) in strs.iter().enumerate() {
                    out.push_str(s);
                    if let Some(x) = exprs.get(i) {
                        let v = self.eval(x, scope)?;
                        out.push_str(&self.to_str(&v)?);
                    }
                }
                Ok(V::str(&out))
            }
            Expr::Regex(src, flags) => self.make_regex(src, flags),
            Expr::Array(items) => Ok(V::array(self.eval_args(items, scope)?)),
            Expr::Object(props) => {
                let o = V::object(vec![]);
                for p in props {
                    match p {
                        PropDef::KeyValue(k, ve) => {
                            let key = match k {
                                PropKey::Name(n) => n.to_string(),
                                PropKey::Computed(e) => {
                                    let kv = self.eval(e, scope)?;
                                    self.to_prop_key(&kv)?
                                }
                            };
                            let v = self.eval(ve, scope)?;
                            // a function written as the value takes the property's name (`{ m() {} }.m.name`)
                            if matches!(ve, Expr::Func(d) if d.name.is_none()) {
                                super::intrinsics::name_function(&v, &key);
                            }
                            o.set_own(&key, v);
                        }
                        PropDef::Spread(se) => {
                            let sv = self.eval(se, scope)?;
                            for (k, v) in self.own_entries(&sv) {
                                o.set_own(&k, v);
                            }
                        }
                        PropDef::Accessor { key, get, set } => {
                            let k = match key {
                                PropKey::Name(n) => n.to_string(),
                                PropKey::Computed(e) => {
                                    let kv = self.eval(e, scope)?;
                                    self.to_prop_key(&kv)?
                                }
                            };
                            let g = get.as_ref().map(|d| self.make_method(d.clone(), scope, &o));
                            let st = set.as_ref().map(|d| self.make_method(d.clone(), scope, &o));
                            if let Some(g) = &g {
                                super::intrinsics::name_function(g, &format!("get {k}"));
                            }
                            if let Some(s) = &st {
                                super::intrinsics::name_function(s, &format!("set {k}"));
                            }
                            self.define_accessor(&o, &k, g, st, true);
                        }
                    }
                }
                Ok(o)
            }
            Expr::Func(def) => Ok(self.make_closure(def.clone(), scope)),
            Expr::Unary(op, x) => self.eval_unary(op, x, scope),
            Expr::Update {
                inc,
                prefix,
                target,
            } => {
                if let Expr::Ident(id) = &**target {
                    // `i++` on a number
                    if let Some(V::Num(n)) = scope.lookup_id(id) {
                        let new = if *inc { n + 1.0 } else { n - 1.0 };
                        if scope.assign_id(id, V::Num(new)).is_ok() {
                            return Ok(V::Num(if *prefix { new } else { n }));
                        }
                    }
                }
                let old = self.eval(target, scope)?;
                let (n, new) = self.increment(&old, *inc)?;
                self.assign_target(target, new.clone(), scope)?;
                Ok(if *prefix { new } else { n })
            }
            Expr::Binary(op, l, r) => {
                // `#field in obj`: a private name is a key, not a variable
                let a = match &**l {
                    Expr::Ident(n) if *op == "in" && n.starts_with('#') => V::str(n),
                    _ => self.eval(l, scope)?,
                };
                let b = self.eval(r, scope)?;
                if let (V::Num(x), V::Num(y)) = (&a, &b) {
                    if let Some(v) = num_binop(op, *x, *y) {
                        return Ok(v);
                    }
                }
                self.binary(op, &a, &b)
            }
            Expr::Logical(op, l, r) => {
                let a = self.eval(l, scope)?;
                let short = match *op {
                    "&&" => !a.truthy(),
                    "||" => a.truthy(),
                    _ => !a.is_nullish(),
                };
                if short {
                    Ok(a)
                } else {
                    self.eval(r, scope)
                }
            }
            Expr::Assign { op, target, value } => self.eval_assign(op, target, value, scope),
            Expr::Cond(c, a, b) => {
                if self.eval(c, scope)?.truthy() {
                    self.eval(a, scope)
                } else {
                    self.eval(b, scope)
                }
            }
            Expr::Call {
                callee,
                args,
                optional,
            } => self.eval_call(callee, args, *optional, scope),
            Expr::New(callee, args) => {
                let c = self.eval(callee, scope)?;
                let argv = self.eval_args(args, scope)?;
                let ok = matches!(&c, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Func(_) | Kind::BoundFn(..) | Kind::Host(Host::Global(_)) | Kind::Proxy(..)));
                if !ok {
                    return self.type_error(&format!("{} is not a constructor", describe_expr(callee)));
                }
                self.construct(&c, argv)
            }
            Expr::Member {
                obj,
                prop,
                computed,
                optional,
            } => {
                let o = self.eval(obj, scope)?;
                if *optional && o.is_nullish() {
                    return Ok(V::Undef);
                }
                // `o.name`: no key string is built, and an own data property of a plain object is read where it is
                if !*computed {
                    if let Expr::Str(name) = &**prop {
                        if let Some(v) = plain_own(&o, name) {
                            return Ok(v);
                        }
                        return self.get_member(&o, name);
                    }
                }
                let kv = self.eval(prop, scope)?;
                // `a[i]`: an element of an array, by number
                if let (V::Obj(ob), V::Num(n)) = (&o, &kv) {
                    if let Kind::Array(a) = &*ob.kind.borrow() {
                        let i = *n as usize;
                        if i as f64 == *n {
                            if let Some(x) = a.get(i) {
                                return Ok(x.clone());
                            }
                        }
                    }
                }
                let key = self.to_prop_key(&kv)?;
                self.get_member(&o, &key)
            }
            Expr::Seq(v) => {
                let mut last = V::Undef;
                for x in v {
                    last = self.eval(x, scope)?;
                }
                Ok(last)
            }
            Expr::Await(x) => {
                let v = self.eval(x, scope)?;
                self.await_value(v)
            }
            Expr::Class(def) => self.eval_class(def, scope),
            Expr::SuperCall(args) => {
                let argv = self.eval_args(args, scope)?;
                self.super_call(scope, argv)
            }
            Expr::SuperMember { prop, computed } => {
                let key = self.member_key(prop, *computed, scope)?;
                self.super_get(scope, &key)
            }
            Expr::NewTarget => Ok(V::Undef),
            Expr::TaggedTemplate { tag, cooked, raw, exprs } => {
                let strings = V::array(cooked.iter().map(|s| V::Str(s.clone())).collect());
                strings.set_own("raw", V::array(raw.iter().map(|s| V::Str(s.clone())).collect()));
                let mut argv = vec![strings];
                for e in exprs {
                    argv.push(self.eval(e, scope)?);
                }
                let (f, this) = match &**tag {
                    Expr::Member { obj, prop, computed, .. } => {
                        let o = self.eval(obj, scope)?;
                        let key = self.member_key(prop, *computed, scope)?;
                        (self.get_member(&o, &key)?, o)
                    }
                    other => (self.eval(other, scope)?, V::Undef),
                };
                self.call(&f, this, argv)
            }
            Expr::Yield(arg, delegate) => {
                let v = match arg {
                    Some(a) => self.eval(a, scope)?,
                    None => V::Undef,
                };
                let items = if *delegate {
                    self.iterate(&v)?
                } else {
                    vec![v]
                };
                match self.yield_stack.last_mut() {
                    Some(top) => top.extend(items),
                    None => return Err(Ctl::Unsupported("yield outside a generator".into())),
                }
                Ok(V::Undef)
            }
        }
    }

    /// The value of `v` at the end of a run: a promise is unwrapped once its microtasks have run; a rejected one
    /// throws, one that cannot settle is out of this interpreter's reach.
    pub(super) fn settle_r(&mut self, v: V) -> R {
        if Self::promise_state(&v).is_none() {
            return Ok(v);
        }
        self.drain_jobs()?;
        match self.await_value(v.clone()) {
            // waiting on the client (a request held at `Fetch.requestPaused`): the promise is the result
            Err(Ctl::Unsupported(_)) if !self.w().paused_reqs.is_empty() => Ok(v),
            Err(Ctl::Unsupported(_)) => Err(Ctl::Unsupported(
                "a promise that is still pending when the call returns".into(),
            )),
            r => r,
        }
    }

    /// Promises are always settled in this synchronous interpreter.
    pub(super) fn settle(&self, v: V) -> V {
        if let V::Obj(o) = &v {
            if let Kind::Promise(inner) = &*o.kind.borrow() {
                return inner.clone();
            }
        }
        v
    }

    fn lookup_ident(&mut self, n: &Ident, scope: &ScopeRef) -> R {
        if let Some(v) = scope.lookup_id(n) {
            return Ok(v);
        }
        self.global_ident(n)
    }

    fn eval_unary(&mut self, op: &str, x: &Expr, scope: &ScopeRef) -> R {
        if op == "typeof" {
            if let Expr::Ident(n) = x {
                return match scope
                    .lookup_id(n)
                    .map(Ok)
                    .unwrap_or_else(|| self.global_ident(n))
                {
                    Ok(v) => Ok(V::str(v.type_of())),
                    Err(_) => Ok(V::str("undefined")),
                };
            }
        }
        if op == "delete" {
            if let Expr::Member {
                obj,
                prop,
                computed,
                ..
            } = x
            {
                let o = self.eval(obj, scope)?;
                let key = self.member_key(prop, *computed, scope)?;
                // a typed array's elements cannot be deleted
                if super::typed_array::is_typed_index(&o, &key) {
                    return Ok(V::Bool(false));
                }
                match o.host_kind() {
                    Some(Host::Dataset(i)) => {
                        self.set_attr(i, &super::host::dataset_attr(&key), None);
                        return Ok(V::Bool(true));
                    }
                    Some(Host::Storage(local)) => {
                        let page = self.env.page;
                        self.engine.storage_set(page, local, &key, None);
                        return Ok(V::Bool(true));
                    }
                    _ => {}
                }
                if let V::Obj(ob) = &o {
                    if ob.flags.get() & (FROZEN | SEALED) != 0 {
                        return Ok(V::Bool(false));
                    }
                    ob.props.borrow_mut().retain(|(k, _)| **k != *key);
                    ob.accessors.borrow_mut().retain(|a| *a.key != *key);
                }
            }
            return Ok(V::Bool(true));
        }
        let v = self.eval(x, scope)?;
        Ok(match op {
            "!" => V::Bool(!v.truthy()),
            "-" | "~" => self.unary_numeric(op, &v)?,
            "+" => V::Num(self.to_num(&v)?),
            "typeof" => V::str(v.type_of()),
            "void" => V::Undef,
            _ => return Err(Ctl::Unsupported(format!("unary {op}"))),
        })
    }

    fn eval_assign(&mut self, op: &str, target: &Pat, value: &Expr, scope: &ScopeRef) -> R {
        if op == "=" {
            let v = self.eval(value, scope)?;
            self.bind_pat(target, v.clone(), scope, false)?;
            return Ok(v);
        }
        let (Pat::Ident(_) | Pat::Target(_)) = target else {
            return Err(Ctl::Unsupported("compound destructuring assignment".into()));
        };
        let cur = match target {
            Pat::Ident(n) => self.lookup_ident(n, scope)?,
            Pat::Target(e) => self.eval(e, scope)?,
            _ => return Err(Ctl::Unsupported("assignment".into())),
        };
        let new = match op {
            "&&=" => {
                if !cur.truthy() {
                    return Ok(cur);
                }
                self.eval(value, scope)?
            }
            "||=" => {
                if cur.truthy() {
                    return Ok(cur);
                }
                self.eval(value, scope)?
            }
            "??=" => {
                if !cur.is_nullish() {
                    return Ok(cur);
                }
                self.eval(value, scope)?
            }
            _ => {
                let rhs = self.eval(value, scope)?;
                let bin = &op[..op.len() - 1];
                if let (V::Num(x), V::Num(y)) = (&cur, &rhs) {
                    if let Some(v) = num_binop(bin, *x, *y) {
                        self.bind_pat(target, v.clone(), scope, false)?;
                        return Ok(v);
                    }
                }
                let bin_static: &'static str = match bin {
                    "+" => "+",
                    "-" => "-",
                    "*" => "*",
                    "/" => "/",
                    "%" => "%",
                    "**" => "**",
                    "<<" => "<<",
                    ">>" => ">>",
                    ">>>" => ">>>",
                    "&" => "&",
                    "|" => "|",
                    "^" => "^",
                    _ => return Err(Ctl::Unsupported(format!("operator {op}"))),
                };
                self.binary(bin_static, &cur, &rhs)?
            }
        };
        self.bind_pat(target, new.clone(), scope, false)?;
        Ok(new)
    }

    fn eval_call(
        &mut self,
        callee: &Expr,
        args: &[ArrayItem],
        optional: bool,
        scope: &ScopeRef,
    ) -> R {
        if let Expr::SuperMember { prop, computed } = callee {
            let key = self.member_key(prop, *computed, scope)?;
            let f = self.super_get(scope, &key)?;
            let this = scope.lookup("this").unwrap_or(V::Undef);
            let argv = self.eval_args(args, scope)?;
            return self.call(&f, this, argv);
        }
        if let Expr::Member {
            obj,
            prop,
            computed,
            optional: opt_member,
        } = callee
        {
            let this = self.eval(obj, scope)?;
            if *opt_member && this.is_nullish() {
                return Ok(V::Undef);
            }
            let key = self.member_key(prop, *computed, scope)?;
            let argv = self.eval_args(args, scope)?;
            if this.is_nullish() {
                return self.type_error(&format!(
                    "Cannot read properties of {} (reading '{key}')",
                    if matches!(this, V::Null) {
                        "null"
                    } else {
                        "undefined"
                    }
                ));
            }
            return self.call_method(&this, &key, argv);
        }
        let f = self.eval(callee, scope)?;
        if optional && f.is_nullish() {
            return Ok(V::Undef);
        }
        let argv = self.eval_args(args, scope)?;
        if !f.is_function() {
            let name = match callee {
                Expr::Ident(n) => n.to_string(),
                _ => "expression".to_string(),
            };
            return self.type_error(&format!("{name} is not a function"));
        }
        self.call(&f, V::Undef, argv)
    }

    pub(super) fn call_method(&mut self, this: &V, name: &str, args: Vec<V>) -> R {
        // a Number/String/Boolean wrapper's valueOf and toString act on the primitive it holds
        if matches!(name, "valueOf" | "toString") && super::intrinsics::boxed_prim(this).is_some() {
            let prim = Self::unwrap_primitive(this);
            return self.call_method(&prim, name, args);
        }
        if matches!(this, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Proxy(..))) {
            let f = self.get_member(this, name)?;
            if f.is_function() {
                return self.call(&f, this.clone(), args);
            }
            return self.type_error(&format!("{name} is not a function"));
        }
        // a method the page put on a builtin prototype (`String.prototype.shout = ...`)
        if !matches!(this, V::Obj(_)) {
            if let Some(f) = self.user_proto_lookup(this, name)? {
                if f.is_function() {
                    return self.call(&f, this.clone(), args);
                }
            }
        }
        if matches!(this, V::Obj(_)) && this.host_kind().is_none() {
            match self.find_prop(this, name) {
                // a builtin left in place is dispatched by name below (the fast path)
                Some(Found::Data(f)) if f.is_function() && !super::intrinsics::is_native(&f) => {
                    return self.call(&f, this.clone(), args)
                }
                Some(Found::Accessor { get: Some(g), .. }) => {
                    let f = self.call(&g, this.clone(), vec![])?;
                    if f.is_function() {
                        return self.call(&f, this.clone(), args);
                    }
                }
                _ => {}
            }
        }
        // a method called on a prototype object is that prototype's own native (`Array.prototype.propertyIsEnumerable(...)`)
        if matches!(this.host_kind(), Some(Host::Proto(_))) {
            if let Some(holder) = self.native_holder(this, name) {
                return self.call_proto_method(&holder, name, this.clone(), args);
            }
        }
        let builtin = self.builtin_method(this, name, &args)?;
        // a regex that ran out of time inside the builtin stops the run here, not at the next step
        if self.aborted {
            return Err(Ctl::Abort(super::budget::ABORT_MESSAGE));
        }
        if let Some(e) = self.deferred.take() {
            return Err(Ctl::Throw(e));
        }
        match builtin {
            Some(v) => Ok(v),
            None => {
                // a builtin the by-name dispatch does not cover: its intrinsic prototype runs it on `this`
                if let Some(holder) = self.native_holder(this, name) {
                    return self.call_proto_method(&holder, name, this.clone(), args);
                }
                // `window.go()` for a global the page defined, `el.handler()` for an expando
                if this.host_kind().is_some() {
                    let f = self.get_member(this, name)?;
                    if matches!(&f, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Func(_) | Kind::BoundFn(..))) {
                        return self.call(&f, this.clone(), args);
                    }
                }
                // a property holding a function value that the by-name dispatch does not cover (`Function.prototype()`)
                if matches!(this, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Host(Host::Global(_)))) {
                    let f = self.get_member(this, name)?;
                    if f.is_function() {
                        return self.call(&f, this.clone(), args);
                    }
                }
                self.type_error(&format!("{name} is not a function"))
            }
        }
    }

    // ─────────────────────────────── operators ───────────────────────────────

    pub(super) fn to_num(&mut self, v: &V) -> R<f64> {
        Ok(match v {
            V::Undef => f64::NAN,
            V::Null => 0.0,
            V::Bool(b) => f64::from(u8::from(*b)),
            V::Num(n) => *n,
            V::BigInt(_) => return self.type_error("Cannot convert a BigInt value to a number"),
            V::Str(s) => to_number_str(s),
            // ToNumber of a Symbol is a TypeError
            V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Symbol(..)) => {
                return self.type_error("Cannot convert a Symbol value to a number")
            }
            V::Obj(_) => {
                let p = self.to_primitive(v, "number")?;
                if matches!(p, V::Obj(_)) {
                    f64::NAN
                } else {
                    self.to_num(&p)?
                }
            }
        })
    }

    pub(super) fn to_str(&mut self, v: &V) -> R<String> {
        Ok(match v {
            V::Undef => "undefined".into(),
            V::Null => "null".into(),
            V::Bool(b) => b.to_string(),
            V::Num(n) => num_to_string(*n),
            V::BigInt(b) => b.to_string(),
            V::Str(s) => s.to_string(),
            V::Obj(o) => {
                if let Some(r) = self.user_to_primitive(v, "string")? {
                    return self.to_str(&r);
                }
                enum K {
                    Arr(Vec<V>),
                    Err,
                    Host(Host),
                    Func(Rc<str>),
                    Native(String),
                    Sym(Rc<str>),
                    Other,
                }
                let k = match &*o.kind.borrow() {
                    Kind::Array(a) => K::Arr(a.clone()),
                    Kind::Error => K::Err,
                    Kind::Host(h) => K::Host(h.clone()),
                    Kind::Func(c) => K::Func(super::intrinsics::function_source(o, &c.def.source)),
                    Kind::Bound(_, n) => K::Native(format!("function {n}() {{ [native code] }}")),
                    Kind::BoundFn(..) => K::Native("function () { [native code] }".into()),
                    Kind::Symbol(_, d) => K::Sym(d.clone()),
                    _ => K::Other,
                };
                match k {
                    K::Arr(items) => {
                        // an array that contains itself joins as nothing there; nesting is bounded
                        let me = Rc::as_ptr(o);
                        if self.join_stack.contains(&me) {
                            return Ok(String::new());
                        }
                        self.nest_enter()?;
                        self.join_stack.push(me);
                        let mut parts = Vec::new();
                        let mut failed = None;
                        for i in &items {
                            if i.is_nullish() {
                                parts.push(String::new());
                                continue;
                            }
                            match self.to_str(i) {
                                Ok(s) => parts.push(s),
                                Err(e) => {
                                    failed = Some(e);
                                    break;
                                }
                            }
                        }
                        self.join_stack.pop();
                        self.nest_leave();
                        if let Some(e) = failed {
                            return Err(e);
                        }
                        parts.join(",")
                    }
                    K::Err => {
                        let name = v
                            .own("name")
                            .map(|n| self.to_str(&n))
                            .transpose()?
                            .unwrap_or_default();
                        let msg = v
                            .own("message")
                            .map(|n| self.to_str(&n))
                            .transpose()?
                            .unwrap_or_default();
                        if msg.is_empty() {
                            name
                        } else {
                            format!("{name}: {msg}")
                        }
                    }
                    K::Host(h) => self.host_to_string(&h),
                    K::Func(src) => src.to_string(),
                    K::Native(s) => s,
                    K::Sym(d) => format!("Symbol({d})"),
                    K::Other => {
                        if let Some(V::Str(s)) = v.own("%cssval") {
                            return Ok(s.to_string());
                        }
                        if v.own("%usp").is_some() {
                            let mut ser = url::form_urlencoded::Serializer::new(String::new());
                            for p in v.own("%usp").and_then(|a| a.array_items()).unwrap_or_default() {
                                let it = p.array_items().unwrap_or_default();
                                let s = |x: Option<&V>| if let Some(V::Str(s)) = x { s.to_string() } else { String::new() };
                                ser.append_pair(&s(it.first()), &s(it.get(1)));
                            }
                            return Ok(ser.finish());
                        }
                        let p = self.to_primitive(v, "string")?;
                        if matches!(p, V::Obj(_)) {
                            "[object Object]".into()
                        } else {
                            self.to_str(&p)?
                        }
                    }
                }
            }
        })
    }

    pub(super) fn binary(&mut self, op: &str, a: &V, b: &V) -> R {
        Ok(match op {
            "+" => {
                let (a, b) = (&self.to_primitive(a, "default")?, &self.to_primitive(b, "default")?);
                let strish = |v: &V| matches!(v, V::Str(_) | V::Obj(_));
                if strish(a) || strish(b) {
                    let (x, y) = (self.to_str(a)?, self.to_str(b)?);
                    self.check_string_len(x.len() + y.len())?;
                    V::str(&(x + &y))
                } else {
                    self.numeric_binary("+", a, b)?
                }
            }
            "-" | "*" | "/" | "%" | "**" | "&" | "|" | "^" | "<<" | ">>" | ">>>" => self.numeric_binary(op, a, b)?,
            "===" => V::Bool(strict_eq(a, b)),
            "!==" => V::Bool(!strict_eq(a, b)),
            "==" => V::Bool(self.loose_eq(a, b)?),
            "!=" => V::Bool(!self.loose_eq(a, b)?),
            "<" | ">" | "<=" | ">=" => {
                let (a, b) = (&self.to_primitive(a, "number")?, &self.to_primitive(b, "number")?);
                if let (V::Str(x), V::Str(y)) = (a, b) {
                    V::Bool(match op {
                        "<" => x < y,
                        ">" => x > y,
                        "<=" => x <= y,
                        _ => x >= y,
                    })
                } else {
                    let ord = self.compare_numeric(a, b)?;
                    V::Bool(match (op, ord) {
                        (_, None) => false,
                        ("<", Some(o)) => o.is_lt(),
                        (">", Some(o)) => o.is_gt(),
                        ("<=", Some(o)) => o.is_le(),
                        (_, Some(o)) => o.is_ge(),
                    })
                }
            }
            "instanceof" => V::Bool(self.instanceof_op(a, b)?),
            "in" => {
                let _key = self.to_str(a)?;
                let key = self.to_prop_key(a)?;
                if let V::Obj(o) = b {
                    let proxy = match &*o.kind.borrow() {
                        Kind::Proxy(t, h) => Some((t.clone(), h.clone())),
                        _ => None,
                    };
                    if let Some((t, h)) = proxy {
                        let trap = self.get_member(&h, "has")?;
                        if trap.is_function() {
                            let k = if let Some(rest) = key.strip_prefix("@@") { self.symbol_for_key(rest) } else { V::str(&key) };
                            let r = self.call(&trap, h, vec![t, k])?;
                            return Ok(V::Bool(r.truthy()));
                        }
                        return self.binary("in", a, &t);
                    }
                }
                V::Bool(match b {
                    V::Obj(_) => {
                        self.has_own(b, &key)
                            || self.find_prop(b, &key).is_some()
                            || b.array_items()
                                .is_some_and(|i| key.parse::<usize>().is_ok_and(|n| n < i.len()))
                            // host objects answer for their computed properties; the rest only for their own chain
                            || (b.host_kind().is_some() && !matches!(self.get_member(b, &key)?, V::Undef))
                    }
                    _ => return self.type_error("Cannot use 'in' operator on a primitive"),
                })
            }
            _ => return Err(Ctl::Unsupported(format!("operator {op}"))),
        })
    }

    fn loose_eq(&mut self, a: &V, b: &V) -> R<bool> {
        Ok(match (a, b) {
            (V::Undef | V::Null, V::Undef | V::Null) => true,
            (V::Undef | V::Null, _) | (_, V::Undef | V::Null) => false,
            (V::Obj(_), V::Obj(_)) => strict_eq(a, b),
            (V::Str(_), V::Str(_)) => strict_eq(a, b),
            (V::Obj(_), _) | (_, V::Obj(_)) => {
                let (x, y) = (self.to_primitive(a, "default")?, self.to_primitive(b, "default")?);
                if matches!(x, V::Obj(_)) || matches!(y, V::Obj(_)) {
                    return Ok(strict_eq(&x, &y));
                }
                return self.loose_eq(&x, &y);
            }
            (V::BigInt(_), _) | (_, V::BigInt(_)) => self.bigint_loose_eq(a, b),
            _ => self.to_num(a)? == self.to_num(b)?,
        })
    }

    pub(super) fn own_entries(&mut self, v: &V) -> Vec<(String, V)> {
        self.enumerable_entries(v)
    }

    /// The values `for...of` / spread / destructuring iterate.
    pub(super) fn iterate(&mut self, v: &V) -> R<Vec<V>> {
        match v {
            V::Str(s) => Ok(s.chars().map(|c| V::str(&c.to_string())).collect()),
            V::Obj(o) => {
                enum It {
                    List(Vec<V>),
                    Pairs(Vec<(V, V)>),
                    Host(Host),
                    No,
                }
                let it = match &*o.kind.borrow() {
                    Kind::Array(a) | Kind::Set(a) => It::List(a.clone()),
                    Kind::Typed(t) => It::List(t.items()),
                    Kind::Map(m) => It::Pairs(m.clone()),
                    Kind::Host(h) => It::Host(h.clone()),
                    Kind::Proxy(t, _) if t.is_array() => It::List(t.array_items().unwrap_or_default()),
                    _ => It::No,
                };
                match it {
                    It::List(l) => Ok(l),
                    It::Pairs(p) => Ok(p.into_iter().map(|(k, x)| V::array(vec![k, x])).collect()),
                    It::Host(h) => self.host_iterate(&h),
                    It::No => {
                        // a FormData iterates its [name, value] entries
                        if let Some(items) = v.own("%fd").and_then(|i| i.array_items()) {
                            return Ok(items);
                        }
                        if let Some(items) = v.own("%gen_items").and_then(|i| i.array_items()) {
                            // the rest of a materialized iterator: what `next()` has not handed out yet
                            let pos = match v.own("%gen_pos") {
                                Some(V::Num(n)) => (n as usize).min(items.len()),
                                _ => 0,
                            };
                            v.set_own("%gen_pos", V::Num(items.len() as f64));
                            return Ok(items.into_iter().skip(pos).collect());
                        }
                        self.iterate_protocol(v)
                    }
                }
            }
            _ => self.type_error("value is not iterable"),
        }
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

/// The arithmetic and comparisons on two numbers, which need no conversion. `None` for an operator that does.
#[inline]
fn num_binop(op: &str, x: f64, y: f64) -> Option<V> {
    Some(match op.as_bytes() {
        b"+" => V::Num(x + y),
        b"-" => V::Num(x - y),
        b"*" => V::Num(x * y),
        b"/" => V::Num(x / y),
        b"<" => V::Bool(x < y),
        b">" => V::Bool(x > y),
        b"<=" => V::Bool(x <= y),
        b">=" => V::Bool(x >= y),
        b"===" | b"==" => V::Bool(x == y),
        b"!==" | b"!=" => V::Bool(x != y),
        _ => return None,
    })
}

/// An own data property of a plain object, if `v` is one that has it (accessors are the slow path's business).
#[inline]
fn plain_own(v: &V, name: &str) -> Option<V> {
    let V::Obj(o) = v else { return None };
    if !matches!(&*o.kind.borrow(), Kind::Plain) || !o.accessors.borrow().is_empty() {
        return None;
    }
    o.props.borrow().iter().find(|(k, _)| &**k == name).map(|(_, x)| x.clone())
}

/// Does a block declare anything that lives in a scope of its own (`let`, `const`, `class`, a function declaration)?
fn block_declares(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| matches!(bare(s), Stmt::Var(_, false) | Stmt::ClassDecl(..) | Stmt::FuncDecl(..)))
}

/// A short source-like name for an expression, for error messages.
pub(super) fn describe_expr(e: &Expr) -> String {
    match e {
        Expr::Ident(n) => n.to_string(),
        Expr::Member { obj, prop, computed: false, .. } => match &**prop {
            Expr::Str(p) => format!("{}.{p}", describe_expr(obj)),
            _ => describe_expr(obj),
        },
        Expr::Member { obj, .. } => format!("{}[...]", describe_expr(obj)),
        Expr::This => "this".into(),
        Expr::Call { callee, .. } => format!("{}(...)", describe_expr(callee)),
        _ => "expression".into(),
    }
}

fn pat_names(p: &Pat, out: &mut Vec<Rc<str>>) {
    match p {
        Pat::Ident(n) => out.push(n.name.clone()),
        Pat::Object(props, rest) => {
            for pr in props {
                pat_names(&pr.pat, out);
            }
            if let Some(r) = rest {
                out.push(r.clone());
            }
        }
        Pat::Array(items, rest) => {
            for it in items.iter().flatten() {
                pat_names(&it.0, out);
            }
            if let Some(r) = rest {
                pat_names(r, out);
            }
        }
        Pat::Target(_) => {}
    }
}

/// The statement under any position wrappers.
pub(super) fn bare(s: &Stmt) -> &Stmt {
    match s {
        Stmt::At(_, _, inner) => bare(inner),
        other => other,
    }
}

/// Names `var` declares anywhere in `stmts`, not looking inside nested functions.
fn collect_vars(stmts: &[Stmt], out: &mut Vec<Rc<str>>) {
    for s in stmts {
        match s {
            Stmt::Var(decls, true) => decls.iter().for_each(|(p, _)| pat_names(p, out)),
            Stmt::If(_, a, b) => {
                collect_vars(std::slice::from_ref(a), out);
                if let Some(b) = b {
                    collect_vars(std::slice::from_ref(b), out);
                }
            }
            Stmt::For { init, body, .. } => {
                if let Some(i) = init {
                    collect_vars(std::slice::from_ref(i), out);
                }
                collect_vars(std::slice::from_ref(body), out);
            }
            Stmt::ForOf { body, .. } => collect_vars(std::slice::from_ref(body), out),
            Stmt::While(_, b) | Stmt::DoWhile(b, _) | Stmt::Labeled(_, b) => collect_vars(std::slice::from_ref(b), out),
            Stmt::Try { block, handler, finalizer, .. } => {
                collect_vars(block, out);
                if let Some(h) = handler {
                    collect_vars(h, out);
                }
                if let Some(f) = finalizer {
                    collect_vars(f, out);
                }
            }
            Stmt::Switch(_, cases) => cases.iter().for_each(|(_, b)| collect_vars(b, out)),
            Stmt::Block(b) => collect_vars(b, out),
            Stmt::At(_, _, b) => collect_vars(std::slice::from_ref(b), out),
            _ => {}
        }
    }
}
