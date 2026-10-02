//! webfold engine — the headless browser engine: page = substrate + lift + fold + syscall.
//!
//! One page = one `System` (substrate) + its DOM tree. The JS that runs on the page
//! goes through: `universalLift(js)` → `Term` → constant folding / structural reduction →
//! residual evaluates on the substrate. No V8, no wasmtime, no interpreter loop.
//!
//! Data structures:
//!   Presence set / HashSet     = blocked origins, stealth flags, page tags
//!   Key-value map / Table      = page id → Page, origin → substrate, syscall handlers
//!   Append-only accumulator    = the effect log (cross-boundary contacts)
//!   Contact graph              = inter-page contact graph

use crate::acquisition::coordinator::{
    select_execution, ExecutionOutcome, ExecutionPlan, ExecutionSupport, RuntimeOperation,
};
use crate::dom::{ChildRef, Document};
use crate::fold::spectral_fold;
use crate::headless::{build_dom_tree, fetch_with_stealth_meta_async};
use crate::lift::{lift_expression, lift_statement, parse_js, JsExpr, JsStmt};
use crate::stealth::StealthConfig;
use crate::substrate::{PrimOp, System, Term, Value};
use crate::syscall::{register_defaults, SyscallTable};
use std::collections::HashMap; // LOOP-EXEMPT: get_mut/remove on pages map
use tokio::{sync::mpsc, time};

// ─────────────────────────────────────────────────────────────────────────────
// §1. ENGINE — the top-level browser engine
// ─────────────────────────────────────────────────────────────────────────────

/// The headless browser engine. Owns all substrates (pages) and the syscall table
/// that mediates cross-substrate contact.
pub struct Engine {
    /// Page id → Page map
    pages: HashMap<u64, Page>, // LOOP-EXEMPT: get_mut/remove
    /// The syscall table (mediates cross-context calls)
    pub syscalls: SyscallTable,
    /// Next page id
    next_id: u64,
    /// Global stealth config
    stealth: StealthConfig,
}

impl Engine {
    pub fn new() -> Self {
        let mut syscalls = SyscallTable::new();
        register_defaults(&mut syscalls);
        Self {
            pages: HashMap::new(), // LOOP-EXEMPT: get_mut/remove
            syscalls,
            next_id: 1,
            stealth: StealthConfig::new(),
        }
    }

    pub fn with_stealth(mut self, stealth: StealthConfig) -> Self {
        self.stealth = stealth;
        self
    }

    /// Create a new page (substrate). Each page gets its own `System`.
    pub fn new_page(&mut self, url: &str) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let origin = crate::syscall::url_to_origin(url);
        let system = System::new(65536, &origin);
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let (timer_tx, timer_rx) = mpsc::unbounded_channel();
        let page = Page {
            id,
            url: url.to_string(),
            origin,
            system,
            document: None,
            js_cache: hashtrinity::Table::new(),
            cone_stats: None,
            stealth: self.stealth.clone(),
            event_rotors: hashtrinity::Table::new(),
            event_tx,
            event_rx,
            timer_rotors: HashMap::new(), // LOOP-EXEMPT: .remove()
            timer_tx,
            timer_rx,
            next_timer_id: 1,
            local_storage: HashMap::new(), // LOOP-EXEMPT: .remove()/.clear()
            session_storage: HashMap::new(), // LOOP-EXEMPT: .remove()/.clear()
            cookies: HashMap::new(),       // LOOP-EXEMPT: .remove()
            history: vec![url.to_string()],
            history_index: 0,
            last_status: 0,
            last_headers: Vec::new(),
            defined_properties: std::collections::HashMap::new(),
            last_execution: None,
        };
        self.pages.insert(id, page);
        id
    }

    /// Navigate a page to a URL: fetch HTML, build DOM, lift scripts, run spectral fold.
    pub fn goto(&mut self, page_id: u64, url: &str) -> Result<String, String> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err("cannot block inside a running Tokio runtime; use goto_async".to_string());
        }
        tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .map_err(|e| format!("tokio runtime: {e}"))?
            .block_on(self.goto_async(page_id, url))
    }

    /// Async navigation over the Tokio substrate.
    pub async fn goto_async(&mut self, page_id: u64, url: &str) -> Result<String, String> {
        let stealth = self
            .pages
            .get(&page_id)
            .ok_or("page not found")?
            .stealth
            .clone();
        let ua = if stealth.is_enabled() {
            stealth.user_agent()
        } else {
            concat!("webfold/", env!("CARGO_PKG_VERSION")).to_string()
        };

        // Fetch HTML via the shared Tokio HTTP substrate. `_meta` (any status is `Ok`) rather
        // than the plain variant (errors on non-2xx): a real browser doesn't throw on a 403/503
        // response — the page loads with that content and a script can still run — and a
        // FlareSolverr-style caller specifically needs to execute a challenge page's script,
        // which by definition only ever arrives on a non-2xx status.
        let (html, status, headers) =
            fetch_with_stealth_meta_async(url, &ua, None, &stealth, None, None).await?;
        let scripts = {
            let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
            page.url = url.to_string();
            page.last_status = status;
            page.last_headers = headers;
            page.origin = crate::syscall::url_to_origin(url);
            page_push_history(page, url);

            // Navigation replaces the document-scoped runtime. Reusing an event rotor from the
            // previous document would make a same-URL reload dispatch stale callbacks.
            page.event_rotors = hashtrinity::Table::new();
            page.timer_rotors.clear();
            while page.event_rx.try_recv().is_ok() {}
            while page.timer_rx.try_recv().is_ok() {}

            // Build DOM tree.
            let doc = build_dom_tree(&html, url);
            page.document = Some(doc);

            // `page`'s borrow ends here (NLL) — its last use is building the scripts list below,
            // which doesn't touch `page` — so `evaluate_once` can re-borrow `self.pages` per
            // script in the loop that follows.
            extract_scripts(&html)
        };

        // Run each script through `evaluate_once` — the SAME per-statement lift→(DOM-syscall or
        // fold)→eval dispatch `evaluate_async`/`Runtime.evaluate` uses, rather than composing
        // the whole script into one folded term via `lift_js` and evaluating that as a unit.
        // That composed-term shape mattered: `lift_js` sequences multiple statements with a
        // SKI-combinator wrapper (`App(S, App(K, App(next, prev)))`), and a DOM syscall term
        // (e.g. a `document.cookie = …` write) buried inside that wrapper no longer matches
        // `eval_dom_term`'s pattern — so it silently fell through to `spectral_fold` (which has
        // no notion of DOM syscalls) and then the bare substrate `eval`, running the script
        // without error but never touching the DOM/cookie jar. `evaluate_once` doesn't have
        // this problem: it dispatches per statement, checking the DOM-syscall shape on each
        // statement's own (unwrapped) term before folding. This is exactly the case a
        // Cloudflare-style challenge script hits — its whole effect IS a DOM/cookie write.
        // Real browser semantics: if one script fails to parse or execute, log the error
        // and continue executing subsequent scripts on the page rather than aborting.
        for script in &scripts {
            let _ = self.evaluate_once(page_id, script);
        }

        // Serialize mutated DOM only if scripts ran; else reuse original HTML to bypass DOM walk.
        let rendered_html = if !scripts.is_empty() {
            self.pages
                .get(&page_id)
                .and_then(|p| p.document.as_ref())
                .map(crate::dom::Document::serialize_html)
                .filter(|s| !s.is_empty())
                .unwrap_or(html)
        } else {
            html
        };
        let blocks = crate::to_blocks(&rendered_html, url);
        let (md, _, _) = crate::render(&blocks, None, 1);
        Ok(md)
    }

    /// Cookies accumulated on a page's substrate via `document.cookie` reads/writes during
    /// `goto_async`/`evaluate_async` (see `"document.cookie"` in `syscall_get`/`syscall_set`
    /// below) — what a caller needs after actually running a page's script, as opposed to just
    /// fetching its HTML. Returns an owned copy rather than `&Page`'s private `cookies` field
    /// directly, so callers outside this module don't need `Page` (or its private cookie map)
    /// exposed.
    pub fn page_cookies(&self, page_id: u64) -> Vec<(String, String)> {
        self.pages
            .get(&page_id)
            .map(|p| {
                p.cookies
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Evaluate a JavaScript expression on a page, going through the full lift→fold→eval pipeline.
    /// Variable declarations are evaluated individually to populate the substrate's locals store
    /// before the final expression runs.
    pub fn evaluate(&mut self, page_id: u64, js: &str) -> Result<Value, String> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(
                "cannot block inside a running Tokio runtime; use evaluate_async".to_string(),
            );
        }
        tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .map_err(|e| format!("tokio runtime: {e}"))?
            .block_on(self.evaluate_async(page_id, js))
    }

    /// Async evaluation over the Tokio substrate, including queued page timers/events.
    pub async fn evaluate_async(&mut self, page_id: u64, js: &str) -> Result<Value, String> {
        let value = self.evaluate_once(page_id, js)?;
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        pump_runtime_async(page).await?;
        Ok(value)
    }

    /// **Apply a lifted arrow/function to argument Values** — the closure completion. Bind the
    /// params (handling `{x}` destructure → project from the arg record) to local slots, lift
    /// the body with those names in scope, and evaluate. This is how Playwright's InjectedScript
    /// `(injected, {info}) => injected.querySelectorAll(info.parsed, document)…` runs through the
    /// one evaluator — `info`/`injected` are bound locals, member/call chains lift to `local:`
    /// paths the resolver projects (UniversalEncoding: a record is a Term, projection is access).
    pub async fn eval_arrow_async(
        &mut self,
        page_id: u64,
        src: &str,
        args: Vec<Value>,
    ) -> Result<Value, String> {
        use crate::lift::JsExpr;
        let mut params: Vec<String> = Vec::new();
        let mut body: Option<JsExpr> = None;
        for s in parse_js(src).map_err(|e| format!("parse error: {e}"))? {
            if let JsStmt::Expr(JsExpr::ArrowFunction { params: p, body: b }) = s {
                params = p;
                body = Some(*b);
                break;
            }
        }
        let body = match body {
            Some(b) => b,
            None => return self.evaluate_async(page_id, src).await, // not an arrow — plain eval
        };
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        let mut scope: hashtrinity::Table<String, usize> = hashtrinity::Table::new();
        let mut next = 0usize;
        for (i, p) in params.iter().enumerate() {
            let argv = args.get(i).cloned().unwrap_or(Value::Null);
            let pn = p.trim();
            if let Some(inner) = pn.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                // `{ key, key:local }` destructure — bind the local name to arg.key.
                for f in inner.split(',') {
                    let (key, local) = match f.split_once(':') {
                        Some((k, l)) => (k.trim(), l.trim()),
                        None => (f.trim(), f.trim()),
                    };
                    let slot = next;
                    next += 1;
                    scope.put(local.to_string(), slot);
                    page.system.bind(slot, argv.project(key));
                }
            } else {
                let slot = next;
                next += 1;
                scope.put(pn.to_string(), slot);
                page.system.bind(slot, argv);
            }
        }
        // A block body runs statement-by-statement (bind `const`, return the result) — the
        // same loop `evaluate_once` uses, so inner `const elements = …` binds before
        // `return …`. A bare-expression body just evaluates.
        if let crate::lift::JsExpr::Block(stmts) = &body {
            let mut result = Value::Null;
            for stmt in stmts {
                match stmt {
                    JsStmt::Var { name, init } => {
                        let val = match init {
                            Some(e) => eval_arrow_value(page, &mut scope, &mut next, e)?,
                            None => Value::Null,
                        };
                        let slot = next;
                        next += 1;
                        scope.put(name.clone(), slot);
                        page.system.bind(slot, val);
                    }
                    JsStmt::Return(Some(e)) => {
                        return eval_return_value(page, &mut scope, &mut next, e)
                    }
                    JsStmt::Return(None) => return Ok(Value::Null),
                    JsStmt::Expr(e) => {
                        result = eval_arrow_value(page, &mut scope, &mut next, e)?;
                    }
                    _ => {} // If/For/While/Assign — not needed by the InjectedScript ops yet
                }
            }
            return Ok(result);
        }
        eval_arrow_value(page, &mut scope, &mut next, &body)
    }

    fn evaluate_once(&mut self, page_id: u64, js: &str) -> Result<Value, String> {
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;

        let stmts = parse_js(js).map_err(|e| format!("parse error: {e}"))?;
        let mut scope = hashtrinity::Table::new();
        let mut next_idx = 0;

        // If the *only* statement is `return …;` (followed by the parser's trailing
        // Expr(Null) for the semicolon), inline the lift+eval here so the return value
        // actually returns. The side-effect loop below would otherwise ignore the Return
        // (every arm falls into `_ => {}`), leaving the trailing Expr(Null) as the result.
        if stmts.len() == 2
            && matches!(&stmts[0], JsStmt::Return(Some(_)))
            && matches!(&stmts[1], JsStmt::Expr(JsExpr::Null))
        {
            let only = stmts[0].clone();
            if let JsStmt::Return(Some(e)) = only {
                return eval_return_value(page, &mut scope, &mut next_idx, &e);
            }
        }

        // Evaluate all but the last statement for side effects (var declarations populate locals)
        for stmt in &stmts[..stmts.len().saturating_sub(1)] {
            match stmt {
                JsStmt::Var { name, init } => {
                    let val = match init {
                        Some(e) => {
                            let term = lift_expression(e, &mut scope, &mut next_idx)
                                .map_err(|e| format!("lift var init: {e}"))?;
                            eval_page_term(page, &term)
                                .map_err(|e| format!("eval var init: {e}"))?
                        }
                        None => Value::Num(0),
                    };
                    let idx = next_idx;
                    next_idx += 1;
                    scope.put(name.clone(), idx);
                    page.system.bind(idx, val);
                }
                JsStmt::Expr(e) => {
                    let term = lift_expression(e, &mut scope, &mut next_idx)
                        .map_err(|e| format!("lift stmt: {e}"))?;
                    eval_page_term(page, &term).map_err(|e| format!("eval stmt: {e}"))?;
                }
                _ => {}
            }
        }

        // Lift, fold, and eval the last statement as the result
        if let Some(last) = stmts.last() {
            let term = match last {
                JsStmt::Expr(e) => lift_expression(e, &mut scope, &mut next_idx),
                _ => lift_statement(last, &mut scope, &mut next_idx),
            }
            .map_err(|e| format!("lift error: {e}"))?;

            let cone_result = spectral_fold(&term);
            page.cone_stats = Some(cone_result.spectrum.clone());

            if let Some(v) = eval_dom_term(page, &term)? {
                return Ok(v);
            }

            let residual = &cone_result.residual;
            if *residual == Term::Num(0) {
                let collapsed = &cone_result.collapsed;
                if *collapsed != Term::Num(0) {
                    return eval_page_term(page, collapsed).map_err(|e| format!("eval error: {e}"));
                }
                return Ok(Value::Null);
            }

            return eval_page_term(page, residual).map_err(|e| format!("eval error: {e}"));
        }

        Ok(Value::Num(0))
    }

    /// Query a page's DOM via CSS selector, through the substrate.
    pub fn query(&self, page_id: u64, selector: &str) -> Option<String> {
        let page = self.pages.get(&page_id)?;
        let doc = page.document.as_ref()?;

        if let Some(id) = selector.strip_prefix('#') {
            return doc
                .get_element_by_id(id)
                .and_then(|idx| Some(doc.inner_text(idx)));
        }
        if let Some(class) = selector.strip_prefix('.') {
            if let Some(_root_el) = doc.document_element {
                let mut out = String::new();
                doc.walk_children(_root_el, &mut |_, el| {
                    if el.has_class(class) && out.is_empty() {
                        out = el.node.node_value.clone();
                    }
                });
                if !out.is_empty() {
                    return Some(out);
                }
            }
        }
        let tag = selector.trim();
        if !tag.contains(' ') && !tag.contains('.') && !tag.contains('#') {
            if let Some(_root_el) = doc.document_element {
                let ids = doc.get_elements_by_tag_name(tag);
                if let Some(&first) = ids.first() {
                    return Some(doc.inner_text(first));
                }
            }
        }
        None
    }

    /// Return the text of every node matching a CSS selector.  This is the structured-workflow
    /// read surface; it uses the same selector matcher as layout and CDP rather than a second
    /// parser.
    pub fn query_all_text(&self, page_id: u64, selector: &str) -> Vec<String> {
        let Some(doc) = self.pages.get(&page_id).and_then(|p| p.document.as_ref()) else {
            return Vec::new();
        };
        crate::css::select_all(doc, selector)
            .into_iter()
            .map(|idx| doc.inner_text(idx))
            .collect()
    }

    /// Return one optional attribute value per matching node. Missing attributes remain absent
    /// so structured extraction can distinguish them from an explicitly empty attribute.
    pub fn query_all_attr(&self, page_id: u64, selector: &str, attr: &str) -> Vec<Option<String>> {
        let Some(doc) = self.pages.get(&page_id).and_then(|p| p.document.as_ref()) else {
            return Vec::new();
        };
        crate::css::select_all(doc, selector)
            .into_iter()
            .map(|idx| {
                doc.elements
                    .get(idx)
                    .and_then(|e| e.attr(attr))
                    .map(str::to_string)
            })
            .collect()
    }

    /// Current rendered DOM text. This reads the live document after workflow actions rather
    /// than returning the pre-navigation extraction cache.
    pub fn page_text(&self, page_id: u64) -> Option<String> {
        let doc = self.pages.get(&page_id)?.document.as_ref()?;
        doc.document_element.map(|root| doc.inner_text(root))
    }

    /// Get the console output of a page (append-only log).
    pub fn console(&self, page_id: u64) -> Option<&[String]> {
        self.pages
            .get(&page_id)
            .map(|p| p.system.console.as_slice())
    }

    /// Get the spectral fold stats for a page (cone fraction, etc.).
    pub fn cone_stats(&self, page_id: u64) -> Option<&crate::fold::ConeSpectrum> {
        self.pages.get(&page_id)?.cone_stats.as_ref()
    }

    /// Block an origin at the engine level (presence set).
    pub fn block_origin(&mut self, origin: &str) {
        self.syscalls.block_origin(origin);
    }

    /// Close a page and reclaim its substrate.
    pub fn close_page(&mut self, page_id: u64) {
        self.pages.remove(&page_id);
    }

    /// Number of active pages.
    pub fn active_pages(&self) -> usize {
        self.pages.len()
    }

    /// Access a page's url (for CDP frame tree).
    pub fn page_url(&self, page_id: u64) -> Option<&str> {
        self.pages.get(&page_id).map(|p| p.url.as_str())
    }

    /// HTTP status retained by the most recent document navigation.
    pub fn page_status(&self, page_id: u64) -> Option<u16> {
        self.pages.get(&page_id).map(|p| p.last_status)
    }

    /// Response headers retained by the most recent document navigation.
    pub fn page_headers(&self, page_id: u64) -> Option<Vec<(String, String)>> {
        self.pages.get(&page_id).map(|p| p.last_headers.clone())
    }

    /// Access a page's DOM Document (for CDP DOM domain).
    pub fn page_document(&self, page_id: u64) -> Option<&Document> {
        self.pages.get(&page_id)?.document.as_ref()
    }

    /// Set a page's HTML document in-memory (useful for testing or local extraction).
    pub fn set_page_html(&mut self, page_id: u64, html: &str, url: &str) -> Result<(), String> {
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        page.url = url.to_string();
        page.origin = crate::syscall::url_to_origin(url);
        let doc = build_dom_tree(html, url);
        page.document = Some(doc);
        Ok(())
    }

    /// Register a WASM sandbox for a page — the isolated execution context hook.
    /// The module path is registered with the syscall table; actual instantiation
    /// happens at the one cut (`wasm.instantiate`) when the page invokes it.   CITATION-EXEMPT: the WebAssembly JS API, not a declaration
    pub fn wasm_sandbox(&mut self, page_id: u64, module: &str) -> Result<String, String> {
        let page = self.pages.get(&page_id).ok_or("page not found")?;
        let origin = page.origin.clone();
        let result = self
            .syscalls
            .invoke("wasm.instantiate", &[module.into()], &origin)?;
        self.syscalls
            .effects
            .push(crate::syscall::SyscallEffect::Wasm {
                module: module.to_string(),
                origin,
                action: "instantiate".to_string(),
            });
        Ok(result)
    }

    /// The coordinator outcome of the last page operation, or `None` before the
    /// page has been asked to execute anything.
    pub fn last_execution(&self, page_id: u64) -> Option<&ExecutionOutcome> {
        self.pages.get(&page_id)?.last_execution.as_ref()
    }

    /// Take the recorded coordinator outcome, leaving `None` until the next request.
    pub fn take_execution(&mut self, page_id: u64) -> Option<ExecutionOutcome> {
        self.pages.get_mut(&page_id)?.last_execution.take()
    }

    /// The effect log from the syscall table (append-only log).
    pub fn effect_log(&mut self) -> Vec<crate::syscall::SyscallEffect> {
        self.syscalls.drain_effects()
    }
}

/// Execute one requested page operation under the coordinator's plan and record its
/// outcome on the page. `applied` is `None` when the runtime has no implementation
/// for the request, which the coordinator turns into a named refusal; the request
/// itself is never run in that case.
fn execute_requested(
    page: &mut Page,
    operation: RuntimeOperation,
    applied: Option<Result<Value, String>>,
) -> Result<Value, String> {
    let support = match applied {
        Some(_) => ExecutionSupport::Supported,
        None => ExecutionSupport::Unsupported,
    };
    match select_execution(operation, support) {
        ExecutionPlan::Execute(_) => {
            let value = match applied {
                Some(value) => value?,
                None => Value::Null,
            };
            page.last_execution = Some(ExecutionOutcome::Executed { operation });
            Ok(value)
        }
        ExecutionPlan::Refuse { refusal, .. } => {
            page.last_execution = Some(ExecutionOutcome::Refused {
                operation,
                refusal,
            });
            Ok(Value::Null)
        }
    }
}

const DOM_SEP: char = '\x1f';

fn eval_page_term(page: &mut Page, term: &Term) -> Result<Value, String> {
    if let Some(v) = eval_dom_term(page, term)? {
        return Ok(v);
    }
    page.system.eval(term)
}

fn eval_dom_term(page: &mut Page, term: &Term) -> Result<Option<Value>, String> {
    let Some((op, payload)) = dom_prim_payload(term) else {
        return Ok(None);
    };
    let parts: Vec<&str> = payload.split(DOM_SEP).collect();
    let path = parts.first().copied().unwrap_or("");
    let args = &parts[1..];
    let value = match op {
        PrimOp::DomGet => dom_get(page, path),
        PrimOp::DomSet => dom_set(page, path, args.first().copied().unwrap_or("")),
        PrimOp::DomCall => dom_call(page, path, args),
        _ => Ok(Value::Null),
    }?;
    Ok(Some(value))
}

fn dom_prim_payload(term: &Term) -> Option<(PrimOp, &str)> {
    match term {
        Term::App(f, x) => match (f.as_ref(), x.as_ref()) {
            (
                Term::Prim(op @ (PrimOp::DomGet | PrimOp::DomSet | PrimOp::DomCall)),
                Term::Str(s),
            ) => Some((*op, s.as_str())),
            _ => None,
        },
        _ => None,
    }
}

/// Split `target.last_segment` → `(target, last_segment)` for `defined_properties`
/// lookups. The defined-property registry stores entries keyed by
/// `(target_path, prop_name)` — `prop_name` is the LAST identifier after the last `.`
/// in the full property path. Used by `dom_get` to recognize `Object.defineProperty`
/// mutations.
fn split_path_property(path: &str) -> Option<(String, String)> {
    let idx = path.rfind('.')?;
    Some((path[..idx].to_string(), path[idx + 1..].to_string()))
}

fn dom_get(page: &mut Page, path: &str) -> Result<Value, String> {
    if let Some(v) = location_dispatch(page, path, &[]) {
        return Ok(v);
    }
    if let Some(v) = storage_dispatch(page, path, &[]) {
        return Ok(v);
    }
    if let Some(v) = history_dispatch(page, path, &[]) {
        return Ok(v);
    }

    // `Object.defineProperty` mutations — stealth-injection sets `navigator.webdriver`,
    // `navigator.plugins`, `navigator.languages` etc. by calling defineProperty. If a
    // descriptor was registered, return its `value` (or undefined for getter-only).
    // `__null__` is the sentinel `dom_call` writes when the getter body was the JS literal
    // `undefined` — the runtime otherwise can't tell apart "value really is the empty
    // string" from "value is undefined" without a marker.
    if let Some((prop, key)) = split_path_property(path) {
        if let Some(entry) = page.defined_properties.get(&(prop.clone(), key.clone())) {
            return Ok(match &entry.value {
                None => Value::Null,
                Some(v) if v == "__null__" => Value::Null,
                Some(v) => Value::Str(v.clone()),
            });
        }
    }

    match path {
        "document.title" => {
            return Ok(Value::Str(
                page.document
                    .as_ref()
                    .map(|d| d.title.clone())
                    .unwrap_or_default(),
            ))
        }
        "document.cookie" => return Ok(Value::Str(cookie_string(&page.cookies))),
        "document.characterSet" | "document.charset" => {
            return Ok(Value::Str(
                page.document
                    .as_ref()
                    .map(|d| d.character_set.clone())
                    .unwrap_or_else(|| "UTF-8".to_string()),
            ));
        }
        "navigator.userAgent" => return Ok(Value::Str(page_user_agent(page))),
        "navigator.webdriver" => return Ok(Value::Null),
        "navigator.platform" => return Ok(Value::Str(page.stealth.platform.clone())),
        "navigator.languages" => return Ok(Value::Str("[\"en-US\",\"en\"]".to_string())),
        "navigator.plugins.length" => {
            return Ok(Value::Num(if page.stealth.is_enabled() { 3 } else { 0 }))
        }
        "screen.width" => return Ok(Value::Num(1920)),
        "screen.height" => return Ok(Value::Num(1080)),
        "screen.availHeight" => return Ok(Value::Num(1040)),
        "screen.availWidth" => return Ok(Value::Num(1920)),
        _ => {}
    }

    // querySelectorAll(sel).length / .item access — the DOM-Web select read. `.length` is
    // the count (preduce); `.item(i)`/`[i]` resolves to that node. ONE select primitive.
    if let Some(rest) = path.strip_prefix("document.querySelectorAll(") {
        if let Some(end) = rest.find(')') {
            let sel = &rest[..end];
            let field = rest[end + 1..].trim_start_matches('.');
            if let Some(doc) = page.document.as_ref() {
                let nodes = query_selector_all_idx(doc, sel);
                if field == "length" {
                    return Ok(Value::Num(nodes.len() as i64));
                }
                if let Some(i) = field
                    .strip_prefix("item(")
                    .and_then(|s| s.strip_suffix(')'))
                    .and_then(|s| s.trim().parse::<usize>().ok())
                {
                    return Ok(nodes
                        .get(i)
                        .map(|n| Value::Str(format!("node:{n}")))
                        .unwrap_or(Value::Null));
                }
            }
        }
    }

    // Member/index access on a bound record/list local — projection + indexing
    // (`info.parsed`, `elements.length`, `elements[0]`). GATED to Record/List locals, so
    // node-ref (`node:i`) locals fall through untouched (the DOM-mutation tests).
    if let Some(rest) = path.strip_prefix("local:") {
        let split = rest.find(['.', '[']).unwrap_or(rest.len());
        if let Ok(idx) = rest[..split].parse::<usize>() {
            if let Some(v) = page.system.get_local(idx).cloned() {
                if matches!(v, Value::Record(_) | Value::List(_)) {
                    return Ok(resolve_accessor(&v, &rest[split..]));
                }
            }
        }
    }

    if let Some((idx, field)) = resolve_dom_field(page, path) {
        let doc = page.document.as_ref().unwrap();
        return match field {
            "" => Ok(Value::Str(format!("node:{idx}"))),
            "innerText" | "textContent" => Ok(Value::Str(element_text(doc, idx))),
            "innerHTML" => Ok(Value::Str(doc.inner_html(idx))),
            "id" => Ok(Value::Str(
                doc.elements
                    .get(idx)
                    .and_then(|e| e.id.clone())
                    .unwrap_or_default(),
            )),
            "className" => Ok(Value::Str(
                doc.elements
                    .get(idx)
                    .and_then(|e| e.attr("class").map(str::to_string))
                    .unwrap_or_default(),
            )),
            _ => Ok(Value::Str(
                doc.elements
                    .get(idx)
                    .and_then(|e| e.attr(field).map(str::to_string))
                    .unwrap_or_default(),
            )),
        };
    }

    Ok(Value::Null)
}

fn resolve_dom_val(page: &mut Page, value: &str) -> String {
    if let Some(pos) = value.find("navigator.") {
        let (prefix, prop) = (&value[..pos], &value[pos..]);
        let s = match dom_get(page, prop).unwrap_or(Value::Null) {
            Value::Str(s) => s,
            Value::Num(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            _ => "undefined".to_string(),
        };
        format!("{prefix}{s}")
    } else {
        value.to_string()
    }
}

/// Route a property assignment through the coordinator: a field the runtime
/// implements is a named `dom_mutation`, and any other path is a named refusal
/// instead of a silent null.
fn dom_set(page: &mut Page, path: &str, value: &str) -> Result<Value, String> {
    let applied = dom_set_field(page, path, value).map(Ok);
    execute_requested(page, RuntimeOperation::DomMutation, applied)
}

/// The assignment paths the runtime implements. `None` marks a path with no
/// implementation, which `dom_set` reports as a refusal.
fn dom_set_field(page: &mut Page, path: &str, value: &str) -> Option<Value> {
    if path == "document.title" {
        let title_val = resolve_dom_val(page, value);
        let url = page.url.clone();
        page.document
            .get_or_insert_with(|| crate::dom::Document::new(&url))
            .title = title_val.clone();
        return Some(Value::Str(title_val));
    }

    match path {
        "document.cookie" => {
            set_cookie_pair(&mut page.cookies, value);
            return Some(Value::Str(value.to_string()));
        }
        "location.href" | "window.location.href" => {
            navigate_to(page, value, false);
            return Some(Value::Str(page.url.clone()));
        }
        _ => {}
    }

    if let Some((idx, field)) = resolve_dom_field(page, path) {
        if let Some(doc) = page.document.as_mut() {
            match field {
                "innerText" | "textContent" => doc.set_text_content(idx, value),
                "innerHTML" => set_inner_html(doc, idx, value, &page.url),
                "id" => {
                    if let Some(el) = doc.elements.get_mut(idx) {
                        el.set_attr("id", value);
                        doc.id_map.put(value.to_string(), idx);
                    }
                }
                "className" => {
                    if let Some(el) = doc.elements.get_mut(idx) {
                        el.set_attr("class", value);
                        el.class_list.clear();
                        el.parse_class_attr();
                    }
                }
                attr if attr.starts_with("dataset.") => {
                    let key = attr.trim_start_matches("dataset.");
                    let attr = format!("data-{}", js_prop_to_attr(key));
                    if let Some(el) = doc.elements.get_mut(idx) {
                        el.set_attr(&attr, value);
                    }
                }
                attr => {
                    if let Some(el) = doc.elements.get_mut(idx) {
                        el.set_attr(attr, value);
                    }
                }
            }
        }
        return Some(Value::Str(value.to_string()));
    }

    None
}

/// Replace an element's children with a parsed HTML fragment.  The browser
/// substrate intentionally has no stringly DOM shortcut: fragments are parsed
/// into the same `Document` graph used by navigation, then cloned under the
/// target node so subsequent selector extraction sees the post-click state.
fn set_inner_html(doc: &mut Document, parent: usize, html: &str, base_url: &str) {
    let parsed = build_dom_tree(html, base_url);
    if let Some(target) = doc.elements.get_mut(parent) {
        target.node.children.clear();
        target.inner_html.clear();
    }
    let roots: Vec<usize> = parsed
        .elements
        .iter()
        .enumerate()
        .filter_map(|(idx, element)| element.node.parent.is_none().then_some(idx))
        .collect();
    for root in roots {
        clone_fragment_element(doc, &parsed, root, parent);
    }
}

fn clone_fragment_element(
    dst: &mut Document,
    src: &Document,
    src_idx: usize,
    parent: usize,
) -> usize {
    let source = &src.elements[src_idx];
    let new_idx = dst.create_element(&source.tag_name);
    for (key, value) in &source.attributes {
        dst.elements[new_idx].set_attr(key, value);
    }
    dst.elements[new_idx].parse_class_attr();
    dst.append_child(parent, new_idx);
    let children = source.node.children.clone();
    for child in children {
        match child {
            ChildRef::Element(child_idx) => {
                clone_fragment_element(dst, src, child_idx, new_idx);
            }
            ChildRef::Text(text_idx) => {
                if let Some(text) = src.nodes.get(text_idx) {
                    let idx = dst.create_text_node(&text.node_value);
                    dst.append_text_child(new_idx, idx);
                }
            }
        }
    }
    new_idx
}

fn dom_call(page: &mut Page, path: &str, args: &[&str]) -> Result<Value, String> {
    // InjectedScript / DOM select: `<anything>.querySelectorAll(selector, root)` is the
    // DOM-Web select — resolve the selector (a literal, or the css inside a bound
    // `info.parsed` record) and return the matching node List. ONE select, any caller
    // (document or Playwright's `injected`).
    if path.ends_with("querySelectorAll") || path.contains(".querySelectorAll") {
        let css = args
            .first()
            .map(|a| resolve_css(page, a))
            .unwrap_or_default();
        let nodes = page
            .document
            .as_ref()
            .map(|d| query_selector_all_idx(d, &css))
            .unwrap_or_default();
        return Ok(Value::List(
            nodes
                .into_iter()
                .map(|n| Value::Str(format!("node:{n}")))
                .collect(),
        ));
    }
    // injected.eval(callbackText) — the universal lift, recursively: return the callback
    // function SOURCE as a value (a closure carrying its source), applied later by the caller
    // (Bridge: `eval` is an open boundary closed by `apply` to universalLift; translation IS
    // application). Scoped to a `local:` (injected) so it can't shadow other `.eval` paths.
    if path.starts_with("local:") && path.ends_with(".eval") {
        return Ok(Value::Str(
            args.first()
                .map(|a| resolve_str(page, a))
                .unwrap_or_default(),
        ));
    }
    // injected.querySelector(parsed, root, strict) — single-element resolve, scoped to the
    // injected local so it never shadows document.querySelector / node-ref paths.
    if path.starts_with("local:") && path.ends_with(".querySelector") {
        let css = args
            .first()
            .map(|a| resolve_css(page, a))
            .unwrap_or_default();
        let first = page
            .document
            .as_ref()
            .and_then(|d| query_selector_all_idx(d, &css).first().copied());
        return Ok(first
            .map(|n| Value::Str(format!("node:{n}")))
            .unwrap_or(Value::Null));
    }
    // InjectedScript bookkeeping methods — no-ops that return the input/empty.
    if path.contains("checkDeprecatedSelectorUsage") || path.contains("markTargetElements") {
        return Ok(Value::Null);
    }
    match path {
        "document.createElement" => {
            return Ok(document_create(
                page,
                NodeKind::Element,
                args.first().copied().unwrap_or("div"),
            ));
        }
        "document.createTextNode" => {
            return Ok(document_create(
                page,
                NodeKind::Text,
                args.first().copied().unwrap_or(""),
            ));
        }
        "document.getElementById" => {
            return Ok(document_query(
                page,
                QueryBy::Id,
                args.first().copied().unwrap_or(""),
            ));
        }
        "document.querySelector" => {
            return Ok(document_query(
                page,
                QueryBy::Selector,
                args.first().copied().unwrap_or(""),
            ));
        }
        _ => {}
    }

    if let Some(v) = storage_dispatch(page, path, args) {
        return Ok(v);
    }
    if let Some(v) = history_dispatch(page, path, args) {
        return Ok(v);
    }
    if let Some(v) = location_dispatch(page, path, args) {
        return Ok(v);
    }

    // The runtime's support set decides the plan: a node action mutates the page,
    // the remaining implemented paths invoke a page function, and a path with no
    // implementation is recorded as a named refusal instead of a bare null.
    let node_action = NODE_ACTIONS
        .iter()
        .find_map(|(suf, act)| path.strip_suffix(suf).map(|p| (p, *act)));
    let operation = if node_action.is_some() {
        RuntimeOperation::DomMutation
    } else {
        RuntimeOperation::DomInvocation
    };
    let applied = match node_action {
        Some((target_path, action)) => Some(node_action_dispatch(page, target_path, action, args)),
        None => dom_call_tail(page, path, args),
    };
    execute_requested(page, operation, applied)
}

/// The remaining call paths the runtime implements. `None` marks a path with no
/// implementation, which `dom_call` reports as a refusal.
fn dom_call_tail(page: &mut Page, path: &str, args: &[&str]) -> Option<Result<Value, String>> {
    match path {
        "Object.defineProperty" => Some(Ok(apply_define_property(page, args))),
        "setTimeout" | "window.setTimeout" => {
            let callback = args.first().copied().unwrap_or("");
            let delay_ms = args.get(1).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            Some(set_timeout(page, callback, delay_ms))
        }
        "requestAnimationFrame" | "window.requestAnimationFrame" => {
            let callback = args.first().copied().unwrap_or("");
            Some(set_timeout(page, callback, 16))
        }
        "clearTimeout"
        | "window.clearTimeout"
        | "cancelAnimationFrame"
        | "window.cancelAnimationFrame" => {
            if let Some(id) = args.first().and_then(|s| resolve_timer_id(page, s)) {
                page.timer_rotors.remove(&id);
            }
            Some(Ok(Value::Null))
        }
        _ => None,
    }
}

/// `Object.defineProperty(target, prop, descriptor)` — store the descriptor on the page.
fn apply_define_property(page: &mut Page, args: &[&str]) -> Value {
    let target = args.first().copied().unwrap_or("");
    let prop = args.get(1).copied().unwrap_or("");
    let descriptor = args.get(2).copied().unwrap_or("");
    if !target.is_empty() && !prop.is_empty() {
        let mut entry = PropertyDescriptor::default();
        // Parse `key:value, key:value` pairs from the descriptor. The descriptor
        // from the lift looks like `{get:Null}` or `{get:"Win32"}` — wrap-strip
        // before splitting because the leading `{` would otherwise bind to the first
        // `get` key (giving "{get" as key and "..." as value).
        let body = descriptor.trim();
        let body = body.strip_prefix('{').unwrap_or(body);
        let body = body.strip_suffix('}').unwrap_or(body);
        // Walk key:value pairs without splitting commas inside array/object literals.
        for key in ["get", "set", "value", "writable"] {
            let key_prefix = format!("{key}:");
            if let Some(start) = body.find(&key_prefix) {
                let v_start = start + key_prefix.len();
                // The value runs from v_start to the next known key prefix (or end).
                let mut v_end = body.len();
                for next in &["get:", "set:", "value:", "writable:"] {
                    if *next == key_prefix {
                        continue;
                    }
                    if let Some(p) = body[v_start..].find(next) {
                        let abs = v_start + p;
                        if abs < v_end {
                            v_end = abs;
                        }
                    }
                }
                let v = body[v_start..v_end].trim().to_string();
                match key {
                    "get" => entry.get_source = Some(v),
                    "set" => entry.set_source = Some(v),
                    "value" => entry.value = Some(v),
                    "writable" => entry.writable = matches!(v.as_str(), "true" | "1"),
                    _ => {}
                }
            }
        }
        // For the common stealth pattern `get: () => <literal>` — resolve the
        // literal eagerly so subsequent `navigator.webdriver` / `navigator.platform`
        // reads return a real value. The body string from the lift is the JS source
        // of the arrow's body expression. `js_expr_source` emits:
        //   - `Null` (the bare keyword for JsExpr::Null — `undefined` in arrow body)
        //   - `"Win32"` (a JSON-style string with surrounding quotes for Str literals)
        //   - `[a,b,c]` (array literals) and `{a:1,b:2}` (object literals)
        // Anything else (function calls, arithmetic) is left as a getter-only entry
        // whose reads return Null.
        if entry.get_source.is_some() && entry.value.is_none() {
            let body = entry.get_source.as_deref().unwrap_or("");
            let stripped = body.trim();
            if stripped == "Null" {
                entry.value = Some("__null__".to_string());
            } else if stripped.starts_with('"') && stripped.ends_with('"') && stripped.len() >= 2 {
                entry.value = Some(stripped[1..stripped.len() - 1].to_string());
            } else if stripped.starts_with('\'') && stripped.ends_with('\'') && stripped.len() >= 2 {
                entry.value = Some(stripped[1..stripped.len() - 1].to_string());
            } else if stripped.starts_with('[') && stripped.ends_with(']') {
                entry.value = Some(stripped.to_string());
            } else if stripped.starts_with('{') && stripped.ends_with('}') {
                entry.value = Some(stripped.to_string());
            }
        }
        page.defined_properties
            .insert((target.to_string(), prop.to_string()), entry);
    }
    Value::Null
}

fn page_document_mut(page: &mut Page) -> &mut Document {
    let base = page.url.clone();
    page.document.get_or_insert_with(|| Document::new(&base))
}

fn storage_get(
    storage: &HashMap<String, String>, // LOOP-EXEMPT: .remove() needed
    key: Option<&str>,
) -> Value {
    key.and_then(|k| storage.get(k).cloned())
        .map(Value::Str)
        .unwrap_or(Value::Null)
}

fn storage_set(
    storage: &mut HashMap<String, String>, // LOOP-EXEMPT: .remove() needed
    args: &[&str],
) {
    if let Some(key) = args.first() {
        let value = args.get(1).copied().unwrap_or("");
        storage.insert((*key).to_string(), value.to_string());
    }
}

fn storage_key(
    storage: &HashMap<String, String>, // LOOP-EXEMPT: .keys() used
    idx: Option<&str>,
) -> Value {
    let Some(idx) = idx.and_then(|s| s.parse::<usize>().ok()) else {
        return Value::Null;
    };
    let mut keys = storage.keys().cloned().collect::<Vec<_>>();
    keys.sort();
    keys.get(idx)
        .cloned()
        .map(Value::Str)
        .unwrap_or(Value::Null)
}

/// The cookie jar. Same std type as [`StorageMap`] and exempt for the same reason (`iter`/`keys`
/// over a live map), but aliased separately so the name still says what it holds.
type CookieJar = HashMap<String, String>; // LOOP-EXEMPT: iter/keys

fn cookie_string(cookies: &CookieJar) -> String {
    let mut pairs = cookies
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>();
    pairs.sort();
    pairs.join("; ")
}

fn set_cookie_pair(
    cookies: &mut HashMap<String, String>, // LOOP-EXEMPT: .remove()
    raw: &str,
) {
    let Some(first) = raw.split(';').next() else {
        return;
    };
    let Some((key, value)) = first.split_once('=') else {
        return;
    };
    let key = key.trim();
    if key.is_empty() {
        return;
    }
    cookies.insert(key.to_string(), value.trim().to_string());
}

fn page_push_history(page: &mut Page, url: &str) {
    if page
        .history
        .get(page.history_index)
        .is_some_and(|current| current == url)
    {
        return;
    }
    let keep = page.history_index.saturating_add(1);
    page.history.truncate(keep);
    page.history.push(url.to_string());
    page.history_index = page.history.len().saturating_sub(1);
}

fn page_replace_history(page: &mut Page, url: &str) {
    if page.history.is_empty() {
        page.history.push(url.to_string());
        page.history_index = 0;
    } else if let Some(current) = page.history.get_mut(page.history_index) {
        *current = url.to_string();
    }
}

fn history_delta(page: &mut Page, delta: isize) {
    let next = if delta.is_negative() {
        page.history_index.saturating_sub(delta.unsigned_abs())
    } else {
        page.history_index
            .saturating_add(delta as usize)
            .min(page.history.len().saturating_sub(1))
    };
    page.history_index = next;
    if let Some(url) = page.history.get(next).cloned() {
        page.url = url;
        page.origin = crate::syscall::url_to_origin(&page.url);
    }
}

fn resolve_page_url(base: &str, value: &str) -> String {
    if value.starts_with("http://") || value.starts_with("https://") {
        return value.to_string();
    }
    let origin = crate::syscall::url_to_origin(base);
    if value.starts_with('/') {
        return format!("{origin}{value}");
    }
    let prefix = base.rsplit_once('/').map(|(p, _)| p).unwrap_or(base);
    format!("{prefix}/{value}")
}

fn location_pathname(url: &str) -> String {
    let without_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let path = without_scheme
        .find('/')
        .map(|idx| &without_scheme[idx..])
        .unwrap_or("/");
    let path = path.split(['?', '#']).next().unwrap_or(path);
    if path.is_empty() {
        "/".to_string()
    } else {
        path.to_string()
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// HOST DISPATCH — cancelling signals folded to one primitive per interface
// ─────────────────────────────────────────────────────────────────────────────

/// `Page`'s storage maps are std `HashMap`s (`.remove()`/`.clear()` on a live &mut), so the
/// alias carries the exemption on a line short enough that rustfmt cannot displace the marker —
/// the trailing comment on the old 98-char signature is exactly what the 2026-08-11 fmt sweep
/// pushed into the body, turning an annotated line back into a counted violation.
type StorageMap = HashMap<String, String>; // LOOP-EXEMPT: .remove()/.clear()

fn storage_target<'a>(page: &'a mut Page, path: &str) -> Option<&'a mut StorageMap> {
    if path.starts_with("localStorage") || path.starts_with("window.localStorage") {
        Some(&mut page.local_storage)
    } else if path.starts_with("sessionStorage") || path.starts_with("window.sessionStorage") {
        Some(&mut page.session_storage)
    } else {
        None
    }
}

fn storage_dispatch(page: &mut Page, path: &str, args: &[&str]) -> Option<Value> {
    let target = storage_target(page, path)?;
    let method = path.rsplit_once('.')?.1;
    Some(match method {
        "getItem" => storage_get(target, args.first().copied()),
        "setItem" => {
            storage_set(target, args);
            Value::Null
        }
        "removeItem" => {
            if let Some(key) = args.first() {
                target.remove(*key);
            }
            Value::Null
        }
        "clear" => {
            target.clear();
            Value::Null
        }
        "key" => storage_key(target, args.first().copied()),
        "length" => Value::Num(target.len() as i64),
        _ => return None,
    })
}

fn navigate_to(page: &mut Page, url: &str, replace: bool) {
    page.url = resolve_page_url(&page.url, url);
    page.origin = crate::syscall::url_to_origin(&page.url);
    let current = page.url.clone();
    if replace {
        page_replace_history(page, &current);
    } else {
        page_push_history(page, &current);
    }
}

fn history_dispatch(page: &mut Page, path: &str, args: &[&str]) -> Option<Value> {
    if !path.starts_with("history") && !path.starts_with("window.history") {
        return None;
    }
    let method = path.rsplit_once('.')?.1;
    Some(match method {
        "length" => Value::Num(page.history.len() as i64),
        "state" => Value::Null,
        "back" => {
            history_delta(page, -1);
            Value::Null
        }
        "forward" => {
            history_delta(page, 1);
            Value::Null
        }
        "pushState" => {
            if let Some(url) = args.get(2).copied().filter(|u| !u.is_empty()) {
                navigate_to(page, url, false);
            }
            Value::Null
        }
        "replaceState" => {
            if let Some(url) = args.get(2).copied().filter(|u| !u.is_empty()) {
                navigate_to(page, url, true);
            }
            Value::Null
        }
        _ => return None,
    })
}

fn location_dispatch(page: &mut Page, path: &str, args: &[&str]) -> Option<Value> {
    if !path.starts_with("location") && !path.starts_with("window.location") {
        return None;
    }
    let method = path.rsplit_once('.')?.1;
    Some(match method {
        "href" => Value::Str(page.url.clone()),
        "pathname" => Value::Str(location_pathname(&page.url)),
        "origin" => Value::Str(crate::syscall::url_to_origin(&page.url)),
        "assign" => {
            navigate_to(page, args.first().copied().unwrap_or(""), false);
            Value::Null
        }
        "replace" => {
            navigate_to(page, args.first().copied().unwrap_or(""), true);
            Value::Null
        }
        _ => return None,
    })
}

#[derive(Clone, Copy)]
enum NodeKind {
    Element,
    Text,
}

impl NodeKind {
    fn prefix(self) -> &'static str {
        match self {
            NodeKind::Element => "node",
            NodeKind::Text => "text",
        }
    }
}

fn document_create(page: &mut Page, kind: NodeKind, arg: &str) -> Value {
    let doc = page_document_mut(page);
    let idx = match kind {
        NodeKind::Element => doc.create_element(arg),
        NodeKind::Text => doc.create_text_node(arg),
    };
    Value::Str(format!("{}:{idx}", kind.prefix()))
}

#[derive(Clone, Copy)]
enum QueryBy {
    Id,
    Selector,
}

fn document_query(page: &Page, by: QueryBy, selector: &str) -> Value {
    let Some(doc) = page.document.as_ref() else {
        return Value::Null;
    };
    let idx = match by {
        QueryBy::Id => doc.get_element_by_id(selector),
        QueryBy::Selector => query_selector_idx(doc, selector),
    };
    idx.map(|i| Value::Str(format!("node:{i}")))
        .unwrap_or(Value::Null)
}

#[derive(Clone, Copy)]
enum NodeAction {
    GetAttr,
    SetAttr,
    AppendChild,
    RemoveChild,
    ClassListAdd,
    ClassListRemove,
    ClassListContains,
    AddEventListener,
    DispatchEvent,
    Click,
}

const NODE_ACTIONS: &[(&str, NodeAction)] = &[
    (".getAttribute", NodeAction::GetAttr),
    (".setAttribute", NodeAction::SetAttr),
    (".appendChild", NodeAction::AppendChild),
    (".removeChild", NodeAction::RemoveChild),
    (".classList.add", NodeAction::ClassListAdd),
    (".classList.remove", NodeAction::ClassListRemove),
    (".classList.contains", NodeAction::ClassListContains),
    (".addEventListener", NodeAction::AddEventListener),
    (".dispatchEvent", NodeAction::DispatchEvent),
    (".click", NodeAction::Click),
];

fn node_action_dispatch(
    page: &mut Page,
    target_path: &str,
    action: NodeAction,
    args: &[&str],
) -> Result<Value, String> {
    match action {
        NodeAction::GetAttr => {
            let Some((idx, _)) = resolve_dom_field(page, target_path) else {
                return Ok(Value::Null);
            };
            let attr = args.first().copied().unwrap_or("");
            let Some(doc) = page.document.as_ref() else {
                return Ok(Value::Null);
            };
            Ok(Value::Str(
                doc.elements
                    .get(idx)
                    .and_then(|e| e.attr(attr).map(str::to_string))
                    .unwrap_or_default(),
            ))
        }
        NodeAction::SetAttr => {
            let attr = args.first().copied().unwrap_or("");
            let value = args.get(1).copied().unwrap_or("");
            let set_path = format!("{target_path}.{attr}");
            dom_set(page, &set_path, value)
        }
        NodeAction::AppendChild => {
            let Some((parent, _)) = resolve_dom_field(page, target_path) else {
                return Ok(Value::Null);
            };
            let Some(child) = args.first().and_then(|arg| resolve_dom_ref(page, arg)) else {
                return Ok(Value::Null);
            };
            if let Some(doc) = page.document.as_mut() {
                match child {
                    ChildRef::Element(idx) => doc.append_child(parent, idx),
                    ChildRef::Text(idx) => doc.append_text_child(parent, idx),
                }
            }
            Ok(dom_ref_value(child))
        }
        NodeAction::RemoveChild => {
            let Some((parent, _)) = resolve_dom_field(page, target_path) else {
                return Ok(Value::Null);
            };
            let Some(child) = args.first().and_then(|arg| resolve_dom_ref(page, arg)) else {
                return Ok(Value::Null);
            };
            let removed =
                if let (Some(doc), ChildRef::Element(idx)) = (page.document.as_mut(), child) {
                    doc.remove_child(parent, idx)
                } else {
                    false
                };
            Ok(Value::Bool(removed))
        }
        NodeAction::ClassListAdd => {
            let class = args.first().copied().unwrap_or("");
            class_list_update(page, target_path, class, ClassListOp::Add)
        }
        NodeAction::ClassListRemove => {
            let class = args.first().copied().unwrap_or("");
            class_list_update(page, target_path, class, ClassListOp::Remove)
        }
        NodeAction::ClassListContains => {
            let class = args.first().copied().unwrap_or("");
            class_list_update(page, target_path, class, ClassListOp::Contains)
        }
        NodeAction::AddEventListener => {
            let event = args.first().copied().unwrap_or("");
            let callback = args.get(1).copied().unwrap_or("");
            add_event_listener(page, target_path, event, callback)
        }
        NodeAction::DispatchEvent => {
            let event = args.first().copied().unwrap_or("");
            dispatch_event(page, target_path, event)?;
            Ok(Value::Bool(true))
        }
        NodeAction::Click => {
            dispatch_event(page, target_path, "click")?;
            Ok(Value::Null)
        }
    }
}

fn dom_ref_value(child: ChildRef) -> Value {
    match child {
        ChildRef::Element(idx) => Value::Str(format!("node:{idx}")),
        ChildRef::Text(idx) => Value::Str(format!("text:{idx}")),
    }
}

fn resolve_dom_ref(page: &Page, raw: &str) -> Option<ChildRef> {
    let value = resolve_arg_value(page, raw);
    if let Some(idx) = value.strip_prefix("node:").and_then(|s| s.parse().ok()) {
        return Some(ChildRef::Element(idx));
    }
    if let Some(idx) = value.strip_prefix("text:").and_then(|s| s.parse().ok()) {
        return Some(ChildRef::Text(idx));
    }
    None
}

fn resolve_arg_value(page: &Page, raw: &str) -> String {
    if let Some(idx) = raw
        .strip_prefix("local:")
        .and_then(|s| s.parse::<usize>().ok())
    {
        return match page.system.get_local(idx) {
            Some(Value::Str(s)) => s.clone(),
            Some(Value::Num(n)) => n.to_string(),
            Some(Value::Bool(b)) => b.to_string(),
            _ => String::new(),
        };
    }
    raw.to_string()
}

fn resolve_timer_id(page: &Page, raw: &str) -> Option<u64> {
    resolve_arg_value(page, raw).parse::<u64>().ok()
}

fn js_prop_to_attr(prop: &str) -> String {
    let mut out = String::new();
    for c in prop.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

enum ClassListOp {
    Add,
    Remove,
    Contains,
}

fn class_list_update(
    page: &mut Page,
    target_path: &str,
    class: &str,
    op: ClassListOp,
) -> Result<Value, String> {
    let Some((idx, _)) = resolve_dom_field(page, target_path) else {
        return Ok(Value::Null);
    };
    let Some(doc) = page.document.as_mut() else {
        return Ok(Value::Null);
    };
    let Some(el) = doc.elements.get_mut(idx) else {
        return Ok(Value::Null);
    };
    match op {
        ClassListOp::Add => {
            el.add_class(class);
            let mut classes = el
                .attr("class")
                .unwrap_or("")
                .split_whitespace()
                .map(str::to_string)
                .collect::<Vec<_>>();
            if !classes.iter().any(|c| c == class) {
                classes.push(class.to_string());
            }
            el.set_attr("class", &classes.join(" "));
            Ok(Value::Null)
        }
        ClassListOp::Remove => {
            el.remove_class(class);
            let classes = el
                .attr("class")
                .unwrap_or("")
                .split_whitespace()
                .filter(|c| *c != class)
                .collect::<Vec<_>>()
                .join(" ");
            el.set_attr("class", &classes);
            Ok(Value::Null)
        }
        ClassListOp::Contains => Ok(Value::Bool(el.has_class(class))),
    }
}

fn add_event_listener(
    page: &mut Page,
    target_path: &str,
    event: &str,
    callback: &str,
) -> Result<Value, String> {
    let target = event_target_id(page, target_path);
    let key = event_key(&target, event);
    page.event_rotors
        .insert_with(key, callback.to_string(), |new, mut old| {
            if !old.is_empty() && !new.is_empty() {
                old.push('\x1e');
            }
            old.push_str(&new);
            old
        });
    Ok(Value::Null)
}

fn dispatch_event(page: &mut Page, target_path: &str, event: &str) -> Result<(), String> {
    let target = event_target_id(page, target_path);
    let _ = page.event_tx.send(PageEvent {
        target,
        event: event.to_string(),
    });

    drain_runtime(page)
}

fn set_timeout(page: &mut Page, callback: &str, delay_ms: u64) -> Result<Value, String> {
    let id = page.next_timer_id;
    page.next_timer_id = page.next_timer_id.wrapping_add(1).max(1);
    page.timer_rotors.insert(id, callback.to_string());
    let tx = page.timer_tx.clone();

    if tokio::runtime::Handle::try_current().is_ok() {
        tokio::spawn(async move {
            if delay_ms > 0 {
                time::sleep(time::Duration::from_millis(delay_ms)).await;
            }
            let _ = tx.send(TimerEvent { id });
        });
    } else {
        let _ = tx.send(TimerEvent { id });
    }

    Ok(Value::Num(id as i64))
}

fn drain_runtime(page: &mut Page) -> Result<(), String> {
    while let Ok(ev) = page.event_rx.try_recv() {
        run_page_event(page, ev)?;
    }
    while let Ok(timer) = page.timer_rx.try_recv() {
        run_timer_event(page, timer)?;
    }
    Ok(())
}

async fn pump_runtime_async(page: &mut Page) -> Result<(), String> {
    drain_runtime(page)?;

    let deadline = time::sleep(time::Duration::from_millis(250));
    tokio::pin!(deadline);

    while !page.timer_rotors.is_empty() {
        tokio::select! {
            _ = &mut deadline => break,
            maybe_event = page.event_rx.recv() => {
                let Some(ev) = maybe_event else { break };
                run_page_event(page, ev)?;
                drain_runtime(page)?;
            }
            maybe_timer = page.timer_rx.recv() => {
                let Some(timer) = maybe_timer else { break };
                run_timer_event(page, timer)?;
                drain_runtime(page)?;
            }
        }
    }

    Ok(())
}

fn run_page_event(page: &mut Page, ev: PageEvent) -> Result<(), String> {
    run_inline_event(page, &ev.target, &ev.event)?;
    if let Some(rotor) = page
        .event_rotors
        .get(&event_key(&ev.target, &ev.event))
        .cloned()
    {
        for callback in rotor.split('\x1e').filter(|s| !s.trim().is_empty()) {
            run_event_script(page, callback)?;
        }
    }
    Ok(())
}

fn run_timer_event(page: &mut Page, timer: TimerEvent) -> Result<(), String> {
    if let Some(callback) = page.timer_rotors.remove(&timer.id) {
        run_event_script(page, &callback)?;
    }
    Ok(())
}

fn run_inline_event(page: &mut Page, target: &str, event: &str) -> Result<(), String> {
    let attr = format!("on{event}");
    let Some(idx) = target
        .strip_prefix("node:")
        .and_then(|s| s.parse::<usize>().ok())
    else {
        return Ok(());
    };
    let script = page
        .document
        .as_ref()
        .and_then(|doc| doc.elements.get(idx))
        .and_then(|el| el.attr(&attr))
        .map(str::to_string);
    if let Some(script) = script {
        run_event_script(page, &script)?;
    }
    Ok(())
}

fn run_event_script(page: &mut Page, js: &str) -> Result<Value, String> {
    let stmts = parse_js(js).map_err(|e| format!("parse event: {e}"))?;
    let mut scope = hashtrinity::Table::new();
    let mut next_idx = 0;
    let mut out = Value::Null;
    for stmt in &stmts {
        let term = match stmt {
            JsStmt::Expr(e) => lift_expression(e, &mut scope, &mut next_idx),
            _ => lift_statement(stmt, &mut scope, &mut next_idx),
        }
        .map_err(|e| format!("lift event: {e}"))?;
        out = eval_page_term(page, &term).map_err(|e| format!("eval event: {e}"))?;
    }
    Ok(out)
}

fn event_target_id(page: &Page, target_path: &str) -> String {
    if let Some((idx, _)) = resolve_dom_field(page, target_path) {
        format!("node:{idx}")
    } else if target_path == "document" || target_path == "window" {
        target_path.to_string()
    } else {
        target_path.to_string()
    }
}

fn event_key(target: &str, event: &str) -> String {
    format!("{target}\x1f{event}")
}

fn page_user_agent(page: &Page) -> String {
    if page.stealth.is_enabled() {
        page.stealth.user_agent()
    } else {
        concat!("webfold/", env!("CARGO_PKG_VERSION")).to_string()
    }
}

fn resolve_dom_field<'a>(page: &Page, path: &'a str) -> Option<(usize, &'a str)> {
    let doc = page.document.as_ref()?;
    if let Some(rest) = path.strip_prefix("local:") {
        let (local, field) = rest.split_once('.').unwrap_or((rest, ""));
        let idx = local.parse::<usize>().ok()?;
        let value = page.system.get_local(idx)?;
        if let Value::Str(raw) = value {
            if let Some(node) = raw.strip_prefix("node:").and_then(|s| s.parse().ok()) {
                return Some((node, field));
            }
        }
    }
    if let Some(rest) = path.strip_prefix("node:") {
        let (idx, field) = rest.split_once('.').unwrap_or((rest, ""));
        return idx.parse::<usize>().ok().map(|idx| (idx, field));
    }
    for root in ["document.body", "document.head", "document.documentElement"] {
        if path == root || path.starts_with(&format!("{root}.")) {
            let field = path
                .strip_prefix(root)
                .and_then(|s| s.strip_prefix('.'))
                .unwrap_or("");
            let idx = match root {
                "document.documentElement" => doc.document_element?,
                "document.body" => query_selector_idx(doc, "body")?,
                "document.head" => query_selector_idx(doc, "head")?,
                _ => return None,
            };
            return Some((idx, field));
        }
    }
    for prefix in ["document.querySelector(", "document.getElementById("] {
        if let Some(rest) = path.strip_prefix(prefix) {
            let end = rest.find(')')?;
            let key = &rest[..end];
            let field = rest[end + 1..].strip_prefix('.').unwrap_or("");
            let idx = if prefix.starts_with("document.querySelector") {
                query_selector_idx(doc, key)?
            } else {
                doc.get_element_by_id(key)?
            };
            return Some((idx, field));
        }
    }
    None
}

/// Evaluate an arrow's RETURN expression. Object/Array literals become real `Record`/`List`
/// (Playwright's `{success, value}` resolve returns) — scoped to return position so it can't
/// disturb a block whose result is a stray object (the parser-robustness frontier).
fn eval_return_value(
    page: &mut Page,
    scope: &mut hashtrinity::Table<String, usize>,
    next: &mut usize,
    e: &JsExpr,
) -> Result<Value, String> {
    match e {
        JsExpr::Object(entries) => {
            let mut fields = Vec::with_capacity(entries.len());
            for (k, ve) in entries {
                fields.push((k.clone(), eval_arrow_value(page, scope, next, ve)?));
            }
            Ok(Value::Record(fields))
        }
        JsExpr::Array(elems) => {
            let mut items = Vec::with_capacity(elems.len());
            for el in elems {
                items.push(eval_arrow_value(page, scope, next, el)?);
            }
            Ok(Value::List(items))
        }
        JsExpr::Group(inner) => eval_return_value(page, scope, next, inner),
        _ => eval_arrow_value(page, scope, next, e),
    }
}

/// Evaluate a JS expression to a Value in the arrow's scope. Object/Array **literals**
/// build real `Record`/`List` values (evaluating each field) — the last record-lift stub,
/// needed for Playwright's `{ success, value }` resolve returns. Everything else lifts to a
/// Term and reduces through the SKI engine + DOM primitives.
fn eval_arrow_value(
    page: &mut Page,
    scope: &mut hashtrinity::Table<String, usize>,
    next: &mut usize,
    e: &JsExpr,
) -> Result<Value, String> {
    match e {
        // Note: Object/Array literals stay the Str/`[N]` lift-stub here. Promoting them to real
        // Record/List values IS the universal direction, but it unmasks that page.content()'s
        // block mis-parses (`new`/`if`/`+=`) into a stray object — the real fix is parser
        // robustness + the resolve→callback layer (injected.eval+closure), landed together.
        JsExpr::Group(inner) => eval_arrow_value(page, scope, next, inner),
        // Closure application: `callback(injected, element, …)` where `callback` is a local
        // bound to an arrow SOURCE (from injected.eval) — apply it (translation IS application,
        // the universal lift recursively). Non-closure calls fall through to the DOM path.
        JsExpr::Call { callee, args, .. } => {
            if let JsExpr::Ident(name) = callee.as_ref() {
                let src = scope
                    .get(name)
                    .and_then(|&slot| match page.system.get_local(slot) {
                        Some(Value::Str(s)) if s.contains("=>") => Some(s.clone()),
                        _ => None,
                    });
                if let Some(src) = src {
                    let mut argvals = Vec::with_capacity(args.len());
                    for a in args {
                        argvals.push(eval_arrow_value(page, scope, next, a)?);
                    }
                    return apply_closure_src(page, &src, argvals);
                }
            }
            let t = lift_expression(e, scope, next).map_err(|err| format!("lift: {err}"))?;
            match eval_dom_term(page, &t)? {
                Some(v) => Ok(v),
                None => eval_page_term(page, &t).map_err(|err| format!("eval: {err}")),
            }
        }
        _ => {
            let t = lift_expression(e, scope, next).map_err(|err| format!("lift: {err}"))?;
            match eval_dom_term(page, &t)? {
                Some(v) => Ok(v),
                None => eval_page_term(page, &t).map_err(|err| format!("eval: {err}")),
            }
        }
    }
}

/// Apply an arrow SOURCE to argument values — a synchronous mirror of `eval_arrow_async`
/// (the body eval is sync). Closures bind their params above the caller's locals. This is
/// the recursive universal lift: a callback string lifts and applies, no per-callback code.
fn apply_closure_src(page: &mut Page, src: &str, args: Vec<Value>) -> Result<Value, String> {
    let mut params: Vec<String> = Vec::new();
    let mut body: Option<JsExpr> = None;
    for s in parse_js(src).map_err(|e| format!("parse closure: {e}"))? {
        if let JsStmt::Expr(JsExpr::ArrowFunction { params: p, body: b }) = s {
            params = p;
            body = Some(*b);
            break;
        }
    }
    let body = match body {
        Some(b) => b,
        None => return Ok(Value::Null),
    };
    let mut scope: hashtrinity::Table<String, usize> = hashtrinity::Table::new();
    let mut next = page.system.locals_len();
    for (i, p) in params.iter().enumerate() {
        let argv = args.get(i).cloned().unwrap_or(Value::Null);
        let pn = p.trim();
        if let Some(inner) = pn.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            for f in inner.split(',') {
                let (key, local) = match f.split_once(':') {
                    Some((k, l)) => (k.trim(), l.trim()),
                    None => (f.trim(), f.trim()),
                };
                let slot = next;
                next += 1;
                scope.put(local.to_string(), slot);
                page.system.bind(slot, argv.project(key));
            }
        } else {
            let slot = next;
            next += 1;
            scope.put(pn.to_string(), slot);
            page.system.bind(slot, argv.clone());
        }
    }
    if let JsExpr::Block(stmts) = &body {
        let mut result = Value::Null;
        for stmt in stmts {
            match stmt {
                JsStmt::Var { name, init } => {
                    let val = match init {
                        Some(e) => eval_arrow_value(page, &mut scope, &mut next, e)?,
                        None => Value::Null,
                    };
                    let slot = next;
                    next += 1;
                    scope.put(name.clone(), slot);
                    page.system.bind(slot, val);
                }
                JsStmt::Return(Some(e)) => {
                    return eval_return_value(page, &mut scope, &mut next, e)
                }
                JsStmt::Return(None) => return Ok(Value::Null),
                JsStmt::Expr(e) => result = eval_arrow_value(page, &mut scope, &mut next, e)?,
                _ => {}
            }
        }
        return Ok(result);
    }
    eval_arrow_value(page, &mut scope, &mut next, &body)
}

/// Resolve a call argument to a CSS selector: a literal, or the `css` buried in a bound
/// `info.parsed` record (Playwright's parsed-selector form). Walks the record for the first
/// `css` field — universal, no per-selector parsing.
fn resolve_css(page: &Page, arg: &str) -> String {
    if let Some(rest) = arg.strip_prefix("local:") {
        let (n, field) = rest.split_once('.').unwrap_or((rest, ""));
        if let Ok(idx) = n.parse::<usize>() {
            if let Some(v) = page.system.get_local(idx) {
                let projected = project_value_path(v, field);
                if let Some(css) = find_css(&projected) {
                    return css;
                }
            }
        }
    }
    arg.trim().trim_matches('"').trim_matches('\'').to_string()
}

/// Resolve a call argument to a plain string (a literal, or a bound local's `Str` value —
/// e.g. a callback source threaded through `injected.eval(callbackText)`).
fn resolve_str(page: &Page, arg: &str) -> String {
    if let Some(rest) = arg.strip_prefix("local:") {
        let n = rest.split(['.', '[']).next().unwrap_or(rest);
        if let Ok(idx) = n.parse::<usize>() {
            if let Some(Value::Str(s)) = page.system.get_local(idx) {
                return s.clone();
            }
        }
    }
    arg.trim().trim_matches('"').trim_matches('\'').to_string()
}

/// Resolve a `.field` / `[i]` accessor chain over a record/list value (member access +
/// indexing, e.g. `[0].parsed`, `.length`).
fn resolve_accessor(v: &Value, acc: &str) -> Value {
    let acc = acc.trim();
    if acc.is_empty() {
        return v.clone();
    }
    if let Some(rest) = acc.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            if let (Value::List(items), Ok(i)) = (v, rest[..end].trim().parse::<usize>()) {
                let item = items.get(i).cloned().unwrap_or(Value::Null);
                return resolve_accessor(&item, &rest[end + 1..]);
            }
        }
        return Value::Null;
    }
    if let Some(rest) = acc.strip_prefix('.') {
        let fsplit = rest.find(['.', '[']).unwrap_or(rest.len());
        let projected = v.project(&rest[..fsplit]);
        return resolve_accessor(&projected, &rest[fsplit..]);
    }
    Value::Null
}

/// Project a dotted field path (`a.b.c`) through nested records.
fn project_value_path(v: &Value, path: &str) -> Value {
    let mut cur = v.clone();
    for f in path.split('.').filter(|s| !s.is_empty()) {
        cur = cur.project(f);
    }
    cur
}

/// Find the first `css` leaf in a (possibly nested) record/list — the parsed selector's text.
fn find_css(v: &Value) -> Option<String> {
    match v {
        Value::Record(fields) => {
            // a field literally KEYED `css` is the selector text; check those first.
            for (k, val) in fields {
                if k == "css" {
                    if let Value::Str(s) = val {
                        return Some(s.clone());
                    }
                }
            }
            // otherwise recurse into nested records/lists — NOT into bare strings (a
            // `name:"css"` field's value is the string "css", not a selector).
            fields.iter().find_map(|(_, val)| find_css(val))
        }
        Value::List(items) => items.iter().find_map(find_css),
        _ => None,
    }
}

/// **The DOM-Web select** (`Web.lean` `wmap`/filter): walk the node adjacency and collect
/// EVERY element matching the selector — `querySelectorAll` as the select over the web of
/// nodes, generalizing the single-node `query_selector_idx`. `.length` over the result is
/// the count (`preduce` summing 1 per node). ONE primitive, not a per-API case.
fn query_selector_all_idx(doc: &crate::dom::Document, selector: &str) -> Vec<usize> {
    let sel = selector.trim().trim_matches('"').trim_matches('\'');
    if let Some(id) = sel.strip_prefix('#') {
        return doc.get_element_by_id(id).into_iter().collect();
    }
    if let Some(class) = sel.strip_prefix('.') {
        let Some(root) = doc.document_element else {
            return vec![];
        };
        let mut out = Vec::new();
        doc.walk_children(root, &mut |idx, el| {
            if el.has_class(class) {
                out.push(idx);
            }
        });
        return out;
    }
    doc.get_elements_by_tag_name(sel)
}

fn query_selector_idx(doc: &crate::dom::Document, selector: &str) -> Option<usize> {
    if let Some(id) = selector.strip_prefix('#') {
        return doc.get_element_by_id(id);
    }
    if let Some(class) = selector.strip_prefix('.') {
        let root = doc.document_element?;
        let mut found = None;
        doc.walk_children(root, &mut |idx, el| {
            if found.is_none() && el.has_class(class) {
                found = Some(idx);
            }
        });
        return found;
    }
    doc.get_elements_by_tag_name(selector).first().copied()
}

fn element_text(doc: &crate::dom::Document, idx: usize) -> String {
    let text = doc.inner_text(idx);
    if text.is_empty() {
        doc.inner_html(idx).trim().to_string()
    } else {
        text
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. PAGE — one substrate + its DOM tree
// ─────────────────────────────────────────────────────────────────────────────

/// A single page/tab. One substrate (System) + the parsed DOM tree.
struct Page {
    id: u64,
    url: String,
    origin: String,
    system: System,
    document: Option<Document>,
    /// Cache of lifted JS → Term (B Map: script hash → Term)
    js_cache: hashtrinity::Table<u64, Term>,
    /// Last spectral fold stats
    cone_stats: Option<crate::fold::ConeSpectrum>,
    /// Stealth config for this page
    stealth: StealthConfig,
    /// Event listener rotors: one composed callback string per target+event.
    event_rotors: hashtrinity::Table<String, String>,
    event_tx: mpsc::UnboundedSender<PageEvent>,
    event_rx: mpsc::UnboundedReceiver<PageEvent>,
    /// Timer rotors: one callback string per timer id, cleared by timeout or cancel.
    timer_rotors: HashMap<u64, String>, // LOOP-EXEMPT: .remove()
    timer_tx: mpsc::UnboundedSender<TimerEvent>,
    timer_rx: mpsc::UnboundedReceiver<TimerEvent>,
    next_timer_id: u64,
    /// Persistent page-origin storage exposed through localStorage.
    local_storage: HashMap<String, String>, // LOOP-EXEMPT: .remove()/.clear()
    /// Per-page storage exposed through sessionStorage.
    session_storage: HashMap<String, String>, // LOOP-EXEMPT: .remove()/.clear()
    /// Cookie map for document.cookie.
    cookies: HashMap<String, String>, // LOOP-EXEMPT: .remove()
    /// Same-tab navigation stack for history/location APIs.
    history: Vec<String>,
    history_index: usize,
    /// HTTP metadata from the most recent document navigation.
    last_status: u16,
    last_headers: Vec<(String, String)>,
    /// `Object.defineProperty(target, prop, descriptor)` mutations — keyed by
    /// `(target_path, prop_name)`. Stealth injection uses this to redefine
    /// `navigator.webdriver` / `navigator.plugins` etc. When `dom_get` reads one
    /// of these paths, the stored descriptor's `value` is returned (or the
    /// `__null__` marker for getter-only `() => undefined`).
    defined_properties: std::collections::HashMap<(String, String), PropertyDescriptor>,
    /// The coordinator outcome of the last page operation this runtime was asked for.
    last_execution: Option<ExecutionOutcome>,
}

/// A stored descriptor from `Object.defineProperty`. The runtime supports the
/// read-mostly stealth pattern (getter returning a literal value); write-side
/// setters are kept as source for a future write-path implementation.
#[derive(Debug, Clone, Default)]
struct PropertyDescriptor {
    /// `get: () => value` — kept as source. Currently we evaluate simple literals
    /// eagerly (Null / string / array / object) at defineProperty time and cache as
    /// `value`. Function-body getters stay unevaluated (reads return Null).
    get_source: Option<String>,
    /// `set: (v) => …` — stored for future write-side support.
    set_source: Option<String>,
    /// Direct value: `value: …` OR the result of an eager eval of a literal getter.
    value: Option<String>,
    /// `writable: false` flag — if false, writes via `dom_set` are rejected.
    writable: bool,
}

struct PageEvent {
    target: String,
    event: String,
}

struct TimerEvent {
    id: u64,
}

// ─────────────────────────────────────────────────────────────────────────────
// §4. SCRIPT EXTRACTION — find inline JS in HTML (for lift→fold→eval pipeline)
// ─────────────────────────────────────────────────────────────────────────────

/// Extract all inline scripts from an HTML document (both <script> blocks and
/// inline event handlers).
fn extract_scripts(html: &str) -> Vec<String> {
    let mut scripts = Vec::new();
    let b = html.as_bytes();
    let n = b.len();
    let mut i = 0;

    while i < n {
        if b[i] == b'<' {
            // Find end of tag
            let mut j = i + 1;
            while j < n && b[j] != b'>' {
                j += 1;
            }
            if j >= n {
                break;
            }
            let tag = &b[i + 1..j];
            i = j + 1;

            // Check for <script> tags
            let lower = tag.to_ascii_lowercase();
            if lower.starts_with(b"script") && !lower.starts_with(b"/script") {
                // Find closing </script>
                if let Some(end) = find_close_tag(html, i, "script") {
                    let content = &html[i..end].trim();
                    if !content.is_empty() {
                        scripts.push(content.to_string());
                    }
                    i = end;
                }
            }
            // Check for inline event handlers (onclick, onload, etc.)
            if let Some(attr_start) = find_on_event(&lower) {
                // Extract the value after the =
                let rest = &b[attr_start..j];
                if let Some(eq_pos) = rest.iter().position(|&c| c == b'=') {
                    let after_eq = &rest[eq_pos + 1..];
                    if let Some(&q) = after_eq.first() {
                        if q == b'"' || q == b'\'' {
                            let val_start = 1;
                            if let Some(val_end) = after_eq[1..].iter().position(|&c| c == q) {
                                let handler =
                                    std::str::from_utf8(&after_eq[val_start..val_start + val_end])
                                        .unwrap_or("");
                                if !handler.is_empty() {
                                    scripts.push(handler.to_string());
                                }
                            }
                        }
                    }
                }
            }
        } else {
            i += 1;
        }
    }

    scripts
}

fn find_close_tag(html: &str, from: usize, tag: &str) -> Option<usize> {
    let close_tag = format!("</{}", tag);
    let lower = html[from..].to_lowercase();
    lower.find(&close_tag).map(|p| from + p)
}

fn find_on_event(tag_bytes: &[u8]) -> Option<usize> {
    let tag = std::str::from_utf8(tag_bytes).unwrap_or("");
    let events = [
        "onclick",
        "onload",
        "onsubmit",
        "onchange",
        "onmouseover",
        "onmouseout",
        "onkeydown",
        "onkeyup",
        "onfocus",
        "onblur",
        "onscroll",
        "onresize",
        "oninput",
        "onerror",
    ];
    for ev in &events {
        if let Some(p) = tag.find(ev) {
            return Some(p);
        }
    }
    None
}

// ─────────────────────────────────────────────────────────────────────────────
// §5. CRAWL — template fold over multiple pages (same interface as headless.rs)
// ─────────────────────────────────────────────────────────────────────────────

pub struct CrawlEngine {
    engine: Engine,
    template: crate::Template,
}

impl CrawlEngine {
    pub fn new(stealth: StealthConfig) -> Self {
        Self {
            engine: Engine::new().with_stealth(stealth),
            template: crate::Template::new(),
        }
    }

    /// Crawl a list of URLs, aggregating recurring boilerplate into a shared template
    /// and returning content-delta per page.
    pub fn run(&mut self, urls: &[String]) -> Vec<(String, String)> {
        let mut results = Vec::new();

        for url in urls {
            let page_id = self.engine.new_page(url);
            match self.engine.goto(page_id, url) {
                Ok(md) => {
                    // Fold blocks into template
                    let blocks = crate::to_blocks(&md, url);
                    self.template.fold(&blocks);
                    results.push((url.clone(), md));
                }
                Err(_) => continue,
            }
        }

        // Second pass: render with template (drop chrome)
        let mut filtered = Vec::new();
        for (url, _) in &results {
            let page_id = self.engine.new_page(url);
            if let Ok(md) = self.engine.goto(page_id, url) {
                let blocks = crate::to_blocks(&md, url);
                let (content, _, _) = crate::render(&blocks, Some(&self.template), 2);
                filtered.push((url.clone(), content));
            }
        }

        filtered
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut Engine {
        &mut self.engine
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_creates_pages() {
        let mut engine = Engine::new();
        let _id = engine.new_page("https://example.com/");
        assert_eq!(engine.active_pages(), 1);
    }

    #[test]
    fn engine_closes_pages() {
        let mut engine = Engine::new();
        let id = engine.new_page("https://example.com/");
        engine.close_page(id);
        assert_eq!(engine.active_pages(), 0);
    }

    #[test]
    fn evaluate_simple_expression() {
        let mut engine = Engine::new();
        let id = engine.new_page("about:blank");
        let result = engine.evaluate(id, "42").unwrap();
        assert_eq!(result, Value::Num(42));
    }

    #[test]
    fn evaluate_arithmetic() {
        let mut engine = Engine::new();
        let id = engine.new_page("about:blank");
        let result = engine.evaluate(id, "1 + 2").unwrap();
        // (Add 1) 2 = 3 — after fold + eval
        assert_eq!(result, Value::Num(3));
    }

    #[test]
    fn cone_stats_available() {
        let mut engine = Engine::new();
        let id = engine.new_page("about:blank");
        engine.evaluate(id, "K").unwrap();
        let stats = engine.cone_stats(id);
        assert!(stats.is_some());
        if let Some(s) = stats {
            assert!(s.cone_fraction > 0.0);
        }
    }

    #[test]
    fn script_extraction() {
        let html =
            r#"<html><script>console.log("hello")</script><body onload="setup()"></body></html>"#;
        let scripts = extract_scripts(html);
        assert!(!scripts.is_empty());
    }

    #[test]
    fn blocked_origin_affects_fetch() {
        let mut engine = Engine::new();
        engine.block_origin("https://evil.com");
        let syscall = &engine.syscalls;
        assert!(syscall.blocked_origins.has(&"https://evil.com".to_string()));
    }

    #[test]
    fn engine_fetch_and_render_static_html() {
        let mut engine = Engine::new();
        let id = engine.new_page("about:blank");
        // We can't actually fetch, but we can check the page structure
        assert!(engine.query(id, "body").is_none()); // no DOM yet
    }

    #[test]
    fn evaluate_console_log() {
        let mut engine = Engine::new();
        let id = engine.new_page("about:blank");
        engine.evaluate(id, "console.log(\"test\")").ok();
        let console = engine.console(id);
        assert!(console.is_some());
    }

    #[test]
    fn evaluate_statement_sequence() {
        let mut engine = Engine::new();
        let id = engine.new_page("about:blank");
        let result = engine.evaluate(id, "var x = 5; x + 3").unwrap();
        assert_eq!(result, Value::Num(8));
    }

    #[test]
    fn evaluate_dom_gets_document_and_navigator() {
        let mut engine = Engine::new();
        let id = engine.new_page("https://site.test/");
        let html = r#"<html><head><title>Webfold</title></head><body><main id="app">Hello</main></body></html>"#;
        engine.pages.get_mut(&id).unwrap().document =
            Some(build_dom_tree(html, "https://site.test/"));

        assert_eq!(
            engine.evaluate(id, "document.title").unwrap(),
            Value::Str("Webfold".to_string())
        );
        match engine.evaluate(id, "navigator.userAgent").unwrap() {
            Value::Str(ua) => assert!(ua.contains("webfold/")),
            other => panic!("expected user-agent string, got {other:?}"),
        }
    }

    #[test]
    fn evaluate_dom_call_and_mutation_through_one_bridge() {
        let mut engine = Engine::new();
        let id = engine.new_page("https://site.test/");
        let html = r#"<html><body><main id="app">Hello</main></body></html>"#;
        engine.pages.get_mut(&id).unwrap().document =
            Some(build_dom_tree(html, "https://site.test/"));

        assert_eq!(
            engine
                .evaluate(id, r##"document.querySelector("#app").textContent"##)
                .unwrap(),
            Value::Str("Hello".to_string())
        );
        assert_eq!(
            engine
                .evaluate(
                    id,
                    r##"document.querySelector("#app").setAttribute("data-ok","yes")"##
                )
                .unwrap(),
            Value::Str("yes".to_string())
        );
        assert_eq!(
            engine
                .evaluate(
                    id,
                    r##"document.querySelector("#app").getAttribute("data-ok")"##
                )
                .unwrap(),
            Value::Str("yes".to_string())
        );
    }

    #[test]
    fn event_listener_click_mutates_dom() {
        let mut engine = Engine::new();
        let id = engine.new_page("https://site.test/");
        let html =
            r#"<html><body><button id="btn">Go</button><main id="out">Idle</main></body></html>"#;
        engine.pages.get_mut(&id).unwrap().document =
            Some(build_dom_tree(html, "https://site.test/"));

        engine
            .evaluate(
                id,
                r##"document.querySelector("#btn").addEventListener("click", function(){ document.querySelector("#out").textContent = "Clicked" }); document.querySelector("#btn").click()"##,
            )
            .unwrap();

        assert_eq!(
            engine
                .evaluate(id, r##"document.querySelector("#out").textContent"##)
                .unwrap(),
            Value::Str("Clicked".to_string())
        );
    }

    #[test]
    fn arrow_event_listener_click_mutates_dom() {
        let mut engine = Engine::new();
        let id = engine.new_page("https://site.test/");
        let html =
            r#"<html><body><button id="btn">Go</button><main id="out">Idle</main></body></html>"#;
        engine.pages.get_mut(&id).unwrap().document =
            Some(build_dom_tree(html, "https://site.test/"));

        engine
            .evaluate(
                id,
                r##"document.querySelector("#btn").addEventListener("click", () => { document.querySelector("#out").textContent = "Arrow" }); document.querySelector("#btn").click()"##,
            )
            .unwrap();

        assert_eq!(
            engine
                .evaluate(id, r##"document.querySelector("#out").textContent"##)
                .unwrap(),
            Value::Str("Arrow".to_string())
        );
    }

    #[test]
    fn inline_onclick_dispatches_through_event_queue() {
        let mut engine = Engine::new();
        let id = engine.new_page("https://site.test/");
        let html = r#"<html><body><button id="btn" onclick="document.querySelector('#out').textContent = 'Inline'">Go</button><main id="out">Idle</main></body></html>"#;
        engine.pages.get_mut(&id).unwrap().document =
            Some(build_dom_tree(html, "https://site.test/"));

        engine
            .evaluate(id, r##"document.querySelector("#btn").click()"##)
            .unwrap();

        assert_eq!(
            engine
                .evaluate(id, r##"document.querySelector("#out").textContent"##)
                .unwrap(),
            Value::Str("Inline".to_string())
        );
    }

    #[test]
    fn set_timeout_runs_on_tokio_queue() {
        let mut engine = Engine::new();
        let id = engine.new_page("https://site.test/");
        let html = r#"<html><body><main id="out">Idle</main></body></html>"#;
        engine.pages.get_mut(&id).unwrap().document =
            Some(build_dom_tree(html, "https://site.test/"));

        engine
            .evaluate(
                id,
                r##"setTimeout(function(){ document.querySelector("#out").textContent = "Timed" }, 1)"##,
            )
            .unwrap();

        assert_eq!(
            engine
                .evaluate(id, r##"document.querySelector("#out").textContent"##)
                .unwrap(),
            Value::Str("Timed".to_string())
        );
    }

    #[test]
    fn clear_timeout_removes_pending_callback() {
        let mut engine = Engine::new();
        let id = engine.new_page("https://site.test/");
        let html = r#"<html><body><main id="out">Idle</main></body></html>"#;
        engine.pages.get_mut(&id).unwrap().document =
            Some(build_dom_tree(html, "https://site.test/"));

        engine
            .evaluate(
                id,
                r##"setTimeout(function(){ document.querySelector("#out").textContent = "Late" }, 10); clearTimeout(1)"##,
            )
            .unwrap();

        assert_eq!(
            engine
                .evaluate(id, r##"document.querySelector("#out").textContent"##)
                .unwrap(),
            Value::Str("Idle".to_string())
        );
    }

    #[test]
    fn create_append_and_remove_child_with_local_node_refs() {
        let mut engine = Engine::new();
        let id = engine.new_page("https://site.test/");
        let html = r#"<html><body><main id="root"></main></body></html>"#;
        engine.pages.get_mut(&id).unwrap().document =
            Some(build_dom_tree(html, "https://site.test/"));

        engine
            .evaluate(
                id,
                r##"
                var el = document.createElement("section");
                el.id = "made";
                el.className = "card";
                el.classList.add("active");
                var text = document.createTextNode("Hydrated");
                el.appendChild(text);
                document.querySelector("#root").appendChild(el)
                "##,
            )
            .unwrap();

        assert_eq!(
            engine
                .evaluate(id, r##"document.querySelector("#made").textContent"##)
                .unwrap(),
            Value::Str("Hydrated".to_string())
        );
        assert_eq!(
            engine
                .evaluate(
                    id,
                    r##"document.querySelector("#made").classList.contains("active")"##
                )
                .unwrap(),
            Value::Bool(true)
        );

        engine
            .evaluate(
                id,
                r##"
                var root = document.querySelector("#root");
                var made = document.querySelector("#made");
                root.removeChild(made)
                "##,
            )
            .unwrap();

        assert_eq!(
            engine
                .evaluate(id, r##"document.querySelector("#root").textContent"##)
                .unwrap(),
            Value::Str(String::new())
        );
    }

    #[test]
    fn document_body_append_child_is_resolved_path_data() {
        let mut engine = Engine::new();
        let id = engine.new_page("https://site.test/");
        let html = r#"<html><body></body></html>"#;
        engine.pages.get_mut(&id).unwrap().document =
            Some(build_dom_tree(html, "https://site.test/"));

        engine
            .evaluate(
                id,
                r##"
                var el = document.createElement("main");
                el.id = "app";
                el.textContent = "Body mount";
                document.body.appendChild(el)
                "##,
            )
            .unwrap();

        assert_eq!(
            engine
                .evaluate(id, r##"document.querySelector("#app").textContent"##)
                .unwrap(),
            Value::Str("Body mount".to_string())
        );
    }

    #[test]
    fn dynamic_script_dom_mutation_renders_into_markdown() {
        let mut engine = Engine::new();
        let id = engine.new_page("https://site.test/");
        let html = r#"<html><body><div id="root"></div></body></html>"#;
        engine.pages.get_mut(&id).unwrap().document =
            Some(build_dom_tree(html, "https://site.test/"));

        engine
            .evaluate(
                id,
                r##"
                var p = document.createElement("p");
                p.textContent = "Hydrated dynamic content from algebraic engine";
                document.querySelector("#root").appendChild(p);
                "##,
            )
            .unwrap();

        let page = engine.pages.get(&id).unwrap();
        let rendered_html = page
            .document
            .as_ref()
            .map(crate::dom::Document::serialize_html)
            .unwrap();
        assert!(rendered_html.contains("Hydrated dynamic content from algebraic engine"));

        let blocks = crate::to_blocks(&rendered_html, "https://site.test/");
        let (md, _, _) = crate::render(&blocks, None, 1);
        assert!(md.contains("Hydrated dynamic content from algebraic engine"));
    }

    #[test]
    fn storage_cookie_and_history_are_page_state() {
        let mut engine = Engine::new();
        let id = engine.new_page("https://site.test/app/index.html");
        engine.pages.get_mut(&id).unwrap().document = Some(build_dom_tree(
            "<html><body></body></html>",
            "https://site.test/app/",
        ));

        engine
            .evaluate(
                id,
                r##"
                localStorage.setItem("token", "abc");
                sessionStorage.setItem("route", "home");
                document.cookie = "sid=42; path=/";
                history.pushState({}, "", "/dashboard");
                localStorage.getItem("token")
                "##,
            )
            .unwrap();

        assert_eq!(
            engine
                .evaluate(id, r##"localStorage.getItem("token")"##)
                .unwrap(),
            Value::Str("abc".to_string())
        );
        assert_eq!(
            engine
                .evaluate(id, r##"sessionStorage.getItem("route")"##)
                .unwrap(),
            Value::Str("home".to_string())
        );
        assert_eq!(
            engine.evaluate(id, "document.cookie").unwrap(),
            Value::Str("sid=42".to_string())
        );
        assert_eq!(
            engine.evaluate(id, "location.pathname").unwrap(),
            Value::Str("/dashboard".to_string())
        );
        assert_eq!(
            engine.evaluate(id, "history.length").unwrap(),
            Value::Num(2)
        );

        engine.evaluate(id, "history.back()").unwrap();
        assert_eq!(
            engine.evaluate(id, "location.pathname").unwrap(),
            Value::Str("/app/index.html".to_string())
        );

        engine
            .evaluate(id, r##"location.replace("/replaced")"##)
            .unwrap();
        assert_eq!(
            engine.evaluate(id, "location.pathname").unwrap(),
            Value::Str("/replaced".to_string())
        );
        assert_eq!(
            engine.evaluate(id, "history.length").unwrap(),
            Value::Num(2)
        );
    }

    #[test]
    fn wasm_sandbox_hook_registers_through_syscall() {
        // `wasm.instantiate` parses and executes real WASM bytecode (previously a
        // placeholder regardless of input). This is the minimal
        // `(param i32 i32) (result i32) local.get 0; local.get 1; i32.add` module.
        let module_hex: String = [
            0x00u8, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00, 0x01, 0x07, 0x01, 0x60, 0x02, 0x7F,
            0x7F, 0x01, 0x7F, 0x03, 0x02, 0x01, 0x00, 0x07, 0x07, 0x01, 0x03, b'a', b'd', b'd',
            0x00, 0x00, 0x0A, 0x09, 0x01, 0x07, 0x00, 0x20, 0x00, 0x20, 0x01, 0x6A, 0x0B,
        ]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();

        let mut engine = Engine::new();
        let id = engine.new_page("https://site.test/");
        let handle = engine.wasm_sandbox(id, &module_hex).unwrap();
        assert!(handle.starts_with("wasm_inst_"), "got {handle:?}");

        let result = engine
            .syscalls
            .invoke(
                "wasm.call",
                &[handle, "add".into(), "i32:3".into(), "i32:4".into()],
                "https://site.test/",
            )
            .unwrap();
        assert_eq!(
            result, "i32:7",
            "the registered instance must actually execute, not echo a placeholder"
        );

        let effects = engine.effect_log();
        assert!(effects
            .iter()
            .any(|e| matches!(e, crate::syscall::SyscallEffect::Wasm { module, .. } if module == &module_hex)));
    }
}
