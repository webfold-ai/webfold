//! The host benchmark index, measured in the page runtime the way Lighthouse's `computeBenchmarkIndex` measures it.
//!
//! Lighthouse's index is the average of two rates, each in "units per second divided by 10": a GC-heavy part that
//! builds a 10000-character string per unit, and a copy part that copies a 100000-element array per unit. Its source is
//! `core/lib/page-functions.js` (`computeBenchmarkIndex`), and its documentation (`docs/throttling.md`, "Benchmarking CPU
//! Power") gives the device classes the index is read against. The routine here is written from that definition: it is
//! not a copy of Lighthouse's code.
//!
//! Differences from Lighthouse's run, both forced by the bound on wall time:
//! - each part runs for `PART_BUDGET_MS` instead of 500 ms, so the rate is measured over less time;
//! - the work is counted in whole chunks (1000 characters, 10000 elements) and the deadline is checked between chunks,
//!   so a slow interpreter still ends on time. Units are fractional: a unit that is only partly done counts for its share.

use crate::engine::Engine;
use serde_json::Value;

/// Wall time of each of the two parts. Lighthouse uses 500 ms each.
pub(super) const PART_BUDGET_MS: u64 = 125;

/// The routine, with the budget substituted for `__PART_BUDGET_MS__`. It returns the average of the two rates.
const BENCHMARK_JS: &str = r#"(function () {
  var budget = __PART_BUDGET_MS__;
  function gcPart() {
    var start = performance.now();
    var appended = 0;
    var s = '';
    while (performance.now() - start < budget) {
      for (var j = 0; j < 1000; j++) { s += 'a'; }
      appended += 1000;
      if (s.length >= 10000) { s = ''; }
    }
    var seconds = (performance.now() - start) / 1000;
    return appended / 10000 / 10 / seconds;
  }
  function noGcPart() {
    var a = [];
    var b = [];
    for (var i = 0; i < 100000; i++) { a[i] = i; b[i] = i; }
    var start = performance.now();
    var copied = 0;
    var pos = 0;
    var flip = 0;
    while (performance.now() - start < budget) {
      var src = flip === 0 ? a : b;
      var tgt = flip === 0 ? b : a;
      for (var j = 0; j < 10000; j++) { tgt[pos + j] = src[pos + j]; }
      copied += 10000;
      pos += 10000;
      if (pos >= 100000) { pos = 0; flip = 1 - flip; }
    }
    var seconds = (performance.now() - start) / 1000;
    return copied / 100000 / 10 / seconds;
  }
  return (gcPart() + noGcPart()) / 2;
})()"#;

/// Run the benchmark in the page's runtime. `None` when the runtime does not return a finite number.
pub(super) fn run(engine: &mut Engine, page: u64) -> Option<f64> {
    let source = BENCHMARK_JS.replace("__PART_BUDGET_MS__", &PART_BUDGET_MS.to_string());
    let value = super::runtime::eval_source(engine, page, &source).ok()?;
    match value {
        Value::Number(n) => n.as_f64().filter(|v| v.is_finite() && *v >= 0.0),
        _ => None,
    }
}
