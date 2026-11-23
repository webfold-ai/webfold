//! Tests for the visual rules. Target size uses hand-built boxes, so the spacing exception is
//! checked against exact geometry rather than webfold's layout.

use super::RULES;
use crate::css::parse_stylesheet;
use crate::headless::build_dom_tree;
use crate::layout::ElementRect;
use crate::lighthouse::axe::{AxeCx, Outcome};

/// Wrap a fragment in a full document, as a real page is: the parser keeps only one top-level
/// element of a bare fragment.
fn page(html: &str) -> String {
    if html.contains("<html") {
        html.to_string()
    } else {
        format!("<!doctype html><html><head><title>t</title></head><body>{html}</body></html>")
    }
}

fn run_with(id: &str, html: &str, css: &str, boxes: &[(&str, i64, i64, i64, i64)]) -> Outcome {
    let doc = build_dom_tree(&page(html), "https://example.test/page");
    let sheet = parse_stylesheet(css);
    let rects: Vec<ElementRect> = boxes
        .iter()
        .filter_map(|&(id_attr, x, y, w, h)| {
            doc.get_element_by_id(id_attr)
                .map(|el_idx| ElementRect { el_idx, x, y, w, h })
        })
        .collect();
    let cx = AxeCx {
        doc: &doc,
        sheet: &sheet,
        rects: &rects,
        viewport_width: 1280,
        viewport_height: 800,
    };
    let rule = RULES
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("rule {id} is not registered"));
    (rule.check)(&cx)
}

fn run(id: &str, html: &str) -> Outcome {
    run_with(id, html, "", &[])
}

fn assert_violation(id: &str, html: &str) {
    let o = run(id, html);
    assert!(
        matches!(o, Outcome::Violation(ref n) if !n.is_empty()),
        "{id} should be a violation for {html}, got {o:?}"
    );
}

fn assert_pass(id: &str, html: &str) {
    let o = run(id, html);
    assert!(
        matches!(o, Outcome::Pass),
        "{id} should pass for {html}, got {o:?}"
    );
}

fn assert_not_applicable(id: &str, html: &str) {
    let o = run(id, html);
    assert!(
        matches!(o, Outcome::NotApplicable),
        "{id} should be not applicable for {html}, got {o:?}"
    );
}

fn assert_incomplete(id: &str, html: &str) {
    let o = run(id, html);
    assert!(
        matches!(o, Outcome::Incomplete(ref n) if !n.is_empty()),
        "{id} should be incomplete for {html}, got {o:?}"
    );
}

#[test]
fn every_visual_rule_is_registered_once() {
    let ids: Vec<&str> = RULES.iter().map(|r| r.id).collect();
    assert_eq!(ids.len(), 4);
    for id in [
        "color-contrast",
        "link-in-text-block",
        "target-size",
        "video-caption",
    ] {
        assert_eq!(ids.iter().filter(|&&i| i == id).count(), 1, "rule {id}");
    }
}

// ── color-contrast ──────────────────────────────────────────────────────────────────────

#[test]
fn color_contrast_violation_for_faint_text() {
    assert_violation(
        "color-contrast",
        r#"<p style="color:#aaaaaa;background-color:#ffffff">Faint text</p>"#,
    );
}

#[test]
fn color_contrast_pass_for_black_on_white() {
    assert_pass(
        "color-contrast",
        r#"<p style="color:#000000;background-color:#ffffff">Clear text</p>"#,
    );
}

#[test]
fn color_contrast_pass_at_three_to_one_for_large_text() {
    // #767676 on white is about 4.5:1, enough for normal text, and large text needs only 3:1.
    assert_pass(
        "color-contrast",
        r#"<p style="color:#767676;background-color:#ffffff;font-size:24px">Big</p>"#,
    );
}

#[test]
fn color_contrast_undecided_over_a_background_image() {
    assert_incomplete(
        "color-contrast",
        r#"<p style="color:#000000;background-image:url(bg.png)">Text on a photo</p>"#,
    );
}

#[test]
fn color_contrast_not_applicable_without_text() {
    assert_not_applicable("color-contrast", r#"<img src="a.png" alt="">"#);
}

// ── link-in-text-block ──────────────────────────────────────────────────────────────────

#[test]
fn link_in_text_block_violation_for_colour_only_link() {
    assert_violation(
        "link-in-text-block",
        r#"<p>Read <a href="/x" style="color:#333333;text-decoration:none">the guide</a> now and more.</p>"#,
    );
}

#[test]
fn link_in_text_block_pass_with_underline() {
    assert_pass(
        "link-in-text-block",
        r#"<p>Read <a href="/x" style="text-decoration:underline">the guide</a> now.</p>"#,
    );
}

#[test]
fn link_in_text_block_not_applicable_for_a_lone_link() {
    assert_not_applicable("link-in-text-block", r#"<a href="/x">alone</a>"#);
}

// ── target-size ─────────────────────────────────────────────────────────────────────────

const TWO_BUTTONS: &str = r#"<button id="small">x</button><button id="other">y</button>"#;

#[test]
fn target_size_violation_when_a_small_target_has_a_neighbour_in_its_circle() {
    // The small box centre is (5,5); the neighbour starts at x=14, inside a 12px circle.
    let o = run_with(
        "target-size",
        TWO_BUTTONS,
        "",
        &[("small", 0, 0, 10, 10), ("other", 14, 0, 40, 40)],
    );
    assert!(
        matches!(o, Outcome::Violation(ref n) if n.len() == 1),
        "got {o:?}"
    );
}

#[test]
fn target_size_pass_for_a_small_target_with_clear_space() {
    let o = run_with(
        "target-size",
        TWO_BUTTONS,
        "",
        &[("small", 0, 0, 10, 10), ("other", 200, 0, 40, 40)],
    );
    assert!(matches!(o, Outcome::Pass), "got {o:?}");
}

#[test]
fn target_size_pass_for_a_target_of_24_pixels() {
    let o = run_with(
        "target-size",
        TWO_BUTTONS,
        "",
        &[("small", 0, 0, 24, 24), ("other", 30, 0, 40, 40)],
    );
    assert!(matches!(o, Outcome::Pass), "got {o:?}");
}

#[test]
fn target_size_undecided_without_layout() {
    assert_incomplete("target-size", TWO_BUTTONS);
}

#[test]
fn target_size_not_applicable_without_widgets() {
    let o = run_with("target-size", "<p>text</p>", "", &[("x", 0, 0, 1, 1)]);
    assert!(matches!(o, Outcome::NotApplicable), "got {o:?}");
}

// ── video-caption ───────────────────────────────────────────────────────────────────────

#[test]
fn video_caption_undecided_without_a_captions_track() {
    assert_incomplete("video-caption", r#"<video src="a.mp4"></video>"#);
}

#[test]
fn video_caption_pass_with_a_captions_track() {
    assert_pass(
        "video-caption",
        r#"<video src="a.mp4"><track kind="captions" src="c.vtt"></video>"#,
    );
}

#[test]
fn video_caption_not_applicable_without_video() {
    assert_not_applicable("video-caption", "<p>x</p>");
}
