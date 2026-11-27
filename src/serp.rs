//! SERP normalisation shared by the CLI and MCP surfaces.
//!
//! The parser deliberately returns a small, engine-neutral contract.  Engine-specific
//! selectors stay here; callers compare `classification` and the five row fields instead of
//! comparing provider-specific structs.  This is the same boundary used by the OpenSERP
//! conformance fixtures.

use crate::headless::build_dom_tree;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SerpRow {
    pub rank: usize,
    pub absolute_rank: usize,
    pub url: String,
    pub title: String,
    pub snippet: String,
    pub ad: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SerpResponse {
    pub engine: String,
    pub classification: String,
    pub error: Option<String>,
    pub results: Vec<SerpRow>,
}

/// The shape of an engine's result page: which selectors its result cards
/// use.
///
/// This is the parser identity of an HTML engine. The registry binds it to the
/// engine's entry, so the parser an engine is called with is a property of
/// the engine and not of the name a caller happens to type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SerpKind {
    Baidu,
    Bing,
    DuckDuckGo,
    Ecosia,
    Google,
    Yandex,
    Brave,
    Qwant,
    Naver,
    Yahoo,
    Seznam,
    Mojeek,
    Startpage,
    Marginalia,
    /// Any engine whose result card is an element wrapping a heading that owns
    /// the link. Most of the services in the scope are this shape, so they
    /// share one parser instead of one parser each.
    Generic,
}

impl SerpKind {
    /// The kind's name, as the registry and the reports write it.
    pub fn name(self) -> &'static str {
        match self {
            SerpKind::Baidu => "baidu",
            SerpKind::Bing => "bing",
            SerpKind::DuckDuckGo => "duckduckgo",
            SerpKind::Ecosia => "ecosia",
            SerpKind::Google => "google",
            SerpKind::Yandex => "yandex",
            SerpKind::Brave => "brave",
            SerpKind::Qwant => "qwant",
            SerpKind::Naver => "naver",
            SerpKind::Yahoo => "yahoo",
            SerpKind::Seznam => "seznam",
            SerpKind::Mojeek => "mojeek",
            SerpKind::Startpage => "startpage",
            SerpKind::Marginalia => "marginalia",
            SerpKind::Generic => "generic",
        }
    }
}

/// The parser an engine's answers go through, resolved from its name.
///
/// The verticals of a known engine are the same engine with another path, so
/// they parse with the same parser. Every other name with a dash is the
/// generic shape; a name with neither a dash nor an entry is not an engine
/// this layer can parse.
/// Words too common to show that a result is about the query.
const QUERY_STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "are", "was", "how", "what", "why", "who",
    "when", "where", "which", "into", "about", "your", "you", "can", "does", "not", "all",
];

/// How many leading results are checked for the query's words.
const DECOY_WINDOW: usize = 10;

/// The query's content words: lowercase alphanumeric runs of three or more characters that are
/// not stopwords.
fn query_terms(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3 && !QUERY_STOPWORDS.contains(w))
        .map(str::to_owned)
        .collect()
}

/// Whether a result set is about its query: at least one of the first [`DECOY_WINDOW`] results
/// carries one of the query's content words in its title, snippet or URL.
///
/// A search engine that suspects automation can answer with a full, well-formed page of
/// unrelated results (observed: "tokio async runtime" answered with spit-roast hire and iPhone
/// recovery pages). Such a page parses as `results`, so only the content can tell it apart. A
/// query with no content words (all stopwords or short tokens) cannot be judged and passes.
#[must_use]
pub fn mentions_query(query: &str, rows: &[SerpRow]) -> bool {
    let terms = query_terms(query);
    if terms.is_empty() || rows.is_empty() {
        return true;
    }
    rows.iter().take(DECOY_WINDOW).any(|row| {
        let hay = format!("{} {} {}", row.title, row.snippet, row.url).to_lowercase();
        terms.iter().any(|t| hay.contains(t.as_str()))
    })
}

pub fn serp_kind(engine: &str) -> Option<SerpKind> {
    match engine.to_ascii_lowercase().as_str() {
        "baidu" => Some(SerpKind::Baidu),
        "bing" => Some(SerpKind::Bing),
        "duckduckgo" | "ddg" => Some(SerpKind::DuckDuckGo),
        "ecosia" => Some(SerpKind::Ecosia),
        "google" => Some(SerpKind::Google),
        "yandex" => Some(SerpKind::Yandex),
        "brave" => Some(SerpKind::Brave),
        "qwant" => Some(SerpKind::Qwant),
        "naver" => Some(SerpKind::Naver),
        "yahoo" => Some(SerpKind::Yahoo),
        "seznam" => Some(SerpKind::Seznam),
        "mojeek" => Some(SerpKind::Mojeek),
        "startpage" => Some(SerpKind::Startpage),
        "marginalia" => Some(SerpKind::Marginalia),
        // The verticals of a known engine are the same engine with another
        // path, so they parse with the same parser.
        "bing-news" | "bing-images" | "bing-videos" => Some(SerpKind::Bing),
        "duckduckgo-news" | "duckduckgo-images" | "duckduckgo-videos" | "ddg-news"
        | "ddg-images" | "ddg-videos" => Some(SerpKind::DuckDuckGo),
        "google-news" | "google-images" | "google-videos" => Some(SerpKind::Google),
        "qwant-news" | "qwant-images" | "qwant-videos" => Some(SerpKind::Qwant),
        "brave-news" | "brave-images" | "brave-videos" => Some(SerpKind::Brave),
        "yandex-images" | "yandex-videos" | "yandex-music" => Some(SerpKind::Yandex),
        "ecosia-images" => Some(SerpKind::Ecosia),
        "baidu-images" => Some(SerpKind::Baidu),
        // Every other configured service is the generic shape.
        other if other.contains('-') => Some(SerpKind::Generic),
        _ => None,
    }
}

fn kind(engine: &str) -> Result<SerpKind, String> {
    match serp_kind(engine) {
        Some(k) => Ok(k),
        None => Err(format!("unsupported SERP engine: {}", engine.to_ascii_lowercase())),
    }
}

/// Parse one saved or fetched SERP HTML page into the normalized contract.
pub fn normalize(engine: &str, html: &str, base_url: &str) -> Result<SerpResponse, String> {
    normalize_kind(kind(engine)?, engine, html, base_url)
}

/// Parse a SERP page with a known parser.
///
/// The registry binds the parser to the engine's entry, so the caller does not
/// look the kind up by name: the engine's own entry says which page shape it
/// has.
pub fn normalize_kind(
    k: SerpKind,
    engine: &str,
    html: &str,
    base_url: &str,
) -> Result<SerpResponse, String> {
    let lower = html.to_ascii_lowercase();
    let doc = build_dom_tree(html, base_url);
    let roots = result_roots(k, &doc);
    // Result text may discuss CAPTCHAs or contain a noscript fallback. Broad
    // challenge phrases are only evidence when the page has no result cards.
    let captcha = roots.is_empty() && captcha_marker(k, &lower);
    if captcha {
        return Ok(SerpResponse {
            engine: engine.to_ascii_lowercase(),
            classification: "captcha".into(),
            error: Some("captcha detected".into()),
            results: Vec::new(),
        });
    }
    if roots.is_empty() && blocked_marker(k, &lower) {
        return Ok(SerpResponse {
            engine: engine.to_ascii_lowercase(),
            classification: "blocked".into(),
            error: Some("blocked".into()),
            results: Vec::new(),
        });
    }

    let mut rows = Vec::new();
    let mut seen_urls = HashSet::new();
    let mut absolute_rank = 0usize;
    let mut organic_rank = 0usize;
    let mut ad_rank = 0usize;
    for root in roots {
        let Some((url, title, snippet)) = row_fields(k, &doc, root) else {
            continue;
        };
        if url.is_empty() || title.is_empty() {
            continue;
        }
        let url = normalize_url(&url);
        // OpenSERP's contract contains navigable result links.  Search-engine
        // controls and relative query links are deliberately excluded so every
        // engine is compared on the same result boundary.
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        if !seen_urls.insert(url.clone()) {
            continue;
        }
        absolute_rank += 1;
        let ad = is_ad(k, &doc, root);
        if ad {
            ad_rank += 1;
        } else {
            organic_rank += 1;
        }
        rows.push(SerpRow {
            rank: if ad { ad_rank } else { organic_rank },
            absolute_rank,
            url,
            title: clean_text(&title),
            snippet: clean_text(&snippet),
            ad,
        });
    }

    let classification = if rows.is_empty() { "empty" } else { "results" };
    Ok(SerpResponse {
        engine: engine.to_ascii_lowercase(),
        classification: classification.into(),
        error: None,
        results: rows,
    })
}

fn captcha_marker(k: SerpKind, html: &str) -> bool {
    let common = [
        "captcha",
        "g-recaptcha",
        "cf-turnstile",
        "checkboxcaptcha",
        "passmod_dialog-wrapper",
        "human verification",
    ];
    if common.iter().any(|m| html.contains(m)) {
        return true;
    }
    match k {
        SerpKind::Google => [
            "detected unusual traffic",
            "unusual traffic from your computer network",
            "before you continue",
            "not a robot",
            "solve the captcha",
        ]
        .iter()
        .any(|m| html.contains(m)),
        SerpKind::DuckDuckGo => [
            "bots user",
            "bots use duckduckgo too",
            "anomaly",
            "unusual traffic",
        ]
        .iter()
        .any(|m| html.contains(m)),
        SerpKind::Bing => [
            "verify that you are not a robot",
            "enter the characters you see",
        ]
        .iter()
        .any(|m| html.contains(m)),
        _ => false,
    }
}

fn blocked_marker(k: SerpKind, html: &str) -> bool {
    // Google's soft-block fixture is a JS retry iframe with no result cards.  Treat this as a
    // distinct blocked state so a rate limit cannot be reported as a legitimate empty SERP.
    matches!(k, SerpKind::Google)
        && (html.contains("/httpservice/retry/enablejs")
            || (html.contains("<noscript") && !html.contains("tf2cxc")))
}

fn result_roots(k: SerpKind, doc: &crate::dom::Document) -> Vec<usize> {
    all_elements(doc)
        .into_iter()
        .filter(|idx| {
            let element = &doc.elements[*idx];
            match k {
                SerpKind::Baidu => element.tag_name == "div" && element.has_class("c-container"),
                SerpKind::Bing => {
                    element.tag_name == "li"
                        && (element.has_class("b_algo") || element.has_class("b_ad"))
                }
                SerpKind::DuckDuckGo => {
                    (element.tag_name == "article"
                        && matches!(element.attr("data-testid"), Some("result" | "ad")))
                        || element.has_class("result")
                }
                SerpKind::Ecosia => {
                    element.tag_name == "article"
                        && (element.attr("data-test-id") == Some("organic-result")
                            || element.has_class("result"))
                }
                SerpKind::Google => element.has_class("tF2Cxc"),
                SerpKind::Yandex => {
                    element.tag_name == "li"
                        && element.has_class("serp-item")
                        && subtree(doc, *idx).iter().any(|child| {
                            let child = &doc.elements[*child];
                            child.has_class("OrganicTitle-Link")
                                || child.has_class("OrganicTitle-LinkText")
                        })
                }
                SerpKind::Brave => {
                    element.has_class("snippet")
                        && element.attr("data-type").is_some()
                }
                SerpKind::Qwant => {
                    element.tag_name == "article" || element.tag_name == "li"
                }
                SerpKind::Naver => element.tag_name == "li" && element.has_class("bx"),
                SerpKind::Yahoo => element.has_class("algo"),
                SerpKind::Seznam => element.has_class("Serp-item") || element.has_class("result"),
                SerpKind::Mojeek => {
                    element.tag_name == "li"
                        && subtree(doc, *idx).iter().any(|child| {
                            doc.elements[*child].has_class("title")
                        })
                }
                SerpKind::Startpage => element.has_class("w-gl__result"),
                SerpKind::Marginalia => element.has_class("search-result"),
                SerpKind::Generic => {
                    matches!(element.tag_name.as_str(), "div" | "li" | "article" | "section")
                        && subtree(doc, *idx).iter().any(|child_idx| {
                            let child = &doc.elements[*child_idx];
                            matches!(child.tag_name.as_str(), "h2" | "h3")
                                && subtree(doc, *child_idx).iter().any(|link_idx| {
                                    let link = &doc.elements[*link_idx];
                                    link.tag_name == "a"
                                        && link.attr("href").is_some_and(|h| {
                                            h.starts_with("http://") || h.starts_with("https://")
                                        })
                                })
                        })
                }
            }
        })
        .collect()
}

fn row_fields(
    k: SerpKind,
    doc: &crate::dom::Document,
    root: usize,
) -> Option<(String, String, String)> {
    let nodes = subtree(doc, root);
    let anchor = nodes
        .iter()
        .copied()
        .find(|idx| {
            doc.elements
                .get(*idx)
                .map(|e| {
                    e.tag_name == "a"
                        && e.attr("href")
                            .is_some_and(|h| h.starts_with("http://") || h.starts_with("https://"))
                })
                .unwrap_or(false)
        })
        .or_else(|| {
            nodes.iter().copied().find(|idx| {
                doc.elements
                    .get(*idx)
                    .map(|e| e.tag_name == "a" && e.attr("href").is_some_and(|h| !h.is_empty()))
                    .unwrap_or(false)
            })
        })?;
    let title_classes: &[&str] = match k {
        SerpKind::Google => &[],
        SerpKind::Ecosia => &["result-title__heading"],
        SerpKind::Yandex => &["OrganicTitle-LinkText"],
        SerpKind::Mojeek => &["title"],
        SerpKind::Brave => &["title"],
        _ => &[],
    };
    let title_match = |idx: usize, tag: &str| {
        let e = &doc.elements[idx];
        e.tag_name == tag
            && (title_classes.is_empty() || title_classes.iter().any(|c| e.has_class(c)))
    };
    let title_idx = if matches!(k, SerpKind::Google) {
        nodes
            .iter()
            .copied()
            .find(|idx| title_match(*idx, "h3"))
            .or_else(|| nodes.iter().copied().find(|idx| title_match(*idx, "h2")))
    } else {
        nodes
            .iter()
            .copied()
            .find(|idx| title_match(*idx, "h2"))
            .or_else(|| nodes.iter().copied().find(|idx| title_match(*idx, "h3")))
    };
    let title_idx = title_idx.or(Some(anchor))?;
    // Prefer the link belonging to the heading over menu/favicon links before it.
    let heading_link = nodes
        .iter()
        .copied()
        .find(|idx| {
            doc.elements[*idx].tag_name == "a"
                && doc.elements[*idx].attr("href").is_some()
                && (subtree(doc, *idx).contains(&title_idx)
                    || subtree(doc, title_idx).contains(idx))
        })
        .unwrap_or(anchor);
    let url = doc.elements[heading_link]
        .attr("href")
        .unwrap_or("")
        .to_string();
    if url.starts_with("javascript:") || url.starts_with('#') {
        return None;
    }
    let title = doc.inner_text(title_idx);
    let snippet_classes: &[&str] = match k {
        SerpKind::Baidu => &["c-abstract", "text_2NOr6"],
        SerpKind::Bing => &["b_caption"],
        SerpKind::DuckDuckGo => &["result__snippet", "result__body"],
        SerpKind::Ecosia => &["result__description", "web-result__description"],
        SerpKind::Google => &["VwiC3b"],
        SerpKind::Yandex => &["OrganicTextContentSpan", "OrganicText"],
        SerpKind::Brave => &["snippet-description", "snippet-content"],
        SerpKind::Qwant => &["content--text"],
        SerpKind::Naver => &["total_dsc", "dsc_wrap"],
        SerpKind::Yahoo => &["compText", "fc-falcon"],
        SerpKind::Seznam => &["SResult-desc"],
        SerpKind::Mojeek => &["s"],
        SerpKind::Startpage => &["w-gl__description"],
        SerpKind::Marginalia => &["description"],
        SerpKind::Generic => &[],
    };
    let snippet_idx = nodes.iter().copied().find(|idx| {
        let e = &doc.elements[*idx];
        snippet_classes.iter().any(|c| e.has_class(c))
            || class_prefix(e, "summary-gap_")
            || class_prefix(e, "content-right_")
            || e.attr("data-result") == Some("snippet")
    });
    let snippet = snippet_idx
        .map(|idx| doc.inner_text(idx))
        .unwrap_or_default();
    Some((url, title, snippet))
}

fn is_ad(k: SerpKind, doc: &crate::dom::Document, root: usize) -> bool {
    let nodes = subtree(doc, root);
    nodes.iter().any(|idx| {
        let e = &doc.elements[*idx];
        match k {
            SerpKind::Bing => e.has_class("b_ad"),
            SerpKind::DuckDuckGo => e.has_class("ad") || e.attr("data-testid") == Some("ad"),
            SerpKind::Ecosia => e.has_class("mainline__result-ad"),
            SerpKind::Yandex => {
                e.has_class("serp-adv-item") || e.attr("data-fast-name") == Some("serp-adv")
            }
            SerpKind::Google => e.has_class("data-text-ad"),
            SerpKind::Baidu => e.has_class("ec-tuiguang") || e.attr("data-tuiguang").is_some(),
            _ => false,
        }
    })
}

fn subtree(doc: &crate::dom::Document, root: usize) -> Vec<usize> {
    let mut out = vec![root];
    doc.walk_children(root, &mut |idx, _| out.push(idx));
    out
}

fn all_elements(doc: &crate::dom::Document) -> Vec<usize> {
    // The lightweight HTML parser keeps every parsed element in the arena.  A
    // malformed page can contain multiple top-level fragments (common in saved
    // SERP captures), so walking only `document_element` would silently lose
    // result cards after the last unbalanced tag.
    (0..doc.elements.len()).collect()
}

fn class_prefix(element: &crate::dom::Element, prefix: &str) -> bool {
    element.attr("class").is_some_and(|classes| {
        classes
            .split_whitespace()
            .any(|class| class.starts_with(prefix))
    })
}

fn clean_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn normalize_url(value: &str) -> String {
    let value = value.trim();
    let value = value.split('#').next().unwrap_or(value);
    let absolute = if value.starts_with("//") {
        format!("https:{value}")
    } else {
        value.to_string()
    };
    // DuckDuckGo's live HTML currently wraps result URLs in protocol-relative
    // /l/?uddg= links. Decode the destination before deduplication and ranking.
    if absolute.starts_with("https://duckduckgo.com/l/") {
        if let Some(encoded) = absolute.split("uddg=").nth(1) {
            let encoded = encoded.split('&').next().unwrap_or(encoded);
            let decoded = percent_decode(encoded);
            if decoded.starts_with("https://") || decoded.starts_with("http://") {
                return decoded;
            }
        }
    }
    // Bing wraps result links as /ck/a?...&u=a1<base64url of the destination>. Unwrap them so the
    // same page from two engines has one URL.
    if let Some(dest) = bing_redirect_target(&absolute) {
        return normalize_url(&dest);
    }
    let value = absolute.as_str();
    if let Some((scheme, rest)) = value.split_once("://") {
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let authority = authority.to_ascii_lowercase();
        let suffix = if path.is_empty() {
            String::new()
        } else {
            format!("/{path}")
        };
        format!("{}://{}{}", scheme.to_ascii_lowercase(), authority, suffix)
    } else {
        value.to_string()
    }
}

/// Destination of a Bing `/ck/a` tracking link, if `url` is one and decodes to an http(s) URL.
fn bing_redirect_target(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://www.bing.com/ck/a?")
        .or_else(|| url.strip_prefix("https://bing.com/ck/a?"))?;
    let u = rest.split('&').find_map(|kv| kv.strip_prefix("u="))?;
    let payload = u.strip_prefix("a1")?;
    let bytes = base64url_decode(payload)?;
    let dest = String::from_utf8(bytes).ok()?;
    (dest.starts_with("https://") || dest.starts_with("http://")).then_some(dest)
}

/// RFC 4648 base64url without padding; `None` on any byte outside the alphabet.
fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in input.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(a), Some(b)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            ) {
                out.push(((a << 4) | b) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_engine_name_resolves_to_the_page_shape_it_has() {
        assert_eq!(serp_kind("google"), Some(SerpKind::Google));
        assert_eq!(serp_kind("GOOGLE"), Some(SerpKind::Google));
        // A vertical of an engine is that engine with another path.
        assert_eq!(serp_kind("google-images"), Some(SerpKind::Google));
        assert_eq!(serp_kind("bing-videos"), Some(SerpKind::Bing));
        assert_eq!(serp_kind("ddg"), Some(SerpKind::DuckDuckGo));
        // Every other configured service is the generic shape.
        assert_eq!(serp_kind("fastbot"), None);
        assert_eq!(serp_kind("some-other-service"), Some(SerpKind::Generic));
        assert_eq!(SerpKind::Marginalia.name(), "marginalia");
    }

    #[test]
    fn the_parser_reads_the_page_shape_it_is_given() {
        // One body, two shapes: the parser that is handed the page decides
        // what is a result. This is what the registry's binding does.
        let html = r#"<html><body>
            <div class="tF2Cxc"><h3><a href="https://google.test/a">Google</a></h3>
            <div class="VwiC3b">A snippet.</div></div>
            <li class="b_algo"><h2><a href="https://bing.test/a">Bing</a></h2>
            <div class="b_caption">A snippet.</div></li>
        </body></html>"#;
        let google = normalize_kind(SerpKind::Google, "google", html, "https://google.test").unwrap();
        assert_eq!(google.results.len(), 1);
        assert_eq!(google.results[0].url, "https://google.test/a");
        let bing = normalize_kind(SerpKind::Bing, "bing", html, "https://bing.test").unwrap();
        assert_eq!(bing.results.len(), 1);
        assert_eq!(bing.results[0].url, "https://bing.test/a");
        // The generic shape knows no class names: it reads every card whose
        // heading owns the link. That is why an engine's own shape is bound
        // to it and the generic one is not.
        let generic =
            normalize_kind(SerpKind::Generic, "other", html, "https://other.test").unwrap();
        assert_eq!(generic.results.len(), 2);
        assert_eq!(generic.results[0].url, "https://google.test/a");
        assert_eq!(generic.results[1].url, "https://bing.test/a");
    }

    #[test]
    fn decodes_live_duckduckgo_redirect() {
        assert_eq!(
            normalize_url(
                "//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa%3Fx%3D1&amp;rut=abc"
            ),
            "https://example.com/a?x=1"
        );
    }

    #[test]
    fn result_text_and_noscript_are_not_challenges() {
        let html = r#"<html><body><noscript>Use JS for more features</noscript>
        <div class="tF2Cxc"><a href="https://menu.test">Menu</a>
        <a href="https://article.test"><h3>How CAPTCHA works</h3></a>
        <div class="VwiC3b">Human verification and unusual traffic explained.</div></div></body></html>"#;
        let out = normalize("google", html, "https://google.test").unwrap();
        assert_eq!(out.classification, "results");
        assert_eq!(out.results[0].url, "https://article.test");
    }

    #[test]
    fn ad_and_organic_ranks_are_independent_and_ordered() {
        let html = r#"<body><article data-testid="ad"><h2><a href="https://ad.test/a">Ad1</a></h2></article>
        <article data-testid="result"><h2><a href="https://organic.test/a">Organic1</a></h2></article>
        <article data-testid="ad"><h2><a href="https://ad.test/b">Ad2</a></h2></article>
        <article data-testid="result"><h2><a href="https://organic.test/b">Organic2</a></h2></article></body>"#;
        let out = normalize("duckduckgo", html, "https://ddg.test").unwrap();
        assert_eq!(
            out.results
                .iter()
                .map(|r| (r.rank, r.absolute_rank, r.ad))
                .collect::<Vec<_>>(),
            vec![(1, 1, true), (1, 2, false), (2, 3, true), (2, 4, false)]
        );
    }

    #[test]
    fn malformed_empty_and_unknown_inputs_are_explicit() {
        assert!(normalize("unknown", "", "https://example.test").is_err());
        assert_eq!(
            normalize("google", "", "https://example.test")
                .unwrap()
                .classification,
            "empty"
        );
        let html = "<div class='result'><h2><a href='javascript:bad'>Bad</a></h2></div>";
        assert!(normalize("ddg", html, "https://ddg.test")
            .unwrap()
            .results
            .is_empty());
        let html = "<div class='result'><h2><a href='https://a.test'>Café 東京</a></h2></div>";
        assert_eq!(
            normalize("ddg", html, "https://ddg.test").unwrap().results[0].title,
            "Café 東京"
        );
    }

    #[test]
    fn classifies_google_soft_block() {
        let out = normalize("google", "<html><body><noscript><iframe src='/httpservice/retry/enablejs'></iframe></noscript></body></html>", "https://google.test").unwrap();
        assert_eq!(out.classification, "blocked");
    }

    #[test]
    fn emits_neutral_row_contract() {
        let html = r#"<html><body><div class='result'><h2><a href='HTTP://Example.TEST/a#x'>Title</a></h2><div class='result__snippet'>Snippet</div></div></body></html>"#;
        let out = normalize("duckduckgo", html, "https://ddg.test").unwrap();
        assert_eq!(out.results[0].url, "http://example.test/a");
        assert_eq!(out.results[0].rank, 1);
    }

    #[test]
    fn bing_tracking_links_are_unwrapped_to_the_destination() {
        let wrapped = "https://www.bing.com/ck/a?!&&p=abc&ptn=3&ver=2&hsh=4&u=a1aHR0cHM6Ly9ydXN0LmZhY2VwdW5jaC5jb20v&ntb=1";
        assert_eq!(normalize_url(wrapped), "https://rust.facepunch.com");
        // not a Bing redirect, or a payload that is not a URL: left as it was
        assert_eq!(
            normalize_url("https://www.bing.com/search?q=x"),
            "https://www.bing.com/search?q=x"
        );
        assert_eq!(base64url_decode("a"), Some(vec![]));
        assert!(base64url_decode("a*b").is_none());
    }

    // ── captcha classification (the dogfooded Gap #3) ────────────────────────
    //
    // The CLI `search` subcommand falls through DDG → Bing → Ecosia on a
    // captcha result. The classification itself is the gate; these tests pin
    // the markers so a regression in the parser cannot silently make the
    // captcha chain false-positive (results when it should be captcha) or
    // false-negative (captcha when results are present).

    #[test]
    fn ddg_anomaly_bot_check_is_captcha() {
        // What DDG actually returns on the second call from the same IP in a
        // short window: an "Anomaly detected" page with the bots-use-DDG-too
        // boilerplate. Captcha, no result cards.
        let html = r#"<html><body>
            <h1>Unfortunately, bots use DuckDuckGo too.</h1>
            <p>Our system has detected unusual traffic from your IP address.</p>
            <p>To continue, please complete the following captcha.</p>
        </body></html>"#;
        let out = normalize("duckduckgo", html, "https://ddg.test").unwrap();
        assert_eq!(out.classification, "captcha");
        assert_eq!(out.error.as_deref(), Some("captcha detected"));
        assert!(out.results.is_empty());
    }

    #[test]
    fn bing_robot_check_is_captcha() {
        // Bing's "verify that you are not a robot" challenge.
        let html = r#"<html><body>
            <h1>Please verify that you are not a robot</h1>
            <p>Enter the characters you see below to continue.</p>
        </body></html>"#;
        let out = normalize("bing", html, "https://bing.test").unwrap();
        assert_eq!(out.classification, "captcha");
        assert!(out.results.is_empty());
    }

    #[test]
    fn common_captcha_marker_trips_ecosia() {
        // Ecosia has no engine-specific marker table; the common
        // `cf-turnstile` string is enough to flip it to captcha.
        let html = r#"<html><body>
            <div class="cf-turnstile" data-sitekey="x"></div>
            <h1>Please complete the security check.</h1>
        </body></html>"#;
        let out = normalize("ecosia", html, "https://ecosia.test").unwrap();
        assert_eq!(out.classification, "captcha");
    }

    #[test]
    fn ddg_article_about_captcha_is_not_a_captcha() {
        // Regression guard: the captcha marker is content-aware, not a
        // substring match. An organic result whose text MENTIONS captcha
        // must still be classified as results.
        let html = r#"<html><body>
            <article data-testid="result">
                <h2><a href="https://article.test">How CAPTCHA works</a></h2>
                <div class="result__snippet">CAPTCHA explained for normal humans.</div>
            </article>
        </body></html>"#;
        let out = normalize("duckduckgo", html, "https://ddg.test").unwrap();
        assert_eq!(out.classification, "results");
        assert_eq!(out.results[0].url, "https://article.test");
    }
}

#[cfg(test)]
mod decoy_tests {
    use super::*;

    fn row(title: &str, snippet: &str, url: &str) -> SerpRow {
        SerpRow {
            rank: 1,
            absolute_rank: 1,
            url: url.to_owned(),
            title: title.to_owned(),
            snippet: snippet.to_owned(),
            ad: false,
        }
    }

    /// The three decoy sets Bing actually returned for these queries (titles as observed).
    #[test]
    fn the_observed_decoys_are_rejected() {
        let spit = [
            row("SpitRoastHireMelbourne | Roasters, Meat & Cooking", "Hire a spit roaster", "https://example.com/hire"),
            row("Spit and Smoker Hire", "Packages", "https://example.com/smoker"),
        ];
        assert!(!mentions_query("tokio async runtime", &spit));
        let iphone = [row("my iphone was stolen and he disabled FIND MY", "", "https://support.example.com/a")];
        assert!(!mentions_query("tokio async runtime", &iphone));
        let appliances = [row("The Good Guys - Leading Appliance Retailer", "Fridges and freezers", "https://goodguys.example/")];
        assert!(!mentions_query("zero-one law one-shot identification", &appliances));
    }

    #[test]
    fn a_real_result_set_passes_on_any_content_word() {
        let rows = [
            row("Rust docs", "unrelated", "https://example.com/a"),
            row("Tokio - An asynchronous Rust runtime", "", "https://tokio.rs/"),
        ];
        assert!(mentions_query("tokio async runtime", &rows));
        // The word may be only in the URL.
        assert!(mentions_query("tokio", &[row("Home", "", "https://tokio.rs/")]));
    }

    #[test]
    fn only_the_leading_window_counts() {
        let mut rows: Vec<SerpRow> = (0..DECOY_WINDOW).map(|i| row(&format!("junk {i}"), "", "https://x.example/")).collect();
        rows.push(row("tokio", "", "https://tokio.rs/"));
        assert!(!mentions_query("tokio", &rows), "a match past the window is not evidence");
    }

    #[test]
    fn a_query_with_no_content_words_cannot_be_judged() {
        assert!(mentions_query("how to be", &[row("anything", "", "https://x.example/")]));
        assert!(mentions_query("", &[row("anything", "", "https://x.example/")]));
        assert!(mentions_query("tokio", &[]), "an empty set is the empty case, not the decoy case");
    }
}
