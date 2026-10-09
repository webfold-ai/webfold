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
    /// `window.<name> = value` / `globalThis.<name> = value` assignments.
    globals: std::collections::HashMap<String, Value>, // LOOP-EXEMPT: keyed lookup
}

impl PageHooks {
    /// A new document starts with no page-set globals (init scripts and the document's own
    /// scripts set them again).
    pub(super) fn reset_document(&mut self) {
        self.globals.clear();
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

/// A call to a binding registered with [`Engine::add_binding`]: record `(name, payload)`.
pub(super) fn record_binding_call(page: &mut Page, name: &str, args: &[&str]) -> Option<Value> {
    let bare = name.strip_prefix("window.").unwrap_or(name);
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
        self.run_init_scripts(page_id)?;
        for script in &scripts {
            if let Err(e) = self.evaluate_once(page_id, script) {
                self.note_script_error(page_id, e);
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
