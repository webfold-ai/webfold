//! Tests for the visual rules. Target size uses hand-built boxes, so the spacing exception is
//! checked against exact geometry rather than webfold's layout.

use super::RULES;
use crate::css::parse_stylesheet;
use crate::headless::build_dom_tree;
use crate::layout::ElementRect;
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

/// Wrap a fragment in a full document, as a real page is: the parser keeps only one top-level
/// element of a bare fragment.
fn page(html: &str) -> String {
    if html.contains("<html") {
        html.to_string()
    } else {
        format!("<!doctype html><html><head><title>t</title></head><body>{html}</body></html>")
    }
}

/// The rule with id `id` from `rules`.
fn find<'a>(rules: &'a [RuleDef], id: &str) -> &'a RuleDef {
    rules
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("no rule {id}"))
}

fn run_rule(
    rule: &RuleDef,
    html: &str,
    css: &str,
    boxes: &[(&str, i64, i64, i64, i64)],
) -> Outcome {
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
    (rule.check)(&cx)
}

fn run_with(id: &str, html: &str, css: &str, boxes: &[(&str, i64, i64, i64, i64)]) -> Outcome {
    run_rule(find(RULES, id), html, css, boxes)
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

/// One test per rule: the failing HTML (with its node count), the undecided HTML, the passing
/// HTML, and the HTML with nothing to select.
///
/// A dash (`"-"`) in the `pass` or the `na` slot means the rule has no such case: axe's
/// `server-side-image-map` never passes, and `css-orientation-lock` always selects the `html`
/// element.
macro_rules! rule_cases {
    ($(
        $test:ident : $id:literal,
        kind = $kind:ident,
        fail = $fail:literal,
        nodes = $n:literal,
        css = $css:literal,
        boxes = [$($box:expr),*],
        undecided = $und:literal,
        undecided_css = $ucss:literal,
        undecided_boxes = [$($ubox:expr),*],
        pass = $pass:literal,
        pass_css = $pcss:literal,
        na = $na:literal;
    )*) => {
        $(
            #[test]
            fn $test() {
                let rule = find(RULES, $id);
                let out = run_rule(rule, $fail, $css, &[$($box,)*]);
                match stringify!($kind) {
                    "violation" => match &out {
                        Outcome::Violation(nodes) => assert_eq!(nodes.len(), $n, "{nodes:?}"),
                        other => panic!("{} should be a violation, got {other:?}", $id),
                    },
                    "review" => match &out {
                        Outcome::Incomplete(nodes) => assert_eq!(nodes.len(), $n, "{nodes:?}"),
                        other => panic!("{} should be a review, got {other:?}", $id),
                    },
                    other => panic!("unknown kind {other}"),
                }
                let out = run_rule(rule, $und, $ucss, &[$($ubox,)*]);
                assert!(
                    matches!(out, Outcome::Incomplete(ref nodes) if !nodes.is_empty()),
                    "{} should be undecided, got {out:?}", $id
                );
                if $pass != "-" {
                    let out = run_rule(rule, $pass, $pcss, &[]);
                    assert!(matches!(out, Outcome::Pass), "{} should pass, got {out:?}", $id);
                }
                if $na != "-" {
                    let out = run_rule(rule, $na, "", &[]);
                    assert!(
                        matches!(out, Outcome::NotApplicable),
                        "{} should be not applicable, got {out:?}", $id
                    );
                }
            }
        )*
    };
}

#[test]
fn every_visual_rule_is_registered_once() {
    let ids: Vec<&str> = RULES.iter().map(|r| r.id).collect();
    assert_eq!(ids.len(), 13);
    for id in [
        "area-alt",
        "audio-caption",
        "avoid-inline-spacing",
        "blink",
        "color-contrast",
        "color-contrast-enhanced",
        "css-orientation-lock",
        "link-in-text-block",
        "marquee",
        "no-autoplay-audio",
        "server-side-image-map",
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

#[test]
fn color_contrast_undecided_for_a_closed_details() {
    // axe asks for a review here: the painted text rectangles of a closed `details` sit in a slot
    // the cascade does not describe (`bgOverlap`). webfold's layout exposes no text rectangles.
    assert_incomplete(
        "color-contrast",
        r#"<details><summary></summary>Details</details>"#,
    );
}

#[test]
fn color_contrast_undecided_for_a_form_control_the_author_sized() {
    // axe asks for a review here too (`elmPartiallyObscured`): the control's text is laid out by
    // the browser's control layout, which webfold does not model.
    assert_incomplete(
        "color-contrast",
        r#"<button style="width:40px;height:40px">Press</button>"#,
    );
}

#[test]
fn color_contrast_decides_a_form_control_without_an_author_size() {
    assert_pass("color-contrast", r#"<button>Press</button>"#);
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

#[test]
fn target_size_counts_a_widget_nested_in_another_widget() {
    // axe asks `isSeparateTarget`, not `is it related`: a link inside a button is a target of its
    // own, and each is below the minimum with the other inside its spacing circle.
    let html = r##"<button id="outer">Press <a id="inner" href="#">a link</a></button>"##;
    let o = run_with(
        "target-size",
        html,
        "",
        &[("outer", 0, 0, 80, 21), ("inner", 34, 2, 44, 17)],
    );
    match &o {
        Outcome::Violation(nodes) => assert_eq!(nodes.len(), 2, "{nodes:?}"),
        other => panic!("got {other:?}"),
    }
}

#[test]
fn target_size_is_undecided_for_a_target_the_layout_did_not_place() {
    // A widget webfold's layout produced no box for — the inside of a form control is painted by
    // the control layout — cannot be measured, so neither its size nor its distance to the target
    // around it is decidable. axe measures both from the browser's boxes.
    let html = r##"<button id="outer">Press <a id="inner" href="#">a link</a></button>"##;
    let o = run_with("target-size", html, "", &[("outer", 0, 0, 80, 21)]);
    match &o {
        Outcome::Incomplete(nodes) => assert_eq!(nodes.len(), 1, "{nodes:?}"),
        other => panic!("got {other:?}"),
    }
}

#[test]
fn target_size_skips_a_widget_with_text_beside_it() {
    // axe's `isInTextBlock` does not count the text inside a widget, but it does count a label's
    // text: an input with a label next to it is not a target of its own.
    let html = r#"<label for="q">Search</label><input id="q" type="text">"#;
    let o = run_with("target-size", html, "", &[("q", 0, 0, 120, 18)]);
    assert!(matches!(o, Outcome::NotApplicable), "got {o:?}");
}

#[test]
fn target_size_skips_a_widget_kept_out_of_the_tab_order_inside_one() {
    // axe: "skip nested widgets with tabindex=-1". The button is a target of its own and has room
    // around it, so the page passes; the inner link is not a target at all.
    let html =
        r##"<button id="outer">Press <a id="inner" href="#" tabindex="-1">a link</a></button>"##;
    let o = run_with(
        "target-size",
        html,
        "",
        &[("outer", 0, 0, 80, 21), ("inner", 34, 2, 44, 17)],
    );
    assert!(matches!(o, Outcome::Pass), "got {o:?}");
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

// ── the nine rules of axe-core 4.14.0 this group owns ───────────────────────────────────

rule_cases! {
    // The area of an image map must have alternative text. The undecided case is an area named
    // by an element whose text may come from a CSS pseudo element, which webfold's parser drops.
    area_alt: "area-alt",
        kind = violation,
        fail = r#"<map name="m"><area href="/x" shape="rect" coords="0,0,10,10"></map>"#, nodes = 1,
        css = "",
        boxes = [],
        undecided = r#"<map name="m"><area href="/x" aria-labelledby="lbl"></map><div id="lbl">Home</div>"#,
        undecided_css = "#lbl::before { content: 'Home'; }",
        undecided_boxes = [],
        pass = r#"<map name="m"><area href="/x" shape="rect" coords="0,0,10,10" alt="Home"></map>"#,
        pass_css = "",
        na = "<p>x</p>";

    // axe asks the `caption` check, which holds when the audio carries a captions track (the
    // rule passes) and cannot tell otherwise: the rule reports a review, never a violation.
    audio_caption: "audio-caption",
        kind = review,
        fail = r#"<audio src="a.mp3"></audio>"#, nodes = 1,
        css = "",
        boxes = [],
        undecided = r#"<audio src="a.mp3"></audio>"#,
        undecided_css = "",
        undecided_boxes = [],
        pass = r#"<audio src="a.mp3"><track kind="captions" src="c.vtt"></audio>"#,
        pass_css = "",
        na = "<p>x</p>";

    // The spacing set with `!important` in a style attribute cannot be adjusted by the reader.
    // The undecided case is a line height: axe judges it only on text over more than one line,
    // and the number of lines is not in webfold's layout.
    avoid_inline_spacing: "avoid-inline-spacing",
        kind = violation,
        fail = r#"<p style="letter-spacing:0.01em !important">Tight text</p>"#, nodes = 1,
        css = "",
        boxes = [],
        undecided = r#"<p style="line-height:1.2 !important">Tight lines</p>"#,
        undecided_css = "",
        undecided_boxes = [],
        pass = r#"<p style="letter-spacing:0.2em !important">Roomy text</p>"#,
        pass_css = "",
        na = "<p>x</p>";

    // The obsolete `<blink>` element, when it is on the screen. Without a layout there is no box
    // to place on the screen, so the rule cannot decide.
    blink: "blink",
        kind = violation,
        fail = r#"<blink id="b">text</blink>"#, nodes = 1,
        css = "",
        boxes = [("b", 0, 0, 40, 20)],
        undecided = r#"<blink>text</blink>"#,
        undecided_css = "",
        undecided_boxes = [],
        pass = r#"<p style="display:none"><blink>text</blink></p>"#,
        pass_css = "",
        na = "<p>x</p>";

    // The enhanced contrast ratio: 7:1 for normal text, 4.5:1 for large text.
    color_contrast_enhanced: "color-contrast-enhanced",
        kind = violation,
        fail = r#"<p style="color:#666666;background-color:#ffffff">Faint text</p>"#, nodes = 1,
        css = "",
        boxes = [],
        undecided = r#"<p style="color:#000000;background-image:url(bg.png)">Text on a photo</p>"#,
        undecided_css = "",
        undecided_boxes = [],
        pass = r#"<p style="color:#000000;background-color:#ffffff">Clear text</p>"#,
        pass_css = "",
        na = r#"<img src="a.png" alt="">"#;

    // A media query that asks about the orientation must not turn the content by a quarter turn.
    // The stylesheet is the document's own `<style>` block, because that is where the rule reads
    // the media conditions from (the cascade sheet the other rules read has them resolved away).
    // The undecided case is a rotation webfold cannot read.
    css_orientation_lock: "css-orientation-lock",
        kind = violation,
        fail = "<style>@media (orientation: landscape) { body { transform: rotate(90deg); } }</style><p>x</p>",
        nodes = 1,
        css = "",
        boxes = [],
        undecided = "<style>@media (orientation: portrait) { body { transform: rotate(var(--angle)); } }</style><p>x</p>",
        undecided_css = "",
        undecided_boxes = [],
        pass = "<style>@media (min-width: 600px) { body { color: red; } }</style><p>x</p>",
        pass_css = "",
        na = "-";

    // The obsolete `<marquee>` element, when it is on the screen.
    marquee: "marquee",
        kind = violation,
        fail = r#"<marquee id="m">Scrolling text</marquee>"#, nodes = 1,
        css = "",
        boxes = [("m", 0, 0, 100, 20)],
        undecided = r#"<marquee>Scrolling text</marquee>"#,
        undecided_css = "",
        undecided_boxes = [],
        pass = r#"<p style="display:none"><marquee>Scrolling text</marquee></p>"#,
        pass_css = "",
        na = "<p>x</p>";

    // A media element that plays itself. axe's rule declares `reviewOnFail`, so even the case it
    // decides — a looping media with no control — is a review and never a violation: whether the
    // audio is audible is a human's call.
    no_autoplay_audio: "no-autoplay-audio",
        kind = review,
        fail = r#"<audio src="a.mp3" autoplay loop></audio>"#, nodes = 1,
        css = "",
        boxes = [],
        undecided = r#"<audio src="a.mp3" autoplay></audio>"#,
        undecided_css = "",
        undecided_boxes = [],
        pass = r#"<audio src="a.mp3" autoplay loop controls></audio>"#,
        pass_css = "",
        na = "<p>x</p>";

    // axe's `exists` check never holds: every server-side image map is a review, and the rule
    // has no passing case.
    server_side_image_map: "server-side-image-map",
        kind = review,
        fail = r#"<img src="a.png" ismap alt="Map">"#, nodes = 1,
        css = "",
        boxes = [],
        undecided = r#"<img src="a.png" ismap alt="Map">"#,
        undecided_css = "",
        undecided_boxes = [],
        pass = "-",
        pass_css = "",
        na = "<p>x</p>";
}
