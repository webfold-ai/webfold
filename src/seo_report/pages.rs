//! The per-page data table: one row per crawled page, with the fields RustySEO records per page
//! (the reference list is `webfold-marketing docs/competitors/seo-incumbents/rustyseo-features.md`) and the page's score.
//!
//! Every value is read from facts the audit already collected. Nothing is fetched here. Facts
//! that need a probe the audit did not run (for example `render: false` leaves the layout and
//! vitals facts empty) come out as `null`.

use std::collections::{BTreeSet, HashMap};

use super::extract::Extraction;
use super::graph;
use super::html;
use crate::crawl_plan::{host_of, normalize, resolve};
use crate::mcp::JsonValue;
use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_score::{page_card, Scores};

/// One page of the table: its fields in column order.
#[derive(Debug, Clone)]
pub struct PageRow {
    pub url: String,
    /// The built-in columns, in order.
    pub fields: Vec<(&'static str, JsonValue)>,
    /// Custom extractor columns (`extract:NAME`, `search:TEXT`), in option order.
    pub extra: Vec<(String, JsonValue)>,
}

impl PageRow {
    /// The value of one column, built-in or extracted, when the row has it.
    pub fn get(&self, name: &str) -> Option<&JsonValue> {
        self.fields
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v)
            .or_else(|| self.extra.iter().find(|(k, _)| k == name).map(|(_, v)| v))
    }
}

/// The table for a crawl and its findings (post-policy findings when a policy applies).
pub fn table(inputs: &SiteInputs, findings: &[Finding]) -> Vec<PageRow> {
    table_with(inputs, findings, &[])
}

/// The table with the custom extractor's results appended as extra columns.
pub fn table_with(
    inputs: &SiteInputs,
    findings: &[Finding],
    extractions: &[Extraction],
) -> Vec<PageRow> {
    let g = graph::build(inputs);
    let depth = graph::click_depth(&g);
    let scores = graph::link_scores(&g);
    let assets: HashMap<&str, u64> = inputs
        .probes
        .linkscan
        .assets
        .iter()
        .map(|a| (a.url.as_str(), a.body_bytes))
        .collect();
    let sitemap: Option<BTreeSet<String>> = inputs
        .sitemap
        .as_ref()
        .map(|urls| urls.iter().filter_map(|u| normalize(u)).collect());
    let mut rows = Vec::with_capacity(inputs.pages.len());
    for (i, page) in inputs.pages.iter().enumerate() {
        let ctx = Ctx {
            inputs,
            index: i,
            page,
            graph: &g,
            assets: &assets,
            sitemap: sitemap.as_ref(),
            depth: depth.get(i).copied().flatten(),
            link_score: scores.get(i).copied().flatten(),
            findings,
        };
        let extra = extractions
            .iter()
            .filter(|e| e.url == page.url)
            .flat_map(Extraction::fields)
            .collect();
        rows.push(PageRow {
            url: page.url.clone(),
            fields: ctx.fields(),
            extra,
        });
    }
    rows
}

struct Ctx<'a> {
    inputs: &'a SiteInputs,
    index: usize,
    page: &'a CrawledPage,
    graph: &'a graph::Graph,
    assets: &'a HashMap<&'a str, u64>,
    sitemap: Option<&'a BTreeSet<String>>,
    depth: Option<u32>,
    link_score: Option<f64>,
    findings: &'a [Finding],
}

fn s(v: impl Into<String>) -> JsonValue {
    JsonValue::String(v.into())
}

fn opt_s(v: Option<&str>) -> JsonValue {
    v.map_or(JsonValue::Null, s)
}

fn num(v: usize) -> JsonValue {
    JsonValue::Number(v as f64)
}

fn opt_f(v: Option<f64>) -> JsonValue {
    v.map_or(JsonValue::Null, JsonValue::Number)
}

fn scores_json(scores: &Scores) -> JsonValue {
    JsonValue::Object(
        scores
            .iter()
            .map(|(k, v)| ((*k).to_string(), JsonValue::Number(f64::from(*v))))
            .collect(),
    )
}

/// Whether a meta robots or X-Robots-Tag value contains `noindex`.
fn noindex(value: &str) -> bool {
    value
        .split(',')
        .map(|d| d.trim().to_ascii_lowercase())
        .any(|d| d == "noindex" || d == "none")
}

/// Resolved target of a page's canonical link, normalised.
fn canonical_key(page: &CrawledPage) -> Option<String> {
    let raw = page.analysis.canonical.as_deref()?;
    resolve(&page.url, raw).and_then(|t| normalize(&t))
}

fn path_depth(url: &str) -> usize {
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = after_scheme.split_once('/').map_or("", |(_, p)| p);
    let path = path.split(['?', '#']).next().unwrap_or("");
    path.split('/').filter(|seg| !seg.is_empty()).count()
}

/// Internal and external http(s) links out of a page, counted from its anchors.
fn link_counts(page: &CrawledPage) -> (usize, usize) {
    let host = host_of(&page.url);
    let (mut internal, mut external) = (0, 0);
    for attrs in html::tags(&page.html, "a") {
        let Some(href) = html::attr(&attrs, "href") else {
            continue;
        };
        let Some(target) = resolve(&page.url, href) else {
            continue;
        };
        if !target.starts_with("http") {
            continue;
        }
        if host_of(&target) == host {
            internal += 1;
        } else {
            external += 1;
        }
    }
    (internal, external)
}

/// Absolute URLs of the images, scripts and stylesheets a page references.
fn resources(page: &CrawledPage) -> (Vec<(String, bool)>, Vec<String>, Vec<String>) {
    let mut images = Vec::new();
    for attrs in html::tags(&page.html, "img") {
        let has_alt = html::attr(&attrs, "alt").is_some_and(|a| !a.trim().is_empty());
        images.push((html::attr(&attrs, "src").unwrap_or("").to_string(), has_alt));
    }
    let scripts: Vec<String> = html::tags(&page.html, "script")
        .iter()
        .filter_map(|a| html::attr(a, "src").map(str::to_string))
        .collect();
    let sheets: Vec<String> = html::tags(&page.html, "link")
        .iter()
        .filter(|a| {
            html::attr(a, "rel").is_some_and(|r| {
                r.split_ascii_whitespace()
                    .any(|t| t.eq_ignore_ascii_case("stylesheet"))
            })
        })
        .filter_map(|a| html::attr(a, "href").map(str::to_string))
        .collect();
    (images, scripts, sheets)
}

impl Ctx<'_> {
    /// Findings filed under this page.
    fn own(&self) -> impl Iterator<Item = &Finding> {
        self.findings
            .iter()
            .filter(|f| f.url.as_deref() == Some(self.page.url.as_str()))
    }

    /// Why the page is or is not indexable: `(indexable, reason)`.
    fn indexability(&self) -> (bool, String) {
        let p = self.page;
        if !(200..300).contains(&p.status) {
            let why = if p.status == 0 {
                "request failed".to_string()
            } else {
                format!("HTTP {}", p.status)
            };
            return (false, why);
        }
        if p.analysis.robots.as_deref().is_some_and(noindex) {
            return (false, "noindex (meta robots)".to_string());
        }
        if crate::seo_rules::header_of(&p.headers, "x-robots-tag").is_some_and(noindex) {
            return (false, "noindex (X-Robots-Tag)".to_string());
        }
        if let Some(canon) = canonical_key(p) {
            if Some(canon.as_str()) != normalize(&p.url).as_deref() {
                return (false, format!("canonical points to {canon}"));
            }
        }
        (true, String::new())
    }

    /// Redirect chain of this page from the link scan, when the scan traced it.
    fn chain(&self) -> Option<&crate::seo_probe::linkscan::RedirectChain> {
        let own = normalize(&self.page.url)?;
        self.inputs
            .probes
            .linkscan
            .chains
            .iter()
            .find(|c| normalize(&c.start).as_deref() == Some(own.as_str()))
    }

    fn fields(&self) -> Vec<(&'static str, JsonValue)> {
        let p = self.page;
        let a = &p.analysis;
        let html = p.html.as_str();
        let (indexable, why) = self.indexability();
        let visible = html::visible_text(html);
        let text_ratio =
            (!html.is_empty()).then(|| visible.len() as f64 * 100.0 / html.len() as f64);
        let paragraphs = html::paragraphs(html).join(". ");
        let flesch = html::flesch(&paragraphs);
        let link_out = link_counts(p);
        let h1s = html::elements(html, "h1");
        let h2_count = html::elements(html, "h2").len();
        let canon = canonical_key(p);
        let own_key = normalize(&p.url);
        let content_type = crate::seo_rules::header_of(&p.headers, "content-type")
            .map(|v| v.split(';').next().unwrap_or("").trim().to_string());
        let set_cookie = p
            .headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
            .count();
        let (images, scripts, sheets) = resources(p);
        let image_bytes: u64 = images
            .iter()
            .filter_map(|(src, _)| self.asset_bytes(src))
            .sum();
        let script_bytes: u64 = scripts.iter().filter_map(|src| self.asset_bytes(src)).sum();
        let sheet_bytes: u64 = sheets.iter().filter_map(|src| self.asset_bytes(src)).sum();
        let mut json_types: Vec<&str> = a
            .json_ld
            .iter()
            .map(|b| b.type_name.as_str())
            .filter(|t| !t.is_empty())
            .collect();
        json_types.sort_unstable();
        json_types.dedup();
        let keywords = html::keywords(&visible, 5)
            .iter()
            .map(|(w, c)| format!("{w} ({c})"))
            .collect::<Vec<_>>()
            .join(", ");
        let layout = self.inputs.probes.layout.get(self.index);
        let vitals = self.inputs.probes.vitals.get(self.index);
        let chain = self.chain();
        let viewport = layout.and_then(|l| l.viewport_meta.clone()).or_else(|| {
            html::tags(html, "meta").into_iter().find_map(|m| {
                (html::attr(&m, "name")?.eq_ignore_ascii_case("viewport"))
                    .then(|| html::attr(&m, "content").unwrap_or("").to_string())
            })
        });
        let own = self.own().collect::<Vec<_>>();
        let fails = own
            .iter()
            .filter(|f| f.penalized && f.severity == SignalSeverity::Fail)
            .count();
        let warns = own
            .iter()
            .filter(|f| f.penalized && f.severity == SignalSeverity::Warn)
            .count();
        let card = page_card(&p.url, p.status, self.findings);
        let in_sitemap = self.sitemap.map_or(JsonValue::Null, |set| {
            JsonValue::Bool(own_key.as_ref().is_some_and(|k| set.contains(k)))
        });
        let broken_out = self
            .inputs
            .link_targets
            .iter()
            .filter(|t| (t.status == 0 || t.status >= 400) && t.sources.contains(&p.url))
            .count();
        let (redirect_target, redirect_hops) = match chain {
            Some(c) => (opt_s(Some(c.final_url.as_str())), num(c.hops.len())),
            None => (JsonValue::Null, JsonValue::Null),
        };

        vec![
            ("url", s(p.url.as_str())),
            ("final_url", s(p.final_url.as_deref().unwrap_or(&p.url))),
            ("status", num(usize::from(p.status))),
            ("indexable", JsonValue::Bool(indexable)),
            ("indexable_reason", s(why)),
            ("content_type", opt_s(content_type.as_deref())),
            ("https", JsonValue::Bool(p.url.starts_with("https://"))),
            ("protocol", opt_s(p.protocol.as_deref())),
            ("response_ms", num(p.fetch_ms as usize)),
            ("ttfb_ms", opt_f(p.ttfb_ms.map(|v| v as f64))),
            ("html_bytes", num(html.len())),
            ("word_count", num(a.word_count)),
            (
                "text_html_ratio",
                opt_f(text_ratio.map(|r| (r * 100.0).round() / 100.0)),
            ),
            ("title", s(a.title.as_str())),
            ("title_len", num(a.title.chars().count())),
            ("title_px", opt_f(layout.and_then(|l| l.title_px))),
            ("description", s(a.meta_description.as_str())),
            ("description_len", num(a.meta_description.chars().count())),
            (
                "description_px",
                opt_f(layout.and_then(|l| l.description_px)),
            ),
            ("h1", opt_s(h1s.first().map(String::as_str))),
            ("h1_count", num(h1s.len())),
            ("h2_count", num(h2_count)),
            ("canonical", opt_s(a.canonical.as_deref())),
            (
                "canonical_self",
                canon.as_ref().map_or(JsonValue::Null, |c| {
                    JsonValue::Bool(Some(c) == own_key.as_ref())
                }),
            ),
            ("meta_robots", opt_s(a.robots.as_deref())),
            (
                "x_robots_tag",
                opt_s(crate::seo_rules::header_of(&p.headers, "x-robots-tag")),
            ),
            ("lang", opt_s(a.lang.as_deref())),
            ("hreflang_count", num(a.hreflang.len())),
            ("internal_links_out", num(link_out.0)),
            ("external_links_out", num(link_out.1)),
            ("broken_links_out", num(broken_out)),
            (
                "inbound_internal_links",
                num(self.graph.sources.get(self.index).map_or(0, BTreeSet::len)),
            ),
            ("click_depth", opt_f(self.depth.map(f64::from))),
            ("images", num(images.len())),
            (
                "images_without_alt",
                num(images.iter().filter(|(_, alt)| !alt).count()),
            ),
            ("image_bytes", JsonValue::Number(image_bytes as f64)),
            ("scripts", num(scripts.len())),
            ("script_bytes", JsonValue::Number(script_bytes as f64)),
            ("stylesheets", num(sheets.len())),
            ("stylesheet_bytes", JsonValue::Number(sheet_bytes as f64)),
            ("iframes", num(html::tags(html, "iframe").len())),
            ("json_ld_types", s(json_types.join(", "))),
            ("open_graph", JsonValue::Bool(!a.og.is_empty())),
            ("twitter_card", JsonValue::Bool(!a.twitter.is_empty())),
            (
                "readability_flesch",
                opt_f(flesch.map(|f| (f * 10.0).round() / 10.0)),
            ),
            ("readability_class", opt_s(flesch.map(html::flesch_class))),
            ("top_keywords", s(keywords)),
            ("in_sitemap", in_sitemap),
            ("redirect_target", redirect_target),
            ("redirect_hops", redirect_hops),
            ("favicon", opt_s(a.favicon.as_deref())),
            ("viewport_meta", opt_s(viewport.as_deref())),
            ("url_depth", num(path_depth(&p.url))),
            ("set_cookie_count", num(set_cookie)),
            (
                "fcp_ms",
                opt_f(vitals.and_then(|v| v.fcp_ms).map(|v| v as f64)),
            ),
            (
                "lcp_ms",
                opt_f(vitals.and_then(|v| v.lcp_ms).map(|v| v as f64)),
            ),
            ("cls", opt_f(vitals.and_then(|v| v.cls).map(f64::from))),
            (
                "tbt_ms",
                opt_f(vitals.and_then(|v| v.tbt_ms).map(|v| v as f64)),
            ),
            ("score", num(card.score as usize)),
            ("category_scores", scores_json(&card.categories)),
            ("fails", num(fails)),
            ("warns", num(warns)),
            (
                "internal_link_score",
                opt_f(self.link_score.map(|v| (v * 10.0).round() / 10.0)),
            ),
        ]
    }

    /// Body bytes of a referenced resource, when the link scan probed it.
    fn asset_bytes(&self, src: &str) -> Option<u64> {
        let abs = resolve(&self.page.url, src)?;
        self.assets.get(abs.as_str()).copied()
    }
}

/// The column names of the table, in order: the built-in columns, then the extractor columns of
/// the first row (every row has the same extractor columns).
pub fn column_names(rows: &[PageRow]) -> Vec<String> {
    let Some(first) = rows.first() else {
        return Vec::new();
    };
    first
        .fields
        .iter()
        .map(|(k, _)| (*k).to_string())
        .chain(first.extra.iter().map(|(k, _)| k.clone()))
        .collect()
}

/// The table as JSON: `pages_table_columns` names the columns in order, `pages_table` holds the
/// rows as objects.
pub fn to_json(rows: &[PageRow]) -> (JsonValue, JsonValue) {
    let columns: Vec<JsonValue> = column_names(rows)
        .into_iter()
        .map(JsonValue::String)
        .collect();
    let body: Vec<JsonValue> = rows
        .iter()
        .map(|r| {
            let builtin = r.fields.iter().map(|(k, v)| ((*k).to_string(), v.clone()));
            JsonValue::Object(builtin.chain(r.extra.iter().cloned()).collect())
        })
        .collect();
    (JsonValue::Array(columns), JsonValue::Array(body))
}
