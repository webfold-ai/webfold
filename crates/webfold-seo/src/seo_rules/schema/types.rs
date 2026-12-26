//! Per-type checks on one page's structured data (JSON-LD, microdata and RDFa): required fields,
//! value formats and structure.
//! Field lists follow the incumbent definitions. Google lists Article and Organization
//! properties as recommended, which the messages say.

use super::graph::{
    self, clip, filled, is_home, is_iso_date, is_iso_duration, is_type, list, missing, objects,
    present, scalar, text, Doc, Obj, ARTICLE, LOCAL, ORG,
};
use super::visible::Visible;
use super::{html, warn};
use crate::seo_audit::{CrawledPage, Finding};
use serde_json::Value;

/// Required fields of the rich-result types that have no dedicated rule.
const REQUIRED: &[(&str, &[&str])] = &[
    ("Event", &["name", "startDate", "location"]),
    ("Recipe", &["name", "image"]),
    (
        "JobPosting",
        &["title", "description", "datePosted", "hiringOrganization"],
    ),
    ("Course", &["name", "description", "provider"]),
];

/// Pages whose path marks them as legal or editorial, where a star rating is off topic.
const OFF_TOPIC_PATHS: &[&str] = &[
    "privacy", "terms", "legal", "cookie", "blog", "policy", "imprint",
];

pub fn structure(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    let url = &page.url;
    for err in &doc.bad_json {
        let msg = format!("JSON-LD block is not valid JSON: {}", clip(err));
        out.push(warn("SCHEMA_JSON_INVALID", url, msg, true));
    }
    if doc.bad_root > 0 {
        let msg = format!(
            "{} JSON-LD block(s) are neither an object nor an array",
            doc.bad_root
        );
        out.push(warn("SCHEMA_JSON_LD_STRUCTURE", url, msg, true));
    }
    if doc.no_context > 0 {
        let msg = format!(
            "{} JSON-LD block(s) have no schema.org @context",
            doc.no_context
        );
        out.push(warn("SCHEMA_JSON_LD_STRUCTURE", url, msg, true));
    }
    if doc.untyped > 0 {
        let msg = format!(
            "{} JSON-LD object(s) have properties but no @type",
            doc.untyped
        );
        out.push(warn("SCHEMA_TYPE_MISSING", url, msg, true));
    }
}

pub fn article(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    for m in doc.nodes.iter().filter(|m| is_type(m, ARTICLE)) {
        let gaps = missing(m, &["headline", "author", "datePublished"]);
        if !gaps.is_empty() {
            let msg = format!("Article structured data is missing {}", gaps.join(", "));
            out.push(warn("SCHEMA_ARTICLE_FIELD_MISSING", &page.url, msg, true));
        }
        for key in ["datePublished", "dateModified"] {
            if let Some(v) = m.get(key) {
                if !v.as_str().is_some_and(is_iso_date) {
                    let msg = format!("Article {key} is not ISO 8601: {}", clip(&v.to_string()));
                    out.push(warn("SCHEMA_ARTICLE_DATE_NOT_ISO", &page.url, msg, true));
                }
            }
        }
    }
}

pub fn product(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    for m in doc.nodes.iter().filter(|m| is_type(m, &["Product"])) {
        let mut gaps = missing(m, &["name", "image"]);
        let offers = objects(m.get("offers"));
        if offers.is_empty() {
            gaps.push("offers");
        }
        for offer in &offers {
            gaps.extend(missing(offer, &["price", "priceCurrency", "availability"]));
        }
        if !gaps.is_empty() {
            let msg = format!("Product structured data is missing {}", gaps.join(", "));
            out.push(warn("SCHEMA_PRODUCT_FIELD_MISSING", &page.url, msg, true));
        }
        if !present(m, "aggregateRating") && !present(m, "review") {
            let msg = "Product has no aggregateRating or review data".to_string();
            out.push(warn("SCHEMA_PRODUCT_RATING_MISSING", &page.url, msg, true));
        }
    }
}

pub fn local_business(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    for m in doc.nodes.iter().filter(|m| is_type(m, LOCAL)) {
        let mut gaps = missing(m, &["name"]);
        match m.get("address") {
            Some(Value::Object(addr)) => {
                gaps.extend(missing(
                    addr,
                    &["streetAddress", "addressLocality", "addressCountry"],
                ));
            }
            Some(v) if filled(v) => gaps.push("address (as a PostalAddress)"),
            _ => {}
        }
        if !gaps.is_empty() {
            let msg = format!(
                "LocalBusiness structured data is missing {}",
                gaps.join(", ")
            );
            out.push(warn(
                "SCHEMA_LOCAL_BUSINESS_FIELD_MISSING",
                &page.url,
                msg,
                true,
            ));
        }
        if !present(m, "address") && !present(m, "areaServed") {
            let msg = "LocalBusiness has neither an address nor an areaServed".to_string();
            out.push(warn(
                "SCHEMA_LOCAL_BUSINESS_LOCATION_MISSING",
                &page.url,
                msg,
                true,
            ));
        }
    }
}

pub fn faq(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    for m in doc.nodes.iter().filter(|m| is_type(m, &["FAQPage"])) {
        let questions = objects(m.get("mainEntity"));
        if questions.is_empty() {
            let msg = "FAQPage has no mainEntity questions".to_string();
            out.push(warn("SCHEMA_FAQ_FIELD_MISSING", &page.url, msg, true));
            continue;
        }
        let bad = questions
            .iter()
            .filter(|q| !missing(q, &["name", "acceptedAnswer"]).is_empty())
            .count();
        if bad > 0 {
            let msg = format!("{bad} FAQ Question(s) lack a name or acceptedAnswer");
            out.push(warn("SCHEMA_FAQ_FIELD_MISSING", &page.url, msg, true));
        }
        let no_text = questions
            .iter()
            .filter(|q| {
                objects(q.get("acceptedAnswer"))
                    .iter()
                    .any(|a| !present(a, "text"))
            })
            .count();
        if no_text > 0 {
            let msg = format!("{no_text} FAQ answer(s) have no acceptedAnswer text");
            out.push(warn("SCHEMA_FAQ_ANSWER_TEXT_MISSING", &page.url, msg, true));
        }
    }
}

pub fn breadcrumb(doc: &Doc, page: &CrawledPage, vis: &Visible, out: &mut Vec<Finding>) {
    let mut has_list = false;
    for m in doc.nodes.iter().filter(|m| is_type(m, &["BreadcrumbList"])) {
        has_list = true;
        let items = list(m.get("itemListElement"));
        if items.is_empty() {
            let msg = "BreadcrumbList has no itemListElement".to_string();
            out.push(warn("SCHEMA_BREADCRUMB_INVALID", &page.url, msg, true));
            continue;
        }
        let mut incomplete = 0;
        let mut unordered = false;
        let mut prev = i64::MIN;
        for item in &items {
            let Some(im) = item.as_object() else {
                incomplete += 1;
                continue;
            };
            let pos = position(im);
            if !present(im, "name") || pos.is_none() {
                incomplete += 1;
            }
            if let Some(p) = pos {
                unordered |= p <= prev;
                prev = p;
            }
        }
        if incomplete > 0 || unordered {
            let msg = format!(
                "BreadcrumbList has {incomplete} item(s) without position or name{}",
                if unordered {
                    "; positions are out of order"
                } else {
                    ""
                }
            );
            out.push(warn("SCHEMA_BREADCRUMB_INVALID", &page.url, msg, true));
        }
    }
    // The layout's element facts decide whether a trail is visible; markup is the fallback.
    let trail = vis
        .breadcrumb()
        .unwrap_or_else(|| html::has_breadcrumb_markup(&page.html));
    if !has_list && !is_home(&page.url) && trail {
        let msg = "Visible breadcrumb trail has no BreadcrumbList markup".to_string();
        out.push(warn("SCHEMA_BREADCRUMB_MISSING", &page.url, msg, true));
    }
}

fn position(m: &Obj) -> Option<i64> {
    match m.get("position")? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

pub fn website_search(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_home(&page.url) {
        return;
    }
    let mut missing_action = 0;
    let mut incomplete = 0;
    for site in doc.nodes.iter().filter(|m| is_type(m, &["WebSite"])) {
        let actions: Vec<&Obj> = objects(site.get("potentialAction"))
            .into_iter()
            .filter(|a| is_type(a, &["SearchAction"]))
            .collect();
        if actions.is_empty() {
            missing_action += 1;
        } else if actions
            .iter()
            .all(|a| !present(a, "target") || !present(a, "query-input"))
        {
            incomplete += 1;
        }
    }
    if missing_action > 0 {
        let msg = "WebSite on the homepage has no SearchAction".to_string();
        out.push(warn("SCHEMA_WEBSITE_SEARCH_MISSING", &page.url, msg, false));
    }
    if incomplete > 0 {
        let msg = "SearchAction is missing target or query-input".to_string();
        out.push(warn(
            "SCHEMA_WEBSITE_SEARCH_INCOMPLETE",
            &page.url,
            msg,
            false,
        ));
    }
}

pub fn organization(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    let social = &page.analysis.social_handles;
    let profiles: [(bool, &str, &[&str]); 7] = [
        (
            !social.twitter.is_empty(),
            "Twitter/X",
            &["twitter.com", "x.com/"],
        ),
        (!social.github.is_empty(), "GitHub", &["github.com"]),
        (!social.linkedin.is_empty(), "LinkedIn", &["linkedin.com"]),
        (!social.facebook.is_empty(), "Facebook", &["facebook.com"]),
        (
            !social.instagram.is_empty(),
            "Instagram",
            &["instagram.com"],
        ),
        (!social.youtube.is_empty(), "YouTube", &["youtube.com"]),
        (!social.tiktok.is_empty(), "TikTok", &["tiktok.com"]),
    ];
    // Name and url are checked on the page's own organization only; nested publisher stubs
    // are judged by the logo and sameAs checks below.
    for m in doc.top.iter().filter(|m| is_type(m, ORG)) {
        let gaps = missing(m, &["name", "url"]);
        if !gaps.is_empty() {
            let msg = format!(
                "Organization structured data is missing {} (recommended by Google)",
                gaps.join(", ")
            );
            out.push(warn(
                "SCHEMA_ORGANIZATION_FIELD_MISSING",
                &page.url,
                msg,
                true,
            ));
        }
    }
    for m in doc.nodes.iter().filter(|m| is_type(m, ORG)) {
        if !present(m, "logo") {
            let msg = "Organization structured data has no logo".to_string();
            out.push(warn(
                "SCHEMA_ORGANIZATION_LOGO_MISSING",
                &page.url,
                msg,
                false,
            ));
        }
        if present(m, "sameAs") {
            let same_as = list(m.get("sameAs"))
                .iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(" ")
                .to_ascii_lowercase();
            let absent: Vec<&str> = profiles
                .iter()
                .filter(|(on, _, domains)| *on && !domains.iter().any(|d| same_as.contains(d)))
                .map(|(_, name, _)| *name)
                .collect();
            if !absent.is_empty() {
                let msg = format!(
                    "sameAs omits social profile(s) the site links: {}",
                    absent.join(", ")
                );
                out.push(warn(
                    "SCHEMA_ORGANIZATION_SAMEAS_SOCIAL_MISSING",
                    &page.url,
                    msg,
                    false,
                ));
            }
        }
    }
}

pub fn video_object(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    for m in doc.nodes.iter().filter(|m| is_type(m, &["VideoObject"])) {
        let mut gaps = missing(m, &["name", "description", "thumbnailUrl", "uploadDate"]);
        if !present(m, "contentUrl") && !present(m, "embedUrl") {
            gaps.push("contentUrl or embedUrl");
        }
        if !gaps.is_empty() {
            let msg = format!("VideoObject structured data is missing {}", gaps.join(", "));
            out.push(warn("SCHEMA_VIDEO_FIELD_MISSING", &page.url, msg, true));
        }
        if !text(m, "duration").is_some_and(is_iso_duration) {
            let msg = "VideoObject duration is missing or not an ISO 8601 duration".to_string();
            out.push(warn("SCHEMA_VIDEO_DURATION_INVALID", &page.url, msg, true));
        }
    }
}

pub fn review(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    for m in doc.nodes.iter().filter(|m| is_type(m, &["Review"])) {
        let gaps = missing(m, &["author", "reviewRating"]);
        if !gaps.is_empty() {
            let msg = format!("Review structured data is missing {}", gaps.join(", "));
            out.push(warn("SCHEMA_REVIEW_FIELD_MISSING", &page.url, msg, true));
        }
    }
    for m in doc
        .nodes
        .iter()
        .filter(|m| is_type(m, &["AggregateRating"]))
    {
        let mut gaps = missing(m, &["ratingValue"]);
        if !present(m, "ratingCount") && !present(m, "reviewCount") {
            gaps.push("ratingCount or reviewCount");
        }
        if !gaps.is_empty() {
            let msg = format!(
                "AggregateRating structured data is missing {}",
                gaps.join(", ")
            );
            out.push(warn(
                "SCHEMA_AGGREGATE_RATING_MISSING",
                &page.url,
                msg,
                true,
            ));
        }
    }
}

pub fn required_fields(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    for m in &doc.nodes {
        for &(ty, keys) in REQUIRED {
            if !is_type(m, &[ty]) {
                continue;
            }
            let gaps = missing(m, keys);
            if !gaps.is_empty() {
                let msg = format!("{ty} structured data is missing {}", gaps.join(", "));
                out.push(warn("SCHEMA_REQUIRED_FIELD_MISSING", &page.url, msg, true));
            }
        }
    }
}

pub fn rating_scope(doc: &Doc, page: &CrawledPage, vis: &Visible, out: &mut Vec<Finding>) {
    let ratings: Vec<&Obj> = doc
        .nodes
        .iter()
        .filter(|m| is_type(m, &["AggregateRating"]))
        .collect();
    if ratings.is_empty() {
        return;
    }
    let path = graph::path_of(&page.url).to_ascii_lowercase();
    if OFF_TOPIC_PATHS.iter().any(|p| path.contains(p)) {
        let msg = "AggregateRating is on a privacy, legal, blog or policy page".to_string();
        out.push(warn("SCHEMA_RATING_OFF_TOPIC", &page.url, msg, false));
    }
    let shown = ratings
        .iter()
        .filter_map(|m| scalar(m.get("ratingValue")))
        .all(|v| vis.shows(&v));
    if !shown {
        let basis = if vis.estimated {
            "the static HTML text (estimated, no layout facts)"
        } else {
            "the visible text of the page"
        };
        let msg = format!("ratingValue does not appear in {basis}");
        out.push(warn("SCHEMA_RATING_NOT_VISIBLE", &page.url, msg, false));
    }
}

/// `ratingValue` outside `worstRating..bestRating`, which Google reads as 1..5 when neither
/// bound is written. A behavioral port of the source suite's `schema_lint.py` rating rule
/// (see ATTRIBUTION.md).
pub fn rating_range(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    let mut outside = Vec::new();
    for m in &doc.nodes {
        if !(is_type(m, &["Rating", "AggregateRating"]) || m.contains_key("ratingValue")) {
            continue;
        }
        let Some(value) = m.get("ratingValue").and_then(number) else {
            continue;
        };
        let best = m.get("bestRating").and_then(number);
        let worst = m.get("worstRating").and_then(number);
        let bounds_written = best.is_some() || worst.is_some();
        let (best, worst) = (best.unwrap_or(5.0), worst.unwrap_or(1.0));
        if value > best || value < worst {
            let bounds = if bounds_written {
                String::new()
            } else {
                " (Google reads 1..5 when the bounds are not written)".to_string()
            };
            outside.push(format!(
                "ratingValue {value} is outside {worst}..{best}{bounds}"
            ));
        }
    }
    if !outside.is_empty() {
        let msg = format!(
            "Structured data rates outside its own scale: {}",
            outside.join("; ")
        );
        out.push(warn("SCHEMA_RATING_OUT_OF_RANGE", &page.url, msg, true));
    }
}

/// A number as JSON-LD writes it: a JSON number, or a string that parses as one.
fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Template text the source suite's `schema_lint.py` refuses in structured data: unfilled
/// template brackets, a leftover `TODO`, and the IANA reserved example domains a template ships
/// with. A page that is itself served on an example domain is not judged for that domain.
const PLACEHOLDERS: &[&str] = &[
    "[Business Name]",
    "[City]",
    "[INSERT",
    "[REPLACE_",
    "[要追加",
    "[INVULLEN",
    "example.com",
    "example.org",
    "example.net",
];

/// Template residue in the string values of the page's JSON-LD blocks.
pub fn placeholders(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    let own_host = crate::crawl_plan::host_of(&page.url).to_ascii_lowercase();
    let mut found: Vec<String> = Vec::new();
    for text in &doc.strings {
        placeholder_tokens(text, &own_host, &mut found);
    }
    if !found.is_empty() {
        let msg = format!(
            "Structured data still carries template text: {}",
            found.join(", ")
        );
        out.push(warn("SCHEMA_PLACEHOLDER_VALUE", &page.url, msg, true));
    }
}

/// The placeholder tokens one string value carries, each named once.
fn placeholder_tokens(s: &str, own_host: &str, found: &mut Vec<String>) {
    for token in PLACEHOLDERS {
        let reserved = token.starts_with("example.");
        let own = reserved && (own_host == *token || own_host.ends_with(&format!(".{token}")));
        if s.contains(token) && !own && !found.iter().any(|f| f == token) {
            found.push(token.to_string());
        }
    }
    let standalone = s.match_indices("TODO").any(|(i, _)| {
        let before = s[..i].chars().next_back();
        let after = s[i + 4..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    });
    if standalone && !found.iter().any(|f| f == "TODO") {
        found.push("TODO".to_string());
    }
}

pub fn expected_type(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    let kind = page
        .analysis
        .og
        .get("type")
        .map(|s| s.trim().to_ascii_lowercase());
    let (want, names): (&str, &[&str]) = match kind.as_deref() {
        Some("article") => ("Article", ARTICLE),
        Some("product") => ("Product", &["Product"]),
        _ => return,
    };
    if !doc.nodes.iter().any(|m| is_type(m, names)) {
        let msg = format!(
            "og:type is {} but the page has no {want} structured data",
            kind.unwrap_or_default()
        );
        out.push(warn("SCHEMA_EXPECTED_TYPE_MISSING", &page.url, msg, true));
    }
}

pub fn author(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    for m in doc.nodes.iter().filter(|m| is_type(m, ARTICLE)) {
        let bare = list(m.get("author")).into_iter().any(|a| match a {
            Value::String(s) => !s.trim().is_empty(),
            Value::Object(o) => {
                // A typed object is an entity by construction ({"@type":"Person","name":"Jo"}
                // needs no @id); only a bare {"name":"Jo"} is a name with no entity behind it.
                present(o, "name")
                    && !present(o, "@type")
                    && !(present(o, "@id") || present(o, "url") || present(o, "sameAs"))
            }
            _ => false,
        });
        if bare {
            let msg = "Article author is a name with no Person entity (no @id, url or sameAs)"
                .to_string();
            out.push(warn("SCHEMA_AUTHOR_NOT_ENTITY", &page.url, msg, true));
        }
    }
}

pub fn entity_ids(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    let mut no_id = 0;
    let mut relative = 0;
    // `doc.top` is the page's own entities: root objects and `@graph` members. A publisher
    // embedded inside the Article is a helper, not a graph node the page must give an @id to, and
    // counting `doc.nodes` (which includes nested objects) flagged it as one.
    for m in doc.top.iter().filter(|m| graph::is_entity(m)) {
        match text(m, "@id") {
            None => no_id += 1,
            Some(id) if !graph::is_absolute(id) => relative += 1,
            Some(_) => {}
        }
    }
    if no_id > 0 {
        let msg = format!(
            "{no_id} entity node(s) (Organization, WebSite, Person, LocalBusiness) have no @id"
        );
        out.push(warn("SCHEMA_ENTITY_ID_MISSING", &page.url, msg, false));
    }
    if relative > 0 {
        let msg = format!("{relative} entity @id(s) are relative, so they resolve per page");
        out.push(warn("SCHEMA_ENTITY_ID_RELATIVE", &page.url, msg, true));
    }
}
