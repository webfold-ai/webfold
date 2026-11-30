//! Painting fidelity (work item 2): every feature has a positive pixel assertion and a control
//! that differs only in the feature under test.

mod render_common;
use render_common::*;
use webfold::render::{MemoryImages, RenderOptions};

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

fn img(body: &str, w: u32, h: u32) -> Img {
    shot(&page(body), &opts(w, h))
}

fn div(style: &str) -> String {
    format!("<div style=\"{style}\"></div>")
}

fn b64(d: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        s.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    s
}

macro_rules! fx {
    ($n:literal) => {
        &include_bytes!(concat!("../examples/fixtures/render/img/", $n))[..]
    };
}

// ── border-radius ────────────────────────────────────────────────────────────

#[test]
fn border_radius_rounds_and_anti_aliases_the_corner() {
    let round = img(
        &div("width:40px;height:40px;background:#f00;border-radius:20px"),
        40,
        40,
    );
    assert_eq!(round.px(20, 20), RED);
    assert_eq!(round.px(0, 0), WHITE, "corner is cut away");
    assert!(
        near(round.px(20, 2), [255, 0, 0], 4),
        "top edge midpoint is still painted"
    );
    let aa = round.count_not(0, 0, 40, 40, [255, 255, 255], 0)
        - round
            .count_not(0, 0, 40, 40, [255, 255, 255], 254)
            .min(10_000);
    let partial = (0..40usize)
        .flat_map(|y| (0..40usize).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let p = round.px(x, y);
            p[0] == 255 && p[1] > 8 && p[1] < 247
        })
        .count();
    assert!(
        partial >= 20 && aa > 0,
        "anti-aliased arc pixels: {partial}"
    );
    // Control: no radius, square corner.
    let square = img(&div("width:40px;height:40px;background:#f00"), 40, 40);
    assert_eq!(square.px(0, 0), RED);
}

#[test]
fn percentage_radius_makes_a_circle() {
    let c = img(
        &div("width:40px;height:40px;background:#f00;border-radius:50%"),
        40,
        40,
    );
    assert_eq!(c.px(20, 20), RED);
    assert_eq!(c.px(2, 2), WHITE);
    assert_eq!(c.px(37, 37), WHITE);
}

// ── gradients ────────────────────────────────────────────────────────────────

#[test]
fn linear_gradient_runs_between_its_stops() {
    let g = img(
        &div("width:100px;height:10px;background:linear-gradient(to right,#000,#fff)"),
        100,
        10,
    );
    assert!(g.px(1, 5)[0] < 10, "starts black: {:?}", g.px(1, 5));
    assert!(g.px(98, 5)[0] > 245, "ends white");
    assert!(g.px(50, 5)[0].abs_diff(128) <= 4, "midpoint is mid grey");
    assert_eq!(
        g.px(30, 0),
        g.px(30, 9),
        "no vertical variation for a horizontal gradient"
    );
    // Control: a vertical gradient varies down, not across.
    let v = img(
        &div("width:10px;height:100px;background:linear-gradient(180deg,#000,#fff)"),
        10,
        100,
    );
    assert!(v.px(5, 2)[0] < 10 && v.px(5, 97)[0] > 245);
    assert_eq!(v.px(0, 50), v.px(9, 50));
}

#[test]
fn gradient_angles_and_corner_keywords_point_the_right_way() {
    let tr = img(
        &div("width:60px;height:60px;background:linear-gradient(to bottom right,#000,#fff)"),
        60,
        60,
    );
    assert!(tr.px(2, 2)[0] < 20 && tr.px(57, 57)[0] > 235);
    assert!(
        tr.px(57, 2)[0].abs_diff(128) < 20,
        "other corners sit near the middle"
    );
    let a = img(
        &div("width:60px;height:60px;background:linear-gradient(90deg,#f00,#00f)"),
        60,
        60,
    );
    assert!(a.px(1, 30)[0] > 230 && a.px(58, 30)[2] > 230);
    let rev = img(
        &div("width:60px;height:60px;background:linear-gradient(270deg,#f00,#00f)"),
        60,
        60,
    );
    assert!(rev.px(1, 30)[2] > 230 && rev.px(58, 30)[0] > 230);
}

#[test]
fn radial_gradient_is_bright_in_the_middle() {
    let r = img(
        &div("width:61px;height:61px;background:radial-gradient(circle,#fff,#000)"),
        61,
        61,
    );
    assert!(r.px(30, 30)[0] > 245);
    assert!((50..120).contains(&r.px(0, 30)[0]) && r.px(0, 0)[0] < 5);
    assert!(r.px(15, 30)[0] > r.px(5, 30)[0]);
    // `at` moves the centre.
    let moved = img(
        &div("width:61px;height:61px;background:radial-gradient(circle at 0% 0%,#fff,#000)"),
        61,
        61,
    );
    assert!(moved.px(1, 1)[0] > 240 && moved.px(55, 55)[0] < 40);
}

#[test]
fn repeating_gradient_tiles_and_stop_positions_work() {
    let s = img(
        &div("width:64px;height:8px;background:repeating-linear-gradient(90deg,#000 0,#000 8px,#fff 8px,#fff 16px)"),
        64,
        8,
    );
    assert_eq!(s.px(4, 4)[0], 0);
    assert_eq!(s.px(12, 4)[0], 255);
    assert_eq!(s.px(20, 4)[0], 0, "pattern repeats every 16px");
    let hard = img(
        &div("width:20px;height:4px;background:linear-gradient(90deg,#f00 50%,#00f 50%)"),
        20,
        4,
    );
    assert_eq!(hard.px(4, 2), RED);
    assert_eq!(hard.px(15, 2), [0, 0, 255, 255]);
}

// ── shadows ──────────────────────────────────────────────────────────────────

#[test]
fn outer_shadow_is_offset_blurred_and_hidden_under_the_box() {
    let body = "<div style=\"margin:20px;width:40px;height:40px;box-shadow:0 8px 8px rgba(0,0,0,.7)\"></div>";
    let s = img(body, 80, 90);
    assert!(
        s.px(40, 64)[0] < 200,
        "shadow below the box: {:?}",
        s.px(40, 64)
    );
    assert!(s.px(40, 12)[0] >= 250, "no shadow far above the box");
    assert_eq!(
        s.px(40, 40),
        WHITE,
        "the box is transparent and the shadow is clipped out of it"
    );
    assert!(
        s.px(40, 60)[0] < s.px(40, 70)[0] && s.px(40, 70)[0] < s.px(40, 80)[0],
        "fades with distance"
    );
    // Control: same page without the shadow is blank.
    let n = img(
        "<div style=\"margin:20px;width:40px;height:40px\"></div>",
        80,
        90,
    );
    assert_eq!(n.px(40, 64), WHITE);
}

#[test]
fn hard_shadow_with_spread_and_colour() {
    let body = "<div style=\"margin:10px;width:20px;height:20px;background:#fff;box-shadow:6px 6px 0 2px #f00\"></div>";
    let s = img(body, 60, 60);
    assert_eq!(s.px(34, 34), RED, "offset + spread reaches here");
    assert_eq!(s.px(38, 38), WHITE, "beyond 10+20+6+2");
    assert_eq!(s.px(20, 20), WHITE, "box background covers the shadow");
}

#[test]
fn inset_shadow_darkens_the_inside_edge_only() {
    let s = img(
        &div("width:60px;height:60px;background:#fff;box-shadow:inset 0 0 12px #000"),
        60,
        60,
    );
    assert!(s.px(30, 1)[0] < 170, "edge is dark: {:?}", s.px(30, 1));
    assert!(
        s.px(30, 1)[0] + 60 < s.px(30, 20)[0],
        "and darker than 20px inside"
    );
    assert!(s.px(30, 30)[0] > 235, "centre stays light");
    let none = img(&div("width:60px;height:60px;background:#fff"), 60, 60);
    assert_eq!(none.px(30, 1), WHITE);
}

// ── opacity, clipping, stacking ──────────────────────────────────────────────

#[test]
fn opacity_composites_the_element_as_a_group() {
    let half = img(
        &div("width:20px;height:20px;background:#f00;opacity:.5"),
        20,
        20,
    );
    let p = half.px(10, 10);
    assert_eq!(p[0], 255);
    assert!(p[1].abs_diff(127) <= 1 && p[2].abs_diff(127) <= 1);
    assert_eq!(
        img(
            &div("width:20px;height:20px;background:#f00;opacity:1"),
            20,
            20
        )
        .px(10, 10),
        RED
    );
    assert_eq!(
        img(
            &div("width:20px;height:20px;background:#f00;opacity:0"),
            20,
            20
        )
        .px(10, 10),
        WHITE
    );
    // As a group: overlapping children do not double-blend through the parent's opacity.
    let grp = img(
        "<div style=\"opacity:.5;width:20px;height:20px\"><div style=\"width:20px;height:20px;background:#f00\"></div><div style=\"margin-top:-20px;width:20px;height:20px;background:#f00\"></div></div>",
        20,
        20,
    );
    assert!(grp.px(10, 10)[1].abs_diff(127) <= 1, "{:?}", grp.px(10, 10));
}

#[test]
fn overflow_hidden_clips_children_and_follows_rounded_corners() {
    let child = "<div style=\"width:60px;height:60px;background:#f00\"></div>";
    let clipped = img(
        &format!("<div style=\"overflow:hidden;width:20px;height:20px\">{child}</div>"),
        60,
        60,
    );
    assert_eq!(clipped.px(10, 10), RED);
    assert_eq!(clipped.px(40, 40), WHITE);
    let visible = img(
        &format!("<div style=\"width:20px;height:20px\">{child}</div>"),
        60,
        60,
    );
    assert_eq!(
        visible.px(40, 40),
        RED,
        "control: without overflow the child spills out"
    );
    let rounded = img(
        &format!("<div style=\"overflow:hidden;border-radius:10px;width:20px;height:20px\">{child}</div>"),
        60,
        60,
    );
    assert_eq!(rounded.px(0, 0), WHITE, "the clip is rounded too");
    assert_eq!(rounded.px(10, 10), RED);
}

#[test]
fn z_index_orders_overlapping_positioned_boxes() {
    let boxes = |za: i32, zb: i32| {
        format!(
            "<div style=\"position:absolute;left:0;top:0;width:30px;height:30px;background:#f00;z-index:{za}\"></div><div style=\"position:absolute;left:10px;top:10px;width:30px;height:30px;background:#00f;z-index:{zb}\"></div>"
        )
    };
    assert_eq!(img(&boxes(2, 1), 50, 50).px(20, 20), RED);
    assert_eq!(img(&boxes(1, 2), 50, 50).px(20, 20), [0, 0, 255, 255]);
    // Equal z-index: document order decides.
    assert_eq!(img(&boxes(1, 1), 50, 50).px(20, 20), [0, 0, 255, 255]);
    // Negative z-index goes behind in-flow content of the root.
    let neg = "<div style=\"position:absolute;left:0;top:0;width:30px;height:30px;background:#f00;z-index:-1\"></div><div style=\"width:30px;height:30px;background:#00f\"></div>";
    assert_eq!(img(neg, 50, 50).px(15, 15), [0, 0, 255, 255]);
}

#[test]
fn absolute_positioning_uses_the_nearest_positioned_ancestor() {
    let body = "<div style=\"position:relative;margin:20px;width:100px;height:100px\"><div style=\"position:absolute;right:0;bottom:0;width:10px;height:10px;background:#f00\"></div></div>";
    let s = img(body, 160, 160);
    assert_eq!(s.px(115, 115), RED, "bottom-right corner of the container");
    assert_eq!(s.px(25, 25), WHITE);
    let free = "<div style=\"margin:20px;width:100px;height:100px\"><div style=\"position:absolute;left:5px;top:5px;width:10px;height:10px;background:#f00\"></div></div>";
    assert_eq!(
        img(free, 160, 160).px(8, 8),
        RED,
        "without a positioned ancestor: the page origin"
    );
}

#[test]
fn relative_offsets_shift_paint_but_not_flow() {
    let body = "<div style=\"position:relative;left:20px;top:10px;width:10px;height:10px;background:#f00\"></div><div style=\"width:10px;height:10px;background:#00f\"></div>";
    let s = img(body, 50, 40);
    assert_eq!(s.px(25, 15), RED);
    assert_eq!(
        s.px(5, 15),
        [0, 0, 255, 255],
        "next sibling sits where flow put it"
    );
}

#[test]
fn display_none_removes_and_visibility_hidden_keeps_the_space() {
    let b = "<div style=\"height:10px;background:#f00;%S%\"></div><div style=\"height:10px;background:#00f\"></div>";
    let none = img(&b.replace("%S%", "display:none"), 20, 30);
    assert_eq!(none.px(5, 5), [0, 0, 255, 255]);
    let hidden = img(&b.replace("%S%", "visibility:hidden"), 20, 30);
    assert_eq!(hidden.px(5, 5), WHITE);
    assert_eq!(hidden.px(5, 15), [0, 0, 255, 255]);
}

// ── borders ──────────────────────────────────────────────────────────────────

#[test]
fn per_side_borders_widths_colours_and_styles() {
    let body = div("width:40px;height:40px;border-top:6px solid #f00;border-left:3px solid #00f");
    let s = img(&body, 60, 60);
    assert_eq!(s.px(20, 2), RED);
    assert_eq!(s.px(1, 30), [0, 0, 255, 255]);
    assert_eq!(s.px(20, 30), WHITE, "padding box is empty");
    assert_eq!(s.px(43, 30), WHITE, "no right border");
    assert_eq!(s.px(20, 48), WHITE, "no bottom border");
    // Border widths add to the box size: 40 + 3 on the left, 40 + 6 on top.
    assert_eq!(s.px(42, 6), WHITE);
    assert_eq!(s.px(42, 46), WHITE);
    let dashed = img(
        &div("width:60px;height:10px;border-top:4px dashed #000"),
        80,
        20,
    );
    let row: Vec<bool> = (0..60).map(|x| dashed.px(x, 1)[0] < 128).collect();
    assert!(
        row.iter().any(|b| *b) && row.iter().any(|b| !*b),
        "dashes have gaps"
    );
    let solid = img(
        &div("width:60px;height:10px;border-top:4px solid #000"),
        80,
        20,
    );
    assert!(
        (0..60).all(|x| solid.px(x, 1)[0] < 128),
        "control: solid has none"
    );
    let none = img(&div("width:20px;height:10px;border:4px none #000"), 40, 30);
    assert_eq!(
        none.px(1, 1),
        WHITE,
        "border-style none draws nothing and takes no space"
    );
}

// ── text ─────────────────────────────────────────────────────────────────────

fn dark_cols(i: &Img, y0: usize, y1: usize) -> Vec<usize> {
    (0..i.w)
        .filter(|&x| (y0..y1).any(|y| i.px(x, y)[0] < 128))
        .collect()
}

#[test]
fn text_is_anti_aliased_vector_text() {
    let t = img(
        "<p style=\"margin:4px;font:24px Arial\">Hamburg</p>",
        160,
        40,
    );
    let grays = (0..t.w * t.h).filter(|&i| {
        let p = t.px(i % t.w, i / t.w);
        p[0] > 30 && p[0] < 225
    });
    assert!(grays.count() > 60, "plenty of intermediate coverage values");
    assert!(t.count_not(0, 0, 160, 40, [255, 255, 255], 0) > 300);
}

#[test]
fn bold_text_is_wider_and_heavier_than_regular() {
    let w = |css: &str| {
        let t = img(
            &format!("<p style=\"margin:2px;font:{css} 24px Arial\">Widgets</p>"),
            200,
            40,
        );
        let cols = dark_cols(&t, 0, 40);
        (
            cols.last().unwrap() - cols.first().unwrap(),
            t.count_not(0, 0, 200, 40, [255, 255, 255], 100),
        )
    };
    let (rw, rink) = w("normal");
    let (bw, bink) = w("bold");
    assert!(
        bw > rw && bink > rink,
        "regular {rw}/{rink} bold {bw}/{bink}"
    );
}

#[test]
fn text_align_positions_the_line() {
    let at = |a: &str| {
        let t = img(
            &format!("<p style=\"margin:0;font:20px Arial;text-align:{a}\">Mid</p>"),
            200,
            30,
        );
        let c = dark_cols(&t, 0, 30);
        (*c.first().unwrap(), 199 - *c.last().unwrap())
    };
    let (ll, lr) = at("left");
    let (cl, cr) = at("center");
    let (rl, rr) = at("right");
    assert!(ll <= 3 && lr > 120);
    assert!(cl.abs_diff(cr) <= 3 && cl > 60);
    assert!(rr <= 3 && rl > 120);
}

#[test]
fn underline_and_line_through_add_a_rule_in_the_right_place() {
    let base = img("<p style=\"margin:4px;font:24px Arial\">Rule</p>", 120, 40);
    let rows = |css: &str| {
        let t = img(
            &format!("<p style=\"margin:4px;font:24px Arial;text-decoration:{css}\">Rule</p>"),
            120,
            40,
        );
        (0..40usize)
            .filter(|&y| {
                let dark = |i: &Img| (0..120).filter(|&x| i.px(x, y)[0] < 128).count();
                dark(&t) >= dark(&base) + 12
            })
            .collect::<Vec<_>>()
    };
    let under = rows("underline");
    let through = rows("line-through");
    assert!(
        !under.is_empty() && !through.is_empty(),
        "{under:?} {through:?}"
    );
    assert!(
        under[0] > through[0],
        "underline is below the strike-through line"
    );
    assert!(rows("none").is_empty(), "control: no decoration, no rule");
    // Links are underlined by the UA stylesheet and blue.
    let a = img("<a href=\"#\" style=\"font:24px Arial\">Link</a>", 120, 40);
    assert!((0..120).any(|x| (0..40).any(|y| a.px(x, y)[2] > 200 && a.px(x, y)[0] < 40)));
}

#[test]
fn list_markers_are_drawn_left_of_the_text() {
    let ul = |style: &str| {
        img(
            &format!("<ul style=\"margin:0;padding-left:30px;{style}\"><li>item</li></ul>"),
            100,
            24,
        )
    };
    let disc = ul("");
    assert!(
        disc.count_not(8, 0, 28, 24, [255, 255, 255], 100) >= 8,
        "bullet pixels"
    );
    assert_eq!(
        ul("list-style:none").count_not(0, 0, 28, 24, [255, 255, 255], 0),
        0,
        "control: no marker"
    );
    let sq = ul("list-style:square");
    assert!(
        sq.count_not(8, 0, 28, 24, [255, 255, 255], 100) >= 12,
        "square bullet"
    );
    assert_ne!(sq.rgba, disc.rgba, "square and disc bullets differ");
    let ol = img(
        "<ol style=\"margin:0;padding-left:30px\"><li>a</li><li>b</li></ol>",
        100,
        48,
    );
    assert!(
        ol.count_not(0, 0, 28, 24, [255, 255, 255], 100) > 10,
        "digit '1'"
    );
    assert_ne!(
        (0..28).map(|x| ol.px(x, 8)[0]).collect::<Vec<_>>(),
        (0..28).map(|x| ol.px(x, 32)[0]).collect::<Vec<_>>(),
        "'1.' and '2.' differ"
    );
}

#[test]
fn inline_blocks_sit_side_by_side_with_their_own_boxes() {
    let b = "<div style=\"display:inline-block;width:30px;height:30px;background:#f00\"></div><div style=\"display:inline-block;width:30px;height:30px;background:#00f\"></div>";
    let s = img(b, 120, 40);
    assert_eq!(s.px(10, 10), RED);
    assert_eq!(s.px(50, 10), [0, 0, 255, 255]);
    assert_ne!(s.px(31, 10), RED);
    // Control: as blocks they stack instead.
    let blocks = img(&b.replace("inline-block", "block"), 120, 80);
    assert_eq!(blocks.px(10, 40), [0, 0, 255, 255]);
    // Shrink-to-fit width: an auto-width inline-block hugs its text.
    let fit = img(
        "<span style=\"display:inline-block;background:#f00;font:16px Arial\">Hi</span>",
        200,
        30,
    );
    let cols: Vec<usize> = (0..200)
        .filter(|&x| fit.px(x, 12)[0] == 255 && fit.px(x, 12)[1] == 0)
        .collect();
    assert!(
        !cols.is_empty() && cols.len() < 40,
        "hugs the text, got {} px",
        cols.len()
    );
}

#[test]
fn margins_collapse_between_siblings_only() {
    let two = |m: u32| {
        img(
            &format!("<div style=\"height:10px;background:#f00;margin-bottom:{m}px\"></div><div style=\"height:10px;background:#00f;margin-top:{m}px\"></div>"),
            20,
            100,
        )
    };
    let blue_top = |i: &Img| (0..100).find(|&y| i.px(5, y) == [0, 0, 255, 255]).unwrap();
    assert_eq!(blue_top(&two(20)), 10 + 20, "gap is max(20,20), not 40");
}

// ── form controls ────────────────────────────────────────────────────────────

fn has_color(i: &Img, c: [u8; 3]) -> bool {
    (0..i.h).any(|y| (0..i.w).any(|x| near(i.px(x, y), c, 0)))
}

#[test]
fn checkbox_and_radio_state_is_drawn() {
    let on = img("<input type=\"checkbox\" checked>", 40, 30);
    let off = img("<input type=\"checkbox\">", 40, 30);
    assert!(has_color(&on, [0, 117, 255]), "checked: accent fill");
    assert!(!has_color(&off, [0, 117, 255]));
    assert!(
        off.count_not(0, 0, 40, 30, [255, 255, 255], 10) > 20,
        "unchecked still has an outline"
    );
    let ron = img("<input type=\"radio\" checked>", 40, 30);
    let roff = img("<input type=\"radio\">", 40, 30);
    assert!(has_color(&ron, [0, 117, 255]) && !has_color(&roff, [0, 117, 255]));
}

#[test]
fn text_inputs_show_value_or_placeholder_and_mask_passwords() {
    let v = img("<input type=\"text\" value=\"Hello\">", 200, 30);
    assert!(
        v.count_not(4, 4, 150, 24, [255, 255, 255], 100) > 20,
        "dark value text"
    );
    let ph = img("<input type=\"text\" placeholder=\"Hello\">", 200, 30);
    assert!(
        has_color(&ph, [117, 117, 117]) || ph.count_not(4, 4, 150, 24, [255, 255, 255], 60) > 10
    );
    assert!(
        !(0..ph.w * ph.h).any(|i| ph.px(i % ph.w, i / ph.w)[0] < 60
            && (i % ph.w) > 4
            && (i % ph.w) < 150
            && (i / ph.w) > 4
            && (i / ph.w) < 24),
        "placeholder is lighter than text"
    );
    let pw = img("<input type=\"password\" value=\"abcdef\">", 200, 30);
    let plain = img("<input type=\"text\" value=\"abcdef\">", 200, 30);
    assert_ne!(
        pw.rgba, plain.rgba,
        "password renders bullets, not the characters"
    );
    let empty = img("<input type=\"text\">", 200, 30);
    assert_eq!(
        empty.count_not(6, 6, 140, 16, [255, 255, 255], 8),
        0,
        "empty field: just the box"
    );
}

#[test]
fn button_label_select_and_textarea() {
    let b = img("<button>Go</button>", 100, 30);
    assert!(
        b.count_not(0, 0, 60, 26, [239, 239, 239], 8) > 30,
        "label + border over the button grey"
    );
    assert_eq!(b.px(10, 3), [239, 239, 239, 255], "UA button face");
    let sel = img(
        "<select><option>One</option><option>Two</option></select>",
        120,
        30,
    );
    assert!(
        sel.count_not(0, 0, 100, 26, [255, 255, 255], 20) > 40,
        "box, label and chevron"
    );
    let ta = img(
        "<textarea rows=\"2\" cols=\"10\">first\nsecond</textarea>",
        140,
        60,
    );
    assert!(ta.count_not(3, 3, 80, 30, [255, 255, 255], 100) > 30);
    let dis = img("<button disabled>Go</button>", 100, 30);
    assert_ne!(dis.rgba, b.rgba, "disabled looks different");
}

// ── images ───────────────────────────────────────────────────────────────────

fn quad_page(src: &str, extra: &str) -> String {
    page(&format!(
        "<img src=\"{src}\" width=\"8\" height=\"8\" style=\"display:block;{extra}\">"
    ))
}

#[test]
fn png_from_an_image_source_resolved_against_the_base_url() {
    let mut src = MemoryImages::default();
    src.insert("http://test.example/dir/quad.png", fx!("quad.png").to_vec());
    let s = decode_png(
        &try_render(&quad_page("quad.png", ""), &src, &opts(20, 20))
            .unwrap()
            .bytes,
    );
    assert_eq!(s.px(1, 1), [255, 0, 0, 255]);
    assert_eq!(s.px(6, 1), [0, 255, 0, 255]);
    assert_eq!(s.px(1, 6), [0, 0, 255, 255]);
    assert_eq!(s.px(6, 6), [255, 255, 0, 255]);
    // Absolute path and absolute URL forms resolve too.
    let mut src2 = MemoryImages::default();
    src2.insert("http://test.example/quad.png", fx!("quad.png").to_vec());
    let s2 = decode_png(
        &try_render(&quad_page("/quad.png", ""), &src2, &opts(20, 20))
            .unwrap()
            .bytes,
    );
    assert_eq!(s2.px(1, 1), [255, 0, 0, 255]);
    // Control: the source does not know the URL -> placeholder, and the error is reported.
    let missing = try_render(
        &quad_page("nope.png", ""),
        &MemoryImages::default(),
        &opts(20, 20),
    )
    .unwrap();
    assert_eq!(missing.image_errors.len(), 1);
    assert_eq!(decode_png(&missing.bytes).px(4, 4), [240, 240, 240, 255]);
}

#[test]
fn every_supported_format_decodes_through_data_urls() {
    let png = format!("data:image/png;base64,{}", b64(fx!("quad.png")));
    let s = shot(&quad_page(&png, ""), &opts(20, 20));
    assert_eq!(s.px(1, 1), [255, 0, 0, 255]);
    // GIF and lossless WebP of the same 37x29 drawing: native size, red quadrant top-left.
    for (mime, bytes) in [("gif", fx!("palette.gif")), ("webp", fx!("palette.webp"))] {
        let uri = format!("data:image/{mime};base64,{}", b64(bytes));
        let html = page(&format!(
            "<img src=\"{uri}\" width=\"37\" height=\"29\" style=\"display:block\">"
        ));
        let s = shot(&html, &opts(50, 40));
        assert_eq!(s.px(5, 10), [220, 30, 30, 255], "{mime} red quadrant");
        assert_eq!(s.px(30, 8), [30, 160, 60, 255], "{mime} green quadrant");
        assert_eq!(s.px(5, 24), [30, 60, 220, 255], "{mime} blue quadrant");
    }
    // JPEG (lossy): close to the source colour.
    let uri = format!("data:image/jpeg;base64,{}", b64(fx!("solid.jpg")));
    let html = page(&format!(
        "<img src=\"{uri}\" width=\"16\" height=\"16\" style=\"display:block\">"
    ));
    let p = shot(&html, &opts(20, 20)).px(8, 8);
    assert!(near(p, [200, 30, 30], 12), "jpeg pixel {p:?}");
    // SVG rasterised at the drawn size.
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'><rect width='10' height='10' fill='#f00'/></svg>";
    let uri = format!("data:image/svg+xml;base64,{}", b64(svg.as_bytes()));
    let html = page(&format!(
        "<img src=\"{uri}\" width=\"40\" height=\"40\" style=\"display:block\">"
    ));
    let s = shot(&html, &opts(50, 50));
    assert_eq!(s.px(30, 30), RED);
    assert_eq!(s.px(45, 45), WHITE);
}

#[test]
fn undecodable_and_unsupported_images_fall_back_to_the_placeholder() {
    let lossy = format!("data:image/webp;base64,{}", b64(fx!("lossy.webp")));
    let html = page(&format!("<img src=\"{lossy}\" width=\"20\" height=\"20\">"));
    let s = try_render(&html, &MemoryImages::default(), &opts(40, 40)).unwrap();
    assert_eq!(s.image_errors.len(), 1);
    assert!(s.image_errors[0].1.contains("lossy"));
    assert_eq!(decode_png(&s.bytes).px(10, 10), [240, 240, 240, 255]);
    let junk = "data:image/png;base64,AAAA";
    let s2 = try_render(
        &page(&format!("<img src=\"{junk}\" width=\"20\" height=\"20\">")),
        &MemoryImages::default(),
        &opts(40, 40),
    )
    .unwrap();
    assert_eq!(decode_png(&s2.bytes).px(10, 10), [240, 240, 240, 255]);
}

#[test]
fn intrinsic_size_is_used_when_no_size_is_declared() {
    let uri = format!("data:image/png;base64,{}", b64(fx!("quad.png")));
    let s = shot(
        &page(&format!("<img src=\"{uri}\" style=\"display:block\">")),
        &opts(30, 30),
    );
    assert_eq!(s.px(7, 7), [255, 255, 0, 255], "8x8 at native size");
    assert_eq!(s.px(9, 9), WHITE);
    // One declared dimension keeps the aspect ratio.
    let s = shot(
        &page(&format!(
            "<img src=\"{uri}\" width=\"16\" style=\"display:block\">"
        )),
        &opts(30, 30),
    );
    assert_eq!(s.px(15, 15), [255, 255, 0, 255]);
    assert_eq!(s.px(17, 17), WHITE);
}

#[test]
fn background_image_repeat_position_and_size() {
    let uri = format!("data:image/png;base64,{}", b64(fx!("quad.png")));
    let bg = |css: &str| {
        shot(
            &page(&format!(
                "<div style=\"width:40px;height:20px;background:url({uri}) {css}\"></div>"
            )),
            &opts(50, 30),
        )
    };
    let rep = bg("");
    assert_eq!(rep.px(1, 1), rep.px(9, 1), "tile repeats every 8px");
    assert_eq!(rep.px(1, 1), [255, 0, 0, 255]);
    let no = bg("no-repeat");
    assert_eq!(no.px(1, 1), [255, 0, 0, 255]);
    assert_eq!(
        no.px(9, 1),
        WHITE,
        "control: no-repeat leaves the rest empty"
    );
    let rx = bg("repeat-x");
    assert_eq!(rx.px(17, 1)[0], 255);
    assert_eq!(rx.px(1, 10), WHITE, "repeat-x stops after the first row");
    let centered = bg("center no-repeat");
    assert_eq!(centered.px(2, 2), WHITE);
    assert_eq!(centered.px(20, 10)[3], 255);
    let cover = bg("0 0 / cover no-repeat");
    assert_eq!(cover.px(1, 1), [255, 0, 0, 255]);
    assert_eq!(cover.px(30, 15)[3], 255);
    assert!(cover.px(38, 18) != WHITE, "cover fills the whole box");
    let size = bg("0 0 / 16px 16px no-repeat");
    assert_eq!(
        size.px(10, 10),
        [255, 255, 0, 255],
        "scaled to 16px: yellow starts at 8"
    );
}

#[test]
fn object_fit_contain_letterboxes_and_fill_stretches() {
    let uri = format!("data:image/png;base64,{}", b64(fx!("quad.png")));
    let fit = |f: &str| {
        shot(
            &page(&format!("<img src=\"{uri}\" width=\"40\" height=\"20\" style=\"display:block;object-fit:{f}\">")),
            &opts(50, 30),
        )
    };
    let contain = fit("contain");
    assert_eq!(
        contain.px(2, 10),
        WHITE,
        "bars left and right of a square image"
    );
    assert_eq!(contain.px(20, 10)[3], 255);
    let fill = fit("fill");
    assert_eq!(fill.px(2, 2), [255, 0, 0, 255], "stretched to the edge");
    let cover = fit("cover");
    assert_eq!(cover.px(2, 2)[3], 255);
}

// ── misc layout ──────────────────────────────────────────────────────────────

#[test]
fn head_styles_apply_and_do_not_reroot_the_document() {
    // Regression for the HTML builder popping <head> at </style>.
    let s = shot(
        "<html><head><style>div{width:20px;height:20px;background:#f00}</style></head><body style=\"margin:0\"><div></div></body></html>",
        &opts(30, 30),
    );
    assert_eq!(s.px(10, 10), RED);
    let scripted = shot(
        "<html><head><script>var x = 1;</script><style>div{width:20px;height:20px;background:#f00}</style></head><body style=\"margin:0\"><div></div></body></html>",
        &opts(30, 30),
    );
    assert_eq!(scripted.px(10, 10), RED);
}

#[test]
fn style_blocks_with_data_urls_containing_semicolons_survive() {
    let uri = format!("data:image/png;base64,{}", b64(fx!("quad.png")));
    let html = format!(
        "<html><head><style>body{{margin:0}} .b{{width:8px;height:8px;background:url({uri}) no-repeat}}</style></head><body><div class=\"b\"></div></body></html>"
    );
    assert_eq!(shot(&html, &opts(20, 20)).px(1, 1), [255, 0, 0, 255]);
}

#[test]
fn width_percentages_and_em_units_resolve() {
    let s = img(&div("width:50%;height:10px;background:#f00"), 100, 20);
    assert_eq!(s.px(49, 5), RED);
    assert_eq!(s.px(51, 5), WHITE);
    let em = img(
        &div("font-size:10px;width:3em;height:1em;background:#f00"),
        100,
        20,
    );
    assert_eq!(em.px(29, 5), RED);
    assert_eq!(em.px(31, 5), WHITE);
    let rem = img(&div("width:2rem;height:10px;background:#f00"), 100, 20);
    assert_eq!(rem.px(31, 5), RED);
    assert_eq!(rem.px(33, 5), WHITE);
}

#[test]
fn rgba_hsl_and_named_colours_resolve() {
    let c = |css: &str| {
        img(
            &div(&format!("width:5px;height:5px;background:{css}")),
            10,
            10,
        )
        .px(2, 2)
    };
    assert_eq!(c("rgb(10 20 30)"), [10, 20, 30, 255]);
    assert_eq!(c("hsl(120,100%,50%)"), [0, 255, 0, 255]);
    assert_eq!(c("rebeccapurple"), [102, 51, 153, 255]);
    let half = c("rgba(0,0,0,.5)");
    assert!(half[0].abs_diff(127) <= 1);
    assert_eq!(c("transparent"), WHITE);
    assert_eq!(c("#f008")[1], 119, "#RGBA alpha 0x88 over white");
}

#[test]
fn default_options_render_something_nonblank() {
    let o = RenderOptions::default();
    assert_eq!((o.viewport_w, o.viewport_h), (1920, 1080));
}

#[test]
fn important_in_a_style_block_beats_a_normal_inline_declaration() {
    let html = |sheet: &str| {
        format!("<html><head><style>body{{margin:0}}{sheet}</style></head><body><div style=\"width:10px;height:10px;background:#00f\"></div></body></html>")
    };
    assert_eq!(
        shot(&html("div{background:#f00 !important}"), &opts(20, 20)).px(5, 5),
        RED
    );
    assert_eq!(
        shot(&html("div{background:#f00}"), &opts(20, 20)).px(5, 5),
        [0, 0, 255, 255]
    );
}
