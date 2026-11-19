use image::{ImageBuffer, Rgba};
use std::collections::HashMap;
use webfold_qa::agent::invariant::{audit_html, contrast_ratio};
use webfold_qa::evidence::cert::{ReleaseCertificate, TestCase, TestSuite};
use webfold_qa::flags::eval::{FeatureFlag, FlagContext, FlagRegistry, FlagStrategy};
use webfold_qa::replay::mock::{MockInteraction, MockSession};
use webfold_qa::visual::diff::{compare_images, DiffConfig};

#[test]
fn test_visual_diff_identical_images() {
    let img1 = ImageBuffer::from_pixel(100, 100, Rgba([255, 255, 255, 255]));
    let img2 = ImageBuffer::from_pixel(100, 100, Rgba([255, 255, 255, 255]));
    let config = DiffConfig::default();

    let res = compare_images(&img1, &img2, &config, None).expect("Comparison failed");
    assert!(res.passed);
    assert_eq!(res.diff_pixels, 0);
    assert_eq!(res.diff_percentage, 0.0);
    assert_eq!(res.baseline_blake3, res.current_blake3);
}

#[test]
fn test_visual_diff_antialiasing_tolerance() {
    let mut img1 = ImageBuffer::from_pixel(50, 50, Rgba([255, 255, 255, 255]));
    let mut img2 = ImageBuffer::from_pixel(50, 50, Rgba([255, 255, 255, 255]));

    // Put a solid black box on both
    for x in 10..30 {
        for y in 10..30 {
            img1.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            img2.put_pixel(x, y, Rgba([0, 0, 0, 255]));
        }
    }

    // Put intermediate anti-aliased font pixel on img2 boundary
    img2.put_pixel(9, 15, Rgba([120, 120, 120, 255]));
    img2.put_pixel(30, 15, Rgba([120, 120, 120, 255]));

    let config = DiffConfig {
        threshold: 0.1,
        max_diff_percentage: 0.005,
        detect_antialiasing: true,
        diff_color: [255, 0, 0, 255],
    };

    let res = compare_images(&img1, &img2, &config, None).expect("Comparison failed");
    assert!(
        res.passed,
        "AA differences should be tolerated by 3x3 filter"
    );
    assert!(
        res.antialiasing_pixels_ignored >= 1,
        "Should have detected AA edge pixels"
    );
}

#[test]
fn test_visual_diff_gross_regression_fails() {
    let img1 = ImageBuffer::from_pixel(50, 50, Rgba([255, 255, 255, 255]));
    let mut img2 = ImageBuffer::from_pixel(50, 50, Rgba([255, 255, 255, 255]));

    // Put a huge red square on img2 (intentional breaking regression)
    for x in 10..40 {
        for y in 10..40 {
            img2.put_pixel(x, y, Rgba([255, 0, 0, 255]));
        }
    }

    let config = DiffConfig {
        threshold: 0.1,
        max_diff_percentage: 0.001,
        detect_antialiasing: true,
        diff_color: [255, 0, 128, 255],
    };

    let res = compare_images(&img1, &img2, &config, None).expect("Comparison failed");
    assert!(!res.passed, "Gross color diff must fail regression test");
    assert!(
        res.diff_pixels > 800,
        "Diff pixels was {}, expected > 800",
        res.diff_pixels
    );
}

#[test]
fn test_wcag_luminance_and_contrast() {
    // Pure black (0,0,0) vs pure white (255,255,255) must be 21:1
    let ratio = contrast_ratio((0, 0, 0), (255, 255, 255));
    assert!(
        (ratio - 21.0).abs() < 0.01,
        "Black/white contrast must be 21:1"
    );

    // Identical color contrast is 1:1
    let self_ratio = contrast_ratio((128, 128, 128), (128, 128, 128));
    assert!(
        (self_ratio - 1.0).abs() < 0.01,
        "Identical color contrast must be 1:1"
    );

    // #767676 on white is standard WCAG AA minimum 4.54:1
    let gray_on_white = contrast_ratio((118, 118, 118), (255, 255, 255));
    assert!(gray_on_white >= 4.5);
}

#[test]
fn test_html_audit_clean() {
    let clean_html = r#"<!DOCTYPE html>
<html lang="en">
<head><title>Sovereign System</title></head>
<body>
    <header role="banner"><h1>System Title</h1></header>
    <main>
        <h2>Section</h2>
        <button aria-label="Confirm Action">Confirm</button>
        <img src="logo.png" alt="Sovereign Brand Logo" />
        <a href="https://twn.network" target="_blank" rel="noopener noreferrer">Network</a>
    </main>
</body></html>"#;

    let report = audit_html(clean_html);
    assert_eq!(
        report.violations.len(),
        0,
        "Clean HTML should have 0 violations: {:?}",
        report.violations
    );
    assert_eq!(report.score, 100.0);
}

#[test]
fn test_html_audit_detects_violations() {
    let bad_html = r#"<!DOCTYPE html>
<html>
<head><title>Unsafe Page</title></head>
<body>
    <h3>Skipped Heading</h3>
    <button onclick="bad()"></button>
    <img src="photo.jpg" />
    <a href="https://external.malicious" target="_blank">Phishing Target</a>
</body></html>"#;

    let report = audit_html(bad_html);
    assert!(
        report.violations.len() >= 4,
        "Must detect language, alt, button, tabnabbing, and heading violations"
    );

    let rules: Vec<String> = report.violations.iter().map(|v| v.rule.clone()).collect();
    assert!(
        rules.iter().any(|r| r == "WCAG-3.1.1"),
        "Expected WCAG-3.1.1 in {:?}",
        rules
    );
    assert!(
        rules.iter().any(|r| r == "WCAG-1.1.1"),
        "Expected WCAG-1.1.1 in {:?}",
        rules
    );
    assert!(
        rules.iter().any(|r| r == "WCAG-4.1.2"),
        "Expected WCAG-4.1.2 in {:?}",
        rules
    );
    assert!(
        rules.iter().any(|r| r == "SEC-REVERSE-TABNABBING"),
        "Expected SEC-REVERSE-TABNABBING in {:?}",
        rules
    );
    assert!(
        rules.iter().any(|r| r == "WCAG-2.4.6"),
        "Expected WCAG-2.4.6 in {:?}",
        rules
    );
}

#[test]
fn test_feature_flags_in_process() {
    let mut registry = FlagRegistry::new();
    registry.register(FeatureFlag {
        name: "dark_mode".into(),
        description: None,
        strategies: vec![FlagStrategy::Enabled],
    });
    registry.register(FeatureFlag {
        name: "admin_panel".into(),
        description: None,
        strategies: vec![FlagStrategy::TargetList {
            allowed_keys: vec!["admin@twn.network".into()],
        }],
    });
    registry.register(FeatureFlag {
        name: "experiment_ai".into(),
        description: None,
        strategies: vec![FlagStrategy::Rollout { percentage: 25 }],
    });

    let admin_ctx = FlagContext {
        user_id: Some("admin@twn.network".into()),
        tenant_id: None,
        environment: None,
        custom_properties: HashMap::new(),
    };

    let user_ctx = FlagContext {
        user_id: Some("user@twn.network".into()),
        tenant_id: None,
        environment: None,
        custom_properties: HashMap::new(),
    };

    assert!(registry.is_enabled("dark_mode", &user_ctx));
    assert!(registry.is_enabled("admin_panel", &admin_ctx));
    assert!(!registry.is_enabled("admin_panel", &user_ctx));

    // Non-existent flag defaults to false
    assert!(!registry.is_enabled("non_existent_feature", &admin_ctx));
}

#[test]
fn test_api_replay_mock() {
    let mut session = MockSession::new("test_checkout_flow");
    session.record(MockInteraction {
        method: "POST".into(),
        path: "/api/v1/charge".into(),
        headers: HashMap::new(),
        request_body: Some("{\"amount\": 1000}".into()),
        response_status: 200,
        response_headers: HashMap::new(),
        response_body: Some("{\"status\": \"settled\"}".into()),
        latency_micros: 340,
    });

    assert!(!session.blake3_fingerprint.is_empty());

    let found = session.lookup("POST", "/api/v1/charge", Some("{\"amount\": 1000}"));
    assert!(found.is_some());
    let interaction = found.unwrap();
    assert_eq!(interaction.response_status, 200);
    assert_eq!(
        interaction.response_body.as_deref(),
        Some("{\"status\": \"settled\"}")
    );

    let not_found = session.lookup("GET", "/api/v1/unknown", None);
    assert!(not_found.is_none());
}

#[test]
fn test_release_certificate_and_junit() {
    let suite = TestSuite {
        name: "Visual Regression Suite".into(),
        tests: 2,
        failures: 0,
        duration_seconds: 0.045,
        test_cases: vec![
            TestCase {
                name: "test_homepage_desktop".into(),
                classname: "visual::homepage".into(),
                duration_seconds: 0.022,
                passed: true,
                failure_message: None,
            },
            TestCase {
                name: "test_homepage_mobile".into(),
                classname: "visual::homepage".into(),
                duration_seconds: 0.023,
                passed: true,
                failure_message: None,
            },
        ],
    };

    let cert = ReleaseCertificate::build("commit_abc123", vec![suite]);
    assert!(cert.passed);
    assert_eq!(cert.total_tests, 2);
    assert_eq!(cert.total_failures, 0);
    assert!(!cert.certificate_blake3.is_empty());

    let xml = cert.to_junit_xml();
    assert!(xml.contains("testsuite"));
    assert!(xml.contains("test_homepage_desktop"));
}
