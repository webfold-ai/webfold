//! Dynamic workflow contract for browserless Webfold automation.
//!
//! The contract accepts both a compact Webfold form (`steps`) and Maxun's
//! `where`/`what` form.  Navigation, selector clicks, waits, JavaScript evaluation and
//! structured extraction all operate on the same `Engine` page substrate. It is deliberately a
//! small contract: unsupported action shapes fail rather than silently claiming Maxun parity.

use crate::engine::{Engine, NavRequest};
use regex::Regex;
use serde_json::{json, Map, Value as JsonValue};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

mod forms;
mod paging;
#[cfg(test)]
mod portal_tests;

/// Cookies and downloads of one workflow run. The engine fetches a page with the `Cookie` header it is given and does not keep what
/// a response sets, so the run keeps the jar itself: every document or download response's `Set-Cookie` is absorbed and the jar is
/// sent with the next request. Without it a session cookie (ASP.NET_SessionId, a login) never reaches the second request.
#[derive(Default)]
struct RunState {
    jar: Vec<(String, String)>,
    downloads: usize,
    download_dir: Option<PathBuf>,
    /// A `__doPostBack(target, argument)` waiting to be sent with the form's own fields (see `request_postback`).
    postback: Option<(String, String)>,
    /// What the expired-session page looks like (`session.expired` of the spec), and whether a navigation has landed on it.
    expiry: Option<paging::Expiry>,
    expired_seen: bool,
}

impl RunState {
    fn absorb(&mut self, headers: &[(String, String)]) {
        for (k, v) in headers {
            if !k.eq_ignore_ascii_case("set-cookie") {
                continue;
            }
            let mut parts = v.split(';');
            let Some((name, value)) = parts.next().and_then(|nv| nv.split_once('=')) else {
                continue;
            };
            let (name, value) = (name.trim().to_string(), value.trim().to_string());
            let attrs: Vec<String> = parts.map(|a| a.trim().to_ascii_lowercase()).collect();
            let expired = attrs.iter().any(|a| {
                a.strip_prefix("max-age=")
                    .is_some_and(|n| n.trim().parse::<i64>().is_ok_and(|n| n <= 0))
            }) || attrs
                .iter()
                .any(|a| a.starts_with("expires=") && a.contains("1970"));
            self.jar.retain(|(n, _)| *n != name);
            if !expired {
                self.jar.push((name, value));
            }
        }
    }

    fn apply(&self, engine: &mut Engine, page_id: u64) {
        let header = self
            .jar
            .iter()
            .map(|(n, v)| format!("{n}={v}"))
            .collect::<Vec<_>>()
            .join("; ");
        engine.set_request_extras(
            page_id,
            if header.is_empty() {
                Vec::new()
            } else {
                vec![("Cookie".to_string(), header)]
            },
            None,
        );
    }

    /// Bookkeeping after a navigation: a captured download becomes a `download` capture (and a file when the spec names a
    /// `download_dir`); otherwise the new document's `Set-Cookie` headers are absorbed.
    fn after_navigation(
        &mut self,
        engine: &mut Engine,
        page_id: u64,
        captures: &mut Vec<JsonValue>,
    ) {
        if let Some(d) = engine.take_download(page_id) {
            self.absorb(&d.headers);
            self.downloads += 1;
            let safe: String = d
                .suggested_name
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let path = self.download_dir.as_ref().and_then(|dir| {
                let _ = std::fs::create_dir_all(dir);
                let p = dir.join(format!(
                    "{:04}-{}",
                    self.downloads,
                    if safe.is_empty() { "download" } else { &safe }
                ));
                std::fs::write(&p, &d.body)
                    .ok()
                    .map(|_| p.to_string_lossy().into_owned())
            });
            let ctype = d
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                .map(|(_, v)| v.clone());
            captures.push(json!({"download": {"name": d.suggested_name, "url": d.url, "status": d.status, "bytes": d.body.len(), "content_type": ctype, "path": path}}));
        } else {
            if let Some(h) = engine.page_headers(page_id) {
                self.absorb(&h);
            }
            if let Some(rule) = &self.expiry {
                let url = engine.page_url(page_id).unwrap_or("");
                let text = engine.page_text(page_id).unwrap_or_default();
                if rule.matches(url, &text) {
                    self.expired_seen = true;
                }
            }
        }
    }

    /// Web Forms' `__doPostBack(target, argument)`: the page's own function sets two hidden fields and submits the server form. The
    /// workflow engine runs page script in a restricted evaluator that cannot call a page-defined function, so the call is carried
    /// out directly: the form (the one with `__EVENTTARGET`, else the one around `from`) is submitted with those two fields set.
    /// Returns false when `code` is not a postback call or the page has no form for it.
    fn request_postback(
        &mut self,
        engine: &mut Engine,
        page_id: u64,
        code: &str,
        from: Option<usize>,
    ) -> bool {
        let Some((target, argument)) = crate::cdp::parse_postback(code) else {
            return false;
        };
        let Some(form) = engine
            .page_document(page_id)
            .and_then(|doc| crate::cdp::postback_form(doc, from))
        else {
            return false;
        };
        self.postback = Some((target, argument));
        engine.request_form_submit(page_id, form, None);
        true
    }

    /// Carry out the navigations the page asked for (a form submitted by `form.submit()` or a submit button, a `javascript:` link,
    /// `location` changes), as a browser does after the call that asked for them returns. Bounded at 16 per action.
    fn settle(
        &mut self,
        engine: &mut Engine,
        page_id: u64,
        captures: &mut Vec<JsonValue>,
    ) -> Result<(), String> {
        for _ in 0..16 {
            let Some(req) = engine.take_navigation_request(page_id) else {
                break;
            };
            let base = engine.page_url(page_id).unwrap_or("").to_string();
            self.apply(engine, page_id);
            match req {
                NavRequest::Submit(form, submitter) => {
                    let postback = self.postback.take();
                    let sub = {
                        let doc = engine
                            .page_document(page_id)
                            .ok_or_else(|| "form submitted with no document".to_string())?;
                        match &postback {
                            Some((t, a)) => crate::cdp::plan_postback(doc, form, &base, t, a)?,
                            None => crate::cdp::plan_submission(doc, form, submitter, &base)?,
                        }
                    };
                    if sub.method == "post" {
                        engine.goto_post(page_id, &sub.url, &sub.body)?;
                    } else {
                        engine.goto(page_id, &sub.url)?;
                    }
                }
                NavRequest::Url(u, _) => {
                    if let Some(code) = u.strip_prefix("javascript:") {
                        if !self.request_postback(engine, page_id, code, None) {
                            engine.evaluate(page_id, code)?;
                        }
                        continue;
                    }
                    let target = crate::crawl_plan::resolve(&base, &u).unwrap_or(u);
                    engine.goto(page_id, &target)?;
                }
                NavRequest::Download(url, _) => {
                    engine.goto(page_id, &url)?;
                }
                NavRequest::History(_) => continue,
            }
            self.after_navigation(engine, page_id, captures);
        }
        Ok(())
    }
}

/// Everything one workflow run holds: the engine and its page, the cookie jar and downloads, the captures so far, and the session
/// and pager rules of the spec (see `paging`).
struct Run {
    engine: Engine,
    page_id: u64,
    st: RunState,
    captures: Vec<JsonValue>,
    params: JsonValue,
    session: Option<paging::Session>,
    pager: Option<paging::Pager>,
    /// The page of a pager the run last moved to: where a recovered session is brought back to.
    current_page: Option<u64>,
    /// The page the run's own pager clicks last landed on, for a pager without an `at` text (None: page 1).
    landed: Option<u64>,
    recoveries: usize,
    /// Greater than zero inside a group (a `paginate` page, a `for_each` pass, the recovery steps), which retries as a whole.
    group_depth: usize,
}

/// Run a workflow document. `start_url`/`url` are preferred; Maxun-style callers may supply
/// `params.targetUrl` and a `goto` action instead.
///
/// A run that fails after it has captured something returns what it captured: `Ok` with `"status": "error"` and an `"error"`
/// message. A run that fails before its first capture is an `Err`, as before.
pub fn run(spec: &JsonValue) -> Result<JsonValue, String> {
    let params = spec.get("params").cloned().unwrap_or_else(|| json!({}));
    let initial = spec
        .get("start_url")
        .or_else(|| spec.get("url"))
        .and_then(JsonValue::as_str)
        .map(str::to_string)
        .or_else(|| resolve_param(&params, "targetUrl"))
        .ok_or_else(|| "workflow requires start_url, url, or params.targetUrl".to_string())?;

    let mut engine = Engine::new();
    engine.set_capture_downloads(true);
    engine.set_repair_charset(true);
    let page_id = engine.new_page(&initial);
    let (session, expiry) = paging::Session::from_spec(spec)?;
    let mut st = RunState {
        download_dir: spec
            .get("download_dir")
            .and_then(JsonValue::as_str)
            .map(PathBuf::from),
        expiry,
        ..RunState::default()
    };
    let mut captures = Vec::new();
    engine.goto(page_id, &initial)?;
    st.after_navigation(&mut engine, page_id, &mut captures);
    let mut run = Run {
        engine,
        page_id,
        st,
        captures,
        params,
        session,
        pager: paging::Pager::from_spec(spec)?,
        current_page: None,
        landed: None,
        recoveries: 0,
        group_depth: 0,
    };

    let actions = spec
        .get("steps")
        .or_else(|| spec.get("workflow"))
        .and_then(JsonValue::as_array)
        .ok_or_else(|| "workflow requires steps or workflow array".to_string())?;

    let mut failure = None;
    for (entry_index, entry) in actions.iter().enumerate() {
        if let Err(e) = run.exec_guarded(entry, &entry_index.to_string()) {
            failure = Some(e);
            break;
        }
    }
    if let Some(e) = &failure {
        if run.captures.is_empty() {
            return Err(e.clone());
        }
    }

    // `final` is the last explicitly requested capture. It never triggers an unrequested
    // post-action extraction, which would make a workflow appear to have scraped data it did
    // not ask to read.
    let final_result = run.captures.last().cloned().unwrap_or(JsonValue::Null);
    let mut out = json!({
        "url": run.engine.page_url(run.page_id).unwrap_or(&initial),
        "captures": run.captures,
        "final": final_result,
        "status": if failure.is_some() { "error" } else { "ok" },
        "recoveries": run.recoveries
    });
    if let Some(e) = failure {
        out["error"] = json!(e);
    }
    Ok(out)
}

impl Run {
    /// One entry (an action, or a Maxun-style `where`/`what` pair) with the session guard: when the page it landed on is the
    /// expired-session page, its captures are dropped, the session is re-established and the entry runs once more.
    fn exec_guarded(&mut self, entry: &JsonValue, label: &str) -> Result<(), String> {
        if self.session.is_none() || self.group_depth > 0 {
            return self.exec_entry(entry, label);
        }
        let mark = self.captures.len();
        self.st.expired_seen = false;
        let first = self.exec_entry(entry, label);
        if !self.st.expired_seen {
            return first;
        }
        self.captures.truncate(mark);
        self.reestablish()?;
        let second = self.exec_entry(entry, label);
        if self.st.expired_seen {
            return Err(
                "the session expired again straight after it was re-established".to_string(),
            );
        }
        second
    }

    fn exec_entry(&mut self, entry: &JsonValue, label: &str) -> Result<(), String> {
        if !where_matches(&self.engine, self.page_id, entry.get("where"))? {
            return Err(format!("workflow condition did not match at entry {label}"));
        }
        let action_values: Vec<JsonValue> =
            if let Some(what) = entry.get("what").and_then(JsonValue::as_array) {
                what.clone()
            } else {
                vec![entry.clone()]
            };
        for action_value in action_values {
            self.exec_action(&action_value)?;
        }
        Ok(())
    }

    fn settle(&mut self) -> Result<(), String> {
        self.st
            .settle(&mut self.engine, self.page_id, &mut self.captures)
    }

    fn exec_action(&mut self, action_value: &JsonValue) -> Result<(), String> {
        let action = action_value
            .get("action")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| "workflow action missing action".to_string())?;
        match action {
            "goto" | "navigate" => {
                let target = action_value
                    .get("url")
                    .and_then(JsonValue::as_str)
                    .map(str::to_string)
                    .or_else(|| {
                        action_value
                            .get("target")
                            .and_then(JsonValue::as_str)
                            .map(str::to_string)
                    })
                    .or_else(|| {
                        action_value
                            .get("args")
                            .and_then(JsonValue::as_array)
                            .and_then(|a| a.first())
                            .and_then(|v| resolve_arg(v, &self.params))
                    })
                    .ok_or_else(|| "goto action requires url or args[0]".to_string())?;
                // Navigation is observable even when the URL string is unchanged: it
                // replaces the document and clears page-local dynamic mutations.
                self.st.apply(&mut self.engine, self.page_id);
                self.engine.goto(self.page_id, &target)?;
                self.st
                    .after_navigation(&mut self.engine, self.page_id, &mut self.captures);
                self.settle()?;
            }
            "click" => {
                let (selector, nth) = forms::target(action_value)?;
                self.click(&selector, nth)?;
            }
            "wait" | "wait_for_selector" => {
                let selector = action_value
                    .get("selector")
                    .and_then(JsonValue::as_str)
                    .or_else(|| {
                        action_value
                            .get("args")
                            .and_then(JsonValue::as_array)
                            .and_then(|a| a.first())
                            .and_then(JsonValue::as_str)
                    });
                if let Some(selector) = selector {
                    wait_for_selector(
                        &self.engine,
                        self.page_id,
                        selector,
                        timeout_ms(action_value)?,
                    )?;
                } else if action == "wait" {
                    thread::sleep(Duration::from_millis(wait_duration_ms(action_value)?));
                } else {
                    return Err("wait_for_selector action requires selector or args[0]".to_string());
                }
            }
            "evaluate" | "eval" => {
                let js = action_value
                    .get("script")
                    .or_else(|| action_value.get("js"))
                    .and_then(JsonValue::as_str)
                    .or_else(|| {
                        action_value
                            .get("args")
                            .and_then(JsonValue::as_array)
                            .and_then(|a| a.first())
                            .and_then(JsonValue::as_str)
                    })
                    .ok_or_else(|| "evaluate action requires script".to_string())?;
                if !self
                    .st
                    .request_postback(&mut self.engine, self.page_id, js, None)
                {
                    self.engine.evaluate(self.page_id, js)?;
                }
                self.settle()?;
            }
            "extract" | "scrapeSchema" | "scrape_schema" => {
                let schema = action_value
                    .get("fields")
                    .or_else(|| action_value.get("schema"))
                    .or_else(|| {
                        action_value
                            .get("args")
                            .and_then(JsonValue::as_array)
                            .and_then(|a| a.first())
                    })
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let name = action_value
                    .get("name")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("extract");
                let result = extract_schema(&mut self.engine, self.page_id, &schema)?;
                self.captures.push(json!({name: result}));
            }
            "content" | "markdown" => {
                // `markdown` (the default) renders the live DOM as the other commands do: blocks stay apart. `"format": "text"`
                // is the raw concatenated text of the DOM, in which adjacent elements run together ("TitleBody").
                let text_format =
                    action_value.get("format").and_then(JsonValue::as_str) == Some("text");
                let content = if text_format {
                    self.engine.page_text(self.page_id)
                } else {
                    self.engine.page_document(self.page_id).map(|doc| {
                        let blocks = crate::to_blocks(
                            &doc.serialize_html(),
                            self.engine.page_url(self.page_id).unwrap_or(""),
                        );
                        crate::render(&blocks, None, 1).0
                    })
                }
                .ok_or_else(|| "content requested before a document was loaded".to_string())?;
                self.captures.push(json!({"markdown": content}));
            }
            "fill" | "type" | "select" | "check" | "uncheck" | "submit" => {
                self.form_action(action, action_value)?
            }
            "paginate" => self.paginate(action_value)?,
            "goto_page" => {
                let n = action_value
                    .get("n")
                    .and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                    })
                    .ok_or_else(|| "goto_page action requires n".to_string())?;
                self.goto_page(n)?;
                self.current_page = Some(n);
            }
            "for_each" => self.for_each(action_value)?,
            other => return Err(format!("unsupported workflow action: {other}")),
        }
        Ok(())
    }

    /// Click the `nth` (0-based) element matching `selector`: the page's click listeners run, and when none asked for a navigation
    /// the element's own default action does (a link, a submit button, a `javascript:` href, a `__doPostBack`).
    fn click(&mut self, selector: &str, nth: usize) -> Result<(), String> {
        let first = forms::nth_element(&self.engine, self.page_id, selector, nth);
        if first.is_none() {
            return Err(if nth == 0 {
                format!("click selector not found: {selector}")
            } else {
                format!("click selector not found: {selector} (match {nth})")
            });
        }
        if nth == 0 {
            let js = format!("document.querySelector({}).click()", quote_js(selector));
            self.engine.evaluate(self.page_id, &js)?;
        }
        let idx = forms::nth_element(&self.engine, self.page_id, selector, nth);
        self.click_default(idx)
    }

    /// What clicking element `idx` does when no script has already asked for a navigation.
    fn click_default(&mut self, idx: Option<usize>) -> Result<(), String> {
        if !self.engine.has_navigation_request(self.page_id) {
            let base = self.engine.page_url(self.page_id).unwrap_or("").to_string();
            let act = idx.and_then(|i| {
                self.engine
                    .page_document(self.page_id)
                    .map(|doc| crate::cdp::click_default(doc, i, &base))
            });
            match act {
                Some(crate::cdp::ClickDefault::RunScript(code)) => {
                    if !self
                        .st
                        .request_postback(&mut self.engine, self.page_id, &code, idx)
                    {
                        self.engine.evaluate(self.page_id, &code)?;
                    }
                }
                Some(crate::cdp::ClickDefault::Navigate(url)) => {
                    self.engine.request_navigation(self.page_id, &url, false)
                }
                Some(crate::cdp::ClickDefault::Submit(form, submitter)) => self
                    .engine
                    .request_form_submit(self.page_id, form, Some(submitter)),
                _ => {}
            }
        }
        self.settle()
    }
}

fn where_matches(
    engine: &Engine,
    page_id: u64,
    where_value: Option<&JsonValue>,
) -> Result<bool, String> {
    let Some(where_value) = where_value else {
        return Ok(true);
    };
    let where_object = where_value
        .as_object()
        .ok_or_else(|| "workflow where must be an object".to_string())?;
    if let Some(selectors) = where_object.get("selectors") {
        let selectors = selectors
            .as_array()
            .ok_or_else(|| "workflow where.selectors must be an array".to_string())?;
        for selector in selectors {
            let selector = selector
                .as_str()
                .ok_or_else(|| "workflow where.selectors entries must be strings".to_string())?;
            if !selector_matches(engine, page_id, selector) {
                return Ok(false);
            }
        }
    }
    if let Some(url_rule) = where_object.get("url") {
        let pattern = match url_rule {
            JsonValue::String(value) => value.as_str(),
            JsonValue::Object(rule) => rule
                .get("$regex")
                .and_then(JsonValue::as_str)
                .ok_or_else(|| "workflow where.url object requires string $regex".to_string())?,
            _ => return Err("workflow where.url must be a string or {$regex: string}".to_string()),
        };
        let regex = Regex::new(pattern)
            .map_err(|error| format!("invalid workflow where.url $regex {pattern:?}: {error}"))?;
        let current = engine.page_url(page_id).unwrap_or("");
        if !regex.is_match(current) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn selector_matches(engine: &Engine, page_id: u64, selector: &str) -> bool {
    engine
        .page_document(page_id)
        .and_then(|doc| crate::css::select_first(doc, selector))
        .is_some()
}

fn timeout_ms(action: &JsonValue) -> Result<u64, String> {
    optional_millis(action, &["timeout_ms", "timeout"]).map(|value| value.unwrap_or(5_000))
}

fn wait_duration_ms(action: &JsonValue) -> Result<u64, String> {
    optional_millis(
        action,
        &["duration_ms", "duration", "timeout_ms", "timeout"],
    )
    .map(|value| value.unwrap_or(0))
}

fn optional_millis(action: &JsonValue, keys: &[&str]) -> Result<Option<u64>, String> {
    for key in keys {
        if let Some(value) = action.get(*key) {
            return value
                .as_u64()
                .ok_or_else(|| format!("workflow {key} must be an unsigned millisecond value"))
                .map(Some);
        }
    }
    Ok(None)
}

fn wait_for_selector(
    engine: &Engine,
    page_id: u64,
    selector: &str,
    timeout: u64,
) -> Result<(), String> {
    let started = Instant::now();
    let limit = Duration::from_millis(timeout);
    loop {
        if selector_matches(engine, page_id, selector) {
            return Ok(());
        }
        if started.elapsed() >= limit {
            return Err(format!(
                "wait selector timed out after {timeout}ms: {selector}"
            ));
        }
        let remaining = limit.saturating_sub(started.elapsed());
        thread::sleep(remaining.min(Duration::from_millis(10)));
    }
}

fn extract_schema(
    engine: &mut Engine,
    page_id: u64,
    schema: &JsonValue,
) -> Result<JsonValue, String> {
    let mut out = Map::new();
    let Some(fields) = schema.as_object() else {
        return Ok(JsonValue::Object(out));
    };
    for (name, config) in fields {
        let cfg = config.as_object().cloned().unwrap_or_default();
        let selector = cfg
            .get("selector")
            .and_then(JsonValue::as_str)
            .unwrap_or("");
        if selector.is_empty() {
            out.insert(name.clone(), JsonValue::Null);
            continue;
        }
        let attr = cfg
            .get("attribute")
            .and_then(JsonValue::as_str)
            .unwrap_or("innerText");
        let all = cfg.get("all").and_then(JsonValue::as_bool).unwrap_or(false);
        if all {
            let values = read_all_fields(engine, page_id, selector, attr);
            out.insert(name.clone(), JsonValue::Array(values));
        } else {
            out.insert(name.clone(), read_field(engine, page_id, selector, attr));
        }
    }
    Ok(JsonValue::Object(out))
}

fn read_field(engine: &Engine, page_id: u64, selector: &str, attr: &str) -> JsonValue {
    if attr == "innerText" || attr == "textContent" {
        engine
            .query_all_text(page_id, selector)
            .into_iter()
            .next()
            .map(JsonValue::String)
            .unwrap_or(JsonValue::Null)
    } else {
        engine
            .query_all_attr(page_id, selector, attr)
            .into_iter()
            .next()
            .flatten()
            .map(JsonValue::String)
            .unwrap_or(JsonValue::Null)
    }
}

fn read_all_fields(engine: &Engine, page_id: u64, selector: &str, attr: &str) -> Vec<JsonValue> {
    if attr == "innerText" || attr == "textContent" {
        engine
            .query_all_text(page_id, selector)
            .into_iter()
            .map(JsonValue::String)
            .collect()
    } else {
        engine
            .query_all_attr(page_id, selector, attr)
            .into_iter()
            .map(|value| value.map(JsonValue::String).unwrap_or(JsonValue::Null))
            .collect()
    }
}

fn resolve_arg(value: &JsonValue, params: &JsonValue) -> Option<String> {
    if let Some(s) = value.as_str() {
        return Some(s.to_string());
    }
    value
        .get("$param")
        .and_then(JsonValue::as_str)
        .and_then(|p| resolve_param(params, p))
}

fn resolve_param(params: &JsonValue, name: &str) -> Option<String> {
    params
        .get(name)
        .and_then(JsonValue::as_str)
        .map(str::to_string)
}

fn quote_js(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn serve(html: &'static str, requests: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture server");
        let address = listener.local_addr().expect("fixture address");
        thread::spawn(move || {
            for _ in 0..requests {
                let (mut stream, _) = listener.accept().expect("fixture request");
                // Consume the complete request headers. Reading a fixed 1 KiB
                // prefix leaves client bytes unread; Linux then resets the
                // connection when the fixture drops the stream, which made
                // workflow assertions depend on header size.
                let mut request = Vec::with_capacity(4096);
                let mut chunk = [0_u8; 512];
                while request.len() < 16 * 1024 && !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&chunk[..n]),
                    }
                }
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    html.len(), html
                );
                // A client may abandon a probe after receiving headers. That is
                // a fixture-side connection outcome, not a panic that should
                // poison the next workflow request.
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://{address}/fixture.html")
    }

    #[test]
    fn click_runs_each_braced_arrow_mutation_once() {
        let url = serve(
            include_str!("../fixtures/firecrawl_maxun_t3_dynamic.html"),
            1,
        );
        let result = run(&json!({
            "url": url,
            "steps": [
                {"action": "click", "selector": "#next"},
                {"action": "wait_for_selector", "selector": ".record", "timeout_ms": 50},
                {"action": "extract", "name": "after", "fields": {
                    "status": {"selector": "#status", "attribute": "innerText"},
                    "ids": {"selector": ".record", "attribute": "data-id", "all": true}
                }},
                {"action": "content"}
            ]
        }))
        .expect("dynamic workflow succeeds");

        assert_eq!(result["captures"][0]["after"]["status"], "Page 2");
        assert_eq!(
            result["captures"][0]["after"]["ids"],
            json!(["three", "four"])
        );
        assert!(result["captures"][1]["markdown"]
            .as_str()
            .is_some_and(|content| content.contains("Page 2")
                && content.contains("Three")
                && content.contains("Four")));
    }

    #[test]
    fn missing_click_and_wait_are_errors_with_a_real_timeout() {
        // The native fetch path may make a retry/connection probe before the
        // document request. Keep the fixture alive for the whole test so an
        // assertion exercises workflow semantics rather than fixture teardown.
        let url = serve("<main><p id=present>ready</p></main>", 8);
        let click =
            run(&json!({"url": url, "steps": [{"action": "click", "selector": "#missing"}]}));
        assert!(click.unwrap_err().contains("click selector not found"));

        let started = Instant::now();
        let wait = run(&json!({
            "url": url,
            "steps": [{"action": "wait_for_selector", "selector": "#missing", "timeout_ms": 15}]
        }));
        assert!(wait.unwrap_err().contains("timed out"));
        assert!(started.elapsed() >= Duration::from_millis(10));
    }

    #[test]
    fn extraction_preserves_missing_attributes_order_and_navigation_reset() {
        let html = r#"<main><p class="row" data-id="first">A</p><p class="row">B</p><p class="row" data-id="third">C</p><button id="next">Next</button><script>document.getElementById('next').addEventListener('click', () => { document.querySelector('.row').textContent = 'Changed' });</script></main>"#;
        let url = serve(html, 8);
        let result = run(&json!({
            "url": url,
            "steps": [
                {"action": "extract", "name": "before", "fields": {
                    "ids": {"selector": ".row", "attribute": "data-id", "all": true}
                }},
                {"action": "click", "selector": "#next"},
                {"action": "goto", "url": url},
                {"action": "extract", "name": "after", "fields": {
                    "first": {"selector": ".row", "attribute": "innerText"}
                }}
            ]
        }))
        .expect("same URL navigation reloads the document");

        assert_eq!(
            result["captures"][0]["before"]["ids"],
            json!(["first", null, "third"])
        );
        assert_eq!(result["captures"][1]["after"]["first"], "A");
    }

    #[test]
    fn unmatched_where_is_not_a_successful_skip() {
        let url = serve("<main id=present>ready</main>", 8);
        let error = run(&json!({
            "url": url,
            "workflow": [{
                "where": {"selectors": ["#missing"]},
                "what": [{"action": "content"}]
            }]
        }))
        .unwrap_err();
        assert!(error.contains("condition did not match"));
    }
    /// A server that behaves like an ASP.NET Web Forms page: a session cookie is required, the hidden `__VS` field must be the one the
    /// last page rendered, `__doPostBack` links submit the form, and one postback answers with an attachment.
    fn webforms_like_server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture server");
        let address = listener.local_addr().expect("fixture address");
        thread::spawn(move || {
            for _ in 0..12 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut request = Vec::new();
                let mut chunk = [0_u8; 1024];
                let mut head_end = None;
                while head_end.is_none() && request.len() < 64 * 1024 {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&chunk[..n]),
                    }
                    head_end = request.windows(4).position(|w| w == b"\r\n\r\n");
                }
                let Some(he) = head_end else { continue };
                let head = String::from_utf8_lossy(&request[..he]).to_string();
                let want: usize = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse().unwrap_or(0))
                    })
                    .unwrap_or(0);
                while request.len() < he + 4 + want {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&chunk[..n]),
                    }
                }
                let body = String::from_utf8_lossy(&request[he + 4..]).to_string();
                let has_cookie = head.to_ascii_lowercase().contains("cookie: sid=abc123");
                let page = |label: &str, vs: &str, extra: &str| {
                    format!(
                        "<html><body><h1>{label}</h1><p>row one</p><form id=\"f\" method=\"post\" action=\"/Search\"><input type=\"hidden\" name=\"__EVENTTARGET\" id=\"__EVENTTARGET\" value=\"\"><input type=\"hidden\" name=\"__EVENTARGUMENT\" id=\"__EVENTARGUMENT\" value=\"\"><input type=\"hidden\" name=\"__VS\" value=\"{vs}\"><a id=\"next\" href=\"javascript:__doPostBack('gv','Page$2')\">next</a><a id=\"dl\" href=\"javascript:__doPostBack('dl','')\">download</a>{extra}<input type=\"submit\" name=\"btn\" value=\"Go\" id=\"go\"></form><script>var theForm = document.getElementById('f'); function __doPostBack(t, a) {{ theForm.__EVENTTARGET.value = t; theForm.__EVENTARGUMENT.value = a; theForm.submit(); }}</script></body></html>"
                    )
                };
                let (status, headers, payload): (&str, String, Vec<u8>) = if head.starts_with("GET")
                {
                    let mut h = String::from("Content-Type: text/html\r\n");
                    if !has_cookie {
                        h.push_str("Set-Cookie: sid=abc123; path=/; HttpOnly\r\n");
                    }
                    ("200 OK", h, page("PAGE 1", "VS1", "").into_bytes())
                } else if !has_cookie {
                    (
                        "500 Internal Server Error",
                        "Content-Type: text/html\r\n".into(),
                        b"<h1>session expired</h1>".to_vec(),
                    )
                } else if !body.contains("__VS=VS1") {
                    (
                        "500 Internal Server Error",
                        "Content-Type: text/html\r\n".into(),
                        b"<h1>Validation of viewstate MAC failed</h1>".to_vec(),
                    )
                } else if body.contains("__EVENTTARGET=dl") {
                    ("200 OK", "Content-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"REC-1.pdf\"\r\n".into(), b"%PDF-1.4 ATTACH-REC-1".to_vec())
                } else if body.contains("Page%242") {
                    (
                        "200 OK",
                        "Content-Type: text/html\r\n".into(),
                        page("PAGE 2", "VS1", "").into_bytes(),
                    )
                } else if body.contains("btn=Go") {
                    (
                        "200 OK",
                        "Content-Type: text/html\r\n".into(),
                        page("GO PRESSED", "VS1", "").into_bytes(),
                    )
                } else {
                    (
                        "400 Bad Request",
                        "Content-Type: text/html\r\n".into(),
                        b"<h1>unknown event</h1>".to_vec(),
                    )
                };
                let mut response = format!(
                    "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                )
                .into_bytes();
                response.extend_from_slice(&payload);
                let _ = stream.write_all(&response);
            }
        });
        format!("http://{address}/Search")
    }

    #[test]
    fn postback_links_and_submit_buttons_submit_the_form_with_the_session_cookie() {
        let url = webforms_like_server();
        let result = run(&json!({
            "url": url,
            "steps": [
                {"action": "content"},
                {"action": "click", "selector": "#next"},
                {"action": "content"},
                {"action": "click", "selector": "#go"},
                {"action": "content"}
            ]
        }))
        .expect("a postback workflow succeeds");
        let md = |i: usize| {
            result["captures"][i]["markdown"]
                .as_str()
                .unwrap_or("")
                .to_string()
        };
        assert!(md(0).contains("PAGE 1"), "{}", md(0));
        assert!(
            md(1).contains("PAGE 2"),
            "the javascript: postback link was followed with the cookie and hidden fields: {}",
            md(1)
        );
        assert!(
            md(2).contains("GO PRESSED"),
            "a submit button submits its form with its own name and value: {}",
            md(2)
        );
        // blocks stay apart in the markdown (they used to run together as "PAGE 2row one")
        assert!(md(1).contains("PAGE 2") && !md(1).contains("PAGE 2row one"));
    }

    #[test]
    fn a_post_that_answers_with_an_attachment_is_captured_as_a_download() {
        let url = webforms_like_server();
        let dir = std::env::temp_dir().join(format!("wf-workflow-dl-{}", std::process::id()));
        let result = run(&json!({
            "url": url,
            "download_dir": dir.to_string_lossy(),
            "steps": [{"action": "click", "selector": "#dl"}]
        }))
        .expect("a download workflow succeeds");
        let d = &result["captures"][0]["download"];
        assert_eq!(d["name"], "REC-1.pdf");
        assert_eq!(d["content_type"], "application/pdf");
        let bytes = std::fs::read(d["path"].as_str().expect("saved path")).expect("saved file");
        assert!(
            bytes.starts_with(b"%PDF") && String::from_utf8_lossy(&bytes).contains("ATTACH-REC-1")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_document_nested_far_beyond_any_real_page_does_not_overflow_the_stack() {
        // 100,000 nested divs: before the depth cap this aborted the process with a stack overflow
        let html: &'static str = Box::leak(
            format!(
                "<html><body>{}deep text CANARY{}</body></html>",
                "<div>".repeat(100_000),
                "</div>".repeat(100_000)
            )
            .into_boxed_str(),
        );
        let url = serve(html, 4);
        let result = run(&json!({"url": url, "steps": [{"action": "content", "format": "text"}]}))
            .expect("deep document");
        assert!(result["captures"][0]["markdown"]
            .as_str()
            .unwrap_or("")
            .contains("CANARY"));
    }
}
