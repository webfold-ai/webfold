//! The `Debugger` domain: the scripts the page has run (`scriptParsed`, `getScriptSource`, `searchInContent`), the
//! breakpoints a client has set, and the commands that need no pause.

use super::*;

type R = Result<Value, (i64, String)>;

fn missing(what: &str) -> (i64, String) {
    (-32602, format!("missing {what}"))
}

/// A script the page's interpreter has been given.
pub(crate) struct ScriptRec {
    pub id: String,
    pub url: String,
    pub source: String,
    pub page: u64,
}

pub(crate) struct Breakpoint {
    pub id: String,
    pub script: String,
    pub line: i64,
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    pub column: i64,
}

#[derive(Default)]
pub(crate) struct DebuggerState {
    pub scripts: Vec<ScriptRec>,
    pub next_script: u64,
    pub breakpoints: Vec<Breakpoint>,
    pub url_breakpoints: Vec<UrlBreakpoint>,
    pub next_breakpoint: u64,
    /// `Debugger.setBreakpointsActive(false)`.
    pub breakpoints_off: bool,
    /// `Debugger.setSkipAllPauses(true)`.
    pub skip_all: bool,
    /// `Debugger.setPauseOnExceptions`: `none`, `uncaught` or `all`.
    pub pause_on_exceptions: String,
}

const MAX_SCRIPTS: usize = 500;

/// The `//# sourceURL=` a script names for itself.
fn source_url(source: &str) -> Option<String> {
    source
        .lines()
        .rev()
        .filter_map(|l| {
            let l = l.trim();
            l.strip_prefix("//# sourceURL=")
                .or_else(|| l.strip_prefix("//@ sourceURL="))
                .map(|u| u.trim().to_string())
        })
        .find(|u| !u.is_empty())
}

fn hash_of(source: &str) -> String {
    // FNV-1a, 64 bit: a stable stand-in for the engine's script hash
    let mut h: u64 = 0xcbf29ce484222325;
    for b in source.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016X}")
}

fn script_event(session: &Session, rec: &ScriptRec) -> Value {
    let lines: Vec<&str> = rec.source.split('\n').collect();
    let ctx = session
        .pages
        .get(&rec.page)
        .and_then(|p| p.main_context)
        .unwrap_or(1);
    json!({
        "scriptId": rec.id,
        "url": rec.url,
        "startLine": 0,
        "startColumn": 0,
        "endLine": lines.len().saturating_sub(1),
        "endColumn": lines.last().map_or(0, |l| l.chars().count()),
        "executionContextId": ctx,
        "hash": hash_of(&rec.source),
        "executionContextAuxData": {"isDefault": true, "type": "default", "frameId": rec.page.to_string()},
        "isLiveEdit": false,
        "sourceMapURL": "",
        "hasSourceURL": source_url(&rec.source).is_some(),
        "isModule": false,
        "length": rec.source.chars().count(),
        "scriptLanguage": "JavaScript",
    })
}

/// A script ran (or was refused as malformed) on `page`: remember it, and tell a client with the domain enabled.
pub(super) fn script_seen(
    session: &mut Session,
    page: u64,
    source: &str,
    page_url: Option<&str>,
    parsed: bool,
) -> u64 {
    let url = source_url(source)
        .or_else(|| page_url.map(ToString::to_string))
        .unwrap_or_default();
    let dbg = &mut session.debugger;
    if dbg.scripts.len() >= MAX_SCRIPTS {
        dbg.scripts.remove(0);
    }
    dbg.next_script += 1;
    let sid = dbg.next_script;
    let rec = ScriptRec {
        id: dbg.next_script.to_string(),
        url,
        source: source.to_string(),
        page,
    };
    let mut ev = script_event(session, &rec);
    session.debugger.scripts.push(rec);
    if session.enabled_domains.has(&"Debugger".to_string()) {
        if parsed {
            session.emit_event("Debugger.scriptParsed", ev);
        } else {
            ev["errorLine"] = json!(0);
            ev["errorMessage"] = json!("Uncaught SyntaxError");
            session.emit_event("Debugger.scriptFailedToParse", ev);
        }
    }
    sid
}

/// The breakpoints that apply to page `page`'s scripts — by script, and by URL for the scripts whose URL matches — handed to
/// its interpreter, along with the tag the next evaluation is positioned with (`tag`; `0` leaves it alone).
pub(super) async fn sync_breakpoints(session: &mut Session, page: u64, tag: u32) {
    let mut list: Vec<(String, u32, u32)> = Vec::new();
    for b in &session.debugger.breakpoints {
        if let Ok(t) = b.script.parse::<u32>() {
            list.push((b.id.clone(), t, b.line.max(0) as u32));
        }
    }
    for b in &session.debugger.url_breakpoints {
        for s in &session.debugger.scripts {
            if s.page == page && b.matches(&s.url) {
                if let Ok(t) = s.id.parse::<u32>() {
                    list.push((b.id.clone(), t, b.line.max(0) as u32));
                }
            }
        }
    }
    let off = session.debugger.breakpoints_off;
    pw::glue::debug_sync(session, page, list, off, tag).await;
}

/// A breakpoint set by URL: a literal URL, or a regular expression over the URL.
pub(crate) struct UrlBreakpoint {
    pub id: String,
    pub url: Option<String>,
    pub regex: Option<regex::Regex>,
    pub line: i64,
}

impl UrlBreakpoint {
    fn matches(&self, script_url: &str) -> bool {
        match (&self.url, &self.regex) {
            (Some(u), _) => u == script_url,
            (None, Some(r)) => r.is_match(script_url),
            _ => false,
        }
    }
}

pub(super) async fn set_breakpoint_by_url(session: &mut Session, params: &Value) -> R {
    let line = params["lineNumber"]
        .as_i64()
        .ok_or_else(|| missing("lineNumber"))?;
    let url = params["url"].as_str().map(ToString::to_string);
    let regex = match params["urlRegex"].as_str() {
        Some(r) => {
            Some(regex::Regex::new(r).map_err(|e| (-32602, format!("Invalid urlRegex: {e}")))?)
        }
        None => None,
    };
    if url.is_none() && regex.is_none() {
        return Err((
            -32602,
            "Either url or urlRegex must be specified.".to_string(),
        ));
    }
    session.debugger.next_breakpoint += 1;
    let column = params["columnNumber"].as_i64().unwrap_or(0);
    let id = format!(
        "{}:{line}:{column}:{}",
        session.debugger.next_breakpoint,
        url.clone()
            .or_else(|| params["urlRegex"].as_str().map(ToString::to_string))
            .unwrap_or_default()
    );
    let bp = UrlBreakpoint {
        id: id.clone(),
        url,
        regex,
        line,
    };
    let locations: Vec<Value> = session
        .debugger
        .scripts
        .iter()
        .filter(|s| bp.matches(&s.url))
        .map(|s| json!({"scriptId": s.id, "lineNumber": line, "columnNumber": column}))
        .collect();
    session.debugger.url_breakpoints.push(bp);
    if let Ok(page) = target_id(session) {
        sync_breakpoints(session, page, 0).await;
    }
    Ok(json!({"breakpointId": id, "locations": locations}))
}

pub(super) async fn enable(session: &mut Session) -> R {
    session.enabled_domains.mark("Debugger".into());
    if let Ok(id) = target_id(session) {
        pw::glue::debug_control(session, id, "enable", true).await;
    }
    let events: Vec<Value> = session
        .debugger
        .scripts
        .iter()
        .map(|s| script_event(session, s))
        .collect();
    for e in events {
        session.emit_event("Debugger.scriptParsed", e);
    }
    Ok(json!({"debuggerId": format!("{:x}.{:x}", std::process::id(), 1)}))
}

fn script_by_id<'a>(session: &'a Session, params: &Value) -> Result<&'a ScriptRec, (i64, String)> {
    let id = params["scriptId"]
        .as_str()
        .ok_or_else(|| missing("scriptId"))?;
    session
        .debugger
        .scripts
        .iter()
        .find(|s| s.id == id)
        .ok_or((-32000, "No script for id".to_string()))
}

pub(super) fn get_script_source(session: &mut Session, params: &Value) -> R {
    let s = script_by_id(session, params)?;
    Ok(json!({"scriptSource": s.source}))
}

pub(super) fn search_in_content(session: &mut Session, params: &Value) -> R {
    let s = script_by_id(session, params)?;
    let query = params["query"].as_str().ok_or_else(|| missing("query"))?;
    let case = params["caseSensitive"].as_bool().unwrap_or(false);
    let needle = if case {
        query.to_string()
    } else {
        query.to_lowercase()
    };
    let result: Vec<Value> = s
        .source
        .split('\n')
        .enumerate()
        .filter(|(_, l)| {
            if case {
                l.contains(&needle)
            } else {
                l.to_lowercase().contains(&needle)
            }
        })
        .map(|(i, l)| json!({"lineNumber": i, "lineContent": l}))
        .collect();
    Ok(json!({"result": result}))
}

/// Lines that hold something to stop at.
pub(super) fn get_possible_breakpoints(session: &mut Session, params: &Value) -> R {
    let script = params["start"]["scriptId"]
        .as_str()
        .ok_or_else(|| missing("start.scriptId"))?;
    let s = session
        .debugger
        .scripts
        .iter()
        .find(|s| s.id == script)
        .ok_or((-32000, "No script for id".to_string()))?;
    let from = params["start"]["lineNumber"].as_i64().unwrap_or(0).max(0) as usize;
    let to = params["end"]["lineNumber"]
        .as_i64()
        .map_or(usize::MAX, |l| l.max(0) as usize);
    let locations: Vec<Value> = s
        .source
        .split('\n')
        .enumerate()
        .filter(|(i, l)| *i >= from && *i < to && !l.trim().is_empty() && !l.trim().starts_with("//"))
        .map(|(i, l)| json!({"scriptId": s.id, "lineNumber": i, "columnNumber": l.len() - l.trim_start().len()}))
        .collect();
    Ok(json!({"locations": locations}))
}

pub(super) async fn set_breakpoint(session: &mut Session, params: &Value) -> R {
    let script = params["location"]["scriptId"]
        .as_str()
        .ok_or_else(|| missing("location.scriptId"))?
        .to_string();
    if !session.debugger.scripts.iter().any(|s| s.id == script) {
        return Err((-32000, "No script for id".to_string()));
    }
    let line = params["location"]["lineNumber"].as_i64().unwrap_or(0);
    let column = params["location"]["columnNumber"].as_i64().unwrap_or(0);
    session.debugger.next_breakpoint += 1;
    let id = format!(
        "{}:{line}:{column}:{script}",
        session.debugger.next_breakpoint
    );
    session.debugger.breakpoints.push(Breakpoint {
        id: id.clone(),
        script: script.clone(),
        line,
        column,
    });
    if let Ok(page) = target_id(session) {
        sync_breakpoints(session, page, 0).await;
    }
    Ok(
        json!({"breakpointId": id, "actualLocation": {"scriptId": script, "lineNumber": line, "columnNumber": column}}),
    )
}

pub(super) async fn remove_breakpoint(session: &mut Session, params: &Value) -> R {
    let id = params["breakpointId"]
        .as_str()
        .ok_or_else(|| missing("breakpointId"))?
        .to_string();
    session.debugger.breakpoints.retain(|b| b.id != id);
    session.debugger.url_breakpoints.retain(|b| b.id != id);
    if let Ok(page) = target_id(session) {
        sync_breakpoints(session, page, 0).await;
    }
    Ok(empty())
}

pub(super) async fn set_breakpoints_active(session: &mut Session, params: &Value) -> R {
    session.debugger.breakpoints_off = !params["active"]
        .as_bool()
        .ok_or_else(|| missing("active"))?;
    if let Ok(page) = target_id(session) {
        sync_breakpoints(session, page, 0).await;
    }
    Ok(empty())
}

pub(super) async fn set_skip_all_pauses(session: &mut Session, params: &Value) -> R {
    session.debugger.skip_all = params["skip"].as_bool().ok_or_else(|| missing("skip"))?;
    if let Ok(id) = target_id(session) {
        pw::glue::debug_control(session, id, "skip", session.debugger.skip_all).await;
    }
    Ok(empty())
}

pub(super) fn set_pause_on_exceptions(session: &mut Session, params: &Value) -> R {
    let state = params["state"].as_str().ok_or_else(|| missing("state"))?;
    if !matches!(state, "none" | "uncaught" | "all") {
        return Err((-32602, "Unknown pause on exceptions mode".to_string()));
    }
    session.debugger.pause_on_exceptions = state.to_string();
    Ok(empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_names_its_own_url() {
        assert_eq!(
            source_url("var a;\n//# sourceURL=x.js\n"),
            Some("x.js".to_string())
        );
        assert_eq!(source_url("var a;"), None);
    }

    #[test]
    fn the_hash_is_stable_and_differs() {
        assert_eq!(hash_of("a"), hash_of("a"));
        assert_ne!(hash_of("a"), hash_of("b"));
    }
}

pub(super) async fn disable(session: &mut Session) -> R {
    session.enabled_domains.remove(&"Debugger".to_string());
    if let Ok(id) = target_id(session) {
        pw::glue::debug_control(session, id, "enable", false).await;
    }
    Ok(empty())
}

/// `Debugger.pause`: the page stops at its next statement.
pub(super) async fn pause(session: &mut Session) -> R {
    let id = target_id(session)?;
    pw::glue::debug_control(session, id, "pause", true).await;
    Ok(empty())
}

/// `Debugger.resume` and the steps, when nothing is paused.
pub(super) fn not_paused() -> R {
    Err((
        -32000,
        "Can only perform operation while paused.".to_string(),
    ))
}
