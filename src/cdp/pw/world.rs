//! The page's persistent script world: the global scope, the listeners, timers and queued jobs that outlive one
//! evaluation. It lives on the engine's page between evaluations and is lent to each interpreter for its run.

use super::eval::{Scope, ScopeRef};
use super::value::V;
use std::collections::VecDeque;
use std::rc::Rc;

/// What an event listener is attached to.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Tgt {
    Window,
    Document,
    Element(usize),
}

pub(super) struct Listener {
    pub id: u64,
    pub tgt: Tgt,
    pub ty: Rc<str>,
    pub f: V,
    pub capture: bool,
    pub once: bool,
    /// Set through an `on<event>` property rather than `addEventListener`.
    pub prop: bool,
}

pub(super) struct Timer {
    pub id: u64,
    /// Due time on the world clock, in milliseconds.
    pub due: f64,
    pub seq: u64,
    pub f: V,
    pub args: Vec<V>,
    /// Repeat interval for `setInterval`.
    pub every: Option<f64>,
}

/// A queued unit of work for the microtask checkpoint.
pub(super) enum Job {
    Call { f: V, this: V, args: Vec<V> },
    /// A promise reaction: run `handler` on `arg` and settle `child` with the outcome.
    React { handler: V, arg: V, child: V, rejected: bool },
    /// `finally(f)`: run `f`, then settle `child` as the source settled.
    Finally { f: V, arg: V, child: V, rejected: bool },
}

/// How the client answered a dialog the page opened.
#[derive(Clone, Debug)]
pub(super) enum DialogAnswer {
    /// `alert`: nothing to answer.
    Ack,
    Confirm(bool),
    Prompt(Option<String>),
}

/// An object the client holds by id (`Runtime.RemoteObjectId`), alive until released.
pub(super) struct HandleSlot {
    pub value: V,
    pub group: Option<String>,
}

/// An event dispatch that stopped at a `confirm`/`prompt` and runs again, from its start, once the client answers.
#[derive(Clone)]
pub(crate) struct Resume {
    pub element: usize,
    pub name: String,
    pub bubbles: bool,
    pub fields: Vec<(String, crate::substrate::Value)>,
}

/// An element's attributes and children, and the text of its text children, as they were at the last checkpoint.
#[derive(Default)]
pub(super) struct Snap {
    pub elems: std::collections::HashMap<usize, (Vec<(String, String)>, Vec<crate::dom::ChildRef>)>,
    pub texts: std::collections::HashMap<usize, String>,
}

/// One DOM edit, recorded as it happens while a `MutationObserver` exists so each edit gets its own record.
pub(super) enum Logged {
    Char(usize, String),
    Attr(usize, String, Option<String>),
    Child(usize, Option<crate::dom::ChildRef>, Option<crate::dom::ChildRef>),
}

pub(super) struct ObsTarget {
    pub el: usize,
    pub child_list: bool,
    pub attributes: bool,
    pub char_data: bool,
    pub subtree: bool,
    pub filter: Option<Vec<String>>,
    pub old_value: bool,
    pub cd_old: bool,
    /// Observing a text node directly (its id), rather than an element.
    pub text: Option<usize>,
    pub snap: Snap,
}

pub(super) struct Observer {
    pub id: u64,
    pub cb: V,
    pub handle: V,
    pub targets: Vec<ObsTarget>,
}

/// A page `fetch()`/`XMLHttpRequest` held at `Fetch.requestPaused`, waiting for the client.
pub(super) struct PausedReq {
    pub token: u64,
    /// The promise `fetch()` returned, or the `XMLHttpRequest` object.
    pub subject: V,
    pub is_xhr: bool,
    pub req: crate::cdp::SubReq,
    pub announced: bool,
}

/// What the client sees of a paused request.
pub(crate) struct PauseInfo {
    pub token: u64,
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub post: Option<String>,
    pub resource_type: &'static str,
}

pub(crate) struct World {
    pub(super) global: ScopeRef,
    pub(super) listeners: Vec<Listener>,
    pub(super) next_id: u64,
    pub(super) timers: Vec<Timer>,
    pub(super) jobs: VecDeque<Job>,
    /// Properties the page put on host objects (`el.myProp = 1`), which have no object of their own to hold them.
    pub(super) expandos: Vec<(Tgt, Rc<str>, V)>,
    /// Dialog answers in the order the dispatch being run opens them; a replay reads them back.
    pub(super) dialog_log: Vec<DialogAnswer>,
    /// A timer callback stopped at a dialog nobody has answered: timers wait until the client answers.
    pub(super) dialog_blocked: bool,
    /// `console.*` calls not yet announced to the client: `(CDP type, arguments)`.
    pub(super) console_calls: Vec<(String, Vec<super::Js>)>,
    pub(super) dialog_cursor: usize,
    pub(super) resume: Option<Resume>,
    pub(super) handles: std::collections::HashMap<String, HandleSlot>,
    pub(super) handle_seq: u64,
    /// Well-known symbols by key string, created on first use.
    pub(super) symbols: Vec<(String, V)>,
    /// `Symbol.for` registry.
    pub(super) symbol_registry: Vec<(String, V)>,
    /// `Array.prototype.x = ...` and the like: `(constructor name, key, value)`.
    pub(super) proto_ext: Vec<(&'static str, Rc<str>, V)>,
    pub(super) observers: Vec<Observer>,
    /// `(text node, previous data)` for each character-data edit since the last checkpoint.
    pub(super) mut_log: Vec<Logged>,
    pub(super) idb: super::idb::IdbWorld,
    pub(super) paused_reqs: Vec<PausedReq>,
    origin: std::time::Instant,
    /// Virtual time skipped by waiting on a timer that was not yet due.
    pub(super) skew_ms: f64,
}

impl World {
    pub(super) fn new() -> World {
        let global = Scope::new(None);
        global.is_fn.set(true);
        World {
            global,
            listeners: Vec::new(),
            next_id: 1,
            timers: Vec::new(),
            jobs: VecDeque::new(),
            expandos: Vec::new(),
            dialog_log: Vec::new(),
            dialog_blocked: false,
            console_calls: Vec::new(),
            dialog_cursor: 0,
            resume: None,
            handles: std::collections::HashMap::new(),
            handle_seq: 0,
            symbols: Vec::new(),
            symbol_registry: Vec::new(),
            proto_ext: Vec::new(),
            observers: Vec::new(),
            mut_log: Vec::new(),
            idb: Default::default(),
            paused_reqs: Vec::new(),
            origin: std::time::Instant::now(),
            skew_ms: 0.0,
        }
    }

    /// The world clock, in milliseconds since the document began.
    pub(super) fn now(&self) -> f64 {
        self.origin.elapsed().as_secs_f64() * 1000.0 + self.skew_ms
    }

    pub(super) fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

/// A world held by the engine between evaluations.
///
/// The values inside are reference counted and not `Send`. They are only ever touched while the engine's lock is
/// held (an interpreter takes the world out of the page for its run and puts it back), so the box may move between
/// threads with the engine.
pub(crate) struct WorldBox(pub(in crate::cdp) Box<World>);

unsafe impl Send for WorldBox {}

impl WorldBox {
    pub(crate) fn handle_count(&self) -> usize {
        self.0.handles.len()
    }

    pub(crate) fn release(&mut self, id: &str) -> bool {
        self.0.handles.remove(id).is_some()
    }

    pub(crate) fn release_group(&mut self, group: &str) {
        self.0.handles.retain(|_, h| h.group.as_deref() != Some(group));
    }

    pub(crate) fn global_names(&self) -> Vec<String> {
        self.0.global.snapshot().iter().map(|(k, _)| k.to_string()).collect()
    }

    pub(crate) fn push_dialog_answer(&mut self, kind: &str, accept: bool, text: Option<String>) {
        self.0.dialog_blocked = false;
        self.0.dialog_log.push(if kind == "prompt" {
            DialogAnswer::Prompt(if accept { text } else { None })
        } else {
            DialogAnswer::Confirm(accept)
        });
    }

    pub(crate) fn take_console_calls(&mut self) -> Vec<(String, Vec<super::Js>)> {
        std::mem::take(&mut self.0.console_calls)
    }

    pub(crate) fn has_paused(&self) -> bool {
        !self.0.paused_reqs.is_empty()
    }

    /// Requests newly held at `Fetch.requestPaused`, to be announced to the client.
    pub(crate) fn new_pauses(&mut self) -> Vec<PauseInfo> {
        let mut out = Vec::new();
        for p in self.0.paused_reqs.iter_mut().filter(|p| !p.announced) {
            p.announced = true;
            out.push(PauseInfo {
                token: p.token,
                url: p.req.url.clone(),
                method: p.req.method.clone(),
                headers: p.req.headers.clone(),
                post: p.req.body.as_ref().map(|b| String::from_utf8_lossy(b).into_owned()),
                resource_type: p.req.resource_type,
            });
        }
        out
    }

    /// Timers or microtasks are waiting.
    /// Timers or jobs are waiting and nothing holds them back (a dialog the client has yet to answer does).
    pub(crate) fn ticking(&self) -> bool {
        !self.0.dialog_blocked && (!self.0.timers.is_empty() || !self.0.jobs.is_empty())
    }

    pub(crate) fn has_work(&self) -> bool {
        !self.0.timers.is_empty() || !self.0.jobs.is_empty()
    }
}

/// A `window.postMessage` call on its way to the target window.
pub(crate) struct PendingMessage {
    pub(super) data: V,
    pub(super) origin: String,
    pub(super) source: u64,
}

// Only touched under the engine's lock, like the worlds.
unsafe impl Send for PendingMessage {}
