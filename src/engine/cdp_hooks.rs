//! Hooks the CDP server needs from the page runtime: scripts that run before every document's
//! own scripts, collected script errors, dialog and binding requests raised by page code, and
//! DOM-event dispatch. Everything here is plain data in and out of `Engine`; the protocol
//! (event names, ids, sessions) lives in `src/cdp/`.

use super::*;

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
    bindings: Vec<String>,
    binding_calls: Vec<(String, String)>,
    /// Functions exposed through Playwright's binding controller (`page.exposeFunction`). A call
    /// to one is reported in Playwright's wire format on `__playwright__binding__`.
    playwright_fns: Vec<String>,
    /// Sequence number of the last Playwright-format binding call on this page.
    binding_seq: u64,
    /// `window.<name> = value` / `globalThis.<name> = value` assignments.
    globals: std::collections::HashMap<String, Value>, // LOOP-EXEMPT: keyed lookup
    /// The element holding keyboard focus (`document.activeElement`), if any.
    focused: Option<usize>,
    /// The event object of the event being dispatched, as `(field, value)` pairs.
    current_event: Option<Vec<(String, Value)>>,
    /// Headers (and user agent) the next document request carries.
    request_headers: Vec<(String, String)>,
    request_cookie: Option<String>,
    request_ua: Option<String>,
    /// `navigator.userAgent` override.
    ua_override: Option<String>,
    /// Body of the last document response, as received.
    response_body: String,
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
    /// A new document starts with no page-set globals (init scripts and the document's own
    /// scripts set them again).
    pub(super) fn reset_document(&mut self) {
        self.globals.clear();
        self.focused = None;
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

/// Store a `window.<name> = value` assignment. Integers stay numbers, `true`/`false` booleans.
pub(super) fn global_set(page: &mut Page, path: &str, value: &str) -> Option<Value> {
    let name = global_name(path)?.to_string();
    let v = match value {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        other => other
            .parse::<i64>()
            .map(Value::Num)
            .unwrap_or_else(|_| Value::Str(other.to_string())),
    };
    page.hooks.globals.insert(name, v.clone());
    Some(v)
}

/// Read back a `window.<name>` global set by page code or an init script.
pub(super) fn global_get(page: &Page, path: &str) -> Option<Value> {
    page.hooks.globals.get(global_name(path)?).cloned()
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

/// `globalThis['__playwright__binding__controller__'].<method>("<name>")`, the call Playwright
/// evaluates to expose (`addBinding`) or drop (`removeBinding`) a function. The lifted engine
/// cannot run Playwright's controller bundle, so the call is read here instead.
fn controller_call(js: &str) -> Option<(&str, String)> {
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
    let name: String = serde_json::from_str(arg.strip_suffix(')')?).ok()?;
    matches!(method, "addBinding" | "removeBinding").then_some((method, name))
}

/// Run a Playwright binding-controller call, if `js` is one. `addBinding` makes `<name>` a
/// function-typed page global whose calls reach the client; `removeBinding` drops it.
pub(super) fn playwright_controller_call(
    page: &mut Page,
    js: &str,
) -> Option<Result<Value, String>> {
    let (method, name) = controller_call(js)?;
    if method == "removeBinding" {
        page.hooks.playwright_fns.retain(|f| *f != name);
        page.hooks.bindings.retain(|b| *b != name);
        return Some(Ok(Value::Null));
    }
    if !page.hooks.bindings.iter().any(|b| b == PLAYWRIGHT_BINDING) {
        return Some(Err(format!(
            "{PLAYWRIGHT_BINDING} is not registered: Runtime.addBinding must run before exposing a function"
        )));
    }
    if !page.hooks.playwright_fns.contains(&name) {
        page.hooks.playwright_fns.push(name.clone());
    }
    if !page.hooks.bindings.contains(&name) {
        page.hooks.bindings.push(name);
    }
    Some(Ok(Value::Null))
}

/// Whether `path` (optionally `window.`- or `globalThis.`-qualified) names a registered binding.
pub(super) fn is_binding(page: &Page, path: &str) -> bool {
    let name = path
        .strip_prefix("window.")
        .or_else(|| path.strip_prefix("globalThis."))
        .unwrap_or(path);
    page.hooks.bindings.iter().any(|b| b == name)
}

/// A call to a binding registered with [`Engine::add_binding`]: record `(name, payload)`. A
/// Playwright-exposed function is recorded as Playwright's own wire message instead: the
/// payload is `{name, seq, serializedArgs}` on `__playwright__binding__`, which is what the
/// client's `PageBinding` dispatch parses. Arguments arrive as the page's strings.
pub(super) fn record_binding_call(page: &mut Page, name: &str, args: &[&str]) -> Option<Value> {
    let bare = name.strip_prefix("window.").unwrap_or(name);
    if page.hooks.playwright_fns.iter().any(|f| f == bare) {
        page.hooks.binding_seq += 1;
        let serialized: Vec<String> = args.iter().map(|a| resolve_str(page, a)).collect();
        let payload = serde_json::json!({
            "name": bare,
            "seq": page.hooks.binding_seq,
            "serializedArgs": serialized,
        })
        .to_string();
        page.hooks
            .binding_calls
            .push((PLAYWRIGHT_BINDING.to_string(), payload));
        return Some(Value::Null);
    }
    if !page.hooks.bindings.iter().any(|b| b == bare) {
        return None;
    }
    let payload = args
        .first()
        .map(|s| resolve_str(page, s))
        .unwrap_or_default();
    page.hooks.binding_calls.push((bare.to_string(), payload));
    Some(Value::Null)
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
            page.event_rotors = hashtrinity::Table::new();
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
            for script in &scripts {
                if let Err(e) = self.evaluate_once(page_id, script) {
                    self.note_script_error(page_id, e);
                }
            }
        }
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        pump_runtime_async(page).await
    }

    /// Register a binding name: page code calling `window.<name>(payload)` is recorded.
    pub fn add_binding(&mut self, page_id: u64, name: &str) -> Result<(), String> {
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        if !page.hooks.bindings.iter().any(|b| b == name) {
            page.hooks.bindings.push(name.to_string());
        }
        Ok(())
    }

    /// Remove a binding registered by [`Engine::add_binding`].
    pub fn remove_binding(&mut self, page_id: u64, name: &str) {
        if let Some(page) = self.pages.get_mut(&page_id) {
            page.hooks.bindings.retain(|b| b != name);
            page.hooks.playwright_fns.retain(|b| b != name);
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

impl Engine {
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

fn selected_option_index(doc: &Document, select: usize) -> Option<usize> {
    let options = select_options(doc, select);
    options
        .iter()
        .position(|&o| {
            doc.elements
                .get(o)
                .is_some_and(|e| e.attr("selected").is_some())
        })
        .or(if options.is_empty() { None } else { Some(0) })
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
        .unwrap_or_else(|| doc.inner_text(opt))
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
    let ok = page
        .document
        .as_ref()
        .is_some_and(|d| can_receive_focus(d, idx));
    if !ok {
        return Ok(false);
    }
    if page.hooks.focused == Some(idx) {
        return Ok(true);
    }
    let old = page.hooks.focused.replace(idx);
    if let Some(old) = old {
        dispatch_on_page(page, old, "blur", false, Vec::new())?;
        dispatch_on_page(page, old, "focusout", true, Vec::new())?;
    }
    dispatch_on_page(page, idx, "focus", false, Vec::new())?;
    dispatch_on_page(page, idx, "focusin", true, Vec::new())?;
    Ok(true)
}

/// Remove focus from `idx` if it holds it (`el.blur()`).
pub(super) fn blur_node(page: &mut Page, idx: usize) -> Result<(), String> {
    if page.hooks.focused == Some(idx) {
        page.hooks.focused = None;
        dispatch_on_page(page, idx, "blur", false, Vec::new())?;
        dispatch_on_page(page, idx, "focusout", true, Vec::new())?;
    }
    Ok(())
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
        focus_node(page, element)
    }

    /// Remove focus from `element` if it holds it, firing blur events.
    pub fn blur_element(&mut self, page_id: u64, element: usize) -> Result<(), String> {
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        blur_node(page, element)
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
