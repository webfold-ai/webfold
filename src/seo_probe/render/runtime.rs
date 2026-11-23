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
var __webfoldRecord = { permissions: [], fetches: [], timings: [], timingHooked: false };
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

/// Wraps `performance.mark` and `performance.measure` in place. Installed on its own: a runtime that refuses
/// the assignment throws here, and the page-level recording prelude must still install.
const TIMING_PRELUDE: &str = r#"
(function () {
  var rec = __webfoldRecord;
  // User timing: wrap performance.mark and performance.measure in place, keeping the originals and
  // calling them, and time each call from performance.now() of the same object.
  if (typeof performance === 'object' && performance !== null) {
    var pm = performance.mark;
    var pms = performance.measure;
    var pnow = performance.now;
    var marks = {};
    var clock = function () { return typeof pnow === 'function' ? Number(pnow.call(performance)) : 0; };
    var at = function (v, fallback) {
      if (typeof v === 'number') { return v; }
      if (typeof v === 'string' && typeof marks[v] === 'number') { return marks[v]; }
      return fallback;
    };
    if (typeof pm === 'function' && typeof pms === 'function') {
      performance.mark = function (name) {
        var r = pm.apply(this, arguments);
        var t = clock();
        var n = String(name);
        marks[n] = t;
        rec.timings.push({ name: n, kind: 'mark', start: t, duration: 0 });
        return r;
      };
      performance.measure = function (name, startOrOptions, endMark) {
        var r = pms.apply(this, arguments);
        var end = clock();
        var start = 0;
        if (startOrOptions && typeof startOrOptions === 'object') {
          start = at(startOrOptions.start, 0);
          if (startOrOptions.end !== undefined) { end = at(startOrOptions.end, end); }
          else if (typeof startOrOptions.duration === 'number') { end = start + startOrOptions.duration; }
        } else {
          start = at(startOrOptions, 0);
          end = at(endMark, end);
        }
        rec.timings.push({ name: String(name), kind: 'measure', start: start, duration: end - start });
        return r;
      };
      rec.timingHooked = performance.mark !== pm && performance.measure !== pms;
    }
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
    /// The marks and measures the page made, in call order, timed from the wrapper's clock.
    pub timings: Vec<crate::seo_probe::render::UserTimingFact>,
    /// True when the prelude wrapped `performance.mark` and `performance.measure` in place.
    pub timing_hooked: bool,
}

/// Run `source` as global code. Returns the value, or the runtime's error text.
pub(super) fn eval_source(engine: &mut Engine, page: u64, source: &str) -> Result<Value, String> {
    call_page_function(engine, page, EVAL_FN, &[Value::String(source.to_string())])
}

/// Install the recording prelude. An error leaves the page without records but does not stop the render.
pub(super) fn install_prelude(engine: &mut Engine, page: u64) -> Result<(), String> {
    eval_source(engine, page, PRELUDE).map(|_| ())
}

/// Install the timing wrappers. A refusal by the runtime is not an error of the page: the record says
/// whether the wrappers are in place (`timingHooked`), and a missing record reads as not hooked.
pub(super) fn install_timing(engine: &mut Engine, page: u64) {
    let _ = eval_source(engine, page, TIMING_PRELUDE);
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
    let timings = record
        .get("timings")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(timing_of).collect())
        .unwrap_or_default();
    Recorded {
        permissions,
        fetches: strings("fetches"),
        timings,
        timing_hooked: record
            .get("timingHooked")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

/// One recorded mark or measure. An entry without a name, a known kind and finite times is skipped.
fn timing_of(item: &Value) -> Option<crate::seo_probe::render::UserTimingFact> {
    let name = item.get("name")?.as_str()?.to_string();
    let kind = match item.get("kind")?.as_str()? {
        "mark" => "mark",
        "measure" => "measure",
        _ => return None,
    };
    let start_ms = item.get("start")?.as_f64().filter(|v| v.is_finite())?;
    let duration_ms = item.get("duration")?.as_f64().filter(|v| v.is_finite())?;
    Some(crate::seo_probe::render::UserTimingFact {
        name,
        kind,
        start_ms,
        duration_ms,
    })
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
