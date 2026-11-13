//! Workflow actions that repeat: walk the pages of a pager, run steps once per matching element, and keep going when the server
//! drops the session.
//!
//! A long acquisition outlives a session. The spec says what the expired-session page looks like and how to start again:
//!
//! ```json
//! "session": {"expired": {"text": "session has timed out", "url": "expired=1"}, "recover": [ ...steps... ], "max_recoveries": 50},
//! "pager":   {"selector": "a[href*='Page$']", "number": "Page\\$(\\d+)", "at": "(page {n} of"}
//! ```
//!
//! After every navigation the run checks the page against `expired`. When it matches, a group (a `paginate` page, a `for_each`
//! pass) drops what it captured, clears the cookie jar, runs `recover` (open the site, search, sort: whatever rebuilds the state),
//! returns to the page it was on through the pager and runs the group again. An entry outside a group is run again once after
//! `recover`. A pager hides most page links (ASP.NET shows ten and a "..." link), so a move to page N clicks the link whose number
//! is nearest N until N itself is there; `at` (a text of the page with `{n}`) says which page the document is on.

use super::Run;
use regex::Regex;
use serde_json::Value as JsonValue;

/// What the expired-session page contains: any of these `text` fragments (case-insensitive) or `url` fragments.
pub(super) struct Expiry {
    text: Vec<String>,
    url: Vec<String>,
}

impl Expiry {
    pub(super) fn matches(&self, url: &str, text: &str) -> bool {
        let lower = text.to_lowercase();
        self.url.iter().any(|u| url.contains(u.as_str()))
            || self.text.iter().any(|t| lower.contains(t.as_str()))
    }
}

pub(super) struct Session {
    recover: Vec<JsonValue>,
    max_recoveries: usize,
}

fn strings(v: Option<&JsonValue>) -> Vec<String> {
    match v {
        Some(JsonValue::String(s)) => vec![s.clone()],
        Some(JsonValue::Array(a)) => a
            .iter()
            .filter_map(JsonValue::as_str)
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

impl Session {
    pub(super) fn from_spec(spec: &JsonValue) -> Result<(Option<Session>, Option<Expiry>), String> {
        let Some(s) = spec.get("session") else {
            return Ok((None, None));
        };
        let expired = s
            .get("expired")
            .ok_or_else(|| "session requires an expired rule".to_string())?;
        let rule = Expiry {
            text: strings(expired.get("text"))
                .into_iter()
                .map(|t| t.to_lowercase())
                .collect(),
            url: strings(expired.get("url")),
        };
        if rule.text.is_empty() && rule.url.is_empty() {
            return Err("session.expired needs text or url".to_string());
        }
        let recover = s
            .get("recover")
            .and_then(JsonValue::as_array)
            .cloned()
            .ok_or_else(|| "session requires a recover list of steps".to_string())?;
        let max_recoveries = s
            .get("max_recoveries")
            .and_then(JsonValue::as_u64)
            .unwrap_or(50) as usize;
        Ok((
            Some(Session {
                recover,
                max_recoveries,
            }),
            Some(rule),
        ))
    }
}

/// How the pages of a result list are linked.
pub(super) struct Pager {
    selector: String,
    number: Regex,
    at: Option<String>,
}

impl Pager {
    pub(super) fn from_spec(spec: &JsonValue) -> Result<Option<Pager>, String> {
        let Some(p) = spec.get("pager") else {
            return Ok(None);
        };
        let selector = p
            .get("selector")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| "pager requires a selector".to_string())?
            .to_string();
        let pattern = p
            .get("number")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| "pager requires number (a regex whose group 1 is the page number, matched against the href)".to_string())?;
        let number = Regex::new(pattern).map_err(|e| format!("pager number: {e}"))?;
        Ok(Some(Pager {
            selector,
            number,
            at: p.get("at").and_then(JsonValue::as_str).map(str::to_string),
        }))
    }
}

/// `v` with `{name}` replaced by each value, in every string of it.
fn subst(v: &JsonValue, vars: &[(&str, String)]) -> JsonValue {
    match v {
        JsonValue::String(s) => {
            let mut out = s.clone();
            for (k, val) in vars {
                out = out.replace(&format!("{{{k}}}"), val);
            }
            JsonValue::String(out)
        }
        JsonValue::Array(a) => JsonValue::Array(a.iter().map(|x| subst(x, vars)).collect()),
        JsonValue::Object(o) => {
            JsonValue::Object(o.iter().map(|(k, x)| (k.clone(), subst(x, vars))).collect())
        }
        other => other.clone(),
    }
}

impl Run {
    /// Drop the dead session and rebuild its state: clear the cookie jar, run the `recover` steps, then return to the page the run
    /// was on. Bounded by `max_recoveries`.
    pub(super) fn reestablish(&mut self) -> Result<(), String> {
        self.recover_session()?;
        if let Some(n) = self.current_page {
            self.goto_page(n)?;
        }
        Ok(())
    }

    fn recover_session(&mut self) -> Result<(), String> {
        let (steps, max) = match &self.session {
            Some(s) => (s.recover.clone(), s.max_recoveries),
            None => {
                return Err("the session expired and the spec has no session.recover".to_string())
            }
        };
        if self.recoveries >= max {
            return Err(format!("the session expired {max} times; giving up"));
        }
        self.recoveries += 1;
        self.landed = None;
        self.st.jar.clear();
        self.group_depth += 1;
        let mut result = Ok(());
        for (i, step) in steps.iter().enumerate() {
            self.st.expired_seen = false;
            if let Err(e) = self.exec_entry(step, &format!("recover {i}")) {
                result = Err(format!("recovering the session: {e}"));
                break;
            }
        }
        self.group_depth -= 1;
        if result.is_ok() && self.st.expired_seen {
            result = Err(
                "the session was reported expired straight after recover steps ran".to_string(),
            );
        }
        self.st.expired_seen = false;
        result
    }

    /// The pager's links as (page number, element) for the current document.
    fn pager_links(&self) -> Result<Vec<(u64, usize)>, String> {
        let pager = self
            .pager
            .as_ref()
            .ok_or_else(|| "this action needs a pager in the spec".to_string())?;
        let Some(doc) = self.engine.page_document(self.page_id) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for idx in crate::css::select_all(doc, &pager.selector) {
            let e = &doc.elements[idx];
            let href = e.attr("href").or_else(|| e.attr("onclick")).unwrap_or("");
            if let Some(n) = pager
                .number
                .captures(href)
                .and_then(|c| c.get(1))
                .and_then(|m| m.as_str().parse::<u64>().ok())
            {
                out.push((n, idx));
            }
        }
        Ok(out)
    }

    /// Whether the document is page `n` of the pager: the `at` text with `{n}` when the spec gives one, else where the run's own
    /// clicks last took it (page 1 at the start and after a recovery).
    fn on_page(&self, n: u64) -> bool {
        match self.pager.as_ref().and_then(|p| p.at.as_ref()) {
            Some(at) => {
                let want = at.replace("{n}", &n.to_string());
                self.engine
                    .page_text(self.page_id)
                    .is_some_and(|t| t.contains(&want))
            }
            None => self.landed.unwrap_or(1) == n,
        }
    }

    /// Move to page `n`: click the pager link for `n`, or the link whose number is nearest `n` and look again. A recovered
    /// session in the middle of a move is rebuilt and the move starts over.
    pub(super) fn goto_page(&mut self, n: u64) -> Result<(), String> {
        let mut last = None;
        for _ in 0..200 {
            if self.on_page(n) {
                return Ok(());
            }
            let links = self.pager_links()?;
            let Some((k, idx)) = links
                .iter()
                .min_by_key(|(k, _)| (k.abs_diff(n), *k))
                .copied()
            else {
                return Err(format!("no pager links to reach page {n}"));
            };
            let marker = (k, self.page_marker());
            if last == Some(marker) {
                return Err(format!(
                    "the pager did not move: the link to page {k} was clicked twice"
                ));
            }
            last = Some(marker);
            self.st.expired_seen = false;
            self.click_default(Some(idx))?;
            self.landed = Some(k);
            if self.after_move()? {
                // the session was rebuilt: the page is page 1 again and the move starts over
                last = None;
            }
        }
        Err(format!("could not reach page {n} in 200 pager clicks"))
    }

    /// What a pager click leaves behind: a landing on the expired-session page is recovered from (without the return to a page,
    /// which the caller's own loop does).
    fn after_move(&mut self) -> Result<bool, String> {
        if self.st.expired_seen {
            self.recover_session()?;
            return Ok(true);
        }
        Ok(false)
    }

    fn page_marker(&self) -> usize {
        self.engine.page_text(self.page_id).map_or(0, |t| t.len())
    }

    /// Run `steps` as one unit: if the session expires inside, what the unit captured is dropped, the session is re-established
    /// (and the pager page returned to) and the unit runs again.
    fn run_group(&mut self, steps: &[JsonValue], label: &str) -> Result<(), String> {
        for _ in 0..=self.session.as_ref().map_or(0, |s| s.max_recoveries) {
            let mark = self.captures.len();
            self.st.expired_seen = false;
            self.group_depth += 1;
            let mut result = Ok(());
            for (i, step) in steps.iter().enumerate() {
                if let Err(e) = self.exec_entry(step, &format!("{label}.{i}")) {
                    result = Err(e);
                    break;
                }
            }
            self.group_depth -= 1;
            if !self.st.expired_seen {
                return result;
            }
            self.captures.truncate(mark);
            self.reestablish()?;
        }
        Err("the session kept expiring inside one group of steps".to_string())
    }

    /// `{"action":"paginate","start":1,"max":1000,"steps":[...]}`: for each page of the pager, from `start` until no link leads
    /// further, move to it and run `steps` (`{n}` is the page number in them).
    pub(super) fn paginate(&mut self, spec: &JsonValue) -> Result<(), String> {
        let steps = spec
            .get("steps")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| "paginate requires steps".to_string())?
            .clone();
        let start = spec.get("start").and_then(JsonValue::as_u64).unwrap_or(1);
        let max = spec
            .get("max")
            .and_then(JsonValue::as_u64)
            .unwrap_or(10_000);
        let mut n = start;
        loop {
            self.goto_page(n)?;
            self.current_page = Some(n);
            let unit: Vec<JsonValue> = steps
                .iter()
                .map(|s| subst(s, &[("n", n.to_string())]))
                .collect();
            self.run_group(&unit, &format!("paginate page {n}"))?;
            let further = self.pager_links()?.iter().any(|(k, _)| *k > n);
            if !further || n >= max {
                return Ok(());
            }
            n += 1;
        }
    }

    /// `{"action":"for_each","selector":"...","limit":10,"steps":[...]}`: run `steps` once per element matching `selector` (at most
    /// `limit`); `{i}` is the position, which a step passes as `"nth": "{i}"`. Each pass is a group.
    pub(super) fn for_each(&mut self, spec: &JsonValue) -> Result<(), String> {
        let selector = spec
            .get("selector")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| "for_each requires selector".to_string())?;
        let steps = spec
            .get("steps")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| "for_each requires steps".to_string())?
            .clone();
        let limit = spec
            .get("limit")
            .and_then(JsonValue::as_u64)
            .map_or(usize::MAX, |l| l as usize);
        let count = self
            .engine
            .page_document(self.page_id)
            .map_or(0, |d| crate::css::select_all(d, selector).len())
            .min(limit);
        for i in 0..count {
            let unit: Vec<JsonValue> = steps
                .iter()
                .map(|s| subst(s, &[("i", i.to_string())]))
                .collect();
            self.run_group(&unit, &format!("for_each {i}"))?;
        }
        Ok(())
    }
}
