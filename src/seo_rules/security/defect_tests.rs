//! Defect reproductions for the security family: each planted snippet on its own page, with no
//! layout, render or link-scan facts, and a control page that must stay silent.

use super::{page_checks, supabase_rls_finding};
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};

const GOOD: [(&str, &str); 6] = [
    ("strict-transport-security", "max-age=31536000"),
    (
        "content-security-policy",
        "default-src 'self'; require-trusted-types-for 'script'",
    ),
    ("x-content-type-options", "nosniff"),
    ("x-frame-options", "DENY"),
    ("referrer-policy", "strict-origin-when-cross-origin"),
    ("permissions-policy", "camera=()"),
];

fn page(path: &str, html: &str, headers: &[(&str, &str)]) -> CrawledPage {
    CrawledPage {
        url: format!("https://site.example{path}"),
        status: 200,
        html: html.to_string(),
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        ..Default::default()
    }
}

fn site(pages: Vec<CrawledPage>) -> SiteInputs {
    SiteInputs {
        start_url: pages.first().map(|p| p.url.clone()).unwrap_or_default(),
        pages,
        ..Default::default()
    }
}

/// Findings of one page; `is_start` says whether it is the start page.
fn run(path: &str, html: &str, headers: &[(&str, &str)], is_start: bool) -> Vec<Finding> {
    let i = site(vec![page(path, html, headers)]);
    page_checks(&i, &i.pages[0], is_start)
}

fn fires(found: &[Finding], code: &str) -> bool {
    found.iter().any(|f| f.code == code)
}

const HEAD_WITH_GENERATOR: &str = "<html><head><title>T</title>\n<meta name=\"generator\" content=\"WordPress 6.2.1\">\n</head><body><h1>H</h1></body></html>";
const HEAD_PLAIN: &str = "<html><head><title>T</title>\n<meta name=\"generator\" content=\"WordPress\">\n</head><body><h1>H</h1></body></html>";

#[test]
fn generator_meta_with_a_version_is_version_disclosure() {
    let found = run(
        "/d/generator-version-disclosure.html",
        HEAD_WITH_GENERATOR,
        &GOOD,
        false,
    );
    assert!(fires(&found, "SECURITY_VERSION_DISCLOSURE"));
    let control = run("/control.html", HEAD_PLAIN, &GOOD, false);
    assert!(!fires(&control, "SECURITY_VERSION_DISCLOSURE"));
}

#[test]
fn planted_eval_of_atob_is_obfuscated_script_at_any_size() {
    // The planted snippet is about 30 bytes: the size floor must not hide it.
    let html = "<html><head><title>T</title>\n<script>eval(atob(\"YWxlcnQoMSk=\"))</script>\n</head><body><h1>H</h1></body></html>";
    let found = run("/d/obfuscated-script.html", html, &GOOD, false);
    assert!(fires(&found, "INTEGRITY_OBFUSCATED_SCRIPT"));
    let control = "<html><head><title>T</title>\n<script>var n = 1; console.log(n);</script>\n</head><body><h1>H</h1></body></html>";
    let quiet = run("/control.html", control, &GOOD, false);
    assert!(!fires(&quiet, "INTEGRITY_OBFUSCATED_SCRIPT"));
}

#[test]
fn packer_header_is_obfuscated_script() {
    let html = "<html><body><script>eval(function(p,a,c,k,e,d){return p})('x',1,2,[],0,{})</script></body></html>";
    let found = run("/packed.html", html, &GOOD, false);
    assert!(fires(&found, "INTEGRITY_OBFUSCATED_SCRIPT"));
}

#[test]
fn plain_eval_without_a_decoder_is_not_obfuscated() {
    let html = "<html><body><script>eval(config.expression)</script></body></html>";
    assert!(!fires(
        &run("/x.html", html, &GOOD, false),
        "INTEGRITY_OBFUSCATED_SCRIPT"
    ));
}

#[test]
fn hsts_and_nosniff_are_judged_on_every_page_not_only_the_start() {
    let plain_body = "<html><head><title>T</title></head><body><h1>H</h1></body></html>";
    // Start page with no HSTS: the start-page path already reports it.
    let start = run(
        "/",
        plain_body,
        &[("content-security-policy", "default-src 'self'")],
        true,
    );
    assert!(fires(&start, "SECURITY_HSTS"));
    // An inner page with no HSTS and no nosniff: the per-page checks must report both.
    let inner = run(
        "/about.html",
        plain_body,
        &[("content-security-policy", "default-src 'self'")],
        false,
    );
    assert!(fires(&inner, "SECURITY_HSTS"));
    assert!(fires(&inner, "SECURITY_X_CONTENT_TYPE"));
    // Inner pages keep their own policy headers out of the start-page-only set.
    assert!(!fires(&inner, "SECURITY_COOP"));
    // A complete inner page is silent on those three codes.
    let good = run("/about.html", plain_body, &GOOD, false);
    assert!(!fires(&good, "SECURITY_HSTS"));
    assert!(!fires(&good, "SECURITY_X_CONTENT_TYPE"));
}

#[test]
fn tag_manager_is_an_unscored_observation() {
    let html = "<html><head><title>T</title><script src=\"https://www.googletagmanager.com/gtm.js?id=GTM-ABCD12\"></script></head><body></body></html>";
    let found = run("/", html, &GOOD, true);
    let obs = found.iter().find(|f| f.code == "ANALYTICS_GTM_PRESENT");
    assert!(obs.is_some_and(|f| !f.penalized));
    let none = run(
        "/",
        "<html><head><title>T</title></head><body></body></html>",
        &GOOD,
        true,
    );
    assert!(!fires(&none, "ANALYTICS_GTM_PRESENT"));
}

#[test]
fn supabase_table_answering_an_anonymous_request_with_rows_is_flagged() {
    use crate::seo_probe::net::SupabaseFact;
    let mut open = site(vec![page("/", "<html></html>", &[])]);
    open.probes.net.supabase = Some(SupabaseFact {
        project_url: "https://abc.supabase.co".to_string(),
        anon_key_found: true,
        tables_probed: vec![
            ("posts".to_string(), 200, true),
            ("users".to_string(), 401, false),
        ],
    });
    let found = supabase_rls_finding(&open);
    assert!(found
        .is_some_and(|f| f.code == "SECURITY_SUPABASE_RLS_OPEN" && f.message.contains("posts")));

    let mut closed = open.clone();
    closed.probes.net.supabase = Some(SupabaseFact {
        project_url: "https://abc.supabase.co".to_string(),
        anon_key_found: true,
        tables_probed: vec![("posts".to_string(), 401, false)],
    });
    assert!(supabase_rls_finding(&closed).is_none());
}
