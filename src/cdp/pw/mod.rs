//! The page's script engine: an in-tree interpreter that runs a page's scripts in a persistent world per page (and per
//! service worker), and the native implementation of what those scripts and the clients' in-page helpers call.
//!
//! There is no V8 behind it. Page scripts (inline, external, added at run time), timers, microtasks, promises, events,
//! `fetch`/`XMLHttpRequest`, `WebSocket`/`EventSource`, storage, dialogs, `MutationObserver`, constructed stylesheets,
//! service workers and the rest of the DOM surface run here; so do the functions Playwright, Puppeteer, chromedp and the
//! like send through `Runtime.callFunctionOn`, against the engine's real document and the native implementations of the
//! objects they call (`injected.querySelectorAll`, `injected.elementState`, `injected.fill`, ...).
//!
//! The interpreter is synchronous. Work that has to wait — a connection's data, a request held for the client, a dialog,
//! a debugger pause — is either handed to a thread and polled between tasks, parked until the client answers, or (for the
//! debugger) waits on the connection's message hub from inside the interpreter. Anything outside the supported language
//! surface is an explicit error (`Ctl::Unsupported`), never a silent success.

pub(crate) use world::DomEv;
pub mod budget;
mod debug;
mod live;
mod modules;
mod stack;
pub(crate) use live::LiveNote;
mod sw;
pub(crate) use sw::{registration_id as sw_registration_id, SwReg};
mod array_buffer;
mod async_fn;
#[allow(dead_code)]
mod bigint;
mod bigint_builtins;
mod builtins;
mod bytes;
mod coro;
mod coverage;
mod dom_extra;
mod dom_ns;
mod dom_ops;
mod es_extra;
mod eval;
mod eval_bigint;
mod f16;
mod fetchapi;
mod forms_state;
mod generators;
mod globals;
pub(in crate::cdp) mod glue;
mod host;
mod host_methods;
mod host_window;
mod idb;
mod injected;
mod interp;
mod intrinsics;
mod json;
mod jsre;
mod lex;
mod objects;
mod observers;
mod parse;
mod perf_timeline;
pub(crate) use coverage::{
    eval_module_script, eval_script, parse_ms, script_coverage, set_coverage, unused_bytes,
};
pub(crate) use perf_timeline::{clock_reads, forced_layouts, user_timeline};
mod platform;
mod profile;
mod protos;
mod puppeteer;
mod regexp;
mod remote;
mod runtime;
mod stdlib;
mod subtle;
mod typed_array;
mod value;
mod webapi;
mod webobjs;
mod world;

pub(crate) use fetchapi::PausedDecision;
pub(crate) use idb::IdbData;
pub(crate) use world::{PauseInfo, PendingMessage, WorldBox};

/// Standard base64 of `bytes`.
pub(in crate::cdp) fn base64(bytes: &[u8]) -> String {
    globals::base64_encode(bytes)
}

use crate::engine::Engine;
use eval::{Ctl, Env, Interp, Scope};
use serde_json::{json, Value};
use std::rc::Rc;
use value::{Host, Kind, Obj, V};

/// A script value detached from the interpreter, so it can cross `await` points and live in
/// the session's handle registry.
#[derive(Clone, Debug)]
pub(crate) enum Js {
    Undef,
    Null,
    Bool(bool),
    Num(f64),
    /// A `bigint` primitive: its decimal text (`1n` is `"1"`).
    BigInt(String),
    Str(String),
    Array(Vec<Js>),
    /// A typed array: its constructor name and elements.
    Typed(String, Vec<Js>),
    Object(Vec<(String, Js)>),
    Element(usize),
    /// A text node, by index in the document's node arena.
    Text(usize),
    Document,
    /// A promise returned without `awaitPromise`.
    Promise,
    Window,
    Injected,
    Utility,
    PuppeteerUtil,
    Set(Vec<Js>),
    Map(Vec<(Js, Js)>),
    Error {
        name: String,
        message: String,
    },
    Func,
    Opaque,
    /// A `{h: i}` argument of `UtilityScript.evaluate`: the i-th handle, shared by identity so
    /// that mutations reach the registry.
    HandleRef(usize),
    /// A repeat visit of a container already detached (shared or cyclic): the 1-based id of
    /// that container in pre-order, the numbering Playwright's `{ref: id}` uses too.
    Ref(usize),
}

/// A value handed to a call: plain data, or an object the client holds by id.
pub(super) enum Arg {
    Js(Js),
    Handle(String),
}

pub(super) struct RunOpts<'a> {
    /// The result may be kept by id (`returnByValue` false).
    pub want_handle: bool,
    pub group: Option<&'a str>,
    /// A `confirm`/`prompt` nobody has answered stops the call (it runs again once the dialog is answered).
    pub suspend: bool,
    /// This run is the replay of a call that stopped at a dialog: the answers already given are kept.
    pub replay: bool,
    /// `awaitPromise`: a promise result is waited for; otherwise it is returned as a promise object.
    pub await_promise: bool,
}

impl RunOpts<'_> {
    pub(super) fn plain() -> RunOpts<'static> {
        RunOpts {
            want_handle: false,
            group: None,
            suspend: false,
            replay: false,
            await_promise: true,
        }
    }
}

pub(super) struct RunOut {
    pub result: Result<Js, Failure>,
    /// The id the result object is kept under, when it is one that needs an id.
    pub handle: Option<String>,
    pub effects: Effects,
    /// The call's result is a promise still waiting on the client (a request held at `Fetch.requestPaused`): its id.
    pub pending: Option<String>,
}

pub(super) enum Failure {
    /// An object id the call names is not (or no longer) held.
    Gone,
    /// The function threw: `(name, message)`.
    Thrown(String, String),
    /// Syntax or a host feature outside the supported surface.
    Unsupported(String),
}

#[derive(Default)]
pub(super) struct Effects {
    pub scroll: Option<(i64, i64)>,
    pub selected_all: Option<Option<usize>>,
}

/// Longest chain of nested objects the detacher follows (V8 gives up at about this depth).
const MAX_DETACH_DEPTH: usize = 500;

struct Detach {
    next: usize,
    seen: std::collections::HashMap<*const Obj, usize>,
    too_deep: bool,
}

/// Copy an interpreter value into a detached [`Js`]. Every container (array, object, `Set`,
/// `Map`) is expanded once; later visits, whether shared or cyclic, become `Js::Ref`, so the
/// copy is linear in the size of the graph. `Err` when nesting is too deep.
fn detach(v: &V) -> Result<Js, String> {
    let mut st = Detach {
        next: 0,
        seen: std::collections::HashMap::new(),
        too_deep: false,
    };
    let j = to_js(v, 0, &mut st);
    if st.too_deep {
        Err("Object reference chain is too long".to_string())
    } else {
        Ok(j)
    }
}

/// Like [`detach`] for state write-back, where a too-deep value is simply dropped.
pub(in crate::cdp::pw) fn detach_lossy(v: &V) -> Js {
    detach(v).unwrap_or(Js::Undef)
}

fn to_js(v: &V, depth: usize, st: &mut Detach) -> Js {
    if depth > MAX_DETACH_DEPTH || stack::low() {
        st.too_deep = true;
        return Js::Undef;
    }
    match v {
        V::Undef => Js::Undef,
        V::Null => Js::Null,
        V::Bool(b) => Js::Bool(*b),
        V::Num(n) => Js::Num(*n),
        V::BigInt(b) => Js::BigInt(b.to_string()),
        V::Str(s) => Js::Str(s.to_string()),
        V::Obj(o) => {
            enum K {
                Arr(Vec<V>),
                Typed(&'static str, Vec<V>),
                Set(Vec<V>),
                Map(Vec<(V, V)>),
                Host(Host),
                Promise(V),
                Func,
                Error,
                Plain,
                Other,
            }
            let k = match &*o.kind.borrow() {
                Kind::Array(a) => K::Arr(a.clone()),
                Kind::Typed(v) => K::Typed(v.elem.name(), v.items()),
                Kind::ArrayBuffer(_) | Kind::DataView(_) => K::Other,
                Kind::Set(a) => K::Set(a.clone()),
                Kind::Map(a) => K::Map(a.clone()),
                Kind::Host(h) => K::Host(h.clone()),
                Kind::Promise(p) => K::Promise(p.clone()),
                Kind::Func(_) | Kind::Bound(..) | Kind::BoundFn(..) => K::Func,
                Kind::Symbol(..) | Kind::Proxy(..) => K::Other,
                Kind::Error => K::Error,
                Kind::Plain => K::Plain,
                Kind::Regex(..) | Kind::Coro(_) => K::Other,
            };
            // containers are numbered on first visit and referenced afterwards
            if matches!(
                k,
                K::Arr(_) | K::Typed(..) | K::Set(_) | K::Map(_) | K::Plain
            ) {
                let key = Rc::as_ptr(o);
                if let Some(id) = st.seen.get(&key) {
                    return Js::Ref(*id);
                }
                st.next += 1;
                st.seen.insert(key, st.next);
            }
            match k {
                K::Arr(a) => Js::Array(a.iter().map(|x| to_js(x, depth + 1, st)).collect()),
                K::Typed(name, a) => Js::Typed(
                    name.into(),
                    a.iter().map(|x| to_js(x, depth + 1, st)).collect(),
                ),
                K::Set(a) => Js::Set(a.iter().map(|x| to_js(x, depth + 1, st)).collect()),
                K::Map(a) => Js::Map(
                    a.iter()
                        .map(|(k, x)| (to_js(k, depth + 1, st), to_js(x, depth + 1, st)))
                        .collect(),
                ),
                K::Promise(p) => to_js(&p, depth + 1, st),
                K::Func => Js::Func,
                K::Error => {
                    let get = |k: &str| match v.own(k) {
                        Some(V::Str(s)) => s.to_string(),
                        _ => String::new(),
                    };
                    Js::Error {
                        name: get("name"),
                        message: get("message"),
                    }
                }
                K::Plain => {
                    let props: Vec<(Rc<str>, V)> = o.props.borrow().clone();
                    let nonenum = o.nonenum.borrow().clone();
                    Js::Object(
                        props
                            .iter()
                            .filter(|(k, _)| {
                                !objects::is_internal_key(k) && !nonenum.iter().any(|n| n == k)
                            })
                            .map(|(k, x)| (k.to_string(), to_js(x, depth + 1, st)))
                            .collect(),
                    )
                }
                K::Host(h) => match h {
                    Host::Element(i) => Js::Element(i),
                    Host::TextNode(t) => Js::Text(t),
                    Host::Document => Js::Document,
                    Host::Window => Js::Window,
                    Host::Injected => Js::Injected,
                    Host::PuppeteerUtil => Js::PuppeteerUtil,
                    _ => Js::Opaque,
                },
                K::Other => Js::Opaque,
            }
        }
    }
}

/// Rebuild a value from its detached copy. `table` collects the containers in the same
/// pre-order the detacher numbered them, so `Js::Ref(id)` points back at the very same object
/// (shared and cyclic structure survive the round trip).
fn from_js(j: &Js, handles: &[V], table: &mut Vec<V>) -> V {
    match j {
        Js::Undef | Js::Opaque | Js::Func | Js::Utility | Js::Promise => V::Undef,
        Js::HandleRef(i) => handles.get(*i).cloned().unwrap_or(V::Undef),
        Js::Ref(i) => table.get(i.wrapping_sub(1)).cloned().unwrap_or(V::Undef),
        Js::Null => V::Null,
        Js::Bool(b) => V::Bool(*b),
        Js::Num(n) => V::Num(*n),
        Js::BigInt(s) => V::BigInt(Rc::new(bigint::BigInt::parse(s, 10).unwrap_or_default())),
        Js::Str(s) => V::str(s),
        Js::Array(a) | Js::Typed(_, a) => {
            let o = Obj::new(Kind::Array(Vec::new()));
            table.push(V::Obj(o.clone()));
            let items: Vec<V> = a.iter().map(|x| from_js(x, handles, table)).collect();
            *o.kind.borrow_mut() = Kind::Array(items);
            V::Obj(o)
        }
        Js::Object(p) => {
            let o = Obj::new(Kind::Plain);
            table.push(V::Obj(o.clone()));
            let props: Vec<(Rc<str>, V)> = p
                .iter()
                .map(|(k, x)| (Rc::from(k.as_str()), from_js(x, handles, table)))
                .collect();
            *o.props.borrow_mut() = props;
            V::Obj(o)
        }
        Js::Element(i) => V::host(Host::Element(*i)),
        Js::Text(t) => V::host(Host::TextNode(*t)),
        Js::Document => V::host(Host::Document),
        Js::Window => V::host(Host::Window),
        Js::Injected => V::host(Host::Injected),
        Js::PuppeteerUtil => V::host(Host::PuppeteerUtil),
        Js::Set(a) => {
            let o = Obj::new(Kind::Set(Vec::new()));
            table.push(V::Obj(o.clone()));
            let items: Vec<V> = a.iter().map(|x| from_js(x, handles, table)).collect();
            *o.kind.borrow_mut() = Kind::Set(items);
            V::Obj(o)
        }
        Js::Map(a) => {
            let o = Obj::new(Kind::Map(Vec::new()));
            table.push(V::Obj(o.clone()));
            let items: Vec<(V, V)> = a
                .iter()
                .map(|(k, x)| (from_js(k, handles, table), from_js(x, handles, table)))
                .collect();
            *o.kind.borrow_mut() = Kind::Map(items);
            V::Obj(o)
        }
        Js::Error { name, message } => {
            let e = V::Obj(Obj::new(Kind::Error));
            e.set_own("name", V::str(name));
            e.set_own("message", V::str(message));
            e
        }
    }
}

fn revive(j: &Js, handles: &[V]) -> V {
    from_js(j, handles, &mut Vec::new())
}

/// Does `v` need an object id to be referred to later? Primitives, DOM nodes and the fixed stand-ins do not.
fn wants_handle(v: &V) -> bool {
    match v {
        V::Obj(o) => !matches!(
            &*o.kind.borrow(),
            Kind::Host(
                Host::Element(_)
                    | Host::Document
                    | Host::Window
                    | Host::Injected
                    | Host::PuppeteerUtil
            )
        ),
        _ => false,
    }
}

impl Interp<'_> {
    /// Keep `v` under a new object id until the client releases it.
    pub(super) fn store_handle(&mut self, v: &V, group: Option<&str>) -> String {
        let page = self.env.page;
        let w = self.w();
        w.handle_seq += 1;
        let id = format!("wf-obj:{page}:{}", w.handle_seq);
        w.handles.insert(
            id.clone(),
            world::HandleSlot {
                value: v.clone(),
                group: group.map(ToString::to_string),
            },
        );
        id
    }

    pub(super) fn arg_value(&mut self, a: &Arg, handle_vs: &[V]) -> Result<V, Failure> {
        match a {
            Arg::Js(j) => Ok(revive(j, handle_vs)),
            Arg::Handle(id) => self
                .w()
                .handles
                .get(id)
                .map(|h| h.value.clone())
                .ok_or(Failure::Gone),
        }
    }
}

fn outcome_failure(it: &mut Interp<'_>, c: Ctl) -> Failure {
    match c {
        Ctl::Throw(e) => {
            let get = |k: &str| match e.own(k) {
                Some(V::Str(s)) => s.to_string(),
                _ => String::new(),
            };
            let (name, message) = if matches!(&e, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Error))
            {
                (get("name"), get("message"))
            } else {
                (
                    "Error".to_string(),
                    format!("uncaught {}", it_to_string(it, &e)),
                )
            };
            Failure::Thrown(name, message)
        }
        Ctl::Unsupported(m) => Failure::Unsupported(m),
        // what Chrome reports for a script it terminated: an uncaught error
        Ctl::Abort(m) => Failure::Thrown("Error".to_string(), m.to_string()),
        Ctl::Return(_) | Ctl::Break(_) | Ctl::Continue(_) => {
            Failure::Unsupported("stray control flow".into())
        }
    }
}

/// Finish a run: the value as plain data, and the object id it is kept under if the client will want one.
fn finish(
    it: &mut Interp<'_>,
    outcome: eval::R,
    opts: &RunOpts<'_>,
) -> (Result<Js, Failure>, Option<String>) {
    match outcome {
        Ok(v) => {
            let handle =
                (opts.want_handle && wants_handle(&v)).then(|| it.store_handle(&v, opts.group));
            if !opts.await_promise && Interp::promise_state(&v).is_some() {
                return (Ok(Js::Promise), handle);
            }
            (
                detach(&v).map_err(|m| Failure::Thrown("RangeError".to_string(), m)),
                handle,
            )
        }
        Err(c) => (Err(outcome_failure(it, c)), None),
    }
}

/// Run `source` (a function expression) with `this` and `args` against page `env.page`.
pub(super) fn run(
    engine: &mut Engine,
    env: Env,
    source: &str,
    this: &Arg,
    args: &[Arg],
    handles: &[Arg],
    opts: &RunOpts<'_>,
) -> RunOut {
    stack::on_big_stack(|| {
        let mut it = Interp::new(engine, env);
        it.begin_call(opts);
        let resolved: Result<(Vec<V>, V, Vec<V>), Failure> = (|| {
            let mut handle_vs = Vec::new();
            for h in handles {
                handle_vs.push(it.arg_value(h, &[])?);
            }
            let this_v = it.arg_value(this, &handle_vs)?;
            let mut argv = Vec::new();
            for a in args {
                argv.push(it.arg_value(a, &handle_vs)?);
            }
            Ok((handle_vs, this_v, argv))
        })();
        let (_handle_vs, this_v, argv) = match resolved {
            Ok(x) => x,
            Err(f) => {
                let effects = Effects {
                    scroll: it.scroll_request,
                    selected_all: it.selection_request,
                };
                return RunOut {
                    result: Err(f),
                    handle: None,
                    effects,
                    pending: None,
                };
            }
        };
        let outcome = (|| -> eval::R {
            let expr = parse::parse_expression(source)
                .map_err(|e| Ctl::Unsupported(format!("cannot parse function: {e}")))?;
            let scope = Scope::new(Some(it.global.clone()));
            let f = it.eval(&expr, &scope)?;
            if !f.is_function() {
                return Err(Ctl::Unsupported("the expression is not a function".into()));
            }
            let r = it.call(&f, this_v.clone(), argv.clone())?;
            let r = if opts.await_promise {
                it.settle_r(r)?
            } else {
                r
            };
            it.drain_jobs()?;
            Ok(r)
        })();
        let pending = match &outcome {
            Ok(v) if Interp::promise_state(v) == Some("pending") => {
                Some(it.store_handle(v, opts.group))
            }
            _ => None,
        };
        let (result, handle) = finish(&mut it, outcome, opts);
        let effects = Effects {
            scroll: it.scroll_request,
            selected_all: it.selection_request,
        };
        RunOut {
            result,
            handle,
            effects,
            pending,
        }
    })
}

/// Evaluate `source` as a page script, as `Runtime.evaluate` does: one expression, or a statement list whose last expression
/// statement is the result. Globals the script declares live on in the page's world.
pub(super) fn evaluate(engine: &mut Engine, env: Env, source: &str, opts: &RunOpts<'_>) -> RunOut {
    stack::on_big_stack(|| {
        let mut it = Interp::new(engine, env);
        it.begin_call(opts);
        let scope = it.global.clone();
        // a debugger client asked for positions: this script's statements carry its tag and their lines
        let tag = std::mem::take(&mut it.w().dbg.script_tag);
        let outcome = (|| -> eval::R {
            let v = match parse::with_tag(tag, || parse::parse_expression(source)) {
                Ok(expr) => it.eval(&expr, &scope)?,
                Err(_) => {
                    let program = match parse::with_tag(tag, || parse::parse_program(source)) {
                        Ok(p) => p,
                        Err(e) => match e.strip_prefix(lex::SYNTAX_ERROR) {
                            Some(msg) => return eval::throw(&it, "SyntaxError", msg),
                            None => {
                                return Err(Ctl::Unsupported(format!("cannot parse script: {e}")))
                            }
                        },
                    };
                    let t = source.trim_start();
                    it.strict = t.starts_with("'use strict'") || t.starts_with("\"use strict\"");
                    it.run_script(&program, &scope)?
                }
            };
            let v = if opts.await_promise {
                it.settle_r(v)?
            } else {
                v
            };
            it.drain_jobs()?;
            Ok(v)
        })();
        let pending = match &outcome {
            Ok(v) if opts.await_promise && Interp::promise_state(v) == Some("pending") => {
                Some(it.store_handle(v, opts.group))
            }
            _ => None,
        };
        let (result, handle) = finish(&mut it, outcome, opts);
        let effects = Effects {
            scroll: it.scroll_request,
            selected_all: it.selection_request,
        };
        RunOut {
            result,
            handle,
            effects,
            pending,
        }
    })
}

/// `Runtime.awaitPromise`: the held value, settled (a promise runs the loop until it settles).
pub(super) fn await_held(engine: &mut Engine, env: Env, id: &str, opts: &RunOpts<'_>) -> RunOut {
    stack::on_big_stack(|| {
        let mut it = Interp::new(engine, env);
        let outcome = (|| -> eval::R {
            let v = it
                .w()
                .handles
                .get(id)
                .map(|h| h.value.clone())
                .ok_or(Ctl::Unsupported("\u{2}gone".into()))?;
            let v = it.await_value(v)?;
            it.drain_jobs()?;
            Ok(v)
        })();
        if let Err(Ctl::Unsupported(m)) = &outcome {
            if m == "\u{2}gone" {
                let effects = Effects {
                    scroll: it.scroll_request,
                    selected_all: it.selection_request,
                };
                return RunOut {
                    result: Err(Failure::Gone),
                    handle: None,
                    effects,
                    pending: None,
                };
            }
        }
        let pending = match &outcome {
            Ok(v) if Interp::promise_state(v) == Some("pending") => {
                Some(it.store_handle(v, opts.group))
            }
            _ => None,
        };
        let (result, handle) = finish(&mut it, outcome, opts);
        let effects = Effects {
            scroll: it.scroll_request,
            selected_all: it.selection_request,
        };
        RunOut {
            result,
            handle,
            effects,
            pending,
        }
    })
}

/// Is the held promise `id` still pending?
pub(super) fn handle_pending(engine: &mut Engine, env: Env, id: &str) -> bool {
    let mut it = Interp::new(engine, env);
    let v = it.w().handles.get(id).map(|h| h.value.clone());
    v.is_some_and(|v| Interp::promise_state(&v) == Some("pending"))
}

/// One property of a held object, for `Runtime.getProperties`.
pub(super) struct PropOut {
    pub name: String,
    pub value: Js,
    pub handle: Option<String>,
    pub enumerable: bool,
    /// For an accessor property: the handles of its getter and setter.
    pub accessor: Option<(Option<String>, Option<String>)>,
}

/// The own properties of a held object: array elements and `length`, object properties, `Map`/`Set` entries.
pub(super) fn properties(
    engine: &mut Engine,
    env: Env,
    id: &str,
    group: Option<&str>,
) -> Result<Vec<PropOut>, Failure> {
    stack::on_big_stack(|| {
        let mut it = Interp::new(engine, env);
        let Some(v) = it.w().handles.get(id).map(|h| h.value.clone()) else {
            return Err(Failure::Gone);
        };
        let mut out = Vec::new();
        let mut push = |it: &mut Interp<'_>, name: String, x: V, enumerable: bool| {
            let handle = wants_handle(&x).then(|| it.store_handle(&x, group));
            out.push(PropOut {
                name,
                value: detach_lossy(&x),
                handle,
                enumerable,
                accessor: None,
            });
        };
        if let Some(items) = v.array_items() {
            for (i, x) in items.iter().enumerate() {
                push(&mut it, i.to_string(), x.clone(), true);
            }
            push(
                &mut it,
                "length".to_string(),
                V::Num(items.len() as f64),
                false,
            );
        }
        let entries = it.own_entries(&v);
        let is_array = v.is_array();
        for (k, x) in entries {
            if is_array && k.parse::<usize>().is_ok() {
                continue;
            }
            push(&mut it, k, x, true);
        }
        drop(push);
        if let V::Obj(o) = &v {
            let accessors: Vec<(String, Option<V>, Option<V>, bool)> = o
                .accessors
                .borrow()
                .iter()
                .map(|a| {
                    (
                        a.key.to_string(),
                        a.get.clone(),
                        a.set.clone(),
                        a.enumerable,
                    )
                })
                .collect();
            for (name, get, set, enumerable) in accessors {
                let get = get.map(|f| it.store_handle(&f, group));
                let set = set.map(|f| it.store_handle(&f, group));
                out.push(PropOut {
                    name,
                    value: Js::Undef,
                    handle: None,
                    enumerable,
                    accessor: Some((get, set)),
                });
            }
        }
        Ok(out)
    })
}

/// One registered event listener of a held target, for `DOMDebugger.getEventListeners`.
pub(super) struct ListenerOut {
    pub ty: String,
    pub capture: bool,
    pub once: bool,
    pub handler: String,
}

/// The listeners registered on the window, document or element `target` is (an element index, or a held host object).
pub(super) fn listeners_of(
    engine: &mut Engine,
    env: Env,
    target: &Arg,
    group: Option<&str>,
) -> Result<Vec<ListenerOut>, Failure> {
    use world::Tgt;
    let mut it = Interp::new(engine, env);
    let tgt = match target {
        Arg::Js(Js::Element(i)) => Tgt::Element(*i),
        Arg::Js(Js::Document) => Tgt::Document,
        Arg::Js(Js::Window) => Tgt::Window,
        Arg::Handle(id) => match it.w().handles.get(id).and_then(|h| h.value.host_kind()) {
            Some(Host::Element(i)) => Tgt::Element(i),
            Some(Host::Document) => Tgt::Document,
            Some(Host::Window) => Tgt::Window,
            _ => return Err(Failure::Gone),
        },
        _ => return Err(Failure::Gone),
    };
    let found: Vec<(String, bool, bool, V)> = it
        .w()
        .listeners
        .iter()
        .filter(|l| l.tgt == tgt)
        .map(|l| (l.ty.to_string(), l.capture, l.once, l.f.clone()))
        .collect();
    Ok(found
        .into_iter()
        .map(|(ty, capture, once, f)| ListenerOut {
            ty,
            capture,
            once,
            handler: it.store_handle(&f, group),
        })
        .collect())
}

/// A new empty array, kept by id (`Runtime.queryObjects`).
pub(super) fn new_array_handle(engine: &mut Engine, env: Env, group: Option<&str>) -> (Js, String) {
    let mut it = Interp::new(engine, env);
    let v = V::array(vec![]);
    let id = it.store_handle(&v, group);
    (Js::Array(vec![]), id)
}

/// Call `source` (a JavaScript function expression written in the page) with `args` in the
/// page's interpreter, and return its settled result as JSON. A thrown error comes back as
/// `Name: message`. This is how WebMCP invokes an imperative tool's `execute`.
pub(crate) fn call_page_function(
    engine: &mut Engine,
    page: u64,
    source: &str,
    args: &[Value],
) -> Result<Value, String> {
    let env = page_env(engine, page);
    let args: Vec<Arg> = args.iter().map(|a| Arg::Js(js_from_json(a))).collect();
    let out = run(
        engine,
        env,
        source,
        &Arg::Js(Js::Undef),
        &args,
        &[],
        &RunOpts::plain(),
    );
    match out.result {
        Err(Failure::Gone) => Err("Could not find object with given id".to_string()),
        Ok(js) => to_plain(&js),
        Err(Failure::Thrown(name, message)) => Err(format!("{name}: {message}")),
        Err(Failure::Unsupported(message)) => Err(message),
    }
}

/// Run a page's `<script>` text as the body of a function call in the page's interpreter. Its
/// top-level statements run in that function's scope.
pub(crate) fn run_page_script(engine: &mut Engine, page: u64, script: &str) -> Result<(), String> {
    let source = format!("() => {{\n{script}\n}}");
    call_page_function(engine, page, &source, &[]).map(|_| ())
}

/// A plain JSON value as an interpreter value: objects and arrays keep their order.
fn js_from_json(v: &Value) -> Js {
    match v {
        Value::Null => Js::Null,
        Value::Bool(b) => Js::Bool(*b),
        Value::Number(n) => Js::Num(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => Js::Str(s.clone()),
        Value::Array(items) => Js::Array(items.iter().map(js_from_json).collect()),
        Value::Object(fields) => Js::Object(
            fields
                .iter()
                .map(|(k, x)| (k.clone(), js_from_json(x)))
                .collect(),
        ),
    }
}

fn page_env(engine: &Engine, page: u64) -> Env {
    Env {
        page,
        viewport: (1280, 720),
        scroll: (0, 0),
        media: crate::css::MediaFeatures::default(),
        url: engine.page_url(page).unwrap_or_default().to_string(),
        device_scale_factor: 1.0,
        user_agent: concat!("webfold/", env!("CARGO_PKG_VERSION")).to_string(),
        has_focus: engine.page_has_focus(page),
    }
}

fn it_to_string(it: &mut Interp<'_>, v: &V) -> String {
    it.to_str(v).unwrap_or_default()
}

// ───────────────────────────── Playwright wire format ─────────────────────────────

/// `parseEvaluationResultValue`: Playwright's tagged JSON → a value.
pub(super) fn parse_wire(v: &Value) -> Js {
    let Value::Object(o) = v else {
        return match v {
            Value::Null => Js::Undef,
            Value::Bool(b) => Js::Bool(*b),
            Value::Number(n) => Js::Num(n.as_f64().unwrap_or(f64::NAN)),
            Value::String(s) => Js::Str(s.clone()),
            _ => Js::Undef,
        };
    };
    if let Some(t) = o.get("v").and_then(Value::as_str) {
        return match t {
            "null" => Js::Null,
            "NaN" => Js::Num(f64::NAN),
            "Infinity" => Js::Num(f64::INFINITY),
            "-Infinity" => Js::Num(f64::NEG_INFINITY),
            "-0" => Js::Num(-0.0),
            _ => Js::Undef,
        };
    }
    if let Some(r) = o.get("ref").and_then(Value::as_u64) {
        return Js::Ref(r as usize);
    }
    if let Some(b) = o.get("bi").and_then(Value::as_str) {
        return bigint::BigInt::parse_js_literal(b)
            .map_or(Js::Undef, |v| Js::BigInt(v.to_string()));
    }
    if let Some(a) = o.get("a").and_then(Value::as_array) {
        return Js::Array(a.iter().map(|x| parse_wire(x)).collect());
    }
    if let Some(items) = o.get("o").and_then(Value::as_array) {
        return Js::Object(
            items
                .iter()
                .filter_map(|kv| {
                    Some((kv.get("k")?.as_str()?.to_string(), parse_wire(kv.get("v")?)))
                })
                .collect(),
        );
    }
    if let Some(h) = o.get("h").and_then(Value::as_u64) {
        return Js::HandleRef(h as usize);
    }
    if let Some(d) = o.get("d").and_then(Value::as_str) {
        return Js::Str(d.to_string());
    }
    if let Some(e) = o.get("e") {
        return Js::Error {
            name: e["n"].as_str().unwrap_or("Error").to_string(),
            message: e["m"].as_str().unwrap_or("").to_string(),
        };
    }
    Js::Undef
}

/// `serializeAsCallArgument`: a value → Playwright's tagged JSON. `None` is `undefined` at the
/// top level (the caller answers with a CDP `undefined`).
pub(super) fn to_wire(j: &Js, next_id: &mut u64, top: bool) -> Option<Value> {
    Some(match j {
        Js::Undef | Js::Func | Js::Opaque | Js::Utility | Js::Promise | Js::HandleRef(_) => {
            if top {
                return None;
            }
            json!({"v": "undefined"})
        }
        Js::Ref(id) => json!({"ref": id}),
        Js::Null => json!({"v": "null"}),
        Js::Bool(b) => json!(b),
        Js::BigInt(s) => json!({"bi": s}),
        Js::Num(n) => {
            if n.is_nan() {
                json!({"v": "NaN"})
            } else if n.is_infinite() {
                json!({"v": if *n > 0.0 { "Infinity" } else { "-Infinity" }})
            } else if *n == 0.0 && n.is_sign_negative() {
                json!({"v": "-0"})
            } else if n.fract() == 0.0 && n.abs() < 9e15 {
                json!(*n as i64)
            } else {
                json!(n)
            }
        }
        Js::Str(s) => json!(s),
        Js::Element(_) | Js::Text(_) => json!("ref: <Node>"),
        Js::Document => json!("ref: <Document>"),
        Js::Window => json!("ref: <Window>"),
        Js::Injected | Js::PuppeteerUtil => json!({"o": [], "id": 0}),
        Js::Array(a) | Js::Typed(_, a) => {
            *next_id += 1;
            let id = *next_id;
            let items: Vec<Value> = a
                .iter()
                .map(|x| to_wire(x, next_id, false).unwrap_or(json!({"v": "undefined"})))
                .collect();
            json!({"a": items, "id": id})
        }
        Js::Object(o) => {
            *next_id += 1;
            let id = *next_id;
            let items: Vec<Value> = o
                .iter()
                .filter(|(_, x)| !matches!(x, Js::Func))
                .map(|(k, x)| json!({"k": k, "v": to_wire(x, next_id, false).unwrap_or(json!({"v": "undefined"}))}))
                .collect();
            json!({"o": items, "id": id})
        }
        Js::Set(_) | Js::Map(_) => {
            *next_id += 1;
            json!({"o": [], "id": *next_id})
        }
        Js::Error { name, message } => {
            json!({"e": {"n": name, "m": message, "s": format!("{name}: {message}")}})
        }
    })
}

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
pub(super) fn to_plain(j: &Js) -> Result<Value, String> {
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
    if st.path.len() > MAX_PLAIN_DEPTH || stack::low() {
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
fn unserializable_number(n: f64) -> Option<&'static str> {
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

/// Remote-object skeleton for a value that is returned by handle.
pub(super) fn describe(j: &Js, tag: &str) -> Value {
    match j {
        Js::Undef => json!({"type": "undefined"}),
        Js::Null => json!({"type": "object", "subtype": "null", "value": Value::Null}),
        Js::Bool(b) => json!({"type": "boolean", "value": b}),
        Js::BigInt(s) => {
            json!({"type": "bigint", "unserializableValue": format!("{s}n"), "description": format!("{s}n")})
        }
        Js::Num(n) => match unserializable_number(*n) {
            // NaN, the infinities and -0 have no JSON form: CDP's `unserializableValue`
            Some(u) => json!({
                "type": "number",
                "unserializableValue": u,
                "description": if u == "-0" { "0" } else { u },
            }),
            None => {
                let value = if n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0 {
                    json!(*n as i64)
                } else {
                    json!(n)
                };
                json!({"type": "number", "value": value, "description": n.to_string()})
            }
        },
        Js::Str(s) => json!({"type": "string", "value": s}),
        Js::Func => {
            json!({"type": "function", "className": "Function", "description": "function", "objectId": tag})
        }
        Js::Array(a) => {
            json!({"type": "object", "subtype": "array", "className": "Array", "description": format!("Array({})", a.len()), "objectId": tag})
        }
        Js::Typed(name, a) => {
            json!({"type": "object", "subtype": "typedarray", "className": name, "description": format!("{name}({})", a.len()), "objectId": tag})
        }
        Js::Element(_) => {
            json!({"type": "object", "subtype": "node", "className": "HTMLElement", "description": "element", "objectId": tag})
        }
        Js::Text(_) => {
            json!({"type": "object", "subtype": "node", "className": "Text", "description": "#text", "objectId": tag})
        }
        Js::Document => {
            json!({"type": "object", "subtype": "node", "className": "HTMLDocument", "description": "#document", "objectId": tag})
        }
        Js::Promise => {
            json!({"type": "object", "subtype": "promise", "className": "Promise", "description": "Promise", "objectId": tag})
        }
        Js::Error { name, message } => {
            json!({"type": "object", "subtype": "error", "className": name, "description": format!("{name}: {message}"), "objectId": tag})
        }
        _ => {
            json!({"type": "object", "className": "Object", "description": "Object", "objectId": tag})
        }
    }
}

// ───────────────────────────── what is supported (the capability report) ─────────────────────────────

/// `InjectedScript` methods with a native implementation (kept equal to the match arms of
/// `injected_method` by a unit test).
pub(in crate::cdp) const INJECTED_METHODS: &[&str] = &[
    "ariaSnapshot",
    "setInputFiles",
    "eval",
    "querySelectorAll",
    "querySelector",
    "strictModeViolationError",
    "checkDeprecatedSelectorUsage",
    "markTargetElements",
    "createStacklessError",
    "previewNode",
    "documentContent",
    "retarget",
    "elementState",
    "checkElementStates",
    "fill",
    "selectText",
    "focusNode",
    "blurNode",
    "selectOptions",
    "expectHitTarget",
    "setupHitTargetInterceptor",
    "getElementBorderWidth",
    "setScreencastAnnotation",
    "hideHighlight",
    "removeHighlight",
    "setUserOverlaysVisible",
];

/// `injected.utils` members.
pub(in crate::cdp) const INJECTED_UTILS: &[&str] =
    &["isElementVisible", "normalizeWhiteSpace", "elementText"];

/// Playwright selector engines (`part.name`) the native resolver understands.
pub(in crate::cdp) const SELECTOR_ENGINES: &[&str] = &[
    "css",
    "text",
    "internal:text",
    "internal:label",
    "id",
    "data-testid",
    "data-test-id",
    "data-test",
    "internal:testid",
    "internal:attr",
    "role",
    "internal:role",
    "nth",
    "visible",
    "internal:and",
    "internal:or",
    "internal:has",
    "internal:has-not",
    "internal:chain",
];

/// `PuppeteerUtil` members (kept equal to the match arms of `puppeteer_method` and the
/// poller constructors by a unit test).
pub(in crate::cdp) const PUPPETEER_UTIL: &[&str] = &[
    "cssQuerySelector",
    "cssQuerySelectorAll",
    "pierceQuerySelector",
    "pierceQuerySelectorAll",
    "textQuerySelectorAll",
    "pQuerySelector",
    "pQuerySelectorAll",
    "createFunction",
    "checkVisibility",
    "MutationPoller",
    "RAFPoller",
    "IntervalPoller",
];

/// What the interpreter does not do. Each of these is an error (`-32000` or a JavaScript
/// exception), never a silent success.
pub(in crate::cdp) const NOT_SUPPORTED: &[&str] = &[
    "classes, labels, getters/setters, tagged templates, `new.target`",
    "timers, requestAnimationFrame, MutationObserver, ResizeObserver, fetch, WebSocket: the interpreted page has no event loop",
    "promises that never settle synchronously (an unmet Puppeteer wait fails instead of waiting)",
    "element.click(), appendChild/insertBefore/cloneNode/remove, addEventListener on elements, window and document",
    "XPath, aria-snapshot, left-of/right-of/above/below/near and :has-text()/:text()/:visible pseudo-functions in Playwright selectors",
    "InjectedScript.generateSelectorSimple, incrementalAriaSnapshot, setInputFiles, polling tasks (waitForFunction)",
    "PuppeteerUtil aria/xpath queries and P-selector combinators",
    "page.exposeFunction / Runtime.addBinding callbacks into Playwright's binding controller",
    "hit-target interception while an input event is dispatched (only the check before the event)",
    "computed styles are the cascade webfold implements, not Chrome's: values are as authored",
    "limits: arrays up to 4 194 304 elements and strings up to 16 777 216 characters (RangeError beyond), at most 50 000 live object handles per connection (release them with Runtime.releaseObject), by-value results of at most 1 000 000 nodes",
    "character references: the parser decodes the common named ones and all numeric ones; other named references (for example `&copy;`) stay as written",
];

pub(in crate::cdp) fn surface() -> Value {
    json!({
        "what": "functions that unmodified Playwright and Puppeteer send through Runtime.callFunctionOn are interpreted natively against the page's document; the clients' injected-script bundles are not run",
        "evidence": "tested: tests/cdp_pw.rs (recorded operations replayed over a websocket, plus direct tests); measured: docs/CDP-CONFORMANCE.md. Behaviour follows the injected scripts' documented semantics; it is not a Chrome or V8 execution.",
        "playwright": {
            "injectedScript": INJECTED_METHODS,
            "injectedUtils": INJECTED_UTILS,
            "selectorEngines": SELECTOR_ENGINES,
        },
        "puppeteer": { "util": PUPPETEER_UTIL },
        "javascript": "arrow and function expressions (generators run eagerly), destructuring, spread, template strings, closures, try/catch, switch, for/for-of/for-in/while, regular expressions (Rust regex syntax), Array/String/Number/Math/JSON/Object/Set/Map/Error/Promise (executor runs synchronously), IntersectionObserver (one synchronous callback)",
        "notSupported": NOT_SUPPORTED,
        "unrecognised": "a function outside this surface answers a JSON-RPC error -32000 (\"webfold cannot run this in-page function natively: ...\") or throws a JavaScript exception",
    })
}

/// What became of one page script.
pub(in crate::cdp) enum ScriptOutcome {
    Ran,
    /// The interpreter could not parse it; the page's other evaluator may be able to.
    Unparsed,
    /// It threw, or used a feature the interpreter lacks; the message is the page's error.
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    Failed(String),
}

fn failure_text(it: &mut Interp<'_>, c: Ctl) -> String {
    match c {
        Ctl::Throw(e) => {
            // an Error's stack starts with its `name: message` line and lists where it was made
            match e.own("stack") {
                Some(V::Str(s)) if s.contains("\n    at ") => format!("Uncaught {s}"),
                _ => {
                    let t = it_to_string(it, &e);
                    format!("Uncaught {t}")
                }
            }
        }
        Ctl::Unsupported(m) => format!("Uncaught webfold: {m}"),
        Ctl::Abort(m) => format!("Uncaught Error: {m}"),
        Ctl::Return(_) | Ctl::Break(_) | Ctl::Continue(_) => {
            "Uncaught SyntaxError: illegal control flow".to_string()
        }
    }
}

/// Run a document's scripts in the page's world, then fire `DOMContentLoaded` and `load` at its listeners.
pub(in crate::cdp) fn run_scripts(
    engine: &mut Engine,
    env: Env,
    scripts: &[String],
    tags: &[u32],
    elems: &[Option<usize>],
    kinds: &[crate::engine::ScriptKind],
) -> (Vec<ScriptOutcome>, Effects) {
    stack::on_big_stack(|| {
        let page = env.page;
        let mut it = Interp::new(engine, env);
        let scope = it.global.clone();
        let mut out: Vec<Option<ScriptOutcome>> = (0..scripts.len()).map(|_| None).collect();
        let kind_of = |n: usize| {
            kinds
                .get(n)
                .cloned()
                .unwrap_or(crate::engine::ScriptKind::Classic)
        };
        // classic scripts run as the parser reaches them; module scripts are deferred until the document is parsed, so
        // they run after every classic one, in document order
        let order: Vec<usize> = (0..scripts.len())
            .filter(|&n| kind_of(n) == crate::engine::ScriptKind::Classic)
            .chain((0..scripts.len()).filter(|&n| kind_of(n) != crate::engine::ScriptKind::Classic))
            .collect();
        let doc_url = it.env.url.split('#').next().unwrap_or("").to_string();
        for n in order {
            let src = &scripts[n];
            let element = elems.get(n).copied().flatten();
            if let Some(e) = element {
                // a script that ran at parse time never runs again when page code moves it
                it.set_expando(world::Tgt::Element(e), "%started", V::Bool(true));
            }
            let kind = kind_of(n);
            if kind != crate::engine::ScriptKind::Classic {
                it.reset_budget();
                // `document.currentScript` is `null` for module code
                it.w().script_stack.push(None);
                let ran = match &kind {
                    crate::engine::ScriptKind::ModuleExternal(url) => {
                        it.run_module_script(url, url, None)
                    }
                    _ => {
                        let k = it.w().inline_modules;
                        it.w().inline_modules += 1;
                        it.run_module_script(&format!("{doc_url}#module-{k}"), &doc_url, Some(src))
                    }
                };
                it.w().script_stack.pop();
                let r = ran.and_then(|()| it.drain_jobs());
                out[n] = Some(match r {
                    Ok(()) => ScriptOutcome::Ran,
                    Err(c) => {
                        let m = failure_text(&mut it, c);
                        it.engine.report_script_error(page, m.clone());
                        ScriptOutcome::Failed(m)
                    }
                });
                continue;
            }
            let mut tag = tags.get(n).copied().unwrap_or(0);
            if tag == 0 && it.trace != 0 {
                // while tracing, classic scripts carry statement positions too (`at name (doc#script-N:line)`)
                tag = it.w().script_tag(&format!("{doc_url}#script-{n}"));
            }
            let program = match parse::with_tag(tag, || parse::parse_program(src)) {
                Ok(p) => p,
                Err(_) => {
                    out[n] = Some(ScriptOutcome::Unparsed);
                    continue;
                }
            };
            // each script of the document is an entry of its own, with its own budget
            it.reset_budget();
            // `document.currentScript` is this script's element while it runs, and `null` again for the jobs it queued
            it.w().script_stack.push(element);
            let ran = it.run_script(&program, &scope).map(|_| ());
            it.w().script_stack.pop();
            let r = ran.and_then(|()| it.drain_jobs());
            out[n] = Some(match r {
                Ok(()) => ScriptOutcome::Ran,
                Err(c) => {
                    let m = failure_text(&mut it, c);
                    it.engine.report_script_error(page, m.clone());
                    ScriptOutcome::Failed(m)
                }
            });
        }
        let out: Vec<ScriptOutcome> = out
            .into_iter()
            .map(|o| o.unwrap_or(ScriptOutcome::Ran))
            .collect();
        it.engine.set_loading(page, false);
        for (tgt, ty) in [
            (world::Tgt::Document, "readystatechange"),
            (world::Tgt::Document, "DOMContentLoaded"),
            (world::Tgt::Window, "load"),
        ] {
            let ev = it.make_event(ty, ty == "DOMContentLoaded", false, vec![]);
            if let Err(c) = it
                .dispatch_event_world(tgt, &ev)
                .and_then(|_| it.drain_jobs())
            {
                let m = failure_text(&mut it, c);
                it.engine.report_script_error(page, m);
            }
        }
        let fx = Effects {
            scroll: it.scroll_request,
            selected_all: it.selection_request,
        };
        (out, fx)
    })
}

/// Run the page's queued microtasks and timers, in due order, one step per call of the world's own scheduler: a
/// step is a microtask drain or one timer callback. The world clock jumps to a timer only when it is due within
/// `max_virtual_ms`. Returns the number of steps that ran (0 when nothing was due in that window).
pub(crate) fn fire_queued_timers(
    engine: &mut Engine,
    page: u64,
    max_steps: usize,
    max_virtual_ms: f64,
) -> usize {
    let env = page_env(engine, page);
    stack::on_big_stack(|| {
        let mut it = Interp::new(engine, env);
        let mut steps = 0usize;
        while steps < max_steps {
            if !it.w().jobs.is_empty() {
                it.reset_budget();
                match it.drain_jobs() {
                    Ok(()) => steps += 1,
                    Err(c) => {
                        let m = failure_text(&mut it, c);
                        it.engine.report_script_error(page, m);
                        break;
                    }
                }
                continue;
            }
            let now = it.w().now();
            let next = it
                .w()
                .timers
                .iter()
                .map(|t| t.due)
                .fold(None, |least: Option<f64>, d| {
                    Some(least.map_or(d, |l| l.min(d)))
                });
            match next {
                Some(due) if due - now <= max_virtual_ms => {}
                _ => break,
            }
            it.reset_budget();
            match it.spin_once() {
                Ok(true) => steps += 1,
                Ok(false) => break,
                Err(c) => {
                    let m = failure_text(&mut it, c);
                    it.engine.report_script_error(page, m);
                    break;
                }
            }
        }
        steps
    })
}

/// Where an event listener lookup looks.
pub(crate) enum ListenTarget {
    Window,
    Document,
    /// An element, by its index in the document arena.
    Element(usize),
}

/// The `(type, capture, once)` of each listener the page registered on `target`, with `addEventListener` or an
/// `on<event>` property. The runtime does not record the `passive` option, so it is not returned.
pub(crate) fn listeners_on(
    engine: &mut Engine,
    page: u64,
    target: ListenTarget,
    group: &str,
) -> Vec<(String, bool, bool)> {
    let env = page_env(engine, page);
    let arg = match target {
        ListenTarget::Window => Arg::Js(Js::Window),
        ListenTarget::Document => Arg::Js(Js::Document),
        ListenTarget::Element(i) => Arg::Js(Js::Element(i)),
    };
    let found = stack::on_big_stack(|| listeners_of(engine, env, &arg, Some(group)));
    engine.release_handle_group(group);
    found
        .map(|found| {
            found
                .into_iter()
                .map(|l| (l.ty, l.capture, l.once))
                .collect()
        })
        .unwrap_or_default()
}

/// Run the timers and microtasks that are due. Returns the effects and whether timers remain.
pub(in crate::cdp) fn pump(engine: &mut Engine, env: Env) -> (Effects, bool) {
    stack::on_big_stack(|| {
        let page = env.page;
        let mut it = Interp::new(engine, env);
        let more = match it.run_due_timers() {
            Ok(next) => next.is_some(),
            Err(c) => {
                let m = failure_text(&mut it, c);
                it.engine.report_script_error(page, m);
                false
            }
        };
        let fx = Effects {
            scroll: it.scroll_request,
            selected_all: it.selection_request,
        };
        (fx, more)
    })
}

/// `Engine::dispatch_dom_event` for the CDP server: the page's script listeners run now, in the page's world.
/// `true` when no listener called `preventDefault`.
pub(crate) fn dispatch_in_world(
    engine: &mut Engine,
    page: u64,
    element: usize,
    name: &str,
    bubbles: bool,
    fields: &[(String, crate::substrate::Value)],
) -> bool {
    run_dispatch(engine, page, element, name, bubbles, fields, false)
}

/// The client answered the dialog a dispatch stopped at: run that dispatch again with the answer in hand.
pub(crate) fn resume_dispatch(
    engine: &mut Engine,
    page: u64,
    kind: &str,
    accept: bool,
    text: Option<String>,
) -> bool {
    let Some(mut world) = engine.take_world(page) else {
        return false;
    };
    let resume = world.0.resume.take();
    let Some(resume) = resume else {
        engine.put_world(page, world);
        return false;
    };
    let answer = if kind == "prompt" {
        world::DialogAnswer::Prompt(if accept { text } else { None })
    } else {
        world::DialogAnswer::Confirm(accept)
    };
    world.0.dialog_log.push(answer);
    engine.put_world(page, world);
    run_dispatch(
        engine,
        page,
        resume.element,
        &resume.name,
        resume.bubbles,
        &resume.fields,
        true,
    )
}

fn run_dispatch(
    engine: &mut Engine,
    page: u64,
    element: usize,
    name: &str,
    bubbles: bool,
    fields: &[(String, crate::substrate::Value)],
    replay: bool,
) -> bool {
    stack::on_big_stack(|| {
        use crate::substrate::Value as S;
        let env = page_env(engine, page);
        let mut it = Interp::new(engine, env);
        it.can_suspend = true;
        {
            let w = it.w();
            w.dialog_cursor = 0;
            if !replay {
                w.dialog_log.clear();
            }
        }
        let extra: Vec<(String, V)> = fields
            .iter()
            .map(|(k, v)| {
                let v = match v {
                    S::Num(n) => V::Num(*n as f64),
                    S::Str(s) => V::str(s),
                    S::Bool(b) => V::Bool(*b),
                    S::Null => V::Null,
                    _ => V::Undef,
                };
                (k.clone(), v)
            })
            .collect();
        let ev = it.make_event(name, bubbles, true, extra);
        ev.set_own("isTrusted", V::Bool(true));
        match it
            .dispatch_event_world(world::Tgt::Element(element), &ev)
            .and_then(|ok| it.drain_jobs().map(|()| ok))
        {
            Ok(ok) => {
                let w = it.w();
                w.dialog_log.clear();
                w.resume = None;
                ok
            }
            Err(Ctl::Unsupported(m)) if m == runtime::DIALOG_SUSPEND => {
                it.w().resume = Some(world::Resume {
                    element,
                    name: name.to_string(),
                    bubbles,
                    fields: fields.to_vec(),
                });
                true
            }
            Err(c) => {
                let m = failure_text(&mut it, c);
                it.engine.report_script_error(page, m);
                true
            }
        }
    })
}

/// A history traversal that stayed in the document: `popstate` (with the entry's state) and, when only the fragment
/// moved, `hashchange`.
pub(crate) fn same_document_traversal(
    engine: &mut Engine,
    page: u64,
    entry: usize,
    old: &str,
    new: &str,
) {
    stack::on_big_stack(|| {
        let env = page_env(engine, page);
        let mut it = Interp::new(engine, env);
        let state = it
            .get_expando(&world::Tgt::Window, &format!("__hs:{entry}"))
            .unwrap_or(V::Null);
        it.set_expando(world::Tgt::Window, "%history_state", state.clone());
        let pop = it.make_event("popstate", true, false, vec![("state".to_string(), state)]);
        let strip = |u: &str| u.split('#').next().unwrap_or("").to_string();
        let mut result = it
            .dispatch_event_world(world::Tgt::Window, &pop)
            .map(|_| ());
        if result.is_ok() && strip(old) == strip(new) && old != new {
            let hc = it.make_event(
                "hashchange",
                false,
                false,
                vec![
                    ("oldURL".into(), V::str(old)),
                    ("newURL".into(), V::str(new)),
                ],
            );
            result = it.dispatch_event_world(world::Tgt::Window, &hc).map(|_| ());
        }
        if let Err(c) = result.and_then(|()| it.drain_jobs()) {
            let m = failure_text(&mut it, c);
            it.engine.report_script_error(page, m);
        }
    })
}

/// The files chosen on file input `el`: `(name, type, bytes)`.
pub(crate) fn input_file_payloads(
    engine: &mut Engine,
    page: u64,
    el: usize,
) -> Vec<(String, String, Vec<u8>)> {
    let env = page_env(engine, page);
    let mut it = Interp::new(engine, env);
    let list = it
        .get_expando(&world::Tgt::Element(el), "%files")
        .unwrap_or(V::Undef);
    list.array_items()
        .unwrap_or_default()
        .iter()
        .map(|f| {
            let s = |k: &str| match f.own(k) {
                Some(V::Str(s)) => s.to_string(),
                _ => String::new(),
            };
            (s("name"), s("type"), webobjs::blob_bytes(f))
        })
        .collect()
}

/// `DOM.setFileInputFiles`: choose `paths` on file input `el` and raise `input` and `change` in the page's world.
pub(crate) fn set_input_files_from_paths(
    engine: &mut Engine,
    page: u64,
    el: usize,
    paths: &[String],
) -> Result<(), String> {
    stack::on_big_stack(|| {
        let env = page_env(engine, page);
        let mut it = Interp::new(engine, env);
        let list = V::array(paths.iter().map(|p| V::str(p)).collect());
        let r = it
            .set_input_files_from_payloads(el, &list)
            .and_then(|()| it.drain_jobs());
        r.map_err(|c| failure_text(&mut it, c))
    })
}

/// A link click or script landed on another fragment of the current document: add the history entry and raise `hashchange`.
pub(crate) fn fragment_navigation(engine: &mut Engine, page: u64, old: &str, new: &str) {
    stack::on_big_stack(|| {
        engine.push_same_document_entry(page, new);
        engine.note(
            page,
            crate::engine::PageNote::WithinDocument(new.to_string(), "fragment"),
        );
        let env = page_env(engine, page);
        let mut it = Interp::new(engine, env);
        let hc = it.make_event(
            "hashchange",
            false,
            false,
            vec![
                ("oldURL".into(), V::str(old)),
                ("newURL".into(), V::str(new)),
            ],
        );
        if let Err(c) = it
            .dispatch_event_world(world::Tgt::Window, &hc)
            .and_then(|_| it.drain_jobs())
        {
            let m = failure_text(&mut it, c);
            it.engine.report_script_error(page, m);
        }
    })
}

/// A window event raised by the engine (`focus`, `blur`): the page's script listeners run now.
pub(crate) fn dispatch_window_in_world(engine: &mut Engine, page: u64, name: &str) {
    stack::on_big_stack(|| {
        let env = page_env(engine, page);
        let mut it = Interp::new(engine, env);
        let ev = it.make_event(name, false, false, vec![]);
        ev.set_own("isTrusted", V::Bool(true));
        if let Err(c) = it
            .dispatch_event_world(world::Tgt::Window, &ev)
            .and_then(|_| it.drain_jobs())
        {
            let m = failure_text(&mut it, c);
            it.engine.report_script_error(page, m);
        }
    })
}

/// `Debugger.enable` / `disable` / `pause` / `setSkipAllPauses` on a page's interpreter.
pub(in crate::cdp) fn debug_sync(
    engine: &mut Engine,
    env: Env,
    breakpoints: Vec<(String, u32, u32)>,
    off: bool,
    tag: u32,
) {
    let mut it = Interp::new(engine, env);
    let cfg = &mut it.w().dbg;
    cfg.breakpoints = breakpoints;
    cfg.breakpoints_off = off;
    cfg.script_tag = tag;
}

pub(in crate::cdp) fn debug_control(engine: &mut Engine, env: Env, op: &str, flag: bool) {
    let mut it = Interp::new(engine, env);
    let cfg = &mut it.w().dbg;
    match op {
        "enable" => {
            cfg.enabled = flag;
            if !flag {
                cfg.pause_requested = false;
                cfg.step = None;
            }
        }
        "skip" => cfg.skip_all = flag,
        "pause" => cfg.pause_requested = flag,
        _ => {}
    }
}

/// Dispatch a worker event from the `ServiceWorker` domain (`push`, `sync`, `periodicsync`) in registration `idx`, on page `env.page`.
pub(in crate::cdp) fn sw_event(
    engine: &mut Engine,
    env: Env,
    idx: usize,
    kind: &str,
    fields: Vec<(&str, Js)>,
) -> Result<(), String> {
    stack::on_big_stack(|| {
        let mut it = Interp::new(engine, env);
        let fields: Vec<(&str, V)> = fields
            .into_iter()
            .map(|(k, j)| (k, from_js(&j, &[], &mut Vec::new())))
            .collect();
        match it.sw_dispatch_event(idx, kind, fields) {
            Ok(()) => Ok(()),
            Err(Ctl::Throw(e)) => Err(it
                .to_str(&e)
                .unwrap_or_else(|_| "the worker's event handler threw".to_string())),
            Err(_) => Err("the worker could not run the event".to_string()),
        }
    })
}

/// Whether `src` is a script the interpreter can parse (an expression or a statement list).
pub(in crate::cdp) fn script_parses(src: &str) -> bool {
    parse::parse_expression(src).is_ok() || parse::parse_program(src).is_ok()
}

/// `Profiler.start` / `Profiler.stop` for a page: start sampling its interpreter, or end the profile and return it.
pub(in crate::cdp) fn profile_control(engine: &mut Engine, env: Env, start: bool) -> Option<Value> {
    let mut it = Interp::new(engine, env);
    let now = it.now_us();
    if start {
        it.w().profile = Some(profile::ProfileState::new(now));
        None
    } else {
        it.w().profile.take().map(|p| p.finish(now))
    }
}

/// Hold the external scripts of a freshly installed document for the client's `Fetch` patterns.
pub(in crate::cdp) fn hold_scripts(engine: &mut Engine, env: Env, urls: &[String]) {
    let referrer = env.url.clone();
    let mut it = Interp::new(engine, env);
    for url in urls {
        let req = crate::cdp::SubReq {
            url: url.clone(),
            method: "GET".to_string(),
            headers: Vec::new(),
            body: None,
            credentials: crate::cdp::Credentials::Include,
            redirect: crate::cdp::RedirectMode::Follow,
            referrer: referrer.clone(),
            resource_type: "Script",
        };
        let token = it.w().id();
        it.w().paused_reqs.push(world::PausedReq {
            token,
            subject: V::Undef,
            is_xhr: false,
            req,
            announced: false,
            response: None,
            auth: false,
            script: true,
        });
    }
}

/// The response body of the held request `token`, if it is held at the response stage.
pub(in crate::cdp) fn paused_body(engine: &mut Engine, env: Env, token: u64) -> Option<Vec<u8>> {
    let mut it = Interp::new(engine, env);
    it.w()
        .paused_reqs
        .iter()
        .find(|p| p.token == token)
        .and_then(|p| p.response.as_ref().map(|r| r.body.clone()))
}

/// Apply the client's decision to a request page script has paused at `Fetch.requestPaused`.
pub(in crate::cdp) fn settle_paused(
    engine: &mut Engine,
    env: Env,
    token: u64,
    decision: PausedDecision,
) -> bool {
    stack::on_big_stack(|| {
        let mut it = Interp::new(engine, env);
        match it.settle_paused_request(token, decision) {
            Ok(found) => found,
            Err(Ctl::Throw(e)) => {
                it.report_uncaught(&e);
                true
            }
            Err(_) => true,
        }
    })
}

/// Deliver the queued `postMessage` calls to their windows. `true` if there were any.
pub(in crate::cdp) fn deliver_frame_messages(engine: &mut Engine) -> bool {
    remote::deliver_messages(engine, &|e, p| e.page_document(p).map(|_| page_env(e, p)))
}

/// Run the timers and microtasks of a frame's page that came due.
pub(in crate::cdp) fn pump_frame(engine: &mut Engine, page: u64) -> bool {
    if !engine.world_has_work(page) {
        return false;
    }
    let env = page_env(engine, page);
    let (_fx, _more) = pump(engine, env);
    true
}

/// `load` on an iframe element of `page`.
pub(in crate::cdp) fn dispatch_frame_load(engine: &mut Engine, page: u64, element: usize) {
    dispatch_in_world(engine, page, element, "load", false, &[]);
}
