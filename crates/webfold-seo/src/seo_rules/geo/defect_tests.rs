//! One case per planted geo defect of the benchmark (`defects.json`). Each builds a small site of
//! clean guide pages and one page with the defect's edit, then asserts the wanted code fires on
//! that page's own URL. The clean pages must not fire it.

use super::testutil::{page, site};
use super::{page_checks, site_checks};
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};

const DEFECT_URL: &str = "https://x.test/guides/defect.html";

/// A guide page shaped like the benchmark's control: a byline, Article JSON-LD and a footer with
/// the privacy link. Each flag removes one of the signals the defect cases take away.
fn guide(url: &str, author: bool, date: bool, privacy: bool) -> CrawledPage {
    let author_json = if author {
        "\"author\":{\"@type\":\"Person\",\"name\":\"Ana Reyes\"},"
    } else {
        ""
    };
    let date_json = if date {
        "\"datePublished\":\"2026-03-04\",\"dateModified\":\"2026-05-19\","
    } else {
        ""
    };
    let byline = match (author, date) {
        (true, true) => "<p class=\"byline\">By <span rel=\"author\">Ana Reyes</span> &middot; Updated <time datetime=\"2026-05-19\">19 May 2026</time></p>",
        (true, false) => "<p class=\"byline\">By <span rel=\"author\">Ana Reyes</span></p>",
        (false, true) => "<p class=\"meta\">Updated <time datetime=\"2026-05-19\">19 May 2026</time></p>",
        (false, false) => "",
    };
    let link = if privacy {
        "<a href=\"/privacy.html\">Privacy</a> "
    } else {
        ""
    };
    let html = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Frost notes</title>\
         <meta name=\"description\" content=\"Plain notes on frost protection for the home garden.\">\
         <script type=\"application/ld+json\">{{\"@context\":\"https://schema.org\",\"@type\":\"Article\",\
         \"headline\":\"Frost notes\",{author_json}{date_json}\"image\":\"https://x.test/og.png\"}}</script>\
         </head><body><a class=\"skip-link\" href=\"#main\">Skip to main content</a>\
         <main id=\"main\"><article><h1>Frost notes</h1>{byline}\
         <p>Many people underestimate how much preparation frost protection needs before planting.</p>\
         <p>Record the dates of first frost and first harvest, so the next plan reflects the season.</p>\
         </article></main><footer><p>&copy; 2026 Harbor Garden Guides. {link}<a href=\"/terms.html\">Terms</a></p></footer>\
         </body></html>"
    );
    page(url, &html)
}

/// Clean guide pages plus one defect page, with a privacy page so the policy counts as present.
fn crawl(author: bool, date: bool, privacy: bool) -> SiteInputs {
    let mut pages = vec![
        page("https://x.test/", "<html><head><title>Home</title></head><body><nav><a href=\"/about.html\">About</a></nav><main><p>Welcome to the garden guides.</p></main><footer><a href=\"/privacy.html\">Privacy</a></footer></body></html>"),
        page("https://x.test/privacy.html", "<html><head><title>Privacy</title></head><body><main><h1>Privacy policy</h1><p>How we handle data.</p></main></body></html>"),
    ];
    for i in 0..9 {
        pages.push(guide(
            &format!("https://x.test/guides/clean-{i}.html"),
            true,
            true,
            true,
        ));
    }
    pages.push(guide(DEFECT_URL, author, date, privacy));
    site(pages)
}

/// Codes that fire on the defect page's own URL, site-level checks included.
fn on_defect(inputs: &SiteInputs) -> Vec<&'static str> {
    let mut found: Vec<Finding> = site_checks(inputs);
    for p in &inputs.pages {
        found.extend(page_checks(inputs, p, false));
    }
    found
        .into_iter()
        .filter(|f| f.url.as_deref() == Some(DEFECT_URL))
        .map(|f| f.code)
        .collect()
}

#[test]
fn clean_guides_fire_none_of_the_defect_codes() {
    let inputs = crawl(true, true, true);
    let clean_fires: Vec<&'static str> = inputs
        .pages
        .iter()
        .filter(|p| p.url.contains("clean-"))
        .flat_map(|p| {
            let mut found: Vec<Finding> = page_checks(&inputs, p, false);
            found.extend(site_checks(&inputs));
            found
                .into_iter()
                .filter(|f| f.url.as_deref() == Some(p.url.as_str()))
                .map(|f| f.code)
                .collect::<Vec<_>>()
        })
        .collect();
    for code in [
        "EEAT_AUTHOR_MISSING",
        "EEAT_DATE_MISSING",
        "EEAT_PRIVACY_UNLINKED",
        "LOCAL_GEO_META_INVALID",
    ] {
        assert!(!clean_fires.contains(&code), "clean guide fires {code}");
    }
}

#[test]
fn missing_byline_is_author_missing_on_the_page() {
    let codes = on_defect(&crawl(false, true, true));
    assert!(codes.contains(&"EEAT_AUTHOR_MISSING"), "{codes:?}");
    // The page with its author is clean.
    assert!(!on_defect(&crawl(true, true, true)).contains(&"EEAT_AUTHOR_MISSING"));
}

#[test]
fn missing_dates_are_date_missing_on_the_page() {
    let codes = on_defect(&crawl(true, false, true));
    assert!(codes.contains(&"EEAT_DATE_MISSING"), "{codes:?}");
    assert!(!on_defect(&crawl(true, true, true)).contains(&"EEAT_DATE_MISSING"));
}

#[test]
fn footer_without_privacy_link_is_unlinked_on_the_page() {
    let codes = on_defect(&crawl(true, true, false));
    assert!(codes.contains(&"EEAT_PRIVACY_UNLINKED"), "{codes:?}");
    assert!(!on_defect(&crawl(true, true, true)).contains(&"EEAT_PRIVACY_UNLINKED"));
}

#[test]
fn out_of_range_geo_position_is_invalid_meta() {
    let inputs = |meta: &str| {
        let html = format!(
            "<!DOCTYPE html><html><head><title>Garden</title>{meta}</head><body><main><p>Shop in the valley.</p></main></body></html>"
        );
        site(vec![page("https://x.test/shop.html", &html)])
    };
    let bad = inputs(
        "<meta name=\"geo.position\" content=\"999;999\"><meta name=\"ICBM\" content=\"999, 999\">",
    );
    let codes: Vec<&str> = page_checks(&bad, &bad.pages[0], false)
        .iter()
        .map(|f| f.code)
        .collect();
    assert!(codes.contains(&"LOCAL_GEO_META_INVALID"), "{codes:?}");
    let good = inputs("<meta name=\"geo.position\" content=\"51.5;-0.12\">");
    assert!(!page_checks(&good, &good.pages[0], false)
        .iter()
        .any(|f| f.code == "LOCAL_GEO_META_INVALID"));
}
