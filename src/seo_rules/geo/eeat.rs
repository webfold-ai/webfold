//! E-E-A-T rules: the trust pages a reader looks for (about, contact, privacy, terms, editorial
//! policy, disclaimers), attribution and dates on content pages, authoritative citations, and
//! YMYL and affiliate detection. All judgements are site-wide over the crawl. Path, keyword and
//! markup matches are heuristics; each message says what it rests on.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::scan::{first_segment, links_to, page_for, presence, warn, PageFacts, Presence};
use crate::crawl_plan::host_of;
use crate::seo_audit::{Finding, SiteInputs};

const ABOUT: &[&str] = &[
    "/about",
    "/about-us",
    "/about-me",
    "/about-the-company",
    "/company",
    "/who-we-are",
];
const CONTACT: &[&str] = &["/contact", "/contact-us", "/contacts", "/get-in-touch"];
const PRIVACY: &[&str] = &[
    "/privacy",
    "/privacy-policy",
    "/privacy-notice",
    "/privacy-statement",
];
const TERMS: &[&str] = &[
    "/terms",
    "/terms-of-service",
    "/terms-of-use",
    "/terms-and-conditions",
    "/tos",
];
const EDITORIAL: &[&str] = &[
    "/editorial-policy",
    "/editorial-guidelines",
    "/editorial-standards",
    "/content-policy",
    "/corrections",
];
const DISCLAIMER: &[&str] = &[
    "/disclaimer",
    "/medical-disclaimer",
    "/legal-disclaimer",
    "/affiliate-disclosure",
    "/advertising-disclosure",
];
const DISCLOSURE: &[&str] = &[
    "/disclosure",
    "/affiliate-disclosure",
    "/advertising-disclosure",
    "/sponsored-disclosure",
    "/ftc-disclosure",
];
const AUTHOR_SEGMENTS: &[&str] = &[
    "author",
    "authors",
    "team",
    "contributors",
    "about-the-author",
];
const REVIEW_SEGMENTS: &[&str] = &[
    "testimonials",
    "testimonial",
    "reviews",
    "review",
    "customer-stories",
];
const COMMERCE_TYPES: &[&str] = &[
    "Product",
    "ProductGroup",
    "Offer",
    "Service",
    "SoftwareApplication",
];
/// Domains (matched on the host and its subdomains) that count as authoritative citations.
const AUTHORITATIVE: &[&str] = &[
    "gov",
    "edu",
    "who.int",
    "nhs.uk",
    "nature.com",
    "sciencedirect.com",
    "wikipedia.org",
    "reuters.com",
    "bbc.com",
    "nytimes.com",
    "wsj.com",
];
const AFFILIATE_HOSTS: &[&str] = &[
    "shareasale.com",
    "awin1.com",
    "redirectingat.com",
    "linksynergy.com",
    "commission-junction.com",
];
/// YMYL topic stems by group, matched against the words of title, description and path.
const YMYL: &[(&str, &[&str])] = &[
    (
        "health",
        &[
            "symptom",
            "treatment",
            "medication",
            "surgery",
            "disease",
            "diagnos",
            "medical",
            "health",
        ],
    ),
    (
        "finance",
        &[
            "investment",
            "mortgage",
            "loan",
            "tax",
            "crypto",
            "retirement",
            "insurance",
        ],
    ),
    (
        "legal",
        &[
            "lawyer", "lawsuit", "attorney", "custody", "divorce", "legal",
        ],
    ),
];

/// Site-wide E-E-A-T judgements over the OK pages.
pub(super) fn site(inputs: &SiteInputs, facts: &[PageFacts], out: &mut Vec<Finding>) {
    if facts.is_empty() {
        return;
    }
    let host = host_of(&inputs.start_url);
    let content_pages = facts.iter().filter(|f| f.content).count();

    let about = check_presence(
        inputs,
        facts,
        out,
        "About",
        "EEAT_ABOUT_MISSING",
        ABOUT,
        true,
        |f| f.has_type(&["AboutPage"]),
    );
    if matches!(about, Presence::Crawled) {
        if let Some(f) = page_for(
            facts,
            |p| slug_match(p, ABOUT),
            |f| f.has_type(&["AboutPage"]),
        ) {
            if f.words < 200 {
                out.push(warn(
                    "EEAT_ABOUT_THIN",
                    format!("About page has {} words; under 200 gives a reader little to judge the organisation by", f.words),
                    Some(f.page.url.as_str()),
                    false,
                ));
            }
        }
    }

    let contact = check_presence(
        inputs,
        facts,
        out,
        "Contact",
        "EEAT_CONTACT_MISSING",
        CONTACT,
        true,
        |f| f.has_type(&["ContactPage"]),
    );
    if matches!(contact, Presence::Crawled) {
        if let Some(f) = page_for(
            facts,
            |p| slug_match(p, CONTACT),
            |f| f.has_type(&["ContactPage"]),
        ) {
            let mail = has_scheme(f, "mailto:");
            let tel = has_scheme(f, "tel:");
            if !(mail && tel) {
                out.push(warn(
                    "EEAT_CONTACT_METHODS",
                    format!(
                        "Contact page has an email link: {mail}, a phone link: {tel}; offer both"
                    ),
                    Some(f.page.url.as_str()),
                    false,
                ));
            }
        }
    }

    let privacy = check_presence(
        inputs,
        facts,
        out,
        "Privacy Policy",
        "EEAT_PRIVACY_MISSING",
        PRIVACY,
        true,
        privacy_named,
    );
    if matches!(privacy, Presence::Crawled) {
        let linking = facts
            .iter()
            .filter(|f| links_to(f, &host, |p| slug_match(p, PRIVACY)))
            .count();
        let pct = linking * 100 / facts.len();
        if pct < 50 {
            out.push(warn(
                "EEAT_PRIVACY_UNLINKED",
                format!("Privacy policy linked from {pct}% of {} crawled page(s); readers need it on every page", facts.len()),
                None,
                true,
            ));
        } else {
            // Most pages link the policy, so a page without the link breaks the site's convention
            // and is reported on its own URL (the incumbents judge each page's footer).
            for f in facts
                .iter()
                .filter(|f| !links_to(f, &host, |p| slug_match(p, PRIVACY)))
            {
                out.push(warn(
                    "EEAT_PRIVACY_UNLINKED",
                    format!("This page does not link the privacy policy; {pct}% of {} crawled page(s) do", facts.len()),
                    Some(f.page.url.as_str()),
                    true,
                ));
            }
        }
    }

    check_presence(
        inputs,
        facts,
        out,
        "Terms of Service",
        "EEAT_TERMS_MISSING",
        TERMS,
        false,
        |_| false,
    );
    if content_pages > 0 {
        check_presence(
            inputs,
            facts,
            out,
            "Editorial policy",
            "EEAT_EDITORIAL_MISSING",
            EDITORIAL,
            false,
            |_| false,
        );
    }

    if facts
        .iter()
        .any(|f| f.has_type(&["LocalBusiness", "Restaurant", "Store"]))
        && !facts.iter().any(has_address)
    {
        out.push(warn(
            "EEAT_ADDRESS_MISSING",
            "LocalBusiness schema is declared but no PostalAddress or streetAddress appears on the crawled pages",
            None,
            false,
        ));
    }

    if facts.iter().any(|f| f.has_type(COMMERCE_TYPES)) {
        let reviewed = facts.iter().any(|f| {
            f.has_type(&["Review", "AggregateRating"])
                || f.has_key("aggregateRating")
                || REVIEW_SEGMENTS.contains(&first_segment(&f.path))
        });
        if !reviewed {
            out.push(warn(
                "EEAT_TRUST_SIGNALS_MISSING",
                "Product or service markup with no review, rating or testimonial page; add reviews, testimonials or certifications",
                None,
                false,
            ));
        }
    }

    let mut groups: BTreeSet<&str> = BTreeSet::new();
    let mut ymyl_pages = 0usize;
    for f in facts {
        let g = ymyl_groups(f);
        if !g.is_empty() {
            ymyl_pages += 1;
            groups.extend(g);
        }
    }
    if ymyl_pages > 0 {
        out.push(warn(
            "EEAT_YMYL_DETECTED",
            format!(
                "YMYL content on {ymyl_pages} page(s) by keyword in title, description or path ({}); apply higher E-E-A-T standards",
                groups.into_iter().collect::<Vec<_>>().join(", ")
            ),
            None,
            false,
        ));
        check_presence(
            inputs,
            facts,
            out,
            "Disclaimer",
            "EEAT_DISCLAIMER_MISSING",
            DISCLAIMER,
            false,
            |_| false,
        );
    }

    let affiliate: Vec<&PageFacts> = facts
        .iter()
        .filter(|f| f.anchors.iter().any(|a| is_affiliate(&a.href)))
        .collect();
    if let Some(first) = affiliate.first() {
        let found = presence(inputs, facts, |p| slug_match(p, DISCLOSURE), |_| false);
        if !matches!(found, Presence::Crawled | Presence::Linked) {
            out.push(warn(
                "EEAT_AFFILIATE_UNDISCLOSED",
                format!(
                    "{} page(s) carry affiliate links (e.g. {}) and no disclosure page was found; add one at /affiliate-disclosure",
                    affiliate.len(),
                    first.page.url
                ),
                None,
                true,
            ));
        }
    }

    let cited = facts
        .iter()
        .flat_map(|f| f.anchors.iter())
        .filter_map(|a| a.abs.as_deref())
        .any(|u| {
            let h = host_of(u);
            h != host && authoritative(&h)
        });
    if content_pages > 0 && !cited {
        out.push(warn(
            "EEAT_CITATIONS_MISSING",
            "No link to an authoritative source (government, education, health, science, reference or news domain) on the crawled pages",
            None,
            false,
        ));
    }

    let breaks = byline_breaks(facts);
    if !breaks.is_empty() {
        let total: usize = breaks.iter().map(|b| b.urls.len()).sum();
        let detail: Vec<String> = breaks
            .iter()
            .take(4)
            .map(|b| {
                format!(
                    "{} of {} {} page(s) have no visible {} although {}% of them carry one",
                    b.urls.len(),
                    b.size,
                    b.group,
                    b.kind,
                    b.carried * 100 / b.size
                )
            })
            .collect();
        // The summary is unscored; each page that breaks the convention is scored on its own URL.
        out.push(warn(
            "EEAT_BYLINE_INCONSISTENT",
            format!(
                "{total} page(s) break the site's own byline convention: {}",
                detail.join("; ")
            ),
            None,
            false,
        ));
        for b in &breaks {
            let code = if b.kind == "author" {
                "EEAT_AUTHOR_MISSING"
            } else {
                "EEAT_DATE_MISSING"
            };
            for url in &b.urls {
                out.push(warn(
                    code,
                    format!(
                        "This page has no visible {} although {}% of its {} carry one",
                        b.kind,
                        b.carried * 100 / b.size,
                        b.group
                    ),
                    Some(url.as_str()),
                    true,
                ));
            }
        }
    }

    // Pages that break their type's convention are reported once, above, not again as missing.
    let deferred: HashSet<&str> = breaks
        .iter()
        .flat_map(|b| b.urls.iter().map(String::as_str))
        .collect();
    let content: Vec<&PageFacts> = facts
        .iter()
        .filter(|f| f.content && !deferred.contains(f.page.url.as_str()))
        .collect();
    if !content.is_empty() {
        let n = content.len();
        let with_author = content.iter().filter(|f| has_author(f)).count();
        if with_author * 100 / n < 50 {
            out.push(warn(
                "EEAT_AUTHOR_MISSING",
                format!(
                    "Only {}% of {n} content page(s) attribute an author (50% expected); name the author where the reader sees it",
                    with_author * 100 / n
                ),
                None,
                true,
            ));
        } else {
            // The site names authors on most pages: a page that does not is reported on its URL.
            for f in content.iter().filter(|f| !has_author(f)) {
                out.push(warn(
                    "EEAT_AUTHOR_MISSING",
                    format!(
                        "This page names no author; {}% of {n} content page(s) do",
                        with_author * 100 / n
                    ),
                    Some(f.page.url.as_str()),
                    true,
                ));
            }
        }
        let dated = content.iter().filter(|f| has_date(f)).count();
        if dated * 100 / n < 80 {
            out.push(warn(
                "EEAT_DATE_MISSING",
                format!(
                    "{}% of {n} content page(s) carry a published date (80% expected)",
                    dated * 100 / n
                ),
                None,
                true,
            ));
        } else {
            for f in content.iter().filter(|f| !has_date(f)) {
                out.push(warn(
                    "EEAT_DATE_MISSING",
                    format!(
                        "This page carries no published date; {}% of {n} content page(s) do",
                        dated * 100 / n
                    ),
                    Some(f.page.url.as_str()),
                    true,
                ));
            }
        }
        let modified = content.iter().filter(|f| has_modified(f)).count();
        if modified * 100 / n < 50 {
            out.push(warn(
                "EEAT_DATE_MODIFIED_MISSING",
                format!(
                    "{}% of {n} content page(s) carry a modified date (50% expected)",
                    modified * 100 / n
                ),
                None,
                false,
            ));
        }
        let expertise = presence(
            inputs,
            facts,
            |p| AUTHOR_SEGMENTS.contains(&first_segment(p)),
            |f| f.has_type(&["Person"]),
        );
        if matches!(expertise, Presence::Missing) {
            out.push(warn(
                "EEAT_AUTHOR_EXPERTISE_MISSING",
                "No author bio page (/author, /team, /contributors) and no Person schema on the crawled pages",
                None,
                false,
            ));
        }
    }
}

/// Presence of a site-wide page, with a warning when it is missing or its link is broken.
#[allow(clippy::too_many_arguments)]
/// Whether a lowercase path names one of the site-wide page slugs, with or without `.html`.
fn slug_match(path: &str, slugs: &[&str]) -> bool {
    let bare = path
        .strip_suffix(".html")
        .or_else(|| path.strip_suffix(".htm"))
        .unwrap_or(path);
    slugs.contains(&bare)
}

fn check_presence(
    inputs: &SiteInputs,
    facts: &[PageFacts],
    out: &mut Vec<Finding>,
    label: &str,
    code: &'static str,
    slugs: &[&str],
    penalized: bool,
    by_content: impl Fn(&PageFacts) -> bool,
) -> Presence {
    let found = presence(inputs, facts, |p| slug_match(p, slugs), by_content);
    match found {
        Presence::Missing => out.push(warn(
            code,
            format!(
                "No {label} page found: no crawled or linked page at {}",
                slugs.join(", ")
            ),
            None,
            penalized,
        )),
        Presence::Broken(status) => out.push(warn(
            code,
            format!("{label} link returns HTTP {status}"),
            None,
            penalized,
        )),
        Presence::Crawled | Presence::Linked => {}
    }
    found
}

fn privacy_named(f: &PageFacts) -> bool {
    f.page
        .analysis
        .title
        .to_ascii_lowercase()
        .contains("privacy policy")
        || f.page
            .analysis
            .headings
            .iter()
            .any(|h| h.text.to_ascii_lowercase().contains("privacy policy"))
}

fn has_scheme(f: &PageFacts, scheme: &str) -> bool {
    f.anchors
        .iter()
        .any(|a| a.href.to_ascii_lowercase().starts_with(scheme))
}

fn has_address(f: &PageFacts) -> bool {
    f.page.html.contains("PostalAddress") || f.has_key("streetAddress")
}

fn has_author(f: &PageFacts) -> bool {
    f.page.analysis.author.is_some() || byline_markup(&f.lower())
}

/// Visible byline markup: `rel="author"`, an author or byline class, or `itemprop="author"`.
fn byline_markup(lower: &str) -> bool {
    [
        "rel=\"author\"",
        "rel='author'",
        "class=\"author",
        "class=\"byline",
        "itemprop=\"author\"",
    ]
    .iter()
    .any(|p| lower.contains(p))
}

fn has_date(f: &PageFacts) -> bool {
    f.page.analysis.published_date.is_some()
        || f.has_key("datePublished")
        || f.lower().contains("<time")
}

fn has_modified(f: &PageFacts) -> bool {
    f.has_key("dateModified") || f.lower().contains("article:modified_time")
}

/// A page type whose members mostly carry an author or date while a few do not.
struct Break {
    kind: &'static str,
    group: String,
    urls: Vec<String>,
    carried: usize,
    size: usize,
}

/// Groups the pages by their first path segment (the page type, approximated from the URL) and
/// reports each group where 70% or more carry an author or date and some do not. Needs at least
/// ten pages, and at least eight in a group.
fn byline_breaks(facts: &[PageFacts]) -> Vec<Break> {
    if facts.len() < 10 {
        return Vec::new();
    }
    let mut groups: BTreeMap<String, Vec<&PageFacts>> = BTreeMap::new();
    for f in facts {
        let seg = first_segment(&f.path);
        let key = if seg.is_empty() { "home" } else { seg };
        groups.entry(key.to_string()).or_default().push(f);
    }
    let mut out = Vec::new();
    for (group, members) in &groups {
        if members.len() < 8 {
            continue;
        }
        let size = members.len();
        let checks: [(&'static str, fn(&PageFacts) -> bool); 2] =
            [("author", has_author), ("date", has_date)];
        for (kind, present) in checks {
            let carried = members.iter().filter(|f| present(f)).count();
            if carried < size && carried * 100 >= size * 70 {
                let urls = members
                    .iter()
                    .filter(|f| !present(f))
                    .map(|f| f.page.url.clone())
                    .collect();
                out.push(Break {
                    kind,
                    group: group.clone(),
                    urls,
                    carried,
                    size,
                });
            }
        }
    }
    out
}

/// The YMYL groups a page's title, description or path matches.
fn ymyl_groups(f: &PageFacts) -> Vec<&'static str> {
    let text = format!(
        "{} {} {}",
        f.page.analysis.title, f.page.analysis.meta_description, f.path
    );
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    YMYL.iter()
        .filter(|(_, stems)| {
            words
                .iter()
                .any(|w| stems.iter().any(|s| stem_matches(w, s)))
        })
        .map(|(g, _)| *g)
        .collect()
}

/// Whole-word match, or a prefix match for stems of five letters or more.
fn stem_matches(word: &str, stem: &str) -> bool {
    word == stem || (stem.len() >= 5 && word.starts_with(stem))
}

fn is_affiliate(href: &str) -> bool {
    let h = href.to_ascii_lowercase();
    (h.contains("amazon.") && h.contains("tag=")) || AFFILIATE_HOSTS.iter().any(|d| h.contains(*d))
}

/// Whether an external host is one of the authority domains (shared with the ansvisor band).
pub(super) fn authoritative_host(host: &str) -> bool {
    authoritative(host)
}

fn authoritative(host: &str) -> bool {
    AUTHORITATIVE
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

#[cfg(test)]
mod tests {
    use super::super::testutil::{codes, page, site};

    fn article(author: bool, date: bool) -> String {
        let byline = if author {
            "<a rel=\"author\" href=\"/a\">Jo</a>"
        } else {
            ""
        };
        let time = if date {
            "<time datetime=\"2026-01-02\">2 Jan</time>"
        } else {
            ""
        };
        format!("<html><head><title>Notes</title></head><body><main><h1>Notes</h1>{byline}{time}<p>Body text here.</p></main></body></html>")
    }

    #[test]
    fn about_contact_and_privacy_presence() {
        let bare = site(vec![page(
            "https://x.test/",
            "<html><body><p>Hi</p></body></html>",
        )]);
        let c = codes(&bare);
        assert!(c.contains(&"EEAT_ABOUT_MISSING"));
        assert!(c.contains(&"EEAT_CONTACT_MISSING"));
        assert!(c.contains(&"EEAT_PRIVACY_MISSING"));

        let linked = site(vec![
            page(
                "https://x.test/",
                "<a href=\"/about\">About</a><a href=\"/contact\">Contact</a>",
            ),
            page("https://x.test/about", "<main>About us</main>"),
            page(
                "https://x.test/contact",
                "<a href=\"mailto:a@x.test\">a</a>",
            ),
        ]);
        let c = codes(&linked);
        assert!(!c.contains(&"EEAT_ABOUT_MISSING"));
        assert!(c.contains(&"EEAT_ABOUT_THIN"));
        assert!(c.contains(&"EEAT_CONTACT_METHODS"));
    }

    #[test]
    fn privacy_linked_from_too_few_pages_warns() {
        let pages = vec![
            page("https://x.test/", "<a href=\"/privacy\">Privacy</a>"),
            page("https://x.test/privacy", "<main>Privacy policy text</main>"),
            page("https://x.test/x", "<p>x</p>"),
        ];
        assert!(codes(&site(pages)).contains(&"EEAT_PRIVACY_UNLINKED"));
    }

    #[test]
    fn content_pages_without_bylines_or_dates_warn() {
        let mut pages = vec![page("https://x.test/about", "<main>About</main>")];
        for i in 0..9 {
            pages.push(page(
                &format!("https://x.test/blog/p{i}"),
                &article(false, false),
            ));
        }
        let c = codes(&site(pages));
        assert!(c.contains(&"EEAT_AUTHOR_MISSING"));
        assert!(c.contains(&"EEAT_DATE_MISSING"));

        let mut good = vec![page("https://x.test/about", "<main>About</main>")];
        for i in 0..9 {
            good.push(page(
                &format!("https://x.test/blog/p{i}"),
                &article(true, true),
            ));
        }
        let c = codes(&site(good));
        assert!(!c.contains(&"EEAT_AUTHOR_MISSING"));
        assert!(!c.contains(&"EEAT_DATE_MISSING"));
    }

    #[test]
    fn one_anonymous_page_in_a_byline_convention_is_inconsistent() {
        let mut pages = vec![page("https://x.test/about", "<main>About</main>")];
        for i in 0..8 {
            pages.push(page(
                &format!("https://x.test/blog/p{i}"),
                &article(true, true),
            ));
        }
        pages.push(page("https://x.test/blog/odd", &article(false, true)));
        assert!(codes(&site(pages)).contains(&"EEAT_BYLINE_INCONSISTENT"));
    }

    #[test]
    fn affiliate_links_need_a_disclosure_page() {
        let pages = vec![page(
            "https://x.test/",
            "<a href=\"https://www.amazon.com/dp/1?tag=x-20\">Buy</a>",
        )];
        assert!(codes(&site(pages)).contains(&"EEAT_AFFILIATE_UNDISCLOSED"));
        let disclosed = vec![
            page("https://x.test/", "<a href=\"https://www.amazon.com/dp/1?tag=x-20\">Buy</a><a href=\"/affiliate-disclosure\">d</a>"),
            page("https://x.test/affiliate-disclosure", "<main>Disclosure</main>"),
        ];
        assert!(!codes(&site(disclosed)).contains(&"EEAT_AFFILIATE_UNDISCLOSED"));
    }

    #[test]
    fn ymyl_topics_are_detected_and_citations_checked() {
        let pages = vec![page(
            "https://x.test/blog/symptoms",
            "<html><head><title>Symptoms of flu</title></head><body><main>Rest.</main></body></html>",
        )];
        let c = codes(&site(pages));
        assert!(c.contains(&"EEAT_YMYL_DETECTED"));
        assert!(c.contains(&"EEAT_DISCLAIMER_MISSING"));
        assert!(c.contains(&"EEAT_CITATIONS_MISSING"));

        let cited = vec![page(
            "https://x.test/blog/a",
            "<a href=\"https://www.cdc.gov/flu\">CDC</a><main>Text</main>",
        )];
        assert!(!codes(&site(cited)).contains(&"EEAT_CITATIONS_MISSING"));
    }

    #[test]
    fn terms_editorial_address_and_trust_pages() {
        let bare = site(vec![page("https://x.test/", "<main>Home</main>")]);
        assert!(codes(&bare).contains(&"EEAT_TERMS_MISSING"));
        let with_terms = site(vec![
            page("https://x.test/", "<a href=\"/terms\">Terms</a>"),
            page("https://x.test/terms", "<main>Terms</main>"),
        ]);
        assert!(!codes(&with_terms).contains(&"EEAT_TERMS_MISSING"));

        let blog = site(vec![page("https://x.test/blog/a", &article(true, true))]);
        assert!(codes(&blog).contains(&"EEAT_EDITORIAL_MISSING"));
        let with_policy = site(vec![
            page("https://x.test/blog/a", &article(true, true)),
            page("https://x.test/editorial-policy", "<main>Policy</main>"),
        ]);
        assert!(!codes(&with_policy).contains(&"EEAT_EDITORIAL_MISSING"));

        let bare_local = "<script type=\"application/ld+json\">{\"@type\": \"LocalBusiness\", \"name\": \"Shop\"}</script><main>Shop</main>";
        assert!(codes(&site(vec![page("https://x.test/", bare_local)]))
            .contains(&"EEAT_ADDRESS_MISSING"));
        let addressed = "<script type=\"application/ld+json\">{\"@type\": \"LocalBusiness\", \"address\": {\"streetAddress\": \"1 Main St\"}}</script><main>Shop</main>";
        assert!(!codes(&site(vec![page("https://x.test/", addressed)]))
            .contains(&"EEAT_ADDRESS_MISSING"));

        let product = "<script type=\"application/ld+json\">{\"@type\": \"Product\", \"name\": \"Mug\"}</script><main>Mug</main>";
        assert!(codes(&site(vec![page("https://x.test/p", product)]))
            .contains(&"EEAT_TRUST_SIGNALS_MISSING"));
        let rated = "<script type=\"application/ld+json\">{\"@type\": \"Product\", \"aggregateRating\": {\"ratingValue\": \"4\"}}</script><main>Mug</main>";
        assert!(!codes(&site(vec![page("https://x.test/p", rated)]))
            .contains(&"EEAT_TRUST_SIGNALS_MISSING"));
    }

    #[test]
    fn modified_dates_and_author_expertise_pages() {
        let undated_edit = site(vec![page("https://x.test/blog/a", &article(true, true))]);
        assert!(codes(&undated_edit).contains(&"EEAT_DATE_MODIFIED_MISSING"));
        let modified = "<script type=\"application/ld+json\">{\"@type\": \"BlogPosting\", \"dateModified\": \"2026-01-02\"}</script><main>Text</main>";
        assert!(!codes(&site(vec![page("https://x.test/blog/b", modified)]))
            .contains(&"EEAT_DATE_MODIFIED_MISSING"));

        let no_bio = site(vec![page("https://x.test/blog/a", &article(true, true))]);
        assert!(codes(&no_bio).contains(&"EEAT_AUTHOR_EXPERTISE_MISSING"));
        let with_team = site(vec![
            page("https://x.test/blog/a", &article(true, true)),
            page("https://x.test/team", "<main>Our people</main>"),
        ]);
        assert!(!codes(&with_team).contains(&"EEAT_AUTHOR_EXPERTISE_MISSING"));
    }
}
