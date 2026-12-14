//! Generators and lazy iteration.
//!
//! A generator function's call makes a generator object holding a coroutine (`coro.rs`) that has not started; `next`,
//! `return` and `throw` resume it, and `yield` parks it. `yield*` forwards the three to an inner iterator. Nothing runs
//! ahead of `next`: an infinite generator is as good as a finite one, and a `finally` block runs when the generator is
//! closed.
//!
//! The consumers that must not read ahead (`for...of`, array destructuring, `yield*`) pull one value at a time through
//! [`Iter`], and close the iterator (`return()`) when they stop early. The eager `iterate()` stays for the builtins that
//! consume a whole iterable (`Array.from`, spread, `new Map(iterable)`).

use super::coro::*;
use super::eval::*;
use super::objects::{SYM_ASYNC_ITERATOR, SYM_ITERATOR};
use super::value::*;
use std::rc::Rc;

impl Clone for Wake {
    fn clone(&self) -> Self {
        match self {
            Wake::Next(v) => Wake::Next(v.clone()),
            Wake::Throw(v) => Wake::Throw(v.clone()),
            Wake::Return(v) => Wake::Return(v.clone()),
        }
    }
}

/// `{ value, done }`.
pub(super) fn iter_result(value: V, done: bool) -> V {
    V::object(vec![("value", value), ("done", V::Bool(done))])
}

/// The coroutine behind a generator object.
pub(super) fn coro_of(g: &V) -> Option<Rc<CoCell>> {
    match g.own("%coro") {
        Some(V::Obj(o)) => match &*o.kind.borrow() {
            Kind::Coro(c) => Some(c.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// An iteration in progress.
pub(super) enum Iter {
    /// A snapshot of a built-in iterable (array, string, set, map, typed array, DOM list).
    Items { items: Vec<V>, pos: usize },
    /// A generator object, driven directly.
    Gen(V),
    /// Any other iterator: the object and its `next` method; `from_sync` wraps a sync iterator for `for await`.
    Proto {
        it: V,
        next: V,
        is_async: bool,
        from_sync: bool,
    },
}

impl Interp<'_> {
    /// The body of a function: its statements (or its expression), as a value.
    pub(super) fn run_body(&mut self, def: &Rc<FuncDef>, scope: &ScopeRef) -> R {
        match &def.body {
            Body::Expr(e) => self.eval(e, scope),
            Body::Block(b) => match self.exec_block(b, scope) {
                Ok(()) => Ok(V::Undef),
                Err(Ctl::Return(v)) => Ok(v),
                Err(e) => Err(e),
            },
        }
    }

    /// The call of a generator function, its parameters bound: a generator object that has not started.
    pub(super) fn make_generator(&mut self, def: &Rc<FuncDef>, scope: ScopeRef, callee: &V) -> R {
        let kind = if def.is_async {
            CoKind::AsyncGenerator
        } else {
            CoKind::Generator
        };
        let d = def.clone();
        let cell = self.co_new(kind, def.strict, move |it, _first| {
            let r = it.run_body(&d, &scope);
            match (kind, r) {
                // `return v` in an async generator awaits `v`
                (CoKind::AsyncGenerator, Ok(v)) => it.co_await(v),
                (_, r) => r,
            }
        })?;
        let g = Obj::new(Kind::Plain);
        *g.proto.borrow_mut() = self.generator_prototype(callee);
        let g = V::Obj(g);
        g.set_own("%coro", V::Obj(Obj::new(Kind::Coro(cell))));
        g.set_own(
            "%tag",
            V::str(if def.is_async {
                "AsyncGenerator"
            } else {
                "Generator"
            }),
        );
        if let V::Obj(o) = &g {
            o.nonenum
                .borrow_mut()
                .extend([Rc::from("%coro"), Rc::from("%tag")]);
        }
        Ok(g)
    }

    /// `F.prototype` of a generator function: made on first use, without a `constructor`.
    fn generator_prototype(&mut self, f: &V) -> Option<V> {
        let V::Obj(o) = f else { return None };
        if let Some((_, p)) = o.props.borrow().iter().find(|(k, _)| &**k == "prototype") {
            return Some(p.clone());
        }
        let proto = self.object_with_proto(None);
        self.define_data(f, "prototype", proto.clone(), false);
        Some(proto)
    }

    /// A property of a generator object that is not stored on it: its methods, and itself as its iterator.
    pub(super) fn coro_obj_get(&mut self, g: &V, key: &str) -> Option<V> {
        let name = match key {
            "next" | "return" | "throw" => key,
            SYM_ITERATOR | SYM_ASYNC_ITERATOR => "%self",
            _ => return None,
        };
        let async_gen = coro_of(g).is_some_and(|c| c.kind == CoKind::AsyncGenerator);
        // a sync generator is its own `[Symbol.iterator]()`, an async one its own `[Symbol.asyncIterator]()`
        if (key == SYM_ITERATOR && async_gen) || (key == SYM_ASYNC_ITERATOR && !async_gen) {
            return None;
        }
        Some(V::Obj(Obj::new(Kind::Bound(g.clone(), Rc::from(name)))))
    }

    /// `next(v)`, `return(v)` and `throw(e)` of a sync generator: the `{ value, done }` object.
    pub(super) fn gen_resume(&mut self, g: &V, wake: Wake) -> R {
        let Some(cell) = coro_of(g) else {
            return self.type_error("next method called on incompatible receiver");
        };
        match (cell.state.get(), wake) {
            (CoState::Running, _) => self.type_error("Generator is already running"),
            (CoState::Done, Wake::Next(_)) => Ok(iter_result(V::Undef, true)),
            (CoState::Done, Wake::Return(v)) => Ok(iter_result(v, true)),
            (CoState::Done, Wake::Throw(e)) => Err(Ctl::Throw(e)),
            (CoState::Start, Wake::Return(v)) => {
                self.co_close(&cell);
                Ok(iter_result(v, true))
            }
            (CoState::Start, Wake::Throw(e)) => {
                self.co_close(&cell);
                Err(Ctl::Throw(e))
            }
            (_, w) => match self.co_resume(&cell, w)? {
                Resumed::Parked(Park::Yield(v)) => Ok(iter_result(v, false)),
                Resumed::Parked(Park::Await) => {
                    self.type_error("await in a generator that is not async")
                }
                Resumed::Done(Ok(v)) => Ok(iter_result(v, true)),
                Resumed::Done(Err(e)) => Err(e),
            },
        }
    }

    /// Run `next`, `return`, `throw` of a generator object (sync or async) as the page calls them.
    pub(super) fn coro_obj_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let Some(cell) = coro_of(this) else {
            return Ok(None);
        };
        let a0 = args.first().cloned().unwrap_or(V::Undef);
        let wake = match name {
            "next" => Wake::Next(a0),
            "return" => Wake::Return(a0),
            "throw" => Wake::Throw(a0),
            "%self" => return Ok(Some(this.clone())),
            // `it[Symbol.iterator]()` of a sync generator, `it[Symbol.asyncIterator]()` of an async one: the generator itself
            n if (n == SYM_ITERATOR && cell.kind != CoKind::AsyncGenerator)
                || (n == SYM_ASYNC_ITERATOR && cell.kind == CoKind::AsyncGenerator) =>
            {
                return Ok(Some(this.clone()))
            }
            _ => return Ok(None),
        };
        if cell.kind == CoKind::AsyncGenerator {
            return self.asyncgen_request(&cell, wake).map(Some);
        }
        self.gen_resume(this, wake).map(Some)
    }

    /// `yield` and `yield*` in a generator body.
    pub(super) fn eval_yield(
        &mut self,
        arg: &Option<Box<Expr>>,
        delegate: bool,
        scope: &ScopeRef,
    ) -> R {
        let v = match arg {
            Some(a) => self.eval(a, scope)?,
            None => V::Undef,
        };
        let Some(cell) = self.co_current() else {
            return Err(Ctl::Unsupported("yield outside a generator".into()));
        };
        let is_async = cell.kind == CoKind::AsyncGenerator;
        if delegate {
            return self.yield_star(v, is_async);
        }
        // an async generator awaits what it yields
        let v = if is_async { self.co_await(v)? } else { v };
        self.yield_value(v, is_async)
    }

    fn yield_value(&mut self, v: V, is_async: bool) -> R {
        match self.co_suspend(Park::Yield(v))? {
            Wake::Next(x) => Ok(x),
            Wake::Throw(e) => Err(Ctl::Throw(e)),
            Wake::Return(r) => {
                let r = if is_async { self.co_await(r)? } else { r };
                Err(Ctl::Return(r))
            }
        }
    }

    /// `yield* iterable`: every value of the inner iterator is yielded; `next(v)`, `throw(e)` and `return(v)` go to it.
    fn yield_star(&mut self, iterable: V, is_async: bool) -> R {
        let (it, next) = match self.iter_open(&iterable, is_async)? {
            Iter::Gen(g) => {
                let next = self.get_member(&g, "next")?;
                (g, next)
            }
            Iter::Proto { it, next, .. } => (it, next),
            Iter::Items { items, .. } => {
                // a built-in iterable: its values, one by one (`yield* [1, 2]`)
                for x in items {
                    let x = if is_async { self.co_await(x)? } else { x };
                    self.yield_value(x, is_async)?;
                }
                return Ok(V::Undef);
            }
        };
        let mut wake = Wake::Next(V::Undef);
        loop {
            let res = match wake {
                Wake::Next(x) => self.call(&next, it.clone(), vec![x])?,
                Wake::Throw(e) => {
                    let t = self.get_member(&it, "throw")?;
                    if !t.is_function() {
                        self.iter_close_value(&it, is_async)?;
                        return self.type_error("The iterator does not provide a 'throw' method");
                    }
                    self.call(&t, it.clone(), vec![e])?
                }
                Wake::Return(r) => {
                    let f = self.get_member(&it, "return")?;
                    if !f.is_function() {
                        let r = if is_async { self.co_await(r)? } else { r };
                        return Err(Ctl::Return(r));
                    }
                    let res = self.call(&f, it.clone(), vec![r])?;
                    let res = if is_async { self.co_await(res)? } else { res };
                    if !matches!(res, V::Obj(_)) {
                        return self.type_error("iterator result is not an object");
                    }
                    if self.get_member(&res, "done")?.truthy() {
                        return Err(Ctl::Return(self.get_member(&res, "value")?));
                    }
                    let v = self.get_member(&res, "value")?;
                    wake = self.co_suspend(Park::Yield(v))?;
                    continue;
                }
            };
            let res = if is_async { self.co_await(res)? } else { res };
            if !matches!(res, V::Obj(_)) {
                return self.type_error("iterator result is not an object");
            }
            if self.get_member(&res, "done")?.truthy() {
                return self.get_member(&res, "value");
            }
            let v = self.get_member(&res, "value")?;
            wake = self.co_suspend(Park::Yield(v))?;
        }
    }

    // ───────────────────────────── lazy iteration ─────────────────────────────

    /// Open `v` for iteration: a generator or a user iterator is read one value at a time; a built-in iterable is a snapshot.
    pub(super) fn iter_open(&mut self, v: &V, is_async: bool) -> R<Iter> {
        if let Some(cell) = coro_of(v) {
            return match (cell.kind, is_async) {
                (CoKind::Generator, _) => Ok(Iter::Gen(v.clone())),
                (CoKind::AsyncGenerator, true) => {
                    let next = self.get_member(v, "next")?;
                    Ok(Iter::Proto {
                        it: v.clone(),
                        next,
                        is_async: true,
                        from_sync: false,
                    })
                }
                _ => self.type_error("value is not iterable"),
            };
        }
        let V::Obj(o) = v else {
            return Ok(Iter::Items {
                items: self.iterate(v)?,
                pos: 0,
            });
        };
        if is_async {
            if let Some(f) = self.protocol_fn(v, SYM_ASYNC_ITERATOR)? {
                let it = self.call(&f, v.clone(), vec![])?;
                let next = self.get_member(&it, "next")?;
                return Ok(Iter::Proto {
                    it,
                    next,
                    is_async: true,
                    from_sync: false,
                });
            }
        }
        let builtin = matches!(
            &*o.kind.borrow(),
            Kind::Array(_)
                | Kind::Set(_)
                | Kind::Map(_)
                | Kind::Typed(_)
                | Kind::Host(_)
                | Kind::Proxy(..)
        ) || v.own("%fd").is_some()
            || v.own("%gen_items").is_some();
        if builtin {
            return Ok(Iter::Items {
                items: self.iterate(v)?,
                pos: 0,
            });
        }
        let Some(f) = self.protocol_fn(v, SYM_ITERATOR)? else {
            return self.type_error("value is not iterable");
        };
        let it = self.call(&f, v.clone(), vec![])?;
        if coro_of(&it).is_some_and(|c| c.kind == CoKind::Generator) {
            return Ok(Iter::Gen(it));
        }
        let next = self.get_member(&it, "next")?;
        Ok(Iter::Proto {
            it,
            next,
            is_async,
            from_sync: is_async,
        })
    }

    /// `v[key]` when it is a function (a getter is called).
    fn protocol_fn(&mut self, v: &V, key: &str) -> R<Option<V>> {
        Ok(match self.find_prop(v, key) {
            Some(super::objects::Found::Data(f)) if f.is_function() => Some(f),
            Some(super::objects::Found::Accessor { get: Some(g), .. }) => {
                let f = self.call(&g, v.clone(), vec![])?;
                f.is_function().then_some(f)
            }
            _ => None,
        })
    }

    /// The next value, or `None` when the iterator is done. For an async iteration the value is awaited.
    pub(super) fn iter_step(&mut self, it: &mut Iter) -> R<Option<V>> {
        match it {
            Iter::Items { items, pos } => {
                let v = items.get(*pos).cloned();
                *pos += 1;
                Ok(v)
            }
            Iter::Gen(g) => {
                let r = self.gen_resume(&g.clone(), Wake::Next(V::Undef))?;
                if r.own("done").is_some_and(|d| d.truthy()) {
                    return Ok(None);
                }
                Ok(Some(r.own("value").unwrap_or(V::Undef)))
            }
            Iter::Proto {
                it,
                next,
                is_async,
                from_sync,
            } => {
                let (it, next, is_async, from_sync) =
                    (it.clone(), next.clone(), *is_async, *from_sync);
                let mut r = self.call(&next, it, vec![])?;
                if is_async && !from_sync {
                    r = self.co_await(r)?;
                }
                if !matches!(r, V::Obj(_)) {
                    return self.type_error("iterator result is not an object");
                }
                if self.get_member(&r, "done")?.truthy() {
                    return Ok(None);
                }
                let v = self.get_member(&r, "value")?;
                Ok(Some(if from_sync { self.co_await(v)? } else { v }))
            }
        }
    }

    /// The iteration stops before the iterator is done: `return()` lets it clean up.
    pub(super) fn iter_close(&mut self, it: &Iter) -> R<()> {
        match it {
            Iter::Items { .. } => Ok(()),
            Iter::Gen(g) => self.gen_resume(g, Wake::Return(V::Undef)).map(|_| ()),
            Iter::Proto {
                it,
                is_async,
                from_sync,
                ..
            } => self.iter_close_value(it, *is_async && !*from_sync),
        }
    }

    fn iter_close_value(&mut self, it: &V, is_async: bool) -> R<()> {
        let f = self.get_member(it, "return")?;
        if f.is_function() {
            let r = self.call(&f, it.clone(), vec![])?;
            if is_async {
                self.co_await(r)?;
            }
        }
        Ok(())
    }

    /// Everything a generator object has left, for the eager consumers (spread, `Array.from`).
    pub(super) fn gen_collect(&mut self, g: &V) -> R<Vec<V>> {
        let mut out = Vec::new();
        let mut it = Iter::Gen(g.clone());
        while let Some(v) = self.iter_step(&mut it)? {
            out.push(v);
            self.array_len(out.len() as f64)?;
        }
        Ok(out)
    }

    /// `for (pat of iter) body`, `for await (pat of iter) body`.
    pub(super) fn exec_for_of(
        &mut self,
        is_await: bool,
        pat: &Pat,
        iter: &Expr,
        body: &Stmt,
        scope: &ScopeRef,
        labels: &[Rc<str>],
    ) -> R<()> {
        let src = self.eval(iter, scope)?;
        let mut it = self.iter_open(&src, is_await)?;
        loop {
            let Some(item) = self.iter_step(&mut it)? else {
                return Ok(());
            };
            // an async iteration over an array or a sync iterator awaits each value
            let item = if is_await && matches!(it, Iter::Items { .. }) {
                self.co_await(item)?
            } else {
                item
            };
            let inner = Scope::new(Some(scope.clone()));
            if let Err(e) = self.bind_pat(pat, item, &inner, true) {
                let _ = self.iter_close(&it);
                return Err(e);
            }
            match loop_step(labels, self.exec(body, &inner)) {
                Step::Next => {}
                Step::Break => return self.iter_close(&it),
                // an exception from the body wins over an exception from `return()`; any other way out closes normally
                Step::Fail(Ctl::Throw(e)) => {
                    let _ = self.iter_close(&it);
                    return Err(Ctl::Throw(e));
                }
                Step::Fail(e) => {
                    self.iter_close(&it)?;
                    return Err(e);
                }
            }
        }
    }

    /// Bind `[a, b = 1, ...rest]` to the values of `v`, reading only as many as the pattern names (or all, for a rest).
    pub(super) fn bind_array_pat(
        &mut self,
        elems: &[Option<(Pat, Option<Expr>)>],
        rest: &Option<Box<Pat>>,
        v: &V,
        scope: &ScopeRef,
        declare: bool,
    ) -> R<()> {
        let mut it = self.iter_open(v, false)?;
        let mut done = false;
        for el in elems {
            let item = if done {
                None
            } else {
                match self.iter_step(&mut it) {
                    Ok(Some(x)) => Some(x),
                    Ok(None) => {
                        done = true;
                        None
                    }
                    Err(e) => return Err(e),
                }
            };
            let Some((p, d)) = el else { continue };
            let mut val = item.unwrap_or(V::Undef);
            if matches!(val, V::Undef) {
                if let Some(d) = d {
                    val = match self.eval(d, scope) {
                        Ok(x) => x,
                        Err(e) => {
                            let _ = self.close_unless_done(&it, done);
                            return Err(e);
                        }
                    };
                }
            }
            if let Err(e) = self.bind_pat(p, val, scope, declare) {
                let _ = self.close_unless_done(&it, done);
                return Err(e);
            }
        }
        if let Some(r) = rest {
            let mut tail = Vec::new();
            while !done {
                match self.iter_step(&mut it)? {
                    Some(x) => tail.push(x),
                    None => done = true,
                }
            }
            return self.bind_pat(r, V::array(tail), scope, declare);
        }
        self.close_unless_done(&it, done)
    }

    fn close_unless_done(&mut self, it: &Iter, done: bool) -> R<()> {
        if done {
            Ok(())
        } else {
            self.iter_close(it)
        }
    }
}
