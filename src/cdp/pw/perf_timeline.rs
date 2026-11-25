//! The User Timing timeline of a world: `performance.mark`, `performance.measure`, their clears and readers (User Timing
//! Level 3). Entries are kept in call order and returned ordered by start time. The timeline holds at most
//! `MAX_ENTRIES` entries; a mark or measure past that still returns its entry but is not kept.

use super::eval::*;
use super::host::arg;
use super::value::*;
use crate::engine::Engine;

/// The most entries one world keeps.
pub(super) const MAX_ENTRIES: usize = 10_000;

/// One mark or measure. Marks have a duration of 0.
pub(super) struct PerfEntry {
    pub name: String,
    /// `mark` or `measure`.
    pub kind: &'static str,
    pub start: f64,
    pub duration: f64,
    pub detail: V,
}

fn entry_value(e: &PerfEntry) -> V {
    V::object(vec![
        ("name", V::Str(e.name.as_str().into())),
        ("entryType", V::Str(e.kind.into())),
        ("startTime", V::Num(e.start)),
        ("duration", V::Num(e.duration)),
        ("detail", e.detail.clone()),
    ])
}

/// `undefined` reads as absent.
fn present(v: Option<V>) -> Option<V> {
    v.filter(|v| !matches!(v, V::Undef))
}

impl Interp<'_> {
    /// The `Performance` methods the timeline answers. `None` for a name it does not know.
    pub(super) fn performance_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            // A page's own call to `performance.now()` reaches a replacement assigned to it (see `host_set`).
            "now" => match self.get_expando(&super::world::Tgt::Window, "%perf_now") {
                Some(replacement) => {
                    return self.call(&replacement, V::Undef, args.to_vec()).map(Some)
                }
                None => {
                    self.w().clock_reads += 1;
                    V::Num(self.w().now())
                }
            },
            // The original clock, as bound by a read of `performance.now` (see `host_get`).
            "%now" => {
                self.w().clock_reads += 1;
                V::Num(self.w().now())
            }
            "mark" => self.perf_mark(args)?,
            "measure" => self.perf_measure(args)?,
            "clearMarks" => {
                self.perf_clear("mark", args)?;
                V::Undef
            }
            "clearMeasures" => {
                self.perf_clear("measure", args)?;
                V::Undef
            }
            "getEntries" => self.perf_list(None, None),
            "getEntriesByType" => {
                let kind = self.to_str(&arg(args, 0))?;
                self.perf_list(Some(&kind), None)
            }
            "getEntriesByName" => {
                let name = self.to_str(&arg(args, 0))?;
                let kind = match present(Some(arg(args, 1))) {
                    Some(k) => Some(self.to_str(&k)?),
                    None => None,
                };
                self.perf_list(kind.as_deref(), Some(&name))
            }
            _ => return Ok(None),
        }))
    }

    fn push_entry(&mut self, e: PerfEntry) {
        let timeline = &mut self.w().user_timeline;
        if timeline.len() < MAX_ENTRIES {
            timeline.push(e);
        }
    }

    /// `performance.mark(name, { startTime, detail })`.
    fn perf_mark(&mut self, args: &[V]) -> R {
        let name = self.to_str(&arg(args, 0))?;
        let opts = arg(args, 1);
        let mut start = self.w().now();
        let mut detail = V::Null;
        if let V::Obj(_) = opts {
            if let Some(v) = present(opts.own("startTime")) {
                start = self.to_num(&v)?;
                if !start.is_finite() || start < 0.0 {
                    return throw(self, "TypeError", "startTime must be a non-negative number");
                }
            }
            detail = present(opts.own("detail")).unwrap_or(V::Null);
        }
        let e = PerfEntry {
            name,
            kind: "mark",
            start,
            duration: 0.0,
            detail,
        };
        let out = entry_value(&e);
        self.push_entry(e);
        Ok(out)
    }

    /// A time for `measure`: a number, or the start time of the latest mark of that name.
    fn perf_time(&mut self, v: &V) -> R<f64> {
        if let V::Str(s) = v {
            let found = self
                .w()
                .user_timeline
                .iter()
                .rev()
                .find(|e| e.kind == "mark" && e.name == **s)
                .map(|e| e.start);
            return match found {
                Some(t) => Ok(t),
                None => throw(
                    self,
                    "SyntaxError",
                    &format!("The mark '{s}' does not exist."),
                ),
            };
        }
        self.to_num(v)
    }

    /// `performance.measure(name, startOrOptions?, endMark?)`, in the three call shapes of the spec.
    fn perf_measure(&mut self, args: &[V]) -> R {
        let name = self.to_str(&arg(args, 0))?;
        let first = arg(args, 1);
        let second = arg(args, 2);
        let (start, end, detail) = if let V::Obj(_) = first {
            if present(Some(second.clone())).is_some() {
                return throw(
                    self,
                    "TypeError",
                    "endMark must not be given with a measure options object",
                );
            }
            let s = present(first.own("start"));
            let e = present(first.own("end"));
            let d = present(first.own("duration"));
            if s.is_some() && e.is_some() && d.is_some() {
                return throw(
                    self,
                    "TypeError",
                    "measure options may give at most two of start, end and duration",
                );
            }
            let detail = present(first.own("detail")).unwrap_or(V::Null);
            let s = match s {
                Some(v) => Some(self.perf_time(&v)?),
                None => None,
            };
            let e = match e {
                Some(v) => Some(self.perf_time(&v)?),
                None => None,
            };
            let d = match d {
                Some(v) => Some(self.to_num(&v)?),
                None => None,
            };
            let now = self.w().now();
            let (start, end) = match (s, e, d) {
                (Some(s), Some(e), _) => (s, e),
                (Some(s), None, Some(d)) => (s, s + d),
                (None, Some(e), Some(d)) => (e - d, e),
                (Some(s), None, None) => (s, now),
                (None, Some(e), None) => (0.0, e),
                (None, None, Some(d)) => (0.0, d),
                (None, None, None) => (0.0, now),
            };
            (start, end, detail)
        } else {
            let start = match present(Some(first)) {
                Some(v) => self.perf_time(&v)?,
                None => 0.0,
            };
            let end = match present(Some(second)) {
                Some(v) => self.perf_time(&v)?,
                None => self.w().now(),
            };
            (start, end, V::Null)
        };
        let e = PerfEntry {
            name,
            kind: "measure",
            start,
            duration: end - start,
            detail,
        };
        let out = entry_value(&e);
        self.push_entry(e);
        Ok(out)
    }

    /// `clearMarks(name?)` and `clearMeasures(name?)`: every entry of `kind`, or those with `name`.
    fn perf_clear(&mut self, kind: &str, args: &[V]) -> R<()> {
        let name = match present(Some(arg(args, 0))) {
            Some(v) => Some(self.to_str(&v)?),
            None => None,
        };
        self.w()
            .user_timeline
            .retain(|e| e.kind != kind || name.as_deref().is_some_and(|n| e.name != n));
        Ok(())
    }

    /// The entries matching `kind` and `name` (when given), as objects ordered by start time.
    fn perf_list(&mut self, kind: Option<&str>, name: Option<&str>) -> V {
        let mut picked: Vec<&PerfEntry> = self
            .w()
            .user_timeline
            .iter()
            .filter(|e| kind.is_none_or(|k| k == e.kind) && name.is_none_or(|n| n == e.name))
            .collect();
        picked.sort_by(|a, b| {
            a.start
                .partial_cmp(&b.start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        V::array(picked.into_iter().map(entry_value).collect())
    }
}

/// The page's timeline as `(name, kind, start, duration)`, in call order, for the render collector.
pub(crate) fn user_timeline(
    engine: &mut Engine,
    page: u64,
) -> Vec<(String, &'static str, f64, f64)> {
    let env = super::page_env(engine, page);
    let mut it = Interp::new(engine, env);
    it.w()
        .user_timeline
        .iter()
        .map(|e| (e.name.clone(), e.kind, e.start, e.duration))
        .collect()
}

/// How many times the page's code has read a clock so far: `Date.now()`, `new Date()`, `Date()` and
/// `performance.now()`, however they were called. A loop that waits for a deadline reads the clock on every pass.
pub(crate) fn clock_reads(engine: &mut Engine, page: u64) -> u64 {
    let env = super::page_env(engine, page);
    let mut it = Interp::new(engine, env);
    it.w().clock_reads
}

/// The layouts the page's code has forced so far: how many, and the milliseconds they took on webfold's layout
/// engine. A layout is forced when code reads a box (`offsetWidth`, `getBoundingClientRect()` and the like) while the
/// layout is out of date: on the first read, and on the first read after each change to the document.
pub(crate) fn forced_layouts(engine: &mut Engine, page: u64) -> (u64, f64) {
    let env = super::page_env(engine, page);
    let mut it = Interp::new(engine, env);
    let w = it.w();
    (w.forced_layouts, w.forced_layout_ms)
}

#[cfg(test)]
mod tests {
    use crate::cdp::call_page_function;
    use crate::engine::Engine;
    use serde_json::Value;

    /// A page with an empty document and the body `script` as an arrow function's body, run in the page.
    fn run(eng: &mut Engine, id: u64, body: &str) -> Result<Value, String> {
        call_page_function(eng, id, &format!("() => {{ {body} }}"), &[])
    }

    fn page() -> (Engine, u64) {
        let mut eng = Engine::new();
        let id = eng.new_page("about:blank");
        (eng, id)
    }

    #[test]
    fn clock_reads_are_counted_however_the_page_reads_the_clock() {
        let (mut eng, id) = page();
        let before = super::clock_reads(&mut eng, id);
        run(
            &mut eng,
            id,
            "var a = Date.now(); var f = Date.now; f(); new Date(); performance.now(); var p = performance.now; p.call(performance); return 0;",
        )
        .unwrap();
        assert_eq!(super::clock_reads(&mut eng, id) - before, 5);
    }

    #[test]
    fn a_layout_read_after_a_change_forces_a_layout_and_a_second_read_does_not() {
        let (mut eng, id) = page();
        let (before, _) = super::forced_layouts(&mut eng, id);
        run(
            &mut eng,
            id,
            "var d = document.createElement('div'); d.textContent = 'x'; document.body.appendChild(d);
             var w1 = d.offsetWidth; var w2 = d.offsetHeight; var r = d.getBoundingClientRect();
             return 0;",
        )
        .unwrap();
        let (after_first, ms) = super::forced_layouts(&mut eng, id);
        assert_eq!(
            after_first - before,
            1,
            "three reads of one layout force it once"
        );
        assert!(ms >= 0.0);
        run(
            &mut eng,
            id,
            "var d = document.querySelector('div');
             for (var i = 0; i < 3; i++) { d.setAttribute('data-n', String(i)); var w = d.offsetWidth; }
             return 0;",
        )
        .unwrap();
        let (after_loop, _) = super::forced_layouts(&mut eng, id);
        assert_eq!(
            after_loop - after_first,
            3,
            "each change followed by a read forces a layout"
        );
    }

    #[test]
    fn code_that_reads_no_layout_forces_none() {
        let (mut eng, id) = page();
        let (before, _) = super::forced_layouts(&mut eng, id);
        run(
            &mut eng,
            id,
            "var d = document.createElement('p'); document.body.appendChild(d); return 1 + 1;",
        )
        .unwrap();
        assert_eq!(super::forced_layouts(&mut eng, id).0, before);
    }

    #[test]
    fn mark_returns_an_entry_with_its_start_and_detail() {
        let (mut eng, id) = page();
        let v = run(
            &mut eng,
            id,
            "const m = performance.mark('a', { startTime: 12.5, detail: { k: 1 } });
             return { name: m.name, type: m.entryType, start: m.startTime, dur: m.duration, k: m.detail.k };",
        )
        .unwrap();
        assert_eq!(v["name"], "a");
        assert_eq!(v["type"], "mark");
        assert_eq!(v["start"], 12.5);
        assert_eq!(v["dur"], 0.0);
        assert_eq!(v["k"], 1);
    }

    #[test]
    fn mark_without_options_starts_now_with_null_detail() {
        let (mut eng, id) = page();
        let v = run(
            &mut eng,
            id,
            "const m = performance.mark('x'); return [m.startTime >= 0, m.detail === null];",
        )
        .unwrap();
        assert_eq!(v, serde_json::json!([true, true]));
    }

    #[test]
    fn mark_rejects_a_negative_start_time() {
        let (mut eng, id) = page();
        let err = run(&mut eng, id, "performance.mark('x', { startTime: -1 });").unwrap_err();
        assert!(err.starts_with("TypeError"), "{err}");
    }

    #[test]
    fn measure_takes_mark_names_numbers_and_options() {
        let (mut eng, id) = page();
        let v = run(
            &mut eng,
            id,
            "performance.mark('s', { startTime: 10 });
             performance.mark('e', { startTime: 30 });
             const a = performance.measure('by-names', 's', 'e');
             const b = performance.measure('by-numbers', 5, 25);
             const c = performance.measure('by-options', { start: 's', duration: 7 });
             const d = performance.measure('by-end', { end: 40, duration: 15 });
             const e = performance.measure('detailed', { start: 1, end: 3, detail: 'x' });
             return [a.startTime, a.duration, b.startTime, b.duration,
                     c.startTime, c.duration, d.startTime, d.duration,
                     e.startTime, e.duration, e.detail, a.entryType];",
        )
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!([10, 20, 5, 20, 10, 7, 25, 15, 1, 2, "x", "measure"])
        );
    }

    #[test]
    fn measure_with_a_missing_mark_throws_syntax_error() {
        let (mut eng, id) = page();
        let err = run(&mut eng, id, "performance.measure('m', 'nope');").unwrap_err();
        assert!(err.starts_with("SyntaxError"), "{err}");
        let err = run(&mut eng, id, "performance.measure('m', { start: 'nope' });").unwrap_err();
        assert!(err.starts_with("SyntaxError"), "{err}");
    }

    #[test]
    fn measure_rejects_conflicting_arguments() {
        let (mut eng, id) = page();
        let all_three = run(
            &mut eng,
            id,
            "performance.measure('m', { start: 1, end: 2, duration: 3 });",
        )
        .unwrap_err();
        assert!(all_three.starts_with("TypeError"), "{all_three}");
        let with_end_mark =
            run(&mut eng, id, "performance.measure('m', { start: 1 }, 2);").unwrap_err();
        assert!(with_end_mark.starts_with("TypeError"), "{with_end_mark}");
    }

    #[test]
    fn clear_marks_and_measures_by_name_or_all() {
        let (mut eng, id) = page();
        let v = run(
            &mut eng,
            id,
            "performance.mark('a'); performance.mark('b'); performance.measure('m', 0, 1);
             performance.clearMarks('a');
             const afterA = performance.getEntriesByType('mark').map(e => e.name);
             performance.clearMarks();
             const afterAll = performance.getEntriesByType('mark').length;
             const measures = performance.getEntriesByType('measure').length;
             performance.clearMeasures('nothing');
             const stillMeasured = performance.getEntriesByType('measure').length;
             performance.clearMeasures();
             return [afterA, afterAll, measures, stillMeasured,
                     performance.getEntries().length];",
        )
        .unwrap();
        assert_eq!(v, serde_json::json!([["b"], 0, 1, 1, 0]));
    }

    #[test]
    fn entries_are_ordered_by_start_time_and_filtered() {
        let (mut eng, id) = page();
        let v = run(
            &mut eng,
            id,
            "performance.mark('late', { startTime: 50 });
             performance.mark('early', { startTime: 5 });
             performance.measure('early', { start: 1, end: 2 });
             const all = performance.getEntries().map(e => e.name + ':' + e.entryType);
             const named = performance.getEntriesByName('early').map(e => e.entryType);
             const named_mark = performance.getEntriesByName('early', 'mark').map(e => e.startTime);
             const typed = performance.getEntriesByType('measure').length;
             const none = performance.getEntriesByType('resource').length;
             return [all, named, named_mark, typed, none];",
        )
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!([
                ["early:measure", "early:mark", "late:mark"],
                ["measure", "mark"],
                [5],
                1,
                0
            ])
        );
    }

    #[test]
    fn the_timeline_is_capped_at_ten_thousand_entries() {
        let (mut eng, id) = page();
        let v = run(
            &mut eng,
            id,
            "for (let i = 0; i < 10005; i++) { performance.mark('m' + i); }
             return performance.getEntries().length;",
        )
        .unwrap();
        assert_eq!(v, 10_000);
        let kept = super::user_timeline(&mut eng, id);
        assert_eq!(kept.len(), super::MAX_ENTRIES);
        assert_eq!(kept[0].0, "m0");
    }

    #[test]
    fn the_render_accessor_returns_name_kind_start_and_duration() {
        let (mut eng, id) = page();
        run(
            &mut eng,
            id,
            "performance.mark('a', { startTime: 2 }); performance.measure('b', { start: 2, duration: 3 });",
        )
        .unwrap();
        let timeline = super::user_timeline(&mut eng, id);
        assert_eq!(
            timeline,
            vec![
                ("a".to_string(), "mark", 2.0, 0.0),
                ("b".to_string(), "measure", 2.0, 3.0),
            ]
        );
    }
}
