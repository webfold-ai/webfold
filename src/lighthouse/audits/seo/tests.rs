//! Offline tests of the SEO group: each audit fails, passes, or is not applicable or in error;
//! the robots matcher and validator; and the registry against `config::categories()`.

use super::robots::{validate, Rules};
use super::AUDITS;
use crate::lighthouse::artifacts::{
    AnchorElement, Artifacts, FetchedText, LinkElement, MetaElement,
};
use crate::lighthouse::config;
use crate::lighthouse::lantern::Metrics;
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode, Settings};
use crate::seo_audit::SiteInputs;

fn run(id: &str, artifacts: &Artifacts) -> AuditResult {
    let settings = Settings::default();
    let metrics = Metrics::default();
    let inputs = SiteInputs::default();
    let cx = AuditCx {
        artifacts,
        settings: &settings,
        metrics: &metrics,
        inputs: &inputs,
        findings: &[],
    };
    let def = AUDITS
        .iter()
        .find(|d| d.id == id)
        .expect("the audit is registered");
    (def.run)(&cx)
}

const PAGE: &str = "https://example.com/blog/post";

/// Artifacts for `PAGE` with the given edits.
fn page(f: impl FnOnce(&mut Artifacts)) -> Artifacts {
    let mut artifacts = Artifacts::default();
    artifacts.url.requested_url = PAGE.to_string();
    artifacts.url.main_document_url = PAGE.to_string();
    artifacts.url.final_displayed_url = PAGE.to_string();
    artifacts.main_document_status = 200;
    f(&mut artifacts);
    artifacts
}

fn robots(content: &str, status: u16) -> FetchedText {
    FetchedText {
        status,
        content: Some(content.to_string()),
        content_type: Some("text/plain".to_string()),
        url: "https://example.com/robots.txt".to_string(),
        error: None,
    }
}

fn meta(name: &str, content: &str) -> MetaElement {
    MetaElement {
        name: Some(name.to_string()),
        content: Some(content.to_string()),
        selector: format!("meta[name={name}]"),
        ..MetaElement::default()
    }
}

fn link(rel: &str, href_raw: &str, hreflang: Option<&str>, source: &'static str) -> LinkElement {
    LinkElement {
        rel: rel.to_string(),
        href: Some(href_raw.to_string()),
        href_raw: Some(href_raw.to_string()),
        hreflang: hreflang.map(str::to_string),
        source,
        selector: format!("link[rel={rel}]"),
        ..LinkElement::default()
    }
}

fn anchor(raw: &str, resolved: &str, text: &str) -> AnchorElement {
    AnchorElement {
        href: resolved.to_string(),
        raw_href: raw.to_string(),
        text: text.to_string(),
        selector: "a".to_string(),
        snippet: format!("<a href=\"{raw}\">"),
        attribute_names: vec!["href".to_string()],
        ..AnchorElement::default()
    }
}

/// An anchor with no `href`, carrying the named attributes (lowercase) and an optional listener.
fn placeholder_anchor(attributes: &[&str], listeners: &[&str]) -> AnchorElement {
    AnchorElement {
        text: "Menu".to_string(),
        selector: "a".to_string(),
        snippet: "<a>".to_string(),
        attribute_names: attributes.iter().map(|a| a.to_string()).collect(),
        listeners: listeners.iter().map(|l| l.to_string()).collect(),
        ..AnchorElement::default()
    }
}

#[test]
fn an_anchor_without_href_passes_only_with_an_href_associated_attribute() {
    // Lighthouse's rule: no href and none of target, download, ping, rel, hreflang, type or referrerpolicy is a
    // placeholder, which passes unless a listener makes it a control. With one of those attributes the anchor is
    // judged as a link, and an anchor with no href fails.
    let plain = page(|a| a.anchor_elements = vec![placeholder_anchor(&["class"], &[])]);
    assert_eq!(run("crawlable-anchors", &plain).score, Some(1.0));
    let listened = page(|a| a.anchor_elements = vec![placeholder_anchor(&["class"], &["click"])]);
    assert_eq!(run("crawlable-anchors", &listened).score, Some(0.0));
    let download = page(|a| a.anchor_elements = vec![placeholder_anchor(&["download"], &[])]);
    assert_eq!(run("crawlable-anchors", &download).score, Some(0.0));
    let type_attr = page(|a| a.anchor_elements = vec![placeholder_anchor(&["type"], &[])]);
    assert_eq!(run("crawlable-anchors", &type_attr).score, Some(0.0));
}

// ── robots matcher and validator ─────────────────────────────────────────────────────────

#[test]
fn robots_group_for_the_agent_wins_over_the_generic_group() {
    let rules = Rules::parse("User-agent: *\nDisallow: /\n\nUser-agent: Googlebot\nAllow: /\n");
    assert!(rules.decide("/page", Some("Googlebot")).0);
    assert!(!rules.decide("/page", Some("bingbot")).0);
    assert!(!rules.decide("/page", None).0);
}

#[test]
fn robots_longest_match_then_allow_on_a_tie() {
    let rules = Rules::parse(
        "User-agent: *\nDisallow: /private\nAllow: /private/open\nDisallow: /x\nAllow: /x\n",
    );
    assert_eq!(rules.decide("/private/open/a", None), (true, Some(3)));
    assert_eq!(rules.decide("/private/closed", None), (false, Some(2)));
    assert!(rules.decide("/x", None).0);
}

#[test]
fn robots_wildcard_and_end_anchor() {
    let rules = Rules::parse("User-agent: *\nDisallow: /*.pdf$\n");
    assert!(!rules.decide("/files/a.pdf", None).0);
    assert!(rules.decide("/files/a.pdf?x=1", None).0);
    assert!(rules.decide("/files/a.html", None).0);
}

#[test]
fn robots_validator_reports_each_broken_line() {
    let valid = validate("User-agent: *\nDisallow: /tmp\nSitemap: https://example.com/s.xml\n");
    assert!(valid.is_empty());
    let broken = validate(
        "Disallow: /a\nFoo: bar\nUser-agent: *\nAllow: tmp\nDisallow: /a$b\nSitemap: nope\n",
    );
    let lines: Vec<usize> = broken.iter().map(|p| p.line_no).collect();
    assert_eq!(lines, vec![1, 2, 4, 5, 6]);
}

// ── robots-txt ───────────────────────────────────────────────────────────────────────────

#[test]
fn robots_txt_passes_a_valid_file() {
    let artifacts = page(|a| a.robots_txt = robots("User-agent: *\nDisallow: /admin\n", 200));
    assert_eq!(run("robots-txt", &artifacts).score, Some(1.0));
}

#[test]
fn robots_txt_fails_on_a_validation_error() {
    let artifacts = page(|a| a.robots_txt = robots("Disallow: /admin\n", 200));
    let result = run("robots-txt", &artifacts);
    assert_eq!(result.score, Some(0.0));
    assert_eq!(
        result.details.expect("a table")["items"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
}

#[test]
fn robots_txt_client_error_and_empty_file_are_not_applicable() {
    let missing = page(|a| {
        a.robots_txt = FetchedText {
            status: 404,
            ..FetchedText::default()
        }
    });
    assert_eq!(
        run("robots-txt", &missing).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
    let empty = page(|a| a.robots_txt = robots("", 200));
    assert_eq!(
        run("robots-txt", &empty).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
}

#[test]
fn robots_txt_server_error_fails_and_missing_fetch_is_an_error() {
    let down = page(|a| {
        a.robots_txt = FetchedText {
            status: 503,
            ..FetchedText::default()
        }
    });
    assert_eq!(run("robots-txt", &down).score, Some(0.0));
    let not_requested = page(|_| {});
    assert_eq!(
        run("robots-txt", &not_requested).score_display_mode,
        ScoreDisplayMode::Error
    );
}

// ── is-crawlable ─────────────────────────────────────────────────────────────────────────

#[test]
fn is_crawlable_passes_when_a_bot_is_allowed() {
    let artifacts = page(|a| {
        a.robots_txt = robots("User-agent: Googlebot\nDisallow: /\n", 200);
    });
    let result = run("is-crawlable", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(result.warnings.len(), 1);
}

#[test]
fn is_crawlable_fails_when_every_bot_is_blocked_by_a_meta_tag() {
    let artifacts = page(|a| {
        a.meta_elements = vec![meta("robots", "noindex, nofollow")];
        a.robots_txt = robots("", 200);
    });
    let result = run("is-crawlable", &artifacts);
    assert_eq!(result.score, Some(0.0));
    assert_eq!(
        result.details.expect("a table")["items"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
}

#[test]
fn is_crawlable_fails_on_a_generic_robots_disallow() {
    let artifacts = page(|a| a.robots_txt = robots("User-agent: *\nDisallow: /\n", 200));
    assert_eq!(run("is-crawlable", &artifacts).score, Some(0.0));
}

#[test]
fn is_crawlable_reads_the_x_robots_tag_header() {
    let artifacts = page(|a| {
        a.main_document_headers = vec![("X-Robots-Tag".to_string(), "none".to_string())];
        a.robots_txt = robots("", 200);
    });
    assert_eq!(run("is-crawlable", &artifacts).score, Some(0.0));
}

#[test]
fn is_crawlable_without_robots_fetch_is_an_error() {
    let result = run("is-crawlable", &page(|_| {}));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
}

// ── http-status-code ─────────────────────────────────────────────────────────────────────

#[test]
fn http_status_code_fails_on_a_client_error_and_passes_on_success() {
    let gone = page(|a| a.main_document_status = 404);
    let result = run("http-status-code", &gone);
    assert_eq!(result.score, Some(0.0));
    assert_eq!(result.display_value.as_deref(), Some("404"));
    assert_eq!(run("http-status-code", &page(|_| {})).score, Some(1.0));
}

#[test]
fn http_status_code_without_a_status_is_an_error() {
    let artifacts = page(|a| a.main_document_status = 0);
    assert_eq!(
        run("http-status-code", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

// ── meta-description and structured-data ─────────────────────────────────────────────────

#[test]
fn meta_description_passes_with_text_and_fails_when_missing_or_blank() {
    let good = page(|a| a.meta_elements = vec![meta("description", "A guide to rust.")]);
    assert_eq!(run("meta-description", &good).score, Some(1.0));
    let blank = page(|a| a.meta_elements = vec![meta("description", "   ")]);
    assert_eq!(run("meta-description", &blank).score, Some(0.0));
    let missing = page(|a| a.meta_elements = vec![meta("keywords", "rust")]);
    assert_eq!(run("meta-description", &missing).score, Some(0.0));
}

#[test]
fn meta_description_is_an_error_when_meta_elements_were_not_gathered() {
    let artifacts = page(|a| a.error = Some("the page was not gathered".to_string()));
    assert_eq!(
        run("meta-description", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

#[test]
fn structured_data_is_manual_with_no_score() {
    let result = run("structured-data", &page(|_| {}));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Manual);
    assert_eq!(result.score, None);
}

// ── crawlable-anchors and link-text ──────────────────────────────────────────────────────

#[test]
fn crawlable_anchors_passes_a_normal_link_and_fails_a_void_one() {
    let good =
        page(|a| a.anchor_elements = vec![anchor("/about", "https://example.com/about", "About")]);
    assert_eq!(run("crawlable-anchors", &good).score, Some(1.0));
    let void = page(|a| {
        a.anchor_elements = vec![anchor("javascript:void(0)", "javascript:void(0)", "Menu")];
    });
    assert_eq!(run("crawlable-anchors", &void).score, Some(0.0));
}

#[test]
fn crawlable_anchors_ignores_mailto_and_placeholder_anchors() {
    let mail = page(|a| {
        a.anchor_elements = vec![anchor(
            "mailto:a@example.com",
            "mailto:a@example.com",
            "Mail",
        )];
    });
    assert_eq!(run("crawlable-anchors", &mail).score, Some(1.0));
    let placeholder = page(|a| a.anchor_elements = vec![AnchorElement::default()]);
    assert_eq!(run("crawlable-anchors", &placeholder).score, Some(1.0));
}

#[test]
fn link_text_fails_a_generic_phrase_and_passes_a_descriptive_one() {
    let generic = page(|a| {
        a.anchor_elements = vec![anchor("/docs", "https://example.com/docs", "Click here")];
    });
    let result = run("link-text", &generic);
    assert_eq!(result.score, Some(0.0));
    assert_eq!(result.display_value.as_deref(), Some("1 link found"));
    let descriptive = page(|a| {
        a.anchor_elements = vec![anchor("/docs", "https://example.com/docs", "Read the docs")];
    });
    assert_eq!(run("link-text", &descriptive).score, Some(1.0));
}

#[test]
fn link_text_is_an_error_when_anchors_were_not_gathered() {
    let artifacts = page(|a| a.error = Some("the page was not gathered".to_string()));
    assert_eq!(
        run("link-text", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

// ── canonical ────────────────────────────────────────────────────────────────────────────

#[test]
fn canonical_passes_one_absolute_canonical() {
    let artifacts = page(|a| {
        a.link_elements = vec![link(
            "canonical",
            "https://example.com/blog/post",
            None,
            "head",
        )];
    });
    assert_eq!(run("canonical", &artifacts).score, Some(1.0));
}

#[test]
fn canonical_fails_relative_and_conflicting_canonicals() {
    let relative = page(|a| a.link_elements = vec![link("canonical", "/blog/post", None, "head")]);
    assert_eq!(run("canonical", &relative).score, Some(0.0));
    let conflict = page(|a| {
        a.link_elements = vec![
            link("canonical", "https://example.com/a", None, "head"),
            link("canonical", "https://example.com/b", None, "head"),
        ];
    });
    assert_eq!(run("canonical", &conflict).score, Some(0.0));
}

#[test]
fn canonical_is_not_applicable_without_one_and_fails_pointing_at_the_root() {
    assert_eq!(
        run("canonical", &page(|_| {})).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
    let root =
        page(|a| a.link_elements = vec![link("canonical", "https://example.com/", None, "head")]);
    let result = run("canonical", &root);
    assert_eq!(result.score, Some(0.0));
    assert!(result
        .display_value
        .as_deref()
        .is_some_and(|m| m.contains("root URL")));
}

// ── hreflang ─────────────────────────────────────────────────────────────────────────────

#[test]
fn hreflang_passes_valid_alternates() {
    let artifacts = page(|a| {
        a.link_elements = vec![
            link(
                "alternate",
                "https://example.com/fr/post",
                Some("fr-CA"),
                "head",
            ),
            link(
                "alternate",
                "https://example.com/post",
                Some("x-default"),
                "head",
            ),
        ];
    });
    assert_eq!(run("hreflang", &artifacts).score, Some(1.0));
}

#[test]
fn hreflang_fails_an_unknown_language_and_a_relative_href() {
    let bad_language = page(|a| {
        a.link_elements = vec![link(
            "alternate",
            "https://example.com/x",
            Some("zz-QQ"),
            "head",
        )];
    });
    assert_eq!(run("hreflang", &bad_language).score, Some(0.0));
    let relative = page(|a| a.link_elements = vec![link("alternate", "/fr", Some("fr"), "head")]);
    assert_eq!(run("hreflang", &relative).score, Some(0.0));
}

#[test]
fn hreflang_is_an_error_when_link_elements_were_not_gathered() {
    let artifacts = page(|a| a.error = Some("the page was not gathered".to_string()));
    assert_eq!(
        run("hreflang", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

// ── registry ─────────────────────────────────────────────────────────────────────────────

#[test]
fn every_seo_ref_is_registered_exactly_once_across_the_groups() {
    let category = config::categories()
        .iter()
        .find(|c| c.id == "seo")
        .expect("the seo category exists");
    let all = crate::lighthouse::audits::all();
    for r in category.audit_refs {
        let count = all.iter().filter(|d| d.id == r.id).count();
        assert_eq!(count, 1, "seo audit {} is registered {count} times", r.id);
    }
}
