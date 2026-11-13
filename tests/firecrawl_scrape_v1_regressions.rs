//! Regressions found by running Firecrawl's `scrape-content-dataset-v1` (1,000 URLs) through the
//! `webfold` CLI. Each fixture under `tests/fixtures/firecrawl_scrape_v1/` is the HTML of a page that
//! failed, captured with the harness in webfold-bench `tests/firecrawl-scrape-v1/` (scripts, styles and
//! SVG removed; the structure that triggered the failure is untouched). Offline: no network.

use std::process::Command;

fn md(fixture: &str) -> String {
    let path = format!("tests/fixtures/firecrawl_scrape_v1/{fixture}");
    let out = Command::new(env!("CARGO_BIN_EXE_webfold"))
        .args(["md", &path, "https://example.test/", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    v["markdown"].as_str().unwrap().to_string()
}

#[test]
fn deeply_nested_unclosed_strong_does_not_discard_the_page() {
    // solutions.moen.com/Article_Library/Kitchen_Handle...: an authoring tool left 531 `<strong>` open,
    // 272 deep. The 256-deep bound refused the whole document and the page came back empty.
    let markdown = md("moen_nested_strong.html");
    assert!(
        markdown.contains("Moen produces a variety of Top Handle with Pullout Sprayer faucets"),
        "{markdown:.300}"
    );
    assert!(markdown.contains("Preparation"), "{markdown:.300}");
    // Nested emphasis of the same kind collapses instead of emitting 2 x depth asterisks.
    assert!(
        !markdown.contains("*******"),
        "runaway asterisks: {markdown:.600}"
    );
}

#[test]
fn body_with_inline_display_none_is_not_an_empty_page() {
    // www.uhc.com/health-and-wellness/nutrition/healthy-weight ships `<body style="display:none">` and
    // a script reveals it. The whole document was treated as hidden.
    let markdown = md("uhc_body_display_none.html");
    assert!(markdown.contains("Body Mass Index"), "{markdown:.300}");
}

#[test]
fn inline_display_none_still_hides_descendants() {
    let dir = std::env::temp_dir().join(format!("webfold-fcv1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("hidden.html");
    std::fs::write(
        &file,
        "<html><body style=\"display:none\"><main><p>Visible article sentence one two three.</p>\
         <div style=\"display:none\"><p>Hidden promo text that must stay out.</p></div></main></body></html>",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_webfold"))
        .args([
            "md",
            file.to_str().unwrap(),
            "https://example.test/",
            "--json",
        ])
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let markdown = v["markdown"].as_str().unwrap();
    assert!(markdown.contains("Visible article sentence"), "{markdown}");
    assert!(!markdown.contains("Hidden promo"), "{markdown}");
}

#[test]
fn nested_same_emphasis_collapses() {
    let dir = std::env::temp_dir().join(format!("webfold-fcv1b-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("em.html");
    std::fs::write(
        &file,
        "<html><body><main><p><strong><strong><strong>deep bold words here</strong></strong></strong> \
         and <em><em>deep italic</em></em> end of the sentence that has enough words.</p></main></body></html>",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_webfold"))
        .args([
            "md",
            file.to_str().unwrap(),
            "https://example.test/",
            "--json",
        ])
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let markdown = v["markdown"].as_str().unwrap();
    assert!(markdown.contains("**deep bold words here**"), "{markdown}");
    assert!(!markdown.contains("****"), "{markdown}");
    assert!(markdown.contains("*deep italic*"), "{markdown}");
}

#[test]
fn block_nesting_past_the_bound_is_still_refused() {
    use webfold::html_extract::extraction_state::{counts_toward_depth, DEFAULT_MAX_DEPTH};
    assert!(counts_toward_depth(b"div"));
    assert!(counts_toward_depth(b"section"));
    for inline in [&b"strong"[..], b"b", b"em", b"i", b"u", b"code", b"font"] {
        assert!(
            !counts_toward_depth(inline),
            "{}",
            String::from_utf8_lossy(inline)
        );
    }
    let deep = format!(
        "{}deepest{}",
        "<div>".repeat(DEFAULT_MAX_DEPTH + 4),
        "</div>".repeat(DEFAULT_MAX_DEPTH + 4)
    );
    assert!(webfold::html_extract::to_blocks(&deep, "https://example.test/").is_empty());
}
