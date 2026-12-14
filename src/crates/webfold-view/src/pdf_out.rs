// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.
//! Vector PDF output for `Page.printToPDF`.
//!
//! The document is laid out once by the screen renderer ([`crate::render::page::layout_for_print`])
//! and this module turns that paint-op list into PDF content, so the PDF positions come from the
//! same layout the screen renderer uses:
//!
//! - `Run` text is drawn with the bundled TrueType faces, embedded whole as `FontFile2` in
//!   Type0/CIDFontType2 fonts (`Identity-H`, the code is the glyph id). `/W` widths come from
//!   `hmtx`, and a `ToUnicode` CMap maps each glyph back to its character so `pdftotext` returns
//!   the rendered strings. Pair kerning and letter-spacing are `TJ` adjustments, so every glyph
//!   origin is where the screen painter puts it.
//! - Rectangles, rounded rectangles, borders, polylines and clips are vector paths.
//! - Images, gradients, shadows and bitmap text are rasterised by the screen painter, one PDF image
//!   per op with an alpha `SMask`, placed at that op's position in paint order. These are the only
//!   raster parts of the page.
//! - An opacity group is a transparency-group form XObject, so overlapping children composite
//!   before the group alpha applies, as they do on screen.
//!
//! Pagination: page `p` shows the CSS-px band `[p * H, (p + 1) * H)`, where `H` is the content
//! box height divided by `0.75 * scale` (one CSS px is `0.75 * scale` points). Each page stream
//! holds only the ops whose bounds meet its band; clip and opacity markers are always kept so
//! the nesting stays balanced.

use crate::html_extract::algebra;
use crate::layout::{BorderStyle, Color, PaintOp};
use crate::render::page::PrintLayout;
use crate::render::paint::{ink_rgba, PaintConfig, Painter, TextPositioning};
use crate::render::{Canvas, FaceId, Family, FontBook, ImageSource, ImageStore, Rgba};
use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::io::Write as _;

/// Hard cap on pages, so a pathological document cannot produce an unbounded object table.
pub const MAX_PAGES: usize = 10_000;

/// Points per CSS px at scale 1 (96 px per inch, 72 points per inch).
pub const POINTS_PER_CSS_PX: f64 = 0.75;

/// Device px per CSS px for rasterised ops (192 dpi).
const RASTER_SCALE: f64 = 2.0;
/// Largest rasterised op, in device px. Above this at `RASTER_SCALE` the op is drawn at 1x, and
/// above it at 1x the write fails rather than allocate without bound.
const MAX_RASTER_PIXELS: f64 = 16.0 * 1024.0 * 1024.0;
/// Bezier control-point factor for a quarter circle.
const KAPPA: f64 = 0.552_284_75;

/// Page margins in points.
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

/// Why a PDF could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfError(pub String);

impl fmt::Display for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "pdf output failed: {}", self.0)
    }
}

impl std::error::Error for PdfError {}

/// What the page set looks like: paper, margins, print scale and the selected 0-based pages
/// (`None` = all). `build_pdf` prints them in the order given, which must be ascending and
/// without duplicates; [`select_pages`] makes that selection.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfGeometry {
    pub paper: PageSize,
    pub margins: Margins,
    pub scale: f64,
    pub pages: Option<Vec<usize>>,
}

/// Page geometry derived from [`PdfGeometry`], in points, with `page_h` in CSS px.
#[derive(Debug, Clone, Copy)]
struct Frame {
    /// Points per CSS px.
    k: f64,
    left: f64,
    bottom: f64,
    /// Content box size in points.
    width: f64,
    height: f64,
    /// CSS px per page slice.
    page_h: f64,
}

fn frame(geo: &PdfGeometry) -> Result<Frame, PdfError> {
    let scale = geo.scale;
    if !(scale.is_finite() && scale > 0.0) {
        return Err(PdfError("scale must be positive and finite".into()));
    }
    let paper = geo.paper;
    if !(paper.width_pt.is_finite() && paper.width_pt > 0.0)
        || !(paper.height_pt.is_finite() && paper.height_pt > 0.0)
    {
        return Err(PdfError("page size must be positive and finite".into()));
    }
    let m = geo.margins;
    if !(m.top_pt >= 0.0 && m.right_pt >= 0.0 && m.bottom_pt >= 0.0 && m.left_pt >= 0.0) {
        return Err(PdfError("margins must be non-negative".into()));
    }
    let width = paper.width_pt - m.left_pt - m.right_pt;
    let height = paper.height_pt - m.top_pt - m.bottom_pt;
    if !(width > 0.0 && height > 0.0) {
        return Err(PdfError("margins leave no printable area".into()));
    }
    let k = POINTS_PER_CSS_PX * scale;
    Ok(Frame {
        k,
        left: m.left_pt,
        bottom: m.bottom_pt,
        width,
        height,
        page_h: height / k,
    })
}

/// Number of pages a document `content_height` CSS px tall needs under `geo`.
pub fn page_count(content_height: u32, geo: &PdfGeometry) -> Result<usize, PdfError> {
    let f = frame(geo)?;
    if content_height == 0 {
        return Err(PdfError("document has no drawable height".into()));
    }
    let n = (f64::from(content_height) / f.page_h).ceil().max(1.0);
    if !n.is_finite() || n > MAX_PAGES as f64 {
        return Err(PdfError(format!(
            "document needs more than {MAX_PAGES} pages"
        )));
    }
    Ok(n as usize)
}

/// The 0-based pages of a `total`-page document a request prints, in document order, once each
/// (`MoliSpec.PrintPdf.selectPages`). The page `p` (1-based) is printed when some range names
/// it, and every page is printed when no range is given. Each step is `pdf_range_step`, so the
/// result is ascending, duplicate-free and inside `0..total` by construction.
pub fn select_pages(ranges: &[(u32, u32)], total: usize) -> Vec<usize> {
    let mut picked = Vec::new();
    for page in 1..=total {
        // `total` is at most MAX_PAGES, so the page number fits in u32.
        let page = page as u32;
        let mut named = ranges.is_empty();
        for &(first, last) in ranges {
            named = algebra::pdf_range_step(named, first, last, page);
        }
        if named {
            picked.push(page as usize - 1);
        }
    }
    picked
}

/// Build a PDF from a laid-out document. Text and rules are vector, images and other
/// raster-only ops are rasterised per op, and the result is serialised with a valid xref.
pub fn build_pdf(
    layout: &PrintLayout,
    images: &dyn ImageSource,
    geo: &PdfGeometry,
) -> Result<Vec<u8>, PdfError> {
    let book = FontBook::bundled()
        .ok_or_else(|| PdfError("bundled fonts are not compiled in".to_string()))?;
    let total = page_count(layout.content_height, geo)?;
    let selected: Vec<usize> = match &geo.pages {
        Some(pages) => {
            if let Some(&past) = pages.iter().find(|&&i| i >= total) {
                return Err(PdfError(format!(
                    "page {} is past the last page ({total})",
                    past + 1
                )));
            }
            if !pages.windows(2).all(|w| w[0] < w[1]) {
                return Err(PdfError(
                    "pages must be in document order, each once".into(),
                ));
            }
            pages.clone()
        }
        None => (0..total).collect(),
    };
    if selected.is_empty() {
        return Err(PdfError("no pages selected".into()));
    }
    let store = ImageStore::new(images);
    let mut w = Writer {
        book,
        store: &store,
        ops: &layout.ops,
        f: frame(geo)?,
        bg: layout.background,
        content: (
            f64::from(layout.content_width),
            f64::from(layout.content_height),
        ),
        fonts: BTreeMap::new(),
        alphas: BTreeSet::new(),
        forms: Vec::new(),
        rasters: Vec::new(),
        raster_of: HashMap::new(),
    };
    let mut streams = Vec::with_capacity(selected.len());
    for &p in &selected {
        streams.push(w.page_content(p)?);
    }
    assemble(&w, &streams, geo)
}

/// A rasterised op: the screen painter's output for it, placed at `(x, y, w, h)` CSS px.
struct Raster {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    px_w: u32,
    px_h: u32,
    /// Deflated RGB and alpha planes.
    rgb: Vec<u8>,
    alpha: Vec<u8>,
}

/// One open graphics level: a page, or an opacity group that becomes a form XObject.
struct Level {
    buf: Vec<u8>,
    /// `Some` for an opacity group that needs its own transparency group.
    alpha: Option<u8>,
    /// Clip paths opened in this level and not yet closed.
    open_clips: usize,
}

struct Writer<'a> {
    book: &'a FontBook,
    store: &'a ImageStore<'a>,
    ops: &'a [PaintOp],
    f: Frame,
    bg: Option<(Color, u8)>,
    /// Document content size in CSS px.
    content: (f64, f64),
    /// Glyphs used per face: glyph id to the characters it draws (several for a ligature).
    fonts: BTreeMap<FaceId, BTreeMap<u16, String>>,
    alphas: BTreeSet<u8>,
    /// Content of each opacity-group form XObject.
    forms: Vec<Vec<u8>>,
    rasters: Vec<Raster>,
    /// Raster index per op index (`None` when the op paints nothing).
    raster_of: HashMap<usize, Option<usize>>,
}

impl Writer<'_> {
    /// CSS px to page points: x runs right, y runs down the page slice `p`.
    fn pt(&self, p: usize, x: f64, y: f64) -> (f64, f64) {
        (
            self.f.left + self.f.k * x,
            self.f.bottom + self.f.height * (p as f64 + 1.0) - self.f.k * y,
        )
    }

    /// A closed rounded-rectangle path (`m`, `l`, `c`, `h` operators), CSS coordinates in.
    fn rr_path(&self, p: usize, x: f64, y: f64, w: f64, h: f64, r: f64) -> String {
        let r = r.clamp(0.0, (w.min(h) / 2.0).max(0.0));
        let k = r * KAPPA;
        let q = |px: f64, py: f64| {
            let (a, b) = self.pt(p, px, py);
            format!("{} {}", pdf_number(a), pdf_number(b))
        };
        let mut s = format!("{} m\n{} l\n", q(x + r, y), q(x + w - r, y));
        if r > 0.0 {
            s += &format!(
                "{} {} {} c\n",
                q(x + w - r + k, y),
                q(x + w, y + r - k),
                q(x + w, y + r)
            );
        }
        s += &format!("{} l\n", q(x + w, y + h - r));
        if r > 0.0 {
            s += &format!(
                "{} {} {} c\n",
                q(x + w, y + h - r + k),
                q(x + w - r + k, y + h),
                q(x + w - r, y + h)
            );
        }
        s += &format!("{} l\n", q(x + r, y + h));
        if r > 0.0 {
            s += &format!(
                "{} {} {} c\n",
                q(x + r - k, y + h),
                q(x, y + h - r + k),
                q(x, y + h - r)
            );
        }
        s += &format!("{} l\n", q(x, y + r));
        if r > 0.0 {
            s += &format!(
                "{} {} {} c\n",
                q(x, y + r - k),
                q(x + r - k, y),
                q(x + r, y)
            );
        }
        s += "h\n";
        s
    }

    /// Path through `pts` (CSS px), closed.
    fn poly_path(&self, p: usize, pts: &[(f64, f64)]) -> String {
        let mut s = String::new();
        for (i, &(x, y)) in pts.iter().enumerate() {
            let (a, b) = self.pt(p, x, y);
            let op = if i == 0 { "m" } else { "l" };
            s += &format!("{} {} {op}\n", pdf_number(a), pdf_number(b));
        }
        s += "h\n";
        s
    }

    /// The content stream of page `p`: the page clip, the background, then every op in the
    /// band in paint order.
    fn page_content(&mut self, p: usize) -> Result<Vec<u8>, PdfError> {
        let ops = self.ops;
        let lo = p as f64 * self.f.page_h;
        let hi = lo + self.f.page_h;
        let f = self.f;
        let mut head = format!(
            "q {} {} {} {} re W n\n",
            pdf_number(f.left),
            pdf_number(f.bottom),
            pdf_number(f.width),
            pdf_number(f.height)
        )
        .into_bytes();
        if let Some((c, a)) = self.bg {
            if a > 0 {
                let rgb = rgb_str(Rgba(c.0, c.1, c.2, a));
                self.begin_alpha(a, &mut head);
                head.extend_from_slice(
                    format!(
                        "{rgb} rg {} {} {} {} re f\n",
                        pdf_number(f.left),
                        pdf_number(f.bottom),
                        pdf_number(f.width),
                        pdf_number(f.height)
                    )
                    .as_bytes(),
                );
                self.end_alpha(a, &mut head);
            }
        }
        let mut levels = vec![Level {
            buf: head,
            alpha: None,
            open_clips: 0,
        }];
        let mut clips: Vec<usize> = Vec::new();
        for (i, op) in ops.iter().enumerate() {
            match op {
                PaintOp::PushClip { x, y, w, h, radius } => {
                    let top = levels.last_mut().expect("base level");
                    let path = self.rr_path(
                        p,
                        *x as f64,
                        *y as f64,
                        *w as f64,
                        *h as f64,
                        *radius as f64,
                    );
                    top.buf
                        .extend_from_slice(format!("q\n{path}W n\n").as_bytes());
                    top.open_clips += 1;
                    clips.push(i);
                }
                PaintOp::PopClip => {
                    let top = levels.last_mut().expect("base level");
                    if top.open_clips > 0 {
                        top.open_clips -= 1;
                        clips.pop();
                        top.buf.extend_from_slice(b"Q\n");
                    }
                }
                PaintOp::PushOpacity { alpha } => levels.push(Level {
                    buf: Vec::new(),
                    alpha: (*alpha < 255).then_some(*alpha),
                    open_clips: 0,
                }),
                PaintOp::PopOpacity => {
                    if levels.len() > 1 {
                        let lvl = levels.pop().expect("group level");
                        self.close_level(lvl, &mut levels, &mut clips);
                    }
                }
                other => {
                    if !in_band(other, lo, hi) {
                        continue;
                    }
                    let mut buf = std::mem::take(&mut levels.last_mut().expect("level").buf);
                    let res = self.emit(ops, i, other, p, &clips, &mut buf);
                    levels.last_mut().expect("level").buf = buf;
                    res?;
                }
            }
        }
        while levels.len() > 1 {
            let lvl = levels.pop().expect("group level");
            self.close_level(lvl, &mut levels, &mut clips);
        }
        let mut base = levels.pop().expect("base level");
        for _ in 0..base.open_clips {
            base.buf.extend_from_slice(b"Q\n");
        }
        base.buf.extend_from_slice(b"Q\n");
        Ok(base.buf)
    }

    /// Close an opacity group (or an unclosed clip level) into its parent level.
    fn close_level(&mut self, mut lvl: Level, levels: &mut [Level], clips: &mut Vec<usize>) {
        for _ in 0..lvl.open_clips {
            lvl.buf.extend_from_slice(b"Q\n");
        }
        clips.truncate(clips.len() - lvl.open_clips);
        if lvl.buf.is_empty() {
            return;
        }
        let parent = &mut levels.last_mut().expect("parent level").buf;
        match lvl.alpha {
            None => parent.extend_from_slice(&lvl.buf),
            Some(a) => {
                self.alphas.insert(a);
                let j = self.forms.len();
                self.forms.push(lvl.buf);
                parent.extend_from_slice(format!("q /A{a} gs /Fm{j} Do Q\n").as_bytes());
            }
        }
    }

    fn begin_alpha(&mut self, a: u8, buf: &mut Vec<u8>) {
        if a < 255 {
            self.alphas.insert(a);
            buf.extend_from_slice(format!("q /A{a} gs\n").as_bytes());
        }
    }

    fn end_alpha(&mut self, a: u8, buf: &mut Vec<u8>) {
        if a < 255 {
            buf.extend_from_slice(b"Q\n");
        }
    }

    fn emit(
        &mut self,
        ops: &[PaintOp],
        i: usize,
        op: &PaintOp,
        p: usize,
        clips: &[usize],
        buf: &mut Vec<u8>,
    ) -> Result<(), PdfError> {
        if raster_only(op) {
            return self.emit_raster(ops, i, p, clips, buf);
        }
        match op {
            PaintOp::FillRect {
                x,
                y,
                w,
                h,
                ink,
                radius,
            } => {
                let c = ink_rgba(ink);
                if c.3 > 0 {
                    let path = self.rr_path(
                        p,
                        *x as f64,
                        *y as f64,
                        *w as f64,
                        *h as f64,
                        *radius as f64,
                    );
                    self.begin_alpha(c.3, buf);
                    buf.extend_from_slice(format!("{} rg\n{path}f\n", rgb_str(c)).as_bytes());
                    self.end_alpha(c.3, buf);
                }
            }
            PaintOp::StrokeRect {
                x,
                y,
                w,
                h,
                ink,
                radius,
            } => {
                // One CSS px ring, as the screen painter draws it: outer minus inner outline.
                let c = ink_rgba(ink);
                if c.3 > 0 {
                    let (x, y, w, h, r) =
                        (*x as f64, *y as f64, *w as f64, *h as f64, *radius as f64);
                    let mut path = self.rr_path(p, x, y, w, h, r);
                    if w > 2.0 && h > 2.0 {
                        path += &self.rr_path(
                            p,
                            x + 1.0,
                            y + 1.0,
                            w - 2.0,
                            h - 2.0,
                            (r - 1.0).max(0.0),
                        );
                    }
                    self.begin_alpha(c.3, buf);
                    buf.extend_from_slice(format!("{} rg\n{path}f*\n", rgb_str(c)).as_bytes());
                    self.end_alpha(c.3, buf);
                }
            }
            PaintOp::Border {
                x,
                y,
                w,
                h,
                radius,
                widths,
                colors,
                styles,
            } => self.emit_border(
                p,
                (*x as f64, *y as f64, *w as f64, *h as f64, *radius as f64),
                widths.map(|v| v as f64),
                colors.map(|c| ink_rgba(&c)),
                *styles,
                buf,
            ),
            PaintOp::Polyline { pts, width, ink } => {
                let c = ink_rgba(ink);
                if c.3 > 0 && pts.len() >= 2 {
                    let pts: Vec<(f64, f64)> = pts
                        .iter()
                        .map(|&(x, y)| (f64::from(x), f64::from(y)))
                        .collect();
                    let mut path = String::new();
                    for (n, &(x, y)) in pts.iter().enumerate() {
                        let (a, b) = self.pt(p, x, y);
                        let op = if n == 0 { "m" } else { "l" };
                        path += &format!("{} {} {op}\n", pdf_number(a), pdf_number(b));
                    }
                    self.begin_alpha(c.3, buf);
                    buf.extend_from_slice(
                        format!(
                            "{} RG {} w 1 J 1 j\n{path}S\n",
                            rgb_str(c),
                            pdf_number(f64::from(*width) * self.f.k)
                        )
                        .as_bytes(),
                    );
                    self.end_alpha(c.3, buf);
                }
            }
            PaintOp::Run {
                x,
                baseline,
                s,
                px,
                face,
                ink,
                letter_spacing,
                ..
            } => self.emit_run(
                p,
                (*x, *baseline, *px, *face, *letter_spacing),
                s,
                ink_rgba(ink),
                buf,
            ),
            // `raster_only` ops returned above; state markers are handled by `page_content`.
            _ => {}
        }
        Ok(())
    }

    /// Per-side borders as filled polygons (solid) or dash rectangles (dashed, dotted), with the
    /// screen painter's period and on-length. A uniform solid border with a radius is a rounded
    /// ring. Non-uniform rounded borders never reach here (see [`raster_only`]).
    fn emit_border(
        &mut self,
        p: usize,
        (x, y, w, h, r): (f64, f64, f64, f64, f64),
        widths: [f64; 4],
        cols: [Rgba; 4],
        styles: [BorderStyle; 4],
        buf: &mut Vec<u8>,
    ) {
        let [wt, wr, wb, wl] = widths;
        if r > 0.0 {
            let c = cols[0];
            if c.3 == 0 {
                return;
            }
            let max_w = wt.max(wr).max(wb).max(wl);
            let (ix, iy, iw, ih) = (x + wl, y + wt, w - wl - wr, h - wt - wb);
            let mut path = self.rr_path(p, x, y, w, h, r);
            if iw > 0.0 && ih > 0.0 {
                path += &self.rr_path(p, ix, iy, iw, ih, (r - max_w).max(0.0));
            }
            self.begin_alpha(c.3, buf);
            buf.extend_from_slice(format!("{} rg\n{path}f*\n", rgb_str(c)).as_bytes());
            self.end_alpha(c.3, buf);
            return;
        }
        let sides: [Vec<(f64, f64)>; 4] = [
            vec![(x, y), (x + w, y), (x + w - wr, y + wt), (x + wl, y + wt)],
            vec![
                (x + w, y),
                (x + w, y + h),
                (x + w - wr, y + h - wb),
                (x + w - wr, y + wt),
            ],
            vec![
                (x + w, y + h),
                (x, y + h),
                (x + wl, y + h - wb),
                (x + w - wr, y + h - wb),
            ],
            vec![(x, y + h), (x, y), (x + wl, y + wt), (x + wl, y + h - wb)],
        ];
        for side in 0..4 {
            let c = cols[side];
            let width = widths[side];
            if c.3 == 0 || width <= 0.0 || styles[side] == BorderStyle::None {
                continue;
            }
            let rgb = rgb_str(c);
            self.begin_alpha(c.3, buf);
            match styles[side] {
                BorderStyle::Solid | BorderStyle::None => {
                    let path = self.poly_path(p, &sides[side]);
                    buf.extend_from_slice(format!("{rgb} rg\n{path}f\n").as_bytes());
                }
                BorderStyle::Dashed | BorderStyle::Dotted => {
                    let dashed = styles[side] == BorderStyle::Dashed;
                    let wd = width.max(1.0);
                    let (period, on) = if dashed {
                        (4.0 * wd, 2.5 * wd)
                    } else {
                        (2.0 * wd, wd)
                    };
                    let horizontal = side == 0 || side == 2;
                    let len = if horizontal { w } else { h };
                    let mut a = 0.0;
                    while a < len {
                        let b = (a + on).min(len);
                        let (rx, ry, rw, rh) = match side {
                            0 => (x + a, y, b - a, wt),
                            1 => (x + w - wr, y + a, wr, b - a),
                            2 => (x + a, y + h - wb, b - a, wb),
                            _ => (x, y + a, wl, b - a),
                        };
                        let path = self.rr_path(p, rx, ry, rw, rh, 0.0);
                        buf.extend_from_slice(format!("{rgb} rg\n{path}f\n").as_bytes());
                        a += period;
                    }
                }
            }
            self.end_alpha(c.3, buf);
        }
    }

    /// Text: one `TJ` per run, glyphs as two-byte glyph ids, pen moves from kerning and
    /// letter-spacing as adjustments.
    fn emit_run(
        &mut self,
        p: usize,
        (x, baseline, px, face, ls): (i64, i64, i64, FaceId, i64),
        s: &str,
        c: Rgba,
        buf: &mut Vec<u8>,
    ) {
        if c.3 == 0 || px <= 0 {
            return;
        }
        let book = self.book;
        // The same shaped run the painter draws and the measurer measures.
        let run = book.shape_run(face, FontBook::size64(px), s, ls.saturating_mul(64));
        if run.glyphs.is_empty() {
            return;
        }
        let used = self.fonts.entry(face).or_default();
        for g in &run.glyphs {
            used.entry(g.gid)
                .or_insert_with(|| g.chars.iter().collect());
        }
        let size = pdf_number(px as f64 * self.f.k);
        let (px_x, px_y) = self.pt(p, x as f64, baseline as f64);
        let mut body = String::new();
        if run.glyphs.iter().any(|g| g.rise != 0) {
            // A raised mark cannot be placed by `TJ`: each glyph gets its own position.
            for g in &run.glyphs {
                let (gx, gy) = self.pt(
                    p,
                    x as f64 + g.x as f64 / 64.0,
                    baseline as f64 - g.rise as f64 / 64.0,
                );
                body += &format!(
                    "1 0 0 1 {} {} Tm <{:04X}> Tj\n",
                    pdf_number(gx),
                    pdf_number(gy),
                    g.gid
                );
            }
        } else {
            // The viewer advances each glyph by its `/W` width, exactly as written. The gap from
            // that advance to the next shaped pen is a `TJ` adjustment in thousandths of an em
            // (`px` CSS px is 64 * px 1/64 px units), so the pens land where the run put them.
            let k64 = px as f64 * 64.0;
            let font = &book.face(face).expect("the run's face").font;
            let upem = font.units_per_em();
            let mut tj = String::new();
            for (i, g) in run.glyphs.iter().enumerate() {
                if i > 0 {
                    let prev = &run.glyphs[i - 1];
                    let viewer_em = pdf_advance_em(font.advance_units(prev.gid), upem);
                    let delta_em = (g.x - prev.x) as f64 * 1000.0 / k64 - viewer_em;
                    let adj = -delta_em;
                    if adj != 0.0 {
                        tj += &pdf_number(adj);
                    }
                }
                tj += &format!("<{:04X}>", g.gid);
            }
            body = format!(
                "1 0 0 1 {} {} Tm [{tj}] TJ ",
                pdf_number(px_x),
                pdf_number(px_y)
            );
        }
        self.begin_alpha(c.3, buf);
        buf.extend_from_slice(
            format!("BT /F{face} {size} Tf {} rg\n{body}ET\n", rgb_str(c)).as_bytes(),
        );
        self.end_alpha(c.3, buf);
    }

    /// Rasterise one op with the screen painter (under the clips that were open at that point)
    /// and emit it as an image at its place on this page.
    fn emit_raster(
        &mut self,
        ops: &[PaintOp],
        i: usize,
        p: usize,
        clips: &[usize],
        buf: &mut Vec<u8>,
    ) -> Result<(), PdfError> {
        let cached = match self.raster_of.get(&i) {
            Some(v) => *v,
            None => {
                let idx = match self.rasterize(ops, i, clips)? {
                    Some(r) => {
                        self.rasters.push(r);
                        Some(self.rasters.len() - 1)
                    }
                    None => None,
                };
                self.raster_of.insert(i, idx);
                idx
            }
        };
        if let Some(j) = cached {
            let (x, y, w, h) = {
                let r = &self.rasters[j];
                (r.x, r.y, r.w, r.h)
            };
            let k = self.f.k;
            let (left, top) = self.pt(p, x, y);
            let (wp, hp) = (k * w, k * h);
            buf.extend_from_slice(
                format!(
                    "q {} 0 0 {} {} {} cm /Im{j} Do Q\n",
                    pdf_number(wp),
                    pdf_number(hp),
                    pdf_number(left),
                    pdf_number(top - hp)
                )
                .as_bytes(),
            );
        }
        Ok(())
    }

    fn rasterize(
        &self,
        ops: &[PaintOp],
        i: usize,
        clips: &[usize],
    ) -> Result<Option<Raster>, PdfError> {
        let Some((x0, y0, x1, y1)) = ops[i].bounds() else {
            return Ok(None);
        };
        let pad = 2.0;
        let bx0 = (x0 as f64 - pad).max(0.0);
        let by0 = (y0 as f64 - pad).max(0.0);
        let bx1 = (x1 as f64 + pad).min(self.content.0);
        let by1 = (y1 as f64 + pad).min(self.content.1);
        if bx1 <= bx0 || by1 <= by0 {
            return Ok(None);
        }
        let (bw, bh) = (bx1 - bx0, by1 - by0);
        let mut s = RASTER_SCALE;
        if bw * bh * s * s > MAX_RASTER_PIXELS {
            s = 1.0;
        }
        if bw * bh * s * s > MAX_RASTER_PIXELS {
            return Err(PdfError(format!(
                "raster layer of {}x{} px exceeds the limit",
                bw.ceil(),
                bh.ceil()
            )));
        }
        let pw = (bw * s).ceil() as u32;
        let ph = (bh * s).ceil() as u32;
        let canvas = Canvas::new(0, 0, pw as i32, ph as i32, Rgba(0, 0, 0, 0));
        let mut painter = Painter::new(
            PaintConfig {
                scale: s as f32,
                origin: ((bx0 * s) as f32, (by0 * s) as f32),
                fonts: Some(self.book),
                images: Some(self.store),
                positioning: TextPositioning::Quarter,
            },
            canvas,
        );
        let mut list: Vec<PaintOp> = clips.iter().map(|&j| ops[j].clone()).collect();
        list.push(ops[i].clone());
        painter.paint_all(&list);
        let rgba = painter.into_canvas().to_rgba8();
        let n = (pw as usize) * (ph as usize);
        let mut rgb = Vec::with_capacity(n * 3);
        let mut alpha = Vec::with_capacity(n);
        for px in rgba.chunks_exact(4) {
            rgb.extend_from_slice(&px[..3]);
            alpha.push(px[3]);
        }
        Ok(Some(Raster {
            x: bx0,
            y: by0,
            w: f64::from(pw) / s,
            h: f64::from(ph) / s,
            px_w: pw,
            px_h: ph,
            rgb: deflate(&rgb)?,
            alpha: deflate(&alpha)?,
        }))
    }
}

/// Ops the vector writer cannot draw exactly and leaves to the screen painter.
fn raster_only(op: &PaintOp) -> bool {
    match op {
        PaintOp::Gradient { .. }
        | PaintOp::Image { .. }
        | PaintOp::Shadow { .. }
        | PaintOp::Text { .. } => true,
        PaintOp::Border {
            radius,
            colors,
            styles,
            ..
        } => {
            let c0 = ink_rgba(&colors[0]);
            let uniform = colors.iter().all(|c| ink_rgba(c) == c0)
                && styles.iter().all(|s| *s == BorderStyle::Solid);
            *radius > 0 && !uniform
        }
        PaintOp::Polyline { pts, .. } => pts.len() < 2,
        _ => false,
    }
}

/// Whether an op's bounds meet the page band `[lo, hi]` CSS px (padded for glyph overshoot).
fn in_band(op: &PaintOp, lo: f64, hi: f64) -> bool {
    let Some((_, y0, _, y1)) = op.bounds() else {
        return false;
    };
    let pad = match op {
        PaintOp::Run { px, .. } => *px as f64 + 2.0,
        _ => 2.0,
    };
    y1 as f64 + pad >= lo && y0 as f64 - pad <= hi
}

/// The page-tree, font, graphics-state, image and form objects, then one page plus its content
/// stream per selected page, serialised with the xref table.
fn assemble(w: &Writer<'_>, streams: &[Vec<u8>], geo: &PdfGeometry) -> Result<Vec<u8>, PdfError> {
    let f = w.f;
    let (pw, ph) = (
        pdf_number(geo.paper.width_pt),
        pdf_number(geo.paper.height_pt),
    );

    // Numbering plan: 1 catalog, 2 pages, 3 shared resources, then the rest in order.
    let mut next = 4usize;
    let font_base: Vec<(FaceId, usize)> = w
        .fonts
        .keys()
        .map(|&face| {
            let base = next;
            next += 5;
            (face, base)
        })
        .collect();
    let gs_num: Vec<(u8, usize)> = w
        .alphas
        .iter()
        .map(|&a| {
            next += 1;
            (a, next - 1)
        })
        .collect();
    let image_num: Vec<usize> = (0..w.rasters.len())
        .map(|_| {
            next += 2;
            next - 2
        })
        .collect();
    let form_num: Vec<usize> = (0..w.forms.len())
        .map(|_| {
            next += 1;
            next - 1
        })
        .collect();
    let page_num: Vec<(usize, usize)> = (0..streams.len())
        .map(|_| {
            next += 2;
            (next - 2, next - 1)
        })
        .collect();
    let count = next - 1;
    let mut objs: Vec<Vec<u8>> = vec![Vec::new(); count];

    let kids: Vec<String> = page_num.iter().map(|(p, _)| format!("{p} 0 R")).collect();
    objs[0] = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
    objs[1] = format!(
        "<< /Type /Pages /Kids [{}] /Count {}>>",
        kids.join(" "),
        streams.len()
    )
    .into_bytes();

    let mut res = String::from("<< /Font <<");
    for (face, base) in &font_base {
        res += &format!(" /F{face} {base} 0 R");
    }
    res += " >> /ExtGState <<";
    for (a, n) in &gs_num {
        res += &format!(" /A{a} {n} 0 R");
    }
    res += " >> /XObject <<";
    for (j, n) in image_num.iter().enumerate() {
        res += &format!(" /Im{j} {n} 0 R");
    }
    for (j, n) in form_num.iter().enumerate() {
        res += &format!(" /Fm{j} {n} 0 R");
    }
    res += " >> >>";
    objs[2] = res.into_bytes();

    for (face, base) in &font_base {
        let bodies = font_objects(w.book, *face, &w.fonts[face], *base)?;
        for (k, body) in bodies.into_iter().enumerate() {
            objs[base - 1 + k] = body;
        }
    }
    for (a, n) in &gs_num {
        let v = pdf_number(f64::from(*a) / 255.0);
        objs[n - 1] = format!("<< /Type /ExtGState /CA {v} /ca {v} >>").into_bytes();
    }
    for (j, r) in w.rasters.iter().enumerate() {
        let n = image_num[j];
        let smask = stream(
            &format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray \
                 /BitsPerComponent 8 /Filter /FlateDecode",
                r.px_w, r.px_h
            ),
            &r.alpha,
        );
        objs[n] = smask;
        objs[n - 1] = stream(
            &format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB \
                 /BitsPerComponent 8 /Filter /FlateDecode /SMask {} 0 R",
                r.px_w,
                r.px_h,
                n + 1
            ),
            &r.rgb,
        );
    }
    for (j, form) in w.forms.iter().enumerate() {
        let z = deflate(form)?;
        objs[form_num[j] - 1] = stream(
            &format!(
                "/Type /XObject /Subtype /Form /BBox [{} {} {} {}] \
                 /Group << /S /Transparency /CS /DeviceRGB >> /Resources 3 0 R /Filter /FlateDecode",
                pdf_number(f.left),
                pdf_number(f.bottom),
                pdf_number(f.left + f.width),
                pdf_number(f.bottom + f.height)
            ),
            &z,
        );
    }
    for (k, &(page, content)) in page_num.iter().enumerate() {
        let z = deflate(&streams[k])?;
        objs[content - 1] = stream("/Filter /FlateDecode", &z);
        objs[page - 1] = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw} {ph}] /Resources 3 0 R /Contents {content} 0 R >>"
        )
        .into_bytes();
    }
    Ok(serialize(&objs)?)
}

/// The five objects of one embedded face, numbered `base..base + 5`: the Type0 font, its
/// CIDFontType2 descendant, the descriptor, the `FontFile2` program and the `ToUnicode` CMap.
fn font_objects(
    book: &FontBook,
    face: FaceId,
    glyphs: &BTreeMap<u16, String>,
    base: usize,
) -> Result<Vec<Vec<u8>>, PdfError> {
    let fc = book
        .face(face)
        .ok_or_else(|| PdfError(format!("no font face {face}")))?;
    let font = &fc.font;
    let upem = f64::from(font.units_per_em());
    let style = match (fc.bold, fc.italic) {
        (false, false) => "Regular",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (true, true) => "BoldItalic",
    };
    let family = match fc.family {
        Family::Sans => "Sans",
        Family::Serif => "Serif",
        Family::Mono => "Mono",
    };
    let name = format!("Webfold{family}-{style}");
    let widths: Vec<String> = glyphs
        .keys()
        .map(|&gid| {
            let adv = f64::from(font.advance_units(gid)) * 1000.0 / upem;
            format!("{gid} [{}]", pdf_number(adv))
        })
        .collect();
    let (ascent, descent, _) = font.vertical_metrics();
    let mut flags = 32u32;
    if family == "Serif" {
        flags |= 2;
    }
    if family == "Mono" {
        flags |= 1;
    }
    if fc.italic {
        flags |= 64;
    }
    let file = deflate(font.data())?;
    let cmap = to_unicode_cmap(glyphs);
    let cmap_z = deflate(cmap.as_bytes())?;
    Ok(vec![
        format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H \
             /DescendantFonts [{} 0 R] /ToUnicode {} 0 R >>",
            base + 1,
            base + 4
        )
        .into_bytes(),
        format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
             /FontDescriptor {} 0 R /DW 1000 /W [{}] /CIDToGIDMap /Identity >>",
            base + 2,
            widths.join(" ")
        )
        .into_bytes(),
        format!(
            "<< /Type /FontDescriptor /FontName /{name} /Flags {flags} \
             /FontBBox [0 -250 1100 1000] /ItalicAngle 0 /Ascent {} /Descent {} \
             /CapHeight 700 /StemV 80 /FontFile2 {} 0 R >>",
            pdf_number(f64::from(ascent) * 1000.0 / upem),
            pdf_number(f64::from(descent) * 1000.0 / upem),
            base + 3
        )
        .into_bytes(),
        stream(
            &format!("/Length1 {} /Filter /FlateDecode", font.data().len()),
            &file,
        ),
        stream("/Filter /FlateDecode", &cmap_z),
    ])
}

/// A `ToUnicode` CMap mapping each used glyph id to its character (UTF-16BE, surrogate pairs
/// for code points above the BMP), in blocks of at most 100 as the CMap grammar allows.
fn to_unicode_cmap(glyphs: &BTreeMap<u16, String>) -> String {
    let mut s = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange <0000> <FFFF> endcodespacerange\n",
    );
    let entries: Vec<(u16, &str)> = glyphs.iter().map(|(&g, c)| (g, c.as_str())).collect();
    for block in entries.chunks(100) {
        s += &format!("{} beginbfchar\n", block.len());
        for &(gid, text) in block {
            let hex: String = text.encode_utf16().map(|u| format!("{u:04X}")).collect();
            s += &format!("<{gid:04X}> <{hex}>\n");
        }
        s += "endbfchar\n";
    }
    s += "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n";
    s
}

/// A stream object: `dict` entries, the byte length, then the data.
fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

fn rgb_str(c: Rgba) -> String {
    format!(
        "{} {} {}",
        pdf_number(f64::from(c.0) / 255.0),
        pdf_number(f64::from(c.1) / 255.0),
        pdf_number(f64::from(c.2) / 255.0)
    )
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

/// The advance of a glyph in thousandths of an em, as the `/W` array writes it (`pdf_number`),
/// so the `TJ` adjustments and the viewer's advances are one value.
fn pdf_advance_em(units: u16, upem: u16) -> f64 {
    let em = f64::from(units) * 1000.0 / f64::from(upem);
    pdf_number(em).parse().unwrap_or(0.0)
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
mod tests;
