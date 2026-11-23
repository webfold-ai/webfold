//! Async functions and async generators.
//!
//! An async function's body runs on a coroutine (`coro.rs`) from the call to the first `await`, synchronously, as in
//! JavaScript. `await v` registers the two reactions that resume the body on `v`'s promise, one microtask after it settles
//! (a promise, or a plain value wrapped in one, costs one tick; a thenable three), and parks. The function's result promise
//! settles when the body ends. An async generator adds a queue of `next`/`return`/`throw` requests, answered in order as
//! the body yields.
//!
//! `await` outside any coroutine (the top level of a script evaluated with `awaitPromise`) still waits by running the event
//! loop from inside the call (`runtime.rs`, `await_value`).

use super::coro::*;
use super::eval::*;
use super::generators::iter_result;
use super::value::*;
use std::rc::Rc;

impl Interp<'_> {
    /// The call of an async function, its parameters bound: runs the body to its first `await`, returns the result promise.
    pub(super) fn start_async(&mut self, def: &Rc<FuncDef>, scope: ScopeRef) -> R {
        let d = def.clone();
        let cell = self.co_new(CoKind::Async, def.strict, move |it, _first| {
            it.run_body(&d, &scope)
        })?;
        let p = self.new_promise();
        *cell.promise.borrow_mut() = p.clone();
        let w = Wake::Next(V::Undef);
        match self.co_resume(&cell, w)? {
            Resumed::Parked(_) => {}
            Resumed::Done(r) => self.async_finish(&cell, r)?,
        }
        Ok(p)
    }

    /// The body ended: settle the result promise with its value or its exception.
    fn async_finish(&mut self, cell: &Rc<CoCell>, r: R) -> R<()> {
        let p = cell.promise.borrow().clone();
        match r {
            Ok(v) => self.resolve_promise(&p, v),
            Err(Ctl::Throw(e)) => self.settle_promise(&p, e, true),
            Err(other) => return Err(other),
        }
        Ok(())
    }

    /// `await v`.
    pub(super) fn co_await(&mut self, v: V) -> R {
        let Some(cell) = self.co_current().filter(|c| c.kind != CoKind::Generator) else {
            return self.await_value(v);
        };
        let p = if Self::promise_state(&v).is_some() {
            v
        } else {
            let p = self.new_promise();
            self.resolve_promise(&p, v);
            p
        };
        let holder = V::Obj(Obj::new(Kind::Coro(cell)));
        let ok = V::Obj(Obj::new(Kind::Bound(holder.clone(), Rc::from("%co_ok"))));
        let err = V::Obj(Obj::new(Kind::Bound(holder, Rc::from("%co_err"))));
        self.promise_then(&p, ok, err, false);
        match self.co_suspend(Park::Await)? {
            Wake::Next(x) => Ok(x),
            Wake::Throw(e) => Err(Ctl::Throw(e)),
            Wake::Return(r) => Err(Ctl::Return(r)),
        }
    }

    /// The reaction of an `await`: resume the body with the settled value.
    pub(super) fn co_wake(&mut self, cell: &Rc<CoCell>, wake: Wake) -> R<()> {
        if cell.state.get() == CoState::Done {
            return Ok(());
        }
        match cell.kind {
            CoKind::Async => {
                let r = self.co_resume(cell, wake)?;
                match r {
                    Resumed::Parked(_) => Ok(()),
                    Resumed::Done(r) => self.async_finish(cell, r),
                }
            }
            _ => {
                let r = self.co_resume(cell, wake)?;
                self.asyncgen_after(cell, r)?;
                self.asyncgen_drain(cell)
            }
        }
    }

    /// Make a generator that has not started, or is done, unresumable.
    pub(super) fn co_close(&mut self, cell: &Rc<CoCell>) {
        cell.state.set(CoState::Done);
        cell.take_coroutine();
    }

    // ───────────────────────────── async generators ─────────────────────────────

    /// `next(v)`, `return(v)` or `throw(e)` on an async generator: a promise for `{ value, done }`.
    pub(super) fn asyncgen_request(&mut self, cell: &Rc<CoCell>, wake: Wake) -> R {
        let p = self.new_promise();
        cell.queue.borrow_mut().push_back((wake, p.clone()));
        if !cell.busy.get() {
            self.asyncgen_drain(cell)?;
        }
        Ok(p)
    }

    /// Answer the queued requests in order, as long as the body is not awaiting.
    fn asyncgen_drain(&mut self, cell: &Rc<CoCell>) -> R<()> {
        loop {
            if cell.busy.get() {
                return Ok(());
            }
            let Some((w, p)) = cell.queue.borrow().front().cloned() else {
                return Ok(());
            };
            if cell.state.get() == CoState::Start && !matches!(w, Wake::Next(_)) {
                self.co_close(cell);
            }
            if cell.state.get() == CoState::Done {
                cell.queue.borrow_mut().pop_front();
                match w {
                    Wake::Next(_) => self.resolve_promise(&p, iter_result(V::Undef, true)),
                    Wake::Return(v) => {
                        // `return(v)` on a finished generator waits for `v`
                        let awaited = self.promise_resolved(v);
                        let holder = V::object(vec![("%agp", p.clone())]);
                        let ok =
                            V::Obj(Obj::new(Kind::Bound(holder.clone(), Rc::from("%ag_done"))));
                        let err = V::Obj(Obj::new(Kind::Bound(holder, Rc::from("%ag_fail"))));
                        self.promise_then(&awaited, ok, err, false);
                    }
                    Wake::Throw(e) => self.settle_promise(&p, e, true),
                }
                continue;
            }
            cell.busy.set(true);
            let r = self.co_resume(cell, w)?;
            self.asyncgen_after(cell, r)?;
        }
    }

    /// The body parked or ended: answer the request it was working on.
    fn asyncgen_after(&mut self, cell: &Rc<CoCell>, r: Resumed) -> R<()> {
        let front = |cell: &Rc<CoCell>| cell.queue.borrow_mut().pop_front().map(|(_, p)| p);
        match r {
            // the reaction that resumes the body is registered; the request stays at the front
            Resumed::Parked(Park::Await) => {}
            Resumed::Parked(Park::Yield(v)) => {
                cell.busy.set(false);
                if let Some(p) = front(cell) {
                    self.resolve_promise(&p, iter_result(v, false));
                }
            }
            Resumed::Done(Ok(v)) => {
                cell.busy.set(false);
                if let Some(p) = front(cell) {
                    self.resolve_promise(&p, iter_result(v, true));
                }
            }
            Resumed::Done(Err(Ctl::Throw(e))) => {
                cell.busy.set(false);
                if let Some(p) = front(cell) {
                    self.settle_promise(&p, e, true);
                }
            }
            Resumed::Done(Err(other)) => {
                cell.busy.set(false);
                return Err(other);
            }
        }
        Ok(())
    }

    /// The native callbacks of promise reactions that belong to coroutines.
    pub(super) fn coro_native(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = args.first().cloned().unwrap_or(V::Undef);
        if let V::Obj(o) = this {
            let cell = match &*o.kind.borrow() {
                Kind::Coro(c) => Some(c.clone()),
                _ => None,
            };
            if let Some(cell) = cell {
                match name {
                    "%co_ok" => self.co_wake(&cell, Wake::Next(a0))?,
                    "%co_err" => self.co_wake(&cell, Wake::Throw(a0))?,
                    _ => return Ok(None),
                }
                return Ok(Some(V::Undef));
            }
        }
        match (name, this.own("%agp")) {
            ("%ag_done", Some(p)) => self.resolve_promise(&p, iter_result(a0, true)),
            ("%ag_fail", Some(p)) => self.settle_promise(&p, a0, true),
            _ => return Ok(None),
        }
        Ok(Some(V::Undef))
    }
}
