//! Cloud-share media acquisition.
//!
//! One face, two capabilities that share the same shape — *a public share link
//! resolves to a media file you can name, measure, and save*:
//!
//! - [`share`] — images from iCloud Photos, Dropbox, Google Photos, Google Drive.
//!   Ported from giil, whose own implementation is a Playwright script that
//!   intercepts network responses and keeps the largest `image/*` from the
//!   platform CDN. That reduces to: render the share page, lift the asset URL,
//!   fetch it. webfold already owns every one of those three steps.
//! - [`video`] — formats and downloads for YouTube, X, Instagram, Threads,
//!   TikTok and friends. Ported from yoinks, which resolves and shells out to
//!   the yt-dlp binary rather than reimplementing it. So does this.
//!
//! ## Why yt-dlp is invoked, not reimplemented
//!
//! yt-dlp carries ~1,800 site extractors, signed-cipher player-JS evaluation
//! and n-parameter derivation, all of which are re-broken every week by the
//! sites it targets. There is no smaller correct answer to copy. The portable
//! part of yoinks is the binary-resolution ladder and the format enumeration,
//! and both are here — see [`video`].
//!
//! ## What is deliberately not here
//!
//! Any durable index of acquired media. Per the storage rule (MIG-4) that
//! belongs to sangdb/lorelake; this module returns bytes and metadata and
//! forgets them.

pub mod format;
pub mod platform;
#[cfg(feature = "native")]
pub mod share;
#[cfg(feature = "native")]
pub mod video;

pub use format::{format_bytes, format_duration, format_eta, format_speed, truncate, wrap_text};
pub use platform::{detect_platform, detect_video_platform, SharePlatform, VideoPlatform};

use serde::Serialize;
use std::fmt;

/// The wire schema version for [`MediaError`]'s JSON form.
///
/// giil versions its error payload as a string and clients switch on it. Kept,
/// because the point of this module is to be a drop-in for whatever is already
/// consuming those payloads.
pub const SCHEMA_VERSION: &str = "1";

/// Why an acquisition failed, and what the caller can do about it.
///
/// Each variant maps to a distinct process exit code ([`MediaError::exit_code`])
/// and a machine-readable `code` string. The taxonomy is giil's, kept intact:
/// a client that distinguishes "needs a login" from "link is dead" from "that
/// is a video, not an image" is doing real work, and collapsing these into one
/// generic error would destroy that.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MediaError {
    /// The page rendered but no image could be resolved — a broken share, or a
    /// layout the lifter does not recognise yet.
    CaptureFailure { detail: String },
    /// Login redirect or password prompt: the link is not publicly shared.
    AuthRequired { detail: String },
    /// Expired link, deleted item, or a 404.
    NotFound { detail: String },
    /// The share resolved, but it is a video / document / audio file, not an
    /// image. Carries what it actually is so the caller can route to [`video`].
    UnsupportedType { detail: String, resolved_as: String },
    /// Timeout, DNS failure, unreachable host.
    Network { detail: String },
    /// Bounded retry budget exhausted against a rate limiter.
    RateLimited { detail: String },
    /// Bad flags or an unparseable URL.
    Usage { detail: String },
    /// A bug here, not in the input.
    Internal { detail: String },
}

impl MediaError {
    pub fn detail(&self) -> &str {
        match self {
            MediaError::CaptureFailure { detail }
            | MediaError::AuthRequired { detail }
            | MediaError::NotFound { detail }
            | MediaError::UnsupportedType { detail, .. }
            | MediaError::Network { detail }
            | MediaError::RateLimited { detail }
            | MediaError::Usage { detail }
            | MediaError::Internal { detail } => detail,
        }
    }

    /// Stable code string, matching giil's `error.code`.
    pub fn code(&self) -> &'static str {
        match self {
            MediaError::CaptureFailure { .. } => "CAPTURE_FAILURE",
            MediaError::AuthRequired { .. } => "AUTH_REQUIRED",
            MediaError::NotFound { .. } => "NOT_FOUND",
            MediaError::UnsupportedType { .. } => "UNSUPPORTED_TYPE",
            MediaError::Network { .. } => "NETWORK_ERROR",
            MediaError::RateLimited { .. } => "RATE_LIMITED",
            MediaError::Usage { .. } => "USAGE_ERROR",
            MediaError::Internal { .. } => "INTERNAL_ERROR",
        }
    }

    /// Process exit code. 0 is success and lives in [`ExitCode::Success`].
    ///
    /// These are giil's codes verbatim, including the gaps (4–9 unused) — a
    /// caller may already be branching on them, and renumbering would silently
    /// reclassify failures.
    pub fn exit_code(&self) -> i32 {
        match self {
            MediaError::CaptureFailure { .. } => 1,
            MediaError::Usage { .. } => 2,
            MediaError::Network { .. } => 10,
            MediaError::AuthRequired { .. } => 11,
            MediaError::NotFound { .. } => 12,
            MediaError::UnsupportedType { .. } => 13,
            MediaError::RateLimited { .. } => 14,
            MediaError::Internal { .. } => 20,
        }
    }

    /// The action a human should take. giil ships this as `error.remediation`,
    /// and it is the difference between a usable error and a dead end.
    ///
    /// Every flag named in these strings must exist on the CLI that prints them.
    /// Two of them did not — `--debug` and `--kind auto` — so the guidance sent a
    /// caller down a dead end, which is the one thing a remediation string must
    /// not do. `tests/media_faces.rs::remediation_only_names_flags_that_exist`
    /// checks each named flag against the CLI's own flag table, so a string
    /// cannot drift back into advertising a flag nobody implemented.
    pub fn remediation(&self) -> &'static str {
        match self {
            MediaError::CaptureFailure { .. } => {
                "The page loaded but no image was found. The share may be empty, or the \
                 layout may have changed — `webfold media platforms` lists which platforms \
                 have an adapter, and re-running with --json reports what was resolved."
            }
            MediaError::AuthRequired { .. } => {
                "Login required — the link is not publicly shared. The owner must \
                 enable public access."
            }
            MediaError::NotFound { .. } => {
                "The share could not be found. It may have expired, or the item was deleted."
            }
            MediaError::UnsupportedType { .. } => {
                "This share is not an image. For a video use `webfold media formats <url>` \
                 to list formats and `webfold media fetch <url>` to download one. Nothing \
                 here accepts an arbitrary type: refusing is the guard that stops a poster \
                 frame or an error page being saved as if it were the media."
            }
            MediaError::Network { .. } => "Network failure. Check connectivity and retry.",
            MediaError::RateLimited { .. } => {
                "Rate limited by the origin. The retry budget is exhausted — wait and retry."
            }
            MediaError::Usage { .. } => "Invalid options. Run with --help for the full flag list.",
            MediaError::Internal { .. } => "Internal error — this is a bug in webfold.",
        }
    }

    /// The `{"ok": false, ...}` payload giil clients parse.
    ///
    /// [`MediaError::UnsupportedType`] additionally reports `resolved_as` — a
    /// caller that hit a video through the image path needs to know what it
    /// actually got in order to route to the video face.
    pub fn to_json(&self, platform: &str) -> serde_json::Value {
        let mut error = serde_json::json!({
            "code": self.code(),
            "message": self.detail(),
            "remediation": self.remediation(),
        });
        if let MediaError::UnsupportedType { resolved_as, .. } = self {
            error["resolved_as"] = serde_json::Value::String(resolved_as.clone());
        }
        serde_json::json!({
            "ok": false,
            "schema_version": SCHEMA_VERSION,
            "platform": platform,
            "error": error,
        })
    }
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.detail())
    }
}

impl std::error::Error for MediaError {}

/// Process exit codes shared with giil.
pub mod exit {
    pub const SUCCESS: i32 = 0;
    /// Node.js / Playwright equivalent missing — here: yt-dlp not installed.
    pub const DEPENDENCY_ERROR: i32 = 3;
}

/// How many bytes we will read from a remote asset before giving up.
///
/// A share page pointing at a multi-gigabyte video must not be pulled into
/// memory on the strength of an `image/*` header.
pub const MAX_ASSET_BYTES: u64 = 256 * 1024 * 1024;

/// The ceiling on a fetched share page. Pages are text; anything past this is
/// not a share page.
pub const MAX_PAGE_BYTES: u64 = 16 * 1024 * 1024;

/// How long a share page may take to produce a resolvable asset.
pub const DEFAULT_TIMEOUT_SECS: u64 = 60;

/// Polite pacing between assets in album mode, in milliseconds.
pub const ALBUM_DELAY_MS: u64 = 1000;

/// Base for the exponential backoff applied to a rate-limited origin: `2^retries`
/// milliseconds.
pub const RATE_LIMIT_BACKOFF_BASE_MS: u64 = 2;

/// Retry budget against a rate limiter before giving up.
pub const MAX_RETRIES: u32 = 3;

/// An acquired asset.
#[derive(Clone, Debug, Serialize)]
pub struct Asset {
    /// Where it came from, after any redirect or normalization.
    pub source_url: String,
    /// What produced it — `network`, `element`, or `url-extraction`.
    pub method: String,
    pub content_type: String,
    pub size: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// EXIF capture datetime, if the bytes carried one.
    pub datetime: Option<String>,
    /// The extension implied by the content type (`jpg`, `png`, `webp`, `mp4`…).
    pub extension: String,
}

impl Asset {
    /// The suggested filename stem: platform, capture timestamp, dimensions.
    ///
    /// `icloud_20240115_143245.jpg` — the same shape giil emits, because
    /// scripts in the wild parse it.
    pub fn file_name(&self, platform: &str, stamp: &str) -> String {
        match (self.width, self.height) {
            (Some(w), Some(h)) => format!("{platform}_{stamp}_{w}x{h}.{}", self.extension),
            _ => format!("{platform}_{stamp}.{}", self.extension),
        }
    }
}

/// Map a `Content-Type` to a file extension.
///
/// Only types actually produced by these platforms are listed. Anything else
/// falls back to a generic `bin` rather than trusting the header — a share page
/// is untrusted input and its content type is a claim, not a fact.
pub fn extension_for(content_type: &str) -> &'static str {
    let ct = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    match ct.as_str() {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/heic" | "image/heif" => "heic",
        "image/avif" => "avif",
        "image/svg+xml" => "svg",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "audio/mpeg" => "mp3",
        "audio/mp4" | "audio/m4a" => "m4a",
        "application/pdf" => "pdf",
        _ => "bin",
    }
}

/// Whether a content type is an image we can hand back as one.
///
/// HEIC/HEIF count: they are the native format an iPhone screenshot arrives in,
/// and rejecting them would defeat the main use case.
pub fn is_image_content_type(content_type: &str) -> bool {
    let ct = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(
        ct.as_str(),
        "image/jpeg"
            | "image/jpg"
            | "image/png"
            | "image/webp"
            | "image/gif"
            | "image/heic"
            | "image/heif"
            | "image/avif"
    )
}

/// The media type of `bytes`, from its leading magic number, or `None`.
///
/// A declared content type is a claim by an origin; this is a measurement of the
/// bytes. They disagree in both directions, and both directions have cost this
/// face something:
///
/// - Google Drive's direct-download endpoint serves every file as
///   `application/octet-stream`. Measured 2026-10-04 on a public image: the
///   declared type is generic, so `is_image_content_type` refuses a real WebP and
///   `media pull` exits 13 with "not an image" for a file that is one.
/// - Conversely, a link that resolves to an HTML error page can be declared
///   `image/jpeg`. That is the case `looks_like_html` already catches, and it is
///   why sniffing must not *replace* the HTML check — it runs after it.
///
/// So: sniff, and use the sniffed type when the origin declared nothing
/// specific. Only the leading bytes are read, and a prefix that matches nothing is
/// `None` rather than a guess.
pub fn sniff_media_type(bytes: &[u8]) -> Option<&'static str> {
    const fn starts(bytes: &[u8], magic: &[u8]) -> bool {
        if bytes.len() < magic.len() {
            return false;
        }
        let mut i = 0;
        while i < magic.len() {
            if bytes[i] != magic[i] {
                return false;
            }
            i += 1;
        }
        true
    }

    // Images.
    if starts(bytes, b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if starts(bytes, &[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if starts(bytes, b"GIF87a") || starts(bytes, b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && starts(bytes, b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.len() >= 12 && starts(bytes, b"RIFF") && &bytes[8..12] == b"AVI " {
        return Some("video/x-msvideo");
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        // ISO-BMFF: mp4, mov, and m4a all start here. webfold reports the container;
        // the codec inside it is not something the first twelve bytes can say.
        let brand = &bytes[8..12];
        return Some(if brand == b"M4A " { "audio/mp4" } else { "video/mp4" });
    }
    if starts(bytes, b"\x1aE\xdf\xa3") {
        // EBML: Matroska, WebM, or an .mkv share. `video/webm` is the useful
        // answer for a share link; the distinction is inside the container.
        return Some("video/webm");
    }
    if starts(bytes, b"%PDF") {
        return Some("application/pdf");
    }
    // Audio.
    if starts(bytes, b"ID3") || starts(bytes, &[0xFF, 0xFB]) || starts(bytes, &[0xFF, 0xF3]) {
        return Some("audio/mpeg");
    }
    None
}

/// Whether a content type is a video stream.
///
/// This exists so a poster frame is never mistaken for the video it belongs to.
/// giil guards this with a `sawVideo` flag set the moment a video response goes
/// past the interceptor; the same guard is reproduced in [`share`] because
/// saving a thumbnail and calling it the media is a silent, successful-looking
/// wrong answer — the worst kind.
pub fn is_video_content_type(content_type: &str) -> bool {
    let ct = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    ct.starts_with("video/")
}

/// Standard base64 (RFC 4648) encoding.
///
/// Written out rather than pulled in as a dependency: this is thirty lines, and
/// `--base64` is the only thing in the crate that needs it. Adding a crate to
/// serve one call site would put it in every downstream lockfile for no gain.
pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        // `=` padding depends on how many input bytes were present, not on the
        // number of bytes that happened to be zero.
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

/// Detect the classic "we got an HTML login page instead of the file" failure.
///
/// The status is 200 and the type is `text/html`, so nothing above this layer
/// notices. Both the header and the leading bytes are checked: a misconfigured
/// origin can send `image/jpeg` and then serve HTML, and the magic-byte check
/// is what catches that.
pub fn looks_like_html(content_type: &str, head: &[u8]) -> bool {
    let ct = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if ct == "text/html" || ct == "application/xhtml+xml" {
        return true;
    }
    // Leading whitespace is skipped (a BOM or a newline before the tag), but
    // interior whitespace is preserved — stripping it would turn
    // "<!DOCTYPE html>" into "<!doctypehtml>" and miss it.
    let prefix: Vec<u8> = head
        .iter()
        .copied()
        .skip_while(|b| b.is_ascii_whitespace())
        .take(512)
        .collect();
    let lower = String::from_utf8_lossy(&prefix).to_ascii_lowercase();
    lower.starts_with("<!doctype html") || lower.starts_with("<html")
}
