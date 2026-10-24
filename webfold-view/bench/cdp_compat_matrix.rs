//! `bench/cdp_compat_matrix.rs` — M3.1 CDP-surface compat matrix
//! (`PLAN.md` M3.1).
//!
//! Produces a per-CDP-method matrix comparing what `webfold-view` can
//! reach through its `webfold` dependency against the Chromium CDP method
//! list. Output: a JSON document on stdout, or to the file passed as `--out=`.
//!
//! # Two different questions, never merged
//!
//! 1. **API reachability** (this file's static [`MATRIX`], the default
//!    output). Can a host that links `webfold-view` (and therefore
//!    `webfold` at the pinned rev) do the thing the CDP method does, by
//!    calling a method on `webfold::engine::Engine`? Hand-curated and
//!    graded against the source of `webfold` at the rev pinned in
//!    `Cargo.toml` ([`PINNED_WEBFOLD_REV`]) — not against `webfold` HEAD.
//! 2. **Wire-protocol conformance** (`--against-cdp-conformance <path>`).
//!    When an unmodified CDP client (Playwright / Puppeteer / a probe)
//!    speaks to `webfold headless serve`, how did the server answer the
//!    method? Read from the JSON `webfold` generates under
//!    `docs/CDP-CONFORMANCE` (`compat/gen_matrix.mjs`); its statuses are
//!    `PASS | FAIL | NO-OP-ACKNOWLEDGED | UNSUPPORTED`.
//!
//! These answer different questions and routinely disagree: at the pinned
//! rev the wire server implements `Page.reload` and `Page.captureScreenshot`
//! (`src/cdp.rs`) although `Engine` has no method of those names, and it
//! acknowledges `Input.dispatchKeyEvent` with `{}` while `Engine` has no
//! input surface. `webfold-view` is NOT a CDP server; the wire column is
//! evidence about a sibling crate's server, shown beside — never folded
//! into — the API column. Rows are joined by `Domain.method` only to put
//! the two answers on one line; a `relation` field names the
//! disagreement and no combined "supported" verdict is ever emitted.
//!
//! `--check` mode asserts a fixed set of rows keeps its status. The
//! negative mutation control
//! `tools/webfold-view/mutants/cdp_compat_matrix_unsupported_marked_supported.sh`
//! mutates one such row to `Status::Supported` and expects this gate to flip
//! RED. With `--against-cdp-conformance`, `--check` additionally requires
//! the conformance file to parse under the documented shape (an unknown
//! status string, a duplicate method, or an empty row list is an error).
//! `tools/webfold-view/mutants/cdp_conformance_status_parse.sh` mutates the
//! status parser and expects the unit tests to flip RED.
//!
//! Status vocabulary for the API column (mirrors the three-column
//! discipline in `AGENTS.md` §3 / `TEST-PLAN.md` §PARITY):
//!
//! - `supported` — an `Engine` method performs the same operation and
//!   returns the same information, differing only in encoding (e.g. a
//!   Rust `Result<String, String>` instead of a CDP error object).
//! - `partial` — an `Engine` method covers part of the use case, or
//!   returns less information than the CDP method (e.g. text instead of a
//!   node identity).
//! - `unsupported` — no `Engine` method does this. A free function in a
//!   `webfold` module that a host could compose is mentioned in `notes` but
//!   not credited: the column grades `Engine`, because that is the
//!   engine the UT-seam (`src/l2_ut_seam.rs`) wraps.
//! - `not_in_scope` — a CDP-only convenience that does not apply to an
//!   in-process model.
//!
//! Every `impl_ref` below was re-read against `webfold` at
//! [`PINNED_WEBFOLD_REV`] (`src/engine.rs`, `src/cdp.rs`) on 2026-10-09.

#![allow(clippy::needless_raw_string_hashes)]

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::process::ExitCode;

/// The `webfold` rev every API row was graded against. Historical since the crate joined the webfold workspace:
/// webfold is now a path dependency, so the matrix tracks the checkout it is built from and no manifest pin
/// remains to compare against (a unit test checks the lockfile has no external webfold source).
const PINNED_WEBFOLD_REV: &str = "8b164d61ada2642aceac9df5d937fc8c2eb87502";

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

    /// Reachable through `Engine` in some form (full or partial).
    fn reachable(self) -> bool {
        matches!(self, Self::Supported | Self::Partial)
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
        impl_ref: "webfold::engine::Engine::goto / goto_async",
        notes: "`goto(page_id, url) -> Result<String, String>` fetches, builds \
                the DOM, runs the page scripts and returns the rendered \
                markdown, or an error string. No frameId/loaderId. `goto` \
                refuses to run inside a Tokio runtime \
                (\"use goto_async\"); an async host calls `goto_async`.",
    },
    Row {
        domain: "Page",
        method: "reload",
        status: Status::Partial,
        impl_ref: "webfold::engine::Engine::goto(page_id, page_url(page_id))",
        notes: "No `Engine::reload`, but the wire server's `Page.reload` is \
                exactly `page_url(id)` then `goto_async(id, url)` \
                (src/cdp.rs `page_reload`), both public `Engine` methods. \
                Corrected from `unsupported`; partial because the host \
                composes the two calls.",
    },
    Row {
        domain: "Page",
        method: "stopLoading",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "No in-flight-cancellation surface on `Engine` (navigation is \
                one awaited future with no cancel handle).",
    },
    Row {
        domain: "Page",
        method: "captureScreenshot",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "No `Engine` method. The pinned rev does have free functions \
                (`webfold::layout::layout_page` + \
                `webfold::render::ops_to_screenshot`, which the wire server \
                uses) that render PaintOps to PNG/JPEG, but webfold-view does \
                not call them and does not paint pixels; not credited here. \
                See the wire column for the server's behaviour.",
    },
    Row {
        domain: "Page",
        method: "printToPDF",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "No `Engine` method. `webfold::render` encodes PNG/JPEG only; \
                the wire server answers `Page.printToPDF` with an \
                unsupported error at the pinned rev (src/cdp.rs).",
    },
    Row {
        domain: "Page",
        method: "getFrameTree",
        status: Status::Partial,
        impl_ref: "webfold::engine::Engine::page_url",
        notes: "Added row. `page_url(page_id)` gives the single main-frame \
                URL; there is no frame tree (no sub-frames) on `Engine`.",
    },
    // ── Runtime ───────────────────────────────────────────────────────
    Row {
        domain: "Runtime",
        method: "evaluate",
        status: Status::Supported,
        impl_ref: "webfold::engine::Engine::evaluate / evaluate_async",
        notes: "`evaluate(page_id, js) -> Result<Value, String>`; \
                `Value` is webfold's own substrate value, not a CDP \
                RemoteObject. Same Tokio restriction as `goto` \
                (`evaluate_async` inside a runtime). Executes webfold's \
                lifted-JS evaluator, not V8.",
    },
    Row {
        domain: "Runtime",
        method: "callFunctionOn",
        status: Status::Partial,
        impl_ref: "webfold::engine::Engine::eval_arrow_async",
        notes: "Corrected impl_ref (was `evaluate` with a call expression). \
                `eval_arrow_async(page_id, src, args: Vec<Value>)` applies a \
                lifted arrow function to by-value arguments, which is what \
                the wire server's `Runtime.callFunctionOn` uses for function \
                sources. Partial: arguments are by value; there is no \
                `objectId`/`this` binding.",
    },
    Row {
        domain: "Runtime",
        method: "getProperties",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "No property-walk over a `Value`. `Value::project(key)` reads \
                one key; there is no enumeration. The wire server answers \
                `Runtime.getProperties` with an unsupported error.",
    },
    Row {
        domain: "Runtime",
        method: "addBinding",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "`Engine.syscalls` is public and `SyscallTable::register(name, \
                fn(&[String]) -> Result<String, String>)` accepts a handler, \
                but nothing at the pinned rev shows a page script reaching a \
                host-registered name (unverified), so no credit.",
    },
    // ── DOM ───────────────────────────────────────────────────────────
    Row {
        domain: "DOM",
        method: "getDocument",
        status: Status::Supported,
        impl_ref: "webfold::engine::Engine::page_document",
        notes: "`page_document(page_id) -> Option<&Document>`; `Document` is \
                the parsed tree (elements, id index) in webfold's own types, \
                not CDP `Node` objects with nodeIds.",
    },
    Row {
        domain: "DOM",
        method: "querySelector",
        status: Status::Partial,
        impl_ref: "webfold::engine::Engine::query (simple selectors) / query_all_text",
        notes: "Corrected from `supported`. `Engine::query` handles only \
                `#id`, `.class` or a bare tag name and returns TEXT, not a \
                node identity; the `.class` branch returns the node's \
                `node_value`, not its inner text. `query_all_text` uses the \
                full `css::select_all` matcher, also text only. No nodeId.",
    },
    Row {
        domain: "DOM",
        method: "querySelectorAll",
        status: Status::Partial,
        impl_ref: "webfold::engine::Engine::query_all_text / query_all_attr",
        notes: "Corrected from `supported`. Full CSS matching via \
                `css::select_all`, but returns text (`query_all_text`) or \
                one optional attribute per match (`query_all_attr`), not \
                nodes. The wire server answers `DOM.querySelectorAll` with \
                an unsupported error even though `Engine` can do the \
                underlying match.",
    },
    Row {
        domain: "DOM",
        method: "getOuterHTML",
        status: Status::Partial,
        impl_ref: "webfold::engine::Engine::page_document + Document::inner_html",
        notes: "Added row. `Document::inner_html(el_idx)` is public on the \
                value `page_document` returns; the host supplies the element \
                index (there are no CDP nodeIds).",
    },
    Row {
        domain: "DOM",
        method: "getBoxModel",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "No `Engine` method. `webfold::layout::layout_page_with_geometry` \
                (a free function) returns one `ElementRect {el_idx, x, y, w, \
                h}` per element, a bounding box rather than a CDP box model \
                (content/padding/border/margin quads); not credited.",
    },
    // ── Target ────────────────────────────────────────────────────────
    Row {
        domain: "Target",
        method: "createTarget",
        status: Status::Partial,
        impl_ref: "webfold::engine::Engine::new_page",
        notes: "`new_page(url) -> u64` returns a page id and does NOT \
                navigate (call `goto` after). Not a CDP targetId.",
    },
    Row {
        domain: "Target",
        method: "closeTarget",
        status: Status::Supported,
        impl_ref: "webfold::engine::Engine::close_page",
        notes: "`close_page(page_id)` removes the page and its substrate. \
                Returns nothing, so closing an unknown id is silent.",
    },
    Row {
        domain: "Target",
        method: "attachToTarget",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "`Engine` has page ids but no attach/session concept. \
                Session multiplexing exists only in the wire server \
                (src/cdp.rs `target_attach`).",
    },
    // ── Network ───────────────────────────────────────────────────────
    Row {
        domain: "Network",
        method: "enable",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "No network event stream on `Engine`. The fetch path is \
                `webfold::headless::fetch_with_stealth_meta_async`, which \
                `goto_async` calls internally. `page_status` / \
                `page_headers` expose only the last document response.",
    },
    Row {
        domain: "Network",
        method: "requestWillBeSent",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "This is a CDP event, not a method: no event stream on \
                `Engine`. Same as Network.enable.",
    },
    Row {
        domain: "Network",
        method: "getCookies",
        status: Status::Partial,
        impl_ref: "webfold::engine::Engine::page_cookies",
        notes: "Added row. `page_cookies(page_id)` returns (name, value) \
                pairs accumulated through `document.cookie` activity while \
                the page ran, not a full cookie jar with attributes.",
    },
    Row {
        domain: "Network",
        method: "setBlockedURLs",
        status: Status::Partial,
        impl_ref: "webfold::engine::Engine::block_origin",
        notes: "Added row. `block_origin(origin)` blocks whole origins in \
                the syscall table; CDP takes URL patterns.",
    },
    // ── Input ─────────────────────────────────────────────────────────
    Row {
        domain: "Input",
        method: "dispatchKeyEvent",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "No input-injection method on `Engine`. Script-level \
                `el.dispatchEvent(..)` / `el.click()` run through \
                `evaluate` and produce synthetic DOM events, which is \
                not key input.",
    },
    Row {
        domain: "Input",
        method: "dispatchMouseEvent",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "No mouse-injection method on `Engine` (script-level \
                `el.click()` is a synthetic click, not pointer input).",
    },
    Row {
        domain: "Input",
        method: "insertText",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "No text-insertion method on `Engine`.",
    },
    // ── Emulation ─────────────────────────────────────────────────────
    Row {
        domain: "Emulation",
        method: "setDeviceMetricsOverride",
        status: Status::Unsupported,
        impl_ref: "",
        notes: "No viewport setting on `Engine`; `layout_page` takes a \
                viewport width as a free-function argument.",
    },
    Row {
        domain: "Emulation",
        method: "setUserAgentOverride",
        status: Status::Partial,
        impl_ref: "webfold::engine::Engine::with_stealth",
        notes: "`Engine::with_stealth(StealthConfig)` is a builder applied \
                before `new_page` (pages clone the config at creation), not \
                a per-request override. Configuration only: webfold-view \
                makes no stealth-efficacy claim (CLAIMS.md 2.1).",
    },
];

fn render_json() -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str("  \"schema_version\": \"1.0.0\",\n");
    out.push_str("  \"tool\": \"bench/cdp_compat_matrix.rs\",\n");
    out.push_str("  \"baseline\": \"Chromium CDP (per PLAN.md M3.1 Arc Block REFERENCE)\",\n");
    out.push_str(&format!(
        "  \"graded_against\": \"webfold@{PINNED_WEBFOLD_REV} (Engine API reachability)\",\n"
    ));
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

// ───────────────────────────────────────────────────────────────────────
// Wire-protocol conformance column (`--against-cdp-conformance`)
// ───────────────────────────────────────────────────────────────────────

/// A wire-protocol result for one CDP method, as classified by webfold's
/// `compat/gen_matrix.mjs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WireStatus {
    Pass,
    Fail,
    NoOpAcknowledged,
    Unsupported,
}

impl WireStatus {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "PASS" => Some(Self::Pass),
            "FAIL" => Some(Self::Fail),
            "NO-OP-ACKNOWLEDGED" => Some(Self::NoOpAcknowledged),
            "UNSUPPORTED" => Some(Self::Unsupported),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::NoOpAcknowledged => "NO-OP-ACKNOWLEDGED",
            Self::Unsupported => "UNSUPPORTED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WireRow {
    /// Fully qualified, e.g. `Page.navigate`.
    method: String,
    status: WireStatus,
    notes: String,
}

/// Parse the generated conformance JSON. Accepted shapes: a top-level array
/// of rows, or an object with a `rows` array (what `gen_matrix.mjs` writes).
/// Each row: `{method, status, notes}`; `note` is accepted for `notes`
/// because the generator spells it that way; other keys are ignored.
/// Errors (never a silent skip) on: invalid JSON, no rows, a row missing
/// `method`/`status`, an unknown status string, or a duplicate method.
fn parse_conformance(raw: &str) -> Result<Vec<WireRow>, String> {
    let v: Value = serde_json::from_str(raw).map_err(|e| format!("invalid JSON: {e}"))?;
    let rows = match &v {
        Value::Array(a) => a,
        Value::Object(o) => o
            .get("rows")
            .and_then(Value::as_array)
            .ok_or("object has no `rows` array")?,
        _ => return Err("top level must be an array or an object with `rows`".into()),
    };
    if rows.is_empty() {
        return Err("no rows".into());
    }
    let mut out: Vec<WireRow> = Vec::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        let method = r
            .get("method")
            .and_then(Value::as_str)
            .filter(|m| !m.is_empty())
            .ok_or_else(|| format!("row {i}: missing string `method`"))?;
        let status_raw = r
            .get("status")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("row {i} ({method}): missing string `status`"))?;
        let status = WireStatus::parse(status_raw).ok_or_else(|| {
            format!(
                "row {i} ({method}): unknown status `{status_raw}` \
                 (expected PASS|FAIL|NO-OP-ACKNOWLEDGED|UNSUPPORTED)"
            )
        })?;
        let notes = r
            .get("notes")
            .or_else(|| r.get("note"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if out.iter().any(|w| w.method == method) {
            return Err(format!("row {i}: duplicate method `{method}`"));
        }
        out.push(WireRow {
            method: method.to_string(),
            status,
            notes,
        });
    }
    Ok(out)
}

/// How the two columns relate for one method. Descriptive only: this is
/// not a combined verdict and nothing downstream treats it as one.
fn relation(api: Status, wire: Option<WireStatus>) -> &'static str {
    match wire {
        None => "wire_not_exercised",
        Some(WireStatus::Pass) if api.reachable() => "both",
        Some(WireStatus::Pass) => "wire_only",
        Some(_) if api.reachable() => "api_only",
        Some(_) => "neither",
    }
}

/// Build the side-by-side document. API rows come first in `MATRIX` order;
/// wire rows with no matching API row are listed under `wire_only_methods`.
fn side_by_side(wire: &[WireRow], source: &str) -> Value {
    let by_method: BTreeMap<&str, &WireRow> = wire.iter().map(|w| (w.method.as_str(), w)).collect();
    let mut rel_tally: BTreeMap<&str, u32> = BTreeMap::new();
    let mut wire_tally: BTreeMap<&str, u32> = BTreeMap::new();
    let mut matched: Vec<String> = Vec::new();

    let rows: Vec<Value> = MATRIX
        .iter()
        .map(|r| {
            let key = format!("{}.{}", r.domain, r.method);
            let w = by_method.get(key.as_str()).copied();
            if w.is_some() {
                matched.push(key.clone());
            }
            let rel = relation(r.status, w.map(|w| w.status));
            *rel_tally.entry(rel).or_insert(0) += 1;
            *wire_tally
                .entry(w.map_or("not_exercised", |w| w.status.as_str()))
                .or_insert(0) += 1;
            json!({
                "cdp_method": key,
                "api_reachability": {
                    "status": r.status.as_str(),
                    "impl": r.impl_ref,
                    "notes": r.notes,
                },
                "wire_protocol": match w {
                    Some(w) => json!({"status": w.status.as_str(), "notes": w.notes}),
                    None => json!({"status": "not_exercised", "notes": ""}),
                },
                "relation": rel,
            })
        })
        .collect();

    let wire_only_methods: Vec<Value> = wire
        .iter()
        .filter(|w| !matched.contains(&w.method))
        .map(|w| json!({"cdp_method": w.method, "status": w.status.as_str(), "notes": w.notes}))
        .collect();

    json!({
        "schema_version": "2.0.0",
        "tool": "bench/cdp_compat_matrix.rs --against-cdp-conformance",
        "columns": {
            "api_reachability": format!(
                "hand-graded: can a host call a webfold::engine::Engine method for this? \
                 (webfold@{PINNED_WEBFOLD_REV})"
            ),
            "wire_protocol": format!(
                "how `webfold headless serve` answered an unmodified CDP client; read from {source}"
            ),
        },
        "caveat": "The columns answer different questions and are not combined. \
                   webfold-view is not a CDP server; the wire column describes webfold's server.",
        "rows": rows,
        "wire_only_methods": wire_only_methods,
        "summary": {
            "api_rows": MATRIX.len(),
            "wire_rows": wire.len(),
            "wire_status": wire_tally,
            "relation": rel_tally,
        },
    })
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

/// Value of `--against-cdp-conformance <path>` or `--against-cdp-conformance=<path>`.
/// `Err` when the flag is present without a path.
fn conformance_arg(args: &[String]) -> Result<Option<String>, String> {
    for (i, a) in args.iter().enumerate() {
        if let Some(rest) = a.strip_prefix("--against-cdp-conformance=") {
            return Ok(Some(rest.to_string()));
        }
        if a == "--against-cdp-conformance" {
            return match args.get(i + 1) {
                Some(p) if !p.starts_with("--") => Ok(Some(p.clone())),
                _ => Err("--against-cdp-conformance needs a path".to_string()),
            };
        }
    }
    Ok(None)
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
    let conformance_path = match conformance_arg(&args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("FAIL: {e}");
            return ExitCode::from(2);
        }
    };

    // Load the wire column first so a bad file fails both modes loudly.
    let wire = match &conformance_path {
        None => None,
        Some(p) => {
            let raw = match std::fs::read_to_string(p) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("FAIL: cannot read conformance file {p}: {e}");
                    return ExitCode::from(2);
                }
            };
            match parse_conformance(&raw) {
                Ok(rows) => Some(rows),
                Err(e) => {
                    eprintln!("FAIL: conformance file {p}: {e}");
                    return ExitCode::from(2);
                }
            }
        }
    };

    if check_mode {
        match check() {
            Ok(()) => {
                println!(
                    "PASS: {n} CHECK_FIXTURE rows preserved their expected status",
                    n = CHECK_FIXTURE.len()
                );
                if let (Some(rows), Some(p)) = (&wire, &conformance_path) {
                    println!("PASS: conformance file {p} parsed ({} rows)", rows.len());
                }
                ExitCode::SUCCESS
            }
            Err(msg) => {
                eprintln!("FAIL: {msg}");
                ExitCode::from(1)
            }
        }
    } else {
        let json = match (&wire, &conformance_path) {
            (Some(rows), Some(p)) => {
                let mut s = serde_json::to_string_pretty(&side_by_side(rows, p))
                    .unwrap_or_else(|e| format!("{{\"error\": \"{e}\"}}"));
                s.push('\n');
                s
            }
            _ => render_json(),
        };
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

    /// Synthetic fixture written to the documented shape; NOT a measurement.
    const SAMPLE: &str = include_str!("testdata/cdp-conformance.sample.json");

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

    #[test]
    fn json_output_parses_as_json() {
        let v: Value = serde_json::from_str(&render_json()).expect("api matrix must be valid JSON");
        assert_eq!(v["rows"].as_array().unwrap().len(), MATRIX.len());
    }

    #[test]
    fn webfold_is_a_workspace_path_dependency() {
        let manifest = include_str!("../Cargo.toml");
        assert!(
            manifest.contains("webfold = { path = \"..\""),
            "webfold-view must depend on the workspace's own webfold by path, not a git rev; \
             re-grade MATRIX (graded against {PINNED_WEBFOLD_REV}) when the Engine API changes"
        );
    }

    #[test]
    fn rows_are_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for r in MATRIX {
            assert!(
                seen.insert((r.domain, r.method)),
                "duplicate row {}.{}",
                r.domain,
                r.method
            );
        }
    }

    #[test]
    fn every_reachable_row_cites_an_impl_and_every_unreachable_row_does_not() {
        for r in MATRIX {
            if r.status.reachable() {
                assert!(
                    r.impl_ref.starts_with("webfold::"),
                    "{}.{} is {} but has no webfold:: impl_ref",
                    r.domain,
                    r.method,
                    r.status.as_str()
                );
            } else {
                assert!(
                    r.impl_ref.is_empty(),
                    "{}.{} is {} but names an impl_ref",
                    r.domain,
                    r.method,
                    r.status.as_str()
                );
            }
        }
    }

    // ── conformance parser ────────────────────────────────────────────

    #[test]
    fn sample_fixture_parses_with_all_four_statuses() {
        let rows = parse_conformance(SAMPLE).unwrap();
        let status_of = |m: &str| rows.iter().find(|r| r.method == m).map(|r| r.status);
        assert_eq!(status_of("Page.navigate"), Some(WireStatus::Pass));
        assert_eq!(status_of("Page.printToPDF"), Some(WireStatus::Unsupported));
        assert_eq!(
            status_of("Input.dispatchKeyEvent"),
            Some(WireStatus::NoOpAcknowledged)
        );
        assert_eq!(
            status_of("DOM.querySelectorAll"),
            Some(WireStatus::Unsupported)
        );
        assert_eq!(status_of("Runtime.callFunctionOn"), Some(WireStatus::Fail));
    }

    #[test]
    fn status_strings_round_trip_and_unknown_is_rejected() {
        for s in ["PASS", "FAIL", "NO-OP-ACKNOWLEDGED", "UNSUPPORTED"] {
            assert_eq!(WireStatus::parse(s).unwrap().as_str(), s);
        }
        assert_eq!(WireStatus::parse("pass"), None);
        assert_eq!(WireStatus::parse("OK"), None);
        let err = parse_conformance(r#"[{"method":"Page.navigate","status":"OK"}]"#).unwrap_err();
        assert!(err.contains("unknown status `OK`"), "{err}");
    }

    #[test]
    fn parser_accepts_bare_array_and_note_spelling() {
        let rows = parse_conformance(r#"[{"method":"A.b","status":"PASS","note":"n1"}]"#).unwrap();
        assert_eq!(rows[0].notes, "n1");
        let rows = parse_conformance(r#"{"rows":[{"method":"A.b","status":"FAIL","notes":"n2"}]}"#)
            .unwrap();
        assert_eq!(rows[0].notes, "n2");
        assert_eq!(rows[0].status, WireStatus::Fail);
    }

    #[test]
    fn parser_rejects_malformed_inputs_instead_of_skipping() {
        for bad in [
            "not json",
            "{}",
            "[]",
            r#"{"rows":[]}"#,
            r#"[{"status":"PASS"}]"#,
            r#"[{"method":"","status":"PASS"}]"#,
            r#"[{"method":"A.b"}]"#,
            r#"[{"method":"A.b","status":7}]"#,
            r#"[{"method":"A.b","status":"PASS"},{"method":"A.b","status":"FAIL"}]"#,
            "42",
        ] {
            assert!(parse_conformance(bad).is_err(), "should reject: {bad}");
        }
    }

    #[test]
    fn relation_never_collapses_to_one_verdict() {
        assert_eq!(relation(Status::Supported, Some(WireStatus::Pass)), "both");
        assert_eq!(relation(Status::Partial, Some(WireStatus::Pass)), "both");
        assert_eq!(
            relation(Status::Unsupported, Some(WireStatus::Pass)),
            "wire_only"
        );
        assert_eq!(
            relation(Status::Supported, Some(WireStatus::Unsupported)),
            "api_only"
        );
        assert_eq!(
            relation(Status::Unsupported, Some(WireStatus::NoOpAcknowledged)),
            "neither"
        );
        assert_eq!(relation(Status::Supported, None), "wire_not_exercised");
    }

    #[test]
    fn side_by_side_keeps_columns_separate_and_flags_the_disagreements() {
        let wire = parse_conformance(SAMPLE).unwrap();
        let v = side_by_side(&wire, "sample");
        let rows = v["rows"].as_array().unwrap();
        assert_eq!(rows.len(), MATRIX.len());
        let find = |m: &str| rows.iter().find(|r| r["cdp_method"] == m).unwrap();

        // Wire server answers PASS, Engine has no method: the two columns disagree, visibly.
        let shot = find("Page.captureScreenshot");
        assert_eq!(shot["api_reachability"]["status"], "unsupported");
        assert_eq!(shot["wire_protocol"]["status"], "PASS");
        assert_eq!(shot["relation"], "wire_only");

        // Wire server acknowledges with {}: not a pass, and the API column is unchanged.
        let key = find("Input.dispatchKeyEvent");
        assert_eq!(key["api_reachability"]["status"], "unsupported");
        assert_eq!(key["wire_protocol"]["status"], "NO-OP-ACKNOWLEDGED");
        assert_eq!(key["relation"], "neither");

        // Engine can do (part of) it, wire server cannot.
        let qsa = find("DOM.querySelectorAll");
        assert_eq!(qsa["api_reachability"]["status"], "partial");
        assert_eq!(qsa["wire_protocol"]["status"], "UNSUPPORTED");
        assert_eq!(qsa["relation"], "api_only");
        let cfo = find("Runtime.callFunctionOn");
        assert_eq!(cfo["wire_protocol"]["status"], "FAIL");
        assert_eq!(cfo["relation"], "api_only");

        // A method the wire run never exercised stays visible as such.
        let gp = find("Runtime.getProperties");
        assert_eq!(gp["wire_protocol"]["status"], "not_exercised");
        assert_eq!(gp["relation"], "wire_not_exercised");

        // No row carries a merged verdict field.
        for r in rows {
            assert!(r.get("status").is_none(), "merged verdict leaked: {r}");
        }

        // Wire methods with no API row are listed, not dropped.
        let extra = v["wire_only_methods"].as_array().unwrap();
        assert!(extra
            .iter()
            .any(|e| e["cdp_method"] == "Browser.getVersion"));
    }

    #[test]
    fn conformance_arg_forms() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(conformance_arg(&a(&["x", "--check"])), Ok(None));
        assert_eq!(
            conformance_arg(&a(&["x", "--against-cdp-conformance", "p.json"])),
            Ok(Some("p.json".into()))
        );
        assert_eq!(
            conformance_arg(&a(&["x", "--against-cdp-conformance=p.json"])),
            Ok(Some("p.json".into()))
        );
        assert!(conformance_arg(&a(&["x", "--against-cdp-conformance"])).is_err());
        assert!(conformance_arg(&a(&["x", "--against-cdp-conformance", "--check"])).is_err());
    }
}
