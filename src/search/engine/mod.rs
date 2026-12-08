//! The engine registry: the set of search services webfold's meta search can
//! call, and the rules that govern calling them.
//!
//! What it is: a table of engines, each with the tab it belongs to, the index
//! families it speaks for, what it can do (pagination, locale, safe search,
//! time range, timeouts, weights, proxies, retries, tokens, results per page),
//! and whether it is enabled by default. The registry resolves that table
//! against the operator's configuration, hands back the enabled subset, and
//! owns the per-engine runtime state.
//!
//! What it guarantees: an engine that is disabled is never called and never
//! appears in an engine report; an engine that needs a credential is disabled
//! until one is configured; an engine whose last answers were refused is
//! skipped until its cooldown expires, so one blocked engine cannot set the
//! latency of the whole search; and every request carries the engine's own
//! timeout rather than the caller's.
//!
//! What it deliberately does not do: it does not rank. Ranking is the
//! agreement-weighted consensus in [`crate::search::consensus`], and it sees
//! the registry's answers, not the registry's internals. It does not fetch:
//! the transport is the caller's. It does not hold a credential: a token is
//! named by the engine and read from the environment by the caller.
//!
//! The scope of the table, and the order it is built in, is fixed in
//! `docs/dag/planning/search-engine-scope.md`.

pub mod code;
pub mod general;
pub mod images;
pub mod migrated;
pub mod news;
pub mod registry;
pub mod tier2;

use std::collections::BTreeMap;

use crate::serp::{SerpKind, SerpRow};

/// The tab an engine belongs to. The tab is what a query plan selects: a code
/// question wants the code tab, an image query the image tab, and a general
/// question the general tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EngineTab {
    General,
    News,
    Code,
    Images,
    Videos,
    Maps,
    Music,
    Science,
    Files,
    Social,
}

impl EngineTab {
    /// The tab's name as it appears in configuration and in reports.
    pub fn name(self) -> &'static str {
        match self {
            EngineTab::General => "general",
            EngineTab::News => "news",
            EngineTab::Code => "code",
            EngineTab::Images => "images",
            EngineTab::Videos => "videos",
            EngineTab::Maps => "maps",
            EngineTab::Music => "music",
            EngineTab::Science => "science",
            EngineTab::Files => "files",
            EngineTab::Social => "social",
        }
    }

    /// Every tab, in the order the scope document builds them.
    pub fn all() -> &'static [EngineTab] {
        &[
            EngineTab::General,
            EngineTab::News,
            EngineTab::Code,
            EngineTab::Images,
            EngineTab::Videos,
            EngineTab::Maps,
            EngineTab::Music,
            EngineTab::Science,
            EngineTab::Files,
            EngineTab::Social,
        ]
    }
}

/// What an engine can do, declared rather than discovered.
///
/// A capability an engine does not have is never asked for, so the caller does
/// not build a parameter the engine will ignore, and an engine that needs a
/// credential says so instead of failing at request time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Capabilities {
    /// The engine takes an offset or a page number.
    pub pagination: bool,
    /// The engine takes a locale.
    pub locale: bool,
    /// The engine honours a safe-search setting.
    pub safe_search: bool,
    /// The engine takes a date range.
    pub time_range: bool,
    /// How many results the engine returns per request.
    pub results_per_page: u16,
    /// The engine's own request timeout, in milliseconds.
    pub timeout_ms: u16,
    /// The engine's weight in the agreement-weighted ranking.
    pub weight: f64,
    /// The engine can be reached through a proxy.
    pub proxy: bool,
    /// How many times a transport failure is retried.
    pub retries: u8,
    /// The engine needs a credential to be called at all.
    pub token_required: bool,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            pagination: false,
            locale: false,
            safe_search: false,
            time_range: false,
            results_per_page: 10,
            timeout_ms: 15_000,
            weight: 1.0,
            proxy: false,
            retries: 1,
            token_required: false,
        }
    }
}

/// How an engine is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineShape {
    /// An HTML results page, parsed by the SERP normaliser.
    Serp,
    /// A JSON or Atom document with a documented shape.
    Json,
}

/// Where an engine's results come from in its own document.
///
/// The shape describes the document. For an engine whose parser is bound (see
/// [`EngineParser`]), the bound parser is the authority and the shape is the
/// document's shape; for an engine that is not bound yet, the shape is what
/// the generic JSON reader is pointed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonShape {
    /// `items[].{url,title,snippet}`.
    Items,
    /// `results[].{url,title,snippet}`.
    Results,
    /// `hits[].{url,title,snippet}`.
    Hits,
    /// A Wikipedia-style `query.pages` map.
    WikiPages,
    /// A MediaWiki `query.search[]` array: `title` and `snippet` per hit.
    SearchResults,
    /// A Crossref-style `message.items[]` array.
    MessageItems,
    /// An Atom feed: one `entry` per result, `link` and `title` and `summary`.
    Atom,
    /// `response.docs[].{url,title,snippet}`.
    Docs,
}

/// The parser an engine's answers go through.
///
/// An engine that has one is a migrated engine: the parser is part of the
/// engine's entry, so the caller asks the registry for the engine and gets
/// the parser with it. An engine that has none is a scope entry: it has a
/// request and a capability declaration, but no parser of its own yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineParser {
    /// An HTML results page, read with this page shape.
    Serp(SerpKind),
    /// A JSON or Atom document, read by the API layer's engine parser.
    Api,
}

impl EngineParser {
    /// The parser's name, as the registry and the reports write it.
    pub fn name(self) -> &'static str {
        match self {
            EngineParser::Serp(k) => k.name(),
            EngineParser::Api => "api",
        }
    }
}

/// One engine in the registry.
#[derive(Debug, Clone)]
pub struct EngineSpec {
    /// The engine's name, as it appears in configuration and in reports.
    pub name: &'static str,
    /// The tab it belongs to.
    pub tab: EngineTab,
    /// The index families it speaks for. Two engines of one family are one
    /// opinion, so the consensus counts families, not vendors.
    pub families: &'static [&'static str],
    /// The shape of its answers.
    pub shape: EngineShape,
    /// For a JSON engine, where its results are in the document.
    pub json_shape: Option<JsonShape>,
    /// What it can do.
    pub capabilities: Capabilities,
    /// Whether it runs when the operator has not said otherwise.
    pub enabled_by_default: bool,
    /// The build tier: 1 is built first, 2 after.
    pub tier: u8,
    /// Where the request goes.
    pub url: UrlTemplate,
    /// The parser this engine's answers go through, when it has one.
    pub parser: Option<EngineParser>,
}

impl EngineSpec {
    /// An HTML results-page engine.
    pub fn serp(
        name: &'static str,
        tab: EngineTab,
        families: &'static [&'static str],
        url: UrlTemplate,
        capabilities: Capabilities,
    ) -> Self {
        Self {
            name,
            tab,
            families,
            shape: EngineShape::Serp,
            json_shape: None,
            capabilities,
            enabled_by_default: true,
            tier: 1,
            url,
            parser: None,
        }
    }

    /// A JSON or Atom engine.
    pub fn json(
        name: &'static str,
        tab: EngineTab,
        families: &'static [&'static str],
        url: UrlTemplate,
        json_shape: JsonShape,
        capabilities: Capabilities,
    ) -> Self {
        Self {
            name,
            tab,
            families,
            shape: EngineShape::Json,
            json_shape: Some(json_shape),
            capabilities,
            enabled_by_default: true,
            tier: 1,
            url,
            parser: None,
        }
    }

    /// Bind a parser to this engine: the engine's answers are read this way.
    pub fn with_parser(mut self, parser: EngineParser) -> Self {
        self.parser = Some(parser);
        self
    }

    /// The engine's index family, the one the consensus counts it under.
    pub fn family(&self) -> &'static str {
        self.families.first().copied().unwrap_or("web")
    }

    /// The request URL for a query: the engine's own template.
    pub fn request_url(&self, query: &str) -> String {
        self.url.build(query)
    }

    /// Read one answer with this engine's parser.
    ///
    /// `base_url` is the URL the answer came from; the SERP layer resolves
    /// relative links against it. A JSON or Atom engine does not need it.
    pub fn parse(
        &self,
        status: u16,
        body: &str,
        base_url: &str,
    ) -> Result<crate::serp::SerpResponse, String> {
        match self.parser {
            Some(EngineParser::Serp(kind)) => {
                crate::serp::normalize_kind(kind, self.name, body, base_url)
            }
            Some(EngineParser::Api) => {
                Ok(crate::search::api::normalize_api(self.name, status, body))
            }
            None => Err(format!("engine {} has no parser", self.name)),
        }
    }
}

/// An engine's runtime state: when it was last refused, and until when.
///
/// A search engine that answers with a captcha does not stop answering with a
/// captcha for the rest of the session. The registry remembers that and skips
/// the engine until its cooldown expires, so a blocked engine cannot set the
/// latency of every search that follows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineState {
    /// When the engine last refused, in milliseconds since the epoch.
    pub last_refusal_ms: u64,
    /// How many refusals in a row the engine has served.
    pub consecutive_refusals: u16,
}

/// How long a refused engine is skipped for.
pub const REFUSAL_COOLDOWN_MS: u64 = 120_000;

/// How many refusals in a row take an engine out of the rotation.
pub const REFUSAL_THRESHOLD: u16 = 2;

impl EngineState {
    /// The state of an engine that has not refused.
    pub fn fresh() -> Self {
        Self {
            last_refusal_ms: 0,
            consecutive_refusals: 0,
        }
    }

    /// Whether the engine is currently being skipped.
    pub fn is_cooling_down(&self, now_ms: u64) -> bool {
        self.consecutive_refusals >= REFUSAL_THRESHOLD
            && now_ms.saturating_sub(self.last_refusal_ms) < REFUSAL_COOLDOWN_MS
    }

    /// Record a refusal.
    pub fn record_refusal(&mut self, now_ms: u64) {
        self.last_refusal_ms = now_ms;
        self.consecutive_refusals = self.consecutive_refusals.saturating_add(1);
    }

    /// Record a success: the engine is back in the rotation.
    pub fn record_success(&mut self) {
        self.consecutive_refusals = 0;
    }
}

/// The operator's overrides for one engine.
#[derive(Debug, Clone, Default)]
pub struct EngineConfig {
    /// `None` means the registry's default is used.
    pub enabled: Option<bool>,
    /// `None` means the engine's own default weight is used.
    pub weight: Option<f64>,
    /// `None` means the engine's own default timeout is used.
    pub timeout_ms: Option<u16>,
    /// `None` means the engine's own default retry count is used.
    pub retries: Option<u8>,
}

/// The resolved registry: the engines, their configuration and their state.
#[derive(Debug, Clone)]
pub struct EngineRegistry {
    engines: Vec<EngineSpec>,
    config: BTreeMap<String, EngineConfig>,
    state: BTreeMap<String, EngineState>,
}

impl EngineRegistry {
    /// A registry over the given engines, with no configuration yet.
    pub fn new(engines: Vec<EngineSpec>) -> Self {
        let state = engines
            .iter()
            .map(|e| (e.name.to_string(), EngineState::fresh()))
            .collect();
        Self {
            engines,
            config: BTreeMap::new(),
            state,
        }
    }

    /// Every engine in the registry, in table order.
    pub fn engines(&self) -> &[EngineSpec] {
        &self.engines
    }

    /// One engine by name.
    pub fn get(&self, name: &str) -> Option<&EngineSpec> {
        self.engines
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
    }

    /// One engine by name, resolving the aliases webfold accepts.
    ///
    /// The registry holds one name per engine. The aliases the CLI has always
    /// accepted resolve to it here, so an alias does not become a second
    /// engine with a second parser.
    pub fn resolve(&self, name: &str) -> Option<&EngineSpec> {
        if let Some(spec) = self.get(name) {
            return Some(spec);
        }
        match name.to_ascii_lowercase().as_str() {
            "ddg" => self.get("duckduckgo"),
            _ => None,
        }
    }

    /// The engines that have a parser of their own, in table order.
    pub fn migrated(&self) -> Vec<&EngineSpec> {
        self.engines.iter().filter(|e| e.parser.is_some()).collect()
    }

    /// Apply the operator's overrides.
    pub fn set_config(&mut self, name: &str, config: EngineConfig) {
        self.config.insert(name.to_ascii_lowercase(), config);
    }

    /// The effective configuration of one engine: the registry's defaults with
    /// the operator's overrides applied.
    pub fn effective(&self, spec: &EngineSpec) -> (bool, f64, u16, u8) {
        let config = self.config.get(&spec.name.to_ascii_lowercase());
        let enabled = config
            .and_then(|c| c.enabled)
            .unwrap_or(spec.enabled_by_default);
        let weight = config
            .and_then(|c| c.weight)
            .unwrap_or(spec.capabilities.weight);
        let timeout = config
            .and_then(|c| c.timeout_ms)
            .unwrap_or(spec.capabilities.timeout_ms);
        let retries = config
            .and_then(|c| c.retries)
            .unwrap_or(spec.capabilities.retries);
        (enabled, weight, timeout, retries)
    }

    /// The engines that should run for a tab, in table order.
    pub fn enabled_for_tab(&self, tab: EngineTab) -> Vec<&EngineSpec> {
        self.engines
            .iter()
            .filter(|e| e.tab == tab)
            .filter(|e| self.effective(e).0)
            .collect()
    }

    /// The engines that should run, in table order.
    pub fn enabled(&self) -> Vec<&EngineSpec> {
        self.engines
            .iter()
            .filter(|e| self.effective(e).0)
            .collect()
    }

    /// The engines whose names the caller asked for, in table order.
    pub fn select(&self, names: &[String]) -> Vec<&EngineSpec> {
        self.engines
            .iter()
            .filter(|e| names.iter().any(|n| n.eq_ignore_ascii_case(e.name)))
            .filter(|e| self.effective(e).0)
            .collect()
    }

    /// The engine's runtime state.
    pub fn state(&self, name: &str) -> EngineState {
        self.state
            .get(&name.to_ascii_lowercase())
            .copied()
            .unwrap_or_else(EngineState::fresh)
    }

    /// Whether the engine is currently being skipped after refusing.
    pub fn is_cooling_down(&self, name: &str, now_ms: u64) -> bool {
        self.state(name).is_cooling_down(now_ms)
    }

    /// Record that an engine refused.
    pub fn record_refusal(&mut self, name: &str, now_ms: u64) {
        if let Some(state) = self.state.get_mut(&name.to_ascii_lowercase()) {
            state.record_refusal(now_ms);
        }
    }

    /// Record that an engine answered.
    pub fn record_success(&mut self, name: &str) {
        if let Some(state) = self.state.get_mut(&name.to_ascii_lowercase()) {
            state.record_success();
        }
    }

    /// The engine's family, which is what the consensus counts.
    pub fn family_of(&self, name: &str) -> &'static str {
        self.get(name).map(|e| e.family()).unwrap_or("web")
    }
}

/// A URL template: a literal prefix, a `{q}` placeholder and a literal
/// suffix. The query is percent-encoded before it is substituted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UrlTemplate {
    /// The part before the query.
    pub prefix: &'static str,
    /// The part after the query.
    pub suffix: &'static str,
}

impl UrlTemplate {
    /// A template with nothing after the query.
    pub fn new(prefix: &'static str) -> Self {
        Self { prefix, suffix: "" }
    }

    /// A template with a suffix after the query.
    pub fn with(prefix: &'static str, suffix: &'static str) -> Self {
        Self { prefix, suffix }
    }

    /// The URL for a query.
    pub fn build(&self, query: &str) -> String {
        format!("{}{}{}", self.prefix, percent_encode(query), self.suffix)
    }
}

/// Percent-encode a query for a URL query string.
///
/// A space becomes `+`, and everything that is not a letter, a digit, or one
/// of `-_.~` is escaped. This is the same encoding the SERP layer already uses
/// for its own request URLs.
pub fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Read a value out of a JSON document by a dotted path.
///
/// `items[].url` reads `url` out of every element of the `items` array;
/// `response.docs[0].title` reads one element. A path that does not resolve
/// yields nothing rather than an error, because a third-party document
/// changing shape is a normal event and not a reason to fail the search.
pub fn json_path<'a>(value: &'a serde_json::Value, path: &str) -> Vec<&'a serde_json::Value> {
    let mut current: Vec<&serde_json::Value> = vec![value];
    for segment in path.split('.') {
        if segment.is_empty() {
            continue;
        }
        let (name, index) = if let Some(rest) = segment.strip_suffix("[]") {
            (rest, None)
        } else if let Some((name, idx)) = segment.split_once('[') {
            let idx = idx.trim_end_matches(']').parse::<usize>().ok();
            (name, idx)
        } else {
            (segment, None)
        };
        let mut next: Vec<&serde_json::Value> = Vec::new();
        for item in current {
            let child = if name.is_empty() {
                Some(item)
            } else {
                item.get(name)
            };
            let Some(child) = child else { continue };
            match index {
                Some(i) => {
                    if let Some(element) = child.get(i) {
                        next.push(element);
                    }
                }
                None => match child {
                    serde_json::Value::Array(items) => next.extend(items.iter()),
                    other => next.push(other),
                },
            }
        }
        current = next;
        if current.is_empty() {
            return current;
        }
    }
    current
}

/// Read a string out of a JSON document by a dotted path.
pub fn json_string(value: &serde_json::Value, path: &str) -> Option<String> {
    json_path(value, path)
        .first()
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

/// Read a list of strings out of a JSON document by a dotted path.
pub fn json_strings(value: &serde_json::Value, path: &str) -> Vec<String> {
    json_path(value, path)
        .into_iter()
        .filter_map(|v| v.as_str().map(|s| s.to_string()))
        .collect()
}

/// Strip the markup out of a text field and collapse its whitespace.
///
/// This is the normalisation the API layer applies to the snippets it reads,
/// kept here so the generic JSON reader and the bound API parser agree on
/// what a snippet is.
pub fn strip_markup(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut in_tag = false;
    for c in value.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The rows of a JSON engine's document, in the engine's own shape.
pub fn parse_json(shape: JsonShape, document: &serde_json::Value) -> Vec<SerpRow> {
    let mut rows = Vec::new();
    let mut push = |url: String, title: String, snippet: String| {
        if url.is_empty() {
            return;
        }
        let rank = rows.len() + 1;
        rows.push(SerpRow {
            rank,
            absolute_rank: rank,
            url,
            title,
            snippet,
            ad: false,
        });
    };
    match shape {
        JsonShape::Items | JsonShape::Results | JsonShape::Hits | JsonShape::Docs => {
            for (i, item) in json_path(document, "items")
                .into_iter()
                .chain(
                    json_path(document, "results").into_iter().chain(
                        json_path(document, "hits")
                            .into_iter()
                            .chain(json_path(document, "response.docs").into_iter()),
                    ),
                )
                .enumerate()
            {
                let url = json_string(item, "url")
                    .or_else(|| json_string(item, "html_url"))
                    .or_else(|| json_string(item, "link"))
                    .or_else(|| json_string(item, "id"))
                    .unwrap_or_default();
                let title = json_string(item, "title")
                    .or_else(|| json_string(item, "name"))
                    .unwrap_or_default();
                let snippet = json_string(item, "snippet")
                    .or_else(|| json_string(item, "description"))
                    .or_else(|| json_string(item, "abstract"))
                    .or_else(|| json_string(item, "content"))
                    .unwrap_or_default();
                push(url, title, snippet);
                let _ = i;
            }
        }
        JsonShape::WikiPages => {
            for (_, page) in json_path(document, "query.pages").into_iter().enumerate() {
                let url = json_string(page, "fullurl").unwrap_or_default();
                let title = json_string(page, "title").unwrap_or_default();
                let snippet = json_string(page, "snippet")
                    .or_else(|| json_string(page, "extract"))
                    .unwrap_or_default();
                push(url, title, snippet);
            }
        }
        JsonShape::SearchResults => {
            for hit in json_path(document, "query.search").into_iter() {
                let title = json_string(hit, "title").unwrap_or_default();
                if title.is_empty() {
                    continue;
                }
                let url = format!("https://en.wikipedia.org/wiki/{}", title.replace(' ', "_"));
                let snippet = json_string(hit, "snippet").unwrap_or_default();
                push(url, title, strip_markup(&snippet));
            }
        }
        JsonShape::MessageItems => {
            for item in json_path(document, "message.items").into_iter() {
                let title = json_string(item, "title[0]").unwrap_or_default();
                if title.is_empty() {
                    continue;
                }
                let url = json_string(item, "URL")
                    .or_else(|| json_string(item, "url"))
                    .unwrap_or_default();
                let abstract_text = json_string(item, "abstract").unwrap_or_default();
                let snippet = if abstract_text.is_empty() {
                    json_string(item, "container-title[0]").unwrap_or_default()
                } else {
                    abstract_text
                };
                push(url, strip_markup(&title), strip_markup(&snippet));
            }
        }
        JsonShape::Atom => {
            for entry in json_path(document, "feed.entry").into_iter() {
                let url = json_string(entry, "link").unwrap_or_default();
                let title = json_string(entry, "title").unwrap_or_default();
                let snippet = json_string(entry, "summary").unwrap_or_default();
                push(url, title, snippet);
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(name: &'static str, tab: EngineTab, families: &'static [&'static str]) -> EngineSpec {
        EngineSpec {
            name,
            tab,
            families,
            shape: EngineShape::Serp,
            json_shape: None,
            capabilities: Capabilities::default(),
            enabled_by_default: true,
            tier: 1,
            url: UrlTemplate::new("https://example.test/?q="),
            parser: None,
        }
    }

    #[test]
    fn a_disabled_engine_is_never_returned() {
        let mut registry = EngineRegistry::new(vec![
            engine("bing", EngineTab::General, &["bing"]),
            engine("google", EngineTab::General, &["google"]),
        ]);
        assert_eq!(registry.enabled().len(), 2);
        registry.set_config(
            "google",
            EngineConfig {
                enabled: Some(false),
                ..Default::default()
            },
        );
        assert_eq!(registry.enabled().len(), 1);
        assert_eq!(registry.enabled()[0].name, "bing");
    }

    #[test]
    fn a_tab_selects_only_its_own_engines() {
        let registry = EngineRegistry::new(vec![
            engine("bing", EngineTab::General, &["bing"]),
            engine("github", EngineTab::Code, &["github"]),
        ]);
        assert_eq!(registry.enabled_for_tab(EngineTab::Code).len(), 1);
        assert_eq!(registry.enabled_for_tab(EngineTab::General).len(), 1);
        assert!(registry.enabled_for_tab(EngineTab::News).is_empty());
    }

    #[test]
    fn a_refused_engine_is_skipped_until_its_cooldown_expires() {
        let mut registry = EngineRegistry::new(vec![engine("bing", EngineTab::General, &["bing"])]);
        assert!(!registry.is_cooling_down("bing", 1_000));
        registry.record_refusal("bing", 1_000);
        assert!(!registry.is_cooling_down("bing", 1_100));
        registry.record_refusal("bing", 1_100);
        assert!(registry.is_cooling_down("bing", 1_200));
        // The cooldown runs from the last refusal, not the first.
        assert!(!registry.is_cooling_down("bing", 1_100 + REFUSAL_COOLDOWN_MS + 1));
        registry.record_success("bing");
        assert!(!registry.is_cooling_down("bing", 1_200));
    }

    #[test]
    fn a_query_is_percent_encoded_into_the_url() {
        let template = UrlTemplate::with("https://example.test/search?q=", "&n=10");
        assert_eq!(
            template.build("a b&c"),
            "https://example.test/search?q=a+b%26c&n=10"
        );
    }

    #[test]
    fn a_json_path_reads_arrays_and_nested_fields() {
        let document = serde_json::json!({
            "response": {"docs": [{"title": "a", "url": "https://a.test"},
                                   {"title": "b", "url": "https://b.test"}]},
            "items": [{"title": "c"}]
        });
        let docs = json_path(&document, "response.docs");
        assert_eq!(docs.len(), 2);
        assert_eq!(
            json_string(&document, "response.docs[0].title").as_deref(),
            Some("a")
        );
        assert_eq!(
            json_strings(&document, "response.docs[].title"),
            vec!["a", "b"]
        );
        assert!(json_path(&document, "nope.nothing").is_empty());
    }

    #[test]
    fn a_json_engine_document_becomes_rows() {
        let document = serde_json::json!({
            "items": [{"url": "https://a.test", "title": "A", "snippet": "one"},
                      {"html_url": "https://b.test", "name": "B", "description": "two"}]
        });
        let rows = parse_json(JsonShape::Items, &document);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].url, "https://a.test");
        assert_eq!(rows[1].url, "https://b.test");
        assert_eq!(rows[1].title, "B");
        assert_eq!(rows[1].snippet, "two");
    }

    #[test]
    fn a_mediawiki_search_document_becomes_rows() {
        let document = serde_json::json!({
            "query": {"search": [
                {"title": "Rust (programming language)",
                 "snippet": "self-hosting <span class=\"searchmatch\">compiler</span> &quot;x&quot;"},
                {"title": "Rust", "snippet": "iron oxide"}]}
        });
        let rows = parse_json(JsonShape::SearchResults, &document);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[0].url,
            "https://en.wikipedia.org/wiki/Rust_(programming_language)"
        );
        assert_eq!(rows[0].snippet, "self-hosting compiler \"x\"");
        assert_eq!(rows[1].url, "https://en.wikipedia.org/wiki/Rust");
    }

    #[test]
    fn a_crossref_document_becomes_rows() {
        let document = serde_json::json!({
            "message": {"items": [
                {"title": ["Ownership"], "URL": "https://doi.org/10.1/x",
                 "container-title": ["Journal"], "abstract": "<jats:p>Text</jats:p>"},
                {"title": ["Borrowing"], "URL": "https://doi.org/10.1/y",
                 "container-title": ["Other Journal"]}]}
        });
        let rows = parse_json(JsonShape::MessageItems, &document);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].url, "https://doi.org/10.1/x");
        assert_eq!(rows[0].snippet, "Text");
        assert_eq!(rows[1].snippet, "Other Journal");
    }

    #[test]
    fn an_engine_request_url_is_its_template_with_the_query_in_it() {
        let spec = EngineSpec::serp(
            "bing",
            EngineTab::General,
            &["bing"],
            UrlTemplate::with("https://www.bing.com/search?q=", "&count=20"),
            Capabilities::default(),
        );
        assert_eq!(
            spec.request_url("webfold h2h"),
            "https://www.bing.com/search?q=webfold+h2h&count=20"
        );
    }

    #[test]
    fn an_engine_without_a_parser_says_so() {
        let spec = EngineSpec::serp(
            "scope-only",
            EngineTab::General,
            &["scope"],
            UrlTemplate::new("https://example.test/?q="),
            Capabilities::default(),
        );
        assert!(spec.parser.is_none());
        assert!(spec
            .parse(200, "<html></html>", "https://example.test")
            .is_err());
    }
}
