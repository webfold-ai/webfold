//! Tree-walking evaluator for the interpreted JavaScript subset.
//!
//! The interpreter's state (`Interp`, `Scope`, `Env`, `Ctl`) is in `interp.rs`; it is re-exported from here.

use super::objects::Found;
pub(super) use super::astutil::{bare, describe_expr};
use super::astutil::{block_declares, collect_vars};
use super::value::*;
pub(super) use super::interp::*;
use std::rc::Rc;

impl<'a> Interp<'a> {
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
            Pat::Array(elems, rest) => self.bind_array_pat(elems, rest, &v, scope, declare),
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
                    if ob.flags.get() & FROZEN == 0 {
                      if let Kind::Array(a) = &mut *ob.kind.borrow_mut() {
                        let i = *n as usize;
                        if i as f64 == *n && i < a.len() {
                            a[i] = v;
                            return Ok(());
                        }
                      }
                    }
                }
                let key = self.to_prop_key(&kv)?;
                self.set_member(&o, &key, v)
            }
            _ => Err(Ctl::Unsupported("assignment target".into())),
        }
    }

    pub(super) fn member_key(&mut self, prop: &Expr, computed: bool, scope: &ScopeRef) -> R<String> {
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
    pub(super) fn exec_fn_body(&mut self, def: &FuncDef, stmts: &[Stmt], scope: &ScopeRef) -> R<()> {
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

    /// A block with a scope of its own, made here and given up on leaving (see `cycles.rs`).
    fn exec_scoped(&mut self, stmts: &[Stmt], parent: &ScopeRef) -> R<()> {
        let inner = Scope::new(Some(parent.clone()));
        let r = self.exec_block(stmts, &inner);
        super::cycles::release(&inner);
        r
    }

    pub(super) fn exec_block(&mut self, stmts: &[Stmt], scope: &ScopeRef) -> R<()> {
        self.hoist(stmts, scope);
        for s in stmts {
            self.exec(s, scope)?;
        }
        Ok(())
    }

    pub(super) fn exec(&mut self, s: &Stmt, scope: &ScopeRef) -> R<()> {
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
            Stmt::Block(b) if block_declares(b) => self.exec_scoped(b, scope),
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
                super::cycles::release(&inner);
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
                if !*is_in {
                    return self.exec_for_of(*is_await, pat, iter, body, scope, &labels);
                }
                let it = self.eval(iter, scope)?;
                for item in self.for_in_keys(&it) {
                    let inner = Scope::new(Some(scope.clone()));
                    self.bind_pat(pat, item, &inner, true)?;
                    let r = self.exec(body, &inner);
                    super::cycles::release(&inner);
                    match loop_step(&labels, r) {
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
                let mut result = self.exec_scoped(block, scope);
                if let (Err(Ctl::Throw(exc)), Some(h)) = (&result, handler) {
                    let inner = Scope::new(Some(scope.clone()));
                    if let Some(p) = param {
                        self.bind_pat(p, exc.clone(), &inner, true)?;
                    }
                    result = self.exec_block(h, &inner);
                    super::cycles::release(&inner);
                }
                if let Some(f) = finalizer {
                    self.exec_scoped(f, scope)?;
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
            Target::Bound(t, n) if matches!(t.host_kind(), Some(Host::Global("TypedArray"))) => {
                self.typed_shared_static(&n, &this, &args)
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
        if self.depth > super::stack::max_call_depth() {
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
        r
    }

    fn call_closure_inner(
        &mut self,
        def: &Rc<FuncDef>,
        cscope: &ScopeRef,
        captured_this: V,
        callee: (&V, V),
        args: Vec<V>,
    ) -> R {
        let scope = Scope::new(Some(cscope.clone()));
        scope.is_fn.set(true);
        self.scope_stack.push(scope.clone());
        let r = self.call_closure_run(def, &scope, captured_this, callee, args);
        // the call is over: a scope that only its own closures still reach is garbage (see `cycles.rs`)
        self.scope_stack.pop();
        super::cycles::release(&scope);
        r
    }

    fn call_closure_run(
        &mut self,
        def: &Rc<FuncDef>,
        scope: &ScopeRef,
        captured_this: V,
        (callee, this): (&V, V),
        args: Vec<V>,
    ) -> R {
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
        let bound = self.bind_params(def, scope, &args);
        if def.is_async && !def.generator {
            // an async function reports a bad parameter through its promise
            return match bound {
                Err(Ctl::Throw(e)) => Ok(self.promise_rejected(e)),
                Err(other) => Err(other),
                Ok(()) => self.start_async(def, scope.clone()),
            };
        }
        bound?;
        if def.generator {
            return self.make_generator(def, scope.clone(), callee);
        }
        self.run_body(def, scope)
    }

    fn bind_params(&mut self, def: &Rc<FuncDef>, scope: &ScopeRef, args: &[V]) -> R<()> {
        for (i, (pat, default)) in def.params.iter().enumerate() {
            let mut v = args.get(i).cloned().unwrap_or(V::Undef);
            if matches!(v, V::Undef) {
                if let Some(d) = default {
                    v = self.eval(d, scope)?;
                }
            }
            self.bind_pat(pat, v, scope, true)?;
        }
        if let Some(r) = &def.rest {
            let tail = args.get(def.params.len()..).unwrap_or(&[]).to_vec();
            self.bind_pat(r, V::array(tail), scope, true)?;
        }
        Ok(())
    }

    pub(super) fn eval_args(&mut self, items: &[ArrayItem], scope: &ScopeRef) -> R<Vec<V>> {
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
                        if &**name == "length" {
                            if let V::Obj(ob) = &o {
                                if let Kind::Array(a) = &*ob.kind.borrow() {
                                    return Ok(V::Num(a.len() as f64));
                                }
                            }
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
                self.co_await(v)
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
            Expr::Yield(arg, delegate) => self.eval_yield(arg, *delegate, scope),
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
                "a promise that nothing will settle is still pending when the call returns".into(),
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
                    ob.remove_prop(&key);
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
    }}
