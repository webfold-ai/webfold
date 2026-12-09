//! `render_page`: content size, viewport, device scale factor, full page, clip, caps,
//! backgrounds and encodings (work item 1).

mod render_common;
use render_common::*;
use webfold::dom::{LinkStyleMeta, LinkedStyle};
use webfold::render::{
    layout_metrics, Background, Clip, MemoryImages, RenderError, RenderLimits, Rgba,
    ScreenshotFormat,
};

const RED_BOX: &str = r#"<div style="width:10px;height:10px;background:#f00"></div>"#;

fn tall(h: u32) -> String {
    format!(r#"<html><body><div style="height:{h}px;background:#eee"></div></body></html>"#)
}

#[test]
fn content_size_is_the_true_document_height() {
    // body has the UA 8px margin, so a 1500px block makes a 1516px document.
    let s = render(&tall(1500), &opts(800, 600));
    assert_eq!((s.content_width, s.content_height), (800, 1516));
    // Negative control: a short page's content size is the viewport, not smaller.
    let short = render(&tall(100), &opts(800, 600));
    assert_eq!((short.content_width, short.content_height), (800, 600));
}

#[test]
fn full_page_grows_to_content_and_viewport_capture_does_not() {
    let mut o = opts(800, 600);
    let viewport = render(&tall(1500), &o);
    assert_eq!((viewport.pixel_width, viewport.pixel_height), (800, 600));
    o.full_page = true;
    let full = render(&tall(1500), &o);
    assert_eq!((full.pixel_width, full.pixel_height), (800, 1516));
    assert_eq!(decode_png(&full.bytes).h, 1516);
    // The decoded PNG really is that tall (not just the metadata).
    let img = decode_png(&full.bytes);
    assert_eq!(
        img.px(400, 1000),
        [238, 238, 238, 255],
        "content below the fold is painted"
    );
}

#[test]
fn wide_content_grows_the_content_width() {
    let html = r#"<html><body style="margin:0"><div style="width:2000px;height:20px;background:#00f"></div></body></html>"#;
    let s = render(html, &opts(800, 600));
    assert_eq!(s.content_width, 2000);
    let mut o = opts(800, 600);
    o.full_page = true;
    assert_eq!(render(html, &o).pixel_width, 2000);
    // Negative control: `overflow:hidden` on the wrapper clips the extent away.
    let clipped = r#"<html><body style="margin:0"><div style="overflow:hidden;width:800px"><div style="width:2000px;height:20px;background:#00f"></div></div></body></html>"#;
    assert_eq!(render(clipped, &opts(800, 600)).content_width, 800);
}

#[test]
fn device_scale_factor_scales_pixels_but_not_layout() {
    let html = page(RED_BOX);
    let mut o = opts(100, 50);
    let one = shot(&html, &o);
    o.device_scale_factor = 2.0;
    let s = render(&html, &o);
    let two = decode_png(&s.bytes);
    assert_eq!((one.w, one.h), (100, 50));
    assert_eq!((two.w, two.h), (200, 100));
    assert_eq!(
        (s.content_width, s.content_height),
        (100, 50),
        "content size is in CSS px"
    );
    // A 10x10 CSS box is 20x20 device pixels.
    assert_eq!(two.px(19, 19), [255, 0, 0, 255]);
    assert_eq!(
        two.px(20, 20)[1],
        255,
        "pixel just outside the 20px box is background"
    );
    assert_eq!(one.px(9, 9), [255, 0, 0, 255]);
    assert_eq!(one.px(10, 10)[1], 255);
}

#[test]
fn clip_is_honoured_in_css_px() {
    let html = page(RED_BOX);
    let mut o = opts(100, 50);
    o.clip = Some(Clip {
        x: 2.0,
        y: 3.0,
        width: 20.0,
        height: 8.0,
    });
    let s = render(&html, &o);
    assert_eq!((s.pixel_width, s.pixel_height), (20, 8));
    let img = decode_png(&s.bytes);
    // Box covers page x 0..10, y 0..10: clip-local x 0..8 and y 0..7 are red.
    assert_eq!(img.px(7, 6), [255, 0, 0, 255]);
    assert_eq!(
        img.px(8, 0)[1],
        255,
        "x = 10 on the page is outside the box"
    );
    assert_eq!(
        img.px(0, 7)[1],
        255,
        "y = 10 on the page is outside the box"
    );
    // dsf 2 and clip scale 2 both double the output.
    o.device_scale_factor = 2.0;
    let s2 = render(&html, &o);
    assert_eq!((s2.pixel_width, s2.pixel_height), (40, 16));
    o.device_scale_factor = 1.0;
    o.scale = 2.0;
    assert_eq!(render(&html, &o).pixel_width, 40);
}

#[test]
fn clip_may_reach_beyond_the_viewport_into_content() {
    let mut o = opts(200, 100);
    o.clip = Some(Clip {
        x: 0.0,
        y: 1400.0,
        width: 50.0,
        height: 50.0,
    });
    let img = shot(&tall(1500), &o);
    assert_eq!(
        img.px(10, 10),
        [238, 238, 238, 255],
        "content at y=1400 is painted"
    );
    // Past the end of the content the page background shows.
    o.clip = Some(Clip {
        x: 0.0,
        y: 1600.0,
        width: 50.0,
        height: 50.0,
    });
    assert_eq!(shot(&tall(1500), &o).px(10, 10), [255, 255, 255, 255]);
}

#[test]
fn oversized_capture_is_a_typed_error_not_a_clamp() {
    let mut o = opts(800, 600);
    o.full_page = true;
    // Default cap: 16384 px per side.
    match try_render(&tall(20_000), &MemoryImages::default(), &o) {
        Err(RenderError::ContentTooLarge {
            height,
            max_dimension,
            ..
        }) => {
            assert_eq!(max_dimension, 16_384);
            assert_eq!(height, 20_016);
        }
        other => panic!("expected ContentTooLarge, got {other:?}"),
    }
    // A tighter caller limit trips at its own threshold...
    o.limits = RenderLimits {
        max_dimension: 1000,
        max_pixels: u64::MAX,
    };
    assert!(matches!(
        try_render(&tall(1500), &MemoryImages::default(), &o),
        Err(RenderError::ContentTooLarge {
            max_dimension: 1000,
            ..
        })
    ));
    // ...and the same page passes when the limit allows it (negative control).
    o.limits = RenderLimits {
        max_dimension: 2000,
        max_pixels: u64::MAX,
    };
    assert!(try_render(&tall(1500), &MemoryImages::default(), &o).is_ok());
    // The total-pixel cap is independent of the per-side cap.
    o.limits = RenderLimits {
        max_dimension: 2000,
        max_pixels: 100_000,
    };
    assert!(matches!(
        try_render(&tall(1500), &MemoryImages::default(), &o),
        Err(RenderError::ContentTooLarge {
            max_pixels: 100_000,
            ..
        })
    ));
}

#[test]
fn background_opaque_custom_and_transparent() {
    let html = page(RED_BOX);
    let mut o = opts(40, 40);
    assert_eq!(shot(&html, &o).px(30, 30), [255, 255, 255, 255]);
    o.background = Background::Opaque(Rgba(10, 20, 30, 255));
    assert_eq!(shot(&html, &o).px(30, 30), [10, 20, 30, 255]);
    o.background = Background::Transparent;
    let t = shot(&html, &o);
    assert_eq!(t.px(30, 30)[3], 0, "transparent background has alpha 0");
    assert_eq!(t.px(5, 5), [255, 0, 0, 255], "content is still opaque");
}

#[test]
fn root_background_paints_the_whole_canvas() {
    let html = "<html><body style=\"margin:0;background:#336699\"><p style=\"margin:0\">x</p></body></html>";
    let img = shot(html, &opts(120, 80));
    assert_eq!(img.px(110, 70), [0x33, 0x66, 0x99, 255]);
}

#[test]
fn invalid_options_are_rejected() {
    let html = page(RED_BOX);
    for mutate in [
        |o: &mut webfold::render::RenderOptions| o.viewport_w = 0,
        |o: &mut webfold::render::RenderOptions| o.device_scale_factor = 0.0,
        |o: &mut webfold::render::RenderOptions| o.device_scale_factor = 9.0,
        |o: &mut webfold::render::RenderOptions| o.scale = -1.0,
        |o: &mut webfold::render::RenderOptions| o.quality = Some(101),
        |o: &mut webfold::render::RenderOptions| {
            o.clip = Some(Clip {
                x: f64::NAN,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            })
        },
    ] {
        let mut o = opts(50, 50);
        mutate(&mut o);
        assert!(matches!(
            try_render(&html, &MemoryImages::default(), &o),
            Err(RenderError::InvalidOptions(_))
        ));
    }
    let mut o = opts(50, 50);
    o.clip = Some(Clip {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 10.0,
    });
    assert_eq!(
        try_render(&html, &MemoryImages::default(), &o).unwrap_err(),
        RenderError::EmptyCapture
    );
}

#[test]
fn jpeg_output_has_the_requested_size() {
    let mut o = opts(64, 32);
    o.format = ScreenshotFormat::Jpeg;
    o.quality = Some(90);
    let s = render(&page(RED_BOX), &o);
    assert_eq!(&s.bytes[..2], &[0xFF, 0xD8]);
    let d = transcode::jpeg::decode(&s.bytes).expect("decodable JPEG");
    assert_eq!((d.width, d.height), (64, 32));
    // Higher quality is a larger file (quality is wired through).
    o.quality = Some(10);
    assert!(render(&page(RED_BOX), &o).bytes.len() < s.bytes.len());
}

#[test]
fn layout_metrics_match_the_screenshot() {
    let html = tall(1500);
    let d = doc(&html);
    let o = opts(800, 600);
    let m = layout_metrics(&d, None, &MemoryImages::default(), &o).unwrap();
    let s = render(&html, &o);
    assert_eq!(m.content_size, (s.content_width, s.content_height));
    assert_eq!(m.layout_viewport, (800, 600));
    assert_eq!(m.visual_viewport, (0.0, 0.0, 800.0, 600.0));
}

#[test]
fn a_fetched_link_stylesheet_is_applied_at_its_document_position() {
    // The page loader stores a fetched `<link rel=stylesheet>` text on the document
    // (`Document::linked_styles`); layout must read it interleaved with the `<style>` blocks.
    let html = r#"<html><head>
        <style>.hero{background:#00ff00}</style>
        <link rel="stylesheet" href="site.css">
        </head><body><div class="hero" style="height:20px">x</div></body></html>"#;
    let o = opts(100, 50);
    // Negative control: with no fetched text, only the `<style>` block applies.
    let plain = decode_png(
        &webfold::render::render_page(&doc(html), None, &o)
            .unwrap()
            .bytes,
    );
    assert_eq!(plain.px(10, 10), [0, 255, 0, 255]);
    // The link sits after the `<style>`, so its rule wins on source order.
    let mut d = doc(html);
    let link = link_index(&d);
    d.linked_styles.push((
        link,
        LinkedStyle {
            css: ".hero{background:#e11d48}".to_string(),
            meta: link_meta(""),
        },
    ));
    let styled = decode_png(&webfold::render::render_page(&d, None, &o).unwrap().bytes);
    assert_eq!(styled.px(10, 10), [0xe1, 0x1d, 0x48, 255]);
    // And the other order: a link before the style block loses to it.
    let html = r#"<html><head>
        <link rel="stylesheet" href="site.css">
        <style>.hero{background:#00ff00}</style>
        </head><body><div class="hero" style="height:20px">x</div></body></html>"#;
    let mut d = doc(html);
    let link = link_index(&d);
    d.linked_styles.push((
        link,
        LinkedStyle {
            css: ".hero{background:#e11d48}".to_string(),
            meta: link_meta(""),
        },
    ));
    let styled = decode_png(&webfold::render::render_page(&d, None, &o).unwrap().bytes);
    assert_eq!(styled.px(10, 10), [0, 255, 0, 255]);
}

fn link_index(d: &webfold::dom::Document) -> usize {
    d.elements
        .iter()
        .position(|e| e.tag_name.eq_ignore_ascii_case("link"))
        .expect("the link element")
}

fn link_meta(media: &str) -> LinkStyleMeta {
    LinkStyleMeta {
        href: "site.css".to_string(),
        media: media.to_string(),
        css_type: true,
        disabled: false,
        alternate: false,
    }
}

#[test]
fn a_link_sheet_that_does_not_apply_is_stored_but_not_rendered() {
    let html = r#"<html><head><link rel="stylesheet" href="site.css"></head>
        <body><div class="hero" style="height:20px">x</div></body></html>"#;
    let o = opts(100, 50);
    let rendered = |meta: LinkStyleMeta| {
        let mut d = doc(html);
        let link = link_index(&d);
        d.linked_styles.push((
            link,
            LinkedStyle {
                css: ".hero{background:#e11d48}".to_string(),
                meta,
            },
        ));
        decode_png(&webfold::render::render_page(&d, None, &o).unwrap().bytes).px(10, 10)
    };
    assert_eq!(rendered(link_meta("")), [0xe1, 0x1d, 0x48, 255]);
    // `media=print` on a screen render.
    assert_eq!(rendered(link_meta("print")), [255, 255, 255, 255]);
    let mut disabled = link_meta("");
    disabled.disabled = true;
    assert_eq!(rendered(disabled), [255, 255, 255, 255]);
    // `rel="alternate stylesheet"` stays disabled until chosen.
    let mut alternate = link_meta("");
    alternate.alternate = true;
    assert_eq!(rendered(alternate), [255, 255, 255, 255]);
    // A `type` that is not CSS.
    let mut not_css = link_meta("");
    not_css.css_type = false;
    assert_eq!(rendered(not_css), [255, 255, 255, 255]);
}
