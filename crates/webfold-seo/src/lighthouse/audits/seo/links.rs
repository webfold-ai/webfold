//! Link audits: `crawlable-anchors` (can a crawler follow each link) and `link-text` (does each
//! link say where it goes).
//!
//! Known gaps in `AnchorElement`: the source reads the anchor's full attribute list and its
//! detected text language. Without them, "has an href attribute" is read as "the raw href is not
//! empty", and the language-specific word lists are all checked at once.

use serde_json::{json, Value};
use url::Url;

use crate::lighthouse::artifacts::AnchorElement;
use crate::lighthouse::audits::best_practices::common::{
    base, error, fact_gap, node, scored, table,
};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// Words that say nothing about the link target, per language (`nonDescriptiveLinkTexts`).
const NON_DESCRIPTIVE: &[&[&str]] = &[
    // English
    &[
        "click here",
        "click this",
        "go",
        "here",
        "information",
        "learn more",
        "more",
        "more info",
        "more information",
        "right here",
        "read more",
        "see more",
        "start",
        "this",
    ],
    // Japanese
    &[
        "ここをクリック",
        "こちらをクリック",
        "リンク",
        "続きを読む",
        "続く",
        "全文表示",
    ],
    // Spanish
    &[
        "click aquí",
        "click aqui",
        "clicka aquí",
        "clicka aqui",
        "pincha aquí",
        "pincha aqui",
        "aquí",
        "aqui",
        "más",
        "mas",
        "más información",
        "más informacion",
        "mas información",
        "mas informacion",
        "este",
        "enlace",
        "este enlace",
        "empezar",
    ],
    // Portuguese
    &[
        "clique aqui",
        "ir",
        "mais informação",
        "mais informações",
        "mais",
        "veja mais",
    ],
    // Korean
    &[
        "여기",
        "여기를 클릭",
        "클릭",
        "링크",
        "자세히",
        "자세히 보기",
        "계속",
        "이동",
        "전체 보기",
    ],
    // Swedish
    &[
        "här",
        "klicka här",
        "läs mer",
        "mer",
        "mer info",
        "mer information",
    ],
    // German
    &[
        "klicke hier",
        "hier klicken",
        "hier",
        "mehr",
        "siehe",
        "dies",
        "das",
        "weiterlesen",
    ],
    // Tamil
    &[
        "அடுத்த பக்கம்",
        "மறுபக்கம்",
        "முந்தைய பக்கம்",
        "முன்பக்கம்",
        "மேலும் அறிக",
        "மேலும் தகவலுக்கு",
        "மேலும் தரவுகளுக்கு",
        "தயவுசெய்து இங்கே அழுத்தவும்",
        "இங்கே கிளிக் செய்யவும்",
    ],
    // Persian
    &[
        "اطلاعات بیشتر",
        "اطلاعات",
        "این",
        "اینجا بزنید",
        "اینجا کلیک کنید",
        "اینجا",
        "برو",
        "بیشتر بخوانید",
        "بیشتر بدانید",
        "بیشتر",
        "شروع",
    ],
];

pub fn crawlable_anchors(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "crawlable-anchors",
        ScoreDisplayMode::Binary,
        "Links are crawlable",
        "Each link has a destination a crawler can follow, so search engines can find the pages it points to.",
    );
    let anchors = &cx.artifacts.anchor_elements;
    if let Some(reason) = fact_gap(cx.artifacts, &[]) {
        return error(out, reason);
    }
    let page = page_base(cx);
    let failing: Vec<&AnchorElement> = anchors
        .iter()
        .filter(|a| is_uncrawlable(a, page.as_ref()))
        .collect();
    let items: Vec<Value> = failing
        .iter()
        .map(|a| json!({"node": node(&a.selector, &a.snippet)}))
        .collect();
    out.details = Some(table(&[("node", "node", "Uncrawlable link")], items));
    scored(out, if failing.is_empty() { 1.0 } else { 0.0 })
}

/// Whether a crawler cannot follow this anchor, after the source's order of checks.
fn is_uncrawlable(anchor: &AnchorElement, page: Option<&Url>) -> bool {
    let raw: String = anchor
        .raw_href
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let name = anchor.name.as_deref().unwrap_or("").trim();
    let role = anchor.role.as_deref().unwrap_or("").trim();
    if !role.is_empty() {
        return false;
    }
    if raw.starts_with("mailto:") {
        return false;
    }
    // `<a id="x">` with no href is an anchor target, not a link.
    if raw.is_empty() && anchor.id.as_deref().is_some_and(|id| !id.is_empty()) {
        return false;
    }
    if raw.starts_with("file:") {
        return true;
    }
    if !name.is_empty() {
        return false;
    }
    // Without an href (and without the attributes that only make sense with one), the element is
    // a placeholder: it fails only when a script listens to it.
    let has_href_attribute = anchor.attribute_names.iter().any(|n| n == "href");
    let has_href_only_attributes = anchor
        .attribute_names
        .iter()
        .any(|n| HREF_ASSOCIATED_ATTRIBUTES.contains(&n.as_str()));
    if !has_href_attribute && !has_href_only_attributes {
        return !anchor.listeners.is_empty();
    }
    if anchor.href.is_empty() {
        return true;
    }
    if is_javascript_void(&raw) {
        return true;
    }
    parse_against(&raw, page).is_none()
}

/// Attributes that make an anchor without `href` a link rather than a placeholder (Lighthouse's
/// `hrefAssociatedAttributes`, from the HTML spec's `a` element section).
const HREF_ASSOCIATED_ATTRIBUTES: &[&str] = &[
    "target",
    "download",
    "ping",
    "rel",
    "hreflang",
    "type",
    "referrerpolicy",
];

/// `javascript:void(0)` and its variants: the text `javascript:void`, then an optional `(`, then `0`.
fn is_javascript_void(raw: &str) -> bool {
    match raw.find("javascript:void") {
        Some(at) => {
            let rest = &raw[at + "javascript:void".len()..];
            rest.starts_with("(0") || rest.starts_with('0')
        }
        None => false,
    }
}

pub fn link_text(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "link-text",
        ScoreDisplayMode::Binary,
        "Links have descriptive text",
        "Link text says where the link goes, rather than a generic phrase such as click here.",
    );
    let anchors = &cx.artifacts.anchor_elements;
    if let Some(reason) = fact_gap(cx.artifacts, &[]) {
        return error(out, reason);
    }
    let page = page_base(cx);
    let failing: Vec<&AnchorElement> = anchors
        .iter()
        .filter(|a| is_non_descriptive(a, page.as_ref()))
        .collect();
    if !failing.is_empty() {
        out.display_value = Some(if failing.len() == 1 {
            "1 link found".to_string()
        } else {
            format!("{} links found", failing.len())
        });
    }
    let items: Vec<Value> = failing
        .iter()
        .map(|a| json!({"href": a.href, "text": a.text.trim()}))
        .collect();
    out.details = Some(table(
        &[
            ("href", "url", "Link destination"),
            ("text", "text", "Link text"),
        ],
        items,
    ));
    scored(out, if failing.is_empty() { 1.0 } else { 0.0 })
}

/// Whether a link's text is one of the generic phrases, for a link that points somewhere other
/// than the page itself and is not `nofollow`, `javascript:` or `mailto:`.
fn is_non_descriptive(anchor: &AnchorElement, page: Option<&Url>) -> bool {
    if anchor.href.is_empty() || anchor.rel.contains("nofollow") {
        return false;
    }
    let href = anchor.href.to_lowercase();
    if href.starts_with("javascript:") || href.starts_with("mailto:") {
        return false;
    }
    if same_without_fragment(&anchor.href, page) {
        return false;
    }
    let term = anchor.text.trim().to_lowercase();
    if term.is_empty() {
        return false;
    }
    NON_DESCRIPTIVE
        .iter()
        .any(|words| words.contains(&term.as_str()))
}

/// Whether `href` is the page itself, ignoring the fragment.
fn same_without_fragment(href: &str, page: Option<&Url>) -> bool {
    let (Some(page), Some(target)) = (page, parse_against(href, None)) else {
        return false;
    };
    let mut page = page.clone();
    let mut target = target;
    page.set_fragment(None);
    target.set_fragment(None);
    page == target
}

/// The page URL the links resolve against.
fn page_base(cx: &AuditCx<'_>) -> Option<Url> {
    Url::parse(&cx.artifacts.url.final_displayed_url).ok()
}

/// `new URL(raw, base)`: `Some` when it parses, with `base` used for relative values.
pub(super) fn parse_against(raw: &str, base: Option<&Url>) -> Option<Url> {
    Url::options().base_url(base).parse(raw).ok()
}
