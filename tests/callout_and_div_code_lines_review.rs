//! Regression tests for two extraction losses found by the DevDex docs-survival run (public-benchmarks-v1):
//! (1) an `<aside role="note">` callout inside `<main>`/`<article>` was dropped as complementary chrome, and
//! (2) a `<pre>` whose lines are block `<div>`s lost the newlines between lines (`a=truePOSTHOG...`).
//! The fixtures are minimal synthetic markup, not copies of any third-party page.
//! Run: `cargo test --test callout_and_div_code_lines_review`.

use webfold::html_extract::to_blocks;

fn markdown(html: &str) -> String {
    to_blocks(html, "https://fixture.test/")
        .iter()
        .map(|b| b.md.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn callout_aside_with_role_note_inside_main_is_kept() {
    let md = markdown("<html><body><main><article><h2>Limits</h2><p>Intro sentence for the page.</p><aside class='card' role='note'><p>Note</p><div><p>Aggregate data is limited to 1,000 websites.</p></div></aside><p>Closing paragraph.</p></article></main></body></html>");
    assert!(md.contains("limited to 1,000 websites"), "{md}");
}

#[test]
fn callout_aside_with_admonition_class_inside_article_is_kept() {
    let md = markdown("<main><article><p>Intro.</p><aside class='admonition tip'><p>Use the cache flag.</p></aside></article></main>");
    assert!(md.contains("Use the cache flag"), "{md}");
}

#[test]
fn plain_aside_inside_main_is_still_dropped() {
    let md = markdown("<main><article><p>Intro.</p><aside class='related'><p>RELATED SIDEBAR LINKS</p></aside></article></main>");
    assert!(!md.contains("RELATED SIDEBAR"), "{md}");
}

#[test]
fn aside_outside_main_is_still_dropped_even_with_role_note() {
    let md = markdown(
        "<body><aside role='note'><p>OUTSIDE ASIDE</p></aside><main><p>Body.</p></main></body>",
    );
    assert!(!md.contains("OUTSIDE ASIDE"), "{md}");
}

#[test]
fn div_per_line_code_keeps_line_breaks() {
    let md = markdown("<main><p>Configure:</p><pre><code><div class='token-line'>A_ENABLED=true</div><div class='token-line'>B_NAME=default</div></code></pre></main>");
    assert!(md.contains("A_ENABLED=true\nB_NAME=default"), "{md}");
}

#[test]
fn div_wrapped_code_with_newline_text_does_not_double_newlines() {
    let md = markdown("<main><pre><code><div>line1\n</div><div>line2\n</div></code></pre></main>");
    assert!(md.contains("line1\nline2"), "{md}");
    assert!(!md.contains("line1\n\n"), "{md}");
}

#[test]
fn div_wrapper_around_whole_code_block_adds_no_blank_line_before_fence() {
    let md =
        markdown("<main><p>Run:</p><pre><div><code>a\nb</code></div></pre><p>After.</p></main>");
    assert!(md.contains("a\nb"), "{md}");
    assert!(!md.contains("b\n\n```"), "{md}");
}
