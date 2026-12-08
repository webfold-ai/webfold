//! The page runtime: promises, the microtask queue, timers, event listeners and event dispatch. Everything here
//! lives in the page's `World`, so a callback registered by one evaluation runs in a later one.

use super::eval::*;
use super::host::arg;
use super::value::*;
use super::world::*;
use std::rc::Rc;

/// The marker a suspended dispatch unwinds with.
pub(super) const DIALOG_SUSPEND: &str = "\u{1}dialog-suspend";

/// Timers one pump may fire before it yields, so a page that reschedules itself forever cannot hold the connection.
const MAX_TIMER_FIRINGS: usize = 5_000;

impl Interp<'_> {
    pub(super) fn w(&mut self) -> &mut World {
        self.world
            .as_mut()
            .expect("the world is held for the whole run")
    }

    /// `Date.now()`: the wall clock plus any virtual time the world has skipped.
    pub(super) fn wall_ms(&mut self) -> f64 {
        let skew = self.w().skew_ms;
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
            + skew
    }

    // ───────────────────────────── promises ─────────────────────────────

    pub(super) fn new_promise(&self) -> V {
        let p = V::Obj(Obj::new(Kind::Promise(V::Undef)));
        p.set_own("%state", V::str("pending"));
        p
    }

    /// `"pending"`, `"resolved"` or `"rejected"`; `None` for a value that is not a promise.
    pub(super) fn promise_state(p: &V) -> Option<&'static str> {
        let V::Obj(o) = p else { return None };
        if !matches!(&*o.kind.borrow(), Kind::Promise(_)) {
            return None;
        }
        Some(match p.own("%state") {
            Some(V::Str(s)) if &*s == "pending" => "pending",
            Some(V::Str(s)) if &*s == "rejected" => "rejected",
            _ => "resolved",
        })
    }

    pub(super) fn promise_value(p: &V) -> V {
        match p {
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Promise(v) => v.clone(),
                _ => V::Undef,
            },
            _ => V::Undef,
        }
    }

    /// Write one `[js-trace]` line to the page console (and stderr), when the trace flag `bit` is on.
    pub(super) fn trace_event(&mut self, bit: u8, text: &str) {
        if self.trace & bit == 0 {
            return;
        }
        let budget = self.w().trace_budget;
        if budget == 0 {
            return;
        }
        self.w().trace_budget = budget - 1;
        let line = if budget == 1 {
            format!("[js-trace] (trace limit reached: no more lines for this document) {text}")
        } else {
            format!("[js-trace] {text}")
        };
        eprintln!("{line}");
        let _ = self.console_call("debug", &[V::str(&line)]);
    }

    /// An error's `stack` (message and frames), or the string form of any other thrown value.
    pub(super) fn describe_thrown(&mut self, v: &V) -> String {
        if let Some(V::Str(s)) = v.own("stack") {
            return s.to_string();
        }
        self.to_str(v)
            .unwrap_or_else(|_| "<unprintable>".to_string())
    }

    /// Report the promises rejected with no handler after a microtask drain, as a browser does
    /// (`Uncaught (in promise) …`). Called when no script function is running, so a handler a caller is about to
    /// attach still counts.
    pub(super) fn report_unhandled(&mut self) {
        if self.depth != 0 || self.w().unhandled.is_empty() {
            return;
        }
        let list = std::mem::take(&mut self.w().unhandled);
        for p in list {
            if p.own("%handled").is_some() {
                continue;
            }
            let v = Self::promise_value(&p);
            let text = self.describe_thrown(&v);
            let page = self.env.page;
            self.engine
                .report_script_error(page, format!("Uncaught (in promise) {text}"));
        }
    }

    /// Settle a pending promise and queue its reactions.
    pub(super) fn settle_promise(&mut self, p: &V, v: V, rejected: bool) {
        if Self::promise_state(p) != Some("pending") {
            return;
        }
        if let V::Obj(o) = p {
            *o.kind.borrow_mut() = Kind::Promise(v.clone());
        }
        p.set_own(
            "%state",
            V::str(if rejected { "rejected" } else { "resolved" }),
        );
        let reactions = p
            .own("%reactions")
            .and_then(|r| r.array_items())
            .unwrap_or_default();
        p.set_own("%reactions", V::Undef);
        if rejected {
            if self.trace & 1 != 0 {
                let t = self.describe_thrown(&v);
                self.trace_event(1, &format!("promise rejected: {t}"));
            }
            if reactions.is_empty() && p.own("%handled").is_none() {
                self.w().unhandled.push(p.clone());
            }
        }
        for r in reactions {
            self.queue_reaction(&r, v.clone(), rejected);
        }
    }

    /// The promise resolution procedure: a promise adopts the state of the promise it is resolved with.
    pub(super) fn resolve_promise(&mut self, p: &V, v: V) {
        if Self::promise_state(p) != Some("pending") {
            return;
        }
        if strict_eq(p, &v) {
            let e = self.make_error("TypeError", "Chaining cycle detected for promise");
            self.settle_promise(p, e, true);
            return;
        }
        if Self::promise_state(&v).is_some() {
            // a promise is adopted in a job of its own, so `resolve(p)` settles two ticks after `p` does
            self.w().jobs.push_back(Job::Adopt {
                p: p.clone(),
                src: v,
            });
            return;
        }
        if let V::Obj(_) = &v {
            if let Some(then) = self.find_data(&v, "then").filter(V::is_function) {
                // NewPromiseResolveThenableJob: `then` is called in a job, with resolving functions for `p`
                let mk = |mode: &str| {
                    let holder = V::object(vec![("%pres", p.clone()), ("%mode", V::str(mode))]);
                    V::Obj(Obj::new(Kind::Bound(holder, std::rc::Rc::from("settle"))))
                };
                self.w().jobs.push_back(Job::Call {
                    f: then,
                    this: v.clone(),
                    args: vec![mk("resolve"), mk("reject")],
                });
                return;
            }
        }
        self.settle_promise(p, v, false);
    }

    fn queue_reaction(&mut self, reaction: &V, arg: V, rejected: bool) {
        let items = reaction.array_items().unwrap_or_default();
        let handler = items
            .get(if rejected { 1 } else { 0 })
            .cloned()
            .unwrap_or(V::Undef);
        let child = items.get(2).cloned().unwrap_or(V::Undef);
        let finally = items.get(3).is_some_and(V::truthy);
        let handler = if finally {
            // `finally` keeps the settlement and only runs its callback
            items.first().cloned().unwrap_or(V::Undef)
        } else {
            handler
        };
        let job = if finally {
            Job::Finally {
                f: handler,
                arg,
                child,
                rejected,
            }
        } else {
            Job::React {
                handler,
                arg,
                child,
                rejected,
            }
        };
        self.w().jobs.push_back(job);
    }

    /// `p.then(on_ok, on_err)`: the derived promise.
    pub(super) fn promise_then(&mut self, p: &V, on_ok: V, on_err: V, finally: bool) -> V {
        let child = self.new_promise();
        p.set_own("%handled", V::Bool(true));
        let reaction = V::array(vec![on_ok, on_err, child.clone(), V::Bool(finally)]);
        match Self::promise_state(p) {
            Some("pending") => {
                let mut list = p
                    .own("%reactions")
                    .and_then(|r| r.array_items())
                    .unwrap_or_default();
                list.push(reaction);
                p.set_own("%reactions", V::array(list));
            }
            Some(state) => {
                let rejected = state == "rejected";
                self.queue_reaction(&reaction, Self::promise_value(p), rejected);
            }
            None => {}
        }
        child
    }

    /// Wrap a value as a promise (`Promise.resolve`).
    pub(super) fn promise_resolved(&mut self, v: V) -> V {
        if Self::promise_state(&v).is_some() {
            return v;
        }
        let p = self.new_promise();
        self.resolve_promise(&p, v);
        p
    }

    pub(super) fn promise_rejected(&mut self, e: V) -> V {
        let p = self.new_promise();
        self.settle_promise(&p, e, true);
        p
    }

    /// `new Promise(executor)`.
    pub(super) fn construct_promise(&mut self, executor: &V) -> R {
        let p = self.new_promise();
        let resolve = V::Obj(Obj::new(Kind::Bound(p.clone(), Rc::from("%resolve"))));
        let reject = V::Obj(Obj::new(Kind::Bound(p.clone(), Rc::from("%reject"))));
        if let Err(e) = self.call(executor, V::Undef, vec![resolve, reject]) {
            match e {
                Ctl::Throw(v) => self.settle_promise(&p, v, true),
                other => return Err(other),
            }
        }
        Ok(p)
    }

    /// Methods of a promise object (`then`, `catch`, `finally` and the executor's resolving functions).
    pub(super) fn promise_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(match name {
            "%resolve" => {
                self.resolve_promise(this, arg(args, 0));
                Some(V::Undef)
            }
            "%reject" => {
                self.settle_promise(this, arg(args, 0), true);
                Some(V::Undef)
            }
            "then" => Some(self.promise_then(this, arg(args, 0), arg(args, 1), false)),
            "catch" => Some(self.promise_then(this, V::Undef, arg(args, 0), false)),
            "finally" => Some(self.promise_then(this, arg(args, 0), V::Undef, true)),
            _ => None,
        })
    }

    /// `Promise.all` / `allSettled` / `race` / `any` over the iterable `items`.
    pub(super) fn promise_combinator(&mut self, kind: &str, items: &V) -> R {
        let list = self.iterate(items)?;
        let out = self.new_promise();
        let state = V::object(vec![
            ("results", V::array(vec![V::Undef; list.len()])),
            ("remaining", V::Num(list.len() as f64)),
            ("promise", out.clone()),
            ("kind", V::str(kind)),
        ]);
        if list.is_empty() {
            match kind {
                "race" => {}
                "any" => {
                    let e = self.make_error("AggregateError", "All promises were rejected");
                    e.set_own("errors", V::array(vec![]));
                    self.settle_promise(&out, e, true);
                }
                _ => self.resolve_promise(&out, V::array(vec![])),
            }
            return Ok(out);
        }
        for (i, item) in list.into_iter().enumerate() {
            let p = self.promise_resolved(item);
            let ok = V::Obj(Obj::new(Kind::Bound(
                state.clone(),
                Rc::from(format!("%comb_ok:{i}")),
            )));
            let err = V::Obj(Obj::new(Kind::Bound(
                state.clone(),
                Rc::from(format!("%comb_err:{i}")),
            )));
            self.promise_then(&p, ok, err, false);
        }
        Ok(out)
    }

    /// A combinator's per-element callbacks.
    pub(super) fn combinator_step(&mut self, state: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let (which, idx) = name.split_once(':').unwrap_or((name, "0"));
        let idx: usize = idx.parse().unwrap_or(0);
        let value = arg(args, 0);
        let kind = match state.own("kind") {
            Some(V::Str(k)) => k.to_string(),
            _ => String::new(),
        };
        let promise = state.own("promise").unwrap_or(V::Undef);
        let ok = which == "%comb_ok";
        let set_result = |v: V| {
            if let Some(V::Obj(r)) = state.own("results") {
                if let Kind::Array(a) = &mut *r.kind.borrow_mut() {
                    if idx < a.len() {
                        a[idx] = v;
                    }
                }
            }
        };
        let dec = || -> f64 {
            let n = match state.own("remaining") {
                Some(V::Num(n)) => n - 1.0,
                _ => 0.0,
            };
            state.set_own("remaining", V::Num(n));
            n
        };
        match (kind.as_str(), ok) {
            ("race", true) => self.resolve_promise(&promise, value),
            ("race", false) => self.settle_promise(&promise, value, true),
            ("all", true) => {
                set_result(value);
                if dec() == 0.0 {
                    let r = state.own("results").unwrap_or(V::Undef);
                    self.resolve_promise(&promise, r);
                }
            }
            ("all", false) => self.settle_promise(&promise, value, true),
            ("allSettled", _) => {
                let entry = if ok {
                    V::object(vec![("status", V::str("fulfilled")), ("value", value)])
                } else {
                    V::object(vec![("status", V::str("rejected")), ("reason", value)])
                };
                set_result(entry);
                if dec() == 0.0 {
                    let r = state.own("results").unwrap_or(V::Undef);
                    self.resolve_promise(&promise, r);
                }
            }
            ("any", true) => self.resolve_promise(&promise, value),
            ("any", false) => {
                set_result(value);
                if dec() == 0.0 {
                    let e = self.make_error("AggregateError", "All promises were rejected");
                    let errors = state.own("results").unwrap_or(V::Undef);
                    e.set_own("errors", errors);
                    self.settle_promise(&promise, e, true);
                }
            }
            _ => {}
        }
        Ok(Some(V::Undef))
    }

    // ───────────────────────────── jobs ─────────────────────────────

    /// Run queued microtasks until none are left.
    pub(super) fn drain_jobs(&mut self) -> R<()> {
        // microtasks are not script execution: `document.currentScript` is `null` in them, even when the script that
        // queued them is still on the stack of a caller
        let running = std::mem::take(&mut self.w().script_stack);
        let out = (|| loop {
            self.drain_job_queue()?;
            if !self.scan_mutations()? {
                return Ok(());
            }
        })();
        self.w().script_stack = running;
        if out.is_ok() {
            self.report_unhandled();
        }
        out
    }

    fn drain_job_queue(&mut self) -> R<()> {
        let mut budget = 200_000usize;
        while let Some(job) = self.w().jobs.pop_front() {
            budget -= 1;
            if budget == 0 {
                return throw(self, "Error", "microtask queue did not drain");
            }
            self.run_job(job)?;
        }
        Ok(())
    }

    /// Run one queued job.
    fn run_job(&mut self, job: Job) -> R<()> {
        match job {
            Job::Call { f, this, args } => {
                if let Err(Ctl::Throw(e)) = self.call(&f, this, args) {
                    self.report_uncaught(&e);
                }
            }
            Job::React {
                handler,
                arg,
                child,
                rejected,
            } => {
                if !handler.is_function() {
                    if rejected {
                        self.settle_promise(&child, arg, true);
                    } else {
                        self.resolve_promise(&child, arg);
                    }
                    return Ok(());
                }
                match self.call(&handler, V::Undef, vec![arg]) {
                    Ok(v) => self.resolve_promise(&child, v),
                    Err(Ctl::Throw(e)) => self.settle_promise(&child, e, true),
                    Err(other) => return Err(other),
                }
            }
            Job::Adopt { p, src } => {
                src.set_own("%handled", V::Bool(true));
                let reaction = V::array(vec![V::Undef, V::Undef, p, V::Bool(false)]);
                match Self::promise_state(&src) {
                    Some("pending") => {
                        let mut list = src
                            .own("%reactions")
                            .and_then(|r| r.array_items())
                            .unwrap_or_default();
                        list.push(reaction);
                        src.set_own("%reactions", V::array(list));
                    }
                    Some(state) => self.queue_reaction(
                        &reaction,
                        Self::promise_value(&src),
                        state == "rejected",
                    ),
                    None => {}
                }
            }
            Job::Scan => {
                self.w().scan_queued = false;
                self.scan_mutations()?;
            }
            Job::Settle { p, v, rejected } => self.settle_promise(&p, v, rejected),
            Job::Finally {
                f,
                arg,
                child,
                rejected,
            } => {
                if f.is_function() {
                    match self.call(&f, V::Undef, vec![]) {
                        // `PromiseResolve(result).then(thunk)` is what the child follows: the thunk runs a tick later, and the
                        // child adopts that promise a tick after that
                        Ok(r)
                            if Self::promise_state(&r).is_none()
                                || Self::promise_state(&r) == Some("resolved") =>
                        {
                            let q = self.new_promise();
                            self.w().jobs.push_back(Job::Settle {
                                p: q.clone(),
                                v: arg,
                                rejected,
                            });
                            self.w().jobs.push_back(Job::Adopt { p: child, src: q });
                            return Ok(());
                        }
                        Ok(_) => {}
                        Err(Ctl::Throw(e)) => {
                            self.settle_promise(&child, e, true);
                            return Ok(());
                        }
                        Err(other) => return Err(other),
                    }
                }
                if rejected {
                    self.settle_promise(&child, arg, true);
                } else {
                    self.resolve_promise(&child, arg);
                }
            }
        }
        Ok(())
    }

    /// An exception no handler caught: it is the page's `Uncaught` error, not the caller's.
    pub(super) fn report_uncaught(&mut self, e: &V) {
        let text = self.to_str(e).unwrap_or_else(|_| "error".into());
        let page = self.env.page;
        self.engine
            .report_script_error(page, format!("Uncaught {text}"));
    }

    // ───────────────────────────── timers ─────────────────────────────

    pub(super) fn add_timer(&mut self, f: V, delay: f64, args: Vec<V>, repeat: bool) -> f64 {
        let delay = if delay.is_finite() && delay > 0.0 {
            delay
        } else {
            0.0
        };
        let now = self.w().now();
        let id = self.w().id();
        let seq = id;
        self.w().timers.push(Timer {
            id,
            due: now + delay,
            seq,
            f,
            args,
            every: repeat.then_some(delay.max(1.0)),
        });
        id as f64
    }

    pub(super) fn clear_timer(&mut self, id: f64) {
        let id = id as u64;
        self.w().timers.retain(|t| t.id != id);
    }

    fn next_timer(&mut self) -> Option<usize> {
        let w = self.w();
        w.timers
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                a.due
                    .partial_cmp(&b.due)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.seq.cmp(&b.seq))
            })
            .map(|(i, _)| i)
    }

    /// Fire timer `i` now. An interval is rescheduled; a timeout is gone.
    fn fire_timer(&mut self, i: usize) -> R<()> {
        let t = self.w().timers.remove(i);
        if let Some(every) = t.every {
            let now = self.w().now();
            let seq = self.w().id();
            self.w().timers.push(Timer {
                id: t.id,
                due: now.max(t.due) + every,
                seq,
                f: t.f.clone(),
                args: t.args.clone(),
                every: t.every,
            });
        }
        // a `confirm`/`prompt` nobody has answered stops the callback: it runs again from its start once the client answers
        let suspendable = t.every.is_none();
        let (was, cursor) = (self.can_suspend, self.w().dialog_cursor);
        self.can_suspend = suspendable;
        self.w().dialog_cursor = 0;
        let r = self.call(&t.f, V::host(Host::Window), t.args.clone());
        self.can_suspend = was;
        self.w().dialog_cursor = cursor;
        match r {
            Err(Ctl::Unsupported(m)) if m == DIALOG_SUSPEND => {
                self.w().timers.push(t);
                self.w().dialog_blocked = true;
                return Ok(());
            }
            Err(Ctl::Throw(e)) => self.report_uncaught(&e),
            Err(Ctl::Abort(m)) => {
                let e = self.make_error("Error", m);
                self.report_uncaught(&e);
            }
            _ => {
                if suspendable {
                    self.w().dialog_log.clear();
                }
            }
        }
        self.drain_jobs()
    }

    /// Run the timers that are due, with their microtasks. Returns when the next one is due, if any is left.
    pub(super) fn run_due_timers(&mut self) -> R<Option<f64>> {
        self.poll_live()?;
        self.drain_jobs()?;
        if self.w().dialog_blocked {
            return Ok(None);
        }
        for _ in 0..MAX_TIMER_FIRINGS {
            let Some(i) = self.next_timer() else {
                return Ok(None);
            };
            let due = self.w().timers[i].due;
            if due > self.w().now() {
                return Ok(Some(due));
            }
            // each timer callback is an entry of its own, with its own budget (a nested wait is not: it spends the
            // budget of the run that waits)
            self.reset_budget();
            self.fire_timer(i)?;
        }
        let now = self.w().now();
        Ok(Some(now))
    }

    /// One step of a nested wait (`await` on a pending promise): queued microtasks first, then the next timer, jumping
    /// the world clock to it. `false` when nothing is left to run.
    pub(super) fn spin_once(&mut self) -> R<bool> {
        if !self.w().jobs.is_empty() {
            self.drain_jobs()?;
            return Ok(true);
        }
        if self.w().dialog_blocked {
            return Ok(false);
        }
        if self.poll_live()? {
            return Ok(true);
        }
        let Some(i) = self.next_timer() else {
            // only open connections can still settle the promise: give them a moment
            if self.w().lives.is_empty() {
                return Ok(false);
            }
            self.wait_live(20);
            return Ok(true);
        };
        let due = self.w().timers[i].due;
        let now = self.w().now();
        if due > now {
            self.w().skew_ms += due - now;
        }
        self.fire_timer(i)?;
        Ok(true)
    }

    /// `await v`.
    /// The checkpoint an `await` makes before its continuation: the mutation observers' records, then the jobs that were
    /// queued before this `await` (a continuation is queued after them, so the jobs they queue come later).
    fn await_checkpoint(&mut self) -> R<()> {
        self.scan_mutations()?;
        for _ in 0..self.w().jobs.len() {
            let Some(job) = self.w().jobs.pop_front() else {
                break;
            };
            self.run_job(job)?;
        }
        Ok(())
    }

    pub(super) fn await_value(&mut self, v: V) -> R {
        self.await_checkpoint()?;
        // a thenable is adopted through its `then`, as a promise would be
        let v = if Self::promise_state(&v).is_none()
            && self.find_data(&v, "then").is_some_and(|t| t.is_function())
        {
            let p = self.new_promise();
            self.resolve_promise(&p, v);
            p
        } else {
            v
        };
        let mut guard = 100_000usize;
        loop {
            match Self::promise_state(&v) {
                None => return Ok(v),
                Some("resolved") => return Ok(Self::promise_value(&v)),
                Some("rejected") => {
                    v.set_own("%handled", V::Bool(true));
                    return Err(Ctl::Throw(Self::promise_value(&v)));
                }
                Some(_) => {
                    guard -= 1;
                    // a request held for the client cannot finish by spinning timers: hand the pending promise back
                    if !self.w().paused_reqs.is_empty() || guard == 0 || !self.spin_once()? {
                        return Err(Ctl::Unsupported(
                            "await on a promise that nothing will settle".into(),
                        ));
                    }
                }
            }
        }
    }

    pub(super) fn set_expando(&mut self, tgt: Tgt, name: &str, v: V) {
        let w = self.w();
        if let Some(slot) = w
            .expandos
            .iter_mut()
            .find(|(t, n, _)| *t == tgt && &**n == name)
        {
            slot.2 = v;
        } else {
            w.expandos.push((tgt, Rc::from(name), v));
        }
    }

    pub(super) fn get_expando(&mut self, tgt: &Tgt, name: &str) -> Option<V> {
        self.w()
            .expandos
            .iter()
            .find(|(t, n, _)| t == tgt && &**n == name)
            .map(|(_, _, v)| v.clone())
    }

    // ───────────────────────────── dialogs ─────────────────────────────

    /// A client call (not an event dispatch) begins: the dialogs it raises are numbered from the first, and a replay
    /// keeps the answers its earlier run was given.
    pub(super) fn begin_call(&mut self, opts: &super::RunOpts<'_>) {
        self.can_suspend = opts.suspend;
        if opts.suspend {
            let w = self.w();
            w.dialog_cursor = 0;
            if !opts.replay {
                w.dialog_log.clear();
            }
        }
    }

    /// `alert`, `confirm` and `prompt`. The page cannot wait for the client inside a synchronous run, so a
    /// `confirm` or `prompt` that nobody has answered yet stops the event dispatch; the dispatch runs again from its
    /// start when the answer arrives and the same call finds it in the log.
    pub(super) fn dialog_call(&mut self, kind: &str, args: &[V]) -> R {
        let message = match args.first() {
            Some(v) => self.to_str(v)?,
            None => String::new(),
        };
        let default_prompt = match args.get(1) {
            Some(v) if !v.is_nullish() => self.to_str(v)?,
            _ => String::new(),
        };
        let n = self.w().dialog_cursor;
        self.w().dialog_cursor += 1;
        if let Some(ans) = self.w().dialog_log.get(n).cloned() {
            return Ok(match ans {
                DialogAnswer::Ack => V::Undef,
                DialogAnswer::Confirm(b) => V::Bool(b),
                DialogAnswer::Prompt(Some(s)) => V::str(&s),
                DialogAnswer::Prompt(None) => V::Null,
            });
        }
        let page = self.env.page;
        self.engine
            .push_dialog_request(page, kind, &message, &default_prompt);
        match kind {
            "alert" => {
                self.w().dialog_log.push(DialogAnswer::Ack);
                Ok(V::Undef)
            }
            _ if self.can_suspend => Err(Ctl::Unsupported(DIALOG_SUSPEND.into())),
            "confirm" => Ok(V::Bool(false)),
            _ => Ok(V::Null),
        }
    }

    // ───────────────────────────── listeners and events ─────────────────────────────

    fn target_value(t: &Tgt) -> V {
        match t {
            Tgt::Window => V::host(Host::Window),
            Tgt::Document => V::host(Host::Document),
            Tgt::Element(i) => V::host(Host::Element(*i)),
        }
    }

    pub(super) fn add_listener(&mut self, tgt: Tgt, ty: &str, f: V, opts: &V) {
        if !f.is_function() && f.own("handleEvent").is_none() {
            return;
        }
        let (capture, once) = match opts {
            V::Bool(b) => (*b, false),
            V::Obj(_) => (
                opts.own("capture").is_some_and(|v| v.truthy()),
                opts.own("once").is_some_and(|v| v.truthy()),
            ),
            _ => (false, false),
        };
        let w = self.w();
        if w.listeners.iter().any(|l| {
            l.tgt == tgt && &*l.ty == ty && l.capture == capture && !l.prop && strict_eq(&l.f, &f)
        }) {
            return;
        }
        let id = w.id();
        w.listeners.push(Listener {
            id,
            tgt,
            ty: Rc::from(ty),
            f,
            capture,
            once,
            prop: false,
        });
        if let Some(sig) = opts.own("signal").filter(|s| s.own("%signal").is_some()) {
            if matches!(sig.own("aborted"), Some(V::Bool(true))) {
                self.w().listeners.retain(|l| l.id != id);
            } else {
                let mut hooks = sig
                    .own("%hooks")
                    .and_then(|a| a.array_items())
                    .unwrap_or_default();
                hooks.push(V::Num(id as f64));
                sig.set_own("%hooks", V::array(hooks));
            }
        }
    }

    pub(super) fn remove_listener(&mut self, tgt: &Tgt, ty: &str, f: &V, opts: &V) {
        let capture = match opts {
            V::Bool(b) => *b,
            V::Obj(_) => opts.own("capture").is_some_and(|v| v.truthy()),
            _ => false,
        };
        self.w().listeners.retain(|l| {
            !(l.tgt == *tgt
                && &*l.ty == ty
                && l.capture == capture
                && !l.prop
                && strict_eq(&l.f, f))
        });
    }

    /// `el.onclick = f`: one handler per target and type, replaced by the next assignment.
    pub(super) fn set_handler_property(&mut self, tgt: Tgt, ty: &str, f: V) {
        self.w()
            .listeners
            .retain(|l| !(l.prop && l.tgt == tgt && &*l.ty == ty));
        if f.is_function() {
            let id = self.w().id();
            self.w().listeners.push(Listener {
                id,
                tgt,
                ty: Rc::from(ty),
                f,
                capture: false,
                once: false,
                prop: true,
            });
        }
    }

    pub(super) fn handler_property(&mut self, tgt: &Tgt, ty: &str) -> V {
        self.w()
            .listeners
            .iter()
            .find(|l| l.prop && l.tgt == *tgt && &*l.ty == ty)
            .map_or(V::Null, |l| l.f.clone())
    }

    /// An event object: the fields the page reads, plus the bookkeeping `preventDefault` and friends use.
    pub(super) fn make_event(
        &mut self,
        ty: &str,
        bubbles: bool,
        cancelable: bool,
        extra: Vec<(String, V)>,
    ) -> V {
        let ev = V::object(vec![
            ("type", V::str(ty)),
            ("bubbles", V::Bool(bubbles)),
            ("cancelable", V::Bool(cancelable)),
            ("composed", V::Bool(false)),
            ("defaultPrevented", V::Bool(false)),
            ("isTrusted", V::Bool(false)),
            ("eventPhase", V::Num(0.0)),
            ("target", V::Null),
            ("currentTarget", V::Null),
            ("timeStamp", V::Num(self.w().now())),
            ("%evt", V::Bool(true)),
        ]);
        for (k, v) in extra {
            ev.set_own(&k, v);
        }
        ev
    }

    /// `preventDefault` and the other methods of an event object.
    pub(super) fn event_method(&mut self, this: &V, name: &str, args: &[V]) -> Option<V> {
        match name {
            "waitUntil" => {
                let mut wait = this
                    .own("%wait")
                    .and_then(|a| a.array_items())
                    .unwrap_or_default();
                wait.push(args.first().cloned().unwrap_or(V::Undef));
                this.set_own("%wait", V::array(wait));
                Some(V::Undef)
            }
            "respondWith" => {
                this.set_own("%respond", args.first().cloned().unwrap_or(V::Undef));
                Some(V::Undef)
            }
            "preventDefault" => {
                if this.own("cancelable").is_some_and(|v| v.truthy()) {
                    this.set_own("defaultPrevented", V::Bool(true));
                }
                Some(V::Undef)
            }
            "stopPropagation" => {
                this.set_own("%stop", V::Bool(true));
                Some(V::Undef)
            }
            "stopImmediatePropagation" => {
                this.set_own("%stop", V::Bool(true));
                this.set_own("%stop_now", V::Bool(true));
                Some(V::Undef)
            }
            "composedPath" => Some(V::array(vec![])),
            "initEvent" | "initUIEvent" | "initMouseEvent" | "initKeyboardEvent"
            | "initCustomEvent" | "initMessageEvent" => None,
            _ => None,
        }
    }

    fn listeners_for(&mut self, tgt: &Tgt, ty: &str, phase: u8) -> Vec<(u64, V, bool)> {
        // phase 0: capture only, 1: target (both), 2: bubble only
        self.w()
            .listeners
            .iter()
            .filter(|l| l.tgt == *tgt && &*l.ty == ty)
            .filter(|l| match phase {
                0 => l.capture,
                2 => !l.capture,
                _ => true,
            })
            .map(|l| (l.id, l.f.clone(), l.once))
            .collect()
    }

    fn invoke_listeners(&mut self, tgt: &Tgt, ev: &V, ty: &str, phase: u8) -> R<()> {
        // with script execution disabled the page's own handlers never run (DevTools evaluation still does)
        if self
            .engine
            .page_env(self.env.page)
            .is_some_and(|e| e.scripts_disabled)
        {
            return Ok(());
        }
        let node = Self::target_value(tgt);
        ev.set_own("currentTarget", node.clone());
        // an `onclick="..."` attribute runs first, as the listener registered at parse time
        if phase != 0 {
            if let Tgt::Element(i) = tgt {
                if let Some(src) = self.attr(*i, &format!("on{ty}")) {
                    let wrapped = format!("(function(event){{ {src}\n}})");
                    if let Ok(expr) = super::parse::parse_expression(&wrapped) {
                        let scope = self.global.clone();
                        let f = self.eval(&expr, &scope)?;
                        match self.call(&f, node.clone(), vec![ev.clone()]) {
                            Ok(r) => {
                                if matches!(r, V::Bool(false)) {
                                    ev.set_own("defaultPrevented", V::Bool(true));
                                }
                            }
                            Err(Ctl::Throw(e)) => self.report_uncaught(&e),
                            Err(other) => return Err(other),
                        }
                    }
                }
            }
        }
        for (id, f, once) in self.listeners_for(tgt, ty, phase) {
            if once {
                self.w().listeners.retain(|l| l.id != id);
            }
            let r = if f.is_function() {
                self.call(&f, node.clone(), vec![ev.clone()])
            } else {
                let h = self.get_member(&f, "handleEvent")?;
                self.call(&h, f.clone(), vec![ev.clone()])
            };
            match r {
                Ok(_) => {}
                Err(Ctl::Throw(e)) => self.report_uncaught(&e),
                Err(other) => return Err(other),
            }
            if ev.own("%stop_now").is_some_and(|v| v.truthy()) {
                break;
            }
        }
        Ok(())
    }

    /// The propagation path of an event at `tgt`: the target itself first, the window last.
    fn event_path(&self, tgt: &Tgt) -> Vec<Tgt> {
        let mut path = vec![tgt.clone()];
        if let Tgt::Element(i) = tgt {
            let mut cur = self.parent_of(*i);
            while let Some(p) = cur {
                path.push(Tgt::Element(p));
                cur = self.parent_of(p);
            }
        }
        if *tgt != Tgt::Window {
            if *tgt != Tgt::Document {
                path.push(Tgt::Document);
            }
            path.push(Tgt::Window);
        }
        path
    }

    /// `target.dispatchEvent(ev)` for script listeners: capture, target and bubble phases. `true` unless a listener
    /// called `preventDefault`.
    pub(super) fn dispatch_event_world(&mut self, tgt: Tgt, ev: &V) -> R<bool> {
        let ty = match ev.own("type") {
            Some(V::Str(s)) => s.to_string(),
            _ => String::new(),
        };
        let bubbles = ev.own("bubbles").is_some_and(|v| v.truthy());
        ev.set_own("target", Self::target_value(&tgt));
        ev.set_own("%stop", V::Bool(false));
        ev.set_own("%stop_now", V::Bool(false));
        let path = self.event_path(&tgt);
        ev.set_own("eventPhase", V::Num(1.0));
        for node in path.iter().skip(1).rev() {
            self.invoke_listeners(node, ev, &ty, 0)?;
            if ev.own("%stop").is_some_and(|v| v.truthy()) {
                break;
            }
        }
        if !ev.own("%stop").is_some_and(|v| v.truthy()) {
            ev.set_own("eventPhase", V::Num(2.0));
            self.invoke_listeners(&path[0], ev, &ty, 1)?;
        }
        if bubbles {
            ev.set_own("eventPhase", V::Num(3.0));
            for node in path.iter().skip(1) {
                if ev.own("%stop").is_some_and(|v| v.truthy()) {
                    break;
                }
                self.invoke_listeners(node, ev, &ty, 2)?;
            }
        }
        ev.set_own("eventPhase", V::Num(0.0));
        ev.set_own("currentTarget", V::Null);
        Ok(!ev.own("defaultPrevented").is_some_and(|v| v.truthy()))
    }
}
