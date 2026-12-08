//! Function coverage of page scripts, opt-in per world. While it is on, the first entry into each user-defined function
//! parsed from a page script is recorded as `(script, start, end)` byte offsets in that script's text, and a script whose
//! top-level code ran is marked. A function made by `eval` or `new Function` belongs to no script and is not recorded.
//! The cost when it is off is one branch per call (`Interp::coverage_on`).
//!
//! Coverage is per function, not per block as Chrome's is, so the unused bytes it implies are a lower bound.

use super::eval::*;
use super::value::*;
use crate::engine::Engine;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};

thread_local! {
    /// The page script being parsed; `0` when the text is not a page script.
    static SCRIPT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// The byte spans of the functions parsed for `SCRIPT`, in the order they were finished.
    static SPANS: std::cell::RefCell<Vec<(usize, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Parse with the functions defined in the text attributed to page script `script` (`0`: to none). Returns the result
/// and the byte spans of the functions this parse finished, so a parse that backtracks keeps only its own.
pub(super) fn with_script<T>(script: u32, f: impl FnOnce() -> T) -> (T, Vec<(usize, usize)>) {
    let before = SCRIPT.with(|s| s.replace(script));
    let saved = SPANS.with(|s| std::mem::take(&mut *s.borrow_mut()));
    let out = f();
    let spans = SPANS.with(|s| std::mem::replace(&mut *s.borrow_mut(), saved));
    SCRIPT.with(|s| s.set(before));
    (out, spans)
}

/// The page script the parser attributes the text it reads to (`0`: none).
pub(super) fn current_script() -> u32 {
    SCRIPT.with(|s| s.get())
}

/// Record a function's byte span as one of the page script's functions.
pub(super) fn record_span(span: (usize, usize)) {
    SPANS.with(|s| s.borrow_mut().push(span));
}

/// The byte offset of each character offset of `chars`, with one more entry for the end of the text. Empty for
/// script 0, which is not a page script and needs none.
pub(super) fn byte_offsets(script: u32, chars: &[char]) -> Vec<usize> {
    if script == 0 {
        return Vec::new();
    }
    let mut at = Vec::with_capacity(chars.len() + 1);
    let mut total = 0usize;
    at.push(0);
    for c in chars {
        total += c.len_utf8();
        at.push(total);
    }
    at
}

/// What coverage has recorded so far in one world.
#[derive(Default)]
pub(super) struct Coverage {
    /// Scripts whose top-level code ran.
    pub ran: BTreeSet<u32>,
    /// Functions entered, as `(script, start, end)`.
    pub executed: HashSet<(u32, usize, usize)>,
    /// Functions parsed from page scripts, as `(script, start, end)`, in parse order.
    pub functions: Vec<(u32, usize, usize)>,
}

/// The coverage of one page script.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ScriptCoverage {
    pub script: u32,
    /// True when the script's top-level code ran (it parsed and started).
    pub ran: bool,
    /// Byte spans of the functions entered, sorted and deduplicated.
    pub executed: Vec<(usize, usize)>,
    /// Byte spans of every function parsed from the script, sorted and deduplicated.
    pub functions: Vec<(usize, usize)>,
}

impl Interp<'_> {
    /// A user-defined function is entered while coverage is on.
    pub(super) fn cover_entry(&mut self, def: &FuncDef) {
        if def.script == 0 {
            return;
        }
        if let Some(c) = self.w().coverage.as_mut() {
            c.executed.insert((def.script, def.span.0, def.span.1));
        }
    }

    /// The text of page script `script` parsed: its top level runs and its functions are the given spans.
    pub(super) fn cover_script(&mut self, script: u32, spans: Vec<(usize, usize)>) {
        if script == 0 {
            return;
        }
        if let Some(c) = self.w().coverage.as_mut() {
            c.ran.insert(script);
            c.functions
                .extend(spans.into_iter().map(|(s, e)| (script, s, e)));
        }
    }

    /// The page script the next `eval` parses as, cleared so that no later eval inherits it.
    pub(super) fn take_pending_script(&mut self) -> u32 {
        std::mem::take(&mut self.w().pending_script)
    }
}

/// Turn function coverage on or off for a page. Turning it on starts from an empty record.
pub(crate) fn set_coverage(engine: &mut Engine, page: u64, on: bool) {
    let env = super::page_env(engine, page);
    let mut it = Interp::new(engine, env);
    let w = it.w();
    w.coverage = if on { Some(Coverage::default()) } else { None };
}

/// Run `source` as global code, the way `(0, eval)(source)` runs it, with the functions it defines attributed to page
/// script `script`. The eval is the one that takes the pending script, so no other code in the call sees it.
pub(crate) fn eval_script(
    engine: &mut Engine,
    page: u64,
    source: &str,
    script: u32,
    element: Option<usize>,
) -> Result<Value, String> {
    set_pending_script(engine, page, script);
    // `document.currentScript` is the script's element for the length of the call, and `null` again afterwards
    push_current_script(engine, page, element);
    let out = super::call_page_function(
        engine,
        page,
        "(s) => (0, eval)(s)",
        &[Value::String(source.to_string())],
    );
    pop_current_script(engine, page);
    set_pending_script(engine, page, 0);
    out
}

/// Run `source` as an inline module script of the page (its relative imports resolve against `base`), the way the
/// document's own `<script type="module">` runs: strict, its own scope, `document.currentScript` null. `key` names the
/// module in the page's module map. Imports it names are fetched through the page's network context.
pub(crate) fn eval_module_script(
    engine: &mut Engine,
    page: u64,
    key: &str,
    base: &str,
    source: &str,
    element: Option<usize>,
) -> Result<(), String> {
    let env = super::page_env(engine, page);
    super::stack::on_big_stack(|| {
        let mut it = Interp::new(engine, env);
        if let Some(e) = element {
            it.set_expando(
                super::world::Tgt::Element(e),
                "%started",
                super::value::V::Bool(true),
            );
        }
        it.reset_budget();
        it.w().script_stack.push(None);
        let ran = it.run_module_script(key, base, Some(source));
        it.w().script_stack.pop();
        let r = ran.and_then(|()| it.drain_jobs());
        r.map_err(|c| super::failure_text(&mut it, c))
    })
}

/// Milliseconds the runtime's parser takes on `source`, running nothing and touching no page. `None` when the text
/// does not parse as a script.
pub(crate) fn parse_ms(source: &str) -> Option<f64> {
    let t = std::time::Instant::now();
    super::parse::parse_program(source).ok()?;
    Some(t.elapsed().as_secs_f64() * 1000.0)
}

fn push_current_script(engine: &mut Engine, page: u64, element: Option<usize>) {
    let env = super::page_env(engine, page);
    let mut it = Interp::new(engine, env);
    if let Some(e) = element {
        it.set_expando(
            super::world::Tgt::Element(e),
            "%started",
            super::value::V::Bool(true),
        );
    }
    it.w().script_stack.push(element);
}

fn pop_current_script(engine: &mut Engine, page: u64) {
    let env = super::page_env(engine, page);
    let mut it = Interp::new(engine, env);
    it.w().script_stack.pop();
}

fn set_pending_script(engine: &mut Engine, page: u64, script: u32) {
    let env = super::page_env(engine, page);
    let mut it = Interp::new(engine, env);
    it.w().pending_script = script;
}

/// What coverage recorded, script by script, in script order. Empty when coverage is off or nothing was parsed.
pub(crate) fn script_coverage(engine: &mut Engine, page: u64) -> Vec<ScriptCoverage> {
    let env = super::page_env(engine, page);
    let mut it = Interp::new(engine, env);
    let Some(c) = it.w().coverage.as_ref() else {
        return Vec::new();
    };
    let mut by_script: BTreeMap<u32, ScriptCoverage> = BTreeMap::new();
    let fresh = |script: u32| ScriptCoverage {
        script,
        ..ScriptCoverage::default()
    };
    for &script in &c.ran {
        by_script.entry(script).or_insert_with(|| fresh(script)).ran = true;
    }
    for &(script, start, end) in &c.functions {
        by_script
            .entry(script)
            .or_insert_with(|| fresh(script))
            .functions
            .push((start, end));
    }
    for &(script, start, end) in &c.executed {
        by_script
            .entry(script)
            .or_insert_with(|| fresh(script))
            .executed
            .push((start, end));
    }
    by_script
        .into_values()
        .map(|mut s| {
            s.executed.sort_unstable();
            s.executed.dedup();
            s.functions.sort_unstable();
            s.functions.dedup();
            s
        })
        .collect()
}

/// The bytes of a script inside functions that never ran. Each unused function counts its whole span once: a function
/// nested in an unused one is inside that span and is not counted again. `functions` and `executed` are byte spans.
pub(crate) fn unused_bytes(functions: &[(usize, usize)], executed: &[(usize, usize)]) -> usize {
    let ran: HashSet<(usize, usize)> = executed.iter().copied().collect();
    let mut spans: Vec<(usize, usize)> = functions.to_vec();
    // outer before inner: by start, then the longer span first
    spans.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    spans.dedup();
    let mut unused = 0usize;
    let mut counted_until = 0usize;
    for (start, end) in spans {
        if ran.contains(&(start, end)) || start < counted_until {
            continue;
        }
        unused += end.saturating_sub(start);
        counted_until = end;
    }
    unused
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cdp::{call_page_function, fire_queued_timers};

    fn page() -> (Engine, u64) {
        let mut eng = Engine::new();
        let id = eng.new_page("about:blank");
        (eng, id)
    }

    /// The byte offset of `needle` in `text`, and the offset one past its end.
    fn span_of(text: &str, needle: &str) -> (usize, usize) {
        let start = text.find(needle).expect("needle in script");
        (start, start + needle.len())
    }

    const THREE: &str = "function called() { return 1; }\n\
        function fromTimer() { return 2; }\n\
        function never() { return 3; }\n\
        called();\n\
        setTimeout(fromTimer, 0);\n";

    #[test]
    fn a_called_timer_called_and_never_called_function_are_told_apart() {
        let (mut eng, id) = page();
        set_coverage(&mut eng, id, true);
        eval_script(&mut eng, id, THREE, 1, None).unwrap();
        fire_queued_timers(&mut eng, id, 100, 1000.0);
        let report = script_coverage(&mut eng, id);
        assert_eq!(report.len(), 1);
        let s = &report[0];
        assert!(s.ran);
        assert_eq!(s.functions.len(), 3, "{:?}", s.functions);
        assert_eq!(s.executed.len(), 2, "{:?}", s.executed);
        assert!(s
            .executed
            .contains(&span_of(THREE, "function called() { return 1; }")));
        assert!(s
            .executed
            .contains(&span_of(THREE, "function fromTimer() { return 2; }")));
        let never = span_of(THREE, "function never() { return 3; }");
        assert!(!s.executed.contains(&never));
        assert_eq!(
            unused_bytes(&s.functions, &s.executed),
            never.1 - never.0,
            "only the never-called function is unused"
        );
    }

    #[test]
    fn a_nested_function_that_never_runs_is_unused_once() {
        let text = "function outer() { function inner() { return 1; } return 0; }\nouter();\n";
        let (mut eng, id) = page();
        set_coverage(&mut eng, id, true);
        eval_script(&mut eng, id, text, 1, None).unwrap();
        let s = &script_coverage(&mut eng, id)[0];
        assert_eq!(s.functions.len(), 2, "outer and inner are both parsed");
        assert_eq!(s.executed.len(), 1, "only outer ran");
        let inner = span_of(text, "function inner() { return 1; }");
        assert_eq!(unused_bytes(&s.functions, &s.executed), inner.1 - inner.0);
    }

    #[test]
    fn an_unused_outer_function_counts_its_inner_function_once() {
        let text = "function outer() { function inner() { return 1; } return 0; }\n1;\n";
        let (mut eng, id) = page();
        set_coverage(&mut eng, id, true);
        eval_script(&mut eng, id, text, 1, None).unwrap();
        let s = &script_coverage(&mut eng, id)[0];
        assert!(s.executed.is_empty());
        let outer = span_of(
            text,
            "function outer() { function inner() { return 1; } return 0; }",
        );
        assert_eq!(unused_bytes(&s.functions, &s.executed), outer.1 - outer.0);
    }

    #[test]
    fn functions_from_eval_and_new_function_belong_to_no_script() {
        let text = "eval('function fromEval() { return 1; }'); \
            const made = new Function('return 2;'); made();";
        let (mut eng, id) = page();
        set_coverage(&mut eng, id, true);
        eval_script(&mut eng, id, text, 1, None).unwrap();
        let s = &script_coverage(&mut eng, id)[0];
        assert!(s.functions.is_empty(), "{:?}", s.functions);
        assert!(s.executed.is_empty(), "{:?}", s.executed);
        assert!(s.ran);
    }

    #[test]
    fn coverage_off_records_nothing() {
        let (mut eng, id) = page();
        eval_script(&mut eng, id, THREE, 1, None).unwrap();
        fire_queued_timers(&mut eng, id, 100, 1000.0);
        assert!(script_coverage(&mut eng, id).is_empty());
        set_coverage(&mut eng, id, true);
        set_coverage(&mut eng, id, false);
        eval_script(&mut eng, id, THREE, 2, None).unwrap();
        assert!(script_coverage(&mut eng, id).is_empty());
    }

    #[test]
    fn spans_are_byte_offsets_even_with_multibyte_text() {
        let text = "var s = 'é';\nfunction unused() { return 'ü'; }\nvar t = 'ß';\n";
        let (mut eng, id) = page();
        set_coverage(&mut eng, id, true);
        eval_script(&mut eng, id, text, 1, None).unwrap();
        let s = &script_coverage(&mut eng, id)[0];
        let needle = "function unused() { return 'ü'; }";
        let start = text.find(needle).unwrap();
        assert_eq!(s.functions, vec![(start, start + needle.len())]);
        assert_eq!(unused_bytes(&s.functions, &s.executed), needle.len());
    }

    #[test]
    fn a_script_that_fails_to_parse_is_not_marked_as_run() {
        let (mut eng, id) = page();
        set_coverage(&mut eng, id, true);
        assert!(eval_script(&mut eng, id, "function (", 1, None).is_err());
        assert!(script_coverage(&mut eng, id).iter().all(|s| !s.ran));
    }

    #[test]
    fn the_pending_script_is_taken_by_one_eval_only() {
        let (mut eng, id) = page();
        set_coverage(&mut eng, id, true);
        eval_script(&mut eng, id, "function a() {} a();", 1, None).unwrap();
        // a later eval is no page script: its functions are attributed to none
        call_page_function(&mut eng, id, "() => eval('function b() {} b();')", &[]).unwrap();
        let s = &script_coverage(&mut eng, id)[0];
        assert_eq!(s.functions.len(), 1);
        assert_eq!(s.executed.len(), 1);
    }

    #[test]
    fn unused_bytes_counts_each_unused_span_once() {
        // outer 0..30 unused, inner 10..20 inside it, sibling 40..50 unused, 60..70 executed
        assert_eq!(
            unused_bytes(&[(0, 30), (10, 20), (40, 50), (60, 70)], &[(60, 70)]),
            30 + 10
        );
        assert_eq!(unused_bytes(&[], &[]), 0);
    }
}
