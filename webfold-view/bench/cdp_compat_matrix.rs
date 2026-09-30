//! `bench/cdp_compat_matrix.rs` — M3.1 CDP-surface compat matrix
//! (`PLAN.md` M3.1).
//!
//! Produces a per-CDP-method support matrix comparing `webfold-view` (via
//! its dependency on `webfold`) against the Chromium CDP baseline.
//! Output: a JSON document on stdout, or to the file passed as `--out`.
//!
//! `--check` mode asserts a known fixture: a specific row marked
//! `unsupported` MUST stay marked `unsupported`. The negative mutation
//! control script
//! `tools/webfold-view/mutants/m3_1_unsupported_marked_supported.sh`
//! mutates one such row to `"supported"` and expects this gate to flip
//! RED. The same protocol applies to the `partial` row at the bottom of
//! this file — `Runtime.callFunctionOn` MUST stay `partial`, not
//! `supported`, until `webfold::engine::Engine::evaluate` gains an
//! explicit `callFunctionOn` surface.
//!
//! The matrix is a static curated list. Every row's `status` is grounded
//! in a `webfold` API reference in the `impl_` column; the matrix MUST
//! be edited when the underlying `webfold` API moves, not the other way
//! around. This is the same provenance discipline as the per-track
//! `.provenance.json` files in `webfold-bench/bench/results/`.
//!
//! Status vocabulary (mirrors the three-column discipline in
//! `AGENTS.md` §3 / `TEST-PLAN.md` §PARITY):
//!
//! - `supported` — the CDP method is reachable via a `webfold` API of
//!   the same name or a documented equivalent.
//! - `partial` — a `webfold` API covers the use case, but the API
//!   surface does not match CDP's call signature exactly.
//! - `unsupported` — out of scope at the current milestone, or the
//!   underlying capability is not implemented.
//! - `not_in_scope` — the method is a CDP-only convenience (e.g.,
//!   `Target.setDiscoverTargets`) that does not apply
//!   to `webfold-view`'s in-process model.

#![allow(clippy::needless_raw_string_hashes)]

use std::process::ExitCode;

#[derive(Debug, Clone, Copy)]
struct Row {
    domain: &'static str,
    method: &'static str,
    status: Status,
    impl_ref: &'static str,
    notes: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::upper_case_acronyms, dead_code)]
enum Status {
    Supported,
    Partial,
    Unsupported,
    NotInScope,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Supported => "supported",
            Self::Partial => "partial",
            Self::Unsupported => "unsupported",
            Self::NotInScope => "not_in_scope",
        }
    }
}

/// The matrix. Edit by hand when `webfold` API changes; rerun the gate
/// after every edit. Sorted by domain then method for stable JSON
/// output.
const MATRIX: &[Row] = &[
    // ── Page ──────────────────────────────────────────────────────────
    Row {
        domain: "Page",
        method: "navigate",
        status: Status::Supported,
        impl_ref: "webfold::engine::Engine::goto",
        notes: "1:1. `goto(page_id, url) -> Result<String, String>` is the \
                `Page.navigate` analogue. Returns the rendered markdown or \
                a transport/parse error.",
    },
    Row {
        domain: "Page",
        method: "reload",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "No reload primitive at this rev. Would require Engine::reload \
                returning the new render.",
    },
    Row {
        domain: "Page",
        method: "stopLoading",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "Out of scope: webfold-view has no in-flight-cancellation \
                surface at this rev (no async cancellation tokens exposed).",
    },
    Row {
        domain: "Page",
        method: "captureScreenshot",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "Out of M0/M2 scope; webfold-view does not render pixels \
                (text/layout only). A screenshot path would be a separate \
                milestone.",
    },
    Row {
        domain: "Page",
        method: "printToPDF",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "Same as captureScreenshot. The `render` module has the \
                primitives (paint ops, screenshot via transcode) but it is \
                not exposed through the host-embedding API.",
    },
    // ── Runtime ───────────────────────────────────────────────────────
    Row {
        domain: "Runtime",
        method: "evaluate",
        status: Status::Supported,
        impl_ref: "webfold::engine::Engine::evaluate",
        notes: "1:1. `evaluate(page_id, js) -> Result<Value, String>` \
                mirrors `Runtime.evaluate`. Returns the JS value or an error \
                string (script errors, primop failures).",
    },
    Row {
        domain: "Runtime",
        method: "callFunctionOn",
        status: Status::Partial,
        impl_ref: "webfold::engine::Engine::evaluate (with a function-call \
                   expression)",
        notes: "Covered indirectly: a JS expression that calls a function \
                (e.g., `myFn(args)`) goes through `Engine::evaluate`. The \
                CDP-style explicit `objectId` argument is not surfaced.",
    },
    Row {
        domain: "Runtime",
        method: "getProperties",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "Out of scope: webfold does not expose property-walk over a \
                `Value`. The `Value::project(key)` method covers single-key \
                reads, not bulk enumeration.",
    },
    Row {
        domain: "Runtime",
        method: "addBinding",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "Out of scope: no host-binding surface. `Engine::syscalls` \
                exposes the syscall table, but registering a JS-callable \
                host function is not part of the current seam contract.",
    },
    // ── DOM ───────────────────────────────────────────────────────────
    Row {
        domain: "DOM",
        method: "getDocument",
        status: Status::Supported,
        impl_ref: "webfold::engine::Engine::page_document",
        notes: "1:1. Returns `Option<&Document>`; `Document` is the full \
                tree (Node, elements, B-map id index) — see \
                `webfold::dom::Document`.",
    },
    Row {
        domain: "DOM",
        method: "querySelector",
        status: Status::Supported,
        impl_ref: "webfold::engine::Engine::query",
        notes: "1:1. `query(page_id, selector) -> Option<String>` returns \
                the first match's text content, not the node identity. \
                Adequate for read-side use cases.",
    },
    Row {
        domain: "DOM",
        method: "querySelectorAll",
        status: Status::Supported,
        impl_ref: "webfold::engine::Engine::query_all_text",
        notes: "1:1 for text extraction. `query_all_attr(page_id, sel, \
                attr)` covers attribute reads.",
    },
    Row {
        domain: "DOM",
        method: "getBoxModel",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "Out of scope at this rev. `webfold::layout` computes \
                block layout (`block_height`, `border_radius`, paint ops), \
                but the layout output is not surfaced through `Engine`'s \
                public API.",
    },
    // ── Target ────────────────────────────────────────────────────────
    Row {
        domain: "Target",
        method: "createTarget",
        status: Status::Partial,
        impl_ref: "webfold::engine::Engine::new_page",
        notes: "`new_page(url) -> u64` returns a page id, not a CDP \
                targetId. No `flatten` option (always `false`).",
    },
    Row {
        domain: "Target",
        method: "closeTarget",
        status: Status::Supported,
        impl_ref: "webfold::engine::Engine::close_page",
        notes: "1:1.",
    },
    Row {
        domain: "Target",
        method: "attachToTarget",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "Out of scope: webfold-view has no session multiplexing at \
                this rev (one Engine, one seam, one Mutex). Multi-target \
                attachment is a future milestone.",
    },
    // ── Network ───────────────────────────────────────────────────────
    Row {
        domain: "Network",
        method: "enable",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "Out of scope: no network event stream is surfaced through \
                `Engine`. The fetch path goes through `webfold::fetch` \
                privately.",
    },
    Row {
        domain: "Network",
        method: "requestWillBeSent",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "Same as Network.enable. No event stream.",
    },
    // ── Input ─────────────────────────────────────────────────────────
    Row {
        domain: "Input",
        method: "dispatchKeyEvent",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "Out of scope at this rev. The substrate has event rotors \
                (`Page.event_rotors: hashtrinity::Table`), but they are \
                populated by `Engine::evaluate`-driven JS, not by external \
                input dispatch.",
    },
    Row {
        domain: "Input",
        method: "dispatchMouseEvent",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "Out of scope. No mouse-event injection surface.",
    },
    Row {
        domain: "Input",
        method: "insertText",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "Out of scope.",
    },
    // ── Emulation ─────────────────────────────────────────────────────
    Row {
        domain: "Emulation",
        method: "setDeviceMetricsOverride",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "Out of scope. No runtime viewport override at this rev.",
    },
    Row {
        domain: "Emulation",
        method: "setUserAgentOverride",
        status: Status::Partial,
        impl_ref: "webfold::engine::Engine::with_stealth",
        notes: "Covered at construction (`Engine::with_stealth(...)` sets \
                `StealthConfig` before `new_page`), not as a per-request \
                override. CDP-style runtime override is missing.",
    },
];

fn render_json() -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str("  \"schema_version\": \"1.0.0\",\n");
    out.push_str("  \"tool\": \"bench/cdp_compat_matrix.rs\",\n");
    out.push_str("  \"baseline\": \"Chromium CDP (per PLAN.md M3.1 Arc Block REFERENCE)\",\n");
    out.push_str("  \"rows\": [\n");
    for (i, row) in MATRIX.iter().enumerate() {
        let comma = if i + 1 < MATRIX.len() { "," } else { "" };
        out.push_str(&format!(
            "    {{ \"domain\": \"{d}\", \"method\": \"{m}\", \"status\": \"{s}\", \
             \"impl\": \"{i_}\", \"notes\": \"{n}\" }}{cm}\n",
            d = row.domain,
            m = row.method,
            s = row.status.as_str(),
            i_ = json_escape(row.impl_ref),
            n = json_escape(row.notes),
            cm = comma,
        ));
    }
    out.push_str("  ],\n");
    let (mut sup, mut par, mut uns, mut nis) = (0u32, 0u32, 0u32, 0u32);
    for r in MATRIX {
        match r.status {
            Status::Supported => sup += 1,
            Status::Partial => par += 1,
            Status::Unsupported => uns += 1,
            Status::NotInScope => nis += 1,
        }
    }
    out.push_str(&format!(
        "  \"summary\": {{ \"supported\": {sup}, \"partial\": {par}, \
         \"unsupported\": {uns}, \"not_in_scope\": {nis}, \
         \"total\": {tot} }}\n",
        sup = sup,
        par = par,
        uns = uns,
        nis = nis,
        tot = MATRIX.len(),
    ));
    out.push_str("}\n");
    out
}

/// Replace characters that would break a JSON string literal.
fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

/// A pair of (domain, method, expected_status) that the matrix MUST
/// preserve. If any of these flip, `--check` exits non-zero. The
/// negative mutation control script edits one of these in-place.
const CHECK_FIXTURE: &[(&str, &str, Status)] = &[
    // Page
    ("Page", "captureScreenshot", Status::Unsupported),
    ("Page", "printToPDF", Status::Unsupported),
    // Runtime
    ("Runtime", "callFunctionOn", Status::Partial),
    ("Runtime", "getProperties", Status::Unsupported),
    // DOM
    ("DOM", "getBoxModel", Status::Unsupported),
    // Target
    ("Target", "attachToTarget", Status::Unsupported),
    // Network
    ("Network", "enable", Status::Unsupported),
    ("Network", "requestWillBeSent", Status::Unsupported),
    // Input
    ("Input", "dispatchKeyEvent", Status::Unsupported),
    ("Input", "dispatchMouseEvent", Status::Unsupported),
    ("Input", "insertText", Status::Unsupported),
    // Emulation
    ("Emulation", "setDeviceMetricsOverride", Status::Unsupported),
];

fn check() -> Result<(), String> {
    let mut failures = Vec::new();
    for &(d, m, expected) in CHECK_FIXTURE {
        match MATRIX.iter().find(|r| r.domain == d && r.method == m) {
            None => failures.push(format!("missing row {d}.{m}")),
            Some(row) if row.status != expected => failures.push(format!(
                "{d}.{m}: expected status `{}`, found `{}`",
                expected.as_str(),
                row.status.as_str()
            )),
            Some(_) => {}
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} fixture violation(s):\n  - {}",
            failures.len(),
            failures.join("\n  - ")
        ))
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let mut check_mode = false;
    let mut out_path: Option<String> = None;
    for a in args.iter().skip(1) {
        if a == "--check" {
            check_mode = true;
        } else if let Some(rest) = a.strip_prefix("--out=") {
            out_path = Some(rest.to_string());
        }
    }

    if check_mode {
        match check() {
            Ok(()) => {
                println!(
                    "PASS: {n} CHECK_FIXTURE rows preserved their expected status",
                    n = CHECK_FIXTURE.len()
                );
                ExitCode::SUCCESS
            }
            Err(msg) => {
                eprintln!("FAIL: {msg}");
                ExitCode::from(1)
            }
        }
    } else {
        let json = render_json();
        if let Some(p) = out_path {
            if let Err(e) = std::fs::write(&p, &json) {
                eprintln!("FAIL: could not write {p}: {e}");
                return ExitCode::from(2);
            }
        }
        print!("{json}");
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_fixture_passes_by_default() {
        // The matrix in source MUST satisfy CHECK_FIXTURE. If you edit
        // a row, rerun `cargo test --bin cdp_compat_matrix` and update
        // CHECK_FIXTURE if the change is intended.
        check().unwrap();
    }

    #[test]
    fn summary_counts_match_the_matrix() {
        let (mut s, mut p, mut u, mut n) = (0u32, 0u32, 0u32, 0u32);
        for r in MATRIX {
            match r.status {
                Status::Supported => s += 1,
                Status::Partial => p += 1,
                Status::Unsupported => u += 1,
                Status::NotInScope => n += 1,
            }
        }
        let json = render_json();
        assert!(
            json.contains(&format!("\"supported\": {s}")),
            "json: {json}"
        );
        assert!(json.contains(&format!("\"partial\": {p}")), "json: {json}");
        assert!(
            json.contains(&format!("\"unsupported\": {u}")),
            "json: {json}"
        );
        assert!(
            json.contains(&format!("\"not_in_scope\": {n}")),
            "json: {json}"
        );
        assert_eq!(
            s + p + u + n,
            MATRIX.len() as u32,
            "summary counts must sum to MATRIX.len()"
        );
    }

    #[test]
    fn json_output_is_well_formed_braces() {
        let json = render_json();
        let opens = json.chars().filter(|c| *c == '{').count();
        let closes = json.chars().filter(|c| *c == '}').count();
        assert_eq!(opens, closes, "unbalanced braces in rendered json");
        assert!(json.contains("\"rows\": ["));
        assert!(json.contains("  \"summary\":"));
    }
}
