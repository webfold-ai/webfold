// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.
//! Raster-backed PDF output for `Page.printToPDF`.
//!
//! The approach follows moli's `--layout` PDF path: the whole document is rasterized once, and
//! that single raster is embedded as one shared image XObject. Each PDF page is a clip window
//! that translates the image so it exposes one viewport-height slice. There is no text layer:
//! the PDF is a picture of the page, which is the honest claim for webfold's own renderer.
//!
//! Layout of the file (object numbers are fixed, so the xref needs no bookkeeping beyond offsets):
//! - `1` Catalog, `2` Pages, `3` the image XObject (`/DeviceRGB`, 8 bpc, `/FlateDecode`)
//! - page `i` (0-based): `4 + 2i` Page dictionary, `5 + 2i` its content stream
//!
//! Alpha is composited over white before embedding, because the PDF image has no alpha channel.

use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::fmt;
use std::io::Write as _;

/// Hard cap on pages, so a pathological document cannot produce an unbounded object table.
pub const MAX_PAGES: usize = 10_000;

/// CSS px to PDF points (96 px per inch, 72 points per inch).
pub const POINTS_PER_CSS_PX: f64 = 0.75;

/// Page margins in points. The raster is placed inside the box they leave.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Margins {
    pub top_pt: f64,
    pub right_pt: f64,
    pub bottom_pt: f64,
    pub left_pt: f64,
}

/// Size of one PDF page in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSize {
    pub width_pt: f64,
    pub height_pt: f64,
}

impl PageSize {
    /// A page the size of one layout viewport, in CSS px.
    pub fn from_viewport_px(width_px: u32, height_px: u32) -> PageSize {
        PageSize {
            width_pt: f64::from(width_px) * POINTS_PER_CSS_PX,
            height_pt: f64::from(height_px) * POINTS_PER_CSS_PX,
        }
    }
}

/// Why a PDF could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfError(pub String);

impl fmt::Display for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "pdf output failed: {}", self.0)
    }
}

impl std::error::Error for PdfError {}

/// Number of PDF pages a raster of `width x height` px produces on pages of `page` size: the
/// image is scaled to the page width, and each page shows one page-height slice of it.
pub fn page_count(width: u32, height: u32, page: PageSize) -> Result<usize, PdfError> {
    let display_h = display_height(width, height, page)?;
    let n = (display_h / page.height_pt).ceil().max(1.0);
    if !n.is_finite() || n > MAX_PAGES as f64 {
        return Err(PdfError(format!(
            "document needs more than {MAX_PAGES} pages"
        )));
    }
    Ok(n as usize)
}

fn display_height(width: u32, height: u32, page: PageSize) -> Result<f64, PdfError> {
    if width == 0 || height == 0 {
        return Err(PdfError("raster is empty".into()));
    }
    if !(page.width_pt.is_finite() && page.width_pt > 0.0)
        || !(page.height_pt.is_finite() && page.height_pt > 0.0)
    {
        return Err(PdfError("page size must be positive and finite".into()));
    }
    let h = page.width_pt * f64::from(height) / f64::from(width);
    if !h.is_finite() || h <= 0.0 {
        return Err(PdfError("raster has no drawable height".into()));
    }
    Ok(h)
}

/// Build a paginated PDF from one RGBA8 raster (`width * height * 4` bytes, row-major, top row
/// first). The raster is scaled to the page width and sliced into `page.height_pt` pieces.
pub fn build_raster_pdf(
    rgba: &[u8],
    width: u32,
    height: u32,
    page: PageSize,
) -> Result<Vec<u8>, PdfError> {
    build_raster_pdf_with(rgba, width, height, page, Margins::default(), None)
}

/// As [`build_raster_pdf`], with the raster placed inside `margins` (scaled to the content
/// box width and sliced by its height) and, when `pages` is given, only those 0-based slices
/// emitted, in that order. A selected slice past the last page is an error.
pub fn build_raster_pdf_with(
    rgba: &[u8],
    width: u32,
    height: u32,
    paper: PageSize,
    margins: Margins,
    pages: Option<&[usize]>,
) -> Result<Vec<u8>, PdfError> {
    let content = PageSize {
        width_pt: paper.width_pt - margins.left_pt - margins.right_pt,
        height_pt: paper.height_pt - margins.top_pt - margins.bottom_pt,
    };
    if !(margins.top_pt >= 0.0
        && margins.right_pt >= 0.0
        && margins.bottom_pt >= 0.0
        && margins.left_pt >= 0.0)
        || !(content.width_pt > 0.0 && content.height_pt > 0.0)
    {
        return Err(PdfError("margins leave no printable area".into()));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| PdfError("raster size overflows".into()))?;
    if rgba.len() != expected {
        return Err(PdfError(format!(
            "raster has {} bytes, expected {expected} for {width}x{height} RGBA",
            rgba.len()
        )));
    }
    let display_h = display_height(width, height, content)?;
    let total = page_count(width, height, content)?;
    let selected: Vec<usize> = match pages {
        Some(pages) => {
            if let Some(&past) = pages.iter().find(|&&i| i >= total) {
                return Err(PdfError(format!(
                    "page {} is past the last page ({total})",
                    past + 1
                )));
            }
            pages.to_vec()
        }
        None => (0..total).collect(),
    };
    let n = selected.len();
    if n == 0 {
        return Err(PdfError("no pages selected".into()));
    }

    let rgb = flatten_over_white(rgba);
    let image = deflate(&rgb)?;

    let mut objects: Vec<Vec<u8>> = Vec::with_capacity(3 + 2 * n);
    objects.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    objects.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).into_bytes());

    let mut image_obj = format!(
        "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} \
         /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
        image.len()
    )
    .into_bytes();
    image_obj.extend_from_slice(&image);
    image_obj.extend_from_slice(b"\nendstream");
    objects.push(image_obj);

    let (pw, ph) = (pdf_number(paper.width_pt), pdf_number(paper.height_pt));
    let (cx, cy) = (pdf_number(margins.left_pt), pdf_number(margins.bottom_pt));
    let (cw, ch) = (pdf_number(content.width_pt), pdf_number(content.height_pt));
    for (k, &slice) in selected.iter().enumerate() {
        // Image bottom edge, in PDF space (origin bottom-left), within the content box.
        // Slice 0 is the top of the document.
        let image_bottom =
            margins.bottom_pt + content.height_pt - display_h + slice as f64 * content.height_pt;
        let stream_body = format!(
            "q\n{cx} {cy} {cw} {ch} re W n\n{cw} 0 0 {} {cx} {} cm\n/Im0 Do\nQ\n",
            pdf_number(display_h),
            pdf_number(image_bottom),
        );
        let content = stream_body;
        let content_id = 5 + 2 * k;
        let page_obj = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw} {ph}] \
             /Resources << /XObject << /Im0 3 0 R >> >> /Contents {content_id} 0 R >>"
        );
        objects.push(page_obj.into_bytes());
        let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        stream.extend_from_slice(content.as_bytes());
        stream.extend_from_slice(b"endstream");
        objects.push(stream);
    }
    serialize(&objects)
}

fn flatten_over_white(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len() / 4 * 3);
    for p in rgba.chunks_exact(4) {
        let a = u32::from(p[3]);
        for &c in &p[..3] {
            let v = (u32::from(c) * a + 255 * (255 - a) + 127) / 255;
            out.push(v as u8);
        }
    }
    out
}

fn deflate(data: &[u8]) -> Result<Vec<u8>, PdfError> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(data)
        .and_then(|_| enc.finish())
        .map_err(|e| PdfError(format!("deflate: {e}")))
}

/// Write the objects (`objects[k]` is object number `k + 1`), then the xref table and trailer.
fn serialize(objects: &[Vec<u8>]) -> Result<Vec<u8>, PdfError> {
    let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (k, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", k + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref_offset = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for off in offsets {
        // Each xref entry is exactly 20 bytes, including the two-byte EOL.
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    Ok(out)
}

fn pdf_number(v: f64) -> String {
    let mut s = format!("{v:.4}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    if s == "-0" {
        s = "0".into();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::ZlibDecoder;
    use std::io::Read as _;

    /// Byte offset of object `n` as recorded by the xref table, checked to point at `n 0 obj`.
    fn xref_offset_of(pdf: &[u8], n: usize) -> usize {
        let text = String::from_utf8_lossy(pdf);
        let start = text.rfind("\nxref\n").expect("xref keyword") + 1;
        let table = &text[start..];
        let mut lines = table.lines();
        lines.next(); // "xref"
        let hdr = lines.next().unwrap();
        let count: usize = hdr.split_whitespace().nth(1).unwrap().parse().unwrap();
        assert!(n < count, "object {n} outside xref of {count}");
        // Entry for object n is line index n+1 after the subsection header (entry 0 is free).
        let entry = lines.nth(n).unwrap();
        assert_eq!(
            entry.len(),
            19,
            "xref entry is 20 bytes with its space+LF: {entry:?}"
        );
        let off: usize = entry[..10].parse().unwrap();
        assert!(
            pdf[off..].starts_with(format!("{n} 0 obj").as_bytes()),
            "xref offset for object {n} does not land on its header"
        );
        off
    }

    /// Body of object `n` (between `n 0 obj` and `endobj`), resolved through the xref.
    fn object_body(pdf: &[u8], n: usize) -> &[u8] {
        let off = xref_offset_of(pdf, n);
        let end = off + pdf[off..].windows(6).position(|w| w == b"endobj").unwrap();
        &pdf[off..end]
    }

    fn checker(w: u32, h: u32) -> Vec<u8> {
        let mut v = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let on = (x / 4 + y / 4) % 2 == 0;
                let c = if on { [200, 30, 60] } else { [10, 180, 90] };
                v.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        v
    }

    #[test]
    fn pdf_has_header_pages_and_valid_xref_and_trailer() {
        let (w, h) = (64u32, 250u32);
        let page = PageSize::from_viewport_px(64, 100);
        let pdf = build_raster_pdf(&checker(w, h), w, h, page).unwrap();
        assert!(pdf.starts_with(b"%PDF-"), "starts with %PDF-");
        assert!(pdf.ends_with(b"%%EOF\n"));

        let text = String::from_utf8_lossy(&pdf).into_owned();
        let sx: usize = text
            .rsplit_once("startxref\n")
            .and_then(|(_, t)| t.lines().next())
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            pdf[sx..].starts_with(b"xref\n"),
            "startxref points at the xref table"
        );

        // 250 px tall at 64 px wide, scaled to 48 pt wide: 187.5 pt tall, pages are 75 pt: 3 pages.
        let n = page_count(w, h, page).unwrap();
        assert_eq!(n, 3);
        assert_eq!(text.matches("/Type /Page ").count(), n);
        assert!(text.contains(&format!("/Count {n}")));
        assert!(text.contains("/MediaBox [0 0 48 75]"));
        assert_eq!(text.matches("/Subtype /Image").count(), 1);
        for obj in 1..=(3 + 2 * n) {
            xref_offset_of(&pdf, obj);
        }
    }

    #[test]
    fn round_trips_the_embedded_raster_through_the_xref() {
        let (w, h) = (16u32, 8u32);
        let src = checker(w, h);
        let page = PageSize::from_viewport_px(16, 8);
        let pdf = build_raster_pdf(&src, w, h, page).unwrap();

        // Object 3 is the image: read its /Length, inflate the stream, compare to the source
        // composited over white (the source is opaque, so it is the RGB bytes exactly).
        let body = object_body(&pdf, 3);
        let text = String::from_utf8_lossy(body);
        assert!(text.contains("/Width 16") && text.contains("/Height 8"));
        assert!(text.contains("/Filter /FlateDecode"));
        let len: usize = text
            .split("/Length ")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let s = body.windows(7).position(|w| w == b"stream\n").unwrap() + 7;
        let data = &body[s..s + len];
        let mut inflated = Vec::new();
        ZlibDecoder::new(data).read_to_end(&mut inflated).unwrap();
        let expected: Vec<u8> = src
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        assert_eq!(inflated, expected);
    }

    #[test]
    fn transparent_pixels_are_composited_over_white() {
        let rgba = [0u8, 0, 0, 0, 0, 0, 0, 255];
        let pdf = build_raster_pdf(&rgba, 2, 1, PageSize::from_viewport_px(2, 1)).unwrap();
        let body = object_body(&pdf, 3);
        let s = body.windows(7).position(|w| w == b"stream\n").unwrap() + 7;
        let len: usize = String::from_utf8_lossy(body)
            .split("/Length ")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let mut inflated = Vec::new();
        ZlibDecoder::new(&body[s..s + len])
            .read_to_end(&mut inflated)
            .unwrap();
        assert_eq!(inflated, vec![255, 255, 255, 0, 0, 0]);
    }

    #[test]
    fn content_stream_places_each_slice_on_its_page() {
        let (w, h) = (4u32, 40u32);
        let page = PageSize::from_viewport_px(4, 10); // 3 pt x 7.5 pt pages; image 3 x 30 pt
        let pdf = build_raster_pdf(&checker(w, h), w, h, page).unwrap();
        let n = page_count(w, h, page).unwrap();
        assert_eq!(n, 4);
        // Page 0 shows the top slice: image bottom at 7.5 - 30 = -22.5.
        let c0 = String::from_utf8_lossy(object_body(&pdf, 5)).into_owned();
        assert!(c0.contains("3 0 0 30 0 -22.5 cm"), "{c0}");
        let c3 = String::from_utf8_lossy(object_body(&pdf, 5 + 2 * 3)).into_owned();
        assert!(c3.contains("3 0 0 30 0 0 cm"), "{c3}");
    }

    #[test]
    fn rejects_bad_input() {
        let page = PageSize::from_viewport_px(4, 4);
        assert!(build_raster_pdf(&[0; 8], 4, 4, page).is_err());
        assert!(build_raster_pdf(&[], 0, 0, page).is_err());
        let bad_page = PageSize {
            width_pt: 0.0,
            height_pt: 10.0,
        };
        assert!(build_raster_pdf(&[0; 64], 4, 4, bad_page).is_err());
        // 1 px tall slices over a very tall raster exceed MAX_PAGES.
        let tall = (MAX_PAGES as u32) * 2;
        let rgba = vec![255u8; (tall as usize) * 4];
        assert!(build_raster_pdf(&rgba, 1, tall, PageSize::from_viewport_px(1, 1)).is_err());
    }

    #[test]
    fn margins_place_slices_and_page_selection_is_bounded() {
        // 10 px wide, 40 px tall: on a 100x120 pt page with 10 pt margins the content box is
        // 80x100 pt, the raster displays 320 pt tall, so there are 4 slices.
        let rgba = vec![255u8; 10 * 40 * 4];
        let paper = PageSize {
            width_pt: 100.0,
            height_pt: 120.0,
        };
        let margins = Margins {
            top_pt: 10.0,
            right_pt: 10.0,
            bottom_pt: 10.0,
            left_pt: 10.0,
        };
        let all = build_raster_pdf_with(&rgba, 10, 40, paper, margins, None).unwrap();
        let text = String::from_utf8_lossy(&all);
        assert!(text.contains("/Count 4"));
        assert!(text.contains("/MediaBox [0 0 100 120]"));
        assert!(text.contains("10 10 80 100 re W n"));
        let picked = build_raster_pdf_with(&rgba, 10, 40, paper, margins, Some(&[3, 0])).unwrap();
        assert!(String::from_utf8_lossy(&picked).contains("/Count 2"));
        assert!(build_raster_pdf_with(&rgba, 10, 40, paper, margins, Some(&[4])).is_err());
        let squeezed = Margins {
            left_pt: 60.0,
            right_pt: 60.0,
            ..margins
        };
        assert!(build_raster_pdf_with(&rgba, 10, 40, paper, squeezed, None).is_err());
    }
}
