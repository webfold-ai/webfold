//! Fact types the render collector fills. `RenderFacts` in the parent module holds them per page.

/// One console call or uncaught exception, in the order it happened.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConsoleEntry {
    /// `error`, `warning`, `info`, `log` or `debug`. An uncaught exception is `error`.
    pub level: String,
    /// `console.error`, `console.warn`, `console.log` for console calls, `exception` for an uncaught error.
    pub source: String,
    /// The arguments joined by spaces, or the exception's `Name: message`.
    pub text: String,
    /// The script the entry came from. The page URL for an inline script. None when unknown.
    pub url: Option<String>,
    /// Line of the entry. The runtime does not report lines for console calls, so this is always None.
    pub line: Option<u32>,
}

/// One executable `<script>` element of the document, in document order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScriptRun {
    /// Absolute URL the script was fetched from. Empty for an inline script.
    pub url: String,
    pub inline: bool,
    pub is_module: bool,
    pub is_async: bool,
    pub is_defer: bool,
    /// True when the element sits before `</head>`.
    pub in_head: bool,
    /// HTTP status of the fetch. 0 for an inline script, or when the request errored or was not made.
    pub status: u16,
    /// Length of the script text in bytes. 0 when no text was obtained.
    pub bytes: usize,
    /// The script text, kept up to 512 KB per script and 4 MB per page. None when not kept.
    pub content: Option<String>,
    /// Wall time the runtime spent evaluating this script. None when the script was not run.
    pub evaluate_ms: Option<f64>,
    /// Bytes of the script the runtime executed. Always None: the runtime keeps no function-level coverage.
    pub executed_bytes: Option<u64>,
    /// The `sourceMappingURL` the script names, from a trailing comment or a `SourceMap` response header.
    pub source_map_url: Option<String>,
    /// True for a classic script without `async` or `defer`, inline or external. Modules and deferred or async
    /// scripts do not block the parser.
    pub parser_blocking: bool,
}

/// One source map a first-party script names. At most 10 per page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceMapFact {
    pub script_url: String,
    /// Absolute URL of the map. None when the script names none.
    pub map_url: Option<String>,
    /// HTTP status of the map fetch. 0 when the request errored.
    pub status: u16,
    /// The map parsed as JSON and has `sources` and `mappings`.
    pub valid: bool,
    /// The first 200 entries of `sources`.
    pub sources: Vec<String>,
    /// Sources with no entry in `sourcesContent`, or a null one.
    pub missing_sources_content: usize,
    pub error: Option<String>,
}

/// One stretch of main-thread work during load, times relative to the start of the render.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TaskFact {
    pub start_ms: f64,
    pub duration_ms: f64,
    /// `scriptEvaluation` for a script, `parseHTML` for the document parse, `other` for lifecycle dispatch.
    pub group: &'static str,
    /// The script the work belongs to. None for the document parse and lifecycle dispatch.
    pub url: Option<String>,
    /// Always false: the runtime does not expose layout reads, so a forced reflow cannot be observed.
    pub forced_reflow: bool,
}

/// One event listener the page declared in markup. Listeners added with `addEventListener` are not listed:
/// the runtime does not expose its listener table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListenerFact {
    /// The element's tag and `#id` when it has one.
    pub selector: String,
    /// The event name without `on`.
    pub event: String,
    /// True for an `on*` attribute: attribute handlers are never passive. None when unknown.
    pub passive: Option<bool>,
    /// True when the handler's text contains `return false` or `preventDefault`. A text match, not a run.
    pub cancels_default: Option<bool>,
}

/// One request a page script made during load, as far as the runtime shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptRequestFact {
    /// Absolute URL when it resolves, otherwise the URL as written.
    pub url: String,
    /// `fetch`, `xhr`, `beacon`, `dynamic-script` or `dynamic-image`.
    pub kind: &'static str,
    /// Always None: the render engine has no network context, so no request is sent.
    pub status: Option<u16>,
}

/// One tool the page registered with `navigator.modelContext`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebMcpToolFact {
    pub name: String,
    pub description: Option<String>,
    /// The tool's input schema as JSON text. None when the page gave none.
    pub input_schema_json: Option<String>,
}

/// One `performance.mark` or `performance.measure` entry. Always empty: the runtime keeps no performance
/// timeline and `performance` cannot be wrapped without replacing the object.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UserTimingFact {
    pub name: String,
    /// `mark` or `measure`.
    pub kind: &'static str,
    pub start_ms: f64,
    pub duration_ms: f64,
}
