//! Calls: `f(...)`, `o.m(...)`, `o[i](...)`, `super.m(...)`, and the dispatch of a method called by name.

use super::astutil::describe_expr;
use super::eval::*;
use super::objects::Found;
use super::value::*;

impl Interp<'_> {
    pub(super) fn eval_call(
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
            // `fns[0](...)`: an element called through its index is the value of that property, with `this` the array
            if *computed
                && key.as_bytes().first().is_some_and(u8::is_ascii_digit)
                && key.parse::<usize>().is_ok()
            {
                let f = self.get_member(&this, &key)?;
                if !f.is_function() {
                    return self
                        .type_error(&format!("{} is not a function", describe_expr(callee)));
                }
                return self.call(&f, this, argv);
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
            return Err(Ctl::Abort(self.abort_msg));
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
                    if matches!(&f, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Func(_) | Kind::BoundFn(..)))
                    {
                        return self.call(&f, this.clone(), args);
                    }
                }
                // a property holding a function value that the by-name dispatch does not cover (`Function.prototype()`)
                if matches!(this, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Host(Host::Global(_))))
                {
                    let f = self.get_member(this, name)?;
                    // a name the global does not have reads back as a method bound to that very name: calling it would come here again
                    let is_self = matches!(&f, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Bound(_, n) if &**n == name));
                    if f.is_function() && !is_self {
                        return self.call(&f, this.clone(), args);
                    }
                }
                // `Sub.from(...)` / `Sub.of(...)` of a class extending a typed array: the parent's static, on a `Sub`
                if matches!(name, "from" | "of") {
                    if let Some(g) = Self::typed_ancestor(this) {
                        if let Some(r) = self.typed_static(g, name, &args)? {
                            if let (V::Obj(ro), Some(p)) = (&r, self.function_prototype(this)) {
                                *ro.proto.borrow_mut() = Some(p);
                            }
                            return Ok(r);
                        }
                    }
                }
                self.type_error(&format!("{name} is not a function"))
            }
        }
    }

    /// The typed-array constructor a class extends, if any.
    fn typed_ancestor(cls: &V) -> Option<&'static str> {
        let mut cur = cls.clone();
        for _ in 0..16 {
            let next = match &cur {
                V::Obj(o) => o.proto.borrow().clone()?,
                _ => return None,
            };
            if let Some(Host::Global(g)) = next.host_kind() {
                return super::webobjs::TYPED.iter().copied().find(|t| *t == g);
            }
            cur = next;
        }
        None
    }
}
