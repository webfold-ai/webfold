//! The bindings of one scope: a map from a name to its value.
//!
//! Four designs were measured for this (see `docs/interpreter-limits.md`); the one that stays is selected below.

use super::value::V;
use std::rc::Rc;

mod imp {
    use super::*;
    use std::collections::HashMap;

    /// Design 1: the standard `HashMap` (SipHash).
    #[derive(Default)]
    pub(in super::super) struct Vars(HashMap<Rc<str>, V>);

    impl Vars {
        pub(in super::super) fn get(&self, name: &str) -> Option<&V> {
            self.0.get(name)
        }
        pub(in super::super) fn get_mut(&mut self, name: &str) -> Option<&mut V> {
            self.0.get_mut(name)
        }
        pub(in super::super) fn set(&mut self, name: &str, v: V) {
            self.0.insert(Rc::from(name), v);
        }
        pub(in super::super) fn has(&self, name: &str) -> bool {
            self.0.contains_key(name)
        }
        pub(in super::super) fn entries(&self) -> Vec<(Rc<str>, V)> {
            self.0.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
        }
        pub(in super::super) fn into_values(self) -> Vec<V> {
            self.0.into_values().collect()
        }
    }
}

pub(super) use imp::Vars;
