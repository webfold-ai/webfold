//! Scopes: the bindings of one block or function, and how identifiers find them.

use super::value::*;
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

    /// Visit the values bound directly in this scope, by reference. `false` (nothing visited) if the bindings are in use.
    pub(super) fn visit_values(&self, f: &mut dyn FnMut(&V)) -> bool {
        match self.vars.try_borrow() {
            Ok(vars) => {
                vars.values().for_each(f);
                true
            }
            Err(_) => false,
        }
    }

    /// The scope this one is nested in, as a reference (cloning it would change its reference count).
    pub(super) fn parent_ref(&self) -> Option<&ScopeRef> {
        self.parent.as_ref()
    }

    /// Drop every binding of this scope (see `cycles.rs`). The bindings are released after the borrow ends: dropping a
    /// closure may drop scopes, which may drop more.
    pub(super) fn clear(&self) {
        let old = match self.vars.try_borrow_mut() {
            Ok(mut vars) => std::mem::take(&mut *vars),
            Err(_) => return,
        };
        drop(old);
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
