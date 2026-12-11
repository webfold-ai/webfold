//! Tests for the link rules, the shared helpers and the test support used by the submodules.

pub(super) mod support {
    use super::super::{page_checks, site_checks};
    use crate::seo::SeoAnalysis;
    use crate::seo_audit::{CrawledPage, Finding, SiteInputs};

    /// A 200 page with the given HTML and an analysis that carries only its URL.
    pub fn page(url: &str, html: &str) -> CrawledPage {
        CrawledPage {
            url: url.into(),
            status: 200,
            html: html.into(),
            analysis: SeoAnalysis {
                url: url.into(),
                resolved_url: url.into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// Inputs for the given pages; the first page is the start page.
    pub fn site(pages: Vec<CrawledPage>) -> SiteInputs {
        SiteInputs {
            start_url: pages.first().map(|p| p.url.clone()).unwrap_or_default(),
            pages,
            ..Default::default()
        }
    }

    /// Every finding the family emits for the inputs.
    pub fn run(inputs: &SiteInputs) -> Vec<Finding> {
        let mut out = Vec::new();
        for (i, p) in inputs.pages.iter().enumerate() {
            out.extend(page_checks(inputs, p, i == 0));
        }
        out.extend(site_checks(inputs));
        out
    }

    pub fn has(findings: &[Finding], code: &str) -> bool {
        findings.iter().any(|f| f.code == code)
    }
}

use self::support::{has, page, run, site};
use super::*;

/// A single-page site whose start page has the given body.
fn hub(html_body: &str) -> Vec<CrawledPage> {
    vec![page("https://ex.test/", html_body)]
}

#[test]
fn dead_end_page_is_flagged_and_linked_page_is_not() {
    let dead = run(&site(hub("<p>No links here.</p>")));
    assert!(has(&dead, "LINK_DEAD_END"));
    let linked = run(&site(hub(r#"<a href="/a">A</a>"#)));
    assert!(!has(&linked, "LINK_DEAD_END"));
    let thanks = run(&site(vec![page(
        "https://ex.test/thank-you",
        "<p>Done</p>",
    )]));
    assert!(
        !has(&thanks, "LINK_DEAD_END"),
        "confirmation pages are excluded"
    );
}

#[test]
fn excessive_internal_links_are_flagged() {
    let many: String = (0..101)
        .map(|i| format!(r#"<a href="/p{i}">p{i}</a>"#))
        .collect();
    assert!(has(&run(&site(hub(&many))), "LINK_EXCESSIVE_LINKS"));
    assert!(!has(
        &run(&site(hub(r#"<a href="/a">a</a>"#))),
        "LINK_EXCESSIVE_LINKS"
    ));
}

#[test]
fn https_page_linking_to_http_is_a_downgrade() {
    let bad = run(&site(hub(r#"<a href="http://ex.test/a">a</a>"#)));
    assert!(has(&bad, "LINK_HTTPS_DOWNGRADE"));
    let ok = run(&site(hub(r#"<a href="https://ex.test/a">a</a>"#)));
    assert!(!has(&ok, "LINK_HTTPS_DOWNGRADE"));
}

#[test]
fn external_link_count_over_limit_is_flagged() {
    let many: String = (0..101)
        .map(|i| format!(r#"<a href="https://other{i}.test/">x</a>"#))
        .collect();
    assert!(has(&run(&site(hub(&many))), "LINK_EXTERNAL_COUNT"));
    assert!(!has(
        &run(&site(hub(r#"<a href="https://o.test/">x</a>"#))),
        "LINK_EXTERNAL_COUNT"
    ));
}

#[test]
fn invalid_hrefs_cover_empty_and_malformed_and_javascript() {
    assert!(has(
        &run(&site(hub(r#"<a href="">x</a>"#))),
        "LINK_INVALID_HREF"
    ));
    assert!(has(
        &run(&site(hub(r#"<a href="javascript:go()">x</a>"#))),
        "LINK_INVALID_HREF"
    ));
    assert!(has(
        &run(&site(hub(r#"<a href="https://">x</a>"#))),
        "LINK_INVALID_HREF"
    ));
    assert!(!has(
        &run(&site(hub(r#"<a href="/ok">x</a>"#))),
        "LINK_INVALID_HREF"
    ));
}

#[test]
fn tel_and_mailto_values_are_validated() {
    let bad = run(&site(hub(
        r#"<a href="tel:12">a</a><a href="mailto:me">b</a>"#,
    )));
    assert!(has(&bad, "LINK_TEL_MAILTO_FORMAT"));
    let ok = run(&site(hub(
        r#"<a href="tel:+61 2 9999 1234">a</a><a href="mailto:me@ex.test">b</a><a href="mailto:?subject=x">c</a>"#,
    )));
    assert!(!has(&ok, "LINK_TEL_MAILTO_FORMAT"));
}

#[test]
fn localhost_and_file_hrefs_are_flagged() {
    assert!(has(
        &run(&site(hub(r#"<a href="http://localhost:3000/x">x</a>"#))),
        "LINK_LOCALHOST_HREF"
    ));
    assert!(has(
        &run(&site(hub(r#"<a href="file:///etc/x">x</a>"#))),
        "LINK_FILE_PROTOCOL_HREF"
    ));
    assert!(has(
        &run(&site(hub(r#"<a href="C:\docs\x">x</a>"#))),
        "LINK_FILE_PROTOCOL_HREF"
    ));
    assert!(!has(
        &run(&site(hub(r#"<a href="https://ex.test/">x</a>"#))),
        "LINK_LOCALHOST_HREF"
    ));
}

#[test]
fn same_page_and_cross_page_fragments_must_resolve() {
    let pages = vec![
        page(
            "https://ex.test/",
            r##"<a href="#missing">x</a><a href="/b#here">y</a><a href="#top">z</a>"##,
        ),
        page("https://ex.test/b", r#"<h2 id="here">B</h2>"#),
    ];
    let findings = run(&site(pages));
    let broken: Vec<&Finding> = findings
        .iter()
        .filter(|f| f.code == "LINK_BROKEN_FRAGMENT")
        .collect();
    assert_eq!(
        broken.len(),
        1,
        "only #missing is broken; #top and #here resolve"
    );
    assert!(broken[0].message.contains("#missing"));
}

#[test]
fn whitespace_in_href_is_flagged() {
    assert!(has(
        &run(&site(hub("<a href=\" /a \">x</a>"))),
        "LINK_WHITESPACE_HREF"
    ));
    assert!(!has(
        &run(&site(hub(r#"<a href="/a">x</a>"#))),
        "LINK_WHITESPACE_HREF"
    ));
}

#[test]
fn non_http_protocols_are_flagged_but_mailto_is_not() {
    assert!(has(
        &run(&site(hub(r#"<a href="ftp://ex.test/x">x</a>"#))),
        "LINK_NON_HTTP_PROTOCOL"
    ));
    assert!(has(
        &run(&site(hub(r#"<a href="intent://x">x</a>"#))),
        "LINK_NON_HTTP_PROTOCOL"
    ));
    assert!(!has(
        &run(&site(hub(r#"<a href="mailto:me@ex.test">x</a>"#))),
        "LINK_NON_HTTP_PROTOCOL"
    ));
}

#[test]
fn onclick_navigation_without_href_is_flagged() {
    assert!(has(
        &run(&site(hub(r#"<a onclick="go('/x')">x</a>"#))),
        "LINK_ONCLICK_NAV"
    ));
    assert!(!has(
        &run(&site(hub(r#"<a href="/x" onclick="track()">x</a>"#))),
        "LINK_ONCLICK_NAV"
    ));
}

#[test]
fn empty_and_generic_anchors_are_separate_rules() {
    let empty = run(&site(hub(r#"<a href="/x"></a>"#)));
    assert!(has(&empty, "LINK_ANCHOR_EMPTY"));
    let icon = run(&site(hub(
        r#"<a href="/x"><img src="a.png" alt="Pricing"></a>"#,
    )));
    assert!(
        !has(&icon, "LINK_ANCHOR_EMPTY"),
        "an image alt is an accessible name"
    );
    let generic = run(&site(hub(r#"<a href="/x">click here</a>"#)));
    let flagged = generic.iter().find(|f| f.code == "LINK_ANCHOR_GENERIC");
    assert!(
        flagged.is_some_and(|f| !f.penalized),
        "generic anchors are advisory"
    );
    assert!(!has(
        &run(&site(hub(r#"<a href="/x">Pricing plans</a>"#))),
        "LINK_ANCHOR_GENERIC"
    ));
}

#[test]
fn nofollow_on_internal_links_is_flagged() {
    assert!(has(
        &run(&site(hub(r#"<a href="/x" rel="nofollow">x</a>"#))),
        "LINK_NOFOLLOW_INTERNAL"
    ));
    assert!(!has(
        &run(&site(hub(
            r#"<a href="https://other.test/" rel="nofollow">x</a>"#
        ))),
        "LINK_NOFOLLOW_INTERNAL"
    ));
}

#[test]
fn orphan_and_weak_pages_follow_inbound_counts() {
    let pages = vec![
        page("https://ex.test/", r#"<a href="/one">one</a>"#),
        page("https://ex.test/one", r#"<a href="/">home</a>"#),
        page("https://ex.test/lost", r#"<a href="/">home</a>"#),
    ];
    let findings = run(&site(pages));
    let orphan = findings.iter().find(|f| f.code == "LINK_ORPHAN_PAGE");
    assert_eq!(
        orphan.and_then(|f| f.url.as_deref()),
        Some("https://ex.test/lost")
    );
    let weak = findings.iter().find(|f| f.code == "LINK_WEAK_INBOUND");
    assert_eq!(
        weak.and_then(|f| f.url.as_deref()),
        Some("https://ex.test/one")
    );
    assert!(!findings
        .iter()
        .any(|f| f.code == "LINK_ORPHAN_PAGE" && f.url.as_deref() == Some("https://ex.test/")));
}

#[test]
fn noindex_pages_are_not_orphans() {
    let mut lost = page("https://ex.test/private", "<p>x</p>");
    lost.analysis.robots = Some("noindex".into());
    let pages = vec![
        page("https://ex.test/", r#"<a href="/a">a</a>"#),
        page("https://ex.test/a", r#"<a href="/">h</a>"#),
        lost,
    ];
    assert!(!has(&run(&site(pages)), "LINK_ORPHAN_PAGE"));
}

#[test]
fn nofollow_inbound_links_do_not_pass_equity() {
    let pages = vec![
        page("https://ex.test/", r#"<a href="/x" rel="nofollow">x</a>"#),
        page("https://ex.test/x", "<p>x</p>"),
    ];
    assert!(has(&run(&site(pages)), "LINK_INBOUND_ALL_NOFOLLOW"));
}

#[test]
fn click_depth_counts_followed_links_from_the_start_page() {
    let chain = [
        ("https://ex.test/", "/a"),
        ("https://ex.test/a", "/b"),
        ("https://ex.test/b", "/c"),
        ("https://ex.test/c", "/d"),
    ];
    let mut pages: Vec<CrawledPage> = chain
        .iter()
        .map(|(u, next)| page(u, &format!(r#"<a href="{next}">next</a>"#)))
        .collect();
    pages.push(page("https://ex.test/d", r#"<a href="/">home</a>"#));
    let findings = run(&site(pages));
    let deep = findings.iter().find(|f| f.code == "LINK_CLICK_DEPTH");
    assert_eq!(
        deep.and_then(|f| f.url.as_deref()),
        Some("https://ex.test/d")
    );
}

#[test]
fn pages_linked_only_from_chrome_are_flagged() {
    let pages = vec![
        page(
            "https://ex.test/",
            r#"<nav><a href="/x">x</a></nav><a href="/y">y</a>"#,
        ),
        page("https://ex.test/x", r#"<a href="/">h</a>"#),
        page("https://ex.test/y", r#"<a href="/">h</a>"#),
    ];
    let findings = run(&site(pages));
    let chrome = findings
        .iter()
        .find(|f| f.code == "LINK_CHROME_ONLY_INBOUND");
    assert_eq!(
        chrome.and_then(|f| f.url.as_deref()),
        Some("https://ex.test/x")
    );
}

#[test]
fn generic_inbound_anchors_are_flagged() {
    let pages = vec![
        page("https://ex.test/", r#"<a href="/x">read more</a>"#),
        page("https://ex.test/x", r#"<a href="/">h</a>"#),
    ];
    assert!(has(&run(&site(pages)), "LINK_INBOUND_GENERIC_ANCHORS"));
}

#[test]
fn generic_anchor_density_needs_thirty_anchors_and_a_fifth_generic() {
    let generic_heavy: String = (0..30)
        .map(|i| format!(r#"<a href="/p{i}">read more</a>"#))
        .collect();
    let pages: Vec<CrawledPage> = std::iter::once(page("https://ex.test/", &generic_heavy))
        .chain((0..30).map(|i| page(&format!("https://ex.test/p{i}"), r#"<a href="/">home</a>"#)))
        .collect();
    assert!(has(&run(&site(pages)), "LINK_GENERIC_ANCHOR_DENSITY"));
    let few = vec![page("https://ex.test/", r#"<a href="/x">read more</a>"#)];
    assert!(!has(&run(&site(few)), "LINK_GENERIC_ANCHOR_DENSITY"));
}

#[test]
fn anchor_mismatch_needs_a_shared_word_with_the_destination() {
    let mut target = page("https://ex.test/fridge-repairs", "<h1>Fridge repairs</h1>");
    target.analysis.title = "Fridge repairs | Ex".into();
    let source = page(
        "https://ex.test/",
        r#"<a href="/fridge-repairs">fridge repair</a><a href="/fridge-repairs">Oven servicing</a>"#,
    );
    let pages = vec![source, target];
    let findings = run(&site(pages));
    let mismatch: Vec<&Finding> = findings
        .iter()
        .filter(|f| f.code == "LINK_ANCHOR_MISMATCH")
        .collect();
    assert_eq!(
        mismatch.len(),
        0,
        "the two anchors combine and share 'repair' with the title"
    );
    let mut target2 = page("https://ex.test/fridge-repairs", "<h1>Fridge repairs</h1>");
    target2.analysis.title = "Fridge repairs | Ex".into();
    let source2 = page(
        "https://ex.test/",
        r#"<a href="/fridge-repairs">Oven servicing</a>"#,
    );
    assert!(has(
        &run(&site(vec![source2, target2])),
        "LINK_ANCHOR_MISMATCH"
    ));
}

#[test]
fn anchor_conflicts_flag_the_minority_destination() {
    let mut pages: Vec<CrawledPage> = (0..10)
        .map(|i| {
            page(
                &format!("https://ex.test/s{i}"),
                r#"<a href="/main">Pricing plans</a>"#,
            )
        })
        .collect();
    pages.push(page(
        "https://ex.test/s10",
        r#"<a href="/other">Pricing plans</a>"#,
    ));
    pages.push(page("https://ex.test/main", "<p>m</p>"));
    pages.push(page("https://ex.test/other", "<p>o</p>"));
    assert!(has(&run(&site(pages)), "LINK_ANCHOR_TARGET_CONFLICT"));
}

#[test]
fn nav_divergence_flags_a_page_missing_the_shared_navigation() {
    let nav = r#"<header><a href="/a">A</a><a href="/b">B</a></header>"#;
    let mut pages: Vec<CrawledPage> = (0..10)
        .map(|i| {
            page(
                &format!("https://ex.test/s{i}"),
                &format!("{nav}<p>{i}</p>"),
            )
        })
        .collect();
    pages.push(page(
        "https://ex.test/odd",
        r#"<header><a href="/a">A</a></header>"#,
    ));
    pages.push(page("https://ex.test/a", "<p>a</p>"));
    pages.push(page("https://ex.test/b", "<p>b</p>"));
    let findings = run(&site(pages));
    assert!(
        findings
            .iter()
            .any(|f| f.code == "LINK_NAV_DIVERGENT"
                && f.url.as_deref() == Some("https://ex.test/odd"))
    );
}

#[test]
fn broken_same_site_resources_on_the_start_page_are_flagged() {
    use crate::seo_rules::{AssetKind, AssetProbe, Probe};
    let mut inputs = site(vec![page("https://ex.test/", "<p>x</p>")]);
    inputs.probes.assets = vec![AssetProbe {
        kind: AssetKind::Stylesheet,
        probe: Probe {
            url: "https://ex.test/site.css".into(),
            status: 404,
            ..Default::default()
        },
    }];
    assert!(has(&run(&inputs), "LINK_BROKEN_RESOURCE"));
}

#[test]
fn helpers_split_hrefs_and_match_words() {
    assert_eq!(
        split_href("https://ex.test/a", "b#c"),
        Some(("https://ex.test/b".into(), Some("c".into())))
    );
    assert_eq!(split_href("https://ex.test/a", "javascript:x"), None);
    assert!(words_match("repair", "repairs"));
    assert!(!words_match("fridge", "oven"));
    assert!(
        words_match("lg", "lg"),
        "two-letter words match by equality"
    );
    assert!(same_site(
        "https://cdn.ex.test/x.png",
        "https://www.ex.test/"
    ));
    assert!(!same_site("https://other.test/x.png", "https://ex.test/"));
    assert_eq!(path_of("https://ex.test/a/b?c=1#d"), "/a/b");
    assert!(scheme_of("mailto:x").is_some());
    assert!(scheme_of("/a:b").is_none());
}

#[test]
fn mixed_inbound_follow_is_advisory() {
    let pages = vec![
        page(
            "https://ex.test/",
            r#"<a href="/x">read the guide to tea</a>"#,
        ),
        page(
            "https://ex.test/other",
            r#"<a href="/x" rel="nofollow">tea guide</a>"#,
        ),
        page("https://ex.test/x", r#"<a href="/">home</a>"#),
    ];
    let findings = run(&site(pages));
    let mixed = findings.iter().find(|f| {
        f.code == "LINK_INBOUND_MIXED_FOLLOW" && f.url.as_deref() == Some("https://ex.test/x")
    });
    assert!(mixed.is_some_and(|f| !f.penalized));
}

#[test]
fn a_well_linked_site_triggers_none_of_the_link_structure_rules() {
    let head = r#"<html lang="en"><head><title>Tea shop</title><meta name="viewport" content="width=device-width, initial-scale=1"></head>"#;
    let nav = r#"<nav><a href="/">Home</a><a href="/tea">Tea</a></nav>"#;
    let pages = vec![
        page(
            "https://ex.test/",
            &format!(
                r#"{head}<body>{nav}<h1>Tea shop</h1><p><a href="/tea/green">Green tea guide</a> and <a href="/tea/black">black tea</a>, see <a href="/tea">tea</a>.</p></body>"#
            ),
        ),
        page(
            "https://ex.test/tea",
            &format!(
                r#"{head}<body>{nav}<h1>Tea</h1><p><a href="/tea/green">green</a> <a href="/tea/black">black</a></p></body>"#
            ),
        ),
        page(
            "https://ex.test/tea/green",
            &format!(
                r#"{head}<body>{nav}<h1>Green tea</h1><p><a href="/tea/black">black tea</a> <a href="/">home</a></p></body>"#
            ),
        ),
        page(
            "https://ex.test/tea/black",
            &format!(
                r#"{head}<body>{nav}<h1>Black tea</h1><p><a href="/tea/green">green tea</a> <a href="/">home</a></p></body>"#
            ),
        ),
    ];
    let findings = run(&site(pages));
    for code in [
        "LINK_ORPHAN_PAGE",
        "LINK_WEAK_INBOUND",
        "LINK_INBOUND_ALL_NOFOLLOW",
        "LINK_INBOUND_GENERIC_ANCHORS",
        "LINK_CHROME_ONLY_INBOUND",
        "LINK_CLICK_DEPTH",
        "LINK_NAV_DIVERGENT",
        "LINK_ANCHOR_TARGET_CONFLICT",
        "LINK_BROKEN_FRAGMENT",
        "LINK_FILE_PROTOCOL_HREF",
        "LINK_LOCALHOST_HREF",
        "LINK_DEAD_END",
    ] {
        assert!(
            !has(&findings, code),
            "{code} fired on a well-linked site: {findings:?}"
        );
    }
}

#[test]
fn followed_inbound_links_keep_a_page_out_of_the_nofollow_rule() {
    let pages = vec![
        page("https://ex.test/", r#"<a href="/x">Pricing for teams</a>"#),
        page("https://ex.test/x", r#"<a href="/">home</a>"#),
    ];
    let findings = run(&site(pages));
    assert!(!has(&findings, "LINK_INBOUND_ALL_NOFOLLOW"));
    assert!(!has(&findings, "LINK_INBOUND_GENERIC_ANCHORS"));
}

#[test]
fn a_single_consistent_destination_is_not_a_conflict() {
    let mut pages: Vec<CrawledPage> = (0..10)
        .map(|i| {
            page(
                &format!("https://ex.test/s{i}"),
                r#"<a href="/main">Pricing plans</a>"#,
            )
        })
        .collect();
    pages.push(page("https://ex.test/main", "<p>m</p>"));
    assert!(!has(&run(&site(pages)), "LINK_ANCHOR_TARGET_CONFLICT"));
}

#[test]
fn identical_navigation_on_every_page_does_not_diverge() {
    let nav = r#"<header><a href="/a">A</a><a href="/b">B</a></header>"#;
    let mut pages: Vec<CrawledPage> = (0..10)
        .map(|i| {
            page(
                &format!("https://ex.test/s{i}"),
                &format!("{nav}<p>{i}</p>"),
            )
        })
        .collect();
    pages.push(page("https://ex.test/a", "<p>a</p>"));
    pages.push(page("https://ex.test/b", "<p>b</p>"));
    assert!(!has(&run(&site(pages)), "LINK_NAV_DIVERGENT"));
}

#[test]
fn a_resource_that_loads_is_not_broken() {
    use crate::seo_rules::{AssetKind, AssetProbe, Probe};
    let mut inputs = site(vec![page("https://ex.test/", "<p>x</p>")]);
    inputs.probes.assets = vec![AssetProbe {
        kind: AssetKind::Stylesheet,
        probe: Probe {
            url: "https://ex.test/site.css".into(),
            status: 200,
            ..Default::default()
        },
    }];
    assert!(!has(&run(&inputs), "LINK_BROKEN_RESOURCE"));
}

#[test]
fn file_and_onclick_rules_fire_on_their_own_markup_only() {
    assert!(!has(
        &run(&site(vec![page(
            "https://ex.test/",
            r#"<a href="https://ex.test/">x</a>"#
        )])),
        "LINK_FILE_PROTOCOL_HREF"
    ));
    let div_nav = r#"<div onclick="location.href='/x'">Go</div>"#;
    assert!(has(
        &run(&site(vec![page("https://ex.test/", div_nav)])),
        "LINK_ONCLICK_NAV"
    ));
    let div_plain = r#"<div onclick="openMenu()">Menu</div>"#;
    assert!(!has(
        &run(&site(vec![page("https://ex.test/", div_plain)])),
        "LINK_ONCLICK_NAV"
    ));
}
