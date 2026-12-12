//! Heuristic structure checks for agents and answer engines: the residue of parsability that the
//! other geo rules do not cover, whether the declared page type matches the page, and whether the
//! site identifies its publisher (an entity with `sameAs` profile links). Every finding here is a
//! heuristic, labelled as one in its message, and none is penalised.

use super::discovery::og_types;
use super::scan::{first_segment, start_tags, warn, PageFacts};
use crate::seo_audit::Finding;

/// Words below which a page is too short for a structure judgement.
const MIN_WORDS: usize = 150;
/// JSON-LD types that identify an organisation or a person.
const ENTITY_TYPES: &[&str] = &[
    "Organization",
    "Corporation",
    "NewsMediaOrganization",
    "EducationalOrganization",
    "LocalBusiness",
    "Person",
];
/// Path segments that mark an article section.
const ARTICLE_SEGMENTS: &[&str] = &[
    "blog", "news", "article", "articles", "post", "posts", "insights", "stories",
];
/// Path segments that mark a product section.
const PRODUCT_SEGMENTS: &[&str] = &["product", "products", "shop", "store", "catalog"];
/// Declared types (JSON-LD `@type` or `og:type`, lowercase) that mean an article.
const ARTICLE_DECLARED: &[&str] = &["article", "blogposting", "newsarticle", "techarticle"];

/// Page-level structure residue and page-type match.
pub(super) fn page(f: &PageFacts, out: &mut Vec<Finding>) {
    let url = Some(f.page.url.as_str());
    parsability(f, url, out);
    page_type(f, url, out);
}

/// Structure a parser cannot segment cleanly: more than one `<main>`, heading levels that skip
/// (h1 straight to h3), and tables with several rows and no header cells.
fn parsability(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    if f.words < MIN_WORDS {
        return;
    }
    let lower = f.lower();
    let mut notes: Vec<String> = Vec::new();
    let mains = start_tags(&lower, "main").len();
    if mains > 1 {
        notes.push(format!("{mains} main regions (one expected)"));
    }
    let headings = &f.page.analysis.headings;
    if let Some(w) = headings.windows(2).find(|w| w[1].level > w[0].level + 1) {
        notes.push(format!(
            "heading jumps from h{} to h{}",
            w[0].level, w[1].level
        ));
    }
    let bare = lower
        .split("<table")
        .skip(1)
        .map(|seg| seg.split("</table").next().unwrap_or(""))
        .filter(|body| body.matches("<tr").count() >= 2 && !body.contains("<th"))
        .count();
    if bare > 0 {
        notes.push(format!("{bare} table(s) with rows but no header cells"));
    }
    if !notes.is_empty() {
        out.push(warn(
            "GEO_PARSABILITY_STRUCTURE",
            format!(
                "Structure is hard for a parser to segment (heuristic): {}",
                notes.join("; ")
            ),
            url,
            false,
        ));
    }
}

/// The page type its URL and content read as: home, product, article, or other.
fn inferred_type(f: &PageFacts) -> &'static str {
    let seg = first_segment(&f.path);
    if f.path == "/" {
        "home"
    } else if PRODUCT_SEGMENTS.contains(&seg) {
        "product"
    } else if ARTICLE_SEGMENTS.contains(&seg) || f.page.analysis.published_date.is_some() {
        "article"
    } else {
        "other"
    }
}

/// A declared article on a home or product URL, or a declared product on an article URL. The
/// `og:type=website` default is never a contradiction, so it is not read here.
fn page_type(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    let og = og_types(&f.page.html);
    let declared_article = og.iter().any(|t| ARTICLE_DECLARED.contains(&t.as_str()))
        || f.types
            .iter()
            .any(|t| ARTICLE_DECLARED.contains(&t.to_ascii_lowercase().as_str()));
    let declared_product = og.iter().any(|t| t == "product")
        || f.types.iter().any(|t| t.eq_ignore_ascii_case("product"));
    let inferred = inferred_type(f);
    let mismatch = (declared_article && matches!(inferred, "home" | "product"))
        || (declared_product && inferred == "article");
    if mismatch {
        let declared = if declared_article {
            "article"
        } else {
            "product"
        };
        out.push(warn(
            "GEO_PAGE_TYPE_MISMATCH",
            format!(
                "The page declares itself a {declared}, but its URL and content read as {inferred} (heuristic)"
            ),
            url,
            false,
        ));
    }
}

/// Site-wide: content pages on a site that never identifies its publisher. Heuristic: the signal
/// is an Organization or Person entity with `sameAs` profile links anywhere in the crawl. Citations
/// to authoritative sources and author bylines are other rules and are not repeated here.
pub(super) fn site(facts: &[PageFacts], out: &mut Vec<Finding>) {
    let content_pages = facts.iter().filter(|f| f.content).count();
    if content_pages == 0 {
        return;
    }
    let identified = facts.iter().any(|f| {
        !f.json_values("sameAs").is_empty()
            && (f.has_type(ENTITY_TYPES) || f.has_key("author") || f.has_key("publisher"))
    });
    if identified {
        return;
    }
    out.push(warn(
        "EEAT_AUTHORITY_SIGNALS_MISSING",
        format!(
            "No Organization or Person with sameAs profile links across {content_pages} content page(s) (heuristic): the publisher cannot be tied to verified profiles"
        ),
        None,
        false,
    ));
}

#[cfg(test)]
mod tests {
    use crate::seo_rules::geo::testutil::{codes, page, site};

    fn long(words: usize) -> String {
        "word ".repeat(words)
    }

    #[test]
    fn two_mains_and_a_heading_jump_are_flagged() {
        let html = format!(
            "<html><head><title>T</title></head><body><main><h1>A</h1><h3>B</h3><p>{}</p></main><main><p>x</p></main></body></html>",
            long(200)
        );
        let c = codes(&site(vec![page("https://x.test/guide", &html)]));
        assert!(c.contains(&"GEO_PARSABILITY_STRUCTURE"));
    }

    #[test]
    fn a_clean_article_is_not_flagged_for_structure() {
        let html = format!(
            "<html><head><title>T</title></head><body><main><h1>A</h1><h2>B</h2><p>{}</p></main></body></html>",
            long(200)
        );
        let c = codes(&site(vec![page("https://x.test/guide", &html)]));
        assert!(!c.contains(&"GEO_PARSABILITY_STRUCTURE"));
    }

    #[test]
    fn article_declared_on_a_home_page_is_a_type_mismatch() {
        let html = "<html><head><title>T</title><meta property=\"og:type\" content=\"article\"></head><body><main><h1>A</h1></main></body></html>";
        let c = codes(&site(vec![page("https://x.test/", html)]));
        assert!(c.contains(&"GEO_PAGE_TYPE_MISMATCH"));
    }

    #[test]
    fn website_default_is_not_a_mismatch() {
        let html = "<html><head><title>T</title><meta property=\"og:type\" content=\"website\"></head><body><main><h1>A</h1></main></body></html>";
        let c = codes(&site(vec![page("https://x.test/", html)]));
        assert!(!c.contains(&"GEO_PAGE_TYPE_MISMATCH"));
    }

    #[test]
    fn content_site_without_entity_identity_is_reported() {
        let article = format!(
            "<html><head><title>T</title></head><body><main><h1>A</h1><p>{}</p><time datetime=\"2026-01-02\">2 Jan</time></main></body></html>",
            long(200)
        );
        let c = codes(&site(vec![page("https://x.test/blog/a", &article)]));
        assert!(c.contains(&"EEAT_AUTHORITY_SIGNALS_MISSING"));

        let with_entity = "<html><head><title>T</title><script type=\"application/ld+json\">{\"@type\":\"Organization\",\"name\":\"X\",\"sameAs\":[\"https://example.org/x\"]}</script></head><body><main><h1>A</h1><p>{}</p></main></body></html>";
        let quiet = codes(&site(vec![
            page("https://x.test/blog/a", &article),
            page("https://x.test/", with_entity),
        ]));
        assert!(!quiet.contains(&"EEAT_AUTHORITY_SIGNALS_MISSING"));
    }
}
