// Copyright 2024 — Ptyktos Holdings
//! The page renderer: `Document` -> deterministic PNG/JPEG.
//!
//! [`render_page`] is the one entry point a CDP `Page.captureScreenshot` (or any caller) needs:
//! it lays the document out with the rich layout mode against the bundled fonts, paints it with
//! the deterministic [`Painter`], and encodes. Claim scope: **stable webfold-rendered
//! regression** (identical input -> identical bytes), never "matches Chrome".

use super::canvas::{Canvas, Rgba};
use super::fontbook::FontBook;
use super::images::{ImageSource, ImageStore, NoImages};
use super::paint::{PaintConfig, Painter, TextPositioning};
use crate::css::Stylesheet;
use crate::dom::Document;
use crate::layout::{
    layout_with, AnimationMode, Color, Ink, LayoutOptions, PaintOp, RichEnv, TextMeasure,
};

pub use super::ScreenshotFormat;

/// Width of the classic page scrollbar, in CSS px.
pub const SCROLLBAR_WIDTH: i64 = 15;

/// Page background behind the document (before any `body` background paints over it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Background {
    /// Opaque RGBA (alpha is honoured: a translucent colour yields a translucent PNG).
    Opaque(Rgba),
    /// Fully transparent (CDP `Emulation.setDefaultBackgroundColorOverride` with alpha 0).
    Transparent,
}

/// A capture rectangle in CSS pixels, page coordinates (CDP `clip` without `scale`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clip {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Stabilisation switches. The defaults are what a regression run wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stabilize {
    /// Do not draw the text caret in `autofocus` fields (default: hidden).
    pub hide_caret: bool,
    /// Do not draw or reserve space for scrollbars (default: hidden).
    pub hide_scrollbars: bool,
    /// Which animation frame to show (default: the settled end state).
    pub animations: AnimationMode,
    /// Horizontal glyph positioning.
    pub text_positioning: TextPositioning,
}

impl Default for Stabilize {
    fn default() -> Self {
        Stabilize {
            hide_caret: true,
            hide_scrollbars: true,
            animations: AnimationMode::Settled,
            text_positioning: TextPositioning::Quarter,
        }
    }
}

/// Hard output caps; exceeding either is [`RenderError::ContentTooLarge`], never a silent clamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderLimits {
    /// Maximum width or height of the output in device pixels (Chrome's own cap is 16384).
    pub max_dimension: u32,
    /// Maximum output area in device pixels (a 64 Mpx RGBA canvas is 256 MiB).
    pub max_pixels: u64,
}

impl Default for RenderLimits {
    fn default() -> Self {
        RenderLimits {
            max_dimension: 16_384,
            max_pixels: 64 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RenderOptions {
    /// Layout viewport in CSS px.
    pub viewport_w: u32,
    pub viewport_h: u32,
    /// CSS px -> device px (CDP `Emulation.setDeviceMetricsOverride.deviceScaleFactor`).
    pub device_scale_factor: f32,
    /// Grow the capture to the document's full content size (`captureBeyondViewport`).
    pub full_page: bool,
    /// Capture only this CSS-px rectangle (page coordinates).
    pub clip: Option<Clip>,
    /// Extra output scale on top of `device_scale_factor` (CDP `clip.scale`).
    pub scale: f32,
    pub background: Background,
    pub format: ScreenshotFormat,
    /// JPEG quality `0..=100` (ignored for PNG).
    pub quality: Option<u8>,
    pub stabilize: Stabilize,
    pub limits: RenderLimits,
    /// The element (document index) holding focus: it matches `:focus`/`:focus-visible` and gets the user-agent focus ring
    /// unless the page styles its `outline`.
    pub focus: Option<usize>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            viewport_w: 1920,
            viewport_h: 1080,
            device_scale_factor: 1.0,
            full_page: false,
            clip: None,
            scale: 1.0,
            background: Background::Opaque(Rgba::WHITE),
            format: ScreenshotFormat::Png,
            quality: None,
            stabilize: Stabilize::default(),
            limits: RenderLimits::default(),
            focus: None,
        }
    }
}

/// A finished screenshot.
#[derive(Debug, Clone)]
pub struct Screenshot {
    pub bytes: Vec<u8>,
    pub format: ScreenshotFormat,
    /// Actual output size in device pixels.
    pub pixel_width: u32,
    pub pixel_height: u32,
    /// True document content size in CSS px (never smaller than the viewport).
    pub content_width: u32,
    pub content_height: u32,
    /// The CSS-px rectangle that was captured.
    pub captured: Clip,
    /// Images that could not be loaded or decoded, as `(url label, reason)`.
    pub image_errors: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    InvalidOptions(String),
    /// The requested capture would exceed [`RenderLimits`].
    ContentTooLarge {
        width: u64,
        height: u64,
        max_dimension: u32,
        max_pixels: u64,
    },
    /// The clip (or viewport) has no area.
    EmptyCapture,
    /// Built without the `bundled-fonts` feature: there is no font to render text with.
    FontsUnavailable,
    Encode(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::InvalidOptions(m) => write!(f, "invalid render options: {m}"),
            RenderError::ContentTooLarge {
                width,
                height,
                max_dimension,
                max_pixels,
            } => write!(
                f,
                "capture of {width}x{height} px exceeds the limit ({max_dimension} px per side, {max_pixels} px total)"
            ),
            RenderError::EmptyCapture => write!(f, "capture rectangle has no area"),
            RenderError::FontsUnavailable => {
                write!(f, "bundled fonts are not compiled in (feature `bundled-fonts`)")
            }
            RenderError::Encode(m) => write!(f, "image encode failed: {m}"),
        }
    }
}

impl std::error::Error for RenderError {}

/// `Page.getLayoutMetrics` facts, from the same layout the screenshot uses.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutMetrics {
    pub layout_viewport: (u32, u32),
    /// `(page_x, page_y, width, height)` — the visual viewport at scroll 0, scale 1.
    pub visual_viewport: (f64, f64, f64, f64),
    /// True content size in CSS px.
    pub content_size: (u32, u32),
}

impl TextMeasure for FontBook {
    fn resolve_face(&self, family: &str, weight: u16, italic: bool) -> u8 {
        self.resolve(family, weight, italic)
    }
    fn advance(&self, face: u8, px: f32, text: &str) -> f32 {
        FontBook::advance(self, face, px, text)
    }
    fn advance_spaced(&self, face: u8, px: f32, text: &str, ls: i64) -> f32 {
        FontBook::advance_spaced(self, face, px, text, ls)
    }
    fn line_metrics(&self, face: u8, px: f32) -> (i64, i64, i64) {
        let m = FontBook::line_metrics(self, face, px);
        (m.ascent, m.descent, m.line_gap)
    }
}

fn validate(opts: &RenderOptions) -> Result<(), RenderError> {
    let bad = |m: &str| Err(RenderError::InvalidOptions(m.to_string()));
    if opts.viewport_w == 0 || opts.viewport_h == 0 {
        return bad("viewport must be non-empty");
    }
    if !(opts.device_scale_factor > 0.0 && opts.device_scale_factor <= 8.0) {
        return bad("device_scale_factor must be in (0, 8]");
    }
    if !(opts.scale > 0.0 && opts.scale <= 8.0) {
        return bad("scale must be in (0, 8]");
    }
    if let Some(c) = opts.clip {
        if !(c.x.is_finite() && c.y.is_finite() && c.width.is_finite() && c.height.is_finite()) {
            return bad("clip must be finite");
        }
    }
    if let Some(q) = opts.quality {
        if q > 100 {
            return bad("quality must be 0..=100");
        }
    }
    Ok(())
}

struct Laid {
    ops: Vec<PaintOp>,
    content: (i64, i64),
    canvas_bg: Option<(Color, u8)>,
}

fn run_layout(
    doc: &Document,
    sheet: Option<&Stylesheet>,
    env: &RichEnv<'_>,
    vw: i64,
    vh: i64,
    full_page: bool,
    reserve_scrollbar: bool,
) -> Laid {
    let go = |w: i64| {
        layout_with(
            doc,
            &LayoutOptions {
                viewport_w: w,
                viewport_h: vh,
                rich: Some(env),
                extra_sheet: sheet,
            },
        )
    };
    let mut l = go(vw);
    let mut content = l.content_size(vw, vh);
    if reserve_scrollbar && !full_page && content.1 > vh {
        // The page scrolls: a classic scrollbar steals its width from the layout viewport.
        l = go((vw - SCROLLBAR_WIDTH).max(1));
        content = l.content_size(vw, vh);
        content.0 = vw;
        let th = vh;
        let thumb = ((th * th) / content.1.max(1)).clamp(20.min(th), th);
        l.ops.push(PaintOp::FillRect {
            x: vw - SCROLLBAR_WIDTH,
            y: 0,
            w: SCROLLBAR_WIDTH,
            h: th,
            ink: Ink::Custom(Color(241, 241, 241)),
            radius: 0,
        });
        l.ops.push(PaintOp::FillRect {
            x: vw - SCROLLBAR_WIDTH + 2,
            y: 2,
            w: SCROLLBAR_WIDTH - 4,
            h: (thumb - 4).max(0),
            ink: Ink::Custom(Color(193, 193, 193)),
            radius: (SCROLLBAR_WIDTH - 4) / 2,
        });
    }
    Laid {
        ops: l.ops,
        content,
        canvas_bg: l.canvas_bg,
    }
}

/// `Page.getLayoutMetrics`: the true content size and viewports.
pub fn layout_metrics(
    doc: &Document,
    sheet: Option<&Stylesheet>,
    images: &dyn ImageSource,
    opts: &RenderOptions,
) -> Result<LayoutMetrics, RenderError> {
    validate(opts)?;
    let book = FontBook::bundled().ok_or(RenderError::FontsUnavailable)?;
    let store = ImageStore::new(images);
    let env = RichEnv {
        text: book,
        images: &store,
        animation: opts.stabilize.animations,
        scrollbar_w: if opts.stabilize.hide_scrollbars {
            0
        } else {
            SCROLLBAR_WIDTH
        },
        caret: !opts.stabilize.hide_caret,
    };
    let laid = run_layout(
        doc,
        sheet,
        &env,
        opts.viewport_w as i64,
        opts.viewport_h as i64,
        opts.full_page,
        !opts.stabilize.hide_scrollbars,
    );
    Ok(LayoutMetrics {
        layout_viewport: (opts.viewport_w, opts.viewport_h),
        visual_viewport: (0.0, 0.0, opts.viewport_w as f64, opts.viewport_h as f64),
        content_size: (laid.content.0 as u32, laid.content.1 as u32),
    })
}

/// A document laid out for `Page.printToPDF`: the paint-op list [`render_page`] paints, kept as
/// vector data so the PDF writer can draw text and rules as text and paths.
#[derive(Debug, Clone)]
pub struct PrintLayout {
    pub ops: Vec<PaintOp>,
    /// Document content size in CSS px (never smaller than the layout viewport).
    pub content_width: u32,
    pub content_height: u32,
    /// Canvas background from the root or `body`, as `(colour, alpha)`.
    pub background: Option<(Color, u8)>,
}

/// Lay `doc` out at `viewport_w` x `viewport_h` CSS px with the same settings `render_page`
/// uses for a full-page capture (no scrollbar, no caret, settled animations).
pub fn layout_for_print(
    doc: &Document,
    images: &dyn ImageSource,
    viewport_w: u32,
    viewport_h: u32,
) -> Result<PrintLayout, RenderError> {
    let book = FontBook::bundled().ok_or(RenderError::FontsUnavailable)?;
    let store = ImageStore::new(images);
    let env = RichEnv {
        text: book,
        images: &store,
        animation: AnimationMode::Settled,
        scrollbar_w: 0,
        caret: false,
    };
    let laid = run_layout(
        doc,
        None,
        &env,
        i64::from(viewport_w),
        i64::from(viewport_h),
        true,
        false,
    );
    Ok(PrintLayout {
        ops: laid.ops,
        content_width: laid.content.0.max(0) as u32,
        content_height: laid.content.1.max(0) as u32,
        background: laid.canvas_bg,
    })
}

/// Render `doc` with no external images (`data:` URLs still work).
pub fn render_page(
    doc: &Document,
    sheet: Option<&Stylesheet>,
    opts: &RenderOptions,
) -> Result<Screenshot, RenderError> {
    render_page_with_images(doc, sheet, &NoImages, opts)
}

/// Render `doc`, fetching `<img>` / `background-image` bytes from `images`.
///
/// `sheet` is an optional extra author stylesheet (e.g. a fetched `<link rel=stylesheet>`) that
/// sorts before the document's own `<style>` blocks.
pub fn render_page_with_images(
    doc: &Document,
    sheet: Option<&Stylesheet>,
    images: &dyn ImageSource,
    opts: &RenderOptions,
) -> Result<Screenshot, RenderError> {
    crate::layout::with_focus(opts.focus, || render_page_inner(doc, sheet, images, opts))
}

fn render_page_inner(
    doc: &Document,
    sheet: Option<&Stylesheet>,
    images: &dyn ImageSource,
    opts: &RenderOptions,
) -> Result<Screenshot, RenderError> {
    validate(opts)?;
    let book = FontBook::bundled().ok_or(RenderError::FontsUnavailable)?;
    let store = ImageStore::new(images);
    let env = RichEnv {
        text: book,
        images: &store,
        animation: opts.stabilize.animations,
        scrollbar_w: if opts.stabilize.hide_scrollbars {
            0
        } else {
            SCROLLBAR_WIDTH
        },
        caret: !opts.stabilize.hide_caret,
    };
    let (vw, vh) = (opts.viewport_w as i64, opts.viewport_h as i64);
    let laid = run_layout(
        doc,
        sheet,
        &env,
        vw,
        vh,
        opts.full_page,
        !opts.stabilize.hide_scrollbars,
    );

    // Capture rectangle in CSS px.
    let rect = match opts.clip {
        Some(c) => c,
        None if opts.full_page => Clip {
            x: 0.0,
            y: 0.0,
            width: laid.content.0 as f64,
            height: laid.content.1 as f64,
        },
        None => Clip {
            x: 0.0,
            y: 0.0,
            width: vw as f64,
            height: vh as f64,
        },
    };
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return Err(RenderError::EmptyCapture);
    }
    let s = opts.device_scale_factor * opts.scale;
    let out_w = (rect.width * s as f64).round();
    let out_h = (rect.height * s as f64).round();
    if out_w < 1.0 || out_h < 1.0 {
        return Err(RenderError::EmptyCapture);
    }
    let lim = opts.limits;
    if out_w > lim.max_dimension as f64
        || out_h > lim.max_dimension as f64
        || out_w * out_h > lim.max_pixels as f64
    {
        return Err(RenderError::ContentTooLarge {
            width: out_w as u64,
            height: out_h as u64,
            max_dimension: lim.max_dimension,
            max_pixels: lim.max_pixels,
        });
    }
    let (pw, ph) = (out_w as u32, out_h as u32);
    let fill = match opts.background {
        Background::Opaque(c) => c,
        Background::Transparent => Rgba::TRANSPARENT,
    };
    let canvas = Canvas::new(0, 0, pw as i32, ph as i32, fill);
    let mut painter = Painter::new(
        PaintConfig {
            scale: s,
            origin: (rect.x as f32 * s, rect.y as f32 * s),
            fonts: Some(book),
            images: Some(&store),
            positioning: opts.stabilize.text_positioning,
        },
        canvas,
    );
    // The root/body background paints the whole canvas.
    if let Some((c, a)) = laid.canvas_bg {
        painter.paint_all(&[PaintOp::FillRect {
            x: rect.x.floor() as i64 - 1,
            y: rect.y.floor() as i64 - 1,
            w: (rect.width.ceil() as i64) + 3,
            h: (rect.height.ceil() as i64) + 3,
            ink: if a == 255 {
                Ink::Custom(c)
            } else {
                Ink::Rgba(c, a)
            },
            radius: 0,
        }]);
    }
    painter.paint_all(&laid.ops);
    let canvas = painter.into_canvas();
    let rgba = canvas.to_rgba8();
    let transparent = rgba.chunks_exact(4).any(|p| p[3] != 255);
    let bytes = match opts.format {
        ScreenshotFormat::Png => transcode::png::encode(pw, ph, &rgba, transparent),
        ScreenshotFormat::Jpeg => {
            // JPEG has no alpha: flatten over white.
            let mut flat = rgba.clone();
            for p in flat.chunks_exact_mut(4) {
                let a = p[3] as u32;
                for c in &mut p[..3] {
                    *c = ((*c as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
                }
                p[3] = 255;
            }
            transcode::jpeg::encode(pw, ph, &flat, opts.quality.unwrap_or(80) as u32)
        }
    }
    .map_err(RenderError::Encode)?;
    Ok(Screenshot {
        bytes,
        format: opts.format,
        pixel_width: pw,
        pixel_height: ph,
        content_width: laid.content.0.max(0) as u32,
        content_height: laid.content.1.max(0) as u32,
        captured: rect,
        image_errors: store
            .errors()
            .into_iter()
            .map(|(u, e)| (u, e.to_string()))
            .collect(),
    })
}
