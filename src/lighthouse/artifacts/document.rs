//! The document's own artifacts: its URLs, viewport, doctype, the meta, link, anchor and iframe
//! elements of the markup (the rendered DOM when the engine ran, otherwise the served HTML), DOM
//! statistics, and the text files fetched from the origin.

use super::context::{
    collapse_ws, gap, opening_tag, resolve, selector, truncate, walk, Ctx, Visit,
};
use super::{facts, Gap};
use super::{
    AnchorElement, Doctype, DomStats, FetchedText, IframeElement, LinkElement, MetaElement,
    UrlArtifact, ViewportDimensions,
};
use crate::seo_rules::Probe;

/// The User-Agent webfold sends by default.
pub(super) const HOST_USER_AGENT: &str = crate::fetch::native::robots_policy::ROBOTS_USER_AGENT;

pub(super) fn url_artifact(cx: &Ctx<'_>) -> UrlArtifact {
    UrlArtifact {
        requested_url: cx.page.url.clone(),
        main_document_url: cx.main_url().to_string(),
        final_displayed_url: cx.main_url().to_string(),
    }
}

/// The emulated viewport: 412 x 823 at 1.75 for mobile, 1350 x 940 at 1 for desktop.
pub(super) fn viewport(cx: &Ctx<'_>) -> ViewportDimensions {
    if cx.mobile() {
        ViewportDimensions {
            inner_width: 412,
            inner_height: 823,
            device_pixel_ratio: 1.75,
        }
    } else {
        ViewportDimensions {
            inner_width: 1350,
            inner_height: 940,
            device_pixel_ratio: 1.0,
        }
    }
}

/// The doctype of the served HTML. The layout collector's parse is used when it ran, because it
/// knows the quirks table; otherwise the name and identifiers are read here and the compat mode
/// is read only for the standards doctype.
pub(super) fn doctype(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> Option<Doctype> {
    if let Some(d) = cx.layout.and_then(|l| l.doctype.as_ref()) {
        return Some(Doctype {
            name: d.name.clone(),
            public_id: d.public_id.clone(),
            system_id: d.system_id.clone(),
            document_compat_mode: if d.quirks_mode {
                "BackCompat".to_string()
            } else {
                "CSS1Compat".to_string()
            },
        });
    }
    let parsed = parse_doctype(&cx.page.html)?;
    if parsed.name == "html" && parsed.public_id.is_empty() && parsed.system_id.is_empty() {
        return Some(Doctype {
            document_compat_mode: "CSS1Compat".to_string(),
            ..parsed
        });
    }
    gap(
        gaps,
        facts::DOCTYPE_COMPAT,
        "the compat mode of a non-standard doctype needs the layout collector's quirks table, which did not run",
    );
    Some(parsed)
}

/// Read `<!DOCTYPE name PUBLIC "pid" "sid">` or `SYSTEM "sid"` from the start of the document.
fn parse_doctype(html: &str) -> Option<Doctype> {
    let head: String = html.chars().take(4096).collect();
    let lower = head.to_ascii_lowercase();
    let start = lower.find("<!doctype")?;
    let end = head[start..].find('>').map(|e| start + e)?;
    let body = &head[start + "<!doctype".len()..end];
    let mut parts = tokenize_doctype(body).into_iter();
    let name = parts.next().unwrap_or_default().to_ascii_lowercase();
    let mut public_id = String::new();
    let mut system_id = String::new();
    match parts.next().map(|t| t.to_ascii_uppercase()).as_deref() {
        Some("PUBLIC") => {
            public_id = parts.next().unwrap_or_default();
            system_id = parts.next().unwrap_or_default();
        }
        Some("SYSTEM") => system_id = parts.next().unwrap_or_default(),
        _ => {}
    }
    Some(Doctype {
        name,
        public_id,
        system_id,
        document_compat_mode: String::new(),
    })
}

/// Split a doctype body into words, where a quoted run is one word with its quotes removed.
fn tokenize_doctype(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for c in body.chars() {
        match quote {
            Some(q) if c == q => {
                out.push(std::mem::take(&mut cur));
                quote = None;
            }
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
            }
            None if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn attr_opt(el: &crate::dom::Element, name: &str) -> Option<String> {
    el.attr(name).map(str::to_string)
}

/// The `meta` elements of the document, in document order.
pub(super) fn meta_elements(cx: &Ctx<'_>) -> Vec<MetaElement> {
    let mut out = Vec::new();
    for visit in walk(&cx.dom) {
        let Some(el) = cx.dom.elements.get(visit.idx) else {
            continue;
        };
        if el.local_name().eq_ignore_ascii_case("meta") {
            out.push(MetaElement {
                name: attr_opt(el, "name"),
                http_equiv: attr_opt(el, "http-equiv"),
                property: attr_opt(el, "property"),
                charset: attr_opt(el, "charset"),
                content: attr_opt(el, "content"),
                selector: selector(&cx.dom, visit.idx),
            });
        }
    }
    out
}

/// The `link` elements of the head and body, then the `Link:` response headers.
pub(super) fn link_elements(cx: &Ctx<'_>) -> Vec<LinkElement> {
    let base = cx.base.clone();
    let mut out = Vec::new();
    for visit in walk(&cx.dom) {
        let Some(el) = cx.dom.elements.get(visit.idx) else {
            continue;
        };
        if !el.local_name().eq_ignore_ascii_case("link") {
            continue;
        }
        let href_raw = attr_opt(el, "href");
        out.push(LinkElement {
            rel: el.attr("rel").unwrap_or("").trim().to_ascii_lowercase(),
            href: href_raw.as_deref().and_then(|h| resolve(&base, h)),
            href_raw,
            hreflang: attr_opt(el, "hreflang"),
            as_attr: attr_opt(el, "as"),
            crossorigin: attr_opt(el, "crossorigin"),
            media: attr_opt(el, "media"),
            fetchpriority: attr_opt(el, "fetchpriority"),
            source: if visit.in_head { "head" } else { "body" },
            selector: selector(&cx.dom, visit.idx),
        });
    }
    for value in super::context::header_values(&cx.page.headers, "link") {
        for entry in value.split(',') {
            if let Some(link) = parse_link_header(entry, &base) {
                out.push(link);
            }
        }
    }
    out
}

/// One `Link:` header entry: `<url>; rel=preload; as=font; crossorigin`.
fn parse_link_header(entry: &str, base: &str) -> Option<LinkElement> {
    let entry = entry.trim();
    let rest = entry.strip_prefix('<')?;
    let close = rest.find('>')?;
    let href_raw = rest[..close].to_string();
    let mut link = LinkElement {
        href: resolve(base, &href_raw),
        href_raw: Some(href_raw),
        source: "headers",
        ..LinkElement::default()
    };
    for param in rest[close + 1..].split(';').map(str::trim) {
        let Some((key, value)) = param.split_once('=') else {
            if param.eq_ignore_ascii_case("crossorigin") {
                link.crossorigin = Some("anonymous".to_string());
            }
            continue;
        };
        let value = value.trim().trim_matches('"').to_string();
        match key.trim().to_ascii_lowercase().as_str() {
            "rel" => link.rel = value.to_ascii_lowercase(),
            "as" => link.as_attr = Some(value.to_ascii_lowercase()),
            "hreflang" => link.hreflang = Some(value),
            "media" => link.media = Some(value),
            "fetchpriority" => link.fetchpriority = Some(value.to_ascii_lowercase()),
            _ => {}
        }
    }
    Some(link)
}

/// The `a` elements of the document. Listeners are the `on*` attributes, and the watched events
/// the render collector saw registered with `addEventListener` on the same anchor (matched by the
/// anchor's position among the `a` elements).
pub(super) fn anchor_elements(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> Vec<AnchorElement> {
    let base = cx.base.clone();
    let mut out = Vec::new();
    let mut ordinal = 0usize;
    for visit in walk(&cx.dom) {
        let Some(el) = cx.dom.elements.get(visit.idx) else {
            continue;
        };
        if !el.local_name().eq_ignore_ascii_case("a") {
            continue;
        }
        let this = ordinal;
        ordinal += 1;
        let raw = el.attr("href").unwrap_or("").to_string();
        let mut listeners: Vec<String> = el
            .attr_order
            .iter()
            .filter_map(|n| n.strip_prefix("on"))
            .filter(|e| !e.is_empty())
            .map(str::to_string)
            .collect();
        if let Some(render) = cx.render {
            for l in render.listeners.iter().filter(|l| {
                l.tag_ordinal == Some(this) && l.selector.split('#').next() == Some("a")
            }) {
                if !listeners.contains(&l.event) {
                    listeners.push(l.event.clone());
                }
            }
        }
        out.push(AnchorElement {
            href: resolve(&base, &raw).unwrap_or_default(),
            raw_href: raw,
            text: truncate(&collapse_ws(&cx.dom.inner_text(visit.idx)), 300),
            rel: el.attr("rel").unwrap_or("").to_string(),
            role: attr_opt(el, "role"),
            name: attr_opt(el, "name"),
            id: attr_opt(el, "id"),
            target: attr_opt(el, "target"),
            onclick: attr_opt(el, "onclick"),
            has_href: el.attr("href").is_some(),
            attribute_names: el
                .attr_order
                .iter()
                .map(|n| n.to_ascii_lowercase())
                .collect(),
            text_lang: visit.lang.clone(),
            listeners,
            selector: selector(&cx.dom, visit.idx),
            snippet: opening_tag(&cx.dom, visit.idx),
        });
    }
    if !out.is_empty() {
        match cx.render {
            None => gap(
                gaps,
                facts::ANCHOR_LISTENERS,
                "the page was not rendered, so listeners added with addEventListener are not known",
            ),
            Some(render) if render.listeners_truncated => gap(
                gaps,
                facts::ANCHOR_LISTENERS,
                "the listener scan stopped at its element cap, so later anchors' addEventListener calls are not known",
            ),
            Some(_) => {}
        }
    }
    out
}

/// The `iframe` elements of the document.
pub(super) fn iframe_elements(cx: &Ctx<'_>) -> Vec<IframeElement> {
    let base = cx.base.clone();
    let mut out = Vec::new();
    for visit in walk(&cx.dom) {
        let Some(el) = cx.dom.elements.get(visit.idx) else {
            continue;
        };
        if !el.local_name().eq_ignore_ascii_case("iframe") {
            continue;
        }
        let raw = el.attr("src").unwrap_or("").to_string();
        out.push(IframeElement {
            src: resolve(&base, &raw).unwrap_or(raw),
            title: attr_opt(el, "title").filter(|t| !t.is_empty()),
            loading: attr_opt(el, "loading").map(|l| l.to_ascii_lowercase()),
            selector: selector(&cx.dom, visit.idx),
        });
    }
    out
}

/// Element counts and the deepest and widest elements, over the whole document.
pub(super) fn dom_stats(cx: &Ctx<'_>) -> DomStats {
    let mut stats = DomStats::default();
    let Some(root) = cx.dom.document_element else {
        return stats;
    };
    // (element, depth): depth counts `<html>` as 1.
    let mut stack = vec![(root, 1usize)];
    // The walk marks the children of `<body>` as in the body, not the body itself.
    let visits: Vec<Visit> = walk(&cx.dom);
    stats.total_body_elements = visits.iter().filter(|v| v.in_body).count();
    while let Some((idx, depth)) = stack.pop() {
        let Some(el) = cx.dom.elements.get(idx) else {
            continue;
        };
        let children: Vec<usize> = el
            .node
            .children
            .iter()
            .filter_map(|c| match c {
                crate::dom::ChildRef::Element(e) => Some(*e),
                crate::dom::ChildRef::Text(_) => None,
            })
            .collect();
        if depth > stats.max_depth {
            stats.max_depth = depth;
            stats.max_depth_selector = Some(selector(&cx.dom, idx));
        }
        if children.len() > stats.max_children {
            stats.max_children = children.len();
            stats.max_children_selector = Some(selector(&cx.dom, idx));
        }
        for child in children {
            stack.push((child, depth + 1));
        }
    }
    stats
}

/// A text file fetched from the origin by a probe: the status, body and type of its response.
fn fetched(probe: &Probe) -> FetchedText {
    let ok = (200..300).contains(&probe.status);
    FetchedText {
        status: probe.status,
        content: if ok { Some(probe.body.clone()) } else { None },
        content_type: probe.header("content-type").map(str::to_string),
        url: probe.url.clone(),
        error: None,
    }
}

/// `robots.txt`: the probe when it was made, else the crawl's copy (served with 2xx).
pub(super) fn robots_txt(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> FetchedText {
    if let Some(p) = &cx.inputs.probes.robots {
        return fetched(p);
    }
    if let Some(body) = &cx.inputs.robots_txt {
        return FetchedText {
            status: 200,
            content: Some(body.clone()),
            content_type: None,
            url: String::new(),
            error: None,
        };
    }
    gap(
        gaps,
        facts::ROBOTS_REQUEST,
        "the robots.txt request was not made",
    );
    FetchedText {
        error: Some("robots.txt was not requested".to_string()),
        ..FetchedText::default()
    }
}

/// `llms.txt`: the probe when it was made, else the crawl's existence flag.
pub(super) fn llms_txt(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> FetchedText {
    if let Some(p) = &cx.inputs.probes.llms_txt {
        return fetched(p);
    }
    if cx.inputs.llms_txt {
        gap(
            gaps,
            facts::LLMS_BODY,
            "the llms.txt body was not kept, only that it exists",
        );
        return FetchedText {
            status: 200,
            ..FetchedText::default()
        };
    }
    gap(
        gaps,
        facts::LLMS_REQUEST,
        "the llms.txt request was not made",
    );
    FetchedText::default()
}

/// The agent discovery document: `/.well-known/agents.json`, as the network collector probed it.
pub(super) fn agent_resource_discovery(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> Option<FetchedText> {
    let probe = cx
        .net
        .well_known
        .iter()
        .find(|w| w.url.ends_with("/.well-known/agents.json"));
    match probe {
        Some(w) => Some(FetchedText {
            status: w.status,
            content: if (200..300).contains(&w.status) {
                Some(w.body_prefix.clone())
            } else {
                None
            },
            content_type: w.content_type.clone(),
            url: w.url.clone(),
            error: w.error.clone(),
        }),
        None => {
            if cx.net.elapsed_ms == 0 {
                gap(
                    gaps,
                    facts::AGENT_DISCOVERY,
                    "the well-known discovery documents were not probed",
                );
            }
            None
        }
    }
}
