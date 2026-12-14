//! The custom extractor: CSS selectors and search strings run over every crawled page.
//!
//! Selectors use webfold's own DOM and selector matching (`crate::headless::build_dom_tree`,
//! `crate::css::select_all`). A selector that does not parse is rejected before the audit starts.
//! Each selector returns the text of its first `MAX_MATCHES` matches, `MAX_TEXT_CHARS` characters
//! each. A search string is checked case-insensitively against the page's visible text.

use crate::mcp::JsonValue;
use crate::seo_audit::SiteInputs;

use super::html;

/// Matches kept per selector per page.
pub const MAX_MATCHES: usize = 5;
/// Characters kept per matched element.
pub const MAX_TEXT_CHARS: usize = 200;

/// One `--extract name=selector` option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selector {
    pub name: String,
    pub css: String,
}

/// Parse `name=css selector`. The name is everything before the first `=`.
pub fn parse_extract(raw: &str) -> Result<Selector, String> {
    let (name, css) = raw
        .split_once('=')
        .ok_or_else(|| format!("--extract needs NAME=SELECTOR, got {raw:?}"))?;
    let name = name.trim();
    let css = css.trim();
    if name.is_empty() || css.is_empty() {
        return Err(format!("--extract needs NAME=SELECTOR, got {raw:?}"));
    }
    if name.chars().any(|c| c.is_whitespace() || c == ':') {
        return Err(format!(
            "--extract name may not contain spaces or ':': {name:?}"
        ));
    }
    let (_, dropped) = crate::css::parse_selector_list_checked(css);
    if !dropped.is_empty() {
        return Err(format!("--extract selector does not parse: {css:?}"));
    }
    Ok(Selector {
        name: name.to_string(),
        css: css.to_string(),
    })
}

/// Parse one `--search` value: any non-empty text.
pub fn parse_search(raw: &str) -> Result<String, String> {
    if raw.trim().is_empty() {
        return Err("--search needs a non-empty text".to_string());
    }
    Ok(raw.to_string())
}

/// What the extractor found on one page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extraction {
    pub url: String,
    /// Per selector, in option order: the matched texts.
    pub selectors: Vec<(String, Vec<String>)>,
    /// Per search string, in option order: whether it occurs in the visible text.
    pub searches: Vec<(String, bool)>,
}

impl Extraction {
    /// The page's extractor columns as table fields.
    pub fn fields(&self) -> Vec<(String, JsonValue)> {
        let mut out: Vec<(String, JsonValue)> = self
            .selectors
            .iter()
            .map(|(name, values)| {
                (
                    format!("extract:{name}"),
                    JsonValue::String(values.join(" | ")),
                )
            })
            .collect();
        out.extend(
            self.searches
                .iter()
                .map(|(text, found)| (format!("search:{text}"), JsonValue::Bool(*found))),
        );
        out
    }

    /// The extraction as JSON for the report's `extractions` array.
    pub fn to_json(&self) -> JsonValue {
        let selectors = self
            .selectors
            .iter()
            .map(|(name, values)| {
                (
                    name.clone(),
                    JsonValue::Array(values.iter().cloned().map(JsonValue::String).collect()),
                )
            })
            .collect();
        let searches = self
            .searches
            .iter()
            .map(|(text, found)| (text.clone(), JsonValue::Bool(*found)))
            .collect();
        JsonValue::Object(vec![
            ("url".into(), JsonValue::String(self.url.clone())),
            ("extract".into(), JsonValue::Object(selectors)),
            ("search".into(), JsonValue::Object(searches)),
        ])
    }
}

/// Run the selectors and searches over every crawled page with HTML.
pub fn run(inputs: &SiteInputs, selectors: &[Selector], searches: &[String]) -> Vec<Extraction> {
    if selectors.is_empty() && searches.is_empty() {
        return Vec::new();
    }
    inputs
        .pages
        .iter()
        .filter(|p| !p.html.is_empty())
        .map(|page| {
            let doc = (!selectors.is_empty())
                .then(|| crate::headless::build_dom_tree(&page.html, &page.url));
            let selectors = selectors
                .iter()
                .map(|sel| {
                    let values = doc.as_ref().map_or_else(Vec::new, |doc| {
                        crate::css::select_all(doc, &sel.css)
                            .into_iter()
                            .take(MAX_MATCHES)
                            .map(|idx| truncate(&html::collapse(&doc.inner_text(idx))))
                            .collect()
                    });
                    (sel.name.clone(), values)
                })
                .collect();
            let visible = if searches.is_empty() {
                String::new()
            } else {
                html::visible_text(&page.html).to_lowercase()
            };
            let searches = searches
                .iter()
                .map(|text| (text.clone(), visible.contains(&text.to_lowercase())))
                .collect();
            Extraction {
                url: page.url.clone(),
                selectors,
                searches,
            }
        })
        .collect()
}

fn truncate(text: &str) -> String {
    if text.chars().count() <= MAX_TEXT_CHARS {
        return text.to_string();
    }
    text.chars().take(MAX_TEXT_CHARS).collect()
}
