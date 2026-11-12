//! Constant-time character access on strings that are all ASCII.
//!
//! A script string is a `Rc<str>` (UTF-8), so the length in UTF-16 units and the character at an index would cost the
//! length of the string on every call: `for (i = 0; i < s.length; i++) s.charCodeAt(i)` is quadratic. For an ASCII
//! string the byte index is the character index, and whether a string is ASCII is a fact about its allocation that is
//! found once: the last string checked is remembered (the `Rc` itself, so its address cannot be reused while it is
//! remembered) and a loop over one string hits the memo on every iteration.

use super::eval::Interp;
use super::value::*;
use std::cell::RefCell;
use std::rc::Rc;

/// Shorter strings are scanned each time (the scan is cheaper than the memo).
const MEMO_FROM: usize = 64;

thread_local! {
    static LAST: RefCell<Option<(Rc<str>, bool)>> = const { RefCell::new(None) };
}

/// Is every character of `s` ASCII? Constant time for a string checked a moment ago.
pub(super) fn is_ascii(s: &Rc<str>) -> bool {
    if s.len() < MEMO_FROM {
        return s.is_ascii();
    }
    LAST.with(|l| {
        let mut l = l.borrow_mut();
        if let Some((p, a)) = &*l {
            if Rc::ptr_eq(p, s) {
                return *a;
            }
        }
        let a = s.is_ascii();
        *l = Some((s.clone(), a));
        a
    })
}

/// The length of `s` in UTF-16 code units.
pub(super) fn utf16_len(s: &Rc<str>) -> usize {
    if is_ascii(s) {
        s.len()
    } else {
        s.encode_utf16().count()
    }
}

/// The `i`th character of `s` (as a code point, which is how the interpreter indexes strings).
pub(super) fn char_at(s: &Rc<str>, i: usize) -> Option<char> {
    if is_ascii(s) {
        s.as_bytes().get(i).map(|b| char::from(*b))
    } else {
        s.chars().nth(i)
    }
}

impl Interp<'_> {
    /// `s[key]` for a string primitive: its length, an indexed character, the iterator, or a bound method.
    pub(super) fn string_member(obj: &V, s: &Rc<str>, key: &str) -> V {
        if key == "length" {
            return V::Num(utf16_len(s) as f64);
        }
        if key == super::objects::SYM_ITERATOR {
            return V::Obj(Obj::new(Kind::Bound(obj.clone(), Rc::from("%iter"))));
        }
        if let Ok(i) = key.parse::<usize>() {
            return char_at(s, i).map_or(V::Undef, |c| V::str(&c.to_string()));
        }
        Self::bound_if_method(obj, key)
    }
}
