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

/// A `WebSocket` or `EventSource` the page holds open.
pub(super) struct LiveConn {
    pub id: u64,
    /// The `requestId` the CDP `Network` events name it by.
    pub rid: String,
    pub obj: V,
    pub live: crate::cdp::live::Live,
    pub eventsource: bool,
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    pub url: String,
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
    Call {
        f: V,
        this: V,
        args: Vec<V>,
    },
    /// A promise reaction: run `handler` on `arg` and settle `child` with the outcome.
    React {
        handler: V,
        arg: V,
        child: V,
        rejected: bool,
    },
    /// `NewPromiseResolveThenableJob` for a native promise: `p` follows `src` (one tick later than `src` settles).
    Adopt {
        p: V,
        src: V,
    },
    /// The mutation-observer microtask: deliver the records of the edits made so far.
    Scan,
    /// The value thunk of `finally`: settle `p` with `v` (or reject it with `v`).
    Settle {
        p: V,
        v: V,
        rejected: bool,
    },
    /// `finally(f)`: run `f`, then settle `child` as the source settled.
    Finally {
        f: V,
        arg: V,
        child: V,
        rejected: bool,
    },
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
    Child(
        usize,
        Option<crate::dom::ChildRef>,
        Option<crate::dom::ChildRef>,
    ),
}

/// A page edit the DOM domain reports to a client that mirrors the tree.
pub(crate) enum DomEv {
    Char(usize),
    Attr(usize, String),
    Child(
        usize,
        Option<crate::dom::ChildRef>,
        Option<crate::dom::ChildRef>,
    ),
    /// The document was replaced (`document.open`/`close`).
    Doc,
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
    /// How many entries of the pending mutation log `takeRecords` has already given out.
    pub consumed: usize,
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
    /// Held at the response stage (or at an authentication challenge): the response that came back.
    pub response: Option<crate::cdp::Fetched>,
    /// `response` is a `401` challenge the client is to answer.
    pub auth: bool,
    /// A document's `<script src>`: once let through, the script runs.
    pub script: bool,
}

/// What the client sees of a paused request.
pub(crate) struct PauseInfo {
    pub token: u64,
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub post: Option<String>,
    pub resource_type: &'static str,
    /// Response stage: the status and headers that came back.
    pub response: Option<(u16, Vec<(String, String)>)>,
    /// An authentication challenge: `(scheme, realm)`.
    pub auth: Option<(String, String)>,
}

/// `(scheme, realm)` of a `WWW-Authenticate` challenge.
pub(super) fn challenge_of(headers: &[(String, String)]) -> (String, String) {
    let Some((_, v)) = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("www-authenticate"))
    else {
        return Default::default();
    };
    let scheme = v
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let realm = v
        .split("realm=")
        .nth(1)
        .map(|r| {
            r.trim_start_matches('"')
                .split(['"', ','])
                .next()
                .unwrap_or("")
                .to_string()
        })
        .unwrap_or_default();
    (scheme, realm)
}

/// The memory an interpreter for this world is built in, allocated on first use and kept until the world goes.
pub(super) struct Slot(std::cell::Cell<*mut std::mem::MaybeUninit<super::eval::Interp<'static>>>);

impl Slot {
    pub(super) fn ptr(&self) -> *mut super::eval::Interp<'static> {
        if self.0.get().is_null() {
            self.0
                .set(Box::into_raw(Box::new(std::mem::MaybeUninit::uninit())));
        }
        self.0.get().cast()
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let p = self.0.get();
        if !p.is_null() {
            // SAFETY: allocated by `ptr` as a `Box<MaybeUninit<_>>`, which frees the memory and drops nothing.
            drop(unsafe { Box::from_raw(p) });
        }
    }
}

pub(crate) struct World {
    /// Where this world's interpreter lives (see `Slot`).
    pub(super) slot: Slot,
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
    /// The realm's `X.prototype` objects and builtin constructors (see `intrinsics.rs`), created once.
    pub(super) intrinsic_protos: Vec<(&'static str, V)>,
    pub(super) intrinsic_ctors: Vec<(&'static str, V)>,
    pub(super) observers: Vec<Observer>,
    /// `(text node, previous data)` for each character-data edit since the last checkpoint.
    pub(super) mut_log: Vec<Logged>,
    /// A `Job::Scan` is queued (one per batch of edits, as the spec queues one microtask per observer set).
    pub(super) scan_queued: bool,
    /// Edits since the DOM domain last looked (bounded).
    pub(super) dom_log: Vec<DomEv>,
    /// What a service worker posted to its clients during an event, for the page to receive.
    pub(super) sw_outbox: Vec<V>,
    /// The page's open `WebSocket`s and `EventSource`s.
    pub(super) lives: Vec<LiveConn>,
    /// What the `Network` domain is to be told about them.
    pub(super) live_notes: Vec<super::live::LiveNote>,
    /// The running CPU profile (`Profiler.start`, `console.profile`).
    pub(super) profile: Option<super::profile::ProfileState>,
    /// The `Debugger` domain: attached, skipping pauses, a pause asked for, a step in progress.
    pub(super) dbg: super::debug::DbgCfg,
    /// Source the page compiled at run time (`new Function`, `eval`) and whether it parsed, for the `Debugger` domain.
    pub(super) script_log: Vec<(String, bool)>,
    /// `console.profile`/`profileEnd` calls to announce: `(started, title, profile when finished)`.
    pub(super) profile_events: Vec<(bool, String, Option<serde_json::Value>)>,
    /// `document.open()` text collected for `document.close()`.
    pub(super) doc_buf: Option<String>,
    pub(super) idb: super::idb::IdbWorld,
    pub(super) paused_reqs: Vec<PausedReq>,
    origin: std::time::Instant,
    /// Virtual time skipped by waiting on a timer that was not yet due.
    pub(super) skew_ms: f64,
    /// How many times page code read a clock (`Date.now()`, `new Date()`, `Date()`, `performance.now()`), for
    /// collectors that need to tell a loop that waits for a deadline from one that computes.
    pub(super) clock_reads: u64,
    /// Layouts computed because page code read layout while it was out of date (a forced synchronous layout): how
    /// many, and the milliseconds they took on webfold's layout engine.
    pub(super) forced_layouts: u64,
    pub(super) forced_layout_ms: f64,
    /// The User Timing timeline: marks and measures in call order (see `perf_timeline.rs`).
    pub(super) user_timeline: Vec<super::perf_timeline::PerfEntry>,
    /// The page script the next `eval` parses as (set by `eval_script`, taken by that eval); 0 for none.
    pub(super) pending_script: u32,
    /// The classic scripts executing right now, innermost last: `document.currentScript` is the top. `None` is a script
    /// with no element (an event handler, a `javascript:` URL), which reads as `null`, as does an empty stack.
    pub(super) script_stack: Vec<Option<usize>>,
    /// The page's modules by key (see `modules.rs`), kept for the life of the document.
    pub(super) modules: std::collections::HashMap<String, Rc<super::modules::ModRec>>,
    /// How many inline module scripts have run, for their keys.
    pub(super) inline_modules: u32,
    /// Names of the scripts whose statements carry positions, indexed by tag minus `SCRIPT_TAG_BASE`.
    pub(super) script_names: Vec<String>,
    /// Rejected promises that had no handler when they were rejected, checked after the next microtask drain.
    pub(super) unhandled: Vec<V>,
    /// Trace lines still allowed in this document (a call trace is bounded).
    pub(super) trace_budget: u32,
    /// Function coverage, while a render has it on (see `coverage.rs`).
    pub(super) coverage: Option<super::coverage::Coverage>,
}

impl World {
    /// The statement-position tag of the script called `name` (registered on first use).
    pub(super) fn script_tag(&mut self, name: &str) -> u32 {
        let i = match self.script_names.iter().position(|n| n == name) {
            Some(i) => i,
            None => {
                self.script_names.push(name.to_string());
                self.script_names.len() - 1
            }
        };
        super::interp::SCRIPT_TAG_BASE + i as u32
    }

    pub(super) fn new() -> World {
        let global = Scope::new(None);
        global.is_fn.set(true);
        World {
            slot: Slot(std::cell::Cell::new(std::ptr::null_mut())),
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
            intrinsic_protos: Vec::new(),
            intrinsic_ctors: Vec::new(),
            observers: Vec::new(),
            mut_log: Vec::new(),
            scan_queued: false,
            dom_log: Vec::new(),
            sw_outbox: Vec::new(),
            lives: Vec::new(),
            live_notes: Vec::new(),
            profile: None,
            dbg: Default::default(),
            script_log: Vec::new(),
            profile_events: Vec::new(),
            doc_buf: None,
            idb: Default::default(),
            paused_reqs: Vec::new(),
            origin: std::time::Instant::now(),
            skew_ms: 0.0,
            clock_reads: 0,
            forced_layouts: 0,
            forced_layout_ms: 0.0,
            user_timeline: Vec::new(),
            pending_script: 0,
            script_stack: Vec::new(),
            modules: std::collections::HashMap::new(),
            inline_modules: 0,
            script_names: Vec::new(),
            unhandled: Vec::new(),
            trace_budget: 20_000,
            coverage: None,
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
        self.0
            .handles
            .retain(|_, h| h.group.as_deref() != Some(group));
    }

    pub(crate) fn global_names(&self) -> Vec<String> {
        self.0
            .global
            .snapshot()
            .iter()
            .map(|(k, _)| k.to_string())
            .collect()
    }

    pub(crate) fn push_dialog_answer(&mut self, kind: &str, accept: bool, text: Option<String>) {
        self.0.dialog_blocked = false;
        self.0.dialog_log.push(if kind == "prompt" {
            DialogAnswer::Prompt(if accept { text } else { None })
        } else {
            DialogAnswer::Confirm(accept)
        });
    }

    pub(crate) fn take_live_notes(&mut self) -> Vec<super::live::LiveNote> {
        std::mem::take(&mut self.0.live_notes)
    }

    pub(crate) fn take_script_log(&mut self) -> Vec<(String, bool)> {
        std::mem::take(&mut self.0.script_log)
    }

    pub(crate) fn take_profile_events(&mut self) -> Vec<(bool, String, Option<serde_json::Value>)> {
        std::mem::take(&mut self.0.profile_events)
    }

    pub(crate) fn take_dom_log(&mut self) -> Vec<DomEv> {
        std::mem::take(&mut self.0.dom_log)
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
                post: p
                    .req
                    .body
                    .as_ref()
                    .map(|b| String::from_utf8_lossy(b).into_owned()),
                resource_type: p.req.resource_type,
                response: p.response.as_ref().map(|r| (r.status, r.headers.clone())),
                auth: p.auth.then(|| {
                    p.response
                        .as_ref()
                        .map(|r| challenge_of(&r.headers))
                        .unwrap_or_default()
                }),
            });
        }
        out
    }

    /// Timers or microtasks are waiting.
    /// Timers or jobs are waiting and nothing holds them back (a dialog the client has yet to answer does).
    pub(crate) fn ticking(&self) -> bool {
        !self.0.dialog_blocked
            && (!self.0.timers.is_empty() || !self.0.jobs.is_empty() || !self.0.lives.is_empty())
    }

    pub(crate) fn has_work(&self) -> bool {
        !self.0.timers.is_empty() || !self.0.jobs.is_empty() || !self.0.lives.is_empty()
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
