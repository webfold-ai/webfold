//! Unit tests for the vector PDF writer (`crate::pdf_out`).

use super::*;
use crate::layout::{ColorStop, Gradient, GradientKind, Ink, StopPos};
use crate::render::{Family, NoImages};
use flate2::read::ZlibDecoder;
use std::io::Read as _;

fn layout(ops: Vec<PaintOp>, w: u32, h: u32) -> PrintLayout {
    PrintLayout {
        ops,
        content_width: w,
        content_height: h,
        background: None,
    }
}

/// Paper `width_pt x height_pt`, zero margins, scale 1 (so one page holds
/// `height_pt / 0.75` CSS px).
fn geo(width_pt: f64, height_pt: f64) -> PdfGeometry {
    PdfGeometry {
        paper: PageSize {
            width_pt,
            height_pt,
        },
        margins: Margins::default(),
        scale: 1.0,
        pages: None,
    }
}

fn red() -> Ink {
    Ink::Custom(Color(255, 0, 0))
}

/// Byte offsets of objects `1..count` as the xref table records them.
fn offsets(pdf: &[u8]) -> Vec<usize> {
    let start = pdf
        .windows(6)
        .rposition(|w| w == b"\nxref\n")
        .expect("xref keyword")
        + 1;
    let table = std::str::from_utf8(&pdf[start..]).expect("ascii xref");
    let mut lines = table.lines();
    lines.next();
    let count: usize = lines
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let mut out = Vec::new();
    for n in 0..count {
        let entry = lines.next().unwrap();
        assert_eq!(entry.len(), 19, "xref entry is 20 bytes with its EOL");
        if n == 0 {
            continue;
        }
        let off: usize = entry[..10].parse().unwrap();
        assert!(
            pdf[off..].starts_with(format!("{n} 0 obj").as_bytes()),
            "xref offset for object {n} does not land on its header"
        );
        out.push(off);
    }
    out
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Every object body as text, with stream data inflated when it is Flate-encoded.
fn objects(pdf: &[u8]) -> Vec<String> {
    let offs = offsets(pdf);
    offs.iter()
        .map(|&off| {
            let end = off + find(&pdf[off..], b"\nendobj").expect("endobj");
            let body = &pdf[off..end];
            let Some(s) = find(body, b"stream\n") else {
                return String::from_utf8_lossy(body).into_owned();
            };
            let dict = String::from_utf8_lossy(&body[..s]).into_owned();
            let after = dict.split("/Length ").nth(1).unwrap();
            let len: usize = after.split_whitespace().next().unwrap().parse().unwrap();
            let data = &body[s + 7..s + 7 + len];
            let text = if dict.contains("/FlateDecode") {
                let mut out = Vec::new();
                ZlibDecoder::new(data).read_to_end(&mut out).unwrap();
                out
            } else {
                data.to_vec()
            };
            format!("{dict}\n{}", String::from_utf8_lossy(&text))
        })
        .collect()
}

/// The decoded content stream of each page, in page order.
fn page_contents(pdf: &[u8]) -> Vec<String> {
    let objs = objects(pdf);
    objs.iter()
        .filter(|o| o.contains("/Type /Page "))
        .map(|o| {
            let n: usize = o
                .split("/Contents ")
                .nth(1)
                .unwrap()
                .split_whitespace()
                .next()
                .unwrap()
                .parse()
                .unwrap();
            let body = &objs[n - 1];
            body.split_once('\n').unwrap().1.to_string()
        })
        .collect()
}

fn serif_face() -> FaceId {
    FontBook::bundled()
        .unwrap()
        .pick(Family::Serif, false, false)
}

#[test]
fn pdf_has_header_pages_and_valid_xref_and_trailer() {
    let ops = vec![PaintOp::FillRect {
        x: 0,
        y: 0,
        w: 64,
        h: 250,
        ink: red(),
        radius: 0,
    }];
    // 250 CSS px tall, one page holds 75 pt / 0.75 = 100 px: three pages on 48 x 75 pt.
    let pdf = build_pdf(&layout(ops, 64, 250), &NoImages, &geo(48.0, 75.0)).unwrap();
    assert!(
        pdf.starts_with(b"%PDF-1.7"),
        "starts with the version header"
    );
    assert!(pdf.ends_with(b"%%EOF\n"));
    let text = String::from_utf8_lossy(&pdf).into_owned();
    let sx: usize = text
        .rsplit_once("startxref\n")
        .and_then(|(_, t)| t.lines().next())
        .unwrap()
        .parse()
        .unwrap();
    assert!(pdf[sx..].starts_with(b"xref\n"), "startxref points at xref");
    assert_eq!(text.matches("/Type /Page ").count(), 3);
    assert!(text.contains("/Count 3"));
    assert!(text.contains("/MediaBox [0 0 48 75]"));
    assert_eq!(page_contents(&pdf).len(), 3);
}

#[test]
fn text_is_embedded_vector_with_a_tounicode_map() {
    let ops = vec![PaintOp::Run {
        x: 10,
        baseline: 30,
        w: 40,
        s: "Hello".into(),
        px: 16,
        face: serif_face(),
        ink: Ink::Text,
        letter_spacing: 0,
    }];
    let pdf = build_pdf(&layout(ops, 200, 100), &NoImages, &geo(300.0, 300.0)).unwrap();
    let text = String::from_utf8_lossy(&pdf).into_owned();
    assert!(text.contains("/Subtype /Type0"));
    assert!(text.contains("/Encoding /Identity-H"));
    assert!(text.contains("/CIDFontType2"));
    assert!(text.contains("/FontFile2"));
    assert!(!text.contains("/Subtype /Image"), "text is not rasterised");
    let page = &page_contents(&pdf)[0];
    assert!(page.contains("BT /F"), "{page}");
    assert!(page.contains("] TJ ET"), "{page}");
    // The CMap maps the glyph of 'H' (U+0048) back to its character.
    let objs = objects(&pdf);
    let cmap = objs.iter().find(|o| o.contains("beginbfchar")).unwrap();
    assert!(
        cmap.contains("<0048>") || cmap.contains("> <0048>"),
        "{cmap}"
    );
    assert!(cmap.contains("<0065>"), "'e' is in the CMap");
}

#[test]
fn tone_letter_ligature_is_one_glyph_whose_tounicode_keeps_all_three_characters() {
    // U+02E5 U+02E9 U+02E9 is one ccmp ligature glyph: one glyph code in the TJ, and the
    // ToUnicode CMap maps that glyph back to the three characters, in order.
    let s = "\u{2E5}\u{2E9}\u{2E9}";
    let ops = vec![PaintOp::Run {
        x: 10,
        baseline: 30,
        w: 40,
        s: s.into(),
        px: 16,
        face: serif_face(),
        ink: Ink::Text,
        letter_spacing: 0,
    }];
    let pdf = build_pdf(&layout(ops, 200, 100), &NoImages, &geo(300.0, 300.0)).unwrap();
    let objs = objects(&pdf);
    let cmap = objs.iter().find(|o| o.contains("beginbfchar")).unwrap();
    assert!(cmap.contains("<02E502E902E9>"), "{cmap}");
    let page = &page_contents(&pdf)[0];
    let tj = &page[page.find('[').unwrap() + 1..page.find("] TJ").unwrap()];
    assert_eq!(
        tj.matches('<').count(),
        1,
        "one glyph for three characters: {page}"
    );
}

#[test]
fn letter_spacing_and_kerning_are_tj_adjustments() {
    // "AV" has a kerning pair in the bundled serif face; letter-spacing adds to every gap.
    let ops = vec![PaintOp::Run {
        x: 0,
        baseline: 20,
        w: 40,
        s: "AVA".into(),
        px: 20,
        face: serif_face(),
        ink: Ink::Text,
        letter_spacing: 3,
    }];
    let pdf = build_pdf(&layout(ops, 100, 50), &NoImages, &geo(200.0, 200.0)).unwrap();
    let page = &page_contents(&pdf)[0];
    let tj = page.split("TJ").next().unwrap();
    // Two gaps, each shifted by letter-spacing (3 px) and negative for the kerned pair.
    assert_eq!(tj.matches(">-").count(), 2, "{tj}");
    assert!(!tj.contains(">3") && tj.matches(">-").count() == 2, "{tj}");
}

#[test]
fn rounded_boxes_and_uniform_rings_are_vector_paths() {
    let ops = vec![
        PaintOp::FillRect {
            x: 0,
            y: 0,
            w: 50,
            h: 20,
            ink: red(),
            radius: 6,
        },
        PaintOp::StrokeRect {
            x: 0,
            y: 30,
            w: 50,
            h: 20,
            ink: Ink::Custom(Color(0, 0, 255)),
            radius: 0,
        },
        PaintOp::Border {
            x: 0,
            y: 60,
            w: 50,
            h: 20,
            radius: 4,
            widths: [2, 2, 2, 2],
            colors: [Ink::Custom(Color(0, 128, 0)); 4],
            styles: [BorderStyle::Solid; 4],
        },
    ];
    let pdf = build_pdf(&layout(ops, 60, 90), &NoImages, &geo(100.0, 100.0)).unwrap();
    assert!(!String::from_utf8_lossy(&pdf).contains("/Subtype /Image"));
    let page = &page_contents(&pdf)[0];
    assert!(page.contains(" c\n"), "rounded corners are curves");
    assert_eq!(page.matches("f*").count(), 2, "ring fills use even-odd");
    assert!(page.contains("1 0 0 rg"), "fill colour");
}

#[test]
fn non_uniform_rounded_border_and_gradients_are_rasterised_per_op() {
    let gradient = Gradient {
        kind: GradientKind::Linear {
            angle_deg: 90.0,
            corner: None,
        },
        stops: vec![
            ColorStop {
                color: Color(0, 0, 0),
                alpha: 255,
                pos: StopPos::Auto,
            },
            ColorStop {
                color: Color(255, 255, 255),
                alpha: 255,
                pos: StopPos::Auto,
            },
        ],
        repeating: false,
    };
    let ops = vec![
        PaintOp::Gradient {
            x: 0,
            y: 0,
            w: 40,
            h: 40,
            radius: 0,
            gradient,
        },
        PaintOp::Border {
            x: 0,
            y: 50,
            w: 40,
            h: 20,
            radius: 5,
            widths: [1, 4, 1, 4],
            colors: [Ink::Text; 4],
            styles: [BorderStyle::Solid; 4],
        },
    ];
    let pdf = build_pdf(&layout(ops, 60, 80), &NoImages, &geo(100.0, 100.0)).unwrap();
    let text = String::from_utf8_lossy(&pdf).into_owned();
    assert_eq!(
        text.matches("/Subtype /Image").count(),
        2,
        "gradient and border"
    );
    assert!(text.contains("/SMask"), "alpha travels with the image");
    let page = &page_contents(&pdf)[0];
    assert!(page.contains("/Im0 Do"), "{page}");
}

#[test]
fn opacity_groups_become_transparency_forms() {
    let ops = vec![
        PaintOp::PushOpacity { alpha: 128 },
        PaintOp::FillRect {
            x: 0,
            y: 0,
            w: 10,
            h: 10,
            ink: red(),
            radius: 0,
        },
        PaintOp::FillRect {
            x: 5,
            y: 5,
            w: 10,
            h: 10,
            ink: red(),
            radius: 0,
        },
        PaintOp::PopOpacity,
    ];
    let pdf = build_pdf(&layout(ops, 30, 30), &NoImages, &geo(100.0, 100.0)).unwrap();
    let text = String::from_utf8_lossy(&pdf).into_owned();
    assert!(text.contains("/Subtype /Form"));
    assert!(text.contains("/Group << /S /Transparency"));
    assert!(text.contains("/ca 0.502"), "alpha 128 as a graphics state");
    assert!(page_contents(&pdf)[0].contains("/Fm0 Do"));
}

#[test]
fn each_page_holds_only_the_ops_in_its_band() {
    // Page slices are 100 CSS px tall here (75 pt / 0.75).
    let ops = vec![
        PaintOp::FillRect {
            x: 0,
            y: 0,
            w: 10,
            h: 10,
            ink: red(),
            radius: 0,
        },
        PaintOp::FillRect {
            x: 0,
            y: 210,
            w: 10,
            h: 10,
            ink: Ink::Custom(Color(0, 0, 255)),
            radius: 0,
        },
    ];
    let pdf = build_pdf(&layout(ops, 20, 300), &NoImages, &geo(48.0, 75.0)).unwrap();
    let pages = page_contents(&pdf);
    assert_eq!(pages.len(), 3);
    assert!(pages[0].contains("1 0 0 rg") && !pages[0].contains("0 0 1 rg"));
    assert!(!pages[1].contains("1 0 0 rg") && !pages[1].contains("0 0 1 rg"));
    assert!(pages[2].contains("0 0 1 rg") && !pages[2].contains("1 0 0 rg"));
}

#[test]
fn margins_and_page_selection_are_honoured() {
    // 100 x 120 pt paper with 10 pt margins: content 80 x 100 pt, one page holds 133.3 px.
    let margins = Margins {
        top_pt: 10.0,
        right_pt: 10.0,
        bottom_pt: 10.0,
        left_pt: 10.0,
    };
    let paper = PageSize {
        width_pt: 100.0,
        height_pt: 120.0,
    };
    let lay = layout(
        vec![PaintOp::FillRect {
            x: 0,
            y: 0,
            w: 10,
            h: 10,
            ink: red(),
            radius: 0,
        }],
        80,
        400,
    );
    let all = PdfGeometry {
        paper,
        margins,
        scale: 1.0,
        pages: None,
    };
    let pdf = build_pdf(&lay, &NoImages, &all).unwrap();
    let text = String::from_utf8_lossy(&pdf).into_owned();
    assert!(text.contains("/Count 3"), "400 px over 133.3 px pages");
    assert!(text.contains("/MediaBox [0 0 100 120]"));
    assert!(page_contents(&pdf)[0].contains("10 10 80 100 re W n"));

    let picked = PdfGeometry {
        pages: Some(vec![0, 2]),
        ..all.clone()
    };
    let pdf = build_pdf(&lay, &NoImages, &picked).unwrap();
    assert!(String::from_utf8_lossy(&pdf).contains("/Count 2"));
    // Printed in document order: the request order is not kept.
    let reversed = PdfGeometry {
        pages: Some(vec![2, 0]),
        ..all.clone()
    };
    let err = build_pdf(&lay, &NoImages, &reversed).unwrap_err();
    assert!(err.0.contains("document order"), "{err}");
    let past = PdfGeometry {
        pages: Some(vec![3]),
        ..all.clone()
    };
    let err = build_pdf(&lay, &NoImages, &past).unwrap_err();
    assert!(err.0.contains("past the last page"), "{err}");
    let squeezed = PdfGeometry {
        margins: Margins {
            left_pt: 60.0,
            right_pt: 60.0,
            ..margins
        },
        ..all
    };
    assert!(build_pdf(&lay, &NoImages, &squeezed).is_err());
}

#[test]
fn rejects_bad_input() {
    let lay = layout(Vec::new(), 10, 0);
    assert!(
        build_pdf(&lay, &NoImages, &geo(100.0, 100.0)).is_err(),
        "no height"
    );
    let lay = layout(Vec::new(), 10, 10);
    assert!(
        build_pdf(&lay, &NoImages, &geo(0.0, 100.0)).is_err(),
        "zero width"
    );
    let bad_scale = PdfGeometry {
        scale: 0.0,
        ..geo(100.0, 100.0)
    };
    assert!(build_pdf(&lay, &NoImages, &bad_scale).is_err());
    // Tiny pages over a very tall document exceed MAX_PAGES.
    let tall = (MAX_PAGES as u32) * 2;
    let lay = layout(Vec::new(), 10, tall);
    assert!(page_count(tall, &geo(1.0, 1.0)).is_err());
    assert!(build_pdf(&lay, &NoImages, &geo(1.0, 1.0)).is_err());
}

#[test]
fn selection_is_document_order_once_and_clipped_to_the_document() {
    // Defect D1: the request order and repeats do not change what prints.
    assert_eq!(select_pages(&[(3, 3), (1, 1), (1, 1)], 5), vec![0, 2]);
    // Defect D2: a range past the end is cut at the last page.
    assert_eq!(select_pages(&[(1, 5)], 3), vec![0, 1, 2]);
    // The spec's examples (`MoliSpec.PrintPdf.select_examples`).
    assert_eq!(
        select_pages(&[(5, 5), (1, 3), (2, 2)], 10),
        vec![0, 1, 2, 4]
    );
    assert_eq!(select_pages(&[(2, u32::MAX)], 4), vec![1, 2, 3]);
    assert_eq!(select_pages(&[(2, 7), (9, 9)], 3), vec![1, 2]);
    assert_eq!(select_pages(&[(5, 9)], 3), Vec::<usize>::new());
    assert_eq!(select_pages(&[], 3), vec![0, 1, 2]);
    // Defect D3: a range end above MAX_PAGES is fine on a one-page document.
    assert_eq!(select_pages(&[(1, 20_000)], 1), vec![0]);
}

#[test]
fn long_runs_place_every_glyph_at_its_shaped_pen_in_tj() {
    // 'a' is 1139 units: at 16 px its advance is 569.5 / 64 px, a tie the shaper rounds to 570.
    // A TJ that closed each gap from the rounded advance would drift by half a 1/64 px per glyph.
    let book = FontBook::bundled().unwrap();
    let face = book.pick(Family::Sans, false, false);
    let font = &book.face(face).unwrap().font;
    let px = 16i64;
    let s = "a".repeat(40);
    let run = book.shape_run(face, px as u64 * 64, &s, 0);
    assert_eq!(font.advance_units(run.glyphs[0].gid), 1139, "the tie glyph");
    assert_eq!(run.glyphs[0].adv, 570, "the shaper rounds the tie up");
    let ops = vec![PaintOp::Run {
        x: 0,
        baseline: 20,
        w: 900,
        s: s.clone(),
        px,
        face,
        ink: Ink::Text,
        letter_spacing: 0,
    }];
    let pdf = build_pdf(&layout(ops, 1000, 50), &NoImages, &geo(1000.0, 300.0)).unwrap();
    let page = &page_contents(&pdf)[0];
    let tj = &page[page.find('[').unwrap() + 1..page.find("] TJ").unwrap()];
    // Replay the array as a viewer does: a glyph advances the pen by its width, and a number
    // moves it left by its value, both in thousandths of an em.
    let upem = f64::from(font.units_per_em());
    let mut pen = 0.0f64;
    let mut pens = Vec::new();
    let mut rest = tj;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('<') {
            let end = after.find('>').unwrap();
            let gid = u16::from_str_radix(&after[..end], 16).unwrap();
            pens.push(pen);
            pen += f64::from(font.advance_units(gid)) * 1000.0 / upem;
            rest = &after[end + 1..];
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            let n: f64 = rest[..end].parse().unwrap();
            pen -= n;
            rest = &rest[end..];
        }
    }
    assert_eq!(pens.len(), run.glyphs.len(), "one glyph per shaped glyph");
    for (i, g) in run.glyphs.iter().enumerate() {
        let got = pens[i] * px as f64 / 1000.0;
        let want = g.x as f64 / 64.0;
        assert!(
            (got - want).abs() < 1e-3,
            "glyph {i}: the viewer puts its pen at {got} px, the shaped run at {want} px"
        );
    }
}
