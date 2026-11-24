//! Dynamic workflow contract for browserless Webfold automation.
//!
//! The contract accepts both a compact Webfold form (`steps`) and Maxun's
//! `where`/`what` form.  Navigation, selector clicks, waits, JavaScript evaluation and
//! structured extraction all operate on the same `Engine` page substrate. It is deliberately a
//! small contract: unsupported action shapes fail rather than silently claiming Maxun parity.

use crate::engine::{Engine, NavRequest};
use regex::Regex;
use serde_json::{json, Map, Value as JsonValue};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// The wall-clock budget of one navigation in a workflow run when the spec does not set one. A server that sends
/// headers and then trickles the body forever is refused by name ("navigation timeout") instead of hanging the run.
pub const DEFAULT_NAVIGATION_TIMEOUT_MS: u64 = 20_000;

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
    /// `download_dir`); otherwise the new document's `Set-Cookie` headers are absorbed. The capture is RETURNED, so the
    /// runner can record it in the checkpoint as it happens.
    fn after_navigation(&mut self, engine: &mut Engine, page_id: u64) -> Option<JsonValue> {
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
            Some(
                json!({"download": {"name": d.suggested_name, "url": d.url, "status": d.status, "bytes": d.body.len(), "content_type": ctype, "path": path}}),
            )
        } else {
            if let Some(h) = engine.page_headers(page_id) {
                self.absorb(&h);
            }
            None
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
    /// `location` changes), as a browser does after the call that asked for them returns. Bounded at 16 per action. The captures
    /// the navigations produced are RETURNED, so the runner can record them in the checkpoint as they happen.
    fn settle(&mut self, engine: &mut Engine, page_id: u64) -> Result<Vec<JsonValue>, String> {
        let mut captures = Vec::new();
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
            if let Some(capture) = self.after_navigation(engine, page_id) {
                captures.push(capture);
            }
        }
        Ok(captures)
    }
}

// ---- the workflow contract: steps, actions, conditions, variables, checkpoints -------------

/// One step of a workflow program: an optional gate (`where`) and the actions it runs.
#[derive(Clone, Debug)]
struct Step {
    /// The `where` condition of the step: a step whose condition does not hold is an error, as before.
    gate: Option<Cond>,
    actions: Vec<Action>,
}

/// What a step does. The JSON of an action is kept as it was written, so a template (`{{name}}`) in it is
/// resolved when the action RUNS, not when it is parsed.
#[derive(Clone, Debug)]
enum Action {
    /// Navigate to a URL (`url`, `target` or `args[0]`).
    Goto(JsonValue),
    /// Click the first element matching `selector`.
    Click(JsonValue),
    /// Wait for `selector`, or for `duration_ms`.
    Wait(JsonValue),
    /// Run `script` in the page.
    Evaluate(JsonValue),
    /// Read fields from the page into a capture, and (with `into`) into variables.
    Extract {
        name: String,
        fields: JsonValue,
        into: Option<String>,
        /// A pattern the extracted text is matched against; its groups become variables.
        regex: Option<String>,
        groups: Option<std::collections::BTreeMap<String, usize>>,
    },
    /// Capture the page as Markdown (`format: "text"` captures its raw text). With `include_form_text`, the text
    /// of an ordinary form is part of the capture (its controls stay excluded).
    Content {
        text_format: bool,
        include_form_text: bool,
    },
    /// Set a workflow variable.
    Set { name: String, value: JsonValue },
    /// Add a number to a variable (`by` may be a template).
    Inc { name: String, by: JsonValue },
    /// Set the value of a form control (an input, a textarea or a `<select>`): the value the next
    /// submission of that form carries.
    SetValue {
        selector: JsonValue,
        value: JsonValue,
    },
    /// Run `body` `count` times, or while `while_cond` holds.
    Loop {
        count: Option<u64>,
        while_cond: Option<Cond>,
        body: Vec<Step>,
    },
    /// Run `then_steps` or `else_steps`, depending on `when`.
    If {
        when: Cond,
        then_steps: Vec<Step>,
        else_steps: Vec<Step>,
    },
}

/// A condition a step or a loop asks about.
#[derive(Clone, Debug)]
enum Cond {
    /// Compare a variable with a value (`eq`, `ne`, `lt`, `lte`, `gt`, `gte`).
    Var {
        name: String,
        op: String,
        value: JsonValue,
    },
    /// The page's text contains a string.
    TextContains { needle: String },
    /// The page has an element matching a selector.
    SelectorExists { selector: String },
    /// Every selector of the list matches the page (the Maxun `where.selectors` form).
    Selectors { selectors: Vec<String> },
    /// The page's URL matches a regular expression (the Maxun `where.url` form).
    UrlMatches { pattern: String },
    /// Every condition holds.
    All(Vec<Cond>),
    /// Some condition holds.
    Any(Vec<Cond>),
    /// The condition does not hold.
    Not(Box<Cond>),
}

/// Where a run is in its program: one entry per nesting level (`step`, `action`, and the loop iteration in progress).
/// The `parent` fields say which action opened the program at this level, so another program at the same depth
/// (the other branch of an `if`, another loop body) starts afresh instead of inheriting its position.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
struct Level {
    #[serde(default)]
    parent_step: usize,
    #[serde(default)]
    parent_action: usize,
    #[serde(default)]
    step: usize,
    #[serde(default)]
    action: usize,
    #[serde(default)]
    iteration: u64,
}

/// The position of a run in its program.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
struct Cursor {
    #[serde(default)]
    levels: Vec<Level>,
}

/// What a checkpoint holds: where the run is, what it knows, and where it was.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct CheckpointState {
    #[serde(default)]
    vars: Map<String, JsonValue>,
    #[serde(default)]
    jar: Vec<(String, String)>,
    #[serde(default)]
    cursor: Cursor,
    /// How many captures the run had when the checkpoint was written.
    #[serde(default)]
    captures: u64,
    /// The URL the page was on: a resumed run reloads it (the session's state is server-side, so the page
    /// comes back as it was).
    #[serde(default)]
    url: String,
}

/// Parse the steps of a workflow program.
fn parse_program(value: &JsonValue) -> Result<Vec<Step>, String> {
    let entries = value
        .as_array()
        .ok_or("workflow requires steps or workflow array")?;
    let mut steps = Vec::with_capacity(entries.len());
    for entry in entries {
        steps.push(parse_step(entry)?);
    }
    Ok(steps)
}

/// Parse one step: its `where` gate and its actions (`what`, or the entry itself).
fn parse_step(entry: &JsonValue) -> Result<Step, String> {
    let gate = match entry.get("where") {
        Some(value) if !value.is_null() => Some(parse_cond(value)?),
        _ => None,
    };
    let action_values: Vec<JsonValue> = match entry.get("what").and_then(JsonValue::as_array) {
        Some(what) => what.clone(),
        None => vec![entry.clone()],
    };
    let mut actions = Vec::with_capacity(action_values.len());
    for value in action_values {
        actions.push(parse_action(&value)?);
    }
    Ok(Step { gate, actions })
}

/// Parse one action.
fn parse_action(value: &JsonValue) -> Result<Action, String> {
    let action = value
        .get("action")
        .and_then(JsonValue::as_str)
        .ok_or("workflow action missing action")?;
    match action {
        "goto" | "navigate" => Ok(Action::Goto(value.clone())),
        "click" => Ok(Action::Click(value.clone())),
        "wait" | "wait_for_selector" => Ok(Action::Wait(value.clone())),
        "evaluate" | "eval" => Ok(Action::Evaluate(value.clone())),
        "extract" | "scrapeSchema" | "scrape_schema" => {
            let fields = value
                .get("fields")
                .or_else(|| value.get("schema"))
                .or_else(|| {
                    value
                        .get("args")
                        .and_then(JsonValue::as_array)
                        .and_then(|a| a.first())
                })
                .cloned()
                .unwrap_or_else(|| json!({}));
            let name = value
                .get("name")
                .and_then(JsonValue::as_str)
                .unwrap_or("extract")
                .to_string();
            let into = value
                .get("into")
                .and_then(JsonValue::as_str)
                .map(str::to_string);
            let regex = value
                .get("regex")
                .and_then(JsonValue::as_str)
                .map(str::to_string);
            let groups = match value.get("groups").and_then(JsonValue::as_object) {
                Some(groups) => {
                    let mut out = std::collections::BTreeMap::new();
                    for (name, index) in groups {
                        let index = index.as_u64().unwrap_or(0) as usize;
                        out.insert(name.clone(), index);
                    }
                    Some(out)
                }
                None => None,
            };
            Ok(Action::Extract {
                name,
                fields,
                into,
                regex,
                groups,
            })
        }
        "content" | "markdown" => Ok(Action::Content {
            text_format: value.get("format").and_then(JsonValue::as_str) == Some("text"),
            include_form_text: value
                .get("include_form_text")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false),
        }),
        "set" | "set_var" => {
            let name = value
                .get("name")
                .and_then(JsonValue::as_str)
                .ok_or("set action requires name")?
                .to_string();
            let value = value
                .get("value")
                .cloned()
                .ok_or("set action requires value")?;
            Ok(Action::Set { name, value })
        }
        "inc" | "increment" => {
            let name = value
                .get("name")
                .and_then(JsonValue::as_str)
                .ok_or("inc action requires name")?
                .to_string();
            let by = value.get("by").cloned().unwrap_or_else(|| json!(1));
            Ok(Action::Inc { name, by })
        }
        "set_value" | "fill" => {
            let selector = value
                .get("selector")
                .or_else(|| value.get("field"))
                .cloned()
                .ok_or("set_value action requires selector")?;
            let new_value = value
                .get("value")
                .cloned()
                .ok_or("set_value action requires value")?;
            Ok(Action::SetValue {
                selector,
                value: new_value,
            })
        }
        "loop" | "for" => {
            let count = value
                .get("count")
                .or_else(|| value.get("times"))
                .and_then(JsonValue::as_u64);
            let while_cond = match value.get("while").or_else(|| value.get("until")) {
                Some(condition) if !condition.is_null() => Some(parse_cond(condition)?),
                _ => None,
            };
            let body = value
                .get("steps")
                .or_else(|| value.get("body"))
                .ok_or("loop action requires steps")?;
            Ok(Action::Loop {
                count,
                while_cond,
                body: parse_program(body)?,
            })
        }
        "if" | "branch" => {
            let when = value
                .get("when")
                .or_else(|| value.get("condition"))
                .ok_or("if action requires when")?;
            let then_steps = value
                .get("then")
                .map(parse_program)
                .transpose()?
                .unwrap_or_default();
            let else_steps = value
                .get("else")
                .map(parse_program)
                .transpose()?
                .unwrap_or_default();
            Ok(Action::If {
                when: parse_cond(when)?,
                then_steps,
                else_steps,
            })
        }
        other => Err(format!("unsupported workflow action: {other}")),
    }
}

/// Parse a condition.
fn parse_cond(value: &JsonValue) -> Result<Cond, String> {
    let object = value
        .as_object()
        .ok_or("workflow condition must be an object")?;
    if let Some(inner) = object.get("all") {
        let list = inner
            .as_array()
            .ok_or("workflow condition all must be an array")?;
        return Ok(Cond::All(
            list.iter().map(parse_cond).collect::<Result<Vec<_>, _>>()?,
        ));
    }
    if let Some(inner) = object.get("any") {
        let list = inner
            .as_array()
            .ok_or("workflow condition any must be an array")?;
        return Ok(Cond::Any(
            list.iter().map(parse_cond).collect::<Result<Vec<_>, _>>()?,
        ));
    }
    if let Some(inner) = object.get("not") {
        return Ok(Cond::Not(Box::new(parse_cond(inner)?)));
    }
    if let Some(name) = object.get("var").and_then(JsonValue::as_str) {
        let op = object
            .get("op")
            .and_then(JsonValue::as_str)
            .unwrap_or("eq")
            .to_ascii_lowercase();
        let value = object.get("value").cloned().unwrap_or(JsonValue::Null);
        return Ok(Cond::Var {
            name: name.to_string(),
            op,
            value,
        });
    }
    if let Some(needle) = object.get("text_contains").and_then(JsonValue::as_str) {
        return Ok(Cond::TextContains {
            needle: needle.to_string(),
        });
    }
    if let Some(selector) = object.get("selector_exists").and_then(JsonValue::as_str) {
        return Ok(Cond::SelectorExists {
            selector: selector.to_string(),
        });
    }
    if let Some(selectors) = object.get("selectors") {
        let list = selectors
            .as_array()
            .ok_or("workflow condition selectors must be an array")?;
        let mut out = Vec::with_capacity(list.len());
        for selector in list {
            let selector = selector
                .as_str()
                .ok_or("workflow condition selectors entries must be strings")?;
            out.push(selector.to_string());
        }
        return Ok(Cond::Selectors { selectors: out });
    }
    if let Some(url) = object.get("url") {
        let pattern = match url {
            JsonValue::String(pattern) => pattern.clone(),
            JsonValue::Object(rule) => rule
                .get("$regex")
                .and_then(JsonValue::as_str)
                .ok_or("workflow condition url object requires string $regex".to_string())?
                .to_string(),
            _ => {
                return Err(
                    "workflow condition url must be a string or {$regex: string}".to_string(),
                )
            }
        };
        return Ok(Cond::UrlMatches { pattern });
    }
    Err("workflow condition must name a var, text_contains, selector_exists, selectors, url, all, any or not".to_string())
}

/// Replace `{{name}}` in a value with the variable's value. A missing variable is left as it was written.
fn substitute(value: &JsonValue, vars: &Map<String, JsonValue>) -> JsonValue {
    match value {
        JsonValue::String(text) => {
            let mut out = text.clone();
            for (name, value) in vars {
                let needle = format!("{{{{{name}}}}}");
                if out.contains(&needle) {
                    let replacement = match value {
                        JsonValue::String(text) => text.clone(),
                        other => other.to_string(),
                    };
                    out = out.replace(&needle, &replacement);
                }
            }
            JsonValue::String(out)
        }
        JsonValue::Array(items) => {
            JsonValue::Array(items.iter().map(|item| substitute(item, vars)).collect())
        }
        JsonValue::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map {
                out.insert(key.clone(), substitute(item, vars));
            }
            JsonValue::Object(out)
        }
        other => other.clone(),
    }
}

/// The text of a value: a string as it is, anything else as its JSON text. A whole number reads as an integer
/// ("2", not "2.0"), so a page number in a postback argument is the number the server rendered.
fn as_text(value: &JsonValue) -> String {
    match value {
        JsonValue::String(text) => text.clone(),
        JsonValue::Null => String::new(),
        JsonValue::Number(number) => match number.as_f64() {
            Some(value) if value.fract() == 0.0 && value.abs() < 9.0e15 => {
                format!("{}", value as i64)
            }
            _ => number.to_string(),
        },
        other => other.to_string(),
    }
}

/// A number as JSON: an integer when it is whole, so a counter reads "2" and not "2.0".
fn number(value: f64) -> JsonValue {
    if value.fract() == 0.0 && value.abs() < 9.0e15 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

/// Compare two values with an operator (`eq`, `ne`, `lt`, `lte`, `gt`, `gte`). Numbers compare as numbers,
/// everything else as text.
fn compare(op: &str, left: &JsonValue, right: &JsonValue) -> bool {
    let numeric = match (left, right) {
        (JsonValue::Number(a), JsonValue::Number(b)) => Some((
            a.as_f64().unwrap_or_default(),
            b.as_f64().unwrap_or_default(),
        )),
        (JsonValue::String(a), JsonValue::String(b)) => {
            match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
                (Ok(x), Ok(y)) => Some((x, y)),
                _ => None,
            }
        }
        (JsonValue::Number(a), JsonValue::String(b)) => b
            .trim()
            .parse::<f64>()
            .ok()
            .map(|y| (a.as_f64().unwrap_or_default(), y)),
        (JsonValue::String(a), JsonValue::Number(b)) => a
            .trim()
            .parse::<f64>()
            .ok()
            .map(|x| (x, b.as_f64().unwrap_or_default())),
        _ => None,
    };
    match op {
        "eq" | "==" => numeric
            .map(|(x, y)| (x - y).abs() < f64::EPSILON)
            .unwrap_or_else(|| as_text(left) == as_text(right)),
        "ne" | "!=" => !compare("eq", left, right),
        "lt" | "<" => numeric
            .map(|(x, y)| x < y)
            .unwrap_or_else(|| as_text(left) < as_text(right)),
        "lte" | "<=" => numeric
            .map(|(x, y)| x <= y)
            .unwrap_or_else(|| as_text(left) <= as_text(right)),
        "gt" | ">" => numeric
            .map(|(x, y)| x > y)
            .unwrap_or_else(|| as_text(left) > as_text(right)),
        "gte" | ">=" => numeric
            .map(|(x, y)| x >= y)
            .unwrap_or_else(|| as_text(left) >= as_text(right)),
        _ => false,
    }
}

/// The state of a run: the page, the cookie jar, the variables, the captures and the position in the program.
struct Runner {
    engine: Engine,
    page_id: u64,
    state: RunState,
    vars: Map<String, JsonValue>,
    captures: Vec<JsonValue>,
    cursor: Cursor,
    params: JsonValue,
    /// The directory the checkpoint lives in (`state.json` and `captures.jsonl`).
    checkpoint: Option<PathBuf>,
}

impl Runner {
    fn new(engine: Engine, page_id: u64, params: JsonValue, checkpoint: Option<PathBuf>) -> Self {
        Self {
            engine,
            page_id,
            state: RunState::default(),
            vars: Map::new(),
            captures: Vec::new(),
            cursor: Cursor::default(),
            params,
            checkpoint,
        }
    }

    /// The cursor of one nesting level.
    fn level_cursor(&self, level: usize) -> Level {
        self.cursor.levels.get(level).cloned().unwrap_or_default()
    }

    /// Set the cursor of one nesting level.
    fn set_level_cursor(&mut self, level: usize, step: usize, action: usize, iteration: u64) {
        while self.cursor.levels.len() <= level {
            self.cursor.levels.push(Level::default());
        }
        let entry = &mut self.cursor.levels[level];
        entry.step = step;
        entry.action = action;
        entry.iteration = iteration;
    }

    /// Start a nesting level afresh (a loop body begins again in its next iteration).
    fn reset_level(&mut self, level: usize) {
        if level < self.cursor.levels.len() {
            let entry = &mut self.cursor.levels[level];
            entry.step = 0;
            entry.action = 0;
            entry.iteration = 0;
        }
    }

    /// Record a capture: in the run, and in the checkpoint's capture log.
    fn capture(&mut self, value: JsonValue) {
        if let Some(dir) = self.checkpoint.clone() {
            let _ = std::fs::create_dir_all(&dir);
            if let Ok(line) = serde_json::to_string(&value) {
                use std::io::Write;
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(dir.join("captures.jsonl"))
                {
                    let _ = writeln!(file, "{line}");
                }
            }
        }
        self.captures.push(value);
    }

    /// Write the checkpoint: where the run is, what it knows, and where it was.
    fn save_checkpoint(&mut self) -> Result<(), String> {
        let Some(dir) = self.checkpoint.clone() else {
            return Ok(());
        };
        std::fs::create_dir_all(&dir).map_err(|e| format!("checkpoint directory: {e}"))?;
        let state = CheckpointState {
            vars: self.vars.clone(),
            jar: self.state.jar.clone(),
            cursor: self.cursor.clone(),
            captures: self.captures.len() as u64,
            url: self
                .engine
                .page_url(self.page_id)
                .unwrap_or_default()
                .to_string(),
        };
        let text = serde_json::to_string(&state).map_err(|e| format!("checkpoint state: {e}"))?;
        let path = dir.join("state.json");
        let temporary = dir.join("state.json.tmp");
        std::fs::write(&temporary, text).map_err(|e| format!("checkpoint write: {e}"))?;
        std::fs::rename(&temporary, &path).map_err(|e| format!("checkpoint rename: {e}"))?;
        Ok(())
    }

    /// The value of a variable, as text.
    fn var_text(&self, name: &str) -> Option<String> {
        self.vars.get(name).map(as_text)
    }

    /// The value an action assigns: the written value with its templates resolved, and its arithmetic
    /// (`{"$add": [a, b]}`, `{"$sub": [a, b]}`) evaluated.
    fn resolve_value(&self, value: &JsonValue) -> JsonValue {
        let value = substitute(value, &self.vars);
        if let Some(object) = value.as_object() {
            if let Some(operands) = object.get("$add").and_then(JsonValue::as_array) {
                let total: f64 = operands
                    .iter()
                    .map(|operand| operand.as_f64().unwrap_or(0.0))
                    .sum();
                return number(total);
            }
            if let Some(operands) = object.get("$sub").and_then(JsonValue::as_array) {
                let first = operands.first().and_then(JsonValue::as_f64).unwrap_or(0.0);
                let second = operands.get(1).and_then(JsonValue::as_f64).unwrap_or(0.0);
                return number(first - second);
            }
        }
        value
    }

    /// Does a condition hold?
    fn eval_cond(&self, cond: &Cond) -> Result<bool, String> {
        Ok(match cond {
            Cond::Var { name, op, value } => {
                let left = self.vars.get(name).cloned().unwrap_or(JsonValue::Null);
                let right = substitute(value, &self.vars);
                compare(op, &left, &right)
            }
            Cond::TextContains { needle } => {
                let needle = substitute(&JsonValue::String(needle.clone()), &self.vars);
                let needle = as_text(&needle);
                self.engine
                    .page_text(self.page_id)
                    .is_some_and(|text| text.contains(&needle))
            }
            Cond::SelectorExists { selector } => {
                let selector = substitute(&JsonValue::String(selector.clone()), &self.vars);
                let selector = as_text(&selector);
                self.engine
                    .page_document(self.page_id)
                    .and_then(|doc| crate::css::select_first(doc, &selector))
                    .is_some()
            }
            Cond::Selectors { selectors } => {
                for selector in selectors {
                    let selector = substitute(&JsonValue::String(selector.clone()), &self.vars);
                    let selector = as_text(&selector);
                    let matched = self
                        .engine
                        .page_document(self.page_id)
                        .and_then(|doc| crate::css::select_first(doc, &selector))
                        .is_some();
                    if !matched {
                        return Ok(false);
                    }
                }
                true
            }
            Cond::UrlMatches { pattern } => {
                let pattern = substitute(&JsonValue::String(pattern.clone()), &self.vars);
                let pattern = as_text(&pattern);
                let regex = Regex::new(&pattern).map_err(|error| {
                    format!("invalid workflow condition url $regex {pattern:?}: {error}")
                })?;
                let current = self.engine.page_url(self.page_id).unwrap_or("");
                regex.is_match(current)
            }
            Cond::All(list) => {
                for cond in list {
                    if !self.eval_cond(cond)? {
                        return Ok(false);
                    }
                }
                true
            }
            Cond::Any(list) => {
                for cond in list {
                    if self.eval_cond(cond)? {
                        return Ok(true);
                    }
                }
                false
            }
            Cond::Not(inner) => !self.eval_cond(inner)?,
        })
    }

    /// Run a program (the steps of the run, or of a loop body or a branch).
    fn run_program(
        &mut self,
        steps: &[Step],
        level: usize,
        parent: (usize, usize),
    ) -> Result<(), String> {
        // The cursor of this level belongs to the program that runs here: another program at the same depth (the
        // other branch of an `if`, another loop body) starts afresh.
        while self.cursor.levels.len() <= level {
            self.cursor.levels.push(Level::default());
        }
        {
            let entry = &mut self.cursor.levels[level];
            if entry.parent_step != parent.0 || entry.parent_action != parent.1 {
                *entry = Level {
                    parent_step: parent.0,
                    parent_action: parent.1,
                    ..Level::default()
                };
            }
        }
        let mut step_index = self.level_cursor(level).step;
        let mut action_index = self.level_cursor(level).action;
        while step_index < steps.len() {
            let step = &steps[step_index];
            if let Some(gate) = &step.gate {
                if !self.eval_cond(gate)? {
                    return Err(format!(
                        "workflow condition did not match at entry {step_index}"
                    ));
                }
            }
            while action_index < step.actions.len() {
                let action = step.actions[action_index].clone();
                // The cursor names the action that is about to run: a run interrupted inside it resumes there.
                let saved = self.level_cursor(level);
                let iteration = if saved.step == step_index && saved.action == action_index {
                    saved.iteration
                } else {
                    0
                };
                self.set_level_cursor(level, step_index, action_index, iteration);
                self.exec_action(&action, level, step_index, action_index)?;
                action_index += 1;
                self.set_level_cursor(level, step_index, action_index, iteration);
                self.save_checkpoint()?;
            }
            step_index += 1;
            action_index = 0;
            self.set_level_cursor(level, step_index, action_index, 0);
        }
        Ok(())
    }

    /// Run one action.
    fn exec_action(
        &mut self,
        action: &Action,
        level: usize,
        step_index: usize,
        action_index: usize,
    ) -> Result<(), String> {
        match action {
            Action::Goto(value) => {
                let target = self.resolve_target(value)?;
                self.state.apply(&mut self.engine, self.page_id);
                self.engine.goto(self.page_id, &target)?;
                self.after_navigation()?;
                let captures = self.state.settle(&mut self.engine, self.page_id)?;
                for capture in captures {
                    self.capture(capture);
                }
                Ok(())
            }
            Action::Click(value) => {
                let selector = self.resolve_selector(value)?;
                if !self.selector_matches(&selector) {
                    return Err(format!("click selector not found: {selector}"));
                }
                let js = format!("document.querySelector({}).click()", quote_js(&selector));
                self.engine.evaluate(self.page_id, &js)?;
                if !self.engine.has_navigation_request(self.page_id) {
                    // no script asked for a navigation: the element's own default action (a link, a submit button)
                    let base = self.engine.page_url(self.page_id).unwrap_or("").to_string();
                    let act = self.engine.page_document(self.page_id).and_then(|doc| {
                        crate::css::select_first(doc, &selector)
                            .map(|idx| crate::cdp::click_default(doc, idx, &base))
                    });
                    match act {
                        Some(crate::cdp::ClickDefault::RunScript(code)) => {
                            let from = self
                                .engine
                                .page_document(self.page_id)
                                .and_then(|doc| crate::css::select_first(doc, &selector));
                            if !self.state.request_postback(
                                &mut self.engine,
                                self.page_id,
                                &code,
                                from,
                            ) {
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
                let captures = self.state.settle(&mut self.engine, self.page_id)?;
                for capture in captures {
                    self.capture(capture);
                }
                Ok(())
            }
            Action::Wait(value) => {
                let selector = self.optional_string(value, &["selector", "args"]);
                let timeout = timeout_ms(value)?;
                if let Some(selector) = selector {
                    wait_for_selector(&self.engine, self.page_id, &selector, timeout)?;
                } else if value.get("action").and_then(JsonValue::as_str) == Some("wait") {
                    thread::sleep(Duration::from_millis(wait_duration_ms(value)?));
                } else {
                    return Err("wait_for_selector action requires selector or args[0]".to_string());
                }
                Ok(())
            }
            Action::Evaluate(value) => {
                let script = self.resolve_script(value)?;
                if !self
                    .state
                    .request_postback(&mut self.engine, self.page_id, &script, None)
                {
                    self.engine.evaluate(self.page_id, &script)?;
                }
                let captures = self.state.settle(&mut self.engine, self.page_id)?;
                for capture in captures {
                    self.capture(capture);
                }
                Ok(())
            }
            Action::Extract {
                name,
                fields,
                into,
                regex,
                groups,
            } => {
                let fields = substitute(fields, &self.vars);
                let result = extract_schema(&mut self.engine, self.page_id, &fields)?;
                // A pattern over the extracted text: its groups become variables (the page number and the
                // page count of a pager, for instance).
                if let Some(pattern) = regex {
                    let pattern = substitute(&JsonValue::String(pattern.clone()), &self.vars);
                    let pattern = as_text(&pattern);
                    let regex = Regex::new(&pattern)
                        .map_err(|error| format!("invalid extract regex {pattern:?}: {error}"))?;
                    let text = result
                        .as_object()
                        .map(|map| {
                            map.values()
                                .filter_map(|value| value.as_str())
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                        .unwrap_or_default();
                    if let Some(captures) = regex.captures(&text) {
                        if let Some(groups) = groups {
                            for (group, index) in groups {
                                if let Some(matched) = captures.get(*index) {
                                    self.vars.insert(
                                        group.clone(),
                                        JsonValue::String(matched.as_str().to_string()),
                                    );
                                }
                            }
                        }
                    }
                }
                if let Some(into) = into {
                    if let Some(map) = result.as_object() {
                        for (key, value) in map {
                            self.vars.insert(format!("{into}.{key}"), value.clone());
                            self.vars.insert(key.clone(), value.clone());
                        }
                    }
                }
                let capture = json!({name.clone(): result});
                self.capture(capture);
                Ok(())
            }
            Action::Content {
                text_format,
                include_form_text,
            } => {
                let content = if *text_format {
                    self.engine.page_text(self.page_id)
                } else {
                    self.engine.page_document(self.page_id).map(|doc| {
                        let html = doc.serialize_html();
                        let url = self.engine.page_url(self.page_id).unwrap_or("");
                        let blocks = if *include_form_text {
                            crate::html_extract::to_blocks_with_options(
                                &html,
                                url,
                                &crate::html_extract::ExtractionOptions {
                                    form_content:
                                        crate::html_extract::FormContentPolicy::IncludeNonControlText,
                                    ..Default::default()
                                },
                            )
                        } else {
                            crate::to_blocks(&html, url)
                        };
                        crate::render(&blocks, None, 1).0
                    })
                }
                .ok_or_else(|| "content requested before a document was loaded".to_string())?;
                self.capture(json!({"markdown": content}));
                Ok(())
            }
            Action::Set { name, value } => {
                let value = self.resolve_value(value);
                self.vars.insert(name.clone(), value);
                Ok(())
            }
            Action::Inc { name, by } => {
                let by = self.resolve_value(by);
                let current = self.vars.get(name).cloned().unwrap_or(JsonValue::Null);
                let current = current.as_f64().unwrap_or(0.0);
                let step = by.as_f64().unwrap_or(1.0);
                self.vars.insert(name.clone(), number(current + step));
                Ok(())
            }
            Action::SetValue { selector, value } => {
                let selector = self.resolve_selector_value(selector)?;
                let value = substitute(value, &self.vars);
                let value = as_text(&value);
                set_form_value(&mut self.engine, self.page_id, &selector, &value)?;
                Ok(())
            }
            Action::Loop {
                count,
                while_cond,
                body,
            } => {
                let saved = self.level_cursor(level);
                let resuming = saved.step == step_index && saved.action == action_index;
                let mut iteration = if resuming { saved.iteration } else { 0 };
                loop {
                    if let Some(count) = count {
                        if iteration >= *count {
                            break;
                        }
                    }
                    if let Some(cond) = while_cond {
                        if !self.eval_cond(cond)? {
                            break;
                        }
                    }
                    self.vars.insert("index".to_string(), json!(iteration));
                    self.vars
                        .insert("iteration".to_string(), json!(iteration + 1));
                    self.set_level_cursor(level, step_index, action_index, iteration);
                    self.run_program(body, level + 1, (step_index, action_index))?;
                    iteration += 1;
                    self.set_level_cursor(level, step_index, action_index, iteration);
                    self.reset_level(level + 1);
                    self.save_checkpoint()?;
                }
                Ok(())
            }
            Action::If {
                when,
                then_steps,
                else_steps,
            } => {
                let branch = if self.eval_cond(when)? {
                    then_steps
                } else {
                    else_steps
                };
                self.run_program(branch, level + 1, (step_index, action_index))
            }
        }
    }

    /// Bookkeeping after a navigation: a download becomes a capture, the headers become the cookie jar.
    fn after_navigation(&mut self) -> Result<(), String> {
        if let Some(capture) = self.state.after_navigation(&mut self.engine, self.page_id) {
            self.capture(capture);
        }
        Ok(())
    }

    /// Does the page have an element matching this selector?
    fn selector_matches(&self, selector: &str) -> bool {
        self.engine
            .page_document(self.page_id)
            .and_then(|doc| crate::css::select_first(doc, selector))
            .is_some()
    }

    /// The URL a `goto` action navigates to.
    fn resolve_target(&self, value: &JsonValue) -> Result<String, String> {
        let value = substitute(value, &self.vars);
        value
            .get("url")
            .and_then(JsonValue::as_str)
            .map(str::to_string)
            .or_else(|| {
                value
                    .get("target")
                    .and_then(JsonValue::as_str)
                    .map(str::to_string)
            })
            .or_else(|| {
                value
                    .get("args")
                    .and_then(JsonValue::as_array)
                    .and_then(|a| a.first())
                    .and_then(|v| resolve_arg(v, &self.params))
            })
            .ok_or_else(|| "goto action requires url or args[0]".to_string())
    }

    /// The selector a `click` action targets.
    fn resolve_selector(&self, value: &JsonValue) -> Result<String, String> {
        let value = substitute(value, &self.vars);
        value
            .get("selector")
            .and_then(JsonValue::as_str)
            .map(str::to_string)
            .or_else(|| {
                value
                    .get("args")
                    .and_then(JsonValue::as_array)
                    .and_then(|a| a.first())
                    .and_then(JsonValue::as_str)
                    .map(str::to_string)
            })
            .ok_or_else(|| "click action requires selector".to_string())
    }

    /// The selector a `set_value` action targets: the selector itself, or an object naming it.
    fn resolve_selector_value(&self, value: &JsonValue) -> Result<String, String> {
        let value = substitute(value, &self.vars);
        match &value {
            JsonValue::String(text) => Ok(text.clone()),
            other => other
                .get("selector")
                .or_else(|| other.get("field"))
                .and_then(JsonValue::as_str)
                .map(str::to_string)
                .ok_or_else(|| "set_value action requires selector".to_string()),
        }
    }

    /// The script an `evaluate` action runs.
    fn resolve_script(&self, value: &JsonValue) -> Result<String, String> {
        let value = substitute(value, &self.vars);
        value
            .get("script")
            .or_else(|| value.get("js"))
            .and_then(JsonValue::as_str)
            .map(str::to_string)
            .or_else(|| {
                value
                    .get("args")
                    .and_then(JsonValue::as_array)
                    .and_then(|a| a.first())
                    .and_then(|v| resolve_arg(v, &self.params))
            })
            .ok_or_else(|| "evaluate action requires script".to_string())
    }

    /// An optional string field of an action (`selector`, or `args[0]`).
    fn optional_string(&self, value: &JsonValue, keys: &[&str]) -> Option<String> {
        let value = substitute(value, &self.vars);
        for key in keys {
            if let Some(text) = value.get(*key).and_then(JsonValue::as_str) {
                return Some(text.to_string());
            }
        }
        if let Some(args) = value.get("args").and_then(JsonValue::as_array) {
            if let Some(text) = args.first().and_then(JsonValue::as_str) {
                return Some(text.to_string());
            }
        }
        None
    }
}

/// Set the value of a form control: an input or a textarea takes the value as its `value`; a `<select>` marks
/// the option with that value as the selected one (and unmarks the others), so the next submission of the
/// form carries it.
fn set_form_value(
    engine: &mut Engine,
    page_id: u64,
    selector: &str,
    value: &str,
) -> Result<(), String> {
    let doc = engine
        .page_document_mut(page_id)
        .ok_or("form value set before a document was loaded")?;
    let index = crate::css::select_first(doc, selector)
        .ok_or_else(|| format!("form control not found: {selector}"))?;
    let tag = doc
        .elements
        .get(index)
        .map(|element| element.tag_name.to_ascii_lowercase())
        .unwrap_or_default();
    if tag == "select" {
        let options = crate::engine::select_options(doc, index);
        let mut found = false;
        for option in options {
            let option_value = doc
                .elements
                .get(option)
                .and_then(|element| element.attr("value").map(str::to_string))
                .unwrap_or_else(|| doc.inner_text(option));
            let matches = option_value == value;
            doc.set_attribute(
                option,
                "selected",
                if matches { Some("selected") } else { None },
            );
            if matches {
                found = true;
            }
        }
        if !found {
            return Err(format!("no option with value {value:?} in {selector}"));
        }
    } else {
        doc.set_attribute(index, "value", Some(value));
    }
    Ok(())
}

/// Run a workflow document. `start_url`/`url` are preferred; Maxun-style callers may supply
/// `params.targetUrl` and a `goto` action instead.
///
/// The document may name a `checkpoint` directory: the run records where it is, what it knows and what it has
/// captured there, and with `"resume": true` it continues from that point instead of starting over.
pub fn run(spec: &JsonValue) -> Result<JsonValue, String> {
    let params = spec.get("params").cloned().unwrap_or_else(|| json!({}));
    let initial = spec
        .get("start_url")
        .or_else(|| spec.get("url"))
        .and_then(JsonValue::as_str)
        .map(str::to_string)
        .or_else(|| resolve_param(&params, "targetUrl"))
        .ok_or_else(|| "workflow requires start_url, url, or params.targetUrl".to_string())?;

    let steps_value = spec
        .get("steps")
        .or_else(|| spec.get("workflow"))
        .ok_or("workflow requires steps or workflow array")?;
    let program = parse_program(steps_value)?;

    let checkpoint = spec
        .get("checkpoint")
        .and_then(JsonValue::as_str)
        .map(PathBuf::from);
    let resume = spec
        .get("resume")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);

    let mut engine = Engine::new();
    engine.set_capture_downloads(true);
    // One navigation of a workflow is bounded: `timeout_ms` in the spec (or the CLI's `--timeout`) sets it.
    let navigation_timeout_ms = spec
        .get("timeout_ms")
        .and_then(JsonValue::as_u64)
        .unwrap_or(DEFAULT_NAVIGATION_TIMEOUT_MS);
    engine.set_navigation_timeout(Duration::from_millis(navigation_timeout_ms));
    let page_id = engine.new_page(&initial);

    let mut runner = Runner::new(engine, page_id, params, checkpoint.clone());
    runner.state.download_dir = spec
        .get("download_dir")
        .and_then(JsonValue::as_str)
        .map(PathBuf::from);

    if resume {
        let dir = checkpoint
            .as_ref()
            .ok_or("workflow resume needs a checkpoint path")?;
        let text = std::fs::read_to_string(dir.join("state.json"))
            .map_err(|e| format!("checkpoint read: {e}"))?;
        let state: CheckpointState =
            serde_json::from_str(&text).map_err(|e| format!("checkpoint parse: {e}"))?;
        runner.vars = state.vars;
        runner.state.jar = state.jar;
        runner.cursor = state.cursor;
        runner.captures = load_checkpoint_captures(dir, state.captures);
        // The page the run was on: the session's state is server-side, so it comes back as it was.
        if !state.url.is_empty() {
            runner.engine.goto(page_id, &state.url)?;
            runner.after_navigation()?;
        }
    } else {
        runner.engine.goto(page_id, &initial)?;
        runner.after_navigation()?;
    }

    runner.run_program(&program, 0, (usize::MAX, usize::MAX))?;

    // `final` is the last explicitly requested capture. It never triggers an unrequested
    // post-action extraction, which would make a workflow appear to have scraped data it did
    // not ask to read.
    let final_result = runner.captures.last().cloned().unwrap_or(JsonValue::Null);
    Ok(json!({
        "url": runner.engine.page_url(page_id).unwrap_or(&initial),
        "captures": runner.captures,
        "final": final_result,
        "vars": JsonValue::Object(runner.vars.clone()),
        "status": "ok"
    }))
}

/// The captures a checkpoint holds: the first `count` of the capture log (a capture written by an action that
/// was interrupted is not counted, so it is produced again rather than kept twice).
fn load_checkpoint_captures(dir: &Path, count: u64) -> Vec<JsonValue> {
    let Ok(text) = std::fs::read_to_string(dir.join("captures.jsonl")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in text.lines() {
        if out.len() as u64 >= count {
            break;
        }
        match serde_json::from_str::<JsonValue>(line) {
            Ok(value) => out.push(value),
            Err(_) => break,
        }
    }
    out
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

    /// A server that sends the headers and then one byte every 50 ms, forever: the body never ends.
    fn slow_body_server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture server");
        let address = listener.local_addr().expect("fixture address");
        thread::spawn(move || {
            while let Ok((mut stream, _)) = listener.accept() {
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
                if head_end.is_none() {
                    continue;
                }
                let _ =
                    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<html>");
                loop {
                    if stream.write_all(b"x").is_err() {
                        return;
                    }
                    let _ = stream.flush();
                    thread::sleep(Duration::from_millis(50));
                }
            }
        });
        format!("http://{address}/slow.html")
    }

    #[test]
    fn a_stalled_body_is_refused_by_name_within_the_budget() {
        let url = slow_body_server();
        let started = Instant::now();
        let error = run(&json!({
            "url": url,
            "timeout_ms": 400,
            "steps": [{"action": "content"}]
        }))
        .unwrap_err();
        assert!(error.contains("navigation timeout"), "{error}");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the run waited {:?}",
            started.elapsed()
        );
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

    /// A server that renders a page with a counter, so a resumed run's captures can be told apart.
    fn serve_counting(requests: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture server");
        let address = listener.local_addr().expect("fixture address");
        thread::spawn(move || {
            for index in 1..=requests {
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
                let html = format!("<html><body><p>page {index}</p></body></html>");
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
                    html.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://{address}/count.html")
    }

    /// A server that renders a form with a `<select>` and answers a submission with the value it received.
    fn select_form_server(posted: std::sync::Arc<std::sync::Mutex<Vec<String>>>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture server");
        let address = listener.local_addr().expect("fixture address");
        thread::spawn(move || {
            for _ in 0..8 {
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
                let html = if head.starts_with("POST") {
                    posted.lock().expect("posted bodies").push(body.clone());
                    format!("<html><body><p>received {body}</p></body></html>")
                } else {
                    "<html><body><form id=\"f\" method=\"post\" action=\"/submit\"><select name=\"juris\" id=\"juris\"><option value=\"1\">One</option><option value=\"2\">Two</option></select><input type=\"submit\" name=\"go\" value=\"Go\" id=\"go\"></form></body></html>".to_string()
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
                    html.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://{address}/form.html")
    }

    #[test]
    fn a_loop_runs_its_body_and_exposes_the_iteration() {
        let url = serve("<main><p id=present>ready</p></main>", 8);
        let result = run(&json!({
            "url": url,
            "steps": [{
                "action": "loop",
                "count": 3,
                "steps": [
                    {"action": "set", "name": "seen", "value": "{{iteration}}"},
                    {"action": "extract", "name": "page", "fields": {
                        "text": {"selector": "#present", "attribute": "innerText"}
                    }}
                ]
            }]
        }))
        .expect("a loop runs");
        let captures = result["captures"].as_array().expect("captures");
        assert_eq!(captures.len(), 3, "the body ran three times");
        assert_eq!(captures[0]["page"]["text"], json!("ready"));
    }

    #[test]
    fn an_if_action_takes_the_branch_its_condition_selects() {
        let url = serve("<main><p>ready</p></main>", 8);
        let result = run(&json!({
            "url": url,
            "steps": [
                {"action": "set", "name": "page", "value": 3},
                {"action": "if", "when": {"var": "page", "op": "lt", "value": 5}, "then": [
                    {"action": "extract", "name": "taken", "fields": {"branch": {"selector": "p", "attribute": "innerText"}}}
                ], "else": [
                    {"action": "extract", "name": "taken", "fields": {"branch": {"selector": "#missing", "attribute": "innerText"}}}
                ]}
            ]
        }))
        .expect("an if action runs");
        assert_eq!(result["captures"][0]["taken"]["branch"], json!("ready"));
    }

    #[test]
    fn a_form_value_action_sets_what_the_next_submission_carries() {
        let posted = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let url = select_form_server(posted.clone());
        let result = run(&json!({
            "url": url,
            "steps": [
                {"action": "set_value", "selector": "#juris", "value": "2"},
                {"action": "click", "selector": "#go"},
                {"action": "content"}
            ]
        }))
        .expect("a form-value workflow succeeds");
        let markdown = result["captures"][0]["markdown"].as_str().unwrap_or("");
        assert!(
            markdown.contains("juris=2"),
            "the submission carried the value the workflow set: {markdown}"
        );
        let bodies = posted.lock().expect("posted bodies");
        assert_eq!(bodies.len(), 1, "one submission");
        assert!(bodies[0].contains("juris=2"), "{}", bodies[0]);
    }

    #[test]
    fn a_resumed_run_continues_from_the_checkpoint_without_capturing_twice() {
        let dir = std::env::temp_dir().join(format!("wf-workflow-resume-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let url = serve_counting(8);
        let first = run(&json!({
            "url": url,
            "checkpoint": dir.to_string_lossy(),
            "steps": [{"action": "content"}, {"action": "content"}]
        }))
        .expect("the first run succeeds");
        assert_eq!(first["captures"].as_array().expect("captures").len(), 2);

        // The resumed run continues after the two captures the checkpoint holds: it reloads the page and
        // captures once more, so nothing is captured twice.
        let second = run(&json!({
            "url": url,
            "checkpoint": dir.to_string_lossy(),
            "resume": true,
            "steps": [{"action": "content"}, {"action": "content"}, {"action": "content"}]
        }))
        .expect("the resumed run succeeds");
        let captures = second["captures"].as_array().expect("captures");
        assert_eq!(captures.len(), 3, "two earlier captures and one more");
        let pages: Vec<String> = captures
            .iter()
            .map(|c| {
                c["markdown"]
                    .as_str()
                    .unwrap_or("")
                    .split_whitespace()
                    .last()
                    .unwrap_or("")
                    .to_string()
            })
            .collect();
        // The two earlier captures are kept as they were, and the resumed run captured the reloaded page once.
        assert_eq!(
            pages,
            vec!["1", "1", "2"],
            "no capture is repeated: {pages:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_capture_can_ask_for_the_text_of_a_form() {
        // A page whose content is wrapped in an ordinary form: the default policy drops it, the explicit
        // request keeps the text (the controls stay excluded).
        let html = "<html><body><form><h2>Notice</h2><p>REFUSED for 2026.</p><input name=\"secret\" value=\"PRIVATE\"></form></body></html>";
        let url = serve(html, 8);
        let default = run(&json!({
            "url": url,
            "steps": [{"action": "content"}]
        }))
        .expect("the workflow runs");
        let default_text = default["captures"][0]["markdown"].as_str().unwrap_or("");
        assert!(!default_text.contains("REFUSED"), "{default_text}");

        let included = run(&json!({
            "url": url,
            "steps": [{"action": "content", "include_form_text": true}]
        }))
        .expect("the workflow runs");
        let included_text = included["captures"][0]["markdown"].as_str().unwrap_or("");
        assert!(included_text.contains("REFUSED"), "{included_text}");
        assert!(!included_text.contains("PRIVATE"), "{included_text}");
    }

    #[test]
    fn a_second_branch_at_the_same_depth_is_not_skipped_by_the_first() {
        // Both branches run their own program: the second one does not inherit the first one's position.
        let url = serve("<main><p id=present>ready</p></main>", 8);
        let result = run(&json!({
            "url": url,
            "steps": [
                {"action": "set", "name": "x", "value": 1},
                {"action": "if", "when": {"var": "x", "op": "eq", "value": 1}, "then": [
                    {"action": "content"}
                ]},
                {"action": "if", "when": {"var": "x", "op": "eq", "value": 1}, "then": [
                    {"action": "content"}
                ]}
            ]
        }))
        .expect("two branches run");
        assert_eq!(result["captures"].as_array().expect("captures").len(), 2);
    }

    #[test]
    fn an_increment_and_a_pattern_put_numbers_into_variables() {
        let url = serve(
            "<main><p id=count>Results: 20 records (page 3 of 7)</p></main>",
            8,
        );
        let result = run(&json!({
            "url": url,
            "steps": [
                {"action": "set", "name": "page", "value": 3},
                {"action": "inc", "name": "page", "by": 1},
                {"action": "extract", "name": "count", "fields": {
                    "label": {"selector": "#count", "attribute": "innerText"}
                }, "regex": "page (\\d+) of (\\d+)", "groups": {"cur": 1, "total": 2}}
            ]
        }))
        .expect("the workflow runs");
        assert_eq!(result["vars"]["page"], json!(4));
        assert_eq!(result["vars"]["cur"], json!("3"));
        assert_eq!(result["vars"]["total"], json!("7"));
    }

    #[test]
    fn a_document_nested_far_beyond_any_real_page_is_refused_without_overflowing_the_stack() {
        // 100,000 nested divs: before the depth cap this aborted the process with a stack overflow; now the
        // document is refused by name, before the subtree is materialized.
        let html: &'static str = Box::leak(
            format!(
                "<html><body>{}deep text CANARY{}</body></html>",
                "<div>".repeat(100_000),
                "</div>".repeat(100_000)
            )
            .into_boxed_str(),
        );
        let url = serve(html, 4);
        let error = run(&json!({"url": url, "steps": [{"action": "content", "format": "text"}]}))
            .expect_err("a document past the depth cap is refused");
        assert!(error.contains("maximum DOM nesting depth"), "{error}");
    }
}
