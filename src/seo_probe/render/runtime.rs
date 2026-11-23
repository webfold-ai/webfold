//! Running page code in the page's own script runtime, the one `crate::cdp` drives, and reading back what it
//! recorded. Every script runs as global code through indirect `eval`, so its `var` and function declarations
//! are visible to later scripts.

use super::facts::WebMcpToolFact;
use crate::cdp::call_page_function;
use crate::engine::Engine;
use serde_json::Value;

/// Runs its argument as global code.
const EVAL_FN: &str = "(s) => (0, eval)(s)";

/// Installed before any page script runs. It keeps a record of geolocation, notification and `fetch` calls
/// and calls the original functions, so the page sees the same behaviour. `Notification` does not exist in
/// the runtime, so a stub is defined for it; that stub is the one page-visible difference.
const PRELUDE: &str = r#"
var __webfoldRecord = { permissions: [], fetches: [] };
(function () {
  var rec = __webfoldRecord;
  function note(list, value) { if (list.indexOf(value) < 0) { list.push(value); } }
  // The runtime has a navigator.geolocation object with no methods. Without a method the page would throw, so the
  // missing ones answer as a browser does when no position is available: the error callback gets code 2.
  var geo = navigator.geolocation;
  if (geo) {
    var gcp = typeof geo.getCurrentPosition === 'function' ? geo.getCurrentPosition : null;
    var wp = typeof geo.watchPosition === 'function' ? geo.watchPosition : null;
    geo.getCurrentPosition = function (success, error) {
      note(rec.permissions, 'geolocation');
      if (gcp) { return gcp.apply(this, arguments); }
      if (typeof error === 'function') { error({ code: 2, message: 'position unavailable' }); }
    };
    geo.watchPosition = function (success, error) {
      note(rec.permissions, 'geolocation');
      if (wp) { return wp.apply(this, arguments); }
      if (typeof error === 'function') { error({ code: 2, message: 'position unavailable' }); }
      return 0;
    };
    if (typeof geo.clearWatch !== 'function') { geo.clearWatch = function () {}; }
  }
  if (typeof Notification === 'undefined') {
    window.Notification = function Notification(title) { this.title = String(title); };
    window.Notification.permission = 'default';
    window.Notification.requestPermission = function () {
      note(rec.permissions, 'notifications');
      return { then: function (f) { if (typeof f === 'function') { f('default'); } return this; } };
    };
  } else if (typeof Notification.requestPermission === 'function') {
    var nrp = Notification.requestPermission;
    Notification.requestPermission = function () { note(rec.permissions, 'notifications'); return nrp.apply(this, arguments); };
  }
  if (typeof fetch === 'function') {
    var f0 = fetch;
    window.fetch = function (input) {
      var u = typeof input === 'string' ? input : (input && input.url) || String(input);
      rec.fetches.push(String(u));
      return f0.apply(this, arguments);
    };
  }
})();
"#;

/// What the prelude recorded during load.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Recorded {
    /// `geolocation` and `notifications`, each once, in the order first requested.
    pub permissions: Vec<String>,
    /// The URLs given to `fetch`, as written, in call order.
    pub fetches: Vec<String>,
}

/// Run `source` as global code. Returns the value, or the runtime's error text.
pub(super) fn eval_source(engine: &mut Engine, page: u64, source: &str) -> Result<Value, String> {
    call_page_function(engine, page, EVAL_FN, &[Value::String(source.to_string())])
}

/// Install the recording prelude. An error leaves the page without records but does not stop the render.
pub(super) fn install_prelude(engine: &mut Engine, page: u64) -> Result<(), String> {
    eval_source(engine, page, PRELUDE).map(|_| ())
}

/// Read what the prelude recorded. Missing or malformed records read as empty.
pub(super) fn read_record(engine: &mut Engine, page: u64) -> Recorded {
    let Ok(Value::String(json)) = eval_source(engine, page, "JSON.stringify(__webfoldRecord)")
    else {
        return Recorded::default();
    };
    let Ok(Value::Object(record)) = serde_json::from_str::<Value>(&json) else {
        return Recorded::default();
    };
    let strings = |key: &str| -> Vec<String> {
        record
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut permissions: Vec<String> = Vec::new();
    for name in strings("permissions") {
        if !permissions.contains(&name) {
            permissions.push(name);
        }
    }
    Recorded {
        permissions,
        fetches: strings("fetches"),
    }
}

/// The page's User Timing timeline after load: every mark and measure the runtime kept, in call order.
pub(super) fn read_timeline(
    engine: &mut Engine,
    page: u64,
) -> Vec<crate::seo_probe::render::UserTimingFact> {
    crate::cdp::user_timeline(engine, page)
        .into_iter()
        .map(
            |(name, kind, start_ms, duration_ms)| crate::seo_probe::render::UserTimingFact {
                name,
                kind,
                start_ms,
                duration_ms,
            },
        )
        .collect()
}

/// Dispatch `DOMContentLoaded` on the document, or `load` on the window, as the browser does after scripts ran.
pub(super) fn dispatch_lifecycle(
    engine: &mut Engine,
    page: u64,
    event: Lifecycle,
) -> Result<(), String> {
    let source = match event {
        Lifecycle::DomContentLoaded => "document.dispatchEvent(new Event('DOMContentLoaded'));",
        Lifecycle::Load => "window.dispatchEvent(new Event('load'));",
    };
    eval_source(engine, page, source).map(|_| ())
}

/// The lifecycle events the render dispatches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lifecycle {
    DomContentLoaded,
    Load,
}

/// The imperative WebMCP tools the page registered, in registration order.
pub(super) fn webmcp_tools(engine: &Engine, page: u64) -> Vec<WebMcpToolFact> {
    let Some(registry) = engine.model_context(page) else {
        return Vec::new();
    };
    registry
        .tools()
        .iter()
        .map(|tool| WebMcpToolFact {
            name: tool.name.clone(),
            description: Some(tool.description.clone()).filter(|d| !d.is_empty()),
            input_schema_json: if tool.input_schema.is_null() {
                None
            } else {
                serde_json::to_string(&tool.input_schema).ok()
            },
        })
        .collect()
}
