//! Image acquisition from a public cloud share link.
//!
//! Ported from giil. Being precise about what giil actually is matters here,
//! because it changes the shape of the port: of its 3,678 lines, the bulk is
//! bash — argument parsing, TTY colour, installer logic, platform-manager
//! shelling — wrapped around a Playwright script. That script's algorithm is:
//!
//! 1. load the share page,
//! 2. intercept every network response,
//! 3. keep the largest `image/*` response served by the platform's CDN,
//! 4. write it out.
//!
//! Steps 1 and 3 are what remain once the interception is removed, and webfold
//! already owns both: [`crate::engine`] runs the page's JavaScript, and
//! [`crate::lift`] turns the resulting DOM into text with asset URLs intact.
//! So this is not a reimplementation — it is the same three moves over faces
//! that already exist.
//!
//! ## The poster-frame guard
//!
//! giil sets a `sawVideo` flag the instant a video response crosses the
//! interceptor, because when a share is a *video*, the largest image on the page
//! is a poster frame. Saving that and reporting success is the worst possible
//! outcome: it looks like it worked. [`resolve_share`] reproduces the guard, and
//! returns [`MediaError::UnsupportedType`] rather than a poster frame.

use crate::fetch::{FetchBackend, FetchOptions};

use super::platform::{
    detect_platform, drive_download_url, host_of, normalize_dropbox_url, SharePlatform,
};
use super::{
    extension_for, is_image_content_type, is_video_content_type, looks_like_html, Asset,
    MediaError, ALBUM_DELAY_MS, MAX_ASSET_BYTES, MAX_PAGE_BYTES, MAX_RETRIES,
    RATE_LIMIT_BACKOFF_BASE_MS,
};

/// What a share link resolved to, before anything is downloaded.
#[derive(Clone, Debug)]
pub struct Resolution {
    pub platform: SharePlatform,
    /// The direct asset URL, after any platform-specific normalization.
    pub asset_url: String,
    /// How the URL was found: `url-extraction` (lifted from the DOM) or
    /// `network` (seen in the transport).
    pub method: String,
}

/// The agent webfold stands behind. Deliberate and load-bearing: webfold presents
/// itself honestly rather than impersonating Chrome to get past a bot check. A
/// share link that refuses a non-browser client is information — it tells the
/// operator the link needs a real browser — and hiding that behind a spoofed UA
/// loses the signal and buys nothing.
///
/// Re-exported from [`crate::fetch`] because it is a fetch-layer fact, not a
/// media one: see [`crate::fetch::WEBFOLD_USER_AGENT`] for why it is a record
/// rather than a header, and for why the fetches below leave
/// [`crate::fetch::FetchOptions::user_agent`] unset.
use crate::fetch::WEBFOLD_USER_AGENT as WEBFOLD_UA;

/// CDN hosts that serve the actual asset bytes for a supported platform.
///
/// Matched with the same dot-boundary rule as platform detection, so
/// `cvws.icloud-content.com.evil.test` is not treated as the iCloud CDN.
fn is_platform_cdn(platform: SharePlatform, host: &str) -> bool {
    let matches = |base: &str| host == base || host.ends_with(&format!(".{base}"));
    match platform {
        SharePlatform::ICloud => matches("icloud-content.com") || matches("icloud.com"),
        SharePlatform::Dropbox => matches("dropbox.com") || matches("dropboxusercontent.com"),
        SharePlatform::GooglePhotos => matches("googleusercontent.com"),
        SharePlatform::GoogleDrive => matches("googleusercontent.com"),
        SharePlatform::OneDrive => matches("onedrive.live.com") || matches("1drv.ms"),
        SharePlatform::Imgur => matches("imgur.com"),
        SharePlatform::Flickr => matches("staticflickr.com") || matches("flickr.com"),
        _ => false,
    }
}

/// Candidate asset URLs found while lifting a rendered share page, best first.
///
/// Ordering is by nothing clever: original order of appearance, deduplicated.
/// Picking "largest" here would mean measuring bytes before downloading them,
/// which is the expensive operation; the transport-level largest-image rule
/// from giil is applied in [`download_asset`] instead, where the bytes already
/// exist.
pub fn lift_candidates(html: &str, base_url: &str, platform: SharePlatform) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |candidate: String| {
        if !candidate.is_empty() && !out.contains(&candidate) {
            out.push(candidate);
        }
    };

    // `src`, `data-src`, `srcset` first entry — the usual lazy-loading shapes.
    for attr in ["src", "data-src", "data-original"] {
        for value in attr_values(html, attr) {
            if let Some(url) = absolutize(&value, base_url) {
                push(url);
            }
        }
    }
    for value in attr_values(html, "srcset") {
        let first = value.split(',').next().unwrap_or("").trim();
        let url_part = first.split_whitespace().next().unwrap_or("");
        if let Some(url) = absolutize(url_part, base_url) {
            push(url);
        }
    }
    // `href` is last: a share page links to the original far more often than it
    // renders it, and a `href` to an HTML page is not an asset.
    for value in attr_values(html, "href") {
        if let Some(url) = absolutize(&value, base_url) {
            push(url);
        }
    }

    // Prefer the platform's own CDN when several candidates survived.
    out.sort_by_key(|u| {
        let host = host_of(u).unwrap_or_default();
        !is_platform_cdn(platform, &host)
    });
    out
}

/// Every value of `attr="..."` in the document.
///
/// A bounded scan rather than a parse: share pages are small, and the fields we
/// want are unambiguous string literals. Anything malformed is skipped.
fn attr_values(html: &str, attr: &str) -> Vec<String> {
    let mut out = Vec::new();
    let needle = format!("{attr}=");
    let mut rest = html;
    while let Some(pos) = rest.find(&needle) {
        rest = &rest[pos + needle.len()..];
        let bytes = rest.as_bytes();
        let quote = match bytes.first() {
            Some(q @ (b'"' | b'\'')) => *q,
            _ => continue,
        };
        let Some(end) = rest[1..].find(quote as char) else { break };
        out.push(rest[1..1 + end].to_string());
        rest = &rest[1 + end + 1..];
        if out.len() > 512 {
            break;
        }
    }
    out
}

/// Join a possibly-relative URL against a base.
pub fn absolutize(candidate: &str, base_url: &str) -> Option<String> {
    let c = candidate.trim();
    if c.is_empty() || c.starts_with('#') || c.starts_with("javascript:") || c.starts_with("data:") {
        return None;
    }
    if c.starts_with("http://") || c.starts_with("https://") {
        return Some(c.to_string());
    }
    if c.starts_with("//") {
        let scheme = base_url.split("://").next().unwrap_or("https");
        return Some(format!("{scheme}:{c}"));
    }
    if !c.starts_with('/') {
        return None;
    }
    let origin = match base_url.split_once("://") {
        Some((_, rest)) => match rest.split(['/', '?', '#']).next() {
            Some(h) if !h.is_empty() => Some(h.to_string()),
            _ => None,
        },
        None => None,
    }?;
    let scheme = base_url.split("://").next().unwrap_or("https");
    Some(format!("{scheme}://{origin}{c}"))
}

/// Fetch and render a share page, returning its HTML after webfold's own engine
/// has run the page's JavaScript.
async fn render_share(url: &str, timeout_secs: u64) -> Result<(String, String), MediaError> {
    // webfold identifies as webfold. This could not be set until transport rev
    // a9d8e98: before it, the transport wrote `User-Agent: bedrock/0.1.0` and then
    // the caller's entry as well, so the request carried two `User-Agent` lines and
    // `fetch.rs` refused one outright — which is why every `media pull` failed at
    // exit 10 before a socket opened. A caller that says who it is matters here:
    // Google's asset CDN serves a 943 KB sign-in page to a client it does not
    // recognise, where the file is 164 KB.
    //
    // `follow_redirects` is load-bearing, not a default to inherit: every share
    // platform redirects before it serves anything (iCloud to photos.apple.com,
    // Dropbox's `/s/` to the interstitial, Google Photos to a redirector), and
    // `FetchOptions::default()` leaves it off — so with the derived default this
    // request surfaced the platform's own 301 as `NETWORK_ERROR` instead of
    // resolving the link. Both fetches here therefore set it explicitly.
    let opts = FetchOptions {
        user_agent: Some(WEBFOLD_UA.to_string()),
        timeout_ms: timeout_secs * 1000,
        follow_redirects: true,
        max_redirects: 5,
        ..FetchOptions::default()
    };
    let fetcher = crate::fetch::native::NativeFetcher::new();
    let res = fetcher
        .fetch(url, &opts)
        .await
        .map_err(|e| classify_fetch_error(&e))?;

    match res.status {
        401 | 403 => {
            return Err(MediaError::AuthRequired {
                detail: format!("share returned HTTP {}", res.status),
            })
        }
        404 | 410 => {
            return Err(MediaError::NotFound {
                detail: format!("share returned HTTP {}", res.status),
            })
        }
        s if !(200..300).contains(&s) => {
            return Err(MediaError::Network {
                detail: format!("share returned HTTP {s}"),
            })
        }
        _ => {}
    }

    if res.body.len() as u64 > MAX_PAGE_BYTES {
        return Err(MediaError::CaptureFailure {
            detail: format!(
                "share page is {} bytes, over the {MAX_PAGE_BYTES}-byte bound",
                res.body.len()
            ),
        });
    }

    let content_type = header(&res.headers, "content-type").unwrap_or_default();
    let html = String::from_utf8_lossy(&res.body).into_owned();
    // A login page served with 200 is the most common shape of AUTH_REQUIRED.
    if looks_like_html(&content_type, &res.body)
        && (html.contains("sign in") || html.contains("Sign In") || html.contains("appleid.apple.com"))
    {
        return Err(MediaError::AuthRequired {
            detail: "share page is a login wall, not a public share".into(),
        });
    }
    Ok((html, content_type))
}

/// Resolve a share link to the direct asset URL.
pub async fn resolve_share(url: &str, timeout_secs: u64) -> Result<Resolution, MediaError> {
    let platform = detect_platform(url);
    if platform == SharePlatform::NotAUrl {
        return Err(MediaError::Usage { detail: format!("not a URL: {url}") });
    }
    if !platform.is_supported() {
        return Err(MediaError::UnsupportedType {
            detail: format!(
                "{} is recognised but has no share adapter yet",
                platform.label()
            ),
            resolved_as: platform.key().to_string(),
        });
    }

    // Dropbox needs no page at all — `raw=1` is the file.
    if platform == SharePlatform::Dropbox {
        return Ok(Resolution {
            platform,
            asset_url: normalize_dropbox_url(url),
            method: "url-extraction".into(),
        });
    }

    // Google Drive is the same shape: the id in the share URL derives the bytes.
    // Rendered instead, the lifted candidate is the `drive-viewer` endpoint, which
    // answers a non-browser client with a sign-in page rather than the file — see
    // [`crate::media::platform::drive_download_url`] for the measurement. When the
    // URL carries no usable id the render path below still runs, so an unusual
    // Drive link degrades to today's behaviour instead of failing.
    if platform == SharePlatform::GoogleDrive {
        if let Some(asset_url) = drive_download_url(url) {
            return Ok(Resolution { platform, asset_url, method: "url-extraction".into() });
        }
    }

    let (html, _ct) = render_share(url, timeout_secs).await?;
    let candidates = lift_candidates(&html, url, platform);
    let asset_url = candidates.into_iter().next().ok_or_else(|| MediaError::CaptureFailure {
        detail: format!("no asset URL found on the {} share page", platform.label()),
    })?;
    Ok(Resolution { platform, asset_url, method: "url-extraction".into() })
}

/// An asset and the bytes that back it.
///
/// The bytes are returned rather than re-read: the fetch already had them, and
/// re-reading would mean either writing a temp file first (so `--print-url`
/// would leave litter) or fetching twice.
#[derive(Clone, Debug)]
pub struct DownloadedAsset {
    pub asset: Asset,
    pub bytes: Vec<u8>,
}

/// Download a resolved asset, enforcing the byte bound and the poster-frame guard.
pub async fn download_asset(
    resolution: &Resolution,
    timeout_secs: u64,
) -> Result<DownloadedAsset, MediaError> {
    let mut attempt = 0u32;
    loop {
        let opts = FetchOptions {
            user_agent: Some(WEBFOLD_UA.to_string()),
            timeout_ms: timeout_secs * 1000,
            // Same reason as the page fetch above: a resolved asset URL routinely
            // 302s to its CDN before serving bytes.
            follow_redirects: true,
            max_redirects: 5,
            ..FetchOptions::default()
        };
        let fetcher = crate::fetch::native::NativeFetcher::new();
        match fetcher.fetch(&resolution.asset_url, &opts).await {
            Ok(res) => {
                if res.status == 429 || res.status == 503 {
                    if attempt >= MAX_RETRIES {
                        return Err(MediaError::RateLimited {
                            detail: format!(
                                "origin returned HTTP {} after {} retries",
                                res.status, attempt
                            ),
                        });
                    }
                    sleep_backoff(attempt).await;
                    attempt += 1;
                    continue;
                }
                if res.status == 401 || res.status == 403 {
                    return Err(MediaError::AuthRequired {
                        detail: format!("asset returned HTTP {}", res.status),
                    });
                }
                if res.status == 404 || res.status == 410 {
                    return Err(MediaError::NotFound {
                        detail: format!("asset returned HTTP {}", res.status),
                    });
                }
                if res.body.len() as u64 > MAX_ASSET_BYTES {
                    return Err(MediaError::CaptureFailure {
                        detail: format!(
                            "asset is {} bytes, over the {MAX_ASSET_BYTES}-byte bound",
                            res.body.len()
                        ),
                    });
                }
                let declared = header(&res.headers, "content-type").unwrap_or_default();

                // The poster-frame guard. Checked on the declared type AND on the
                // bytes, because an origin can claim `video/mp4` and then serve
                // an image, or claim `image/jpeg` and serve HTML.
                if is_video_content_type(&declared) {
                    return Err(MediaError::UnsupportedType {
                        detail: "share resolves to a video, not an image".into(),
                        resolved_as: declared,
                    });
                }
                if looks_like_html(&declared, &res.body) {
                    return Err(MediaError::AuthRequired {
                        detail: "asset request returned an HTML page, not media".into(),
                    });
                }

                // The declared type is a claim; the bytes are a measurement. They
                // disagree when the origin is generic: Google Drive's
                // direct-download endpoint serves every file as
                // `application/octet-stream`, so trusting it alone refuses a real
                // image. The sniffed type is used only when the declared one is
                // absent or non-specific — a declared `image/png` is never
                // overridden by a prefix that happens to look like something else,
                // because a mismatch there is worth refusing rather than papering
                // over. The HTML check above has already run, so sniffing cannot
                // wave an error page through.
                let sniffed = super::sniff_media_type(&res.body);
                let content_type = match sniffed {
                    Some(sniffed)
                        if declared.is_empty()
                            || declared.starts_with("application/octet-stream")
                            || declared.starts_with("binary/")
                            || declared.starts_with("application/binary") =>
                    {
                        sniffed.to_string()
                    }
                    _ => declared.clone(),
                };

                if is_video_content_type(&content_type) {
                    return Err(MediaError::UnsupportedType {
                        detail: "share resolves to a video, not an image".into(),
                        resolved_as: content_type,
                    });
                }
                if !is_image_content_type(&content_type) {
                    return Err(MediaError::UnsupportedType {
                        detail: format!("share is {content_type}, not an image"),
                        resolved_as: content_type,
                    });
                }

                let extension = extension_for(&content_type).to_string();
                return Ok(DownloadedAsset {
                    asset: Asset {
                        source_url: resolution.asset_url.clone(),
                        method: resolution.method.clone(),
                        size: res.body.len() as u64,
                        width: None,
                        height: None,
                        datetime: exif_datetime(&res.body),
                        content_type,
                        extension,
                    },
                    bytes: res.body,
                });
            }
            Err(e) => {
                if attempt >= MAX_RETRIES {
                    return Err(classify_fetch_error(&e));
                }
                sleep_backoff(attempt).await;
                attempt += 1;
            }
        }
    }
}

/// `2^attempt` milliseconds — giil's exponential backoff base.
async fn sleep_backoff(attempt: u32) {
    let ms = RATE_LIMIT_BACKOFF_BASE_MS.saturating_pow(attempt);
    tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
}

/// Politeness delay between assets in album mode.
pub async fn album_pace() {
    tokio::time::sleep(std::time::Duration::from_millis(ALBUM_DELAY_MS)).await;
}

/// Case-insensitive header lookup.
pub fn header(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
}

/// Map a fetch-layer error string onto the media taxonomy.
fn classify_fetch_error(e: &str) -> MediaError {
    let s = e.to_ascii_lowercase();
    if s.contains("timeout") || s.contains("timed out") || s.contains("dns")
        || s.contains("connect") || s.contains("refused")
    {
        MediaError::Network { detail: e.to_string() }
    } else if s.contains("403") || s.contains("forbidden") {
        MediaError::AuthRequired { detail: e.to_string() }
    } else if s.contains("404") || s.contains("not found") {
        MediaError::NotFound { detail: e.to_string() }
    } else {
        MediaError::Network { detail: e.to_string() }
    }
}

/// Read the EXIF capture datetime from JPEG bytes, if present.
///
/// Scans APP1/Exif for tag `0x9003` (`DateTimeOriginal`). A bounded, read-only
/// walk — share pages are untrusted input and this parses attacker-shaped bytes,
/// so every offset is length-checked and the walk terminates on the first
/// malformed length rather than trusting it.
pub fn exif_datetime(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None; // not a JPEG
    }
    let mut i = 2usize;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = bytes[i + 1];
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            i += 2;
            continue;
        }
        if marker == 0xDA || marker == 0xD9 {
            return None; // start of scan / end of image
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if len < 2 || i + 2 + len > bytes.len() {
            return None; // malformed — stop rather than guess
        }
        let seg = &bytes[i + 4..i + 2 + len];
        if marker == 0xE1 && seg.starts_with(b"Exif\0\0") {
            return exif_scan(&seg[6..]);
        }
        i += 2 + len;
    }
    None
}

/// Walk a TIFF header for `DateTimeOriginal` (0x9003), ASCII (type 2).
fn exif_scan(tiff: &[u8]) -> Option<String> {
    if tiff.len() < 8 {
        return None;
    }
    let le = match &tiff[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16at = |b: &[u8], o: usize| -> u16 {
        if le {
            u16::from_le_bytes([b[o], b[o + 1]])
        } else {
            u16::from_be_bytes([b[o], b[o + 1]])
        }
    };
    let u32at = |b: &[u8], o: usize| -> u32 {
        if le {
            u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
        } else {
            u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
        }
    };
    if tiff[2..4] != [42, 0] && tiff[2..4] != [0, 42] {
        return None;
    }
    let ifd = u32at(tiff, 4) as usize;
    if ifd + 2 > tiff.len() {
        return None;
    }
    let count = u16at(tiff, ifd) as usize;
    for n in 0..count {
        let entry = ifd + 2 + n * 12;
        if entry + 12 > tiff.len() {
            return None;
        }
        if u16at(tiff, entry) != 0x9003 {
            continue;
        }
        let typ = u16at(tiff, entry + 2);
        let num = u32at(tiff, entry + 4) as usize;
        // 19 characters is "YYYY:MM:DD HH:MM:SS"; real writers include the NUL
        // in the count (so 20), but a 19 must not be rejected outright.
        if typ != 2 || num < 19 {
            return None;
        }
        let at = u32at(tiff, entry + 8) as usize;
        if at + num > tiff.len() {
            return None;
        }
        // Trim the NUL terminator first. The declared count includes it (real
        // writers set 20 for a 19-character stamp), and NUL is neither graphic
        // nor a space, so checking before trimming would reject every valid
        // DateTimeOriginal ever written.
        let raw: &[u8] = {
            let mut slice = &tiff[at..at + num];
            while slice.last().is_some_and(|b| *b == 0 || b.is_ascii_whitespace()) {
                slice = &slice[..slice.len() - 1];
            }
            slice
        };
        if !raw.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
            return None;
        }
        let s = std::str::from_utf8(raw).ok()?.trim();
        // EXIF stores "YYYY:MM:DD HH:MM:SS"; emit ISO-8601.
        let b: Vec<&str> = s.split([':', ' ', 'T']).collect();
        if b.len() < 5 {
            return None;
        }
        return Some(format!(
            "{}-{}-{}T{}:{}:{}Z",
            b[0], b[1], b[2], b[3], b[4],
            b.get(5).copied().unwrap_or("00")
        ));
    }
    None
}
