//! Screenshot capture: turns a URL / HTML file into pixels so the visual differ has something
//! to compare.
//!
//! Two backends implement [`CaptureBackend`]:
//!
//! * [`inprocess::WebfoldBackend`] renders with the `webfold` library in this process
//!   (fetch/parse HTML -> `webfold::render::render_page` -> PNG). No browser, no JavaScript, no
//!   external stylesheets or images; it is webfold's own deterministic renderer, not Chrome. See
//!   the module docs of `inprocess` and the README for the exact list.
//! * [`cdp::CdpBackend`] drives any Chrome DevTools Protocol endpoint over WebSocket (a
//!   webfold CDP server, a webfold-fleet pool address, or a real Chromium).
//!
//! The request carries `full_page`, `scale` (device pixel ratio) and `theme`; both backends
//! honour them.

pub mod cdp;
pub mod cli;
pub mod config;
pub mod inprocess;
pub mod run;
pub mod serve;
pub mod targets;

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;

/// A viewport in CSS pixels.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Viewport {
    /// Label used in reports (`desktop`, `mobile`, ...).
    #[serde(default)]
    pub name: String,
    pub width: u32,
    pub height: u32,
}

/// Everything a backend needs to take one screenshot.
#[derive(Debug, Clone)]
pub struct CaptureRequest {
    /// `http(s)://` or `file://` URL of the page.
    pub url: String,
    pub viewport: Viewport,
    /// Device pixel ratio. 1.0 unless the backend supports more.
    pub scale: f64,
    /// Capture the whole scrollable page rather than just the viewport.
    pub full_page: bool,
    /// Upper bound on the captured height for `full_page` captures.
    pub max_full_page_height: u32,
    /// `prefers-color-scheme` value to emulate (`light`, `dark`, ...).
    pub theme: String,
    /// BCP 47 locale to emulate (`en-US`, ...).
    pub locale: String,
    /// Extra settle time after load, in milliseconds.
    pub wait_ms: u64,
    /// Overall per-capture timeout, in milliseconds.
    pub timeout_ms: u64,
    /// Also return the page HTML (for the accessibility audit) when the backend can.
    pub collect_html: bool,
}

impl CaptureRequest {
    pub fn new(url: impl Into<String>, viewport: Viewport) -> Self {
        Self {
            url: url.into(),
            viewport,
            scale: 1.0,
            full_page: false,
            max_full_page_height: 16_384,
            theme: "light".into(),
            locale: "en-US".into(),
            wait_ms: 0,
            timeout_ms: 30_000,
            collect_html: true,
        }
    }
}

/// One console message observed during capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsoleEntry {
    pub level: String,
    pub text: String,
}

/// One network request observed during capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkEntry {
    pub url: String,
    pub method: String,
    pub status: Option<u16>,
    pub mime_type: Option<String>,
    pub failed: bool,
    pub error: Option<String>,
}

/// The result of one capture.
#[derive(Debug, Clone)]
pub struct CaptureOutput {
    pub image: RgbaImage,
    /// Page HTML, when requested and available. The in-process backend returns the markup it
    /// rendered, with `@media` in `<style>` blocks already resolved against the emulated medium.
    pub html: Option<String>,
    pub console: Vec<ConsoleEntry>,
    pub network: Vec<NetworkEntry>,
    /// Things the backend could not honour (viewport ignored, theme not emulated, ...).
    pub warnings: Vec<String>,
    pub backend: String,
}

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("invalid capture request: {0}")]
    InvalidRequest(String),
    #[error("fetch failed: {0}")]
    Fetch(String),
    #[error("render failed: {0}")]
    Render(String),
    #[error("cdp error: {0}")]
    Cdp(String),
    #[error("capture timed out after {0} ms")]
    Timeout(u64),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("image error: {0}")]
    Image(#[from] image::ImageError),
}

pub type CaptureFuture<'a> =
    Pin<Box<dyn Future<Output = Result<CaptureOutput, CaptureError>> + Send + 'a>>;

/// A way to turn a [`CaptureRequest`] into a screenshot.
pub trait CaptureBackend: Send + Sync {
    fn name(&self) -> &str;
    fn capture<'a>(&'a self, req: &'a CaptureRequest) -> CaptureFuture<'a>;
}

pub(crate) fn validate_request(req: &CaptureRequest) -> Result<(), CaptureError> {
    let v = &req.viewport;
    if v.width == 0 || v.height == 0 {
        return Err(CaptureError::InvalidRequest(
            "viewport has a zero side".into(),
        ));
    }
    if v.width > 16_384 || v.height > 16_384 {
        return Err(CaptureError::InvalidRequest(
            "viewport larger than 16384 px".into(),
        ));
    }
    if !(req.scale.is_finite() && req.scale > 0.0 && req.scale <= 8.0) {
        return Err(CaptureError::InvalidRequest(format!(
            "scale {} outside (0, 8]",
            req.scale
        )));
    }
    if req.url.is_empty() {
        return Err(CaptureError::InvalidRequest("empty url".into()));
    }
    Ok(())
}
