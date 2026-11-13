//! Hash indexes beside the vectors that hold the entries of Maps, Sets and plain objects.
//!
//! Those entries live in insertion order in a `Vec` (that order is observable: iteration, `Object.keys`). Finding one by
//! key in the `Vec` costs its length, so a loop over a dictionary of 100,000 keys would be quadratic. Each object that
//! gets past [`INDEX_FROM`] entries keeps an index from key to position, built the first time it is wanted and kept up to
//! date by the operations that add an entry:
//!
//! - an index is only believed while it covers exactly as many entries as the vector has (`covered == len`), so an
//!   addition made without telling the index makes it stale and the next lookup builds it again;
//! - a removal updates the index (the key goes, the positions after it move down by one): the cost of a delete is the
//!   shift of the vector and one pass over the table, and it is constant for the last entry added;
//! - a hit is checked against the entry it points at before it is returned.

use super::value::*;
use super::vars::Fx;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::rc::Rc;

/// An object with this many entries or fewer is searched directly (a scan of a handful is cheaper than a hash).
pub(super) const INDEX_FROM: usize = 16;

type Table<K> = HashMap<K, u32, BuildHasherDefault<Fx>>;

/// `SameValueZero` as a hash key: equal values give equal keys.
#[derive(PartialEq, Eq, Hash)]
pub(super) enum HKey {
    Undef,
    Null,
    Bool(bool),
    Num(u64),
    Str(Rc<str>),
    Big(String),
    Obj(usize),
    /// Two wrappers of the same DOM node are the same value.
    Host(String),
}

impl HKey {
    pub(super) fn of(v: &V) -> HKey {
        match v {
            V::Undef => HKey::Undef,
            V::Null => HKey::Null,
            V::Bool(b) => HKey::Bool(*b),
            V::Num(n) if n.is_nan() => HKey::Num(f64::NAN.to_bits()),
            V::Num(n) if *n == 0.0 => HKey::Num(0),
            V::Num(n) => HKey::Num(n.to_bits()),
            V::Str(s) => HKey::Str(s.clone()),
            V::BigInt(b) => HKey::Big(b.to_string()),
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Host(h) => HKey::Host(format!("{h:?}")),
                _ => HKey::Obj(Rc::as_ptr(o) as usize),
            },
        }
    }
}

/// The index of a Map's or Set's entries.
pub(super) struct KeyIndex {
    map: Table<HKey>,
    covered: usize,
}

/// An entry of a Map (`(key, value)`) or a Set (the value) as far as the index is concerned.
pub(super) trait Keyed {
    fn key(&self) -> &V;
}

impl Keyed for V {
    fn key(&self) -> &V {
        self
    }
}

impl Keyed for (V, V) {
    fn key(&self) -> &V {
        &self.0
    }
}

pub(super) type KeySlot = RefCell<Option<Box<KeyIndex>>>;

/// The position of `key` among `items`.
pub(super) fn find_key<T: Keyed>(slot: &KeySlot, items: &[T], key: &V, hk: &HKey) -> Option<usize> {
    let scan = || items.iter().position(|e| same_value_zero(e.key(), key));
    if items.len() <= INDEX_FROM {
        return scan();
    }
    let mut s = slot.borrow_mut();
    if !s.as_ref().is_some_and(|ix| ix.covered == items.len()) {
        let mut map: Table<HKey> = HashMap::default();
        for (i, e) in items.iter().enumerate() {
            map.entry(HKey::of(e.key())).or_insert(i as u32);
        }
        *s = Some(Box::new(KeyIndex {
            map,
            covered: items.len(),
        }));
    }
    let pos = s.as_ref().and_then(|ix| ix.map.get(hk).copied())? as usize;
    if items
        .get(pos)
        .is_some_and(|e| same_value_zero(e.key(), key))
    {
        Some(pos)
    } else {
        *s = None;
        scan()
    }
}

/// `key` was just pushed as the last of `len` entries.
pub(super) fn key_pushed(slot: &KeySlot, len: usize, hk: HKey) {
    if let Some(ix) = slot.borrow_mut().as_mut() {
        if ix.covered + 1 == len {
            ix.map.insert(hk, (len - 1) as u32);
            ix.covered = len;
        }
    }
}

/// The entry at `pos` was just removed from `len` entries (now `len - 1`). The index follows: the key goes, and the
/// positions after `pos` move down by one (a pass over the table, with no hashing: much cheaper than building it again).
pub(super) fn key_removed(slot: &KeySlot, len: usize, pos: usize, hk: &HKey) {
    let mut s = slot.borrow_mut();
    match s.as_mut() {
        Some(ix) if ix.covered == len => {
            ix.map.remove(hk);
            if pos + 1 != len {
                shift_down(&mut ix.map, pos);
            }
            ix.covered = len - 1;
        }
        _ => *s = None,
    }
}

/// The entries at positions after `pos` moved down by one.
fn shift_down<K>(map: &mut Table<K>, pos: usize) {
    for p in map.values_mut() {
        if *p as usize > pos {
            *p -= 1;
        }
    }
}

/// The index of an object's own properties by name.
pub(super) struct PropIndex {
    map: Table<Rc<str>>,
    covered: usize,
}

pub(super) type PropSlot = RefCell<Option<Box<PropIndex>>>;

/// The position of the property `name` among `props`.
pub(super) fn find_prop_pos(slot: &PropSlot, props: &[(Rc<str>, V)], name: &str) -> Option<usize> {
    if props.len() <= INDEX_FROM {
        return props.iter().position(|(k, _)| &**k == name);
    }
    let mut s = slot.borrow_mut();
    if !s.as_ref().is_some_and(|ix| ix.covered == props.len()) {
        let mut map: Table<Rc<str>> = HashMap::default();
        for (i, (k, _)) in props.iter().enumerate() {
            map.entry(k.clone()).or_insert(i as u32);
        }
        *s = Some(Box::new(PropIndex {
            map,
            covered: props.len(),
        }));
    }
    let pos = s.as_ref().and_then(|ix| ix.map.get(name).copied())? as usize;
    if props.get(pos).is_some_and(|(k, _)| &**k == name) {
        Some(pos)
    } else {
        *s = None;
        props.iter().position(|(k, _)| &**k == name)
    }
}

impl Obj {
    /// The value of the own data property `name`.
    pub(super) fn get_own(&self, name: &str) -> Option<V> {
        let props = self.props.borrow();
        find_prop_pos(&self.pidx, &props, name).map(|i| props[i].1.clone())
    }

    /// Does the object have an own data property `name`?
    pub(super) fn has_own_data(&self, name: &str) -> bool {
        find_prop_pos(&self.pidx, &self.props.borrow(), name).is_some()
    }

    /// Set the own data property `name`, adding it when it is not there.
    pub(super) fn put_own(&self, name: &str, v: V) {
        let mut props = self.props.borrow_mut();
        match find_prop_pos(&self.pidx, &props, name) {
            Some(i) => props[i].1 = v,
            None => {
                let k: Rc<str> = Rc::from(name);
                props.push((k.clone(), v));
                if let Some(ix) = self.pidx.borrow_mut().as_mut() {
                    if ix.covered + 1 == props.len() {
                        ix.map.insert(k, (props.len() - 1) as u32);
                        ix.covered = props.len();
                    }
                }
            }
        }
    }

    /// Remove the own data property `name`; the index follows (see `key_removed`).
    pub(super) fn remove_prop(&self, name: &str) {
        let mut props = self.props.borrow_mut();
        let Some(pos) = find_prop_pos(&self.pidx, &props, name) else {
            return;
        };
        props.remove(pos);
        let mut s = self.pidx.borrow_mut();
        match s.as_mut() {
            Some(ix) if ix.covered == props.len() + 1 => {
                ix.map.remove(name);
                if pos != props.len() {
                    shift_down(&mut ix.map, pos);
                }
                ix.covered = props.len();
            }
            _ => *s = None,
        }
    }
}

/// `has`, `add`, `delete` and `clear` of a Set. `None` for any other method, or an object that is not a Set.
///
/// The lookup holds a shared borrow of the object only (comparing entries may read the kind of an entry that is the
/// set itself); the borrow for the change is taken after it, and the hash of the key is made before either.
pub(super) fn set_point(o: &Obj, this: &V, name: &str, a0: &V) -> Option<V> {
    if !matches!(name, "has" | "add" | "delete" | "clear") {
        return None;
    }
    if name == "clear" {
        let Kind::Set(items) = &mut *o.kind.borrow_mut() else {
            return None;
        };
        items.clear();
        *o.kidx.borrow_mut() = None;
        return Some(V::Undef);
    }
    let hk = HKey::of(a0);
    let pos = match &*o.kind.borrow() {
        Kind::Set(items) => find_key(&o.kidx, items, a0, &hk),
        _ => return None,
    };
    let Kind::Set(items) = &mut *o.kind.borrow_mut() else {
        return None;
    };
    Some(match (name, pos) {
        ("has", p) => V::Bool(p.is_some()),
        ("add", None) => {
            items.push(a0.clone());
            key_pushed(&o.kidx, items.len(), hk);
            this.clone()
        }
        ("add", Some(_)) => this.clone(),
        (_, Some(p)) => {
            let len = items.len();
            items.remove(p);
            key_removed(&o.kidx, len, p, &hk);
            V::Bool(true)
        }
        (_, None) => V::Bool(false),
    })
}

/// `has`, `get`, `set`, `delete` and `clear` of a Map (`value` is the second argument of `set`).
pub(super) fn map_point(o: &Obj, this: &V, name: &str, a0: &V, value: Option<&V>) -> Option<V> {
    if !matches!(name, "has" | "get" | "set" | "delete" | "clear") {
        return None;
    }
    if name == "clear" {
        let Kind::Map(items) = &mut *o.kind.borrow_mut() else {
            return None;
        };
        items.clear();
        *o.kidx.borrow_mut() = None;
        return Some(V::Undef);
    }
    let hk = HKey::of(a0);
    let (pos, found) = match &*o.kind.borrow() {
        Kind::Map(items) => {
            let p = find_key(&o.kidx, items, a0, &hk);
            (p, p.map(|p| items[p].1.clone()))
        }
        _ => return None,
    };
    if name == "has" {
        return Some(V::Bool(pos.is_some()));
    }
    if name == "get" {
        return Some(found.unwrap_or(V::Undef));
    }
    let Kind::Map(items) = &mut *o.kind.borrow_mut() else {
        return None;
    };
    Some(match (name, pos) {
        ("set", Some(p)) => {
            items[p].1 = value.cloned().unwrap_or(V::Undef);
            this.clone()
        }
        ("set", None) => {
            items.push((a0.clone(), value.cloned().unwrap_or(V::Undef)));
            key_pushed(&o.kidx, items.len(), hk);
            this.clone()
        }
        (_, Some(p)) => {
            let len = items.len();
            items.remove(p);
            key_removed(&o.kidx, len, p, &hk);
            V::Bool(true)
        }
        (_, None) => V::Bool(false),
    })
}
