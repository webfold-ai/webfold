//! Reclaiming the reference cycle a scope makes with its own closures.
//!
//! Scopes, objects and closures are reference counted, and a closure holds the scope it was made in. A scope that
//! holds a closure of its own (`const f = () => x;` in a block, a local function that is never returned) is therefore a
//! cycle, and without more the memory of every such scope stays for good: a loop that makes one closure per iteration
//! leaked about 850 bytes per iteration, so the time budget did not bound the memory a runaway loop could take.
//!
//! When the interpreter leaves a scope it made (a block, a function call, a loop) and something else still holds a
//! reference to it, [`release`] looks at the part of the object graph that hangs off the scope's bindings (at most
//! [`MAX_NODES`] objects and scopes) and asks whether anything outside that part keeps the scope alive. Every node
//! whose strong count is larger than the number of references from inside the part is held from outside, so it is
//! alive and so is everything it reaches; if the scope is not among those, nothing can ever reach it again and its
//! bindings are dropped, which breaks the cycle. It is trial deletion over a bounded neighbourhood: a structure it
//! cannot decide on (too big, a binding in use, a class) is left alone, so it only ever frees what is provably
//! unreachable.

use super::scope::ScopeRef;
use super::value::*;
use std::rc::Rc;

/// The most nodes (objects and scopes) one release looks at; a bigger neighbourhood is left alone.
const MAX_NODES: usize = 48;

struct Node {
    ptr: usize,
    strong: usize,
    /// References to this node from nodes of the neighbourhood.
    internal: usize,
    edges: Vec<usize>,
}

struct Graph {
    nodes: Vec<Node>,
    /// The neighbourhood was too big, or something in it could not be read.
    gave_up: bool,
}

impl Graph {
    /// The index of the node at `ptr`, and whether it is new.
    fn intern(&mut self, ptr: usize, strong: usize) -> (usize, bool) {
        if let Some(i) = self.nodes.iter().position(|n| n.ptr == ptr) {
            return (i, false);
        }
        if self.nodes.len() >= MAX_NODES {
            self.gave_up = true;
            return (0, false);
        }
        self.nodes.push(Node {
            ptr,
            strong,
            internal: 0,
            edges: Vec::new(),
        });
        (self.nodes.len() - 1, true)
    }

    fn edge(&mut self, from: usize, to: usize) {
        self.nodes[from].edges.push(to);
        self.nodes[to].internal += 1;
    }

    fn value(&mut self, from: usize, v: &V) {
        if self.gave_up {
            return;
        }
        if let V::Obj(o) = v {
            let (i, new) = self.intern(Rc::as_ptr(o) as usize, Rc::strong_count(o));
            if self.gave_up {
                return;
            }
            self.edge(from, i);
            if new {
                self.object(i, o);
            }
        }
    }

    fn optional(&mut self, from: usize, v: &Option<V>) {
        if let Some(v) = v {
            self.value(from, v);
        }
    }

    fn scope(&mut self, from: usize, sc: &ScopeRef) {
        if self.gave_up {
            return;
        }
        let (i, new) = self.intern(Rc::as_ptr(sc) as usize, Rc::strong_count(sc));
        if self.gave_up {
            return;
        }
        self.edge(from, i);
        if new {
            self.expand_scope(i, sc);
        }
    }

    fn expand_scope(&mut self, i: usize, sc: &ScopeRef) {
        if !sc.visit_values(&mut |v| self.value(i, v)) {
            self.gave_up = true;
            return;
        }
        // a scope nested in the root counts as a reference to it; the scopes further out are alive anyway
        if let Some(p) = sc.parent_ref() {
            let pptr = Rc::as_ptr(p) as usize;
            if let Some(j) = self.nodes.iter().position(|n| n.ptr == pptr) {
                self.edge(i, j);
            }
        }
    }

    fn object(&mut self, i: usize, o: &Rc<Obj>) {
        let (Ok(props), Ok(kind), Ok(acc), Ok(proto)) = (
            o.props.try_borrow(),
            o.kind.try_borrow(),
            o.accessors.try_borrow(),
            o.proto.try_borrow(),
        ) else {
            self.gave_up = true;
            return;
        };
        for (_, v) in props.iter() {
            self.value(i, v);
        }
        for a in acc.iter() {
            self.optional(i, &a.get);
            self.optional(i, &a.set);
        }
        self.optional(i, &proto);
        match &*kind {
            Kind::Array(items) | Kind::Set(items) => items.iter().for_each(|v| self.value(i, v)),
            Kind::Map(pairs) => pairs.iter().for_each(|(k, v)| {
                self.value(i, k);
                self.value(i, v);
            }),
            Kind::Func(c) => {
                if c.class.is_some() {
                    self.gave_up = true;
                    return;
                }
                self.scope(i, &c.scope);
                self.value(i, &c.this);
                self.optional(i, &c.home);
            }
            Kind::Bound(v, _) | Kind::Promise(v) => self.value(i, v),
            Kind::BoundFn(a, b, args) => {
                self.value(i, a);
                self.value(i, b);
                args.iter().for_each(|v| self.value(i, v));
            }
            Kind::Proxy(a, b) => {
                self.value(i, a);
                self.value(i, b);
            }
            _ => {}
        }
    }
}

/// The interpreter is done with `scope` (it holds exactly one reference, the one `scope` is): if the scope can only be
/// reached from its own bindings, drop the bindings.
pub(super) fn release(scope: &ScopeRef) {
    if Rc::strong_count(scope) <= 1 {
        return;
    }
    let mut g = Graph {
        nodes: Vec::new(),
        gave_up: false,
    };
    let (root, _) = g.intern(Rc::as_ptr(scope) as usize, Rc::strong_count(scope) - 1);
    g.expand_scope(root, scope);
    if g.gave_up {
        return;
    }
    // alive: held from outside the neighbourhood, or reachable from something that is
    let mut live = vec![false; g.nodes.len()];
    let mut work: Vec<usize> = Vec::new();
    for (i, n) in g.nodes.iter().enumerate() {
        if n.strong > n.internal {
            live[i] = true;
            work.push(i);
        }
    }
    while let Some(i) = work.pop() {
        for &j in &g.nodes[i].edges {
            if !live[j] {
                live[j] = true;
                work.push(j);
            }
        }
    }
    if !live[root] {
        scope.clear();
    }
}
