//! The bindings of one scope: a frame of slots, and the interning of the names that fill them.
//!
//! A scope keeps its bindings in a `Vec` in declaration order, so a binding has a stable index in its frame. An
//! identifier in the source remembers `(scopes up, index)` of the binding its last lookup found (`Scope::lookup_id`)
//! and the next lookup goes straight there; the name stored beside the slot is compared first, so a stale hint is
//! never believed. By-name access (`get`, `set`, `find`) stays for everything that has only a string: the global
//! scope's host lookups, the debugger, class machinery. A frame with many bindings (the global scope) also keeps a hash
//! index so that by-name access is not a scan.
//!
//! Four designs were measured for this (see `docs/interpreter-limits.md`).

use super::value::V;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

/// An FxHash-style hasher (multiply-rotate over 8-byte words), for the index of a big frame.
#[derive(Default)]
pub(in super::super) struct Fx(u64);

impl Fx {
    #[inline]
    fn add(&mut self, w: u64) {
        self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for Fx {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(8) {
            let mut w = [0u8; 8];
            w[..c.len()].copy_from_slice(c);
            self.add(u64::from_le_bytes(w));
        }
    }
    #[inline]
    fn write_u8(&mut self, b: u8) {
        self.add(u64::from(b));
    }
    /// The multiply-rotate accumulator keeps its information in the high bits when the input has zeros in the low bits
    /// (the bit pattern of a whole number as an `f64` has 36 or more), and a hash table picks its bucket from the low
    /// bits: 200,000 integer keys of a Map all landed in a few buckets and a `set` cost the size of the Map. A
    /// bijective finaliser (the one of splitmix64) spreads every bit over all the others.
    #[inline]
    fn finish(&self) -> u64 {
        let mut h = self.0;
        h ^= h >> 30;
        h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h ^= h >> 27;
        h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
        h ^ (h >> 31)
    }
}

/// More bindings than this and a frame keeps a hash index next to the slots.
const INDEX_AT: usize = 24;

/// The same name? A pointer comparison first: names are interned when parsed, so most are the same allocation.
#[inline]
pub(super) fn same_name(a: &str, b: &str) -> bool {
    (std::ptr::eq(a.as_ptr(), b.as_ptr()) && a.len() == b.len()) || a == b
}

#[derive(Default)]
pub(in super::super) struct Vars {
    slots: Vec<(Rc<str>, V)>,
    index: Option<Box<HashMap<Rc<str>, u32, BuildHasherDefault<Fx>>>>,
}

impl Vars {
    /// The slot of `name`.
    #[inline]
    pub(in super::super) fn find(&self, name: &str) -> Option<usize> {
        if let Some(ix) = &self.index {
            return ix.get(name).map(|i| *i as usize);
        }
        self.slots.iter().position(|(k, _)| same_name(k, name))
    }

    /// The binding in slot `i`.
    #[inline]
    pub(in super::super) fn at(&self, i: usize) -> Option<&(Rc<str>, V)> {
        self.slots.get(i)
    }

    #[inline]
    pub(in super::super) fn at_mut(&mut self, i: usize) -> Option<&mut (Rc<str>, V)> {
        self.slots.get_mut(i)
    }

    pub(in super::super) fn get(&self, name: &str) -> Option<&V> {
        self.find(name).map(|i| &self.slots[i].1)
    }

    pub(in super::super) fn get_mut(&mut self, name: &str) -> Option<&mut V> {
        match self.find(name) {
            Some(i) => Some(&mut self.slots[i].1),
            None => None,
        }
    }

    /// Declare `name` (or give the existing binding a new value), with a name that is already an `Rc`.
    pub(in super::super) fn set_rc(&mut self, name: &Rc<str>, v: V) {
        match self.find(name) {
            Some(i) => self.slots[i].1 = v,
            None => self.push(name.clone(), v),
        }
    }

    pub(in super::super) fn set(&mut self, name: &str, v: V) {
        match self.find(name) {
            Some(i) => self.slots[i].1 = v,
            None => self.push(Rc::from(name), v),
        }
    }

    fn push(&mut self, name: Rc<str>, v: V) {
        let i = self.slots.len();
        if let Some(ix) = &mut self.index {
            ix.insert(name.clone(), i as u32);
        }
        self.slots.push((name, v));
        if self.index.is_none() && self.slots.len() > INDEX_AT {
            let mut ix: HashMap<Rc<str>, u32, BuildHasherDefault<Fx>> = HashMap::default();
            for (j, (k, _)) in self.slots.iter().enumerate() {
                ix.insert(k.clone(), j as u32);
            }
            self.index = Some(Box::new(ix));
        }
    }

    pub(in super::super) fn has(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    pub(in super::super) fn entries(&self) -> Vec<(Rc<str>, V)> {
        self.slots
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// The values bound here, by reference (cloning one would change its reference count).
    pub(in super::super) fn values(&self) -> impl Iterator<Item = &V> {
        self.slots.iter().map(|(_, v)| v)
    }

    pub(in super::super) fn into_values(self) -> Vec<V> {
        self.slots.into_iter().map(|(_, v)| v).collect()
    }
}

thread_local! {
    /// Names that identifiers in parsed source are made from, so that equal names are the same allocation.
    static NAMES: RefCell<HashMap<Box<str>, Rc<str>, BuildHasherDefault<Fx>>> = RefCell::new(HashMap::default());
    pub(super) static THIS: Rc<str> = Rc::from("this");
    pub(super) static ARGUMENTS: Rc<str> = Rc::from("arguments");
}

/// The shared allocation of `name` (made on first use).
pub(super) fn intern(name: &str) -> Rc<str> {
    NAMES.with(|n| {
        let mut n = n.borrow_mut();
        if let Some(r) = n.get(name) {
            return r.clone();
        }
        let r: Rc<str> = Rc::from(name);
        n.insert(name.into(), r.clone());
        r
    })
}
