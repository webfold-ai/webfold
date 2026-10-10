//! Stabilisation switches (work item 4): caret, scrollbars, animations, sub-pixel handling.

mod render_common;
use render_common::*;
use webfold::layout::AnimationMode;
use webfold::render::{Stabilize, TextPositioning};

const FIELD: &str = "<input type=\"text\" value=\"ab\" autofocus style=\"width:80px\">";

fn with(s: Stabilize, w: u32, h: u32) -> webfold::render::RenderOptions {
    let mut o = opts(w, h);
    o.stabilize = s;
    o
}

#[test]
fn caret_is_hidden_by_default_and_drawn_on_request() {
    let html = page(FIELD);
    let hidden = shot(&html, &opts(120, 30));
    let shown = shot(
        &html,
        &with(
            Stabilize {
                hide_caret: false,
                ..Stabilize::default()
            },
            120,
            30,
        ),
    );
    // The only difference is one vertical 1px caret line right after the text.
    let diff: Vec<(usize, usize)> = (0..30)
        .flat_map(|y| (0..120).map(move |x| (x, y)))
        .filter(|&(x, y)| hidden.px(x, y) != shown.px(x, y))
        .collect();
    assert!(diff.len() >= 8, "caret has height, got {}", diff.len());
    assert!(
        diff.iter().all(|(x, _)| *x == diff[0].0),
        "caret is one column wide: {diff:?}"
    );
    // Control: a field without `autofocus` never has a caret, whatever the option says.
    let plain = page("<input type=\"text\" value=\"ab\" style=\"width:80px\">");
    assert_eq!(
        shot(&plain, &opts(120, 30)).rgba,
        shot(
            &plain,
            &with(
                Stabilize {
                    hide_caret: false,
                    ..Stabilize::default()
                },
                120,
                30
            )
        )
        .rgba
    );
}

#[test]
fn scrollbars_are_hidden_by_default_and_reserve_space_when_shown() {
    let html = "<html><body style=\"margin:0\"><div style=\"width:100%;height:300px;background:#f00\"></div></body></html>";
    let hidden = shot(html, &opts(100, 100));
    assert_eq!(
        hidden.px(95, 50),
        [255, 0, 0, 255],
        "content spans the full width"
    );
    let shown = shot(
        html,
        &with(
            Stabilize {
                hide_scrollbars: false,
                ..Stabilize::default()
            },
            100,
            100,
        ),
    );
    assert_eq!(
        shown.px(95, 50)[0],
        241,
        "track is painted in the right gutter"
    );
    assert_eq!(shown.px(50, 50), [255, 0, 0, 255]);
    assert_eq!(shown.px(80, 50), [255, 0, 0, 255]);
    // A right-aligned box ends where the bar starts (x = 85), not under it.
    let right = "<html><body style=\"margin:0\"><div style=\"width:10px;height:10px;margin-left:auto;background:#00f\"></div><div style=\"height:300px\"></div></body></html>";
    let hide_off = Stabilize {
        hide_scrollbars: false,
        ..Stabilize::default()
    };
    let s2 = shot(right, &with(hide_off, 100, 100));
    assert_eq!(
        s2.px(80, 5),
        [0, 0, 255, 255],
        "layout width shrank by the 15px bar"
    );
    assert_eq!(
        shot(right, &opts(100, 100)).px(95, 5),
        [0, 0, 255, 255],
        "no bar: box at the far edge"
    );
    // A page that fits has no scrollbar even when they are enabled (negative control).
    let fits = "<html><body style=\"margin:0\"><div style=\"width:100%;height:50px;background:#f00\"></div></body></html>";
    assert_eq!(
        shot(
            fits,
            &with(
                Stabilize {
                    hide_scrollbars: false,
                    ..Stabilize::default()
                },
                100,
                100
            )
        )
        .px(95, 20),
        [255, 0, 0, 255]
    );
    // A full-page capture is as tall as the content, so there is nothing to scroll.
    let mut o = with(
        Stabilize {
            hide_scrollbars: false,
            ..Stabilize::default()
        },
        100,
        100,
    );
    o.full_page = true;
    assert_eq!(shot(html, &o).px(95, 150), [255, 0, 0, 255]);
}

#[test]
fn overflow_scroll_boxes_draw_a_bar_only_when_scrollbars_are_enabled() {
    let html = page("<div style=\"overflow:scroll;width:60px;height:40px;background:#fff\"><div style=\"height:200px;background:#eee\"></div></div>");
    let hidden = shot(&html, &opts(80, 60));
    let shown = shot(
        &html,
        &with(
            Stabilize {
                hide_scrollbars: false,
                ..Stabilize::default()
            },
            80,
            60,
        ),
    );
    assert_ne!(hidden.rgba, shown.rgba);
    assert_eq!(
        shown.px(55, 30)[0],
        241,
        "track at the right edge of the box"
    );
    assert_ne!(hidden.px(55, 30)[0], 241);
    assert!(shown.px(55, 10)[0] < 241, "thumb");
}

const FADE: &str = "<html><head><style>body{margin:0}.f{width:20px;height:20px;background:#f00;%ANIM%}@keyframes fade{from{opacity:0}to{opacity:1}}</style></head><body><div class=\"f\"></div></body></html>";

fn anim(css: &str, mode: AnimationMode) -> [u8; 4] {
    let html = FADE.replace("%ANIM%", css);
    shot(
        &html,
        &with(
            Stabilize {
                animations: mode,
                ..Stabilize::default()
            },
            30,
            30,
        ),
    )
    .px(10, 10)
}

#[test]
fn animations_render_the_settled_end_state_or_the_first_frame() {
    let fwd = "animation:fade 2s forwards";
    assert_eq!(
        anim(fwd, AnimationMode::Settled),
        [255, 0, 0, 255],
        "fill-mode forwards keeps the last keyframe (opacity 1)"
    );
    assert_eq!(
        anim(fwd, AnimationMode::Initial),
        [255, 255, 255, 255],
        "t = 0 is the first keyframe (opacity 0)"
    );
    // Without a fill mode a finished animation reverts to the base style (opacity 1 here).
    assert_eq!(
        anim("animation:fade 2s", AnimationMode::Settled),
        [255, 0, 0, 255]
    );
    // Reverse keyframes tell the modes apart: base opacity .5, last keyframe 0.
    let rev = FADE
        .replace(
            "from{opacity:0}to{opacity:1}",
            "from{opacity:1}to{opacity:0}",
        )
        .replace("%ANIM%", "opacity:.5;animation:fade 1s forwards");
    let settled = shot(&rev, &with(Stabilize::default(), 30, 30)).px(10, 10);
    assert_eq!(
        settled,
        [255, 255, 255, 255],
        "settled = last keyframe (opacity 0)"
    );
    let base = shot(
        &rev.replace("forwards", "backwards"),
        &with(Stabilize::default(), 30, 30),
    )
    .px(10, 10);
    assert!(
        base[1].abs_diff(127) <= 1,
        "no forwards fill: base style opacity .5, got {base:?}"
    );
    // Infinite animations settle to the base style.
    let inf = FADE.replace("%ANIM%", "opacity:.5;animation:fade 1s infinite forwards");
    let p = shot(&inf, &with(Stabilize::default(), 30, 30)).px(10, 10);
    assert!(p[1].abs_diff(127) <= 1);
    // Transitions are never run.
    let tr = FADE.replace("%ANIM%", "transition:opacity 5s;opacity:1");
    assert_eq!(
        shot(&tr, &with(Stabilize::default(), 30, 30)).px(10, 10),
        [255, 0, 0, 255]
    );
}

#[test]
fn fractional_css_lengths_are_normalised_to_whole_pixels() {
    let at = |m: &str| {
        shot(
            &page(&format!(
                "<div style=\"margin-left:{m};width:10px;height:10px;background:#000\"></div>"
            )),
            &opts(40, 12),
        )
        .rgba
    };
    assert_eq!(at("10.4px"), at("10px"), "rounds down");
    assert_eq!(at("10.6px"), at("11px"), "rounds up");
    assert_ne!(at("10px"), at("11px"));
}

#[test]
fn text_positioning_modes_are_each_deterministic_and_distinct() {
    let html = page("<p style=\"margin:2px;font:17px Arial;letter-spacing:0\">Fractional advances accumulate across this sentence</p>");
    let run = |p: TextPositioning| {
        sha256_hex(
            &render(
                &html,
                &with(
                    Stabilize {
                        text_positioning: p,
                        ..Stabilize::default()
                    },
                    480,
                    30,
                ),
            )
            .bytes,
        )
    };
    assert_eq!(
        run(TextPositioning::WholePixel),
        run(TextPositioning::WholePixel)
    );
    assert_eq!(run(TextPositioning::Quarter), run(TextPositioning::Quarter));
    assert_ne!(
        run(TextPositioning::WholePixel),
        run(TextPositioning::Quarter)
    );
}

#[test]
fn defaults_are_the_stable_choices() {
    let s = Stabilize::default();
    assert!(s.hide_caret && s.hide_scrollbars);
    assert_eq!(s.animations, AnimationMode::Settled);
}
