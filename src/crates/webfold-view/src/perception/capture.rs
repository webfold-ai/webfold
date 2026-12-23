//! Region-scoped capture, from the render path the engine already has.
//!
//! This is [`crate::render::render_page`] with a clip: the same layout, paint and encode as
//! `Page.captureScreenshot`, narrowed to the region the fast path could not describe. No second
//! capture path is introduced.

use super::{Refusal, Region};
use crate::css::Stylesheet;
use crate::dom::Document;
use crate::render::{render_page, Clip, RenderError, RenderOptions, ScreenshotFormat};

/// A captured region: the PNG the vision channel reads, and what it cost.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionCapture {
    pub region: Region,
    pub png: Vec<u8>,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub latency_ms: f64,
}

/// Capture exactly `region` as PNG. An empty region is refused before rendering; a render that
/// cannot produce pixels is refused in the shared vocabulary, never silently widened to the
/// viewport.
pub fn capture_region(
    doc: &Document,
    sheet: &Stylesheet,
    region: Region,
) -> Result<RegionCapture, Refusal> {
    if region.is_empty() {
        return Err(Refusal::CaptureEmpty);
    }
    if region.x + region.width <= 0.0 || region.y + region.height <= 0.0 {
        return Err(Refusal::CaptureEmpty);
    }
    let viewport_w = (region.x + region.width).ceil().max(1.0) as u32;
    let viewport_h = (region.y + region.height).ceil().max(1.0) as u32;
    let opts = RenderOptions {
        viewport_w,
        viewport_h,
        clip: Some(Clip {
            x: region.x,
            y: region.y,
            width: region.width,
            height: region.height,
        }),
        format: ScreenshotFormat::Png,
        ..Default::default()
    };
    let started = std::time::Instant::now();
    let shot = render_page(doc, Some(sheet), &opts).map_err(|e| match e {
        RenderError::EmptyCapture => Refusal::CaptureEmpty,
        RenderError::FontsUnavailable => {
            Refusal::CaptureUnavailable("bundled fonts are not compiled in".into())
        }
        other => Refusal::CaptureUnavailable(other.to_string()),
    })?;
    Ok(RegionCapture {
        region,
        png: shot.bytes,
        pixel_width: shot.pixel_width,
        pixel_height: shot.pixel_height,
        latency_ms: crate::perception::millis(started.elapsed()),
    })
}
