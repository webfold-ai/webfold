//! The keyed client for the two public sources, over `seo_field`'s judge: a behavioral port of
//! the source suite's `field_data.py` main path (everyinfra/seo-skills; see ATTRIBUTION.md): the
//! input checks, `collect` for one URL under one strategy, the CrUX skip without a key, the
//! quota hint, the no-data note, the pacing between URLs of a batch, the exit-code matrix, the
//! JSON and Markdown renders and the funnel CSV.
//!
//! Every request goes through a `Transport` the caller supplies. `BackendTransport` is the
//! crate's own fetch layer, which issues GET requests only: PSI runs through it, and for the
//! CrUX POST it says plainly that it cannot, so a caller that needs CrUX supplies a transport
//! that can post (the engine's fetch layer gaining a method and a body is the named remaining
//! work). Tests use `Canned`, which answers from a table and records every request and pause.
//! Nothing here talks to the network at construction.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::Duration;

use serde_json::{json, Value};

pub use super::Strategy;
use super::{
    crux_request_body, cwv_csv, display, merge_field, parse_crux, parse_psi_field, parse_psi_lab,
    source_label, verdict, ApiFailure, CruxScope, Field, FieldValue, FormFactor, Lab, Metric,
    Source,
};

/// The PSI endpoint and the CrUX record endpoint, as the two APIs document them.
pub const PSI_ENDPOINT: &str = "https://www.googleapis.com/pagespeedonline/v5/runPagespeed";
pub const CRUX_ENDPOINT: &str = "https://chromeuxreport.googleapis.com/v1/records:queryRecord";
/// The user agent the client sends.
pub const UA: &str = "Mozilla/5.0 (compatible; webfold-seo-field-data/1.0)";
/// The source's default between URLs of a batch, in milliseconds.
pub const DEFAULT_DELAY_MS: u64 = 1_000;
/// The source's default per-request timeout.
pub const DEFAULT_TIMEOUT_MS: u64 = 60_000;
const FETCH_LIMIT: usize = 50 * 1024 * 1024;

/// How a request is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

/// One API request, fully built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiRequest {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// The JSON body of a POST.
    pub body: Option<String>,
}

/// One API answer: the status and the raw body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

impl ApiResponse {
    pub fn json(status: u16, body: &Value) -> ApiResponse {
        ApiResponse {
            status,
            body: body.to_string().into_bytes(),
        }
    }
}

/// The one network operation the client needs. `pause` waits between the URLs of a batch.
pub trait Transport {
    fn send(&mut self, req: &ApiRequest) -> Result<ApiResponse, String>;
    fn pause(&mut self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

/// The API keys. One Google Cloud key may serve both APIs, as the source notes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keys {
    pub psi: Option<String>,
    pub crux: Option<String>,
}

/// The client's options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub crux_scope: Scope,
    pub delay_ms: u64,
    pub timeout_ms: u64,
}

/// Whether CrUX is asked for the page or for the origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Page,
    Origin,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            crux_scope: Scope::Page,
            delay_ms: DEFAULT_DELAY_MS,
            timeout_ms: DEFAULT_TIMEOUT_MS,
        }
    }
}

/// One API failure, as the source's error entries read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub source: Source,
    pub code: Option<u16>,
    pub message: String,
    pub hint: Option<String>,
}

impl ApiError {
    fn http(source: Source, status: u16, body: &str) -> ApiError {
        let failure = ApiFailure::of(status).unwrap_or(ApiFailure::Status(status));
        ApiError {
            source,
            code: Some(status),
            message: format!(
                "HTTP {status} {}",
                body.chars().take(200).collect::<String>().trim()
            ),
            hint: (failure == ApiFailure::Quota).then(|| failure.hint().to_string()),
        }
    }

    fn transport(source: Source, message: String) -> ApiError {
        ApiError {
            source,
            code: None,
            message,
            hint: None,
        }
    }

    fn to_json(&self) -> Value {
        let mut o = json!({
            "source": self.source.to_string(),
            "message": self.message,
        });
        if let Some(code) = self.code {
            o["code"] = json!(code);
        }
        if let Some(hint) = &self.hint {
            o["hint"] = json!(hint);
        }
        o
    }
}

/// One URL under one strategy, collected from both sources.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub url: String,
    pub strategy: Strategy,
    /// The field values, each with its source: PSI's page-level value first, CrUX filling the gaps.
    pub field: BTreeMap<Metric, (FieldValue, Source)>,
    /// CrUX's soft-navigation metrics, experimental, never in the outcome.
    pub softnav: Field,
    pub lab: Lab,
    pub performance_score: Option<f64>,
    pub field_category: Option<String>,
    /// The sources that contributed, PSI first (`psi+crux`).
    pub source: String,
    pub errors: Vec<ApiError>,
    pub notes: Vec<String>,
}

impl Sample {
    /// Whether neither source returned anything.
    pub fn dataless(&self) -> bool {
        self.field.is_empty() && self.lab.is_empty()
    }

    /// The outcome over the field's core three.
    pub fn outcome(&self) -> super::Outcome {
        let field: Field = self
            .field
            .iter()
            .map(|(m, (v, _))| (*m, v.clone()))
            .collect();
        super::outcome(&field, &self.lab)
    }

    /// The source's JSON shape for one result.
    pub fn to_json(&self) -> Value {
        let field: Value = self
            .field
            .iter()
            .map(|(m, (v, src))| {
                let (shown, unit) = display(*m, v.p75);
                let mut e = json!({
                    "value": shown,
                    "unit": unit,
                    "canonical": v.p75,
                    "verdict": verdict(*m, v.p75).name(),
                    "source": src.to_string(),
                });
                if let Some(c) = &v.category {
                    e["category"] = json!(c);
                }
                (m.name().to_string(), e)
            })
            .collect::<serde_json::Map<String, Value>>()
            .into();
        let lab: Value = self
            .lab
            .iter()
            .map(|(m, v)| {
                let (shown, unit) = display(*m, v.canonical);
                let mut e = json!({
                    "value": shown,
                    "unit": unit,
                    "canonical": v.canonical,
                    "verdict": v.verdict.name(),
                });
                if let Some(s) = v.score {
                    e["score"] = json!(s);
                }
                (m.name().to_string(), e)
            })
            .collect::<serde_json::Map<String, Value>>()
            .into();
        let softnav: Value = self
            .softnav
            .iter()
            .map(|(m, v)| {
                let (shown, unit) = display(*m, v.p75);
                (
                    m.name().to_string(),
                    json!({"value": shown, "unit": unit, "canonical": v.p75,
                           "verdict": verdict(*m, v.p75).name(), "source": "crux", "experimental": true}),
                )
            })
            .collect::<serde_json::Map<String, Value>>()
            .into();
        json!({
            "url": self.url,
            "strategy": self.strategy.name(),
            "field": field,
            "lab": lab,
            "field_softnav": softnav,
            "performance_score": self.performance_score,
            "field_category": self.field_category,
            "source": self.source,
            "errors": self.errors.iter().map(ApiError::to_json).collect::<Vec<_>>(),
            "notes": self.notes,
        })
    }
}

/// Whether a measured URL is one the client accepts: an http(s) URL with a host, and not an
/// address a field-data API could never have measured: a literal private, loopback, link-local,
/// multicast, unspecified or documentation address, or `localhost`. The URL is only ever a query
/// parameter sent to the two APIs, never fetched, so this is input hygiene as the source has it;
/// a name that resolves to a private address is not resolved here.
pub fn validate_url(url: &str) -> Result<(), String> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| format!("only http(s) URLs are measured: {url}"))?;
    if scheme != "http" && scheme != "https" {
        return Err(format!("only http(s) URLs are measured: {url}"));
    }
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("");
    // an IPv6 literal sits in brackets and may contain colons; a name ends at the port colon
    let host = if let Some(end) = authority.strip_prefix('[').and_then(|a| a.find(']')) {
        &authority[1..1 + end]
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host.is_empty() {
        return Err(format!("the URL has no host: {url}"));
    }
    if host.eq_ignore_ascii_case("localhost") || host.ends_with(".localhost") {
        return Err(format!("SSRF guard: {host} is not a public address"));
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        let refused = match ip {
            IpAddr::V4(v4) => {
                v4.is_private()
                    || v4.is_loopback()
                    || v4.is_link_local()
                    || v4.is_multicast()
                    || v4.is_broadcast()
                    || v4.is_unspecified()
                    || v4.is_documentation()
            }
            IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_unique_local()
                    || v6.is_multicast()
                    || v6.is_unicast_link_local()
            }
        };
        if refused {
            return Err(format!("SSRF guard: {host} is not a public address"));
        }
    }
    Ok(())
}

/// The CrUX scope of one measured URL: the page, or its origin.
pub fn crux_scope(url: &str, scope: Scope) -> CruxScope {
    match scope {
        Scope::Page => CruxScope::Page(url.to_string()),
        Scope::Origin => {
            let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
            let host = rest.split(['/', '?', '#']).next().unwrap_or("");
            CruxScope::Origin(format!("{scheme}://{host}"))
        }
    }
}

fn form_factor(strategy: Strategy) -> FormFactor {
    match strategy {
        Strategy::Mobile => FormFactor::Phone,
        Strategy::Desktop => FormFactor::Desktop,
    }
}

fn headers(post: bool) -> Vec<(String, String)> {
    let mut h = vec![
        ("User-Agent".to_string(), UA.to_string()),
        ("Accept".to_string(), "application/json".to_string()),
    ];
    if post {
        h.push(("Content-Type".to_string(), "application/json".to_string()));
    }
    h
}

fn parse_body(body: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(&body[..body.len().min(FETCH_LIMIT)])
        .map_err(|e| format!("the answer is not JSON: {e}"))
}

/// One URL under one strategy from both APIs: PSI (field and lab), then CrUX when a key is
/// given (the field merged with PSI first and CrUX filling the gaps).
pub fn collect(
    t: &mut dyn Transport,
    url: &str,
    strategy: Strategy,
    keys: &Keys,
    opts: &Options,
) -> Sample {
    let mut out = Sample {
        url: url.to_string(),
        strategy,
        field: BTreeMap::new(),
        softnav: Field::new(),
        lab: Lab::new(),
        performance_score: None,
        field_category: None,
        source: String::new(),
        errors: Vec::new(),
        notes: Vec::new(),
    };
    let mut sources: Vec<&str> = Vec::new();
    let psi_field: Field = {
        let request = ApiRequest {
            method: Method::Get,
            url: super::psi_request_url(url, strategy.name(), keys.psi.as_deref()),
            headers: headers(false),
            body: None,
        };
        let answer: Result<Value, ApiError> = match t.send(&request) {
            Err(e) => Err(ApiError::transport(Source::Psi, e)),
            Ok(r) => match ApiFailure::of(r.status) {
                Some(_) => Err(ApiError::http(
                    Source::Psi,
                    r.status,
                    &String::from_utf8_lossy(&r.body),
                )),
                None => parse_body(&r.body).map_err(|e| ApiError::transport(Source::Psi, e)),
            },
        };
        match answer {
            Ok(data) => {
                let field = parse_psi_field(data.get("loadingExperience").unwrap_or(&Value::Null));
                let lab = parse_psi_lab(data.get("lighthouseResult").unwrap_or(&Value::Null));
                if field.is_empty() && lab.is_empty() {
                    out.errors.push(ApiError::transport(
                        Source::Psi,
                        "HTTP 200 with neither loadingExperience nor lighthouseResult".to_string(),
                    ));
                } else {
                    sources.push("psi");
                }
                out.lab = lab;
                out.performance_score = data
                    .pointer("/lighthouseResult/categories/performance/score")
                    .and_then(Value::as_f64);
                out.field_category = data
                    .pointer("/loadingExperience/overall_category")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                field
            }
            Err(e) => {
                out.errors.push(e);
                Field::new()
            }
        }
    };
    let crux_field: Field = if keys.crux.is_some() {
        let body = crux_request_body(
            &crux_scope(url, opts.crux_scope),
            form_factor(strategy),
            false,
        );
        let request = ApiRequest {
            method: Method::Post,
            url: CRUX_ENDPOINT.to_string(),
            headers: headers(true),
            body: Some(body.to_string()),
        };
        let answer: Result<Value, ApiError> = match t.send(&request) {
            Err(e) => Err(ApiError::transport(Source::Crux, e)),
            Ok(r) => match ApiFailure::of(r.status) {
                Some(_) => Err(ApiError::http(
                    Source::Crux,
                    r.status,
                    &String::from_utf8_lossy(&r.body),
                )),
                None => parse_body(&r.body).map_err(|e| ApiError::transport(Source::Crux, e)),
            },
        };
        match answer {
            Ok(data) => {
                let f = parse_crux(&data, false);
                if !f.is_empty() {
                    sources.push("crux");
                }
                out.softnav = parse_crux(&data, true);
                f
            }
            Err(e) if e.code == Some(404) => {
                out.notes.push(format!(
                    "crux: no data (404, the {} has too few samples to be in the CrUX dataset)",
                    match opts.crux_scope {
                        Scope::Page => "page",
                        Scope::Origin => "origin",
                    }
                ));
                Field::new()
            }
            Err(e) => {
                out.errors.push(e);
                Field::new()
            }
        }
    } else {
        Field::new()
    };
    out.field = merge_field(&psi_field, &crux_field);
    out.source = source_label(&out.field);
    if out.field.is_empty() {
        out.notes.push(
            "no field data: the URL is not in the CrUX dataset (too little traffic or too few samples), or the form factor has no record"
                .to_string(),
        );
    }
    out
}

/// A batch: every URL under every strategy, with the source's pause between URLs (none after
/// the last). Returns the samples and the run's notes (a missing key is a note, never an error).
pub fn run(
    t: &mut dyn Transport,
    urls: &[String],
    strategies: &[Strategy],
    keys: &Keys,
    opts: &Options,
) -> (Vec<Sample>, Vec<String>) {
    let mut notes = Vec::new();
    if keys.psi.is_none() {
        notes.push("PSI without a key runs on the shared low-quota pool (429s are likely; set a key for batches)".to_string());
    }
    if keys.crux.is_none() {
        notes.push("crux skipped: no API key (the CrUX API needs one); this run is PSI only, which is a degradation, not a failure".to_string());
    }
    let mut results = Vec::new();
    for (i, url) in urls.iter().enumerate() {
        for strategy in strategies {
            results.push(collect(t, url, *strategy, keys, opts));
        }
        if opts.delay_ms > 0 && i + 1 < urls.len() {
            t.pause(opts.delay_ms);
        }
    }
    (results, notes)
}

/// The source's exit codes: 3 when no URL got any field or lab data, 1 when a core metric is
/// poor in the field of any URL, 0 otherwise.
pub fn exit_code(results: &[Sample]) -> u8 {
    if !results.is_empty() && results.iter().all(Sample::dataless) {
        return 3;
    }
    for r in results {
        if let super::Outcome::Fail(_) = r.outcome() {
            return 1;
        }
    }
    0
}

/// The whole run as the source's `--json` document.
pub fn to_json(results: &[Sample], notes: &[String], code: u8) -> Value {
    json!({
        "schema_version": 1,
        "tool": "field_data",
        "results": results.iter().map(Sample::to_json).collect::<Vec<_>>(),
        "notes": notes,
        "exit_code": code,
    })
}

const MARK: &str = "| metric | p75 | verdict | category | source |\n|---|---|---|---|---|";

/// The run as the source's Markdown report.
pub fn render_markdown(results: &[Sample], notes: &[String]) -> String {
    let mut l = vec![
        "# CWV field data (CrUX, 28 days of real users, p75) x lab data (Lighthouse)".to_string(),
        String::new(),
    ];
    for n in notes {
        l.push(format!("> {n}"));
    }
    if !notes.is_empty() {
        l.push(String::new());
    }
    for r in results {
        l.push(format!(
            "## {} [{}] - source: {}",
            r.url,
            r.strategy.name(),
            if r.source.is_empty() {
                "none"
            } else {
                &r.source
            }
        ));
        l.push(String::new());
        l.push(format!(
            "### Field (real users, p75, CrUX){}",
            r.field_category
                .as_deref()
                .map(|c| format!(" overall: {c}"))
                .unwrap_or_default()
        ));
        l.push(String::new());
        l.push(MARK.to_string());
        if r.field.is_empty() {
            l.push("| (no field data) | - | - | - | - |".to_string());
        }
        for (m, (v, src)) in &r.field {
            let (shown, unit) = display(*m, v.p75);
            l.push(format!(
                "| {} | {} {} | {} | {} | {} |",
                m.name(),
                shown,
                unit,
                verdict(*m, v.p75).name(),
                v.category.as_deref().unwrap_or("-"),
                src
            ));
        }
        l.push(String::new());
        if !r.softnav.is_empty() {
            l.push("### Field with soft navigations (experimental, CrUX; reference only, not in the exit code)".to_string());
            l.push(String::new());
            l.push("| metric | p75 | verdict (reference) | stable p75 |".to_string());
            l.push("|---|---|---|---|".to_string());
            for (m, v) in &r.softnav {
                let (shown, unit) = display(*m, v.p75);
                let stable = r
                    .field
                    .get(m)
                    .map(|(s, _)| {
                        let (v, u) = display(*m, s.p75);
                        format!("{v} {u}")
                    })
                    .unwrap_or_else(|| "-".to_string());
                l.push(format!(
                    "| {} | {} {} | {} | {} |",
                    m.name(),
                    shown,
                    unit,
                    verdict(*m, v.p75).name(),
                    stable
                ));
            }
            l.push(String::new());
        }
        l.push("### Lab (Lighthouse, one synthetic load, not real users)".to_string());
        l.push(String::new());
        l.push("| metric | value | score | verdict (reference) |".to_string());
        l.push("|---|---|---|---|".to_string());
        if r.lab.is_empty() {
            l.push("| (no lab data) | - | - | - |".to_string());
        }
        for (m, v) in &r.lab {
            let (shown, unit) = display(*m, v.canonical);
            l.push(format!(
                "| {} | {} {} | {} | {} |",
                m.name(),
                shown,
                unit,
                v.score
                    .map(|s| format!("{}", (s * 100.0).round() as u64))
                    .unwrap_or_else(|| "-".to_string()),
                v.verdict.name()
            ));
        }
        if let Some(perf) = r.performance_score {
            l.push(String::new());
            l.push(format!(
                "Performance score (lab): {}/100",
                (perf * 100.0).round() as u64
            ));
        }
        for e in &r.errors {
            l.push(String::new());
            l.push(format!(
                "- [error:{}] {}{}",
                e.source,
                e.message,
                e.hint
                    .as_deref()
                    .map(|h| format!(" ({h})"))
                    .unwrap_or_default()
            ));
        }
        for n in &r.notes {
            l.push(format!("- note: {n}"));
        }
        l.push(String::new());
    }
    l.join("\n")
}

/// The funnel CSV of a run: `URL,LCP,CLS,DCL`, one row per URL, the mobile row kept.
pub fn to_cwv_csv(results: &[Sample]) -> Vec<String> {
    let fields: Vec<Field> = results
        .iter()
        .map(|r| r.field.iter().map(|(m, (v, _))| (*m, v.clone())).collect())
        .collect();
    let rows: Vec<super::Collected<'_>> = results
        .iter()
        .zip(fields.iter())
        .map(|(r, field)| super::Collected {
            url: &r.url,
            strategy: r.strategy,
            field,
            lab: &r.lab,
        })
        .collect();
    cwv_csv(&rows)
}

/// The crate's own fetch layer as the transport: GET requests through `backend` on `rt`; the
/// CrUX POST is refused in words, because `FetchOptions` carries no method and no body.
pub struct BackendTransport<'a> {
    pub backend: &'a dyn crate::fetch::FetchBackend,
    pub rt: &'a tokio::runtime::Handle,
    pub timeout_ms: u64,
}

impl Transport for BackendTransport<'_> {
    fn send(&mut self, req: &ApiRequest) -> Result<ApiResponse, String> {
        if req.method == Method::Post {
            return Err("the engine's fetch layer issues GET requests only; CrUX needs a transport that can POST".to_string());
        }
        let options = crate::fetch::FetchOptions {
            follow_redirects: true,
            max_redirects: 3,
            timeout_ms: self.timeout_ms,
            extra_headers: Some(req.headers.clone()),
            cache_disabled: true,
            ..Default::default()
        };
        let response = self.rt.block_on(self.backend.fetch(&req.url, &options))?;
        Ok(ApiResponse {
            status: response.status,
            body: response.body,
        })
    }
}

/// A transport that answers from a table and records every request and pause, for tests.
#[derive(Default)]
pub struct Canned {
    /// (method, url prefix or exact match, answer)
    pub routes: Vec<(Method, String, Result<ApiResponse, String>)>,
    pub requests: Vec<ApiRequest>,
    pub pauses: Vec<u64>,
}

impl Canned {
    pub fn get(mut self, url_contains: &str, status: u16, body: &Value) -> Canned {
        self.routes.push((
            Method::Get,
            url_contains.to_string(),
            Ok(ApiResponse::json(status, body)),
        ));
        self
    }

    pub fn post(mut self, body_contains: &str, status: u16, body: &Value) -> Canned {
        self.routes.push((
            Method::Post,
            body_contains.to_string(),
            Ok(ApiResponse::json(status, body)),
        ));
        self
    }

    pub fn post_failure(mut self, status: u16, body_contains: &str) -> Canned {
        self.routes.push((
            Method::Post,
            body_contains.to_string(),
            Ok(ApiResponse {
                status,
                body: Vec::new(),
            }),
        ));
        self
    }

    fn matches(route: &(Method, String, Result<ApiResponse, String>), req: &ApiRequest) -> bool {
        let needle = &route.1;
        route.0 == req.method
            && (req.url.contains(needle) || req.body.as_deref().is_some_and(|b| b.contains(needle)))
    }
}

impl Transport for Canned {
    fn send(&mut self, req: &ApiRequest) -> Result<ApiResponse, String> {
        self.requests.push(req.clone());
        match self.routes.iter().rev().find(|r| Canned::matches(r, req)) {
            Some((_, _, answer)) => answer.clone(),
            None => Ok(ApiResponse::json(200, &json!({}))),
        }
    }

    fn pause(&mut self, ms: u64) {
        self.pauses.push(ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::{FetchBackend, FetchOptions, FetchResponse};
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Mutex;

    /// A PSI answer as the source's `psi_payload` writes it: field LCP and CLS, lab LCP and FCP.
    fn psi(lcp_ms: u64, cls_hundredths: u64, lab_fcp_ms: u64) -> Value {
        json!({
            "loadingExperience": {"overall_category": "FAST", "metrics": {
                "LARGEST_CONTENTFUL_PAINT_MS": {"percentile": lcp_ms, "category": "FAST"},
                "CUMULATIVE_LAYOUT_SHIFT_SCORE": {"percentile": cls_hundredths, "category": "FAST"}
            }},
            "lighthouseResult": {"categories": {"performance": {"score": 0.93}}, "audits": {
                "largest-contentful-paint": {"numericValue": lcp_ms as f64 * 0.9, "score": 0.9},
                "first-contentful-paint": {"numericValue": lab_fcp_ms as f64, "score": 0.95}
            }}
        })
    }

    /// A PSI answer with a field LCP only (no CLS), so CrUX has a gap to fill.
    fn psi_lcp_only(lcp_ms: u64) -> Value {
        json!({
            "loadingExperience": {"overall_category": "FAST", "metrics": {
                "LARGEST_CONTENTFUL_PAINT_MS": {"percentile": lcp_ms, "category": "FAST"}
            }},
            "lighthouseResult": {"categories": {"performance": {"score": 0.93}}, "audits": {
                "largest-contentful-paint": {"numericValue": lcp_ms as f64 * 0.9, "score": 0.9},
                "first-contentful-paint": {"numericValue": 800.0, "score": 0.95}
            }}
        })
    }

    /// A CrUX record as the source's `crux_payload` writes it.
    fn crux(lcp_ms: u64, cls: &str) -> Value {
        json!({"record": {"metrics": {
            "largest_contentful_paint": {"percentiles": {"p75": lcp_ms}},
            "cumulative_layout_shift": {"percentiles": {"p75": cls}},
            "experimental_first_contentful_paint_with_softnavs": {"percentiles": {"p75": 1500}}
        }}})
    }

    fn both() -> Keys {
        Keys {
            psi: Some("K".into()),
            crux: Some("K".into()),
        }
    }

    fn opts() -> Options {
        Options {
            delay_ms: 0,
            ..Default::default()
        }
    }

    const URL: &str = "https://example.com/";

    // ── `test_both_sources_merged` ────────────────────────────────────────────────────────

    #[test]
    fn both_sources_merge_with_psi_first_and_crux_filling_the_gaps() {
        let mut t = Canned::default()
            .get("runPagespeed", 200, &psi_lcp_only(1400))
            .post("formFactor", 200, &crux(9999, "0.23"));
        let s = collect(&mut t, URL, Strategy::Mobile, &both(), &opts());
        assert_eq!(
            s.field[&Metric::Lcp].0.p75,
            1400.0,
            "CrUX's LCP does not override PSI's"
        );
        assert_eq!(s.field[&Metric::Lcp].1, Source::Psi);
        assert_eq!(s.field[&Metric::Cls].0.p75, 0.23);
        assert_eq!(
            s.field[&Metric::Cls].1,
            Source::Crux,
            "CrUX fills the gap PSI left"
        );
        assert_eq!(s.source, "psi+crux");
        assert_eq!(
            s.softnav[&Metric::Fcp].p75,
            1500.0,
            "the soft-navigation metrics are kept apart"
        );
        assert!(
            s.errors.is_empty() && s.notes.is_empty(),
            "{:?} {:?}",
            s.errors,
            s.notes
        );
        assert_eq!(s.performance_score, Some(0.93));
        assert_eq!(s.field_category.as_deref(), Some("FAST"));
        // the two requests as the APIs document them
        let get = &t.requests[0];
        assert_eq!(get.method, Method::Get);
        assert!(get.url.starts_with(PSI_ENDPOINT));
        assert!(get.url.contains("strategy=mobile") && get.url.contains("key=K"));
        assert!(get
            .headers
            .iter()
            .any(|(k, v)| k == "Accept" && v == "application/json"));
        let post = &t.requests[1];
        assert_eq!(post.method, Method::Post);
        assert_eq!(post.url, CRUX_ENDPOINT);
        let body: Value = serde_json::from_str(post.body.as_deref().unwrap()).unwrap();
        assert_eq!(body["formFactor"], "PHONE");
        assert_eq!(body["url"], URL);
        assert!(post
            .headers
            .iter()
            .any(|(k, v)| k == "Content-Type" && v == "application/json"));
        // the origin scope asks for the origin
        let mut t = Canned::default()
            .get("runPagespeed", 200, &psi(1400, 5, 800))
            .post("formFactor", 200, &crux(1, "0.1"));
        let o = Options {
            crux_scope: Scope::Origin,
            ..opts()
        };
        collect(
            &mut t,
            "https://example.com/a/b?x=1",
            Strategy::Desktop,
            &both(),
            &o,
        );
        let body: Value = serde_json::from_str(t.requests[1].body.as_deref().unwrap()).unwrap();
        assert_eq!(body["origin"], "https://example.com");
        assert!(body.get("url").is_none());
        assert_eq!(body["formFactor"], "DESKTOP");
    }

    // ── `test_crux_skipped_without_key` ────────────────────────────────────────────────────

    #[test]
    fn crux_is_skipped_without_its_key_and_that_is_a_note_not_a_failure() {
        let mut t = Canned::default().get("runPagespeed", 200, &psi(1400, 5, 800));
        let keys = Keys {
            psi: Some("K".into()),
            crux: None,
        };
        let (results, notes) = run(
            &mut t,
            &[URL.to_string()],
            &[Strategy::Mobile],
            &keys,
            &opts(),
        );
        assert_eq!(t.requests.len(), 1, "no POST without a CrUX key");
        assert_eq!(results[0].source, "psi");
        assert!(
            notes.iter().any(|n| n.contains("crux skipped")),
            "{notes:?}"
        );
        assert_eq!(exit_code(&results), 0);
    }

    // ── `test_429_quota_hint`, `test_crux_404_no_data_is_note_not_error` ────────────────────

    #[test]
    fn a_quota_answer_carries_the_hint_and_a_crux_404_is_a_note() {
        let mut t = Canned::default()
            .get(
                "runPagespeed",
                429,
                &json!({"error": {"message": "Too Many Requests"}}),
            )
            .post("formFactor", 200, &crux(1200, "0.05"));
        let s = collect(&mut t, URL, Strategy::Mobile, &both(), &opts());
        let e = &s.errors[0];
        assert_eq!((e.source, e.code), (Source::Psi, Some(429)));
        assert!(
            e.hint.as_deref().is_some_and(|h| h.contains("key")),
            "{e:?}"
        );
        assert!(e.message.contains("Too Many Requests"));
        // CrUX still filled the field
        assert_eq!(s.source, "crux");
        assert_eq!(s.field[&Metric::Lcp].1, Source::Crux);
        // a 404 from CrUX is a note, never an error
        let mut t = Canned::default()
            .get("runPagespeed", 200, &psi(1400, 5, 800))
            .post_failure(404, "formFactor");
        let s = collect(&mut t, URL, Strategy::Mobile, &both(), &opts());
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert!(
            s.notes.iter().any(|n| n.contains("no data (404")),
            "{:?}",
            s.notes
        );
        assert_eq!(s.source, "psi");
        // any other CrUX status is an error
        let mut t = Canned::default()
            .get("runPagespeed", 200, &psi(1400, 5, 800))
            .post_failure(500, "formFactor");
        let s = collect(&mut t, URL, Strategy::Mobile, &both(), &opts());
        assert_eq!(s.errors[0].code, Some(500));
    }

    // ── `test_exit_matrix` ────────────────────────────────────────────────────────────────

    #[test]
    fn the_exit_code_matrix_is_three_one_zero() {
        let one = |lcp: u64| {
            let mut t = Canned::default().get("runPagespeed", 200, &psi(lcp, 5, 800));
            collect(&mut t, URL, Strategy::Mobile, &both(), &opts())
        };
        assert_eq!(exit_code(&[one(1400)]), 0, "a good field");
        assert_eq!(exit_code(&[one(2500)]), 0, "the boundary is good");
        assert_eq!(
            exit_code(&[one(4001)]),
            1,
            "a poor core metric in the field"
        );
        // a poor lab value alone never fails the run
        let mut t = Canned::default().get("runPagespeed", 200, &json!({
            "lighthouseResult": {"audits": {"largest-contentful-paint": {"numericValue": 9000.0, "score": 0.1}}}
        }));
        let lab_only = collect(&mut t, URL, Strategy::Mobile, &both(), &opts());
        assert_eq!(lab_only.outcome(), super::super::Outcome::Pass);
        assert_eq!(exit_code(&[lab_only]), 0);
        // nothing from either source, for every URL: 3
        let mut t = Canned::default()
            .get("runPagespeed", 500, &json!({}))
            .post_failure(500, "formFactor");
        let dataless = collect(&mut t, URL, Strategy::Mobile, &both(), &opts());
        assert!(dataless.dataless());
        assert_eq!(exit_code(&[dataless.clone()]), 3);
        assert_eq!(exit_code(&[]), 0, "an empty batch is not a failure");
        // one dataless beside a good one is not 3
        let mut t = Canned::default().get("runPagespeed", 200, &psi(1400, 5, 800));
        let good = collect(&mut t, URL, Strategy::Mobile, &both(), &opts());
        assert_eq!(exit_code(&[dataless, good]), 0);
    }

    // ── `test_batch_delay_between_urls` ────────────────────────────────────────────────────

    #[test]
    fn a_batch_pauses_between_urls_and_not_after_the_last() {
        let urls: Vec<String> = (0..3).map(|i| format!("https://example.com/{i}")).collect();
        let o = Options {
            delay_ms: 1_000,
            ..opts()
        };
        let mut t = Canned::default().get("runPagespeed", 200, &psi(1400, 5, 800));
        let keys = Keys::default();
        let (results, _) = run(&mut t, &urls, &[Strategy::Mobile], &keys, &o);
        assert_eq!(results.len(), 3);
        assert_eq!(t.pauses, vec![1000, 1000]);
        let mut t = Canned::default().get("runPagespeed", 200, &psi(1400, 5, 800));
        let (results, _) = run(
            &mut t,
            &urls,
            &[Strategy::Mobile, Strategy::Desktop],
            &keys,
            &o,
        );
        assert_eq!(results.len(), 6, "both strategies collect every URL twice");
        assert_eq!(
            t.pauses,
            vec![1000, 1000],
            "the pause is between URLs, not strategies"
        );
        assert_eq!(results[1].strategy, Strategy::Desktop);
    }

    // ── `test_json_schema_and_both_strategies`, `test_markdown_labels_field_vs_lab` ────────

    #[test]
    fn the_json_and_markdown_name_everything_the_source_does() {
        let mut t = Canned::default()
            .get("runPagespeed", 200, &psi_lcp_only(4001))
            .post("formFactor", 200, &crux(9999, "0.23"));
        let (results, notes) = run(
            &mut t,
            &[URL.to_string()],
            &[Strategy::Mobile, Strategy::Desktop],
            &both(),
            &opts(),
        );
        assert_eq!(notes.len(), 0, "both keys given: no run notes");
        let code = exit_code(&results);
        assert_eq!(code, 1);
        let doc = to_json(&results, &notes, code);
        assert_eq!(doc["schema_version"], 1);
        assert_eq!(doc["tool"], "field_data");
        assert_eq!(doc["exit_code"], 1);
        let first = &doc["results"][0];
        assert_eq!(first["strategy"], "mobile");
        assert_eq!(first["field"]["LCP"]["verdict"], "poor");
        assert_eq!(first["field"]["LCP"]["source"], "psi");
        assert_eq!(
            first["field"]["LCP"]["category"], "FAST",
            "PSI's own category is kept"
        );
        assert!(first["field"]["LCP"]["canonical"].as_f64().unwrap() == 4001.0);
        assert_eq!(first["lab"]["FCP"]["verdict"], "good");
        assert_eq!(first["field_softnav"]["FCP"]["experimental"], true);
        assert_eq!(first["performance_score"], 0.93);
        assert_eq!(doc["results"][1]["strategy"], "desktop");
        let md = render_markdown(&results, &notes);
        assert!(md.starts_with("# CWV field data"));
        assert!(md.contains("## https://example.com/ [mobile] - source: psi+crux"));
        assert!(md.contains("### Field (real users, p75, CrUX) overall: FAST"));
        assert!(
            md.contains("| LCP | 4.001 s | poor | NEEDS_IMPROVEMENT | psi |")
                || md.contains("| LCP | 4.001 s | poor |"),
            "{md}"
        );
        assert!(md.contains("### Lab (Lighthouse, one synthetic load, not real users)"));
        assert!(md.contains("Performance score (lab): 93/100"));
        assert!(md.contains("### Field with soft navigations"));
        // a run note is quoted at the top
        let md = render_markdown(
            &[],
            &["PSI without a key runs on the shared low-quota pool".to_string()],
        );
        assert!(md.contains("> PSI without a key"));
    }

    // ── `test_input_errors_exit_2`, `test_ssrf_input_rejection_exit_2` ─────────────────────

    #[test]
    fn invalid_or_private_inputs_are_refused_before_any_request() {
        for bad in [
            "example.com",
            "ftp://example.com/",
            "http://localhost/",
            "http://api.localhost/x",
            "http://127.0.0.1/",
            "https://10.0.0.1/",
            "https://192.168.1.1/",
            "https://172.16.0.1/",
            "https://169.254.1.1/",
            "https://0.0.0.0/",
            "https://224.0.0.1/",
            "https://192.0.2.1/",
            "http://[::1]/",
            "http://[fe80::1]/",
            "http://[fc00::1]/",
            "https:///",
        ] {
            assert!(validate_url(bad).is_err(), "{bad}");
            assert!(
                validate_url(bad).unwrap_err().contains("SSRF guard")
                    || !bad.contains("//")
                    || bad.starts_with("ftp")
                    || bad.starts_with("example")
                    || bad == "https:///",
                "{bad}"
            );
        }
        for good in [
            "https://example.com/",
            "https://8.8.8.8/",
            "https://2001:4860:4860::8888/",
            "http://example.test:8080/a?b=1#c",
            "https://user:pw@example.com/",
        ] {
            assert!(
                validate_url(good).is_ok(),
                "{good}: {:?}",
                validate_url(good)
            );
        }
    }

    // ── the transport over the crate's fetch layer ────────────────────────────────────────

    /// Records every request it is asked for and answers 200 with a JSON object.
    #[derive(Default)]
    struct Recording(Mutex<Vec<(String, FetchOptions)>>);

    impl FetchBackend for Recording {
        fn fetch<'a>(
            &'a self,
            url: &'a str,
            options: &'a FetchOptions,
        ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
            self.0
                .lock()
                .unwrap()
                .push((url.to_string(), options.clone()));
            Box::pin(async move {
                Ok(FetchResponse {
                    status: 200,
                    headers: Vec::new(),
                    body: b"{}".to_vec(),
                })
            })
        }
    }

    #[test]
    fn the_backend_transport_gets_through_the_fetch_layer_and_refuses_the_post_in_words() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let backend = Recording::default();
        let mut t = BackendTransport {
            backend: &backend,
            rt: rt.handle(),
            timeout_ms: 5_000,
        };
        let get = t
            .send(&ApiRequest {
                method: Method::Get,
                url: "https://example.com/x".to_string(),
                headers: headers(false),
                body: None,
            })
            .unwrap();
        assert_eq!(get.status, 200);
        {
            let recorded = backend.0.lock().unwrap();
            let (url, options) = &recorded[0];
            assert_eq!(url, "https://example.com/x");
            assert_eq!(options.timeout_ms, 5_000);
            assert!(options
                .extra_headers
                .as_ref()
                .is_some_and(|h| h.iter().any(|(k, _)| k == "User-Agent")));
        }
        let post = t.send(&ApiRequest {
            method: Method::Post,
            url: CRUX_ENDPOINT.to_string(),
            headers: headers(true),
            body: Some("{}".to_string()),
        });
        let message = post.err().expect("the fetch layer cannot POST");
        assert!(
            message.contains("GET requests only") && message.contains("CrUX"),
            "{message}"
        );
        assert_eq!(
            backend.0.lock().unwrap().len(),
            1,
            "the POST never reached the layer"
        );
    }

    #[test]
    fn nothing_is_requested_at_construction_and_no_urls_is_no_request() {
        let mut t = Canned::default();
        let (results, notes) = run(&mut t, &[], &[Strategy::Mobile], &Keys::default(), &opts());
        assert!(results.is_empty());
        assert_eq!(notes.len(), 2, "the two missing keys are two notes");
        assert!(t.requests.is_empty());
    }

    #[test]
    fn the_funnel_csv_keeps_one_mobile_row_per_url() {
        let mut t = Canned::default()
            .get("strategy=mobile", 200, &psi(1200, 5, 800))
            .get("strategy=desktop", 200, &psi(3000, 50, 900));
        let (results, _) = run(
            &mut t,
            &[URL.to_string()],
            &[Strategy::Desktop, Strategy::Mobile],
            &Keys::default(),
            &opts(),
        );
        assert_eq!(
            to_cwv_csv(&results),
            vec![
                "URL,LCP,CLS,DCL".to_string(),
                "https://example.com/,1.200,0.050,0.800".to_string()
            ]
        );
    }
}
