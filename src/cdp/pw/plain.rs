//! A by-value rendering of a detached result (`Js`) as plain JSON, for `returnByValue`.

use super::Js;
use serde_json::{json, Value};

/// Most nodes a by-value rendering may expand (shared structure is expanded per use, as V8
/// does, so a chain of diamonds could otherwise be exponential).
const MAX_PLAIN_NODES: usize = 1_000_000;
/// Deepest nesting a by-value rendering follows.
const MAX_PLAIN_DEPTH: usize = 1000;

struct Plain<'a> {
    table: Vec<&'a Js>,
    ids: std::collections::HashMap<*const Js, usize>,
    path: Vec<usize>,
    budget: usize,
}

/// A by-value JSON rendering (Puppeteer's `returnByValue`). A cycle is an error, as in V8
/// ("Object reference chain is too long"); shared structure is rendered once per use, within a
/// node budget.
pub(in crate::cdp) fn to_plain(j: &Js) -> Result<Value, String> {
    let mut st = Plain {
        table: Vec::new(),
        ids: std::collections::HashMap::new(),
        path: Vec::new(),
        budget: MAX_PLAIN_NODES,
    };
    index_containers(j, &mut st);
    plain(j, &mut st)
}

/// Number the containers in the detacher's pre-order (arrays, sets, maps and objects, every
/// value visited) so that `Js::Ref(id)` resolves to the right one.
fn index_containers<'a>(j: &'a Js, st: &mut Plain<'a>) {
    let key: *const Js = j;
    match j {
        Js::Array(a) | Js::Set(a) | Js::Typed(_, a) => {
            st.table.push(j);
            st.ids.insert(key, st.table.len());
            a.iter().for_each(|x| index_containers(x, st));
        }
        Js::Map(a) => {
            st.table.push(j);
            st.ids.insert(key, st.table.len());
            for (k, x) in a {
                index_containers(k, st);
                index_containers(x, st);
            }
        }
        Js::Object(o) => {
            st.table.push(j);
            st.ids.insert(key, st.table.len());
            o.iter().for_each(|(_, x)| index_containers(x, st));
        }
        _ => {}
    }
}

fn plain<'a>(j: &'a Js, st: &mut Plain<'a>) -> Result<Value, String> {
    if st.budget == 0 {
        return Err("Object is too large to return by value".to_string());
    }
    st.budget -= 1;
    if st.path.len() > MAX_PLAIN_DEPTH || super::stack::low() {
        return Err("Object reference chain is too long".to_string());
    }
    let container = matches!(j, Js::Array(_) | Js::Set(_) | Js::Map(_) | Js::Object(_));
    let id = if container {
        let key: *const Js = j;
        let id = st.ids.get(&key).copied().unwrap_or(0);
        st.path.push(id);
        Some(id)
    } else {
        None
    };
    let out = match j {
        Js::Undef
        | Js::Func
        | Js::Promise
        | Js::Opaque
        | Js::HandleRef(_)
        | Js::Utility
        | Js::Injected
        | Js::PuppeteerUtil
        | Js::Element(_)
        | Js::Text(_)
        | Js::Document
        | Js::Window
        | Js::Null => Ok(Value::Null),
        Js::Ref(r) => {
            if st.path.contains(r) {
                Err("Object reference chain is too long".to_string())
            } else {
                match st.table.get(r.wrapping_sub(1)).copied() {
                    Some(target) => plain(target, st),
                    None => Ok(Value::Null),
                }
            }
        }
        Js::Bool(b) => Ok(json!(b)),
        // a BigInt nested in a returned object has no by-value form (V8: "Object couldn't be returned by value")
        Js::BigInt(_) => Err("Object couldn't be returned by value".to_string()),
        Js::Num(n) => Ok(if n.is_finite() && n.fract() == 0.0 && n.abs() < 9e15 {
            json!(*n as i64)
        } else if n.is_finite() {
            json!(n)
        } else {
            Value::Null
        }),
        Js::Str(s) => Ok(json!(s)),
        Js::Array(a) | Js::Set(a) | Js::Typed(_, a) => a
            .iter()
            .map(|x| plain(x, st))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        Js::Map(_) => Ok(json!({})),
        Js::Object(o) => {
            let mut m = serde_json::Map::new();
            for (k, x) in o.iter().filter(|(_, x)| !matches!(x, Js::Func | Js::Undef)) {
                m.insert(k.clone(), plain(x, st)?);
            }
            Ok(Value::Object(m))
        }
        Js::Error { .. } => Ok(json!({})),
    };
    if id.is_some() {
        st.path.pop();
    }
    out
}

/// CDP `unserializableValue` of a number JSON cannot carry.
pub(super) fn unserializable_number(n: f64) -> Option<&'static str> {
    if n.is_nan() {
        Some("NaN")
    } else if n == f64::INFINITY {
        Some("Infinity")
    } else if n == f64::NEG_INFINITY {
        Some("-Infinity")
    } else if n == 0.0 && n.is_sign_negative() {
        Some("-0")
    } else {
        None
    }
}
