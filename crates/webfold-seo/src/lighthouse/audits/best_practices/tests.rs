//! Offline tests of the best-practices group: each audit fails, passes, or is not applicable or in
//! error, the CSP checks, the charset rules, and the registry against `config::categories()`.

use super::AUDITS;
use crate::lighthouse::artifacts::{facts, Gap};
use crate::lighthouse::artifacts::{
    Artifacts, Doctype, ImageElement, InputElement, IssueEntry, MetaElement, NetworkRequest,
    ScriptArtifact, SourceMap, Stack, ViewportDimensions,
};
use crate::lighthouse::config;
use crate::lighthouse::lantern::Metrics;
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode, Settings};
use crate::seo_audit::SiteInputs;

use super::csp::{evaluate, Policy};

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

/// Artifacts of a page at `https://example.com/` with the given edits.
fn page(f: impl FnOnce(&mut Artifacts)) -> Artifacts {
    let mut artifacts = Artifacts::default();
    artifacts.url.requested_url = "https://example.com/".to_string();
    artifacts.url.main_document_url = "https://example.com/".to_string();
    artifacts.url.final_displayed_url = "https://example.com/".to_string();
    artifacts.main_document_status = 200;
    f(&mut artifacts);
    artifacts
}

fn header(name: &str, value: &str) -> (String, String) {
    (name.to_string(), value.to_string())
}

/// The number of rows in the result's table, or 0 when there is no table.
fn rows(result: &AuditResult) -> usize {
    result
        .details
        .as_ref()
        .and_then(|d| d["items"].as_array().map(Vec::len))
        .unwrap_or(0)
}

fn request(url: &str, is_secure: bool) -> NetworkRequest {
    NetworkRequest {
        url: url.to_string(),
        is_secure,
        ..NetworkRequest::default()
    }
}

// ── is-on-https and redirects-http ───────────────────────────────────────────────────────

#[test]
fn is_on_https_fails_on_an_insecure_request_and_passes_on_secure_ones() {
    let insecure = page(|a| {
        a.network_requests = vec![
            request("https://example.com/", true),
            request("http://cdn.example.net/a.js", false),
        ];
    });
    let result = run("is-on-https", &insecure);
    assert_eq!(result.score, Some(0.0));
    assert_eq!(rows(&result), 1);
    let secure = page(|a| a.network_requests = vec![request("https://example.com/", true)]);
    assert_eq!(run("is-on-https", &secure).score, Some(1.0));
}

#[test]
fn is_on_https_does_not_need_the_redirect_timing_gap() {
    // is-on-https reads each request's URL, not its timing, so a redirect-timing gap is not an error.
    let artifacts = page(|a| {
        a.gaps
            .push(Gap::new(facts::REDIRECT_TIMING, "hops are not timed"))
    });
    assert_ne!(
        run("is-on-https", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

#[test]
fn redirects_http_fails_when_an_http_start_ends_on_http() {
    let artifacts = page(|a| {
        a.url.requested_url = "http://example.com/".to_string();
        a.url.final_displayed_url = "http://example.com/".to_string();
    });
    assert_eq!(run("redirects-http", &artifacts).score, Some(0.0));
}

#[test]
fn redirects_http_passes_when_an_http_start_ends_on_https_and_is_not_applicable_otherwise() {
    let upgraded = page(|a| {
        a.url.requested_url = "http://example.com/".to_string();
        a.url.final_displayed_url = "https://example.com/".to_string();
    });
    assert_eq!(run("redirects-http", &upgraded).score, Some(1.0));
    let secure_start = page(|_| {});
    assert_eq!(
        run("redirects-http", &secure_start).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
}

#[test]
fn redirects_http_without_a_requested_url_is_an_error() {
    let artifacts = Artifacts::default();
    assert_eq!(
        run("redirects-http", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

// ── header audits (informative: the result is in the table) ─────────────────────────────

#[test]
fn has_hsts_lists_a_missing_header_and_is_not_applicable_when_clean() {
    let missing = page(|_| {});
    assert_eq!(rows(&run("has-hsts", &missing)), 1);
    let clean = page(|a| {
        a.main_document_headers = vec![header(
            "Strict-Transport-Security",
            "max-age=31536000; includeSubDomains; preload",
        )];
    });
    assert_eq!(
        run("has-hsts", &clean).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
}

#[test]
fn has_hsts_flags_a_short_max_age() {
    let short = page(|a| {
        a.main_document_headers = vec![header(
            "Strict-Transport-Security",
            "max-age=100; includeSubDomains; preload",
        )];
    });
    assert_eq!(rows(&run("has-hsts", &short)), 1);
}

#[test]
fn origin_isolation_lists_a_missing_policy_and_passes_a_strict_one() {
    assert_eq!(rows(&run("origin-isolation", &page(|_| {}))), 1);
    let strict = page(|a| {
        a.main_document_headers = vec![header(
            "Cross-Origin-Opener-Policy",
            "same-origin; report-to=\"x\"",
        )];
    });
    assert_eq!(
        run("origin-isolation", &strict).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
}

#[test]
fn clickjacking_lists_a_page_with_no_framing_policy() {
    assert_eq!(rows(&run("clickjacking-mitigation", &page(|_| {}))), 1);
    let framed = page(|a| {
        a.main_document_headers = vec![header("X-Frame-Options", "SAMEORIGIN")];
    });
    assert_eq!(
        run("clickjacking-mitigation", &framed).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
}

#[test]
fn trusted_types_lists_a_page_without_the_directive() {
    assert_eq!(rows(&run("trusted-types-xss", &page(|_| {}))), 1);
    let required = page(|a| {
        a.main_document_headers = vec![header(
            "Content-Security-Policy",
            "require-trusted-types-for 'script'",
        )];
    });
    assert_eq!(
        run("trusted-types-xss", &required).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
}

// ── csp-xss and the evaluator ────────────────────────────────────────────────────────────

#[test]
fn csp_evaluator_flags_unsafe_inline_wildcards_and_missing_directives() {
    let policy = Policy::parse("script-src 'self' 'unsafe-inline' *");
    let (bypasses, _, _) = evaluate(&[policy]);
    let texts: Vec<&str> = bypasses.iter().map(|f| f.text.as_str()).collect();
    assert!(texts.iter().any(|t| t.contains("'unsafe-inline'")));
    assert!(texts.iter().any(|t| t.contains("plain wildcard")));
    assert!(bypasses
        .iter()
        .any(|f| f.directive.as_deref() == Some("base-uri")));
    assert!(bypasses
        .iter()
        .any(|f| f.directive.as_deref() == Some("object-src")));
}

#[test]
fn csp_evaluator_accepts_a_nonce_in_place_of_unsafe_inline() {
    let policy = Policy::parse("default-src 'none'; script-src 'nonce-abcdefgh1234' 'strict-dynamic'; object-src 'none'; base-uri 'none'");
    let (bypasses, _, _) = evaluate(&[policy]);
    assert!(!bypasses.iter().any(|f| f.text.contains("'unsafe-inline'")));
    assert!(bypasses.is_empty(), "{bypasses:?}");
}

#[test]
fn csp_evaluator_reports_syntax_and_short_nonces() {
    let policy =
        Policy::parse("script-src 'nonce-abc' 'strictdynamic'; frobnicate 'self'; report-uri /r");
    let (_, warnings, syntax) = evaluate(&[policy]);
    assert!(warnings.iter().any(|f| f.text.contains("8 characters")));
    assert!(syntax
        .iter()
        .any(|f| f.text.contains("Unknown CSP directive")));
    assert!(syntax.iter().any(|f| f.text.contains("'strictdynamic'")));
}

#[test]
fn csp_xss_fails_on_an_unsafe_inline_policy_and_is_not_applicable_when_clean() {
    let unsafe_csp = page(|a| {
        a.main_document_headers = vec![header(
            "Content-Security-Policy",
            "script-src 'unsafe-inline'",
        )];
    });
    assert!(rows(&run("csp-xss", &unsafe_csp)) >= 1);
    let clean = page(|a| {
        a.main_document_headers = vec![header(
            "Content-Security-Policy",
            "default-src 'none'; script-src 'self'; object-src 'none'; base-uri 'none'; report-uri /csp",
        )];
    });
    assert_eq!(
        run("csp-xss", &clean).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
}

#[test]
fn csp_xss_reports_a_page_with_no_policy() {
    let result = run("csp-xss", &page(|_| {}));
    assert_eq!(rows(&result), 1);
}

#[test]
fn csp_xss_does_not_error_without_meta_elements() {
    // CSP reads the policy headers and the meta elements; an empty meta list is real data.
    let artifacts = page(|_| {});
    assert_ne!(
        run("csp-xss", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

// ── console, issues, cookies, source maps ────────────────────────────────────────────────

#[test]
fn errors_in_console_fails_on_an_error_and_passes_with_none() {
    let failing = page(|a| {
        a.console_messages = vec![crate::lighthouse::artifacts::ConsoleMessage {
            level: "error".to_string(),
            text: "Uncaught TypeError".to_string(),
            ..Default::default()
        }];
    });
    assert_eq!(run("errors-in-console", &failing).score, Some(0.0));
    let blocked_only = page(|a| {
        a.console_messages = vec![crate::lighthouse::artifacts::ConsoleMessage {
            level: "error".to_string(),
            text: "net::ERR_BLOCKED_BY_CLIENT.Inspector".to_string(),
            ..Default::default()
        }];
    });
    assert_eq!(run("errors-in-console", &blocked_only).score, Some(1.0));
}

#[test]
fn errors_in_console_is_an_error_when_console_was_not_gathered() {
    let artifacts = page(|a| {
        a.gaps
            .push(Gap::new(facts::CONSOLE_COLLECTED, "not gathered"))
    });
    assert_eq!(
        run("errors-in-console", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

#[test]
fn deprecations_fail_on_a_deprecated_api_and_pass_without_one() {
    let deprecated = page(|a| {
        a.inspector_issues.deprecation = vec![IssueEntry {
            kind: "DeprecatedApi".to_string(),
            url: Some("https://example.com/app.js".to_string()),
            detail: "document.write is deprecated".to_string(),
            ..Default::default()
        }];
    });
    assert_eq!(run("deprecations", &deprecated).score, Some(0.0));
    assert_eq!(run("deprecations", &page(|_| {})).score, Some(1.0));
}

#[test]
fn inspector_issues_fail_on_mixed_content_and_pass_when_clean() {
    let mixed = page(|a| {
        a.inspector_issues.mixed_content = vec![IssueEntry {
            kind: "MixedContentBlocked".to_string(),
            url: Some("http://img.example.net/x.png".to_string()),
            detail: String::new(),
            ..Default::default()
        }];
    });
    assert_eq!(run("inspector-issues", &mixed).score, Some(0.0));
    assert_eq!(run("inspector-issues", &page(|_| {})).score, Some(1.0));
}

#[test]
fn inspector_issues_warn_on_a_missing_kind_and_still_judge_the_gathered_ones() {
    let gap = "heavy ad frames are not detected, so heavy_ad stays empty";
    let clean = page(|a| a.gaps.push(Gap::new(facts::HEAVY_AD, gap)));
    let clean_result = run("inspector-issues", &clean);
    assert_eq!(clean_result.score_display_mode, ScoreDisplayMode::Binary);
    assert_eq!(clean_result.score, Some(1.0));
    assert!(clean_result
        .warnings
        .iter()
        .any(|w| w.contains("heavy ad frames")));
    let failing = page(|a| {
        a.gaps.push(Gap::new(facts::HEAVY_AD, gap));
        a.inspector_issues.mixed_content = vec![IssueEntry {
            kind: "MixedContentBlocked".to_string(),
            url: Some("http://img.example.net/x.png".to_string()),
            detail: String::new(),
            ..Default::default()
        }];
    });
    let failing_result = run("inspector-issues", &failing);
    assert_eq!(failing_result.score, Some(0.0));
    assert_ne!(failing_result.score_display_mode, ScoreDisplayMode::Error);
}

#[test]
fn inspector_issues_is_an_error_when_not_gathered() {
    let artifacts = page(|a| a.error = Some("the page was not gathered".to_string()));
    assert_eq!(
        run("inspector-issues", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

#[test]
fn third_party_cookies_fail_on_a_flagged_cookie_and_pass_without_one() {
    let flagged = page(|a| {
        a.inspector_issues.third_party_cookies = vec![IssueEntry {
            kind: "WarnThirdPartyPhaseout".to_string(),
            url: Some("https://tracker.example.net/".to_string()),
            detail: "id".to_string(),
            ..Default::default()
        }];
    });
    assert_eq!(run("third-party-cookies", &flagged).score, Some(0.0));
    assert_eq!(run("third-party-cookies", &page(|_| {})).score, Some(1.0));
}

#[test]
fn valid_source_maps_fail_on_a_large_first_party_script_without_a_map() {
    let large = page(|a| {
        a.scripts = vec![ScriptArtifact {
            url: "https://example.com/app.js".to_string(),
            resource_size: 600 * 1024,
            ..ScriptArtifact::default()
        }];
        a.network_requests = vec![NetworkRequest {
            url: "https://example.com/app.js".to_string(),
            first_party: true,
            ..NetworkRequest::default()
        }];
    });
    assert_eq!(run("valid-source-maps", &large).score, Some(0.0));
    let small = page(|a| {
        a.scripts = vec![ScriptArtifact {
            url: "https://example.com/app.js".to_string(),
            resource_size: 10 * 1024,
            ..ScriptArtifact::default()
        }];
    });
    assert_eq!(run("valid-source-maps", &small).score, Some(1.0));
}

#[test]
fn valid_source_maps_pass_a_large_script_with_a_usable_map() {
    let artifacts = page(|a| {
        a.scripts = vec![ScriptArtifact {
            url: "https://example.com/app.js".to_string(),
            resource_size: 600 * 1024,
            ..ScriptArtifact::default()
        }];
        a.network_requests = vec![NetworkRequest {
            url: "https://example.com/app.js".to_string(),
            first_party: true,
            ..NetworkRequest::default()
        }];
        a.source_maps = vec![SourceMap {
            script_url: "https://example.com/app.js".to_string(),
            valid: true,
            ..SourceMap::default()
        }];
    });
    assert_eq!(run("valid-source-maps", &artifacts).score, Some(1.0));
}

#[test]
fn js_libraries_list_stacks_and_are_not_applicable_without_any() {
    let with = page(|a| {
        a.stacks = vec![Stack {
            id: "jquery".to_string(),
            name: "jQuery".to_string(),
            version: Some("3.7.1".to_string()),
            npm: Some("jquery".to_string()),
            ..Default::default()
        }];
    });
    let result = run("js-libraries", &with);
    assert_eq!(rows(&result), 1);
    assert_eq!(
        run("js-libraries", &page(|_| {})).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
}

#[test]
fn permission_audits_name_the_missing_render_field() {
    for id in ["geolocation-on-start", "notification-on-start"] {
        let result = run(id, &page(|_| {}));
        assert_eq!(result.score_display_mode, ScoreDisplayMode::Error, "{id}");
    }
}

#[test]
fn permission_audits_fail_on_a_load_time_request_and_pass_on_a_rendered_quiet_page() {
    let asked = page(|a| {
        a.rendered = true;
        a.permission_requests = vec!["geolocation".to_string()];
    });
    let geo = run("geolocation-on-start", &asked);
    assert_eq!(geo.score_display_mode, ScoreDisplayMode::Binary);
    assert_eq!(geo.score, Some(0.0));
    assert_eq!(rows(&geo), 1);
    let note = run("notification-on-start", &asked);
    assert_eq!(note.score, Some(1.0));

    let quiet = page(|a| a.rendered = true);
    assert_eq!(run("geolocation-on-start", &quiet).score, Some(1.0));
    assert_eq!(run("notification-on-start", &quiet).score, Some(1.0));
}

#[test]
fn permission_audits_error_when_the_page_was_not_rendered() {
    let unrendered = page(|a| {
        a.permission_requests = vec!["notifications".to_string()];
    });
    for id in ["geolocation-on-start", "notification-on-start"] {
        let result = run(id, &unrendered);
        assert_eq!(result.score_display_mode, ScoreDisplayMode::Error, "{id}");
        assert!(result
            .error_message
            .unwrap_or_default()
            .contains("not rendered"));
    }
}

#[test]
fn notification_request_fails_notification_audit_only() {
    let asked = page(|a| {
        a.rendered = true;
        a.permission_requests = vec!["notifications".to_string()];
    });
    assert_eq!(run("notification-on-start", &asked).score, Some(0.0));
    assert_eq!(run("geolocation-on-start", &asked).score, Some(1.0));
}

#[test]
fn permission_request_matching_fails_on_a_request_and_passes_without_one() {
    use super::console::on_load_requests;
    let requests = vec!["Geolocation permission requested on page load".to_string()];
    assert_eq!(on_load_requests(&requests, "geolocation").len(), 1);
    assert!(on_load_requests(&[], "geolocation").is_empty());
}

#[test]
fn baseline_lists_each_used_feature_with_its_status() {
    let result = run(
        "baseline",
        &page(|a| {
            a.feature_usage = vec![
                "has".to_string(),
                "anchor-positioning".to_string(),
                "not-a-feature".to_string(),
            ];
        }),
    );
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Informative);
    assert_eq!(rows(&result), 3);
    assert!(!result.warnings.is_empty());
    let none = run("baseline", &page(|_| {}));
    assert_eq!(none.score_display_mode, ScoreDisplayMode::Informative);
    assert_eq!(rows(&none), 0);
}

// ── doctype, charset, paste ──────────────────────────────────────────────────────────────

#[test]
fn doctype_passes_standards_mode_and_fails_quirks_or_absence() {
    let standards = page(|a| {
        a.doctype = Some(Doctype {
            name: "html".to_string(),
            document_compat_mode: "CSS1Compat".to_string(),
            ..Doctype::default()
        });
    });
    assert_eq!(run("doctype", &standards).score, Some(1.0));
    let quirks = page(|a| {
        a.doctype = Some(Doctype {
            name: "html".to_string(),
            document_compat_mode: "BackCompat".to_string(),
            ..Doctype::default()
        });
    });
    assert_eq!(run("doctype", &quirks).score, Some(0.0));
    assert_eq!(run("doctype", &page(|_| {})).score, Some(0.0));
}

#[test]
fn doctype_is_an_error_when_the_doctype_was_not_gathered() {
    let artifacts = page(|a| a.error = Some("the page was not gathered".to_string()));
    assert_eq!(
        run("doctype", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

#[test]
fn charset_passes_a_declared_charset_in_the_header_or_a_meta_tag() {
    let header_charset = page(|a| {
        a.main_document_headers = vec![header("Content-Type", "text/html; charset=UTF-8")];
    });
    assert_eq!(run("charset", &header_charset).score, Some(1.0));
    let meta_charset = page(|a| {
        a.main_document_content =
            "<!DOCTYPE html><html><head><meta charset=\"utf-8\"></head></html>".to_string();
        a.meta_elements = vec![MetaElement {
            charset: Some("utf-8".to_string()),
            selector: "meta".to_string(),
            ..MetaElement::default()
        }];
    });
    assert_eq!(run("charset", &meta_charset).score, Some(1.0));
}

#[test]
fn charset_fails_when_no_encoding_is_declared() {
    let none = page(|a| {
        a.main_document_content = "<html><head><title>x</title></head></html>".to_string()
    });
    assert_eq!(run("charset", &none).score, Some(0.0));
}

#[test]
fn paste_preventing_inputs_fail_on_a_blocking_field_and_pass_without_one() {
    let blocking = page(|a| {
        a.inputs = vec![InputElement {
            prevents_paste: true,
            input_type: Some("password".to_string()),
            selector: "input#pw".to_string(),
            snippet: "<input id=pw>".to_string(),
            ..InputElement::default()
        }];
    });
    assert_eq!(run("paste-preventing-inputs", &blocking).score, Some(0.0));
    let open = page(|a| a.inputs = vec![InputElement::default()]);
    assert_eq!(run("paste-preventing-inputs", &open).score, Some(1.0));
}

#[test]
fn paste_preventing_inputs_is_an_error_when_inputs_were_not_gathered() {
    let artifacts = page(|a| a.gaps.push(Gap::new(facts::INPUT_LAYOUT, "not gathered")));
    assert_eq!(
        run("paste-preventing-inputs", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

// ── image audits ─────────────────────────────────────────────────────────────────────────

fn image(natural: (u32, u32), displayed: (u32, u32)) -> ImageElement {
    ImageElement {
        src: "https://example.com/hero.jpg".to_string(),
        selector: "img.hero".to_string(),
        snippet: "<img class=hero>".to_string(),
        natural_width: Some(natural.0),
        natural_height: Some(natural.1),
        displayed_width: displayed.0,
        displayed_height: displayed.1,
        in_viewport: true,
        ..ImageElement::default()
    }
}

#[test]
fn image_aspect_ratio_fails_a_stretched_image_and_passes_a_true_one() {
    let stretched = page(|a| a.image_elements = vec![image((400, 200), (400, 400))]);
    assert_eq!(run("image-aspect-ratio", &stretched).score, Some(0.0));
    let true_ratio = page(|a| a.image_elements = vec![image((400, 200), (200, 100))]);
    assert_eq!(run("image-aspect-ratio", &true_ratio).score, Some(1.0));
}

#[test]
fn image_aspect_ratio_skips_an_image_without_natural_size() {
    let unsized_image = page(|a| {
        a.image_elements = vec![ImageElement {
            natural_width: None,
            natural_height: None,
            displayed_width: 200,
            displayed_height: 400,
            ..ImageElement::default()
        }];
    });
    assert_eq!(run("image-aspect-ratio", &unsized_image).score, Some(1.0));
}

#[test]
fn image_size_responsive_fails_a_small_image_on_a_retina_screen_and_passes_a_large_one() {
    let viewport = ViewportDimensions {
        inner_width: 412,
        inner_height: 823,
        device_pixel_ratio: 2.0,
    };
    let too_small = page(|a| {
        a.viewport = viewport.clone();
        a.image_elements = vec![image((200, 200), (300, 300))];
    });
    assert_eq!(run("image-size-responsive", &too_small).score, Some(0.0));
    let large_enough = page(|a| {
        a.viewport = viewport;
        a.image_elements = vec![image((900, 900), (300, 300))];
    });
    assert_eq!(run("image-size-responsive", &large_enough).score, Some(1.0));
}

#[test]
fn image_size_responsive_is_an_error_without_a_device_pixel_ratio() {
    let artifacts = page(|a| a.image_elements = vec![image((200, 200), (300, 300))]);
    assert_eq!(
        run("image-size-responsive", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

// ── registry ─────────────────────────────────────────────────────────────────────────────

#[test]
fn every_best_practices_ref_is_registered_exactly_once_across_the_groups() {
    let category = config::categories()
        .iter()
        .find(|c| c.id == "best-practices")
        .expect("the best-practices category exists");
    let all = crate::lighthouse::audits::all();
    for r in category.audit_refs {
        let count = all.iter().filter(|d| d.id == r.id).count();
        assert_eq!(
            count, 1,
            "best-practices audit {} is registered {count} times",
            r.id
        );
    }
    assert_eq!(AUDITS.len(), category.audit_refs.len());
}

#[test]
fn an_optional_gap_does_not_error_an_audit_that_does_not_read_it() {
    // Heavy-ad detection is read by inspector-issues only (a warning there); line numbers only label
    // console rows. Neither fact decides deprecations, third-party-cookies or errors-in-console.
    let heavy = page(|a| {
        a.gaps.push(Gap::new(
            facts::HEAVY_AD,
            "heavy ad frames are not detected",
        ))
    });
    for id in ["deprecations", "third-party-cookies"] {
        assert_ne!(
            run(id, &heavy).score_display_mode,
            ScoreDisplayMode::Error,
            "{id}"
        );
    }
    let lines = page(|a| {
        a.gaps
            .push(Gap::new(facts::CONSOLE_LINES, "no line numbers"))
    });
    assert_ne!(
        run("errors-in-console", &lines).score_display_mode,
        ScoreDisplayMode::Error
    );
}
