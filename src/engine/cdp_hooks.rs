//! Hooks the CDP server needs from the page runtime: scripts that run before every document's
//! own scripts, collected script errors, dialog and binding requests raised by page code, and
//! DOM-event dispatch. Everything here is plain data in and out of `Engine`; the protocol
//! (event names, ids, sessions) lives in `src/cdp/`.

use super::*;
use crate::html_extract::algebra;
use crate::lift::ArgNode;

/// A `alert` / `confirm` / `prompt` call made by page code. The runtime is synchronous, so the
/// call returns immediately with the dismissed default (`undefined` / `false` / `null`); the
/// request is recorded so the protocol layer can announce and later acknowledge the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogRequest {
    /// `alert`, `confirm` or `prompt`.
    pub kind: String,
    pub message: String,
    pub default_prompt: String,
}

#[derive(Default)]
pub(super) struct PageHooks {
    init_scripts: Vec<String>,
    script_errors: Vec<String>,
    dialogs: Vec<DialogRequest>,
    /// `Runtime.bindingCalled` events not yet announced: `(name, payload)`.
    binding_calls: Vec<(String, String)>,
    /// The page's binding model (`MoliSpec.Binding.Page`): subscriptions, persisted records, the
    /// main world's binding slots, and the controller's sequence numbers and outstanding calls.
    binding: BindingModel,
    /// `window.<name> = value` / `globalThis.<name> = value` assignments.
    /// Page-set globals (`window.<name> = value`), each held as the binding protocol reads it.
    globals: std::collections::HashMap<String, JsVal>, // LOOP-EXEMPT: keyed lookup
    /// The element holding keyboard focus (`document.activeElement`), if any.
    focused: Option<usize>,
    /// `Network.setCacheDisabled`: navigations of this page bypass the HTTP cache.
    pub(crate) cache_disabled: bool,
    /// A navigation response the browser downloads, not yet taken by the CDP layer.
    pub(crate) download: Option<PendingDownload>,
    /// The `download` attribute of the link the next navigation of this page follows, set just
    /// before that fetch and cleared by it (`Engine::set_download_attr`).
    pub(crate) download_attr: Option<DownloadAttr>,
    /// Set while the page has no focus (neither system focus nor focus emulation). Element
    /// `focus` and `blur` are then not dispatched; `document.hasFocus()` is false.
    unfocused: bool,
    /// The event object of the event being dispatched, as `(field, value)` pairs.
    pub(crate) current_event: Option<Vec<(String, Value)>>,
    /// Headers (and user agent) the next document request carries.
    request_headers: Vec<(String, String)>,
    request_cookie: Option<String>,
    request_ua: Option<String>,
    /// `navigator.userAgent` override.
    ua_override: Option<String>,
    /// Body of the last document response, as received.
    response_body: String,
    /// The literal kind of each argument of the DOM call being dispatched (see `ARG_KINDS_MARK`).
    arg_kinds: String,
    /// The structure of each argument of the DOM call being dispatched (see `ARG_NODES_MARK`).
    arg_nodes: Vec<ArgNode>,
    /// The literal initializer of each local, by slot, with the token of the binding it describes
    /// (`lift::literal_local`). A record whose token is no longer the slot's is never used.
    local_literals: std::collections::HashMap<usize, (u64, ArgNode)>, // LOOP-EXEMPT: keyed lookup
    /// Emulated environment (viewport, media, locale, geolocation, ...).
    env: PageEnv,
}

/// What the page can observe about its environment, set by the CDP `Emulation` / `Browser`
/// domains. A zero `width`/`height` means the default 1920x1080 viewport.
#[derive(Clone, Debug, Default)]
pub struct PageEnv {
    pub width: i64,
    pub height: i64,
    pub device_scale_factor: f64,
    pub screen_width: i64,
    pub screen_height: i64,
    pub scroll_x: i64,
    pub scroll_y: i64,
    pub media: crate::css::MediaFeatures,
    pub locale: Option<String>,
    pub max_touch_points: i64,
    pub scripts_disabled: bool,
    /// `(latitude, longitude, accuracy)` served to `navigator.geolocation`.
    pub geolocation: Option<(f64, f64, f64)>,
    /// Whether the `geolocation` permission is granted to this page's origin.
    pub geolocation_allowed: bool,
    /// `(permission name, state)` for this page's origin: `granted` or `denied` (anything else is `prompt`).
    pub permissions: Vec<(String, String)>,
}

impl PageEnv {
    fn viewport(&self) -> (i64, i64) {
        if self.width > 0 && self.height > 0 {
            (self.width, self.height)
        } else {
            (1920, 1080)
        }
    }

    fn dpr(&self) -> f64 {
        if self.device_scale_factor > 0.0 {
            self.device_scale_factor
        } else {
            1.0
        }
    }
}

fn num_value(f: f64) -> Value {
    if f.fract() == 0.0 {
        Value::Num(f as i64)
    } else {
        Value::Str(f.to_string())
    }
}

/// Environment reads: `window.innerWidth`, `devicePixelRatio`, `screen.*`, `navigator.language`,
/// `window.matchMedia("...").matches`, scroll offsets.
pub(super) fn env_get(page: &Page, path: &str) -> Option<Value> {
    let env = &page.hooks.env;
    let (w, h) = env.viewport();
    let path = path.strip_prefix("window.").unwrap_or(path);
    Some(match path {
        "innerWidth" | "outerWidth" => Value::Num(w),
        "innerHeight" | "outerHeight" => Value::Num(h),
        "devicePixelRatio" => num_value(env.dpr()),
        "scrollX" | "pageXOffset" => Value::Num(env.scroll_x),
        "scrollY" | "pageYOffset" => Value::Num(env.scroll_y),
        "screen.width" => Value::Num(if env.screen_width > 0 {
            env.screen_width
        } else {
            w
        }),
        "screen.height" => Value::Num(if env.screen_height > 0 {
            env.screen_height
        } else {
            h
        }),
        "screen.availWidth" => Value::Num(if env.screen_width > 0 {
            env.screen_width
        } else {
            w
        }),
        "screen.availHeight" => Value::Num(if env.screen_height > 0 {
            env.screen_height
        } else {
            h
        }),
        "navigator.language" => Value::Str(env.locale.clone()?),
        "navigator.languages" => {
            let l = env.locale.clone()?;
            Value::Str(format!("[\"{l}\"]"))
        }
        "navigator.maxTouchPoints" => Value::Num(env.max_touch_points),
        p if p.starts_with("matchMedia(") => {
            let close = p.rfind(").")?;
            let query = p["matchMedia(".len()..close]
                .trim()
                .trim_matches(|c| c == '"' || c == '\'')
                .to_string();
            match &p[close + 2..] {
                "matches" => {
                    let mut m = env.media;
                    m.width = w.max(0) as u32;
                    m.height = h.max(0) as u32;
                    Value::Bool(crate::css::MediaQueryList::parse(&query).matches(&m))
                }
                "media" => Value::Str(query),
                _ => return None,
            }
        }
        _ => return None,
    })
}

/// `navigator.geolocation.getCurrentPosition(success, error)`: serve the emulated position when
/// the permission is granted, else call `error` with `PERMISSION_DENIED`.
pub(super) fn geolocation_call(page: &mut Page, args: &[&str]) -> Value {
    let env = page.hooks.env.clone();
    let (cb, event) = match (env.geolocation_allowed, env.geolocation) {
        (true, Some((lat, lon, acc))) => (
            args.first().copied(),
            vec![
                (
                    "coords".to_string(),
                    Value::Record(vec![
                        ("latitude".into(), num_value(lat)),
                        ("longitude".into(), num_value(lon)),
                        ("accuracy".into(), num_value(acc)),
                    ]),
                ),
                ("timestamp".to_string(), Value::Num(0)),
            ],
        ),
        (allowed, _) => (
            args.get(1).copied(),
            vec![
                ("code".to_string(), Value::Num(if allowed { 2 } else { 1 })),
                (
                    "message".to_string(),
                    Value::Str(
                        if allowed {
                            "Position unavailable"
                        } else {
                            "User denied Geolocation"
                        }
                        .to_string(),
                    ),
                ),
            ],
        ),
    };
    if let Some(cb) = cb.filter(|c| !c.is_empty()) {
        page.hooks.current_event = Some(event);
        let _ = run_event_script(page, cb);
        page.hooks.current_event = None;
    }
    Value::Null
}

impl PageHooks {
    /// Records the literal kinds and the structures of the DOM call about to be dispatched.
    pub(super) fn set_call_args(&mut self, kinds: &str, nodes: Vec<ArgNode>) {
        self.arg_kinds = kinds.to_string();
        self.arg_nodes = nodes;
    }

    /// Records the literal of the binding `token` of local `idx` (`None`: the local has none).
    pub(super) fn set_local_literal(&mut self, idx: usize, token: u64, node: Option<ArgNode>) {
        match node {
            Some(node) => {
                self.local_literals.insert(idx, (token, node));
            }
            None => {
                self.local_literals.remove(&idx);
            }
        }
    }

    /// The literal of local `idx` while `token` is its current binding.
    fn local_literal(&self, idx: usize, token: u64) -> Option<&ArgNode> {
        self.local_literals
            .get(&idx)
            .filter(|(t, _)| *t == token)
            .map(|(_, node)| node)
    }

    /// A new document starts with no page-set globals (init scripts and the document's own
    /// scripts set them again).
    pub(super) fn reset_document(&mut self) {
        self.globals.clear();
        self.focused = None;
        self.binding.new_document();
    }

    pub(super) fn request_headers(&self) -> &[(String, String)] {
        &self.request_headers
    }

    pub(super) fn request_cookie(&self) -> Option<&str> {
        self.request_cookie.as_deref()
    }

    pub(super) fn request_ua(&self) -> Option<&str> {
        self.request_ua.as_deref()
    }

    pub(super) fn ua_override(&self) -> Option<&str> {
        self.ua_override.as_deref()
    }

    pub(super) fn set_response_body(&mut self, body: &str) {
        self.response_body = body.to_string();
    }

    pub(super) fn scripts_disabled(&self) -> bool {
        self.env.scripts_disabled
    }

    /// `document.hasFocus()` of the page: false while the page is in the background.
    pub(super) fn has_focus(&self) -> bool {
        !self.unfocused
    }

    pub(super) fn current_event(&self) -> Option<&Vec<(String, Value)>> {
        self.current_event.as_ref()
    }

    /// The element that is the page's active element, if one was focused.
    pub(super) fn active_element(&self) -> Option<usize> {
        self.focused
    }
}

/// `window.x` / `globalThis.x` with `x` a plain identifier: the global's name.
fn global_name(path: &str) -> Option<&str> {
    let name = path
        .strip_prefix("window.")
        .or_else(|| path.strip_prefix("globalThis."))?;
    (!name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$'))
    .then_some(name)
}

/// Store a `window.<name> = value` assignment. The value is the right-hand side's structure
/// (`node`, as lift.rs recorded it), evaluated as the page computes it, so a string stays a string
/// and `null` stays distinct from `undefined`. Without a structure the text is the value.
/// `Ok(None)` when `path` is not a global.
pub(super) fn global_set(
    page: &mut Page,
    path: &str,
    value: &str,
    node: Option<&ArgNode>,
) -> Result<Option<Value>, String> {
    let Some(name) = global_name(path).map(str::to_string) else {
        return Ok(None);
    };
    let js = match node {
        Some(node) => eval_node(page, node)?,
        None => JsVal::Str(value.to_string()),
    };
    let v = global_value(&js);
    page.hooks.globals.insert(name, js);
    Ok(Some(v))
}

/// The value a page global reads as in ordinary code. `null` and `undefined` both read as unset,
/// and a function has no value an ordinary read can carry.
fn global_value(v: &JsVal) -> Value {
    match v {
        JsVal::Undefined | JsVal::Null | JsVal::Function => Value::Null,
        JsVal::Bool(b) => Value::Bool(*b),
        JsVal::Num(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => Value::Num(*n as i64),
        JsVal::Str(s) => Value::Str(s.clone()),
        other => Value::Str(to_text(other).unwrap_or_default()),
    }
}

/// Read back a `window.<name>` global set by page code or an init script.
pub(super) fn global_get(page: &Page, path: &str) -> Option<Value> {
    page.hooks.globals.get(global_name(path)?).map(global_value)
}

/// Record a dialog call raised by page code and return the dismissed default.
pub(super) fn record_dialog(page: &mut Page, kind: &str, args: &[&str]) -> Value {
    let message = args
        .first()
        .map(|s| resolve_str(page, s))
        .unwrap_or_default();
    let default_prompt = args
        .get(1)
        .map(|s| resolve_str(page, s))
        .unwrap_or_default();
    page.hooks.dialogs.push(DialogRequest {
        kind: kind.to_string(),
        message,
        default_prompt,
    });
    match kind {
        "confirm" => Value::Bool(false),
        _ => Value::Null,
    }
}

/// The binding Playwright routes every exposed function through (`Runtime.addBinding`).
const PLAYWRIGHT_BINDING: &str = "__playwright__binding__";

/// The `JsKind` codes of `MoliSpec.Binding` that the page's values map to.
const KIND_UNDEFINED: u8 = 0;
const KIND_NULL: u8 = 1;
const KIND_BOOL: u8 = 2;
const KIND_NUMBER: u8 = 3;
const KIND_NAN: u8 = 4;
const KIND_POS_INF: u8 = 5;
const KIND_NEG_INF: u8 = 6;
const KIND_NEG_ZERO: u8 = 7;
const KIND_STRING: u8 = 8;
const KIND_ARRAY: u8 = 11;
const KIND_OBJECT: u8 = 12;
const KIND_FUNCTION: u8 = 13;

type Json = serde_json::Value;

/// What the main world's global `n` holds, as far as bindings go (`MoliSpec.Binding.Slot`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Slot {
    #[default]
    Empty,
    /// A V8 binding function: calls notify the client while the name is subscribed.
    Cdp,
    /// A Playwright controller function: calls are sent to the carrier.
    Exposed,
}

impl Slot {
    fn code(self) -> u8 {
        match self {
            Slot::Empty => 0,
            Slot::Cdp => 1,
            Slot::Exposed => 2,
        }
    }
}

/// One name's state on the page (`MoliSpec.Binding.Page` at that name).
#[derive(Clone, Debug, Default)]
pub(super) struct NameState {
    /// `m_activeBindings` has the name: calls to its V8 function notify the client.
    sub: bool,
    /// `m_activeBindings[name]` holds the main context.
    in_main: bool,
    /// A persisted record of the name reaches the main world of every new document.
    keep: bool,
    /// What the main world's global holds.
    slot: Slot,
    /// The controller's `lastSeq` for an exposed name (0 at every expose and new document).
    seq: u64,
    /// The controller's outstanding calls of the name, by sequence number.
    pending: std::collections::BTreeSet<u64>,
}

/// The page's bindings by name. The transitions are those of `MoliSpec.Binding`; the decisions
/// that select them are the kernels of `proof/extract_algebra.rs`, called from the protocol layer
/// and from [`BindingModel::route`].
#[derive(Default)]
pub(super) struct BindingModel {
    names: std::collections::HashMap<String, NameState>, // LOOP-EXEMPT: keyed lookup
}

impl BindingModel {
    fn sub(&self, name: &str) -> bool {
        self.names.get(name).is_some_and(|r| r.sub)
    }

    fn slot(&self, name: &str) -> Slot {
        self.names.get(name).map_or(Slot::Empty, |r| r.slot)
    }

    /// `inMain name`: the main context already has the name active.
    pub(super) fn in_main(&self, name: &str) -> bool {
        self.names.get(name).is_some_and(|r| r.in_main)
    }

    /// `Runtime.addBinding` accepted (`MoliSpec.Binding.addBinding`).
    fn add(
        &mut self,
        name: &str,
        reaches_main: bool,
        other: bool,
        keeps_main: bool,
        install: bool,
    ) {
        let r = self.names.entry(name.to_string()).or_default();
        r.sub |= reaches_main || other;
        r.in_main |= reaches_main;
        r.keep |= keeps_main;
        if install {
            r.slot = Slot::Cdp;
        }
    }

    /// `Runtime.removeBinding`: the subscription and the persisted record go, the function stays.
    fn remove(&mut self, name: &str) {
        if let Some(r) = self.names.get_mut(name) {
            r.sub = false;
            r.in_main = false;
            r.keep = false;
        }
    }

    /// The controller's `addBinding(name)`: a fresh function and a fresh record.
    fn expose(&mut self, name: &str) {
        let r = self.names.entry(name.to_string()).or_default();
        r.slot = Slot::Exposed;
        r.seq = 0;
        r.pending.clear();
    }

    /// The controller's `removeBinding(name)`: `delete globalThis[name]` and its record. The
    /// agent's subscription and persisted records are not the controller's to touch.
    fn unexpose(&mut self, name: &str) {
        let r = self.names.entry(name.to_string()).or_default();
        r.slot = Slot::Empty;
        r.pending.clear();
    }

    /// An exposed call: the next sequence number, outstanding until delivered.
    fn call(&mut self, name: &str) -> u64 {
        let r = self.names.entry(name.to_string()).or_default();
        r.seq += 1;
        r.pending.insert(r.seq);
        r.seq
    }

    /// The controller's `deliverBindingResult`: settles an outstanding call exactly once.
    fn deliver(&mut self, name: &str, seq: u64) -> bool {
        self.names
            .get_mut(name)
            .is_some_and(|r| r.pending.remove(&seq))
    }

    /// A new document (`MoliSpec.Binding.newDocument`): persisted records become V8 functions
    /// again; controller functions, their sequence numbers and outstanding calls are gone.
    fn new_document(&mut self) {
        for r in self.names.values_mut() {
            r.sub = r.sub || r.keep;
            r.in_main = r.keep;
            r.slot = if r.keep { Slot::Cdp } else { Slot::Empty };
            r.seq = 0;
            r.pending.clear();
        }
    }

    /// Where a call to `name` goes, by the kernel `binding_call_route` (0 = not a binding).
    fn route(&self, name: &str, argc: usize, first_is_string: bool) -> u8 {
        algebra::binding_call_route(
            self.slot(name).code(),
            u32::try_from(argc).unwrap_or(u32::MAX),
            first_is_string,
            self.sub(name),
            self.slot(PLAYWRIGHT_BINDING).code(),
            self.sub(PLAYWRIGHT_BINDING),
        )
    }
}

/// The binding name a call path names: `n`, `window.n` or `globalThis.n`.
fn binding_name(path: &str) -> &str {
    path.strip_prefix("window.")
        .or_else(|| path.strip_prefix("globalThis."))
        .unwrap_or(path)
}

/// Whether `typeof <path>` is `"function"` for a binding (the route is not `notBinding`).
pub(super) fn binding_is_function(page: &Page, path: &str) -> bool {
    page.hooks.binding.route(binding_name(path), 0, false) != 0
}

/// `globalThis['__playwright__binding__controller__'].<method>(<argument>)`, the call Playwright
/// evaluates to expose (`addBinding`), drop (`removeBinding`) or answer (`deliverBindingResult`)
/// a function. The lifted engine cannot run Playwright's controller bundle, so the call is read
/// here instead. Returns the method and the argument text.
fn controller_call(js: &str) -> Option<(&str, &str)> {
    // Playwright sends the call as an IIFE (init scripts) or as a braced block (cleanup).
    let s = js.trim().trim_end_matches(';').trim();
    let s = if let Some(inner) = s.strip_prefix("(() => {") {
        inner.strip_suffix("})()")?
    } else if let Some(inner) = s.strip_prefix('{') {
        inner.strip_suffix('}')?
    } else {
        s
    };
    let s = s.trim().trim_end_matches(';').trim();
    let rest = s.strip_prefix("globalThis['__playwright__binding__controller__'].")?;
    let (method, arg) = rest.split_once('(')?;
    let arg = arg.strip_suffix(')')?.trim();
    matches!(
        method,
        "addBinding" | "removeBinding" | "deliverBindingResult"
    )
    .then_some((method, arg))
}

/// `"name"`, or `"name", needsHandle` (Playwright 1.5x passes the flag).
fn parse_binding_args(arg: &str) -> Option<(String, bool)> {
    if let Ok(name) = serde_json::from_str::<String>(arg) {
        return Some((name, false));
    }
    let (name, flag) = arg.rsplit_once(',')?;
    let name: String = serde_json::from_str(name.trim()).ok()?;
    match flag.trim() {
        "false" => Some((name, false)),
        "true" => Some((name, true)),
        _ => None,
    }
}

/// `deliverBindingResult({name, seq, ...})`: settles the outstanding call once.
fn deliver_result(page: &mut Page, name: &str, seq: u64) -> Result<Value, String> {
    if page.hooks.binding.deliver(name, seq) {
        Ok(Value::Null)
    } else {
        Err(format!(
            "TypeError: no outstanding binding call {name} #{seq}"
        ))
    }
}

/// Run a Playwright binding-controller call, if `js` is one. `addBinding` makes `<name>` an
/// exposed page function, `removeBinding` drops it, and `deliverBindingResult` settles one of its
/// calls.
pub(super) fn playwright_controller_call(
    page: &mut Page,
    js: &str,
) -> Option<Result<Value, String>> {
    let (method, arg) = controller_call(js)?;
    Some(match method {
        "addBinding" => match parse_binding_args(arg) {
            Some((name, _)) if name == PLAYWRIGHT_BINDING => Err(format!(
                "{PLAYWRIGHT_BINDING} cannot be exposed: every exposed call would call itself"
            )),
            Some((_, true)) => Err("addBinding with needsHandle is not supported".to_string()),
            Some((name, false)) => {
                page.hooks.binding.expose(&name);
                Ok(Value::Null)
            }
            None => Err("addBinding expects a name".to_string()),
        },
        "removeBinding" => match parse_binding_args(arg) {
            Some((name, _)) => {
                page.hooks.binding.unexpose(&name);
                Ok(Value::Null)
            }
            None => Err("removeBinding expects a name".to_string()),
        },
        _ => match serde_json::from_str::<Json>(arg) {
            Ok(v) => match (v["name"].as_str(), v["seq"].as_u64()) {
                (Some(name), Some(seq)) => {
                    let name = name.to_string();
                    deliver_result(page, &name, seq)
                }
                _ => Err("deliverBindingResult expects {name, seq}".to_string()),
            },
            Err(_) => Err("deliverBindingResult expects {name, seq}".to_string()),
        },
    })
}

/// A value of the page as the binding protocol sees it: its `MoliSpec.Binding.JsKind` and the
/// payload its wire form needs.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum JsVal {
    Undefined,
    Null,
    Bool(bool),
    /// A finite number other than -0.
    Num(f64),
    NaN,
    PosInf,
    NegInf,
    NegZero,
    Str(String),
    Function,
    Object(Vec<(String, JsVal)>),
    Array(Vec<JsVal>),
}

/// The `JsKind` code of a value (`MoliSpec.Binding.JsKind`).
fn kind_code(v: &JsVal) -> u8 {
    match v {
        JsVal::Undefined => KIND_UNDEFINED,
        JsVal::Null => KIND_NULL,
        JsVal::Bool(_) => KIND_BOOL,
        JsVal::Num(_) => KIND_NUMBER,
        JsVal::NaN => KIND_NAN,
        JsVal::PosInf => KIND_POS_INF,
        JsVal::NegInf => KIND_NEG_INF,
        JsVal::NegZero => KIND_NEG_ZERO,
        JsVal::Str(_) => KIND_STRING,
        JsVal::Function => KIND_FUNCTION,
        JsVal::Object(_) => KIND_OBJECT,
        JsVal::Array(_) => KIND_ARRAY,
    }
}

/// A JavaScript number, in the kind its value falls under.
fn number(f: f64) -> JsVal {
    if f.is_nan() {
        JsVal::NaN
    } else if f.is_infinite() {
        if f > 0.0 {
            JsVal::PosInf
        } else {
            JsVal::NegInf
        }
    } else if f == 0.0 && f.is_sign_negative() {
        JsVal::NegZero
    } else {
        JsVal::Num(f)
    }
}

/// The number a number literal's text names (`lift.rs` `ArgNode::Num`).
fn number_text(text: &str) -> JsVal {
    match text {
        "NaN" => JsVal::NaN,
        "Infinity" => JsVal::PosInf,
        "-Infinity" => JsVal::NegInf,
        _ => text.parse::<f64>().map_or(JsVal::NaN, number),
    }
}

/// The value a page global or a bound local holds, as the binding protocol reads it.
fn from_value(v: &Value) -> JsVal {
    match v {
        Value::Num(n) => number(*n as f64),
        Value::Bool(b) => JsVal::Bool(*b),
        Value::Str(s) => JsVal::Str(s.clone()),
        Value::Closure { .. } => JsVal::Function,
        Value::Record(fields) => JsVal::Object(
            fields
                .iter()
                .map(|(k, item)| (k.clone(), from_value(item)))
                .collect(),
        ),
        Value::List(items) => JsVal::Array(items.iter().map(from_value).collect()),
        Value::Null | Value::Term(_) => JsVal::Undefined,
    }
}

/// `ToString` of a value, for a string concatenation.
fn to_text(v: &JsVal) -> Result<String, String> {
    Ok(match v {
        JsVal::Undefined => "undefined".to_string(),
        JsVal::Null => "null".to_string(),
        JsVal::Bool(b) => b.to_string(),
        JsVal::Num(n) => n.to_string(),
        JsVal::NaN => "NaN".to_string(),
        JsVal::PosInf => "Infinity".to_string(),
        JsVal::NegInf => "-Infinity".to_string(),
        JsVal::NegZero => "0".to_string(),
        JsVal::Str(s) => s.clone(),
        JsVal::Object(_) => "[object Object]".to_string(),
        JsVal::Array(items) => items
            .iter()
            .map(|item| match item {
                JsVal::Undefined | JsVal::Null => Ok(String::new()),
                other => to_text(other),
            })
            .collect::<Result<Vec<_>, String>>()?
            .join(","),
        JsVal::Function => {
            return Err("TypeError: a function cannot be a binding argument's operand".to_string())
        }
    })
}

/// `ToNumber` of a value that is not a string, object or array (see [`add`]).
fn to_number(v: &JsVal) -> f64 {
    match v {
        JsVal::Undefined => f64::NAN,
        JsVal::Null => 0.0,
        JsVal::Bool(b) => f64::from(u8::from(*b)),
        JsVal::Num(n) => *n,
        JsVal::PosInf => f64::INFINITY,
        JsVal::NegInf => f64::NEG_INFINITY,
        JsVal::NegZero => -0.0,
        _ => f64::NAN,
    }
}

/// `a + b`: a string concatenation when either side is a string, an object or an array, numeric
/// addition otherwise.
fn add(a: JsVal, b: JsVal) -> Result<JsVal, String> {
    let stringy = |v: &JsVal| matches!(v, JsVal::Str(_) | JsVal::Object(_) | JsVal::Array(_));
    if stringy(&a) || stringy(&b) {
        return Ok(JsVal::Str(format!("{}{}", to_text(&a)?, to_text(&b)?)));
    }
    Ok(number(to_number(&a) + to_number(&b)))
}

/// The value of a bound `local:N[.field]` reference.
fn local_value(page: &Page, path: &str) -> Option<Value> {
    let rest = path.strip_prefix("local:")?;
    let split = rest.find(['.', '[']).unwrap_or(rest.len());
    let local = page
        .system
        .get_local(rest[..split].parse::<usize>().ok()?)?;
    Some(resolve_accessor(local, &rest[split..]))
}

/// The thrown message of an argument the page cannot read (never a silent `undefined`).
const CANNOT_EVALUATE: &str = "TypeError: an argument of this call cannot be evaluated";

/// The value a call argument's text names: a string literal, a bound local, a literal, a page
/// global, or any other name or member path, read as the page's ordinary read reads it (the
/// DOM, the location, the navigator, the window). An unset read is `undefined`.
fn classify_text(page: &mut Page, raw: &str) -> Result<JsVal, String> {
    let text = raw.trim();
    if text.starts_with('"') || text.starts_with('\'') {
        return Ok(JsVal::Str(resolve_str(page, text)));
    }
    if text.starts_with("local:") {
        return Ok(local_value(page, text).map_or(JsVal::Undefined, |v| from_value(&v)));
    }
    match text {
        "undefined" => return Ok(JsVal::Undefined),
        "null" => return Ok(JsVal::Null),
        "true" => return Ok(JsVal::Bool(true)),
        "false" => return Ok(JsVal::Bool(false)),
        "NaN" => return Ok(JsVal::NaN),
        "Infinity" => return Ok(JsVal::PosInf),
        "-Infinity" => return Ok(JsVal::NegInf),
        "-0" => return Ok(JsVal::NegZero),
        _ => {}
    }
    let numeric = text.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'));
    if numeric {
        if let Ok(n) = text.parse::<f64>() {
            return Ok(number(n));
        }
    }
    if let Some(name) = global_name(text) {
        if let Some(v) = page.hooks.globals.get(name) {
            return Ok(v.clone());
        }
    }
    dom_get(page, text)
        .map(|v| from_value(&v))
        .map_err(|_| CANNOT_EVALUATE.to_string())
}

/// An argument without a structure: its text, read by its literal kind (`lift.rs` `literal_kind`).
/// A refused argument (`r`) is never routed, so it reads as `undefined`.
fn classify_plain(page: &mut Page, raw: &str, letter: char) -> Result<JsVal, String> {
    match letter {
        's' => Ok(JsVal::Str(raw.to_string())),
        'u' | 'r' => Ok(JsVal::Undefined),
        'z' => Ok(JsVal::Null),
        _ => classify_text(page, raw),
    }
}

/// The literal a plain `local:N` text names, while that binding of `N` is current.
fn literal_of_local(page: &Page, text: &str) -> Option<ArgNode> {
    let idx = crate::lift::plain_local(text)?;
    page.hooks
        .local_literal(idx, page.system.local_token(idx))
        .cloned()
}

/// The value of an argument's structure (`lift.rs` `ArgNode`), evaluated as the page would.
fn eval_node(page: &mut Page, node: &ArgNode) -> Result<JsVal, String> {
    Ok(match node {
        ArgNode::Str(s) => JsVal::Str(s.clone()),
        ArgNode::Num(text) => number_text(text),
        ArgNode::Bool(b) => JsVal::Bool(*b),
        ArgNode::Null => JsVal::Null,
        ArgNode::Undefined => JsVal::Undefined,
        ArgNode::Function => JsVal::Function,
        ArgNode::Text(text) => match literal_of_local(page, text) {
            Some(node) => eval_node(page, &node)?,
            None => classify_text(page, text)?,
        },
        ArgNode::Add(a, b) => add(eval_node(page, a)?, eval_node(page, b)?)?,
        ArgNode::Object(entries) => JsVal::Object(
            entries
                .iter()
                .map(|(k, v)| Ok((k.clone(), eval_node(page, v)?)))
                .collect::<Result<Vec<_>, String>>()?,
        ),
        ArgNode::Array(items) => JsVal::Array(
            items
                .iter()
                .map(|item| eval_node(page, item))
                .collect::<Result<Vec<_>, String>>()?,
        ),
    })
}

/// Playwright's `serializeAsCallArgument` of one value, in the form the kernel `binding_arg_form`
/// names. Arrays and objects take their ids in visiting order from `last_id`, as Playwright's
/// serializer does (an id is taken before the members are visited).
fn serialize(v: &JsVal, last_id: &mut u64) -> Json {
    match algebra::binding_arg_form(kind_code(v)) {
        0 => Json::String(match v {
            JsVal::Str(s) => s.clone(),
            _ => String::new(),
        }),
        1 => match v {
            // A whole number is sent as an integer, as Playwright's JSON.stringify does.
            JsVal::Num(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => Json::from(*n as i64),
            JsVal::Num(n) => serde_json::Number::from_f64(*n).map_or(Json::Null, Json::Number),
            _ => Json::Null,
        },
        2 => Json::Bool(matches!(v, JsVal::Bool(true))),
        3 => serde_json::json!({"v": "undefined"}),
        4 => serde_json::json!({"v": "null"}),
        5 => serde_json::json!({"v": "NaN"}),
        6 => serde_json::json!({"v": "Infinity"}),
        7 => serde_json::json!({"v": "-Infinity"}),
        8 => serde_json::json!({"v": "-0"}),
        10 => {
            *last_id += 1;
            let id = *last_id;
            let items = match v {
                JsVal::Array(items) => items.as_slice(),
                _ => &[],
            };
            let a: Vec<Json> = items.iter().map(|item| serialize(item, last_id)).collect();
            serde_json::json!({"a": a, "id": id})
        }
        11 => {
            *last_id += 1;
            let id = *last_id;
            let fields = match v {
                JsVal::Object(fields) => fields.as_slice(),
                _ => &[],
            };
            let o: Vec<Json> = fields
                .iter()
                .map(|(key, item)| serde_json::json!({"k": key, "v": serialize(item, last_id)}))
                .collect();
            serde_json::json!({"o": o, "id": id})
        }
        // A bigint is never a page value here, and a function is not serialized (`null`).
        _ => Json::Null,
    }
}

/// A call to a binding name made by page code, routed by the kernel (`MoliSpec.Binding.route`).
/// `Some` is the call's outcome (a thrown message is an `Err`); `None` hands the call back to the
/// engine's ordinary call path. A V8 binding notifies with its one string argument. An exposed
/// function is numbered per name and sent to the carrier as Playwright's wire message
/// `{name, seq, serializedArgs}`; the call stays outstanding until delivered, even when the
/// carrier is missing and the call throws.
pub(super) fn record_binding_call(
    page: &mut Page,
    path: &str,
    args: &[&str],
) -> Option<Result<Value, String>> {
    let name = binding_name(path).to_string();
    // Not a binding: the ordinary call path (`route` is 0 exactly when the name has no slot).
    if page.hooks.binding.route(&name, 0, false) == 0 {
        return None;
    }
    let letters = page.hooks.arg_kinds.clone();
    let nodes = page.hooks.arg_nodes.clone();
    let values: Result<Vec<JsVal>, String> = args
        .iter()
        .enumerate()
        .map(|(i, a)| match nodes.get(i) {
            Some(node) => eval_node(page, node),
            None => classify_plain(page, a, letters.chars().nth(i).unwrap_or('x')),
        })
        .collect();
    let values = match values {
        Ok(values) => values,
        Err(e) => return Some(Err(e)),
    };
    route_binding_call(page, name, values)
}

/// Route a call to a binding `name` whose arguments are already evaluated.
fn route_binding_call(
    page: &mut Page,
    name: String,
    values: Vec<JsVal>,
) -> Option<Result<Value, String>> {
    let first_is_string = matches!(values.first(), Some(JsVal::Str(_)));
    match page
        .hooks
        .binding
        .route(&name, values.len(), first_is_string)
    {
        1 => {
            let payload = match values.into_iter().next() {
                Some(JsVal::Str(s)) => s,
                _ => String::new(),
            };
            page.hooks.binding_calls.push((name, payload));
            Some(Ok(Value::Null))
        }
        2 => Some(Ok(Value::Null)),
        3 => Some(Err(
            "Invalid arguments: should be exactly one string.".to_string()
        )),
        4 => {
            // Each argument is serialized with its own id counter, as Playwright does.
            let serialized: Vec<Json> = values.iter().map(|v| serialize(v, &mut 0)).collect();
            let seq = page.hooks.binding.call(&name);
            let payload = serde_json::json!({
                "name": name,
                "seq": seq,
                "serializedArgs": serialized,
            })
            .to_string();
            page.hooks
                .binding_calls
                .push((PLAYWRIGHT_BINDING.to_string(), payload));
            Some(Ok(Value::Null))
        }
        5 => {
            page.hooks.binding.call(&name);
            Some(Ok(Value::Null))
        }
        6 => {
            page.hooks.binding.call(&name);
            Some(Err(format!(
                "TypeError: {PLAYWRIGHT_BINDING} is not a function"
            )))
        }
        _ => None,
    }
}

impl Engine {
    /// Replace the scripts that run before each document's own scripts (document order).
    pub fn set_init_scripts(&mut self, page_id: u64, scripts: Vec<String>) -> Result<(), String> {
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        page.hooks.init_scripts = scripts;
        Ok(())
    }

    /// Run the page's init scripts now, in order. A failing script is recorded in the script
    /// error list and does not stop the next one.
    pub fn run_init_scripts(&mut self, page_id: u64) -> Result<(), String> {
        if self
            .pages
            .get(&page_id)
            .is_some_and(|p| p.hooks.scripts_disabled())
        {
            return Ok(());
        }
        let scripts = self
            .pages
            .get(&page_id)
            .ok_or("page not found")?
            .hooks
            .init_scripts
            .clone();
        for script in &scripts {
            if let Err(e) = self.evaluate_once(page_id, script) {
                self.note_script_error(page_id, e);
            }
        }
        Ok(())
    }

    pub(crate) fn report_script_error(&mut self, page_id: u64, error: String) {
        if std::env::var_os("WEBFOLD_DEBUG_JS").is_some() {
            eprintln!("[page {page_id}] {error}");
        }
        self.note_script_error(page_id, error);
    }

    pub(super) fn note_script_error(&mut self, page_id: u64, error: String) {
        if let Some(page) = self.pages.get_mut(&page_id) {
            page.hooks.script_errors.push(error);
        }
    }

    /// Drain the uncaught script errors recorded since the last call.
    pub fn take_script_errors(&mut self, page_id: u64) -> Vec<String> {
        self.pages
            .get_mut(&page_id)
            .map(|p| std::mem::take(&mut p.hooks.script_errors))
            .unwrap_or_default()
    }

    /// The page's script world, lent to one interpreter run.
    pub(crate) fn take_world(&mut self, page_id: u64) -> Option<crate::cdp::WorldBox> {
        self.pages.get_mut(&page_id)?.world.take()
    }

    /// A dialog was answered while no event dispatch waited on it: keep the answer for the call that raised it.
    pub(crate) fn record_dialog_answer(
        &mut self,
        page_id: u64,
        kind: &str,
        accept: bool,
        text: Option<String>,
    ) {
        if let Some(w) = self.pages.get_mut(&page_id).and_then(|p| p.world.as_mut()) {
            w.push_dialog_answer(kind, accept, text);
        }
    }

    /// Whether `name` is a binding of the page's main world (`typeof name === "function"`).
    pub(crate) fn page_has_binding(&self, page_id: u64, name: &str) -> bool {
        self.pages
            .get(&page_id)
            .is_some_and(|p| p.hooks.binding.route(name, 0, false) != 0)
    }

    /// A call to the binding `name` made by interpreted page code. `None`: not a binding.
    pub(crate) fn call_page_binding(
        &mut self,
        page_id: u64,
        name: &str,
        values: Vec<JsVal>,
    ) -> Option<Result<(), String>> {
        let page = self.pages.get_mut(&page_id)?;
        route_binding_call(page, name.to_string(), values).map(|r| r.map(|_| ()))
    }

    /// The emulated environment of a page (locale, touch points, geolocation, script switch).
    pub(crate) fn page_env(&self, page_id: u64) -> Option<PageEnv> {
        self.pages.get(&page_id).map(|p| p.hooks.env.clone())
    }

    /// What `navigator.permissions.query` answers for `name` on the page.
    pub(crate) fn page_permission(&self, page_id: u64, name: &str) -> &'static str {
        let state = self.pages.get(&page_id).and_then(|p| {
            p.hooks
                .env
                .permissions
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, s)| s.as_str())
        });
        match state {
            Some("granted") => "granted",
            Some("denied") => "denied",
            _ => "prompt",
        }
    }

    fn sw_partition(&self, page_id: u64) -> String {
        self.pages
            .get(&page_id)
            .map(|p| p.partition.clone())
            .unwrap_or_default()
    }

    /// The registration whose scope holds `url`, for the page's browser context: `(scope, script, page is controlled)`.
    pub(crate) fn sw_info(&self, page_id: u64, url: &str) -> Option<(String, String, bool)> {
        let part = self.sw_partition(page_id);
        self.sw_regs
            .iter()
            .filter(|r| r.partition == part && r.active && url.starts_with(&r.scope))
            .max_by_key(|r| r.scope.len())
            .map(|r| {
                (
                    r.scope.clone(),
                    r.script.clone(),
                    !r.pending.contains(&page_id),
                )
            })
    }

    /// A worker registered by `page_id`: it replaces an earlier registration of the same scope.
    pub(crate) fn sw_install(&mut self, mut reg: crate::cdp::SwReg, page_id: u64) {
        self.sw_dirty = true;
        reg.partition = self.sw_partition(page_id);
        self.sw_regs
            .retain(|r| !(r.partition == reg.partition && r.scope == reg.scope));
        self.sw_regs.push(reg);
    }

    pub(crate) fn sw_remove(&mut self, page_id: u64, scope: &str) -> bool {
        let part = self.sw_partition(page_id);
        self.sw_dirty = true;
        let before = self.sw_regs.len();
        self.sw_regs
            .retain(|r| !(r.partition == part && r.scope == scope));
        self.sw_regs.len() != before
    }

    pub(crate) fn sw_bypassed(&self, page_id: u64) -> bool {
        self.sw_bypass.contains(&page_id)
    }

    pub(crate) fn set_sw_bypass(&mut self, page_id: u64, on: bool) {
        if on {
            self.sw_bypass.insert(page_id);
        } else {
            self.sw_bypass.remove(&page_id);
        }
    }

    /// The registration (by index) whose worker answers requests of a controlled page.
    pub(crate) fn sw_controlling(
        &self,
        page_id: u64,
        page_url: &str,
        request_url: &str,
    ) -> Option<usize> {
        let part = self.sw_partition(page_id);
        self.sw_regs.iter().position(|r| {
            r.partition == part
                && r.active
                && page_url.starts_with(&r.scope)
                && !r.pending.contains(&page_id)
                && request_url != r.script
        })
    }

    pub(crate) fn take_sw_dirty(&mut self) -> bool {
        std::mem::take(&mut self.sw_dirty)
    }

    pub(crate) fn sw_is_dormant(&self, idx: usize) -> bool {
        self.sw_regs
            .get(idx)
            .is_some_and(|r| r.dormant && r.world.is_none())
    }

    pub(crate) fn sw_script_of(&self, idx: usize) -> Option<(String, String)> {
        self.sw_regs
            .get(idx)
            .map(|r| (r.scope.clone(), r.script.clone()))
    }

    /// A dormant worker's script has run again: it is live.
    pub(crate) fn sw_started(&mut self, idx: usize, world: crate::cdp::WorldBox) {
        if let Some(r) = self.sw_regs.get_mut(idx) {
            r.world = Some(world);
            r.dormant = false;
        }
    }

    /// Stop the worker: its world is dropped, the registration stays and starts again when needed.
    pub(crate) fn sw_stop(&mut self, idx: usize) {
        if let Some(r) = self.sw_regs.get_mut(idx) {
            r.world = None;
            r.dormant = true;
        }
    }

    /// `(registrationId, scope, script, running)` of the registrations of the page's browser context.
    pub(crate) fn sw_list(&self, page_id: u64) -> Vec<(String, String, String, bool)> {
        let part = self.sw_partition(page_id);
        self.sw_regs
            .iter()
            .filter(|r| r.partition == part)
            .map(|r| {
                (
                    crate::cdp::sw_registration_id(&r.scope),
                    r.scope.clone(),
                    r.script.clone(),
                    r.world.is_some(),
                )
            })
            .collect()
    }

    /// The index of the registration with this `registrationId` in the page's context.
    pub(crate) fn sw_by_id(&self, page_id: u64, id: &str) -> Option<usize> {
        let part = self.sw_partition(page_id);
        self.sw_regs
            .iter()
            .position(|r| r.partition == part && crate::cdp::sw_registration_id(&r.scope) == id)
    }

    /// The worker registrations the profile keeps: `(scope, script)` of the default context's.
    pub fn service_worker_snapshot(&self) -> Vec<(String, String)> {
        self.sw_regs
            .iter()
            .filter(|r| r.partition.is_empty() || r.partition == "default")
            .map(|r| (r.scope.clone(), r.script.clone()))
            .collect()
    }

    /// Registrations from a profile: known, not running.
    pub fn seed_service_workers(&mut self, list: Vec<(String, String)>) {
        for (scope, script) in list {
            if !self
                .sw_regs
                .iter()
                .any(|r| r.scope == scope && (r.partition.is_empty() || r.partition == "default"))
            {
                self.sw_regs.push(crate::cdp::SwReg {
                    partition: String::new(),
                    scope,
                    script,
                    world: None,
                    active: true,
                    pending: Vec::new(),
                    dormant: true,
                });
            }
        }
    }

    pub(crate) fn sw_take_world(&mut self, idx: usize) -> Option<crate::cdp::WorldBox> {
        self.sw_regs.get_mut(idx)?.world.take()
    }

    pub(crate) fn sw_put_world(&mut self, idx: usize, world: crate::cdp::WorldBox) {
        if let Some(r) = self.sw_regs.get_mut(idx) {
            r.world = Some(world);
        }
    }

    /// What the page's open `WebSocket`s and `EventSource`s did since the last call.
    pub(crate) fn take_live_notes(&mut self, page_id: u64) -> Vec<crate::cdp::LiveNote> {
        self.pages
            .get_mut(&page_id)
            .and_then(|p| p.world.as_mut())
            .map(|w| w.take_live_notes())
            .unwrap_or_default()
    }

    /// Source the page compiled at run time since the last call, and whether it parsed.
    pub(crate) fn take_script_log(&mut self, page_id: u64) -> Vec<(String, bool)> {
        self.pages
            .get_mut(&page_id)
            .and_then(|p| p.world.as_mut())
            .map(|w| w.take_script_log())
            .unwrap_or_default()
    }

    /// The `console.profile` calls the page made since the last call.
    pub(crate) fn take_profile_events(
        &mut self,
        page_id: u64,
    ) -> Vec<(bool, String, Option<serde_json::Value>)> {
        self.pages
            .get_mut(&page_id)
            .and_then(|p| p.world.as_mut())
            .map(|w| w.take_profile_events())
            .unwrap_or_default()
    }

    /// `Page.setBypassCSP`.
    pub(crate) fn set_bypass_csp(&mut self, page_id: u64, on: bool) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            p.bypass_csp = on;
        }
    }

    /// Whether the page's policy lets an inline script with `nonce` run (a refusal is kept for the client to see).
    pub(crate) fn csp_allows_inline_script(
        &mut self,
        page_id: u64,
        nonce: Option<&str>,
        body: &str,
    ) -> bool {
        let Some(p) = self.pages.get_mut(&page_id) else {
            return true;
        };
        if p.bypass_csp || p.csp.is_empty() {
            return true;
        }
        match crate::csp::check_inline(
            &p.csp,
            crate::csp::Kind::Element,
            &crate::csp::Inline { nonce, body },
        ) {
            Some(v) => {
                p.csp_violations.push(v);
                false
            }
            None => true,
        }
    }

    /// Whether the page's policy lets the script at `url` load (a refusal is kept for the client to see).
    pub(crate) fn csp_allows_external_script(
        &mut self,
        page_id: u64,
        url: &str,
        nonce: Option<&str>,
    ) -> bool {
        let Some(p) = self.pages.get_mut(&page_id) else {
            return true;
        };
        if p.bypass_csp || p.csp.is_empty() {
            return true;
        }
        match crate::csp::check_external(&p.csp, url, &p.url, nonce) {
            Some(v) => {
                p.csp_violations.push(v);
                false
            }
            None => true,
        }
    }

    /// Whether the page's policy lets the style sheet at `url` load (a refusal is kept for the client to see).
    pub(crate) fn csp_allows_external_style(&mut self, page_id: u64, url: &str) -> bool {
        let Some(p) = self.pages.get_mut(&page_id) else {
            return true;
        };
        if p.bypass_csp || p.csp.is_empty() {
            return true;
        }
        match crate::csp::check_style(&p.csp, url, &p.url) {
            Some(v) => {
                p.csp_violations.push(v);
                false
            }
            None => true,
        }
    }

    /// What the page's policy refused since the last call.
    pub(crate) fn take_csp_violations(&mut self, page_id: u64) -> Vec<crate::csp::Violation> {
        self.pages
            .get_mut(&page_id)
            .map(|p| std::mem::take(&mut p.csp_violations))
            .unwrap_or_default()
    }

    /// The DOM edits the page's interpreter made since the last call.
    pub(crate) fn take_dom_log(&mut self, page_id: u64) -> Vec<crate::cdp::DomEv> {
        self.pages
            .get_mut(&page_id)
            .and_then(|p| p.world.as_mut())
            .map(|w| w.take_dom_log())
            .unwrap_or_default()
    }

    /// The `console.*` calls the page's interpreter made since the last call.
    pub(crate) fn take_console_calls(
        &mut self,
        page_id: u64,
    ) -> Vec<(String, Vec<crate::cdp::Js>)> {
        self.pages
            .get_mut(&page_id)
            .and_then(|p| p.world.as_mut())
            .map(|w| w.take_console_calls())
            .unwrap_or_default()
    }

    /// Does the page still hold a request for the client?
    pub(crate) fn has_paused_requests(&mut self, page_id: u64) -> bool {
        self.pages
            .get_mut(&page_id)
            .and_then(|p| p.world.as_mut())
            .is_some_and(|w| w.has_paused())
    }

    /// Page requests newly held for `Fetch.requestPaused`.
    pub(crate) fn new_pauses(&mut self, page_id: u64) -> Vec<crate::cdp::PauseInfo> {
        self.pages
            .get_mut(&page_id)
            .and_then(|p| p.world.as_mut())
            .map(|w| w.new_pauses())
            .unwrap_or_default()
    }

    pub(crate) fn put_world(&mut self, page_id: u64, world: crate::cdp::WorldBox) {
        if let Some(page) = self.pages.get_mut(&page_id) {
            page.world = Some(world);
        }
    }

    /// Scripts of the freshly installed document that the interpreter has yet to run.
    pub(crate) fn take_pending_scripts(&mut self, page_id: u64) -> Vec<String> {
        self.pages
            .get_mut(&page_id)
            .map(|p| std::mem::take(&mut p.pending_scripts))
            .unwrap_or_default()
    }

    /// The `<script>` elements of the scripts `take_pending_scripts` returned, in the same order.
    pub(crate) fn take_pending_script_elems(&mut self, page_id: u64) -> Vec<Option<usize>> {
        self.pages
            .get_mut(&page_id)
            .map(|p| std::mem::take(&mut p.pending_script_elems))
            .unwrap_or_default()
    }

    /// How each of the scripts `take_pending_scripts` returned runs, in the same order.
    pub(crate) fn take_pending_script_kinds(
        &mut self,
        page_id: u64,
    ) -> Vec<crate::engine::ScriptKind> {
        self.pages
            .get_mut(&page_id)
            .map(|p| std::mem::take(&mut p.pending_script_kinds))
            .unwrap_or_default()
    }

    /// Whether the last event `dispatch_dom_event` sent was left uncancelled by its listeners.
    pub(crate) fn last_dispatch_allowed(&self, page_id: u64) -> bool {
        self.pages
            .get(&page_id)
            .is_none_or(|p| p.last_dispatch_allowed)
    }

    /// A dialog raised by interpreted page code.
    pub(crate) fn push_dialog_request(
        &mut self,
        page_id: u64,
        kind: &str,
        message: &str,
        default_prompt: &str,
    ) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            p.hooks.dialogs.push(DialogRequest {
                kind: kind.to_string(),
                message: message.to_string(),
                default_prompt: default_prompt.to_string(),
            });
        }
    }

    /// The names the page's scripts declared in the global scope.
    pub(crate) fn world_global_names(&self, page_id: u64) -> Vec<String> {
        self.pages
            .get(&page_id)
            .and_then(|p| p.world.as_ref())
            .map(|w| w.global_names())
            .unwrap_or_default()
    }

    pub(crate) fn release_handle(&mut self, page_id: u64, id: &str) {
        if let Some(w) = self.pages.get_mut(&page_id).and_then(|p| p.world.as_mut()) {
            w.release(id);
        }
    }

    pub(crate) fn release_handle_group(&mut self, group: &str) {
        for p in self.pages.values_mut() {
            if let Some(w) = p.world.as_mut() {
                w.release_group(group);
            }
        }
    }

    pub(crate) fn handle_count(&self, page_id: u64) -> usize {
        self.pages
            .get(&page_id)
            .and_then(|p| p.world.as_ref())
            .map_or(0, |w| w.handle_count())
    }

    /// Does any page of the engine have timers or jobs that should run without the client asking?
    pub(crate) fn any_ticking(&self, pages: &[u64]) -> bool {
        pages.iter().any(|id| {
            self.pages
                .get(id)
                .and_then(|p| p.world.as_ref())
                .is_some_and(|w| w.ticking())
        })
    }

    pub(crate) fn world_has_work(&self, page_id: u64) -> bool {
        self.pages
            .get(&page_id)
            .and_then(|p| p.world.as_ref())
            .is_some_and(|w| w.has_work())
    }

    pub(crate) fn take_held_scripts(&mut self, page_id: u64) -> Vec<String> {
        self.pages
            .get_mut(&page_id)
            .map(|p| std::mem::take(&mut p.held_scripts))
            .unwrap_or_default()
    }

    pub(crate) fn has_pending_scripts(&self, page_id: u64) -> bool {
        self.pages
            .get(&page_id)
            .is_some_and(|p| !p.pending_scripts.is_empty())
    }

    pub(crate) fn set_loading(&mut self, page_id: u64, loading: bool) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            p.loading = loading;
        }
    }

    /// A document was installed: the CDP server's interpreter will run `scripts`; everything else runs them here.
    pub(super) fn schedule_scripts(
        &mut self,
        page_id: u64,
        scripts: &[String],
        elems: &[Option<usize>],
        kinds: &[crate::engine::ScriptKind],
    ) {
        if self.defer {
            if let Some(p) = self.pages.get_mut(&page_id) {
                p.world = None;
                p.pending_scripts = scripts.to_vec();
                p.pending_script_elems = elems.to_vec();
                p.pending_script_kinds = kinds.to_vec();
                p.loading = true;
            }
            return;
        }
        if let Some(p) = self.pages.get_mut(&page_id) {
            p.loading = true;
        }
        for script in scripts.iter().filter(|s| !s.is_empty()) {
            if let Err(e) = self.evaluate_once(page_id, script) {
                self.note_script_error(page_id, e);
            }
        }
        if let Some(p) = self.pages.get_mut(&page_id) {
            p.loading = false;
        }
    }

    /// Replace the page's document with `html`, then run init scripts and the document's own
    /// scripts, exactly as a navigation does after the network fetch.
    pub async fn set_document_content(&mut self, page_id: u64, html: &str) -> Result<(), String> {
        let url = self
            .pages
            .get(&page_id)
            .ok_or("page not found")?
            .url
            .clone();
        let scripts = {
            let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
            page.event_rotors = apeiron::map::hashtrinity::Table::new();
            page.timer_rotors.clear();
            while page.event_rx.try_recv().is_ok() {}
            while page.timer_rx.try_recv().is_ok() {}
            page.hooks.reset_document();
            page.document = Some(build_dom_tree(html, &url));
            extract_scripts(html)
        };
        let disabled = self
            .pages
            .get(&page_id)
            .is_some_and(|p| p.hooks.scripts_disabled());
        if !disabled {
            self.run_init_scripts(page_id)?;
            let mut cursor = 0usize;
            let elems: Vec<Option<usize>> = scripts
                .iter()
                .map(|s| self.find_script_element(page_id, &mut cursor, s, None, false))
                .collect();
            let kinds = vec![crate::engine::ScriptKind::Classic; scripts.len()];
            self.schedule_scripts(page_id, &scripts, &elems, &kinds);
        }
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        pump_runtime_async(page).await
    }

    /// Whether the main world already has `name` active (`inMain name`).
    pub fn binding_in_main(&self, page_id: u64, name: &str) -> bool {
        self.pages
            .get(&page_id)
            .is_some_and(|p| p.hooks.binding.in_main(name))
    }

    /// `Runtime.addBinding` was accepted (`MoliSpec.Binding.addBinding`): the subscription grows
    /// when the scope reaches the main world or another live context (`other`), the main world
    /// records the name when it reaches it, and the persisted record when the scope keeps one.
    /// `install` is the decision code 0: the main world gets a V8 binding function now.
    pub fn add_binding_accepted(
        &mut self,
        page_id: u64,
        name: &str,
        reaches_main: bool,
        other: bool,
        keeps_main: bool,
        install: bool,
    ) {
        if let Some(page) = self.pages.get_mut(&page_id) {
            page.hooks
                .binding
                .add(name, reaches_main, other, keeps_main, install);
        }
    }

    /// Playwright's `deliverBindingResult` for `(name, seq)`: `true` when that call was
    /// outstanding (and is now settled), `false` when there is none.
    pub fn deliver_binding_result(&mut self, page_id: u64, name: &str, seq: u64) -> bool {
        self.pages
            .get_mut(&page_id)
            .is_some_and(|p| p.hooks.binding.deliver(name, seq))
    }

    /// `Runtime.removeBinding`: the subscription and the persisted record go; the function stays.
    pub fn remove_binding(&mut self, page_id: u64, name: &str) {
        if let Some(page) = self.pages.get_mut(&page_id) {
            page.hooks.binding.remove(name);
        }
    }

    /// Drain `(binding name, payload)` calls made by page code since the last call.
    pub fn take_binding_calls(&mut self, page_id: u64) -> Vec<(String, String)> {
        self.pages
            .get_mut(&page_id)
            .map(|p| std::mem::take(&mut p.hooks.binding_calls))
            .unwrap_or_default()
    }

    /// Drain the dialogs page code raised since the last call.
    pub fn take_dialog_requests(&mut self, page_id: u64) -> Vec<DialogRequest> {
        self.pages
            .get_mut(&page_id)
            .map(|p| std::mem::take(&mut p.hooks.dialogs))
            .unwrap_or_default()
    }

    /// Console lines `console.log` wrote after the first `from` entries.
    pub fn console_since(&self, page_id: u64, from: usize) -> Vec<String> {
        self.console(page_id)
            .map(|c| c.iter().skip(from).cloned().collect())
            .unwrap_or_default()
    }
}

/// The `download` attribute of an `<a>` or `<area>` a click follows: its value (empty when the
/// attribute has none) and whether the user agent honours it, which is the case when the URL is
/// same origin with the page or a `data:` URL. An honoured attribute downloads the
/// response whatever its type (`MoliSpec.HeldCdp.isDownload`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadAttr {
    pub name: String,
    pub honoured: bool,
}

/// A navigation response that is a download (see `Engine::set_capture_downloads`): its URL, the
/// name it suggests, its status and headers, and its body exactly as received. `expected_bytes` is the
/// response's `Content-Length`, when it has one: a body shorter than that did not arrive whole.
#[derive(Debug, Clone)]
pub struct PendingDownload {
    pub url: String,
    pub suggested_name: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub expected_bytes: Option<u64>,
}

impl Engine {
    /// Set the `download` attribute the next navigation of page `page_id` follows. Callers set it
    /// immediately before the navigation and clear it (`None`) after, under the same lock, so it
    /// never reaches another navigation.
    pub fn set_download_attr(&mut self, page_id: u64, attr: Option<DownloadAttr>) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            p.hooks.download_attr = attr;
        }
    }

    /// Take the download a navigation of page `page_id` captured, if any.
    pub fn take_download(&mut self, page_id: u64) -> Option<PendingDownload> {
        self.pages.get_mut(&page_id)?.hooks.download.take()
    }

    /// The size of page `page_id`'s document as `Performance` reports it: its connected DOM
    /// nodes (the document node, the elements and the text nodes in the tree), the callbacks
    /// registered with `addEventListener`, and the bytes of its source.
    pub fn document_size(&self, page_id: u64) -> (u64, u64, u64) {
        let Some(page) = self.pages.get(&page_id) else {
            return (0, 0, 0);
        };
        // A page without a parsed document still holds its Document node (about:blank), so the
        // node count is at least one: `Documents <= Nodes` holds for every page.
        let nodes = page.document.as_ref().map_or(1, |doc| {
            let connected = |n: &crate::dom::Node| u64::from(n.connected);
            1 + doc.elements.iter().map(|e| connected(&e.node)).sum::<u64>()
                + doc.nodes.iter().map(connected).sum::<u64>()
        });
        (
            nodes,
            page.listener_count,
            page.hooks.response_body.len() as u64,
        )
    }

    /// Set whether navigations of page `page_id` bypass the HTTP cache.
    pub fn set_page_cache_disabled(&mut self, page_id: u64, disabled: bool) {
        if let Some(page) = self.pages.get_mut(&page_id) {
            page.hooks.cache_disabled = disabled;
        }
    }

    /// Whether page `page_id` has focus: `document.hasFocus()` and element focus events follow it.
    /// A page the CDP layer has not set is focused.
    pub fn page_has_focus(&self, page_id: u64) -> bool {
        match self.pages.get(&page_id) {
            Some(page) => !page.hooks.unfocused,
            None => true,
        }
    }

    /// Set whether page `page_id` has focus (`Emulation.setFocusEmulationEnabled` and the front
    /// target, as the CDP layer computes them).
    pub fn set_page_focus(&mut self, page_id: u64, focused: bool) {
        if let Some(page) = self.pages.get_mut(&page_id) {
            page.hooks.unfocused = !focused;
        }
    }

    /// Run `f` over the page's document, if it has one.
    pub fn with_document<R>(&self, page_id: u64, f: impl FnOnce(&Document) -> R) -> Option<R> {
        self.pages.get(&page_id)?.document.as_ref().map(f)
    }

    /// Run `f` over the page's document mutably, if it has one.
    pub fn with_document_mut<R>(
        &mut self,
        page_id: u64,
        f: impl FnOnce(&mut Document) -> R,
    ) -> Option<R> {
        self.pages.get_mut(&page_id)?.document.as_mut().map(f)
    }

    /// Dispatch the window half of a focus change: `focus` or `blur` at the window, whose
    /// listeners (`window.addEventListener`) run. It does not bubble. The caller decides the
    /// change (`held::focus_change`); the focused element is dispatched by `focused_element`.
    pub fn dispatch_window_focus(&mut self, page_id: u64, name: &str) -> Result<(), String> {
        if self.defer {
            if !self.pages.contains_key(&page_id) {
                return Err("page not found".to_string());
            }
            crate::cdp::dispatch_window_in_world(self, page_id, name);
        }
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        page.hooks.current_event = Some(vec![
            ("type".to_string(), Value::Str(name.to_string())),
            ("target".to_string(), Value::Str("window".to_string())),
            ("bubbles".to_string(), Value::Bool(false)),
        ]);
        let ev = PageEvent {
            target: "window".to_string(),
            event: name.to_string(),
        };
        let result = run_page_event(page, ev).and_then(|()| drain_runtime(page));
        page.hooks.current_event = None;
        result
    }

    /// The element that holds keyboard focus (`document.activeElement`), if any.
    pub fn focused_element(&self, page_id: u64) -> Option<usize> {
        self.pages.get(&page_id)?.hooks.active_element()
    }

    /// Record `element` as the focused element (`None` clears focus). The caller decides
    /// whether the element may take focus and dispatches the focus/blur events.
    pub fn set_focused_element(&mut self, page_id: u64, element: Option<usize>) {
        if let Some(page) = self.pages.get_mut(&page_id) {
            page.hooks.focused = element;
        }
    }
}

/// JS-visible element properties whose value is not the raw attribute string: booleans backed
/// by presence attributes, `tagName`, and the live `value` of `<select>`/`<textarea>`.
pub(super) fn element_prop(page: &Page, idx: usize, field: &str) -> Option<Value> {
    let doc = page.document.as_ref()?;
    let el = doc.elements.get(idx)?;
    let present = |name: &str| Value::Bool(el.attr(name).is_some());
    Some(match field {
        "checked" => present("checked"),
        "disabled" => present("disabled"),
        "selected" => present("selected"),
        "hidden" => present("hidden"),
        "readOnly" => present("readonly"),
        "required" => present("required"),
        "multiple" => present("multiple"),
        "isConnected" => Value::Bool(el.node.connected || el.node.parent.is_some()),
        "tagName" | "nodeName" => Value::Str(el.tag_name.to_ascii_uppercase()),
        "localName" => Value::Str(el.tag_name.to_ascii_lowercase()),
        "value" => match el.tag_name.to_ascii_lowercase().as_str() {
            "select" => Value::Str(select_value(doc, idx)),
            "textarea" => Value::Str(
                el.attr("value")
                    .map(str::to_string)
                    .unwrap_or_else(|| doc.inner_text(idx)),
            ),
            _ => return None,
        },
        "selectedIndex" if el.tag_name.eq_ignore_ascii_case("select") => {
            Value::Num(selected_option_index(doc, idx).map_or(-1, |i| i as i64))
        }
        _ => return None,
    })
}

/// Direct and `optgroup`-nested `<option>` children of a `<select>`, in document order.
pub fn select_options(doc: &Document, select: usize) -> Vec<usize> {
    let mut out = Vec::new();
    doc.walk_children(select, &mut |i, e| {
        if e.tag_name.eq_ignore_ascii_case("option") {
            out.push(i);
        }
    });
    out
}

/// Positions (into [`select_options`]) of the selected options of a `<select>`. A `multiple` one has the options marked
/// selected; a single one has the last marked option, else (unless it was set to have none, or shows several rows) its first
/// option that is not disabled.
pub fn selected_positions(doc: &Document, select: usize) -> Vec<usize> {
    let options = select_options(doc, select);
    let Some(sel) = doc.elements.get(select) else {
        return Vec::new();
    };
    let marked: Vec<usize> = options
        .iter()
        .enumerate()
        .filter(|(_, &o)| {
            doc.elements
                .get(o)
                .is_some_and(|e| e.attr("selected").is_some())
        })
        .map(|(p, _)| p)
        .collect();
    if sel.attr("multiple").is_some() {
        return marked;
    }
    if let Some(&last) = marked.last() {
        return vec![last];
    }
    let rows = sel
        .attr("size")
        .and_then(|n| n.trim().parse::<u32>().ok())
        .unwrap_or(1);
    if sel.live.as_ref().is_some_and(|l| l.no_default) || rows > 1 {
        return Vec::new();
    }
    options
        .iter()
        .position(|&o| {
            doc.elements
                .get(o)
                .is_some_and(|e| e.attr("disabled").is_none())
        })
        .into_iter()
        .collect()
}

fn selected_option_index(doc: &Document, select: usize) -> Option<usize> {
    selected_positions(doc, select).first().copied()
}

/// The `value` of a `<select>`: its selected option's `value` attribute, else that option's text.
pub fn select_value(doc: &Document, select: usize) -> String {
    let options = select_options(doc, select);
    let Some(&opt) = selected_option_index(doc, select).and_then(|i| options.get(i)) else {
        return String::new();
    };
    doc.elements
        .get(opt)
        .and_then(|e| e.attr("value").map(str::to_string))
        .unwrap_or_else(|| {
            doc.inner_text(opt)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
}

/// Split a serialized callback into its declared parameter names and its body (see
/// `lift::CALLBACK_PARAMS_MARK`).
pub(super) fn split_callback_params(js: &str) -> (Vec<String>, &str) {
    let mark = crate::lift::CALLBACK_PARAMS_MARK;
    if let Some(rest) = js.strip_prefix(mark) {
        if let Some((params, body)) = rest.split_once(mark) {
            return (
                params
                    .split(',')
                    .map(|p| p.trim().to_string())
                    .filter(|p| !p.is_empty())
                    .collect(),
                body,
            );
        }
    }
    (Vec::new(), js)
}

/// Ancestor chain of element `idx` (itself first) as event-target ids.
fn event_path(doc: &Document, idx: usize) -> Vec<String> {
    let mut path = Vec::new();
    let mut cur = Some(idx);
    while let Some(i) = cur {
        path.push(format!("node:{i}"));
        cur = doc.elements.get(i).and_then(|e| e.node.parent);
    }
    path.push("document".to_string());
    path.push("window".to_string());
    path
}

/// Dispatch on `page`; returns the messages of handlers that threw.
fn dispatch_on_page(
    page: &mut Page,
    element: usize,
    name: &str,
    bubbles: bool,
    fields: Vec<(String, Value)>,
) -> Result<Vec<String>, String> {
    let doc = page.document.as_ref().ok_or("no document")?;
    let mut event = fields;
    event.push(("type".to_string(), Value::Str(name.to_string())));
    event.push(("target".to_string(), Value::Str(format!("node:{element}"))));
    event.push(("bubbles".to_string(), Value::Bool(bubbles)));
    let path = event_path(doc, element);
    let mut errors = Vec::new();
    page.hooks.current_event = Some(event);
    let take = if bubbles { path.len() } else { 1 };
    for target in path.into_iter().take(take) {
        let ev = PageEvent {
            target,
            event: name.to_string(),
        };
        if let Err(e) = run_page_event(page, ev) {
            errors.push(e);
        }
        if let Err(e) = drain_runtime(page) {
            errors.push(e);
        }
    }
    page.hooks.current_event = None;
    Ok(errors)
}

/// May `idx` take keyboard focus? The same rule `a11y.rs` uses for Tab order, widened to any
/// element with a `tabindex` (a negative one is focusable by script, just not by Tab).
pub fn can_receive_focus(doc: &Document, idx: usize) -> bool {
    crate::a11y::is_natively_focusable(doc, idx) || crate::a11y::tab_index(doc, idx).is_some()
}

/// Move focus to `idx` (page script `el.focus()` and `DOM.focus`): `blur`/`focusout` on the
/// old element, `focus`/`focusin` on the new one. Returns whether focus is now on `idx`.
pub(super) fn focus_node(page: &mut Page, idx: usize) -> Result<bool, String> {
    let (ok, events) = focus_plan(page, idx);
    for (el, name, bubbles) in events {
        dispatch_on_page(page, el, name, bubbles, Vec::new())?;
    }
    Ok(ok)
}

/// Move focus to `idx`: whether it took it, and the events the change fires (`blur`/`focusout` at the old holder, then
/// `focus`/`focusin` at the new one).
fn focus_plan(page: &mut Page, idx: usize) -> (bool, Vec<(usize, &'static str, bool)>) {
    let ok = page
        .document
        .as_ref()
        .is_some_and(|d| can_receive_focus(d, idx));
    if !ok {
        return (false, Vec::new());
    }
    if page.hooks.focused == Some(idx) {
        return (true, Vec::new());
    }
    let old = page.hooks.focused.replace(idx);
    if page.hooks.unfocused {
        return (true, Vec::new());
    }
    let mut events = Vec::new();
    if let Some(old) = old {
        events.push((old, "blur", false));
        events.push((old, "focusout", true));
    }
    events.push((idx, "focus", false));
    events.push((idx, "focusin", true));
    (true, events)
}

/// Remove focus from `idx` if it holds it (`el.blur()`).
pub(super) fn blur_node(page: &mut Page, idx: usize) -> Result<(), String> {
    for (el, name, bubbles) in blur_plan(page, idx) {
        dispatch_on_page(page, el, name, bubbles, Vec::new())?;
    }
    Ok(())
}

fn blur_plan(page: &mut Page, idx: usize) -> Vec<(usize, &'static str, bool)> {
    if page.hooks.focused == Some(idx) {
        page.hooks.focused = None;
        if !page.hooks.unfocused {
            return vec![(idx, "blur", false), (idx, "focusout", true)];
        }
    }
    Vec::new()
}

impl Engine {
    /// Dispatch DOM event `name` at element `element`: inline `on<name>` handlers and
    /// `addEventListener` listeners run on the target and, when `bubbles`, on every ancestor,
    /// then `document` and `window`. `fields` become the event object (`event.key`, ...);
    /// `type` and `target` are added. A handler that throws is recorded as a script error and
    /// does not stop the dispatch.
    pub fn dispatch_dom_event(
        &mut self,
        page_id: u64,
        element: usize,
        name: &str,
        bubbles: bool,
        fields: Vec<(String, Value)>,
    ) -> Result<(), String> {
        if self.defer {
            // the CDP server's interpreter runs the listeners the page's scripts registered; those the lifter registered
            // (init scripts, a script the interpreter could not parse) still run below
            if !self.pages.contains_key(&page_id) {
                return Err("page not found".to_string());
            }
            let allowed =
                crate::cdp::dispatch_in_world(self, page_id, element, name, bubbles, &fields);
            if let Some(p) = self.pages.get_mut(&page_id) {
                p.last_dispatch_allowed = allowed;
            }
        }
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        let errors = dispatch_on_page(page, element, name, bubbles, fields)?;
        for e in errors {
            self.note_script_error(page_id, e);
        }
        Ok(())
    }

    /// Give focus to `element` if it may take it (see [`can_receive_focus`]), firing focus
    /// events. Returns whether the element is now focused.
    pub fn focus_element(&mut self, page_id: u64, element: usize) -> Result<bool, String> {
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        let (ok, events) = focus_plan(page, element);
        for (el, name, bubbles) in events {
            self.dispatch_dom_event(page_id, el, name, bubbles, Vec::new())?;
        }
        Ok(ok)
    }

    /// Remove focus from `element` if it holds it, firing blur events.
    pub fn blur_element(&mut self, page_id: u64, element: usize) -> Result<(), String> {
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        for (el, name, bubbles) in blur_plan(page, element) {
            self.dispatch_dom_event(page_id, el, name, bubbles, Vec::new())?;
        }
        Ok(())
    }
}

impl Engine {
    /// Headers and user agent for the page's next document request. A `Cookie` header is sent
    /// as the cookie header; `user_agent` is the request's `User-Agent` (`None` = default).
    pub fn set_request_extras(
        &mut self,
        page_id: u64,
        headers: Vec<(String, String)>,
        user_agent: Option<String>,
    ) {
        if let Some(page) = self.pages.get_mut(&page_id) {
            page.hooks.request_cookie = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                .map(|(_, v)| v.clone());
            page.hooks.request_headers = headers;
            page.hooks.request_ua = user_agent;
        }
    }

    /// The body of the page's last document response, as received (before scripts ran).
    pub fn response_body(&self, page_id: u64) -> String {
        self.pages
            .get(&page_id)
            .map(|p| p.hooks.response_body.clone())
            .unwrap_or_default()
    }

    /// Replace what `document.cookie` shows with `cookies` (the jar's non-HttpOnly cookies for
    /// the page URL).
    pub fn set_page_cookies(&mut self, page_id: u64, cookies: Vec<(String, String)>) {
        if let Some(page) = self.pages.get_mut(&page_id) {
            page.cookies = cookies.into_iter().collect();
        }
    }

    /// Override `navigator.userAgent` (`None` restores the default).
    pub fn set_user_agent_override(&mut self, page_id: u64, user_agent: Option<String>) {
        if let Some(page) = self.pages.get_mut(&page_id) {
            page.hooks.ua_override = user_agent;
        }
    }
}

impl Engine {
    /// Set the emulated environment the page observes (`window.innerWidth`, `matchMedia`,
    /// `navigator.language`, geolocation, script execution).
    pub fn set_environment(&mut self, page_id: u64, env: PageEnv) {
        if let Some(page) = self.pages.get_mut(&page_id) {
            page.hooks.env = env;
        }
    }
}

#[cfg(test)]
mod binding_model_tests {
    use super::*;

    #[test]
    fn controller_removal_keeps_the_agent_subscription() {
        // The controller's removeBinding drops the page function, not the agent's subscription.
        let mut m = BindingModel::default();
        m.add("wfV", true, false, true, true);
        m.expose("wfV");
        m.unexpose("wfV");
        assert!(m.sub("wfV"));
        assert!(m.in_main("wfV"));
        assert_eq!(m.slot("wfV"), Slot::Empty);
    }

    #[test]
    fn a_v8_binding_is_routed_by_its_subscription() {
        let mut m = BindingModel::default();
        m.add("wfV", true, false, false, true);
        // Subscribed and one string: emit (1). Not subscribed: silent (2). Other: invalid (3).
        assert_eq!(m.route("wfV", 1, true), 1);
        m.remove("wfV");
        assert_eq!(m.route("wfV", 1, true), 2);
        assert_eq!(m.route("wfV", 2, true), 3);
        assert_eq!(m.route("wfV", 1, false), 3);
        // The function stays after removal: typeof is still a function (route is not 0).
        assert_ne!(m.route("wfV", 0, false), 0);
        assert_eq!(m.slot("wfV"), Slot::Cdp);
        // A name that is nothing is not a binding.
        assert_eq!(m.route("nothing", 1, true), 0);
    }

    #[test]
    fn exposed_calls_number_per_name_and_deliver_once() {
        let mut m = BindingModel::default();
        // The carrier is a persisted V8 binding, so calls to exposed names reach it.
        m.add(PLAYWRIGHT_BINDING, true, false, true, true);
        m.expose("wfA");
        m.expose("wfB");
        assert_eq!(m.route("wfA", 1, true), 4);
        assert_eq!(m.call("wfA"), 1);
        assert_eq!(m.call("wfA"), 2);
        assert_eq!(m.call("wfB"), 1);
        assert!(m.deliver("wfA", 2));
        assert!(!m.deliver("wfA", 2));
        assert!(m.deliver("wfA", 1));
        assert!(!m.deliver("wfA", 3));
        // A new expose restarts the count and clears outstanding calls.
        m.call("wfB");
        m.expose("wfB");
        assert_eq!(m.call("wfB"), 1);
    }

    #[test]
    fn a_missing_carrier_throws_for_exposed_calls() {
        let mut m = BindingModel::default();
        m.expose("wfA");
        // The carrier has no function: the call is routed to noCarrier (6), not refused at expose.
        assert_eq!(m.route("wfA", 1, true), 6);
        m.add(PLAYWRIGHT_BINDING, true, false, true, true);
        assert_eq!(m.route("wfA", 1, true), 4);
    }

    #[test]
    fn a_new_document_keeps_persisted_records_and_drops_the_rest() {
        let mut m = BindingModel::default();
        m.add("persisted", true, false, true, true);
        m.add("scoped", false, true, false, false);
        m.expose("exposed");
        m.call("exposed");
        m.new_document();
        assert_eq!(m.slot("persisted"), Slot::Cdp);
        assert_eq!(m.slot("exposed"), Slot::Empty);
        assert_eq!(m.slot("scoped"), Slot::Empty);
        assert!(m.sub("scoped"));
        assert!(!m.deliver("exposed", 1));
        m.expose("exposed");
        assert_eq!(m.call("exposed"), 1);
    }

    #[test]
    fn remove_clears_subscription_and_record_only() {
        let mut m = BindingModel::default();
        m.add("wfP", true, false, true, true);
        m.remove("wfP");
        assert!(!m.sub("wfP"));
        assert!(!m.in_main("wfP"));
        assert_eq!(m.slot("wfP"), Slot::Cdp);
        m.new_document();
        assert_eq!(m.slot("wfP"), Slot::Empty);
    }

    #[test]
    fn controller_arguments_parse_with_or_without_needs_handle() {
        assert_eq!(
            parse_binding_args("\"wfA\""),
            Some(("wfA".to_string(), false))
        );
        assert_eq!(
            parse_binding_args("\"wfA\", false"),
            Some(("wfA".to_string(), false))
        );
        assert_eq!(
            parse_binding_args("\"wfA\", true"),
            Some(("wfA".to_string(), true))
        );
        assert_eq!(parse_binding_args("wfA"), None);
    }
}
