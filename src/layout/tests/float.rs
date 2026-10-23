//! Floats: placement, clearance, line boxes beside floats and block formatting context roots,
//! through the real layout path (`layout_with`, rich mode), and the placement loops on their own.

use super::super::float::{band_ok, clear_y, edge_side, find_y, place, Cb, Fl};
use super::*;

/// The x of the first drawn run of text `s`.
fn run_x(l: &Layout, s: &str) -> i64 {
    l.ops
        .iter()
        .find_map(|op| match op {
            PaintOp::Run { x, s: t, .. } if t == s => Some(*x),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no run {s:?}"))
}

/// The baseline of the first drawn run of text `s`.
fn run_baseline(l: &Layout, s: &str) -> i64 {
    l.ops
        .iter()
        .find_map(|op| match op {
            PaintOp::Run { baseline, s: t, .. } if t == s => Some(*baseline),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no run {s:?}"))
}

fn fl(left: bool, inset: u64, top: u64, w: u64, h: u64) -> Fl {
    Fl {
        left,
        inset,
        top,
        w,
        h,
    }
}

#[test]
fn left_float_sits_at_the_left_edge_and_shortens_the_line() {
    let html = r#"<body style="margin:0"><div style="float:left;width:100px;height:50px"></div><p style="margin:0">aaa</p></body>"#;
    let l = rich_layout(html, 800);
    let f = rect(&l, html, "div");
    assert_eq!((f.x, f.y, f.w, f.h), (0, 0, 100, 50));
    assert_eq!(run_x(&l, "aaa"), 100, "the line starts beside the float");
}

#[test]
fn right_float_sits_at_the_right_edge_and_the_line_stays_left() {
    let html = r#"<body style="margin:0"><div style="float:right;width:100px;height:50px"></div><p style="margin:0">aaa</p></body>"#;
    let l = rich_layout(html, 800);
    let f = rect(&l, html, "div");
    assert_eq!((f.x, f.y), (700, 0));
    assert_eq!(run_x(&l, "aaa"), 0);
}

#[test]
fn a_second_left_float_stacks_beside_the_first() {
    let html = r#"<body style="margin:0"><div style="float:left;width:100px;height:40px"></div><div style="float:left;width:120px;height:60px"></div><p style="margin:0">aaa</p></body>"#;
    let l = rich_layout(html, 800);
    let (a, b) = (rect(&l, html, "div"), {
        let doc = crate::headless::build_dom_tree(html, "http://t/");
        let idx = doc.get_elements_by_tag_name("div")[1];
        *l.rects.iter().find(|r| r.el_idx == idx).unwrap()
    });
    assert_eq!((a.x, a.y), (0, 0));
    assert_eq!((b.x, b.y), (100, 0));
    assert_eq!(run_x(&l, "aaa"), 220);
}

#[test]
fn a_line_that_cannot_fit_beside_a_float_moves_below_it() {
    let html = r#"<body style="margin:0"><div style="float:left;width:790px;height:30px"></div><p style="margin:0">aaa</p></body>"#;
    let l = rich_layout(html, 800);
    assert_eq!(
        run_x(&l, "aaa"),
        0,
        "no room beside the float: the line is at the left edge"
    );
    assert!(
        run_baseline(&l, "aaa") >= 30,
        "the line box moved below the float's bottom edge"
    );
}

#[test]
fn clear_left_moves_a_block_below_a_left_float() {
    let html = r#"<body style="margin:0"><div style="float:left;width:50px;height:40px"></div><div style="clear:left;height:10px"></div></body>"#;
    let l = rich_layout(html, 800);
    let b = {
        let doc = crate::headless::build_dom_tree(html, "http://t/");
        let idx = doc.get_elements_by_tag_name("div")[1];
        *l.rects.iter().find(|r| r.el_idx == idx).unwrap()
    };
    assert_eq!(
        b.y, 40,
        "the cleared block starts at the float's bottom edge"
    );
}

#[test]
fn a_block_without_clear_is_not_moved_by_a_float() {
    let html = r#"<body style="margin:0"><div style="float:left;width:50px;height:40px"></div><div style="height:10px"></div></body>"#;
    let l = rich_layout(html, 800);
    let doc = crate::headless::build_dom_tree(html, "http://t/");
    let idx = doc.get_elements_by_tag_name("div")[1];
    let b = *l.rects.iter().find(|r| r.el_idx == idx).unwrap();
    assert_eq!(b.y, 0);
}

#[test]
fn overflow_hidden_block_root_grows_to_contain_its_float() {
    let html = r#"<body style="margin:0"><div style="overflow:hidden"><div style="float:left;width:50px;height:80px"></div></div></body>"#;
    let l = rich_layout(html, 800);
    assert_eq!(rect(&l, html, "div").h, 80);
}

#[test]
fn plain_block_does_not_grow_to_contain_a_float() {
    let html = r#"<body style="margin:0"><div><div style="float:left;width:50px;height:80px"></div>aaa</div></body>"#;
    let l = rich_layout(html, 800);
    assert_eq!(
        rect(&l, html, "div").h,
        16,
        "one line of text, the float is not counted"
    );
}

#[test]
fn flow_root_block_grows_to_contain_its_float() {
    let html = r#"<body style="margin:0"><div style="display:flow-root"><div style="float:left;width:50px;height:80px"></div></div></body>"#;
    let l = rich_layout(html, 800);
    assert_eq!(rect(&l, html, "div").h, 80);
}

#[test]
fn absolutely_positioned_box_is_not_a_float() {
    let html = r#"<body style="margin:0"><div style="float:left;position:absolute;width:50px;height:40px"></div><p style="margin:0">aaa</p></body>"#;
    let l = rich_layout(html, 800);
    assert_eq!(
        run_x(&l, "aaa"),
        0,
        "`position: absolute` computes `float` to none"
    );
}

#[test]
fn edge_of_the_band_is_the_float_inset_only_where_the_float_is_in_the_band() {
    let cb = Cb { a: 0, b: 0 };
    let fs = [fl(true, 0, 0, 100, 50)];
    assert_eq!(edge_side(cb, true, 0, 10, &fs), 100);
    assert_eq!(
        edge_side(cb, true, 60, 10, &fs),
        0,
        "below the float's bottom"
    );
    assert_eq!(edge_side(cb, false, 0, 10, &fs), 0, "no right float");
}

#[test]
fn band_takes_a_box_only_where_it_fits() {
    let cb = Cb { a: 0, b: 0 };
    let fs = [fl(true, 0, 0, 100, 50)];
    assert!(band_ok(800, cb, 700, 0, 10, &fs));
    assert!(!band_ok(800, cb, 750, 0, 10, &fs));
    assert!(band_ok(800, cb, 750, 50, 10, &fs), "free below the float");
}

#[test]
fn find_y_drops_to_the_next_float_bottom_until_the_box_fits() {
    let cb = Cb { a: 0, b: 0 };
    let fs = [fl(true, 0, 0, 100, 50)];
    assert_eq!(find_y(800, cb, 750, 10, &fs, fs.len(), 0), 50);
    assert_eq!(find_y(800, cb, 700, 10, &fs, fs.len(), 0), 0);
}

#[test]
fn placed_float_is_as_far_toward_its_side_as_its_band_allows() {
    let cb = Cb { a: 0, b: 0 };
    let fs = [fl(true, 0, 0, 100, 50)];
    let f = place(800, cb, true, 0, 0, 100, 30, &fs);
    assert_eq!((f.inset, f.top), (100, 0));
    let g = place(800, cb, true, 0, 0, 720, 30, &fs);
    assert_eq!(
        (g.inset, g.top),
        (0, 50),
        "does not fit beside the first: below it"
    );
}

#[test]
fn clear_takes_the_lowest_bottom_of_the_floats_it_clears() {
    let fs = [fl(true, 0, 0, 100, 50), fl(false, 0, 0, 100, 70)];
    assert_eq!(clear_y(0, &fs), 0, "clear none clears nothing");
    assert_eq!(clear_y(1, &fs), 50, "clear left: the left float's bottom");
    assert_eq!(clear_y(2, &fs), 70, "clear right: the right float's bottom");
    assert_eq!(clear_y(3, &fs), 70, "clear both: the lowest of them");
}

#[test]
fn float_in_flex_item_stays_in_the_item_and_does_not_reach_the_next_block() {
    // The item is a flex item, so it is a BFC root: its float grows the item, not the container
    // beyond it, and the paragraph after the container starts at its left edge below the item.
    let html = r#"<body style="margin:0"><div style="display:flex"><div style="width:100px"><div style="float:left;width:50px;height:80px"></div>aaa</div></div><p style="margin:0">bbb</p></body>"#;
    let l = rich_layout(html, 800);
    assert_eq!(
        rect(&l, html, "div").h,
        80,
        "the flex container holds the item's float"
    );
    assert_eq!(
        rect(&l, html, "p").y,
        80,
        "the paragraph starts below the flex line"
    );
    assert_eq!(run_x(&l, "bbb"), 0, "no float is left in the outer context");
}

#[test]
fn float_in_grid_item_stays_in_the_item_and_does_not_reach_the_next_block() {
    let html = r#"<body style="margin:0"><div style="display:grid"><div><div style="float:left;width:50px;height:80px"></div>aaa</div></div><p style="margin:0">bbb</p></body>"#;
    let l = rich_layout(html, 800);
    assert_eq!(
        rect(&l, html, "p").y,
        80,
        "the paragraph starts below the grid row"
    );
    assert_eq!(run_x(&l, "bbb"), 0, "no float is left in the outer context");
}

#[test]
fn auto_height_clamps_a_negative_content_to_zero_before_the_floats_raise_it() {
    use super::super::float::auto_height;
    assert_eq!(
        auto_height(-5, &[]),
        0,
        "a negative content height is clamped, as CSS does"
    );
    assert_eq!(auto_height(-5, &[fl(true, 0, 0, 10, 30)]), 30);
    assert_eq!(auto_height(10, &[fl(true, 0, 0, 10, 30)]), 30);
    assert_eq!(auto_height(40, &[fl(true, 0, 0, 10, 30)]), 40);
}

#[test]
fn float_in_table_cell_stays_in_the_cell_and_grows_it() {
    // A table cell is a block formatting context root (9.4.1): its float holds the cell's
    // height, moves the following paragraph below the table, and shortens no line outside it.
    let html = r#"<body style="margin:0"><table style="border-spacing:0"><tr><td style="padding:0"><div style="float:left;width:50px;height:80px"></div>x</td></tr></table><p style="margin:0">bbb</p></body>"#;
    let l = rich_layout(html, 800);
    assert_eq!(rect(&l, html, "td").h, 80, "the cell holds its float");
    assert_eq!(
        rect(&l, html, "p").y,
        80,
        "the paragraph starts below the table"
    );
    assert_eq!(run_x(&l, "bbb"), 0, "no float is left in the outer context");
    assert_eq!(
        run_x(&l, "x"),
        50,
        "the cell's line is beside its own float"
    );
}

#[test]
fn float_nested_in_inline_content_is_floated_and_shortens_the_line() {
    // A float inside an inline element is not inline content: it is taken out of the line, placed
    // at the right edge, and the text of the line starts at the left edge.
    let html = r#"<body style="margin:0"><p style="margin:0"><b><span style="float:right;width:100px;height:50px"></span></b>aaa</p></body>"#;
    let l = rich_layout(html, 800);
    let f = rect(&l, html, "span");
    assert_eq!((f.x, f.y, f.w, f.h), (700, 0, 100, 50));
    assert_eq!(run_x(&l, "aaa"), 0);
}

#[test]
fn float_nested_in_a_link_is_placed_with_the_line_it_meets() {
    // The float is met inside `<a>`, so it is placed from the line's top and the link's text
    // wraps beside it.
    let html = r##"<body style="margin:0"><p style="margin:0;width:200px"><a href="#"><span style="float:left;width:50px;height:20px"></span></a>aaa</p></body>"##;
    let l = rich_layout(html, 800);
    let f = rect(&l, html, "span");
    assert_eq!((f.x, f.y), (0, 0));
    assert_eq!(run_x(&l, "aaa"), 50, "the text beside the link's float");
}

#[test]
fn floated_image_nested_in_a_link_is_placed_as_a_float() {
    // `<a><img float>`: a replaced element nested in inline content is floated too, so it is
    // placed at the line's left edge and the link's text runs beside it instead of after it.
    let html = r##"<body style="margin:0"><p style="margin:0;width:200px"><a href="#"><img style="float:left" width="60" height="40"></a>aaa</p></body>"##;
    let l = rich_layout(html, 800);
    let f = rect(&l, html, "img");
    assert_eq!((f.x, f.y, f.w, f.h), (0, 0, 60, 40));
    assert_eq!(run_x(&l, "aaa"), 60, "the text beside the floated image");
    assert_eq!(
        rect(&l, html, "p").h,
        16,
        "the line is as tall as its text, not the image"
    );
}

#[test]
fn table_cell_tag_with_display_block_does_not_contain_its_float() {
    // The author's `display: block` replaces the UA `table-cell`: the box is an ordinary block,
    // not a block formatting context root, so its height does not grow to hold the float. The
    // anonymous cell around it (17.2.1) is the root that holds it, as Chromium lays it out.
    let html = r#"<body style="margin:0"><table style="border-spacing:0"><tr><td style="display:block;padding:0"><div style="float:left;width:50px;height:80px"></div>x</td></tr></table><p style="margin:0">bbb</p></body>"#;
    let l = rich_layout(html, 800);
    assert!(
        rect(&l, html, "td").h < 80,
        "a block box does not grow to hold its float"
    );
    assert_eq!(run_x(&l, "x"), 50, "the line is still beside the float");
    assert_eq!(rect(&l, html, "table").h, 80, "the anonymous cell holds it");
    assert_eq!(
        rect(&l, html, "p").y,
        80,
        "the paragraph starts below the table"
    );
}
