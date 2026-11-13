//! `outline` and the focus ring: painted outside the border edge, never taking space, and shown on the element holding focus.

mod render_common;
use render_common::*;

fn index_of(html: &str, id: &str) -> usize {
    doc(html)
        .elements
        .iter()
        .position(|e| e.attr("id") == Some(id))
        .expect("element with that id")
}

fn red(p: [u8; 4]) -> bool {
    p[0] > 200 && p[1] < 60 && p[2] < 60
}

#[test]
fn an_outline_is_painted_outside_the_border_box_and_takes_no_space() {
    let html = page(
        r#"<div id="b" style="margin:20px;width:40px;height:40px;outline:4px solid #f00"></div><p id="after" style="margin:0">x</p>"#,
    );
    let img = shot(&html, &opts(200, 200));
    // the box is 20..60; the outline fills 16..20 on every side
    assert!(red(img.px(18, 40)), "left outline: {:?}", img.px(18, 40));
    assert!(red(img.px(40, 18)), "top outline");
    assert!(red(img.px(61, 40)), "right outline");
    assert!(!red(img.px(40, 40)), "the inside of the box is not painted");
    // the outline does not push the next block down: `p` starts right under the box's margin
    let with = shot(
        &page(
            r#"<div id="b" style="margin:20px;width:40px;height:40px"></div><p id="after" style="margin:0">x</p>"#,
        ),
        &opts(200, 200),
    );
    assert_eq!(
        with.px(2, 82),
        img.px(2, 82),
        "same layout without the outline"
    );
}

#[test]
fn outline_none_and_zero_paint_nothing() {
    for css in [
        "outline:none",
        "outline:0",
        "outline:3px none red",
        "outline-style:none",
    ] {
        let html = page(&format!(
            r#"<div style="margin:20px;width:40px;height:40px;outline:3px solid #f00;{css}"></div>"#
        ));
        let img = shot(&html, &opts(120, 120));
        assert!(!red(img.px(18, 40)), "{css}");
    }
}

#[test]
fn the_focused_element_gets_a_default_ring_unless_the_page_removes_it() {
    let body = r#"<button id="a" style="margin:20px;width:60px;height:30px">a</button><button id="n" style="margin:20px;width:60px;height:30px;outline:none">n</button>"#;
    let html = page(body);
    let plain = shot(&html, &opts(240, 120));
    let ring = |id: &str| {
        let mut o = opts(240, 120);
        o.focus = Some(index_of(&html, id));
        shot(&html, &o)
    };
    assert_ne!(
        plain.rgba,
        ring("a").rgba,
        "focus on a default button draws a ring"
    );
    assert_eq!(plain.rgba, ring("n").rgba, "outline:none removes it");
}

#[test]
fn focus_pseudo_classes_match_the_focused_element_only() {
    let html = page(
        r#"<style>#a:focus{background:#0f0}#b:focus-visible{background:#0f0}#w:focus-within{background:#00f}</style>
<div id="w" style="width:200px;height:50px"><button id="a" style="width:60px;height:30px;outline:none;margin:0">a</button><button id="b" style="width:60px;height:30px;outline:none;margin:0">b</button></div>"#,
    );
    let plain = shot(&html, &opts(240, 80));
    let mut o = opts(240, 80);
    o.focus = Some(index_of(&html, "a"));
    let focused = shot(&html, &o);
    assert_ne!(
        plain.rgba, focused.rgba,
        ":focus and :focus-within change the paint"
    );
    let green = |p: [u8; 4]| p[1] > 200 && p[0] < 60 && p[2] < 60;
    assert!(
        green(focused.px(10, 10)),
        "#a:focus applies: {:?}",
        focused.px(10, 10)
    );
    assert!(!green(focused.px(120, 10)), "#b stays unfocused");
}
