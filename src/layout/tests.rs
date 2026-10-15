use super::*;
use crate::headless::build_dom_tree;

fn ops_for(html: &str, w: i64) -> Vec<PaintOp> {
    let doc = build_dom_tree(html, "http://test/");
    layout_page(&doc, w, 2000)
}

fn text_lines(ops: &[PaintOp]) -> Vec<(i64, i64, String)> {
    ops.iter()
        .filter_map(|op| match op {
            PaintOp::Text { x, y, s, .. } => Some((*x, *y, s.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn long_paragraph_wraps_into_multiple_lines() {
    let html = "<html><body><p>one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen</p></body></html>";
    let ops = ops_for(html, 160); // narrow enough to force several wraps
    let words = text_lines(&ops);
    let distinct_y: std::collections::BTreeSet<i64> = words.iter().map(|(_, y, _)| *y).collect();
    assert!(
        distinct_y.len() >= 3,
        "expected several wrapped lines, got y-positions {:?}",
        distinct_y
    );
}

#[test]
fn narrower_container_wraps_more_than_wider_one() {
    let html = "<html><body><p>alpha bravo charlie delta echo foxtrot golf hotel india juliet</p></body></html>";
    let narrow = ops_for(html, 120);
    let wide = ops_for(html, 1200);
    let narrow_lines: std::collections::BTreeSet<i64> =
        text_lines(&narrow).iter().map(|(_, y, _)| *y).collect();
    let wide_lines: std::collections::BTreeSet<i64> =
        text_lines(&wide).iter().map(|(_, y, _)| *y).collect();
    assert!(narrow_lines.len() > wide_lines.len());
    assert_eq!(
        wide_lines.len(),
        1,
        "wide container should fit it on one line"
    );
}

#[test]
fn block_height_reflects_content_not_a_fixed_row() {
    let short = ops_for(
        "<html><body><p>hi</p><div id=\"m\">after</div></body></html>",
        1200,
    );
    let long = ops_for(
        "<html><body><p>one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty</p><div id=\"m\">after</div></body></html>",
        160,
    );
    let y_of_after = |ops: &[PaintOp]| {
        text_lines(ops)
            .into_iter()
            .find(|(_, _, s)| s == "after")
            .map(|(_, y, _)| y)
    };
    let y_short = y_of_after(&short).expect("after present");
    let y_long = y_of_after(&long).expect("after present");
    assert!(
        y_long > y_short,
        "a taller (wrapped) paragraph above should push later content further down: {y_short} vs {y_long}"
    );
}

#[test]
fn inline_elements_flow_on_the_same_line_as_surrounding_text() {
    let html = "<html><body><p>click <a href=\"/x\">here</a> now</p></body></html>";
    let ops = ops_for(html, 1200);
    let lines = text_lines(&ops);
    let ys: std::collections::BTreeSet<i64> = lines.iter().map(|(_, y, _)| *y).collect();
    assert_eq!(
        ys.len(),
        1,
        "text + inline link should share one line: {:?}",
        lines
    );
    let words: Vec<&str> = lines.iter().map(|(_, _, s)| s.as_str()).collect();
    assert!(words.contains(&"click"));
    assert!(words.contains(&"here"));
    assert!(words.contains(&"now"));
}

#[test]
fn nested_block_width_is_narrower_inside_padded_container() {
    let html =
        "<html><body><ul><li>one two three four five six seven eight nine ten eleven twelve</li></ul></body></html>";
    let ops = ops_for(html, 220);
    let li_lines: std::collections::BTreeSet<i64> =
        text_lines(&ops).iter().map(|(_, y, _)| *y).collect();
    assert!(
        li_lines.len() >= 2,
        "li padding should narrow content enough to wrap: {:?}",
        li_lines
    );
}

#[test]
fn explicit_style_width_narrows_the_content_box() {
    let wide = ops_for(
        "<html><body><div>lorem ipsum dolor sit amet consectetur adipiscing elit sed</div></body></html>",
        1200,
    );
    let narrow = ops_for(
        "<html><body><div style=\"width:150px\">lorem ipsum dolor sit amet consectetur adipiscing elit sed</div></body></html>",
        1200,
    );
    let wide_lines: std::collections::BTreeSet<i64> =
        text_lines(&wide).iter().map(|(_, y, _)| *y).collect();
    let narrow_lines: std::collections::BTreeSet<i64> =
        text_lines(&narrow).iter().map(|(_, y, _)| *y).collect();
    assert_eq!(wide_lines.len(), 1);
    assert!(narrow_lines.len() > 1);
}

#[test]
fn head_and_script_subtrees_never_paint() {
    let html = "<html><head><title>Nope</title><style>.a{color:red}</style></head><body><script>var x = 'hidden';</script><p>visible</p></body></html>";
    let ops = ops_for(html, 1200);
    let texts: Vec<String> = text_lines(&ops).into_iter().map(|(_, _, s)| s).collect();
    assert!(texts.iter().any(|s| s == "visible"));
    assert!(!texts
        .iter()
        .any(|s| s.contains("Nope") || s.contains("hidden") || s.contains("color")));
}

#[test]
fn margin_auto_centers_a_fixed_width_block_horizontally() {
    // viewport 1000 → html content_w=1000 (no UA margin) → body content_w = 1000 - 8*2 = 984
    // (UA body margin), content_x = 8. div: width 200, border/padding 0, margin: 0 auto →
    // leftover = 984 - 200 = 784, split evenly → ml = mr = 392 → content_x = 8 + 392 = 400.
    let html = "<html><body><div style=\"width:200px; margin:0 auto; padding:0px; border:0px;\">hi</div></body></html>";
    let ops = ops_for(html, 1000);
    let (x, _, _) = text_lines(&ops)
        .into_iter()
        .find(|(_, _, s)| s == "hi")
        .expect("text present");
    assert_eq!(x, 400, "expected the centered div's text to start at x=400");
}

#[test]
fn margin_left_auto_alone_right_aligns_the_block() {
    // Only the left margin is auto, so it absorbs all leftover space and the box's right
    // edge sits flush against the containing block's right edge (mirroring a real browser).
    let html = "<html><body><div style=\"width:100px; margin-left:auto; padding:0px; border:0px;\">hi</div></body></html>";
    let ops = ops_for(html, 1000);
    let (x, _, _) = text_lines(&ops)
        .into_iter()
        .find(|(_, _, s)| s == "hi")
        .expect("text present");
    // body content area: x=8, width=984. Box width 100 flush right → content_x = 8+984-100=892.
    assert_eq!(x, 892);
}

#[test]
fn margin_auto_without_explicit_width_has_no_effect() {
    // Per CSS 2.1 §10.3.3: an auto-width box already fills the containing block, so auto
    // margins compute to 0 there too — nothing left to distribute.
    let with_auto = ops_for(
        "<html><body><div style=\"margin:0 auto;\">hi</div></body></html>",
        1000,
    );
    let without_auto = ops_for("<html><body><div>hi</div></body></html>", 1000);
    let x_of = |ops: &[PaintOp]| {
        text_lines(ops)
            .into_iter()
            .find(|(_, _, s)| s == "hi")
            .map(|(x, _, _)| x)
            .expect("text present")
    };
    assert_eq!(x_of(&with_auto), x_of(&without_auto));
}

fn scale_of(ops: &[PaintOp], word: &str) -> i64 {
    ops.iter()
        .find_map(|op| match op {
            PaintOp::Text { s, scale, .. } if s == word => Some(*scale),
            _ => None,
        })
        .unwrap_or_else(|| panic!("word {word:?} not found in paint ops"))
}

#[test]
fn font_size_overrides_tag_default_scale() {
    // 28px / 7px-per-scale-unit (GLYPH_HEIGHT_UNITS) = scale 4, vs. the plain-tag default of 2.
    let html = "<html><body><div style=\"font-size:28px\">hi</div><h1>hey</h1></body></html>";
    let ops = ops_for(html, 1200);
    assert_eq!(scale_of(&ops, "hi"), 4);
    // h1 with no font-size keeps its tag-based default (3x) — unaffected by the sibling's
    // font-size, and unaffected by adding the feature at all.
    assert_eq!(scale_of(&ops, "hey"), 3);
}

#[test]
fn font_size_on_h1_overrides_its_own_tag_default() {
    let html = "<html><body><h1 style=\"font-size:49px\">big</h1></body></html>";
    let ops = ops_for(html, 1200);
    // 49 / 7 = 7, overriding h1's normal 3x default.
    assert_eq!(scale_of(&ops, "big"), 7);
}

#[test]
fn font_size_flows_to_a_replaced_button_in_the_same_block() {
    let html = "<html><body><div style=\"font-size:56px\"><button>go</button></div></body></html>";
    let ops = ops_for(html, 1200);
    // 56 / 7 = 8 — the button's own label uses the enclosing block's effective scale.
    assert_eq!(scale_of(&ops, "go"), 8);
}

fn fill_rect_ink(ops: &[PaintOp]) -> Option<(Ink, i64)> {
    ops.iter().find_map(|op| match op {
        PaintOp::FillRect { ink, radius, .. } => Some((*ink, *radius)),
        _ => None,
    })
}

fn stroke_rect_ink(ops: &[PaintOp]) -> Option<(Ink, i64)> {
    ops.iter().find_map(|op| match op {
        PaintOp::StrokeRect { ink, radius, .. } => Some((*ink, *radius)),
        _ => None,
    })
}

#[test]
fn background_color_hex_paints_a_real_fill_before_children() {
    let html = "<html><body><div style=\"background-color:#ff0000; width:100px; height:40px;\">hi</div></body></html>";
    let ops = ops_for(html, 1200);
    let (ink, _) = fill_rect_ink(&ops).expect("a background FillRect");
    assert_eq!(ink, Ink::Custom(Color(255, 0, 0)));
    // The fill must precede the text it sits behind, or the text would be painted first and
    // then covered over.
    let fill_idx = ops
        .iter()
        .position(|op| matches!(op, PaintOp::FillRect { .. }))
        .unwrap();
    let text_idx = ops
        .iter()
        .position(|op| matches!(op, PaintOp::Text { .. }))
        .unwrap();
    assert!(
        fill_idx < text_idx,
        "background must paint before the text it sits behind"
    );
}

#[test]
fn named_color_and_border_color_both_resolve() {
    let html = "<html><body><div style=\"background:white; border:2px solid blue;\">hi</div></body></html>";
    let ops = ops_for(html, 1200);
    assert_eq!(
        fill_rect_ink(&ops).unwrap().0,
        Ink::Custom(Color(255, 255, 255))
    );
    assert_eq!(
        stroke_rect_ink(&ops).unwrap().0,
        Ink::Custom(Color(0, 0, 255))
    );
}

#[test]
fn border_radius_flows_into_the_border_and_background_paint_ops() {
    let html = "<html><body><div style=\"background:#eee; border:1px; border-radius:8px;\">hi</div></body></html>";
    let ops = ops_for(html, 1200);
    assert_eq!(fill_rect_ink(&ops).unwrap().1, 8);
    assert_eq!(stroke_rect_ink(&ops).unwrap().1, 8);
}

#[test]
fn color_overrides_text_ink_but_not_links() {
    let html = "<html><body><div style=\"color:#00ff00\">plain <a href=\"/x\">link</a></div></body></html>";
    let ops = ops_for(html, 1200);
    let ink_of = |word: &str| {
        ops.iter().find_map(|op| match op {
            PaintOp::Text { s, ink, .. } if s == word => Some(*ink),
            _ => None,
        })
    };
    assert_eq!(ink_of("plain"), Some(Ink::Custom(Color(0, 255, 0))));
    assert_eq!(
        ink_of("link"),
        Some(Ink::Link),
        "an <a> keeps its own ink, not the parent's `color`"
    );
}

#[test]
fn parse_color_understands_hex_rgb_and_named() {
    assert_eq!(parse_color("#fff"), Some(Color(255, 255, 255)));
    assert_eq!(parse_color("#336699"), Some(Color(0x33, 0x66, 0x99)));
    assert_eq!(parse_color("rgb(10, 20, 30)"), Some(Color(10, 20, 30)));
    assert_eq!(parse_color("red"), Some(Color(255, 0, 0)));
    assert_eq!(parse_color("not-a-color"), None);
}

// ─── Cascade tests: a <style> block reaching real paint output through the real cascade ───

fn ink_of(ops: &[PaintOp], word: &str) -> Option<Ink> {
    ops.iter().find_map(|op| match op {
        PaintOp::Text { s, ink, .. } if s == word => Some(*ink),
        _ => None,
    })
}

#[test]
fn style_block_alone_colors_text_with_no_inline_style_at_all() {
    // The exact bar from the task: a <style> rule, zero inline styles anywhere, must still
    // reach the paint output.
    let html = "<html><body><style>h1 { color: blue; }</style><h1>hi</h1></body></html>";
    let ops = ops_for(html, 1200);
    assert_eq!(ink_of(&ops, "hi"), Some(Ink::Custom(Color(0, 0, 255))));
}

#[test]
fn higher_specificity_wins_the_cascade_even_declared_first() {
    // `.foo` (a class selector, specificity (0,1,0)) is declared BEFORE `div` (a type
    // selector, specificity (0,0,1)) in source order. A source-order-only merge would let
    // `div`'s blue win (it's later); the real cascade must let the higher-specificity `.foo`
    // win instead, despite coming first.
    let html = "<html><body><style>.foo { color: red; } div { color: blue; }</style><div class=\"foo\">hi</div></body></html>";
    let ops = ops_for(html, 1200);
    assert_eq!(
        ink_of(&ops, "hi"),
        Some(Ink::Custom(Color(255, 0, 0))),
        "class selector must win on specificity, not lose on source order"
    );
}

#[test]
fn child_combinator_style_reaches_the_direct_child_not_a_grandchild() {
    let html = "<html><body><style>div > p { color: red; }</style><div><p>childtext</p><section><p>grandtext</p></section></div></body></html>";
    let ops = ops_for(html, 1200);
    assert_eq!(
        ink_of(&ops, "childtext"),
        Some(Ink::Custom(Color(255, 0, 0))),
        "direct child p must match `div > p`"
    );
    assert_eq!(
        ink_of(&ops, "grandtext"),
        Some(Ink::Text),
        "a p nested inside <section> is a grandchild of div, not a direct child — must NOT match `div > p`"
    );
}

#[test]
fn descendant_combinator_style_reaches_a_grandchild_too() {
    let html = "<html><body><style>div p { color: green; }</style><div><section><p>deeptext</p></section></div></body></html>";
    let ops = ops_for(html, 1200);
    assert_eq!(
        ink_of(&ops, "deeptext"),
        Some(Ink::Custom(Color(0, 128, 0))),
        "`div p` (descendant, no >) must reach a p at any depth under div"
    );
}

#[test]
fn inline_style_overrides_a_style_block_rule_regardless_of_its_specificity() {
    // `#x` (an id selector) is the highest specificity a selector can have in this engine —
    // deliberately picked so a naive "compare specificity to the inline style" implementation
    // would be tempted to let it win. Per spec, inline ALWAYS wins over any stylesheet rule,
    // with no specificity comparison involved at all.
    let html = "<html><body><style>#x { color: red; }</style><div id=\"x\" style=\"color: green;\">hi</div></body></html>";
    let ops = ops_for(html, 1200);
    assert_eq!(
        ink_of(&ops, "hi"),
        Some(Ink::Custom(Color(0, 128, 0))),
        "inline style must win over a <style> rule even though the rule uses an id selector"
    );
}

#[test]
fn style_block_text_content_never_appears_in_paint_output() {
    let html = "<html><body><style>h1 { color: blue; } .a { background: red; }</style><h1>real heading</h1></body></html>";
    let ops = ops_for(html, 1200);
    let texts: Vec<String> = ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::Text { s, .. } => Some(s.clone()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|s| s == "real"));
    assert!(
        !texts.iter().any(|s| s.contains("color")
            || s.contains("blue")
            || s.contains("background")
            || s.contains("red")),
        "raw CSS source must never leak into painted text: {texts:?}"
    );
}

// ── form-control sizing (width/height/min-/max-/box-sizing/attributes) ──────────────────

fn rect_of(html: &str, tag: &str) -> ElementRect {
    let doc = build_dom_tree(html, "http://test/");
    let idx = doc.get_elements_by_tag_name(tag)[0];
    let (_, rects) = layout_page_with_geometry(&doc, 800, 600);
    *rects
        .iter()
        .find(|r| r.el_idx == idx)
        .unwrap_or_else(|| panic!("no rect for <{tag}>"))
}

fn wh(r: ElementRect) -> (i64, i64) {
    (r.w, r.h)
}

#[test]
fn button_with_declared_width_and_height_is_exactly_that_size() {
    let r = rect_of(
        "<html><body><button style=\"width:80px;height:40px\">Go</button></body></html>",
        "button",
    );
    assert_eq!(wh(r), (80, 40));
}

#[test]
fn button_without_declared_size_keeps_intrinsic_size() {
    // Negative control: label "Go" at scale 2 = 24px of glyphs + 8 padding wide, 7*2+6 tall.
    let r = rect_of("<html><body><button>Go</button></body></html>", "button");
    assert_eq!(wh(r), (32, 20));
}

#[test]
fn declared_size_comes_from_the_style_block_cascade_too() {
    let r = rect_of(
        "<html><body><style>button{width:80px;height:40px}</style><button>Go</button></body></html>",
        "button",
    );
    assert_eq!(wh(r), (80, 40));
}

#[test]
fn input_select_textarea_honour_declared_size() {
    for tag in ["input", "select", "textarea"] {
        let html =
            format!("<html><body><{tag} style=\"width:60px;height:30px\"></{tag}></body></html>");
        assert_eq!(wh(rect_of(&html, tag)), (60, 30), "<{tag}>");
        let plain = format!("<html><body><{tag}></{tag}></body></html>");
        assert_eq!(wh(rect_of(&plain, tag)), (140, 20), "<{tag}> intrinsic");
    }
}

#[test]
fn min_and_max_clamp_control_size_and_min_wins() {
    let min = rect_of(
        "<html><body><button style=\"min-width:90px;min-height:44px\">Go</button></body></html>",
        "button",
    );
    assert_eq!(wh(min), (90, 44));
    // min-width below the intrinsic width does not shrink the control.
    let small_min = rect_of(
        "<html><body><button style=\"min-width:10px\">Go</button></body></html>",
        "button",
    );
    assert_eq!(wh(small_min), (32, 20));
    let max = rect_of(
        "<html><body><input style=\"max-width:50px;max-height:12px\"></body></html>",
        "input",
    );
    assert_eq!(wh(max), (50, 12));
    let both = rect_of(
        "<html><body><button style=\"width:20px;min-width:60px;max-width:30px\">Go</button></body></html>",
        "button",
    );
    assert_eq!(both.w, 60, "min-width wins over max-width");
}

#[test]
fn box_sizing_is_content_box_by_default_and_border_box_on_request() {
    let content = rect_of(
        "<html><body><button style=\"width:80px;height:40px;padding:4px;border:2px solid #000\">Go</button></body></html>",
        "button",
    );
    assert_eq!(wh(content), (80 + 8 + 4, 40 + 8 + 4));
    let border = rect_of(
        "<html><body><button style=\"box-sizing:border-box;width:80px;height:40px;padding:4px;border:2px solid #000\">Go</button></body></html>",
        "button",
    );
    assert_eq!(wh(border), (80, 40));
}

#[test]
fn width_and_height_attributes_apply_to_input_image_only() {
    let img = rect_of(
        "<html><body><input type=\"image\" width=\"64\" height=\"32\"></body></html>",
        "input",
    );
    assert_eq!(wh(img), (64, 32));
    // HTML defines no width/height attributes for a text input: ignored (negative control).
    let text = rect_of(
        "<html><body><input type=\"text\" width=\"64\" height=\"32\"></body></html>",
        "input",
    );
    assert_eq!(wh(text), (140, 20));
    // CSS wins over the attribute.
    let css = rect_of(
        "<html><body><input type=\"image\" width=\"64\" height=\"32\" style=\"width:10px\"></body></html>",
        "input",
    );
    assert_eq!(wh(css), (10, 32));
}

#[test]
fn button_label_stays_centered_in_a_declared_size() {
    let doc = build_dom_tree(
        "<html><body><button style=\"width:80px;height:40px\">Go</button></body></html>",
        "http://test/",
    );
    let ops = layout_page(&doc, 800, 600);
    let (bx, by) = ops
        .iter()
        .find_map(|o| match o {
            PaintOp::FillRect { x, y, w: 80, .. } => Some((*x, *y)),
            _ => None,
        })
        .expect("button fill");
    let (tx, ty) = text_lines(&ops)
        .into_iter()
        .find(|(_, _, s)| s == "Go")
        .map(|(x, y, _)| (x, y))
        .expect("label");
    assert_eq!((tx - bx, ty - by), ((80 - 24) / 2, (40 - 14) / 2));
}

#[test]
fn block_min_width_no_longer_pins_an_exact_width() {
    // `min-width` used to be an alias of `width`; now it only raises a narrower box.
    let narrow = rect_of(
        "<html><body><div style=\"min-width:100px\">x</div></body></html>",
        "div",
    );
    assert_eq!(narrow.w, 800 - 16, "fills the body content box");
    let wide = rect_of(
        "<html><body><div style=\"width:50px;min-width:100px\">x</div></body></html>",
        "div",
    );
    assert_eq!(wide.w, 100);
}

// ── rich mode / shared parsers ──────────────────────────────────────────────────────────

#[test]
fn resolve_url_handles_relative_absolute_and_schemes() {
    let b = "https://ex.com/a/b/page.html?q=1#f";
    assert_eq!(resolve_url(b, "img.png"), "https://ex.com/a/b/img.png");
    assert_eq!(resolve_url(b, "../img.png"), "https://ex.com/a/img.png");
    assert_eq!(
        resolve_url(b, "./x/../y.png?v=2"),
        "https://ex.com/a/b/y.png?v=2"
    );
    assert_eq!(resolve_url(b, "/root.png"), "https://ex.com/root.png");
    assert_eq!(
        resolve_url(b, "//cdn.ex.com/c.png"),
        "https://cdn.ex.com/c.png"
    );
    assert_eq!(resolve_url(b, "http://o.com/z.png"), "http://o.com/z.png");
    assert_eq!(
        resolve_url(b, "data:image/png;base64,AAA"),
        "data:image/png;base64,AAA"
    );
    assert_eq!(
        resolve_url("https://ex.com", "a.png"),
        "https://ex.com/a.png"
    );
    assert_eq!(resolve_url("not a url", "a.png"), "a.png");
}

#[test]
fn colour_parser_covers_modern_syntaxes() {
    let c = |s: &str| parse_color_rgba(s);
    assert_eq!(c("#f00"), Some((Color(255, 0, 0), 255)));
    assert_eq!(c("#ff000080"), Some((Color(255, 0, 0), 128)));
    assert_eq!(c("#f008"), Some((Color(255, 0, 0), 136)));
    assert_eq!(c("rgb(1, 2, 3)"), Some((Color(1, 2, 3), 255)));
    assert_eq!(c("rgb(1 2 3 / 50%)"), Some((Color(1, 2, 3), 128)));
    assert_eq!(c("rgba(255,0,0,.25)"), Some((Color(255, 0, 0), 64)));
    assert_eq!(c("rgb(100%, 0%, 50%)"), Some((Color(255, 0, 128), 255)));
    assert_eq!(c("hsl(0, 100%, 50%)"), Some((Color(255, 0, 0), 255)));
    assert_eq!(c("hsl(240 100% 50%)"), Some((Color(0, 0, 255), 255)));
    assert_eq!(c("hsla(120,100%,25%,0.5)"), Some((Color(0, 128, 0), 128)));
    assert_eq!(c("Tomato"), Some((Color(255, 99, 71), 255)));
    assert_eq!(c("rebeccapurple"), Some((Color(102, 51, 153), 255)));
    assert_eq!(c("transparent"), Some((Color(0, 0, 0), 0)));
    for bad in [
        "",
        "#ggg",
        "#12345",
        "rgb(1,2)",
        "notacolor",
        "var(--x)",
        "currentcolor",
    ] {
        assert_eq!(c(bad), None, "{bad}");
    }
    // The legacy RGB-only parser still refuses `transparent` (so old cascades keep their value).
    assert_eq!(parse_color("transparent"), None);
    assert_eq!(parse_color("rgba(1,2,3,.5)"), Some(Color(1, 2, 3)));
}

#[test]
fn gradient_parser_reads_angles_keywords_and_positions() {
    let g = rich::parse_gradient("linear-gradient(45deg, red, blue)").unwrap();
    assert_eq!(
        g.kind,
        GradientKind::Linear {
            angle_deg: 45.0,
            corner: None
        }
    );
    assert_eq!(g.stops.len(), 2);
    let g = rich::parse_gradient("linear-gradient(to top right, #000 10%, #fff 20px, rgb(1,2,3))")
        .unwrap();
    assert_eq!(
        g.kind,
        GradientKind::Linear {
            angle_deg: 0.0,
            corner: Some((1, -1))
        }
    );
    assert_eq!(g.stops[0].pos, StopPos::Frac(0.1));
    assert_eq!(g.stops[1].pos, StopPos::Px(20.0));
    assert_eq!(
        g.stops[2].color,
        Color(1, 2, 3),
        "commas inside rgb() do not split stops"
    );
    let g = rich::parse_gradient("linear-gradient(red 0 10px, blue)").unwrap();
    assert_eq!(g.stops.len(), 3, "a two-position stop expands to two stops");
    let g = rich::parse_gradient("radial-gradient(circle closest-side at 25% 75%, #fff, #000)")
        .unwrap();
    assert_eq!(
        g.kind,
        GradientKind::Radial {
            circle: true,
            cx: 0.25,
            cy: 0.75,
            extent: RadialExtent::ClosestSide
        }
    );
    assert!(
        rich::parse_gradient("repeating-linear-gradient(red, blue 5px)")
            .unwrap()
            .repeating
    );
    assert!(
        rich::parse_gradient("linear-gradient(red)").is_none(),
        "one stop is not a gradient"
    );
    assert!(rich::parse_gradient("conic-gradient(red, blue)").is_none());
    assert!(rich::parse_gradient("linear-gradient(to sideways, red, blue)").is_none());
}

fn rich_layout(html: &str, w: i64) -> Layout {
    struct M;
    impl TextMeasure for M {
        fn resolve_face(&self, _: &str, weight: u16, italic: bool) -> u8 {
            (weight >= 600) as u8 + 2 * italic as u8
        }
        // 8 px per char at 16px, scaling linearly: deterministic and easy to reason about.
        fn advance(&self, _: u8, px: f32, t: &str) -> f32 {
            t.chars().count() as f32 * px / 2.0
        }
        fn line_metrics(&self, _: u8, px: f32) -> (i64, i64, i64) {
            ((px * 0.8).round() as i64, (px * 0.2).round() as i64, 0)
        }
    }
    let doc = build_dom_tree(html, "http://t/");
    let env = RichEnv {
        text: &M,
        images: &NoImageSizes,
        animation: AnimationMode::Settled,
        scrollbar_w: 0,
        caret: false,
    };
    layout_with(
        &doc,
        &LayoutOptions {
            viewport_w: w,
            viewport_h: 600,
            rich: Some(&env),
            extra_sheet: None,
        },
    )
}

fn rect(l: &Layout, doc_html: &str, tag: &str) -> ElementRect {
    let doc = build_dom_tree(doc_html, "http://t/");
    let idx = doc.get_elements_by_tag_name(tag)[0];
    *l.rects
        .iter()
        .find(|r| r.el_idx == idx)
        .unwrap_or_else(|| panic!("no rect for {tag}"))
}

#[test]
fn rich_block_geometry_uses_ua_margins_and_collapses_siblings() {
    let html = "<html><body style=\"margin:0\"><p>a</p><p>b</p></body></html>";
    let l = rich_layout(html, 400);
    let doc = build_dom_tree(html, "http://t/");
    let ps = doc.get_elements_by_tag_name("p");
    let r = |i: usize| *l.rects.iter().find(|r| r.el_idx == ps[i]).unwrap();
    // UA `p {margin: 1em 0}` at 16px: first p starts at 16, line height 16 (13+3), gap 16 (collapsed).
    assert_eq!(r(0).y, 16);
    assert_eq!(r(0).h, 16);
    assert_eq!(r(1).y, 16 + 16 + 16, "margins collapse: 16, not 32");
    assert_eq!(r(0).w, 400);
}

#[test]
fn rich_text_wraps_with_the_measurer_and_reports_content_extent() {
    // 10 chars * 8px = 80px words; width 100 fits one per line.
    let html =
        "<html><body style=\"margin:0\"><div>aaaaaaaaaa bbbbbbbbbb cccccccccc</div></body></html>";
    let l = rich_layout(html, 100);
    let runs: Vec<(i64, i64)> = l
        .ops
        .iter()
        .filter_map(|o| match o {
            PaintOp::Run { x, baseline, .. } => Some((*x, *baseline)),
            _ => None,
        })
        .collect();
    assert_eq!(runs.len(), 3);
    assert!(runs.iter().all(|(x, _)| *x == 0));
    assert!(runs[0].1 < runs[1].1 && runs[1].1 < runs[2].1);
    assert_eq!(
        l.extent.0, 100,
        "the block fills the 100px viewport; words are 80px"
    );
    // Wide enough for everything on one line.
    assert_eq!(
        rich_layout(html, 400)
            .ops
            .iter()
            .filter(|o| matches!(o, PaintOp::Run { .. }))
            .count(),
        3
    );
}

#[test]
fn content_size_floors_at_the_viewport_and_counts_trailing_margins() {
    let l = rich_layout("<html><body style=\"margin:0\"><div style=\"height:700px;margin-bottom:50px\"></div></body></html>", 400);
    assert_eq!(l.content_size(400, 600), (400, 750));
    let short = rich_layout("<html><body></body></html>", 400);
    assert_eq!(short.content_size(400, 600), (400, 600));
    // Overflow clipped away does not extend the document; unclipped overflow does.
    let wide = "<div style=\"width:900px;height:10px\"></div>";
    let open = rich_layout(
        &format!("<html><body style=\"margin:0\">{wide}</body></html>"),
        400,
    );
    assert_eq!(open.content_size(400, 600).0, 900);
    let clipped = rich_layout(&format!("<html><body style=\"margin:0\"><div style=\"overflow:hidden;width:400px\">{wide}</div></body></html>"), 400);
    assert_eq!(clipped.content_size(400, 600).0, 400);
}

#[test]
fn rich_mode_emits_the_new_ops_and_legacy_never_does() {
    let html = "<html><body><div style=\"background:linear-gradient(red,blue);box-shadow:0 1px 2px #000;opacity:.5;overflow:hidden;border:1px solid red\">x</div></body></html>";
    let l = rich_layout(html, 200);
    let has = |f: fn(&PaintOp) -> bool| l.ops.iter().any(f);
    assert!(has(|o| matches!(o, PaintOp::Gradient { .. })));
    assert!(has(|o| matches!(o, PaintOp::Shadow { .. })));
    assert!(
        has(|o| matches!(o, PaintOp::PushOpacity { .. }))
            && has(|o| matches!(o, PaintOp::PopOpacity))
    );
    assert!(
        has(|o| matches!(o, PaintOp::PushClip { .. })) && has(|o| matches!(o, PaintOp::PopClip))
    );
    assert!(has(|o| matches!(o, PaintOp::Border { .. })));
    // Negative control: the legacy path ignores all of them.
    let legacy = ops_for(html, 200);
    assert!(legacy.iter().all(|o| matches!(
        o,
        PaintOp::Text { .. } | PaintOp::FillRect { .. } | PaintOp::StrokeRect { .. }
    )));
    // Push/Pop groups are balanced.
    let (mut clip, mut op) = (0i32, 0i32);
    for o in &l.ops {
        match o {
            PaintOp::PushClip { .. } => clip += 1,
            PaintOp::PopClip => clip -= 1,
            PaintOp::PushOpacity { .. } => op += 1,
            PaintOp::PopOpacity => op -= 1,
            _ => {}
        }
        assert!(clip >= 0 && op >= 0);
    }
    assert_eq!((clip, op), (0, 0));
}

#[test]
fn border_none_means_no_border_in_both_modes() {
    // `border: none` used to parse as a 1px border (the width token `none` failed to parse and
    // fell back to 1).
    let html = "<html><body><div id=\"d\" style=\"border:none;width:50px;height:10px\"></div></body></html>";
    let doc = build_dom_tree(html, "http://t/");
    let (_, rects) = layout_page_with_geometry(&doc, 400, 300);
    let d = doc.get_elements_by_tag_name("div")[0];
    let r = rects.iter().find(|r| r.el_idx == d).unwrap();
    assert_eq!((r.w, r.h), (50, 10));
    let one = html.replace("border:none", "border:1px solid #000");
    let doc = build_dom_tree(&one, "http://t/");
    let (_, rects) = layout_page_with_geometry(&doc, 400, 300);
    let d = doc.get_elements_by_tag_name("div")[0];
    let r = rects.iter().find(|r| r.el_idx == d).unwrap();
    assert_eq!(
        (r.w, r.h),
        (52, 12),
        "control: a real border adds 2px each way"
    );
}

#[test]
fn keyframes_scan_picks_first_and_last_frames() {
    let m = cx::parse_keyframes(
        "@keyframes a { 0% {opacity:0} 50%{opacity:.3} 100% {opacity:1;color:red} } @keyframes b{to{width:5px}from{width:1px}} .x{color:blue}",
    );
    assert_eq!(m["a"].0, vec![("opacity".to_string(), "0".to_string())]);
    assert_eq!(m["a"].1.len(), 2);
    assert_eq!(m["b"].0, vec![("width".to_string(), "1px".to_string())]);
    assert_eq!(m["b"].1, vec![("width".to_string(), "5px".to_string())]);
    assert!(cx::parse_keyframes("@keyframes broken { from {").is_empty());
}

// ── !important ordering (author !important beats a normal inline declaration) ───────────

fn p_ink(html: &str) -> Option<Ink> {
    ink_of(&ops_for(html, 400), "x")
}

#[test]
fn author_important_beats_a_normal_inline_declaration() {
    let red = Some(Ink::Custom(Color(255, 0, 0)));
    let blue = Some(Ink::Custom(Color(0, 0, 255)));
    let page = |sheet: &str, style: &str| {
        format!("<html><body><style>{sheet}</style><p style=\"{style}\">x</p></body></html>")
    };
    assert_eq!(p_ink(&page("p{color:red !important}", "color:blue")), red);
    // Negative control: without `!important` the inline declaration wins as before.
    assert_eq!(p_ink(&page("p{color:red}", "color:blue")), blue);
    // Inline `!important` beats author `!important`.
    assert_eq!(
        p_ink(&page("p{color:red !important}", "color:blue !important")),
        blue
    );
    // Importance is per declaration, case-insensitive, and a later normal rule cannot undo it.
    assert_eq!(
        p_ink(&page("p{color:red!IMPORTANT} p{color:green}", "color:blue")),
        red
    );
    // A different property is unaffected.
    assert_eq!(
        p_ink(&page("p{background:red !important}", "color:blue")),
        blue
    );
}

#[test]
fn resolve_style_orders_importance_for_sheets_from_layout_collect_stylesheet() {
    let html = "<html><body><style>p{color:red !important}</style><p style=\"color:blue\">x</p></body></html>";
    let doc = build_dom_tree(html, "http://t/");
    let p = doc.get_elements_by_tag_name("p")[0];
    let marked = collect_stylesheet(&doc);
    assert_eq!(
        resolve_style(&doc, p, &marked).text_color,
        Some(Color(255, 0, 0))
    );
    // A sheet from `css::collect_stylesheet` has lost the importance; inline still wins there
    // (documented limitation; the layout itself always uses the marked sheet).
    let plain = crate::css::collect_stylesheet(&doc);
    assert_eq!(
        resolve_style(&doc, p, &plain).text_color,
        Some(Color(0, 0, 255))
    );
}

#[test]
fn style_and_script_close_tags_do_not_pop_their_parent() {
    // Regression: `</style>` / `</script>` used to pop `<head>` off the builder's stack, which
    // re-rooted the document at `<body>` and orphaned the stylesheet.
    for head in [
        "<style>p{color:red}</style>",
        "<script>var a=1;</script>",
        "<style>p{}</style><script>1</script><style>q{}</style>",
    ] {
        let html = format!("<html><head>{head}<title>t</title></head><body><p>x</p></body></html>");
        let doc = build_dom_tree(&html, "http://t/");
        let root = doc.document_element.expect("root");
        assert_eq!(doc.elements[root].tag_name, "html", "head = {head}");
        let body = doc.get_elements_by_tag_name("body")[0];
        let head_idx = doc.get_elements_by_tag_name("head")[0];
        assert!(doc.elements[head_idx]
            .node
            .children
            .iter()
            .any(|c| matches!(c, ChildRef::Element(_))));
        assert!(doc.elements[root]
            .node
            .children
            .contains(&ChildRef::Element(body)));
    }
}

/// The text and baseline of each run `html` paints, in the order the layout emits them, from the
/// real rich layout with the bundled faces (the path `render_page` takes), in a `w` px viewport.
/// Runs must not overlap and must advance left to right.
pub(crate) fn drawn_runs_at(html: &str, w: i64) -> Vec<(String, i64)> {
    let book = crate::render::FontBook::bundled().expect("bundled fonts");
    let doc = build_dom_tree(html, "http://t/");
    let env = RichEnv {
        text: book,
        images: &NoImageSizes,
        animation: AnimationMode::Settled,
        scrollbar_w: 0,
        caret: false,
    };
    let layout = layout_with(
        &doc,
        &LayoutOptions {
            viewport_w: w,
            viewport_h: 600,
            rich: Some(&env),
            extra_sheet: None,
        },
    );
    let runs: Vec<(i64, i64, i64, String)> = layout
        .ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::Run {
                x, w, baseline, s, ..
            } => Some((*x, *w, *baseline, s.clone())),
            _ => None,
        })
        .collect();
    // Runs on one line never overlap and advance left to right; runs on different lines are
    // stacked, so they are not compared.
    for pair in runs.windows(2).filter(|p| p[0].2 == p[1].2) {
        assert!(
            pair[0].0 + pair[0].1 <= pair[1].0,
            "runs overlap or run backwards: {pair:?}"
        );
    }
    runs.into_iter().map(|(_, _, b, s)| (s, b)).collect()
}
// ─────────────────────────────────────────────────────────────────────────────
// Flexbox (rich mode): see `flex.rs`
// ─────────────────────────────────────────────────────────────────────────────

/// Border boxes of every element of `html`, laid out in rich mode at 800x600.
fn rich_rects(html: &str) -> Vec<ElementRect> {
    let doc = build_dom_tree(html, "http://test/");
    let book = crate::render::FontBook::bundled().expect("bundled fonts");
    let env = RichEnv {
        text: book,
        images: &NoImageSizes,
        animation: AnimationMode::default(),
        scrollbar_w: 0,
        caret: false,
    };
    layout_with(
        &doc,
        &LayoutOptions {
            viewport_w: 800,
            viewport_h: 600,
            rich: Some(&env),
            extra_sheet: None,
        },
    )
    .rects
}

/// `(x, y, w, h)` of the `n`th element of `tag` in document order.
fn rich_box(rects: &[ElementRect], doc_html: &str, tag: &str, n: usize) -> (i64, i64, i64, i64) {
    let doc = build_dom_tree(doc_html, "http://test/");
    let idx = doc.get_elements_by_tag_name(tag)[n];
    let r = rects
        .iter()
        .find(|r| r.el_idx == idx)
        .unwrap_or_else(|| panic!("no rect for <{tag}> #{n}"));
    (r.x, r.y, r.w, r.h)
}

#[test]
fn flex_justify_center_offsets_the_items_by_the_free_space() {
    // Container at x = 8 (body margin), 300px wide, items 60px and 80px: 160px free, 80px each side.
    let html = r#"<html><body><div style="display:flex;justify-content:center;width:300px"><div style="width:60px;height:20px"></div><div style="width:80px;height:20px"></div></div></body></html>"#;
    let rects = rich_rects(html);
    let a = rich_box(&rects, html, "div", 1);
    let b = rich_box(&rects, html, "div", 2);
    assert_eq!((a.0, a.2), (88, 60), "first item {a:?}");
    assert_eq!((b.0, b.2), (148, 80), "second item {b:?}");
}

#[test]
fn flex_grow_shares_the_free_space_in_proportion_to_the_factors() {
    let html = r#"<html><body><div style="display:flex;width:300px"><div style="flex:1;height:20px"></div><div style="flex:2;height:20px"></div></div></body></html>"#;
    let rects = rich_rects(html);
    assert_eq!(rich_box(&rects, html, "div", 1).2, 100);
    assert_eq!(rich_box(&rects, html, "div", 2).2, 200);
}

#[test]
fn flex_shrink_scales_equal_bases_down_to_the_container() {
    let html = r#"<html><body><div style="display:flex;width:300px"><div style="width:200px;height:20px"></div><div style="width:200px;height:20px"></div></div></body></html>"#;
    let rects = rich_rects(html);
    assert_eq!(rich_box(&rects, html, "div", 1).2, 150);
    assert_eq!(rich_box(&rects, html, "div", 2).2, 150);
}

#[test]
fn flex_wrap_breaks_items_into_lines_and_stacks_the_lines() {
    // 250px holds two 100px items per line: two lines, the second 20px lower.
    let html = r#"<html><body><div style="display:flex;flex-wrap:wrap;width:250px"><div style="width:100px;height:20px"></div><div style="width:100px;height:20px"></div><div style="width:100px;height:20px"></div><div style="width:100px;height:20px"></div></div></body></html>"#;
    let rects = rich_rects(html);
    let third = rich_box(&rects, html, "div", 3);
    let fourth = rich_box(&rects, html, "div", 4);
    assert_eq!((third.0, third.1), (8, 28), "third item starts line two");
    assert_eq!(
        (fourth.0, fourth.1),
        (108, 28),
        "fourth item follows it on line two"
    );
}

#[test]
fn flex_frozen_items_count_at_their_target_in_the_free_space() {
    // The frozen item (min-width 100px, flex-grow 0) counts at 100px, leaving 100px of free space;
    // the factor sum 0.5 takes half of it (CSS Flexbox 9.7 step 4 and 5b): 50px.
    let html = r#"<html><body><div style="display:flex;width:200px"><div style="flex:0.5 0 0px"></div><div style="flex:0 0 0px;min-width:100px"></div></div></body></html>"#;
    let rects = rich_rects(html);
    assert_eq!(rich_box(&rects, html, "div", 1).2, 50);
}

#[test]
fn flex_automatic_minimum_never_exceeds_a_definite_max_width() {
    // CSS Flexbox 4.5: the content-based minimum is clamped by the definite maximum (50px).
    let html = r#"<html><body><div style="display:flex;width:300px"><div style="max-width:50px">Supercalifragilisticexpialidocious</div></div></body></html>"#;
    let rects = rich_rects(html);
    assert_eq!(rich_box(&rects, html, "div", 1).2, 50);
}

#[test]
fn flex_scroll_container_has_a_zero_automatic_minimum() {
    // An overflow:hidden item is a scroll container: its automatic minimum is zero, so the
    // 100px line holds it at 100px instead of its 215px word.
    let html = r#"<html><body><div style="display:flex;width:100px"><div style="overflow:hidden;flex:0 1 300px">Supercalifragilisticexpialidocious</div></div></body></html>"#;
    let rects = rich_rects(html);
    assert_eq!(rich_box(&rects, html, "div", 1).2, 100);
}

#[test]
fn flex_painted_widths_tile_the_line_when_shares_are_rounded() {
    // Six flex:1 items in 100px: unit-exact shares 1067,1066,1067,1067,1066,1067 snap to pixel
    // edges 0,17,33,50,67,83,100, so the widths are 17,16,17,17,16,17 with no gap or overlap.
    let items: String = (0..6).map(|_| r#"<div style="flex:1"></div>"#).collect();
    let html =
        format!(r#"<html><body><div style="display:flex;width:100px">{items}</div></body></html>"#);
    let rects = rich_rects(&html);
    let widths: Vec<i64> = (1..=6)
        .map(|k| rich_box(&rects, &html, "div", k).2)
        .collect();
    assert_eq!(widths, vec![17, 16, 17, 17, 16, 17]);
    let xs: Vec<i64> = (1..=6)
        .map(|k| rich_box(&rects, &html, "div", k).0)
        .collect();
    assert_eq!(xs, vec![8, 25, 41, 58, 75, 91]);
}

#[test]
fn flex_three_equal_items_in_100px_leave_no_gap_at_the_second_edge() {
    // Unit-exact shares 2133,2134,2133 snap to edges 0,33,67,100: widths 33,34,33 that tile the
    // line (the D4 case with three items; the old per-item rounding left a 1px gap at x = 66).
    let items: String = (0..3).map(|_| r#"<div style="flex:1"></div>"#).collect();
    let html =
        format!(r#"<html><body><div style="display:flex;width:100px">{items}</div></body></html>"#);
    let rects = rich_rects(&html);
    let widths: Vec<i64> = (1..=3)
        .map(|k| rich_box(&rects, &html, "div", k).2)
        .collect();
    assert_eq!(widths, vec![33, 34, 33]);
    let xs: Vec<i64> = (1..=3)
        .map(|k| rich_box(&rects, &html, "div", k).0)
        .collect();
    assert_eq!(xs, vec![8, 41, 75]);
}

#[test]
fn flex_shrink_splits_the_overflow_by_base_size_without_residue() {
    // 200px and 100px bases shrink into 100px in ratio 2:1 (CSS Flexbox 9.7 step 5b), so the
    // exact sizes are 66.67px and 33.33px, that is 4267 and 2133 units (`flex_examples`). The
    // snapped edges 0,67,100 give widths 67 and 33.
    let html = r#"<html><body><div style="display:flex;width:100px"><div style="width:200px;height:20px"></div><div style="width:100px;height:20px"></div></div></body></html>"#;
    let rects = rich_rects(html);
    assert_eq!(rich_box(&rects, html, "div", 1).2, 67);
    assert_eq!(rich_box(&rects, html, "div", 2).2, 33);
}

#[test]
fn flex_extreme_margins_saturate_without_overflow_or_lost_sign() {
    // A margin beyond 2^25px saturates to that bound, as Chromium's LayoutUnit does. The
    // negative margin still enters the free space: the 200px line holds a 2^25px room, so the
    // item's border box is 2^25 + 200 px wide and starts 2^25 px left of the container.
    let html = r#"<html><body><div style="display:flex;width:200px"><div style="flex:1;height:20px;margin-left:-1e30px"></div></div></body></html>"#;
    let rects = rich_rects(html);
    let item = rich_box(&rects, html, "div", 1);
    assert_eq!(item.0, 8 - (1 << 25), "negative margin kept at the bound");
    assert_eq!(item.2, (1 << 25) + 200, "outer size is the 200px line");
    // A huge positive margin cannot overflow either; the item shrinks to its min size.
    let html2 = r#"<html><body><div style="display:flex;width:200px"><div style="flex:1;height:20px;margin-left:1e30px"></div></div></body></html>"#;
    let rects2 = rich_rects(html2);
    assert_eq!(rich_box(&rects2, html2, "div", 1).2, 0);
}

#[test]
fn flex_huge_gap_saturates_and_leaves_the_line_unflexed() {
    // Three items with a 1e8px column gap: the gap saturates at u32::MAX units (67108864px), so
    // the fixed space exceeds the kernels' domain and the items keep their hypothetical sizes
    // (0px), while the placement still applies the saturated gap.
    let html = r#"<html><body><div style="display:flex;width:200px;column-gap:100000000px"><div style="flex:1;height:20px"></div><div style="flex:1;height:20px"></div><div style="flex:1;height:20px"></div></div></body></html>"#;
    let rects = rich_rects(html);
    assert_eq!(rich_box(&rects, html, "div", 1).2, 0);
    assert_eq!(rich_box(&rects, html, "div", 2).0, 8 + 67_108_864);
}

#[test]
fn flex_negative_margin_adds_to_the_free_space() {
    // margin-left:-20px: the item's outer size is 200px, so its border box is 220px wide and
    // ends at the container's right edge (the container starts at x = 8).
    let html = r#"<html><body><div style="display:flex;width:200px"><div style="flex:1;margin-left:-20px"></div></div></body></html>"#;
    let rects = rich_rects(html);
    let item = rich_box(&rects, html, "div", 1);
    assert_eq!((item.0, item.2), (-12, 220));
}

#[test]
fn flex_factors_outside_the_css_number_grammar_are_ignored() {
    // A negative grow is invalid: the earlier 2 stands, so the items split 2:1 (133px, 67px).
    let html = r#"<html><body><div style="display:flex;width:200px"><div style="flex-grow:2;flex-grow:-1"></div><div style="flex:1"></div></div></body></html>"#;
    let rects = rich_rects(html);
    assert_eq!(rich_box(&rects, html, "div", 1).2, 133);
    assert_eq!(rich_box(&rects, html, "div", 2).2, 67);
    // `inf` is not a CSS number: grow keeps its default 0, so the item stays at its min (10px).
    let html2 = r#"<html><body><div style="display:flex;width:200px"><div style="flex-grow:inf;min-width:10px"></div><div style="flex:1"></div></div></body></html>"#;
    let rects2 = rich_rects(html2);
    assert_eq!(rich_box(&rects2, html2, "div", 1).2, 10);
    assert_eq!(rich_box(&rects2, html2, "div", 2).2, 190);
}

#[test]
fn flex_shorthand_and_keywords_parse_to_the_spec_defaults() {
    let ctx = LenCtx {
        em: 16.0,
        rem: 16.0,
        vw: 800.0,
        vh: 600.0,
        pct_base: Some(300.0),
    };
    let parse = |decls: &[(&str, &str)]| {
        let mut fl = flex::FlexStyle::default();
        for (p, v) in decls {
            flex::apply_flex(&mut fl, p, v, &ctx);
        }
        fl
    };
    let one = parse(&[("flex", "2")]);
    assert_eq!((one.grow, one.shrink), (2.0, 1.0));
    assert_eq!(one.basis, flex::Basis::Len(flex::FlexLen::Pct(0.0)));
    let none = parse(&[("flex", "none")]);
    assert_eq!(
        (none.grow, none.shrink, none.basis),
        (0.0, 0.0, flex::Basis::Auto)
    );
    let basis = parse(&[("flex", "100px")]);
    assert_eq!((basis.grow, basis.shrink), (1.0, 1.0));
    assert_eq!(basis.basis, flex::Basis::Len(flex::FlexLen::Px(100.0)));
    let col = parse(&[("flex-flow", "column wrap")]);
    assert!(!col.row && col.wrap == flex::Wrap::Yes);
}

// ─────────────────────────────────────────────────────────────────────────────
// Text: white space and line breaking (UAX #14, CSS Text 3), see `inline.rs` and `bidi.rs`
// ─────────────────────────────────────────────────────────────────────────────

/// Every run of `html` drawn in rich mode at viewport width `w`, in paint order: its left edge,
/// its baseline and its text.
fn text_runs(html: &str, w: i64) -> Vec<(i64, i64, String)> {
    run_geometry(html, w)
        .into_iter()
        .map(|(x, _, b, s)| (x, b, s))
        .collect()
}

/// Every run of `html` drawn in rich mode at viewport width `w`, in paint order: its left edge,
/// its advance, its baseline and its text.
fn run_geometry(html: &str, w: i64) -> Vec<(i64, i64, i64, String)> {
    let book = crate::render::FontBook::bundled().expect("bundled fonts");
    let doc = build_dom_tree(html, "http://t/");
    let env = RichEnv {
        text: book,
        images: &NoImageSizes,
        animation: AnimationMode::Settled,
        scrollbar_w: 0,
        caret: false,
    };
    let layout = layout_with(
        &doc,
        &LayoutOptions {
            viewport_w: w,
            viewport_h: 600,
            rich: Some(&env),
            extra_sheet: None,
        },
    );
    layout
        .ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::Run {
                x, w, baseline, s, ..
            } => Some((*x, *w, *baseline, s.clone())),
            _ => None,
        })
        .collect()
}

/// The baseline of the run whose text is `word`, which must be drawn once.
fn baseline_of(runs: &[(i64, i64, String)], word: &str) -> i64 {
    let hits: Vec<i64> = runs.iter().filter(|r| r.2 == word).map(|r| r.1).collect();
    assert_eq!(
        hits.len(),
        1,
        "`{word}` drawn {} times in {runs:?}",
        hits.len()
    );
    hits[0]
}

/// The left edge of the run whose text is `word`, which must be drawn once.
fn left_of(runs: &[(i64, i64, String)], word: &str) -> i64 {
    let hits: Vec<i64> = runs.iter().filter(|r| r.2 == word).map(|r| r.0).collect();
    assert_eq!(
        hits.len(),
        1,
        "`{word}` drawn {} times in {runs:?}",
        hits.len()
    );
    hits[0]
}

/// A no-break space is not white space: `10&nbsp;km` is one word at any width, so it is never
/// split across lines and its no-break space is kept (CSS Text 3 section 4, UAX #14 GL).
#[test]
fn no_break_space_stays_inside_its_word_at_any_width() {
    let runs = text_runs("<p>10&nbsp;km</p>", 1);
    let texts: Vec<&str> = runs.iter().map(|r| r.2.as_str()).collect();
    assert_eq!(texts, ["10\u{a0}km"]);
}

/// A subscript has no opportunity against the text it is glued to (UAX #14 LB23, NU x AL): the
/// base and the trailing letter stay on one line at any width.
#[test]
fn glued_subscript_is_not_split_from_its_base() {
    let runs = text_runs("<p>H<sub>2</sub>O</p>", 1);
    assert_eq!(baseline_of(&runs, "H"), baseline_of(&runs, "O"));
}

/// A `nowrap` span inside a wrapping block keeps its words on one line: its own white space
/// governs the opportunities inside it, while the block still wraps before the span.
#[test]
fn nowrap_span_inside_a_wrapping_block_does_not_wrap() {
    let runs = text_runs(
        "<p>aa <span style=\"white-space:nowrap\">bb cc dd</span></p>",
        50,
    );
    let line = baseline_of(&runs, "bb");
    assert_eq!(line, baseline_of(&runs, "cc"));
    assert_eq!(line, baseline_of(&runs, "dd"));
    assert_ne!(
        baseline_of(&runs, "aa"),
        line,
        "the block wraps before the span"
    );
}

/// A `normal` span inside a `nowrap` block wraps: the value of the box holding the space governs
/// the opportunity after it.
#[test]
fn normal_span_inside_a_nowrap_block_still_wraps() {
    let runs = text_runs(
        "<p style=\"white-space:nowrap\">aa <span style=\"white-space:normal\">bb cc dd</span></p>",
        50,
    );
    assert_ne!(baseline_of(&runs, "bb"), baseline_of(&runs, "cc"));
}

/// `pre-line` collapses the spaces of a line and keeps its newline as a forced break.
#[test]
fn pre_line_collapses_spaces_and_keeps_newlines() {
    let runs = text_runs("<p style=\"white-space:pre-line\">a    b\nc</p>", 800);
    let texts: Vec<&str> = runs.iter().map(|r| r.2.as_str()).collect();
    assert_eq!(texts, ["a", "b", "c"]);
    assert_eq!(baseline_of(&runs, "a"), baseline_of(&runs, "b"));
    assert_ne!(baseline_of(&runs, "b"), baseline_of(&runs, "c"));
    let collapsed = text_runs("<p>a b</p>", 800);
    assert_eq!(
        left_of(&runs, "b") - left_of(&runs, "a"),
        left_of(&collapsed, "b") - left_of(&collapsed, "a")
    );
}

/// `pre-wrap` keeps every space, and a tab advances to the next multiple of eight space advances
/// from the line start (CSS Text 3 `tab-size`): the `b` of `a<tab>b` sits where the `b` of eight
/// spaces and `b` sits, whatever the width of `a`.
#[test]
fn pre_wrap_keeps_spaces_and_tabs_advance_to_tab_stops() {
    let spaced = text_runs("<p style=\"white-space:pre-wrap\">        b</p>", 800);
    let tabbed = text_runs("<p style=\"white-space:pre-wrap\">a\tb</p>", 800);
    assert_eq!(left_of(&tabbed, "b"), left_of(&spaced, "b"));
    let collapsed = text_runs("<p>a b</p>", 800);
    assert!(
        left_of(&spaced, "b") > left_of(&collapsed, "b"),
        "spaces are kept"
    );
}

/// `break-spaces` keeps its spaces as content, like `pre-wrap` does on a line that fits.
#[test]
fn break_spaces_keeps_its_spaces_like_pre_wrap() {
    let broken = text_runs("<p style=\"white-space:break-spaces\">a   b</p>", 800);
    let wrapped = text_runs("<p style=\"white-space:pre-wrap\">a   b</p>", 800);
    assert_eq!(left_of(&broken, "b"), left_of(&wrapped, "b"));
}

/// A zero or negative available width is zero, not one: each word with room for nothing goes on a
/// line of its own, and nothing panics.
#[test]
fn zero_width_block_breaks_every_word_onto_its_own_line() {
    let runs = text_runs("<p style=\"width:0px\">aa bb</p>", 800);
    assert_ne!(baseline_of(&runs, "aa"), baseline_of(&runs, "bb"));
}

/// A collapsible space that opens a line is removed, so it takes no room in the line it opens: a
/// word after a forced break starts flush left, and the first word of the next line still fits
/// beside its own space.
#[test]
fn leading_collapsible_space_after_a_forced_break_takes_no_room() {
    let after_break = text_runs("<p style=\"white-space:pre-line\">aa\n bb</p>", 800);
    let plain = text_runs("<p>bb</p>", 800);
    assert_eq!(left_of(&after_break, "bb"), left_of(&plain, "bb"));
}

/// `break-spaces` has an opportunity after every preserved space, so the spaces that do not fit
/// on the first line wrap, take room at the start of the second line, and `bbbb` follows them
/// there (CSS Text 3 section 3).
#[test]
fn break_spaces_wraps_the_spaces_that_do_not_fit() {
    let runs = text_runs(
        "<p style=\"white-space:break-spaces;margin:0\">aaaa        bbbb</p>",
        50,
    );
    assert_ne!(baseline_of(&runs, "aaaa"), baseline_of(&runs, "bbbb"));
    assert!(
        left_of(&runs, "bbbb") > 0,
        "the spaces that do not fit must be content on the second line: {runs:?}"
    );
}

/// `pre-wrap` spaces hang at the break, so `bbbb` starts the second line at its left edge.
#[test]
fn pre_wrap_hanging_spaces_leave_the_next_word_at_the_line_start() {
    let runs = text_runs(
        "<p style=\"white-space:pre-wrap;margin:0\">aaaa        bbbb</p>",
        50,
    );
    assert_ne!(baseline_of(&runs, "aaaa"), baseline_of(&runs, "bbbb"));
    assert_eq!(left_of(&runs, "bbbb"), left_of(&runs, "aaaa"));
}

/// The end-of-line spaces of `break-spaces` are content, not hanging spaces: they stay in the line,
/// so right-aligned text sits left of its edge, while `pre-wrap` hangs them and sits flush right.
#[test]
fn break_spaces_trailing_spaces_are_content_at_the_line_end() {
    let kept = text_runs(
        "<p style=\"white-space:break-spaces;text-align:right;margin:0\">a   </p>",
        300,
    );
    let hung = text_runs(
        "<p style=\"white-space:pre-wrap;text-align:right;margin:0\">a   </p>",
        300,
    );
    assert!(
        left_of(&kept, "a") < left_of(&hung, "a"),
        "kept {kept:?} hung {hung:?}"
    );
}

/// Two inline boxes with an opportunity between them, in a zero-width block, go on separate lines.
/// The available width is zero, not one: the 1px box fits nothing and breaks before itself.
#[test]
fn zero_width_block_breaks_before_a_box_that_fits_nothing() {
    let html = "<p style=\"width:0px\"><span style=\"display:inline-block;width:0px;height:1px\"></span><span style=\"display:inline-block;width:1px;height:1px\"></span></p>";
    let rects = rich_rects(html);
    let y_of = |el: usize| {
        rects
            .iter()
            .find(|r| r.el_idx == el)
            .map(|r| r.y)
            .expect("box")
    };
    // The paragraph is element 0 and the two boxes are elements 1 and 2 in document order.
    assert_ne!(y_of(1), y_of(2));
}

/// A negative available width is zero: the breaks are those of a zero-width line, and nothing
/// panics.
#[test]
fn negative_available_width_breaks_like_zero() {
    let atom = |w: i64| {
        InlineAtom::Replaced(ReplacedBox {
            w,
            h: 1,
            kind: ReplacedKind::Image,
            style: ReplacedStyle::default(),
            el_idx: None,
            rich: None,
            path: BoxChain::default(),
        })
    };
    let atoms = [atom(0), atom(1)];
    let zero = super::inline::soft_breaks(&atoms, 0);
    assert_eq!(super::inline::soft_breaks(&atoms, -5), zero);
    assert_eq!(zero, [false, true]);
}

/// Without white space in the source, a tag boundary is no word space: `foo<span>bar</span>` draws
/// `bar` flush against `foo`, as one word.
#[test]
fn tag_boundary_without_source_space_draws_no_space() {
    let runs = run_geometry("<p>foo<span>bar</span></p>", 800);
    let texts: Vec<&str> = runs.iter().map(|r| r.3.as_str()).collect();
    assert_eq!(texts, ["foo", "bar"]);
    let (foo, bar) = (&runs[0], &runs[1]);
    assert_eq!(bar.0, foo.0 + foo.1);
    assert_eq!(foo.2, bar.2);
}

/// The same glued words do not break apart at a narrow width: no opportunity lies between them.
#[test]
fn tag_boundary_without_source_space_never_breaks() {
    let runs = text_runs("<p>foo<span>bar</span></p>", 1);
    assert_eq!(baseline_of(&runs, "foo"), baseline_of(&runs, "bar"));
}

/// A source space at a tag boundary is a word space, and it breaks at a narrow width.
#[test]
fn tag_boundary_with_source_space_breaks_at_a_narrow_width() {
    let runs = text_runs("<p>a <span>b</span></p>", 1);
    assert_ne!(baseline_of(&runs, "a"), baseline_of(&runs, "b"));
}

/// A space between two tags is kept as a word space, even though the text node holding it is
/// only white space.
#[test]
fn space_between_two_tags_is_kept_at_a_narrow_width() {
    let runs = text_runs("<p><b>a</b> <i>b</i></p>", 1);
    assert_ne!(baseline_of(&runs, "a"), baseline_of(&runs, "b"));
}

/// The source space after a superscript is drawn: `x<sup>2</sup> y` keeps its word space, and
/// the superscript sits raised on its own baseline.
#[test]
fn source_space_after_a_superscript_is_drawn() {
    let runs = run_geometry("<p>x<sup>2</sup> y</p>", 800);
    let texts: Vec<&str> = runs.iter().map(|r| r.3.as_str()).collect();
    assert_eq!(texts, ["x", "2", "y"]);
    let (sup, y) = (&runs[1], &runs[2]);
    assert!(y.0 > sup.0 + sup.1, "the source space before `y` is drawn");
    assert_eq!(runs[0].2, y.2);
    assert_ne!(sup.2, y.2);
}

/// A button label collapses its white space the way text does: a no-break space stays inside the
/// label.
#[test]
fn button_label_keeps_its_no_break_space() {
    let ops = ops_for("<button>10&nbsp;km</button>", 800);
    let labels: Vec<String> = text_lines(&ops).into_iter().map(|t| t.2).collect();
    assert!(labels.contains(&"10\u{a0}km".to_string()), "{labels:?}");
}

/// The left edge of the run whose text is `word` in rich mode, which must be drawn once.
fn x_of(runs: &[(i64, i64, i64, String)], word: &str) -> i64 {
    let hits: Vec<i64> = runs.iter().filter(|r| r.3 == word).map(|r| r.0).collect();
    assert_eq!(
        hits.len(),
        1,
        "`{word}` drawn {} times in {runs:?}",
        hits.len()
    );
    hits[0]
}

/// A newline right after the start tag of `pre` is not content (HTML tree construction): the
/// block starts at the same baseline as one written on the start tag's line, and a second
/// newline is an empty line.
#[test]
fn pre_drops_a_newline_right_after_its_start_tag() {
    let with = text_runs("<pre>\nab</pre>", 800);
    let without = text_runs("<pre>ab</pre>", 800);
    assert_eq!(baseline_of(&with, "ab"), baseline_of(&without, "ab"));
    let second = text_runs("<pre>\n\nab</pre>", 800);
    assert!(baseline_of(&second, "ab") > baseline_of(&without, "ab"));
}

/// A newline between two inline boxes in `pre` is a segment break: the second box starts a new
/// line, and it is not the collapsed space it is under `normal`.
#[test]
fn pre_keeps_a_newline_between_tags_as_a_segment_break() {
    let runs = text_runs("<pre><span>a</span>\n<span>b</span></pre>", 800);
    assert_ne!(baseline_of(&runs, "a"), baseline_of(&runs, "b"));
}

/// Under `pre` and `pre-wrap` every space of the source between two tags is drawn, as it is inside
/// one text node: `<span>a</span>   <span>b</span>` spaces `b` like `a   b`.
#[test]
fn pre_and_pre_wrap_keep_every_space_between_tags() {
    for ws in ["pre", "pre-wrap"] {
        let tagged = run_geometry(
            &format!("<p style=\"white-space:{ws}\"><span>a</span>   <span>b</span></p>"),
            800,
        );
        let plain = run_geometry(&format!("<p style=\"white-space:{ws}\">a   b</p>"), 800);
        assert_eq!(
            x_of(&tagged, "b") - x_of(&tagged, "a"),
            x_of(&plain, "b") - x_of(&plain, "a"),
            "{ws}: {tagged:?} vs {plain:?}"
        );
    }
}

/// Under `normal` the whitespace-only text between two tags is one word space, however many
/// characters of white space the source holds, newlines included.
#[test]
fn normal_collapses_whitespace_between_tags_to_one_space() {
    let folded = run_geometry("<p><span>a</span>\n   <span>b</span></p>", 800);
    let single = run_geometry("<p><span>a</span> <span>b</span></p>", 800);
    assert_eq!(x_of(&folded, "b"), x_of(&single, "b"));
}

/// A tab in `pre` advances to the next multiple of eight space advances from the line start:
/// after `a` it lands where eight spaces do.
#[test]
fn pre_tab_advances_to_the_next_tab_stop() {
    let tab = run_geometry("<pre>a\tb</pre>", 800);
    let eight = run_geometry("<pre>        b</pre>", 800);
    assert_eq!(x_of(&tab, "b"), x_of(&eight, "b"));
}

/// The tab stops of a line count from the start of the line box, across text nodes: a tab after
/// `ab` and `c` in two boxes lands where the same tab does after `abc` in one text node.
#[test]
fn pre_tab_stop_counts_columns_across_text_nodes() {
    let split = run_geometry("<pre>ab<span>c\td</span></pre>", 800);
    let whole = run_geometry("<pre>abc\td</pre>", 800);
    assert_eq!(x_of(&split, "d"), x_of(&whole, "d"));
}

/// Legacy layout (no rich environment) keeps a no-break space inside its word at any width.
#[test]
fn legacy_no_break_space_stays_inside_its_word() {
    let ops = ops_for("<p>10&nbsp;km</p>", 1);
    let texts: Vec<String> = text_lines(&ops).into_iter().map(|t| t.2).collect();
    assert_eq!(texts, ["10\u{a0}km"]);
}

/// Legacy layout keeps a subscript on the line of its base: no break opportunity lies between a
/// number and a letter (UAX #14 LB23).
#[test]
fn legacy_glued_subscript_stays_on_its_line() {
    let ops = ops_for("<p>H<sub>2</sub>O</p>", 1);
    let lines = text_lines(&ops);
    let y_of = |word: &str| {
        lines
            .iter()
            .find(|t| t.2 == word)
            .map(|t| t.1)
            .unwrap_or_else(|| panic!("no `{word}` in {lines:?}"))
    };
    assert_eq!(y_of("H"), y_of("O"));
}

// ─────────────────────────────────────────────────────────────────────────────
// Shaping end to end: HTML through the rich layout and the painter (`shape.rs`, `paint.rs`)
// ─────────────────────────────────────────────────────────────────────────────

/// The paint ops of `html` laid out in rich mode with the bundled faces, the path `render_page`
/// takes, in a `w` px viewport.
fn shaping_ops(html: &str, w: i64) -> Vec<PaintOp> {
    let book = crate::render::FontBook::bundled().expect("bundled fonts");
    let doc = build_dom_tree(html, "http://t/");
    let env = RichEnv {
        text: book,
        images: &NoImageSizes,
        animation: AnimationMode::Settled,
        scrollbar_w: 0,
        caret: false,
    };
    layout_with(
        &doc,
        &LayoutOptions {
            viewport_w: w,
            viewport_h: 600,
            rich: Some(&env),
            extra_sheet: None,
        },
    )
    .ops
}

/// A CSS px value from 1/64 px, rounded as `measure_run` rounds a measured width.
fn px_round(v64: i64) -> i64 {
    (v64 as f32 / 64.0).round() as i64
}

#[test]
fn every_laid_out_run_is_as_wide_as_its_shaped_run_with_spacing_once_per_cluster() {
    // Sans "a" U+00AD "b" under nowrap (two clusters: the soft hyphen draws nothing), "e" + U+0301
    // (one cluster), right-to-left pairs, one of them reordered next to "e" + U+0301 (a
    // two-character run that is one cluster), the serif tone letters (one cluster by ccmp) and a
    // pointed Hebrew word (a non-Latin mark continues its base's cluster), all at 16px with 2px
    // letter-spacing.
    let html = "<html><body style=\"margin:0\"><p style=\"white-space:nowrap;font:16px sans-serif;letter-spacing:2px\">a&#xAD;b</p><p style=\"font:16px sans-serif;letter-spacing:2px\">e&#x301; &#x5D0;&#x5D1;</p><p style=\"font:16px sans-serif;letter-spacing:2px\">&#x5D0;&#x5D1;e&#x301;</p><p style=\"font:16px serif;letter-spacing:2px\">&#x2E5;&#x2E9;&#x2E9;</p><p style=\"font:16px sans-serif;letter-spacing:2px\">&#x5D0;&#x5B8;&#x5D1;</p></body></html>";
    let book = crate::render::FontBook::bundled().expect("bundled fonts");
    let runs: Vec<(i64, crate::render::fontbook::FaceId, i64, i64, String)> =
        shaping_ops(html, 400)
            .into_iter()
            .filter_map(|op| match op {
                PaintOp::Run {
                    w,
                    face,
                    px,
                    letter_spacing,
                    s,
                    ..
                } => Some((w, face, px, letter_spacing, s)),
                _ => None,
            })
            .collect();
    // Seven runs: the nowrap soft-hyphen word, "e" + U+0301 and a reversed Hebrew pair, then the
    // Hebrew pair before "e" + U+0301 (which splits into an owned Hebrew run and an owned
    // "e" + U+0301 run), the tone letters, and alef with qamats (U+05B8, a Hebrew point) before
    // bet.
    assert_eq!(runs.len(), 7, "every run is drawn once: {runs:?}");
    for (w, face, px, ls, s) in &runs {
        let shaped = book.shape_run(*face, (*px as u64) * 64, s, ls * 64);
        assert_eq!(
            *w,
            px_round(shaped.width),
            "the laid-out width of {s:?} is its shaped run's width"
        );
    }
    let sans = book.resolve("sans-serif", 400, false);
    let serif = book.resolve("serif", 400, false);
    let width = |face: crate::render::fontbook::FaceId, s: &str, ls64: i64| {
        book.shape_run(face, 16 * 64, s, ls64).width
    };
    let hyphen = runs
        .iter()
        .find(|r| r.4.starts_with('a'))
        .expect("the a&shy;b word is drawn");
    assert_eq!(hyphen.4, "a\u{AD}b", "one run keeps its soft hyphen");
    assert_eq!(
        hyphen.0,
        px_round(width(sans, "ab", 0) + 2 * 2 * 64),
        "two clusters, each with one 2px spacing, and no spacing for the soft hyphen"
    );
    let mark = runs
        .iter()
        .find(|r| r.4.starts_with('e'))
        .expect("the e + U+0301 word is drawn");
    assert_eq!(
        mark.0,
        px_round(width(sans, "e\u{301}", 0) + 2 * 64),
        "the base and its mark are one cluster: one 2px spacing"
    );
    let tone = runs
        .iter()
        .find(|r| r.4.starts_with('\u{2E5}'))
        .expect("the tone letters are drawn");
    assert_eq!(
        tone.0,
        px_round(width(serif, "\u{2E5}\u{2E9}\u{2E9}", 0) + 2 * 64),
        "the ccmp ligature is one cluster: one 2px spacing"
    );
    let pointed = runs
        .iter()
        .find(|r| r.4.contains('\u{5B8}'))
        .expect("the pointed Hebrew word is drawn");
    assert_eq!(
        pointed.0,
        px_round(width(sans, &pointed.4, 0) + 2 * 2 * 64),
        "alef with qamats, then bet: two clusters, two 2px spacings, none for the point"
    );
}

/// The rows and columns of `rgba` (a `w` px wide RGBA canvas) that hold any ink in rows `rows`.
fn ink_span(rgba: &[u8], w: usize, rows: std::ops::Range<usize>) -> Option<(i64, i64)> {
    let mut span: Option<(i64, i64)> = None;
    for y in rows {
        for x in 0..w {
            if rgba[(y * w + x) * 4 + 3] != 0 {
                let x = x as i64;
                span = Some(match span {
                    None => (x, x),
                    Some((a, b)) => (a.min(x), b.max(x)),
                });
            }
        }
    }
    span
}

#[test]
fn a_combining_mark_is_painted_over_its_base_from_html() {
    // Both pages put `e` on the same line box; the acute is the ink above the top of `e`.
    let page = |text: &str| {
        let html = format!(
            "<html><body style=\"margin:0\"><p style=\"margin:20px 0 0;font:24px sans-serif\">{text}</p></body></html>"
        );
        let ops = shaping_ops(&html, 200);
        crate::render::png_io::paint(&ops, 200, 80, crate::render::Rgba::TRANSPARENT)
    };
    let base_only = page("e");
    let marked = page("e&#x301;");
    let (base_lo, base_hi) = ink_span(&base_only, 200, 0..80).expect("e draws ink");
    let top = (0..80)
        .find(|&y| ink_span(&base_only, 200, y..y + 1).is_some())
        .expect("e has a top row");
    let (acute_lo, acute_hi) =
        ink_span(&marked, 200, 0..top).expect("the acute draws ink above the base");
    let base_mid = (base_lo + base_hi) as f64 / 2.0;
    let acute_mid = (acute_lo + acute_hi) as f64 / 2.0;
    assert!(
        (acute_mid - base_mid).abs() <= 2.0,
        "the acute is centred over its base: centre column {acute_mid} against {base_mid}"
    );
}

#[test]
fn the_tone_letter_ligature_is_one_glyph_in_the_painted_page() {
    // One 1111-unit glyph ends at about 13 px at 24px; three tone letters would reach 27 px.
    let html = "<html><body style=\"margin:0\"><p style=\"margin:0;font:24px serif\">&#x2E5;&#x2E9;&#x2E9;</p></body></html>";
    let book = crate::render::FontBook::bundled().expect("bundled fonts");
    let serif = book.resolve("serif", 400, false);
    let ops = shaping_ops(html, 200);
    let rgba = crate::render::png_io::paint(&ops, 200, 40, crate::render::Rgba::TRANSPARENT);
    let (lo, hi) = ink_span(&rgba, 200, 0..40).expect("the ligature draws ink");
    let end = book
        .shape_run(serif, 24 * 64, "\u{2E5}\u{2E9}\u{2E9}", 0)
        .width;
    assert!(lo >= 0, "ink starts at the origin: {lo}");
    assert!(
        hi < px_round(end) + 2,
        "ink stays inside the ligature's advance of {end} 1/64 px: {hi}"
    );
}
