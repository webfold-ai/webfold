//! Running page code in the page's own script runtime, the one `crate::cdp` drives, and reading back what it
//! recorded. Every script runs as global code through indirect `eval`, so its `var` and function declarations
//! are visible to later scripts.

use super::facts::WebMcpToolFact;
use crate::cdp::call_page_function;
use crate::engine::Engine;
use serde_json::Value;

/// Runs its argument as global code.
const EVAL_FN: &str = "(s) => (0, eval)(s)";

/// Installed before any page script runs. It records what the page asked for that the render does not send (`sendBeacon`
/// calls, WebSocket and EventSource constructions) and makes those constructors fail as a refused connection. `Notification`
/// does not exist in the runtime, so a stub is defined for it; that stub is the one page-visible difference. Requests the
/// page makes through `fetch`, XMLHttpRequest and element loads are not seen here: `network` answers them.
const PRELUDE: &str = r#"
var __webfoldRecord = { permissions: [], beacons: [], unsupported: [] };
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
  // navigator.sendBeacon cannot be installed: navigator is a host object that refuses the property, and the refusal is
  // not catchable by the page. A beacon therefore stays a TypeError (not sent, not recorded).
  // A socket is never connected. The constructor returns a closed socket and reports the error and close later,
  // as a refused connection does.
  function refused(name) {
    var Refused = function (url) {
      if (!(this instanceof Refused)) { throw new TypeError("Failed to construct '" + name + "': Please use the 'new' operator"); }
      var self = this;
      note(rec.unsupported, name + ' ' + String(url) + ': not connected by the render');
      this.url = String(url);
      this.readyState = 3;
      this.onopen = null; this.onmessage = null; this.onerror = null; this.onclose = null;
      setTimeout(function () {
        if (typeof self.onerror === 'function') { self.onerror({ type: 'error' }); }
        if (typeof self.onclose === 'function') { self.onclose({ type: 'close', code: 1006, reason: '', wasClean: false }); }
      }, 0);
    };
    Refused.prototype.send = function () { throw new Error("Failed to execute 'send' on '" + name + "': Still in CLOSED state."); };
    Refused.prototype.close = function () {};
    Refused.prototype.addEventListener = function () {};
    Refused.prototype.removeEventListener = function () {};
    Refused.CONNECTING = 0; Refused.OPEN = 1; Refused.CLOSING = 2; Refused.CLOSED = 3;
    return Refused;
  }
  window.WebSocket = refused('WebSocket');
  window.EventSource = refused('EventSource');
})();
// Counters for the cost model, read around each script. `clock` counts the page's clock reads (Date.now and
// performance.now, which a loop waiting for a deadline polls). `forced` counts the layout reads that follow a write
// in the same script: a read of geometry or computed style while the DOM is dirty. The offset, client and scroll
// properties are own data properties of each element, so they cannot be wrapped and are not counted.
(function () {
  var rec = __webfoldRecord;
  rec.clock = 0;
  rec.forced = 0;
  rec.dirty = false;
  var dateNow = Date.now;
  Date.now = function () { rec.clock++; return dateNow(); };
  var perfNow = performance.now;
  performance.now = function () { rec.clock++; return perfNow.call(performance); };
  var writes = ['appendChild', 'insertBefore', 'removeChild', 'replaceChild', 'setAttribute', 'removeAttribute', 'remove'];
  for (var w = 0; w < writes.length; w++) {
    (function (name) {
      var orig = Element.prototype[name];
      if (typeof orig !== 'function') { return; }
      Element.prototype[name] = function () { rec.dirty = true; return orig.apply(this, arguments); };
    })(writes[w]);
  }
  var reads = ['getBoundingClientRect'];
  for (var r = 0; r < reads.length; r++) {
    (function (name) {
      var orig = Element.prototype[name];
      if (typeof orig !== 'function') { return; }
      Element.prototype[name] = function () {
        if (rec.dirty) { rec.forced++; rec.dirty = false; }
        return orig.apply(this, arguments);
      };
    })(reads[r]);
  }
  var gcs = window.getComputedStyle;
  if (typeof gcs === 'function') {
    window.getComputedStyle = function () {
      if (rec.dirty) { rec.forced++; rec.dirty = false; }
      return gcs.apply(this, arguments);
    };
  }
})();
"#;

/// What the prelude recorded during load.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Recorded {
    /// `geolocation` and `notifications`, each once, in the order first requested.
    pub permissions: Vec<String>,
    /// The URLs given to `navigator.sendBeacon`, as written, in call order.
    pub beacons: Vec<String>,
    /// Features the prelude refused, one line each.
    pub unsupported: Vec<String>,
}

/// Run `source` as global code. Returns the value, or the runtime's error text.
pub(super) fn eval_source(engine: &mut Engine, page: u64, source: &str) -> Result<Value, String> {
    call_page_function(engine, page, EVAL_FN, &[Value::String(source.to_string())])
}

/// Install the recording prelude. An error leaves the page without records but does not stop the render.
pub(super) fn install_prelude(engine: &mut Engine, page: u64) -> Result<(), String> {
    eval_source(engine, page, PRELUDE).map(|_| ())
}

/// Clear the dirty flag before a script runs: a write made by an earlier script does not make a read in this one a
/// forced layout.
pub(super) fn begin_task(engine: &mut Engine, page: u64) {
    let _ = eval_source(engine, page, "__webfoldRecord.dirty = false");
}

/// The page's clock reads and forced layouts counted so far, as `(clock, forced)`. Zero when the prelude did not run.
pub(super) fn read_counters(engine: &mut Engine, page: u64) -> (u64, u64) {
    let Ok(Value::String(text)) = eval_source(
        engine,
        page,
        "__webfoldRecord.clock + ' ' + __webfoldRecord.forced",
    ) else {
        return (0, 0);
    };
    let mut parts = text.split_whitespace().map(|p| p.parse::<u64>().ok());
    match (parts.next().flatten(), parts.next().flatten()) {
        (Some(clock), Some(forced)) => (clock, forced),
        _ => (0, 0),
    }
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
        beacons: strings("beacons"),
        unsupported: strings("unsupported"),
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
