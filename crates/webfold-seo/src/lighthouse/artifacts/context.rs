//! What `gather` reads for one page, and the small helpers every artifact group shares: URL
//! resolution, registrable domains, snippets, a document-order walk of the parsed markup, and the
//! gap log. Pure: nothing here opens a socket or reads a file.

use crate::dom::{ChildRef, Document};
use crate::headless::build_dom_tree;
use crate::lighthouse::artifacts::{Fact, Gap};
use crate::lighthouse::Settings;
use crate::seo_audit::{CrawledPage, SiteInputs};
use crate::seo_probe::layoutfacts::LayoutFacts;
use crate::seo_probe::linkscan::LinkScanFacts;
use crate::seo_probe::net::NetFacts;
use crate::seo_probe::render::RenderFacts;
use crate::seo_probe::vitals::VitalsFacts;
use url::Url;

/// Upper bound on elements walked in one document, so a hostile page cannot run the walk away.
const MAX_ELEMENTS: usize = 200_000;

/// Everything one page's artifacts are built from. `dom` is parsed from the rendered DOM when the
/// engine ran, otherwise from the served HTML.
pub(super) struct Ctx<'a> {
    pub inputs: &'a SiteInputs,
    pub page: &'a CrawledPage,
    pub index: usize,
    pub settings: &'a Settings,
    /// Facts of the render collector, only when the page was rendered without error.
    pub render: Option<&'a RenderFacts>,
    /// Facts of the layout collector, only when the page was laid out without error.
    pub layout: Option<&'a LayoutFacts>,
    pub vitals: Option<&'a VitalsFacts>,
    pub linkscan: &'a LinkScanFacts,
    pub net: &'a NetFacts,
    /// The base URL relative references resolve against: the document after redirects.
    pub base: String,
    /// The DOM the element artifacts read.
    pub dom: Document,
    /// The rendered DOM serialised, empty when the page was not rendered.
    pub rendered_html: String,
}

impl<'a> Ctx<'a> {
    /// Build the context for page `index`, or the reason it cannot be built.
    pub(super) fn new(
        inputs: &'a SiteInputs,
        index: usize,
        settings: &'a Settings,
    ) -> Result<Self, String> {
        let page = inputs.pages.get(index).ok_or_else(|| {
            format!(
                "page {index} is out of range ({} pages)",
                inputs.pages.len()
            )
        })?;
        let render = inputs
            .probes
            .render
            .get(index)
            .filter(|r| r.ran && r.error.is_none() && !r.rendered_html.is_empty());
        let layout = inputs
            .probes
            .layout
            .get(index)
            .filter(|l| l.error.is_none() && !l.layout_mode.is_empty());
        let vitals = inputs
            .probes
            .vitals
            .get(index)
            .filter(|v| v.error.is_none());
        let rendered_html = render.map(|r| r.rendered_html.clone()).unwrap_or_default();
        let source = if rendered_html.is_empty() {
            page.html.as_str()
        } else {
            rendered_html.as_str()
        };
        let base = page.final_url.clone().unwrap_or_else(|| page.url.clone());
        let dom = build_dom_tree(source, &base);
        Ok(Self {
            inputs,
            page,
            index,
            settings,
            render,
            layout,
            vitals,
            linkscan: &inputs.probes.linkscan,
            net: &inputs.probes.net,
            dom,
            rendered_html,
            base,
        })
    }

    /// The URL of the document after redirects.
    pub(super) fn main_url(&self) -> &str {
        self.page.final_url.as_deref().unwrap_or(&self.page.url)
    }

    pub(super) fn is_https(&self) -> bool {
        self.main_url().starts_with("https://")
    }

    /// The emulated form factor is mobile (412 x 823 at 1.75) rather than desktop.
    pub(super) fn mobile(&self) -> bool {
        self.settings.form_factor == crate::lighthouse::FormFactor::Mobile
    }

    /// True for the first crawled page, the start URL.
    pub(super) fn is_start_page(&self) -> bool {
        self.index == 0
    }
}

/// Log a missing fact once: the typed fact, then the collector's explanation of what is missing.
pub(super) fn gap(gaps: &mut Vec<Gap>, fact: Fact, detail: &str) {
    if !gaps.iter().any(|g| g.is(fact) && g.detail == detail) {
        gaps.push(Gap::new(fact, detail));
    }
}

/// Log a partial gap: some items of `fact` are missing and the rest stay usable.
pub(super) fn partial_gap(gaps: &mut Vec<Gap>, fact: Fact, detail: &str) {
    if !gaps.iter().any(|g| g.is(fact) && g.detail == detail) {
        gaps.push(Gap::partial(fact, detail));
    }
}

/// Resolve `href` against `base` and drop the fragment. `None` for an empty or unparseable value.
pub(super) fn resolve(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() {
        return None;
    }
    let base = Url::parse(base).ok()?;
    let mut url = base.join(href).ok()?;
    url.set_fragment(None);
    Some(url.to_string())
}

/// The URL without its fragment, as a string.
pub(super) fn without_fragment(url: &str) -> String {
    match url.find('#') {
        Some(i) => url[..i].to_string(),
        None => url.to_string(),
    }
}

/// Two URLs name the same resource when they differ at most by fragment.
pub(super) fn same_resource(a: &str, b: &str) -> bool {
    without_fragment(a) == without_fragment(b)
}

pub(super) fn host_of(url: &str) -> Option<String> {
    Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
}

/// Second-level labels that make a three-label registrable domain (`example.co.uk`).
const TWO_LEVEL_LABELS: [&str; 8] = ["co", "com", "org", "net", "gov", "ac", "edu", "ne"];

/// The registrable domain of a host: the last two labels, or the last three under a common
/// two-level public suffix (`co.uk`, `com.au`). An IP address is its own domain.
pub(super) fn registrable_domain(host: &str) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::IpAddr>().is_ok() {
        return host;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let n = labels.len();
    if n <= 2 {
        return host;
    }
    let two_level = labels[n - 1].len() == 2 && TWO_LEVEL_LABELS.contains(&labels[n - 2]);
    let keep = if two_level { 3 } else { 2 };
    labels[n.saturating_sub(keep)..].join(".")
}

/// True when `url` shares the registrable domain of `main_url`.
pub(super) fn is_first_party(url: &str, main_url: &str) -> bool {
    match (host_of(url), host_of(main_url)) {
        (Some(a), Some(b)) => registrable_domain(&a) == registrable_domain(&b),
        _ => false,
    }
}

/// Cut `s` to at most `max` characters, on a character boundary.
pub(super) fn truncate(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// Collapse runs of whitespace to single spaces and trim.
pub(super) fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The scheme and the URL's path, for matching a URL against a list of names. Lower-cased host.
pub(super) fn url_key(url: &str) -> String {
    match Url::parse(url) {
        Ok(u) => {
            let host = u.host_str().unwrap_or("").to_ascii_lowercase();
            let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
            format!("{}://{host}{port}{}", u.scheme(), u.path())
        }
        Err(_) => url.to_string(),
    }
}

/// One element in document order, with what the walk knows about its position.
#[derive(Clone)]
pub(super) struct Visit {
    pub idx: usize,
    pub in_head: bool,
    pub in_body: bool,
    /// The `lang` in effect for the element, from itself or its nearest ancestor.
    pub lang: Option<String>,
}

/// Every element reachable from the document element, in document order, iteratively and bounded.
pub(super) fn walk(doc: &Document) -> Vec<Visit> {
    let mut out = Vec::new();
    let Some(root) = doc.document_element else {
        return out;
    };
    let mut stack = vec![Visit {
        idx: root,
        in_head: false,
        in_body: false,
        lang: None,
    }];
    while let Some(v) = stack.pop() {
        if out.len() >= MAX_ELEMENTS {
            break;
        }
        let Some(el) = doc.elements.get(v.idx) else {
            continue;
        };
        let name = el.local_name().to_ascii_lowercase();
        let lang = el
            .attr("lang")
            .map(str::to_string)
            .or_else(|| v.lang.clone());
        let mut children = Vec::new();
        for child in el.node.children.iter().rev() {
            if let ChildRef::Element(c) = child {
                children.push(Visit {
                    idx: *c,
                    in_head: v.in_head || name == "head",
                    in_body: v.in_body || name == "body",
                    lang: lang.clone(),
                });
            }
        }
        out.push(Visit { lang, ..v });
        stack.extend(children);
    }
    // The parser allocates elements in source order, so the arena index is the document order.
    out.sort_by_key(|v| v.idx);
    out
}

/// The element's opening tag as written, `<tag attr="value" ...>`, capped at 200 characters.
pub(super) fn opening_tag(doc: &Document, idx: usize) -> String {
    let Some(el) = doc.elements.get(idx) else {
        return String::new();
    };
    let mut s = format!("<{}", el.local_name().to_ascii_lowercase());
    for name in &el.attr_order {
        match el.attr(name) {
            Some(v) if !v.is_empty() => s.push_str(&format!(" {name}=\"{v}\"")),
            _ => s.push_str(&format!(" {name}")),
        }
    }
    s.push('>');
    truncate(&s, 200)
}

/// The element's CSS path, as the layout collector writes it.
pub(super) fn selector(doc: &Document, idx: usize) -> String {
    crate::a11y::css_path(doc, idx)
}

/// `(name, value)` pairs of a header list, looked up case-insensitively, every value in order.
pub(super) fn header_values<'h>(headers: &'h [(String, String)], name: &str) -> Vec<&'h str> {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registrable_domain_handles_two_level_suffixes() {
        assert_eq!(registrable_domain("www.example.com"), "example.com");
        assert_eq!(registrable_domain("example.com"), "example.com");
        assert_eq!(registrable_domain("shop.example.co.uk"), "example.co.uk");
        assert_eq!(registrable_domain("a.b.example.com.au"), "example.com.au");
        assert_eq!(registrable_domain("192.168.0.1"), "192.168.0.1");
    }

    #[test]
    fn first_party_compares_registrable_domains() {
        assert!(is_first_party(
            "https://cdn.site.test/a.js",
            "https://site.test/"
        ));
        assert!(!is_first_party(
            "https://www.googletagmanager.com/gtm.js",
            "https://site.test/"
        ));
    }

    #[test]
    fn resolve_drops_fragment_and_joins() {
        assert_eq!(
            resolve("https://site.test/a/b", "../c.css#x").as_deref(),
            Some("https://site.test/c.css")
        );
        assert_eq!(resolve("https://site.test/", "  "), None);
    }

    #[test]
    fn truncate_keeps_char_boundaries() {
        assert_eq!(truncate("héllo", 2), "hé");
    }
}
