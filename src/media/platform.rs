//! Platform detection for share links and video URLs.
//!
//! Two tables, two jobs. [`detect_platform`] answers "which cloud share service
//! is this?" for the image path; [`detect_video_platform`] answers "which site
//! is this?" for the video path. Both match on an **exact host or a dot-boundary
//! suffix**, never a substring — `fakedropbox.com` must not resolve as Dropbox,
//! which is the mistake giil's own shell version documents guarding against.

use serde::{Deserialize, Serialize};

/// A cloud photo/file share service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SharePlatform {
    ICloud,
    Dropbox,
    GooglePhotos,
    GoogleDrive,
    /// Listed in giil's expansion plan; not implemented yet, but recognised so
    /// the CLI can say "known but unsupported" instead of "unknown URL".
    OneDrive,
    Imgur,
    Flickr,
    /// A syntactically valid link from a service with no share adapter.
    Unknown,
    /// Not a URL at all.
    NotAUrl,
}

impl SharePlatform {
    pub fn key(self) -> &'static str {
        match self {
            SharePlatform::ICloud => "icloud",
            SharePlatform::Dropbox => "dropbox",
            SharePlatform::GooglePhotos => "gphotos",
            SharePlatform::GoogleDrive => "gdrive",
            SharePlatform::OneDrive => "onedrive",
            SharePlatform::Imgur => "imgur",
            SharePlatform::Flickr => "flickr",
            SharePlatform::Unknown => "unknown",
            SharePlatform::NotAUrl => "not-a-url",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SharePlatform::ICloud => "iCloud Photos",
            SharePlatform::Dropbox => "Dropbox",
            SharePlatform::GooglePhotos => "Google Photos",
            SharePlatform::GoogleDrive => "Google Drive",
            SharePlatform::OneDrive => "OneDrive",
            SharePlatform::Imgur => "Imgur",
            SharePlatform::Flickr => "Flickr",
            SharePlatform::Unknown => "Unknown site",
            SharePlatform::NotAUrl => "Not a URL",
        }
    }

    /// Whether a share adapter exists for this platform today.
    pub fn is_supported(self) -> bool {
        matches!(
            self,
            SharePlatform::ICloud
                | SharePlatform::Dropbox
                | SharePlatform::GooglePhotos
                | SharePlatform::GoogleDrive
        )
    }
}

/// Extract the lowercase hostname from a URL, or `None` if it is not one.
///
/// Deliberately minimal: no URL crate, no percent-decoding, no default-port
/// normalisation. The only question asked here is "what is the host", and a
/// full parser would be more code to get wrong.
///
/// The scheme is matched case-insensitively: `HTTPS://` is legal and some
/// share links arrive that way from mail clients.
pub fn host_of(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") {
        &trimmed[trimmed.len() - r.len()..]
    } else if let Some(r) = lower.strip_prefix("http://") {
        &trimmed[trimmed.len() - r.len()..]
    } else {
        return None;
    };
    if rest.is_empty() {
        return None;
    }
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("")
        // Drop the port. `host_matches` compares against bare hostnames, so
        // leaving `:8080` on would stop a legitimate subdomain matching itself.
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

/// The path component of a URL, without query or fragment. Empty when absent.
pub fn path_of(url: &str) -> String {
    let after_scheme = match url.find("://") {
        Some(i) => &url[i + 3..],
        None => return String::new(),
    };
    let rest = match after_scheme.find('/') {
        Some(i) => &after_scheme[i..],
        None => return String::new(),
    };
    rest.split(['?', '#']).next().unwrap_or("").to_string()
}

/// Whether `host` is `base`, or a subdomain of it.
///
/// The leading dot is what makes this safe: `evil-dropbox.com` is not a
/// subdomain of `dropbox.com` and must not match.
fn host_matches(host: &str, base: &str) -> bool {
    host == base || host.ends_with(&format!(".{base}"))
}

/// Identify the share service a URL belongs to.
pub fn detect_platform(url: &str) -> SharePlatform {
    let Some(host) = host_of(url) else {
        return SharePlatform::NotAUrl;
    };
    let path = path_of(url);

    match host.as_str() {
        // iCloud shares live under /photos/; a bare icloud.com link is a login
        // page, not a share.
        h if host_matches(h, "icloud.com") && path.contains("/photos/") => SharePlatform::ICloud,
        h if host_matches(h, "dropbox.com")
            && (path.starts_with("/s/")
                || path.starts_with("/scl/fi/")
                || path.starts_with("/sh/")) =>
        {
            SharePlatform::Dropbox
        }
        "photos.app.goo.gl" => SharePlatform::GooglePhotos,
        h if host_matches(h, "photos.google.com") && path.starts_with("/share") => {
            SharePlatform::GooglePhotos
        }
        h if host_matches(h, "drive.google.com")
            && (path.starts_with("/file/d/")
                || path.starts_with("/open")
                || path.starts_with("/drive/folders/")) =>
        {
            SharePlatform::GoogleDrive
        }
        h if host_matches(h, "docs.google.com") && path.starts_with("/file/d/") => SharePlatform::GoogleDrive,
        h if host_matches(h, "onedrive.live.com") || host_matches(h, "1drv.ms") => SharePlatform::OneDrive,
        h if host_matches(h, "imgur.com") => SharePlatform::Imgur,
        h if host_matches(h, "flickr.com")
            && (path.starts_with("/photos/") || path.starts_with("/albums/")) =>
        {
            SharePlatform::Flickr
        }
        _ => SharePlatform::Unknown,
    }
}

/// Rewrite a Dropbox share link into its direct-binary form.
///
/// `dl=1` serves an HTML interstitial; `raw=1` serves the bytes with the right
/// content type. Existing `dl`/`raw` parameters are stripped first so the
/// result has exactly one, and a trailing `?` or `&` is cleaned up so we never
/// emit `...?&raw=1`.
pub fn normalize_dropbox_url(url: &str) -> String {
    let (base, fragment) = match url.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (url, None),
    };
    let (path, query) = match base.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (base, None),
    };

    let kept: Vec<&str> = query
        .map(|q| {
            q.split('&')
                .filter(|kv| {
                    let key = kv.split('=').next().unwrap_or("");
                    key != "dl" && key != "raw" && !kv.is_empty()
                })
                .collect()
        })
        .unwrap_or_default();

    let mut out = path.to_string();
    let mut params = kept;
    params.push("raw=1");
    out.push('?');
    out.push_str(&params.join("&"));
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out
}

/// The direct-download endpoint for a Google Drive file id, or `None` when the
/// URL is not a Drive file link.
///
/// A Drive share needs no page render for the same reason Dropbox's does: the file
/// id is in the URL, and the id derives the bytes. Rendered instead, the lifted
/// candidate is `drive.google.com/drive-viewer/…=s1600-rw-v1` — a *rendering*
/// endpoint, which serves a 943 KB sign-in page to any client webfold can be.
/// Measured 2026-10-04 on a public file: `drive-viewer` returns `text/html` and
/// 943,157 bytes to the transport's agent, where `drive.usercontent.google.com`
/// returns the same file as `application/octet-stream` and 164,294 bytes. Same
/// file, same request, differing only in which endpoint was chosen.
pub fn drive_download_url(url: &str) -> Option<String> {
    let id = drive_file_id(url)?;
    Some(format!("https://drive.usercontent.google.com/download?id={id}&export=download"))
}

/// The Drive file id in a share URL, if it carries one.
///
/// Accepts `/file/d/<id>/…`, `/d/<id>/…`, `open?id=<id>` and `uc?…id=<id>`.
/// The id is accepted only when it is non-empty and entirely `[A-Za-z0-9_-]`:
/// it is interpolated into a query string, so an id carrying `&`, `=`, `#` or a
/// space would be able to add parameters or a fragment to a request the caller
/// did not name. Anything else returns `None`, which leaves the caller on the
/// render path rather than sending a mangled URL.
pub fn drive_file_id(url: &str) -> Option<&str> {
    fn clean(candidate: &str) -> Option<&str> {
        // Refuse rather than truncate. Cutting a malformed id at its first `/`,
        // `#` or `&` would neutralise an injection attempt *and* silently resolve
        // some other file, turning "this is not an id" into "here is a different
        // id". `…/file/d/abc&confirm=t/evil` therefore yields nothing at all.
        let id = candidate.trim();
        if id.is_empty() {
            return None;
        }
        // Google ids are `[A-Za-z0-9_-]`; anything else is not one, and is exactly
        // what a query-injection attempt looks like.
        id.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            .then_some(id)
    }

    let (host, after_scheme) = match url.split_once("://") {
        Some((_, rest)) => rest.split_once(['/', '?']).map_or((rest, rest), |(h, t)| (h, t)),
        None => return None,
    };
    // The host has to be Drive's, with the same dot-boundary rule the platform
    // table uses, so `drive.google.com.evil.test/file/d/abc` and
    // `notdrive.google.com` are not read as Drive links.
    let host = host.split('@').next_back().unwrap_or(host).split(':').next().unwrap_or(host);
    if !(host.eq_ignore_ascii_case("drive.google.com") || host.eq_ignore_ascii_case("www.drive.google.com"))
    {
        return None;
    }

    // Path form: `/file/d/<id>/view`, `/file/d/<id>`, `/d/<id>/…`.
    //
    // Splitting the host off above consumed the leading `/`, so the markers are
    // matched at a *path-segment boundary*: at the start of the remainder or
    // immediately after a `/`. That is what stops `…/file/od/x` or `…/ad/x` from
    // being read as a Drive path, and it needs no allocation to express.
    let path = after_scheme.split_once('?').map(|(p, _)| p).unwrap_or(after_scheme);
    let bytes = path.as_bytes();
    for marker in ["file/d/", "d/"] {
        let mut from = 0usize;
        while let Some(rel) = path[from..].find(marker) {
            let at = from + rel;
            let at_boundary = at == 0 || bytes.get(at - 1) == Some(&b'/');
            from = at + marker.len();
            if !at_boundary {
                continue;
            }
            // The id is one path segment, so it is read as one: a segment cannot
            // contain `/`, which takes the ambiguity out of it entirely. What
            // remains to reject is `&`, `#`, `%` and whitespace inside the
            // segment, which `clean` refuses.
            if let Some(id) = path[from..].split('/').next().and_then(clean) {
                return Some(id);
            }
        }
    }
    // Query form: `open?id=<id>`, `uc?export=download&id=<id>`. The value is the
    // whole `kv` tail for this pair only, so a second `&` means the id was not a
    // clean token and `clean` refuses it.
    let query = after_scheme.split_once('?').map(|(_, q)| q)?;
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == "id").then(|| clean(v)).flatten()
    })
}

/// A site yt-dlp has an extractor for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoPlatform {
    YouTube,
    X,
    Instagram,
    Threads,
    TikTok,
    Vimeo,
    Twitch,
    Reddit,
    Facebook,
    /// A host with no dedicated label — still fetchable via yt-dlp's generic
    /// extractor, so this is not an error state.
    Generic,
    NotAUrl,
}

impl VideoPlatform {
    pub fn key(self) -> &'static str {
        match self {
            VideoPlatform::YouTube => "youtube",
            VideoPlatform::X => "x",
            VideoPlatform::Instagram => "instagram",
            VideoPlatform::Threads => "threads",
            VideoPlatform::TikTok => "tiktok",
            VideoPlatform::Vimeo => "vimeo",
            VideoPlatform::Twitch => "twitch",
            VideoPlatform::Reddit => "reddit",
            VideoPlatform::Facebook => "facebook",
            VideoPlatform::Generic => "generic",
            VideoPlatform::NotAUrl => "not-a-url",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            VideoPlatform::YouTube => "YouTube",
            VideoPlatform::X => "X / Twitter",
            VideoPlatform::Instagram => "Instagram",
            VideoPlatform::Threads => "Threads",
            VideoPlatform::TikTok => "TikTok",
            VideoPlatform::Vimeo => "Vimeo",
            VideoPlatform::Twitch => "Twitch",
            VideoPlatform::Reddit => "Reddit",
            VideoPlatform::Facebook => "Facebook",
            VideoPlatform::Generic => "Generic",
            VideoPlatform::NotAUrl => "Not a URL",
        }
    }
}

/// The (hosts, platform) table. Shared by detection and by `webfold media platforms`.
const VIDEO_PLATFORMS: &[(&[&str], VideoPlatform)] = &[
    (&["youtube.com", "youtu.be", "music.youtube.com"], VideoPlatform::YouTube),
    (&["x.com", "twitter.com"], VideoPlatform::X),
    (&["instagram.com"], VideoPlatform::Instagram),
    (&["threads.net", "threads.com"], VideoPlatform::Threads),
    (&["tiktok.com"], VideoPlatform::TikTok),
    (&["vimeo.com"], VideoPlatform::Vimeo),
    (&["twitch.tv"], VideoPlatform::Twitch),
    (&["reddit.com"], VideoPlatform::Reddit),
    (&["facebook.com", "fb.watch"], VideoPlatform::Facebook),
];

/// Identify the site a media URL belongs to.
pub fn detect_video_platform(url: &str) -> VideoPlatform {
    let Some(host) = host_of(url) else {
        return VideoPlatform::NotAUrl;
    };
    for (hosts, platform) in VIDEO_PLATFORMS {
        if hosts.iter().any(|b| host_matches(&host, b)) {
            return *platform;
        }
    }
    VideoPlatform::Generic
}

/// Every labelled video platform, for `webfold media platforms`.
pub fn video_platforms() -> Vec<(&'static str, &'static str)> {
    VIDEO_PLATFORMS
        .iter()
        .map(|(hosts, p)| (p.key(), p.label()))
        .collect()
}
