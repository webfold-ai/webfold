//! Shaping end to end: HTML through the rich layout and the painter (`render/shape.rs`,
//! `render/paint.rs`): laid-out widths against shaped runs, marks and ligatures as painted.

use super::*;
use crate::headless::build_dom_tree;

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
