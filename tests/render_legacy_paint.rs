//! The legacy `PaintOp` -> PNG path (`render::ops_to_screenshot` / `ops_to_png`), still used by
//! the CDP server, the MCP screenshot tool and the a11y overlays.
//!
//! Regression: that path used to batch pixel writes per colour in a `HashMap` and flush them in
//! hash-iteration order, so wherever two ops of different colours overlapped (text on a filled
//! box, i.e. nearly every real page) the winner depended on the process's random hasher seed.

mod render_common;
use render_common::*;
use webfold::layout::{Color, Ink, PaintOp};
use webfold::render::{ops_to_png, ops_to_screenshot, ScreenshotFormat};

fn overlapping_ops() -> Vec<PaintOp> {
    vec![
        PaintOp::FillRect {
            x: 0,
            y: 0,
            w: 40,
            h: 20,
            ink: Ink::Custom(Color(255, 0, 0)),
            radius: 0,
        },
        PaintOp::Text {
            x: 2,
            y: 2,
            s: "Hi".into(),
            scale: 2,
            ink: Ink::Custom(Color(0, 0, 255)),
        },
        PaintOp::StrokeRect {
            x: 0,
            y: 0,
            w: 40,
            h: 20,
            ink: Ink::Custom(Color(0, 255, 0)),
            radius: 0,
        },
    ]
}

#[test]
fn overlapping_ops_paint_in_op_order_every_time() {
    let first = ops_to_screenshot(
        &overlapping_ops(),
        40,
        20,
        None,
        ScreenshotFormat::Png,
        None,
    )
    .unwrap();
    for _ in 0..60 {
        let again = ops_to_screenshot(
            &overlapping_ops(),
            40,
            20,
            None,
            ScreenshotFormat::Png,
            None,
        )
        .unwrap();
        assert_eq!(
            first, again,
            "legacy renderer output must not vary between runs"
        );
    }
    let img = decode_png(&first);
    // 'H' column 0 starts at (2,2): the text (blue) is painted over the fill (red)...
    assert_eq!(img.px(2, 2), [0, 0, 255, 255]);
    // ...and the later stroke (green) is painted over both.
    assert_eq!(img.px(0, 0), [0, 255, 0, 255]);
    // Untouched fill stays red.
    assert_eq!(img.px(30, 10), [255, 0, 0, 255]);
}

#[test]
fn link_ink_is_blue_and_ops_to_png_is_transparent_background() {
    let ops = vec![PaintOp::FillRect {
        x: 1,
        y: 1,
        w: 4,
        h: 4,
        ink: Ink::Link,
        radius: 0,
    }];
    let png = ops_to_png(&ops, 8, 8);
    let img = decode_png(&png);
    assert_eq!(
        img.px(2, 2),
        [0, 0, 255, 255],
        "Ink::Link is blue (it was red before the channel fix)"
    );
    assert_eq!(
        img.px(7, 7)[3],
        0,
        "ops_to_png keeps a transparent background"
    );
}

#[test]
fn legacy_screenshot_background_is_opaque_white_and_clip_crops() {
    let ops = vec![PaintOp::FillRect {
        x: 2,
        y: 2,
        w: 3,
        h: 3,
        ink: Ink::Custom(Color(1, 2, 3)),
        radius: 0,
    }];
    let img = decode_png(
        &ops_to_screenshot(
            &ops,
            10,
            10,
            Some((1, 1, 5, 5)),
            ScreenshotFormat::Png,
            None,
        )
        .unwrap(),
    );
    assert_eq!((img.w, img.h), (5, 5));
    assert_eq!(img.px(0, 0), [255, 255, 255, 255]);
    assert_eq!(img.px(1, 1), [1, 2, 3, 255]);
}
