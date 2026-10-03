//! Tests for the media acquisition face: platform detection, URL rewriting, the
//! error taxonomy, candidate lifting, EXIF, format selection and formatting.
//!
//! Network-dependent paths (fetching a share page, probing yt-dlp) are not
//! exercised here — they need live origins and would make this a flaky suite.
//! What *is* exercised is every decision those paths make before they touch a
//! socket, because that is where a wrong answer looks like success.

use webfold::media::format::{
    format_bytes, format_duration, format_speed, shorten_path, truncate, wrap_text,
};
use webfold::media::platform::{detect_platform, detect_video_platform, host_of, SharePlatform, VideoPlatform};
use webfold::media::share::{absolutize, exif_datetime, lift_candidates};
use webfold::media::video::{select, BinarySource, Format, FormatSelector};
use webfold::media::{
    extension_for, is_image_content_type, is_video_content_type, looks_like_html, Asset,
    MediaError, MAX_ASSET_BYTES,
};

// ---------------------------------------------------------------------------
// Host parsing.
// ---------------------------------------------------------------------------

#[test]
fn host_parsing_handles_scheme_case_userinfo_and_ports() {
    assert_eq!(host_of("https://share.icloud.com/photos/x").as_deref(), Some("share.icloud.com"));
    assert_eq!(host_of("HTTPS://Share.ICloud.COM/photos/x").as_deref(), Some("share.icloud.com"));
    assert_eq!(host_of("http://example.com:8080/a/b?c#d").as_deref(), Some("example.com"));
    assert_eq!(host_of("https://user:pw@example.com/x").as_deref(), Some("example.com"));
    assert_eq!(host_of("https://example.com").as_deref(), Some("example.com"));
    assert_eq!(host_of("not a url"), None);
    assert_eq!(host_of(""), None);
    assert_eq!(host_of("https://"), None);
    assert_eq!(host_of("ftp://example.com"), None);
}

/// The dot-boundary rule is the whole point: a lookalike domain must not
/// resolve as the service it imitates.
#[test]
fn lookalike_domains_are_not_matched() {
    assert_eq!(detect_platform("https://fakedropbox.com/s/abc"), SharePlatform::Unknown);
    assert_eq!(detect_platform("https://dropbox.com.evil.test/s/abc"), SharePlatform::Unknown);
    assert_eq!(detect_platform("https://evil-icloud.com/photos/x"), SharePlatform::Unknown);
    assert_eq!(detect_video_platform("https://notyoutube.com/watch?v=x"), VideoPlatform::Generic);
    assert_eq!(detect_platform("https://youtube.com.evil.test/w"), SharePlatform::Unknown);
    // A real subdomain IS a subdomain — evil.youtube.com is youtube.com's.
    assert_eq!(detect_video_platform("https://studio.youtube.com/w"), VideoPlatform::YouTube);
    // A lookalike that merely ends in the same letters is not.
    assert_eq!(detect_video_platform("https://notyoutube.com/w"), VideoPlatform::Generic);
}

#[test]
fn share_platform_detection_covers_every_documented_pattern() {
    for (url, want) in [
        ("https://share.icloud.com/photos/ABC123", SharePlatform::ICloud),
        ("https://www.icloud.com/photos/#abc", SharePlatform::ICloud),
        ("https://dropbox.com/s/abc/file.jpg", SharePlatform::Dropbox),
        ("https://dropbox.com/scl/fi/abc/file.jpg", SharePlatform::Dropbox),
        ("https://dropbox.com/sh/abc", SharePlatform::Dropbox),
        ("https://www.dropbox.com/s/abc", SharePlatform::Dropbox),
        ("https://photos.app.goo.gl/abc", SharePlatform::GooglePhotos),
        ("https://photos.google.com/share/abc", SharePlatform::GooglePhotos),
        ("https://drive.google.com/file/d/abc/view", SharePlatform::GoogleDrive),
        ("https://drive.google.com/open?id=abc", SharePlatform::GoogleDrive),
        ("https://docs.google.com/file/d/abc", SharePlatform::GoogleDrive),
    ] {
        assert_eq!(detect_platform(url), want, "wrong platform for {url}");
    }
}

/// A bare iCloud URL with no `/photos/` is a login page, not a share.
#[test]
fn icloud_requires_the_photos_path() {
    assert_eq!(detect_platform("https://www.icloud.com/"), SharePlatform::Unknown);
    assert_eq!(detect_platform("https://icloud.com/photos/abc"), SharePlatform::ICloud);
}

/// Roadmap platforms are recognised so the CLI can say "known but unsupported"
/// rather than "unknown URL" — but they are not claimed as implemented.
#[test]
fn roadmap_platforms_are_recognised_but_not_supported() {
    for (url, want) in [
        ("https://onedrive.live.com/redir?abc", SharePlatform::OneDrive),
        ("https://1drv.ms/u/abc", SharePlatform::OneDrive),
        ("https://imgur.com/abc", SharePlatform::Imgur),
        ("https://www.flickr.com/photos/user/123", SharePlatform::Flickr),
    ] {
        let got = detect_platform(url);
        assert_eq!(got, want, "wrong platform for {url}");
        assert!(!got.is_supported(), "{url} must not claim support yet");
    }
    // The four that ship are supported.
    for p in [
        SharePlatform::ICloud,
        SharePlatform::Dropbox,
        SharePlatform::GooglePhotos,
        SharePlatform::GoogleDrive,
    ] {
        assert!(p.is_supported(), "{} should be supported", p.key());
    }
}

#[test]
fn video_platform_detection_covers_the_whole_table() {
    for (url, want) in [
        ("https://youtu.be/dQw4w9WgXcQ", VideoPlatform::YouTube),
        ("https://www.youtube.com/watch?v=x", VideoPlatform::YouTube),
        ("https://music.youtube.com/watch?v=x", VideoPlatform::YouTube),
        ("https://x.com/user/status/1", VideoPlatform::X),
        ("https://twitter.com/user/status/1", VideoPlatform::X),
        ("https://instagram.com/p/abc", VideoPlatform::Instagram),
        ("https://threads.net/@u/post/abc", VideoPlatform::Threads),
        ("https://www.tiktok.com/@u/video/1", VideoPlatform::TikTok),
        ("https://vimeo.com/123", VideoPlatform::Vimeo),
        ("https://twitch.tv/videos/1", VideoPlatform::Twitch),
        ("https://reddit.com/r/x/comments/1", VideoPlatform::Reddit),
        ("https://facebook.com/watch?v=x", VideoPlatform::Facebook),
        ("https://fb.watch/abc", VideoPlatform::Facebook),
    ] {
        assert_eq!(detect_video_platform(url), want, "wrong platform for {url}");
    }
    // An unlisted site is still fetchable via the generic extractor, so it is
    // `Generic`, not an error.
    assert_eq!(detect_video_platform("https://example.org/v/1"), VideoPlatform::Generic);
    assert_eq!(detect_video_platform("nonsense"), VideoPlatform::NotAUrl);
}

// ---------------------------------------------------------------------------
// Dropbox normalization.
// ---------------------------------------------------------------------------

#[test]
fn dropbox_urls_are_rewritten_to_raw_bytes() {
    // dl=1 serves an HTML interstitial; raw=1 serves the bytes.
    assert_eq!(
        webfold::media::platform::normalize_dropbox_url("https://dropbox.com/s/a/f.jpg"),
        "https://dropbox.com/s/a/f.jpg?raw=1"
    );
    // An existing dl/raw is replaced, not duplicated.
    assert_eq!(
        webfold::media::platform::normalize_dropbox_url("https://dropbox.com/s/a/f.jpg?dl=0"),
        "https://dropbox.com/s/a/f.jpg?raw=1"
    );
    assert_eq!(
        webfold::media::platform::normalize_dropbox_url("https://dropbox.com/s/a/f.jpg?raw=1"),
        "https://dropbox.com/s/a/f.jpg?raw=1"
    );
    // Other parameters survive, and the separator stays singular.
    assert_eq!(
        webfold::media::platform::normalize_dropbox_url("https://dropbox.com/s/a/f.jpg?dl=1&foo=bar"),
        "https://dropbox.com/s/a/f.jpg?foo=bar&raw=1"
    );
    // No stray `?` or `&` survives.
    let out = webfold::media::platform::normalize_dropbox_url("https://dropbox.com/s/a/f.jpg?dl=1&");
    assert!(!out.contains("&&"), "{out}");
    assert!(!out.ends_with('?'), "{out}");
    assert!(!out.ends_with('&'), "{out}");
    // A fragment is preserved.
    assert_eq!(
        webfold::media::platform::normalize_dropbox_url("https://dropbox.com/s/a/f.jpg?dl=0#x"),
        "https://dropbox.com/s/a/f.jpg?raw=1#x"
    );
}

// ---------------------------------------------------------------------------
// URL joining.
// ---------------------------------------------------------------------------

#[test]
fn absolutize_handles_absolute_protocol_relative_and_root_relative() {
    let base = "https://share.icloud.com/photos/abc";
    assert_eq!(
        absolutize("https://cvws.icloud-content.com/x.jpg", base).as_deref(),
        Some("https://cvws.icloud-content.com/x.jpg")
    );
    assert_eq!(
        absolutize("//cvws.icloud-content.com/x.jpg", base).as_deref(),
        Some("https://cvws.icloud-content.com/x.jpg")
    );
    assert_eq!(
        absolutize("/assets/x.jpg", base).as_deref(),
        Some("https://share.icloud.com/assets/x.jpg")
    );
    // Fragment-only, script and data URLs are never assets.
    for junk in ["#top", "javascript:void(0)", "data:image/png;base64,AAA", "", "   "] {
        assert_eq!(absolutize(junk, base), None, "{junk:?} should not resolve");
    }
}

// ---------------------------------------------------------------------------
// Candidate lifting.
// ---------------------------------------------------------------------------

#[test]
fn lift_prefers_the_platform_cdn_and_deduplicates() {
    let html = r#"
      <html><body>
        <img src="https://example.com/thumb.jpg">
        <img data-src="https://cvws.icloud-content.com/full.jpg">
        <img srcset="https://cvws.icloud-content.com/huge.jpg 2x, https://cdn.other/x.jpg 1x">
        <a href="https://share.icloud.com/photos/abc">back</a>
      </body></html>"#;
    let out = lift_candidates(html, "https://share.icloud.com/photos/abc", SharePlatform::ICloud);
    assert_eq!(
        out.first().map(String::as_str),
        Some("https://cvws.icloud-content.com/full.jpg"),
        "a platform-CDN candidate must sort first, got {out:?}"
    );
    assert!(out.contains(&"https://cvws.icloud-content.com/huge.jpg".to_string()));
    // srcset takes only its first entry — the 1x fallback is not the asset.
    assert!(!out.iter().any(|u| u.contains("cdn.other")));
    let mut deduped = out.clone();
    deduped.sort();
    deduped.dedup();
    assert_eq!(deduped.len(), out.len(), "candidates must be deduplicated");
}

#[test]
fn lift_falls_back_to_any_host_when_no_cdn_candidate_exists() {
    let html = r#"<img src="/img/only.jpg">"#;
    let out = lift_candidates(html, "https://example.test/share/x", SharePlatform::ICloud);
    assert_eq!(out, vec!["https://example.test/img/only.jpg".to_string()]);
}

#[test]
fn lift_survives_a_page_with_no_images() {
    assert!(lift_candidates("<html><body>nothing</body></html>", "https://x.test/", SharePlatform::ICloud).is_empty());
    assert!(lift_candidates("", "https://x.test/", SharePlatform::ICloud).is_empty());
}

// ---------------------------------------------------------------------------
// Content-type classification and the HTML-disguise check.
// ---------------------------------------------------------------------------

#[test]
fn content_types_classify_the_platforms_formats() {
    for ct in ["image/jpeg", "image/JPEG; charset=binary", "image/png", "image/webp", "image/heic", "image/avif"] {
        assert!(is_image_content_type(ct), "{ct} should be an image");
    }
    for ct in ["video/mp4", "video/webm", "application/octet-stream", "text/html"] {
        assert!(!is_image_content_type(ct), "{ct} should not be an image");
    }
    assert!(is_video_content_type("video/mp4"));
    assert!(!is_video_content_type("image/mp4"));
}

#[test]
fn extensions_are_derived_not_trusted() {
    assert_eq!(extension_for("image/jpeg"), "jpg");
    assert_eq!(extension_for("image/jpeg; charset=x"), "jpg");
    assert_eq!(extension_for("image/heic"), "heic");
    assert_eq!(extension_for("video/quicktime"), "mov");
    assert_eq!(extension_for("audio/mpeg"), "mp3");
    // An unknown type gets a generic extension rather than a guess.
    assert_eq!(extension_for("application/x-weird"), "bin");
    assert_eq!(extension_for(""), "bin");
}

/// The 200-with-an-HTML-body case is the one that silently produces a "downloaded
/// image" that is a login page. Both the header and the magic bytes are checked,
/// because an origin can send either one alone.
#[test]
fn html_disguised_as_media_is_detected_either_way() {
    assert!(looks_like_html("text/html; charset=utf-8", b"<html>"));
    // Header says image, bytes say HTML.
    assert!(looks_like_html("image/jpeg", b"<!DOCTYPE html>\n<html><body>login"));
    assert!(looks_like_html("image/jpeg", b"\n\n  <html lang=\"en\">"));
    // Legitimate JPEG magic bytes must not trip it.
    assert!(!looks_like_html("image/jpeg", &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10]));
    assert!(!looks_like_html("image/png", &[0x89, 0x50, 0x4E, 0x47]));
}

// ---------------------------------------------------------------------------
// Error taxonomy.
// ---------------------------------------------------------------------------

/// Every variant must map to a distinct exit code, because a caller branching on
/// "needs a login" vs "link is dead" is doing real work.
#[test]
fn error_variants_have_distinct_exit_codes() {
    let all = [
        MediaError::CaptureFailure { detail: String::new() },
        MediaError::Usage { detail: String::new() },
        MediaError::Network { detail: String::new() },
        MediaError::AuthRequired { detail: String::new() },
        MediaError::NotFound { detail: String::new() },
        MediaError::UnsupportedType { detail: String::new(), resolved_as: String::new() },
        MediaError::RateLimited { detail: String::new() },
        MediaError::Internal { detail: String::new() },
    ];
    let mut codes: Vec<i32> = all.iter().map(|e| e.exit_code()).collect();
    codes.sort_unstable();
    let before = codes.len();
    codes.dedup();
    assert_eq!(codes.len(), before, "exit codes collide: {codes:?}");
    // giil's numbering, preserved so existing callers keep working.
    assert_eq!(all[0].exit_code(), 1);
    assert_eq!(all[1].exit_code(), 2);
    assert_eq!(all[2].exit_code(), 10);
    assert_eq!(all[3].exit_code(), 11);
    assert_eq!(all[4].exit_code(), 12);
    assert_eq!(all[5].exit_code(), 13);
}

#[test]
fn error_json_carries_a_remediation() {
    let e = MediaError::AuthRequired { detail: "login wall".into() };
    let j = e.to_json("icloud");
    assert_eq!(j["ok"], false);
    assert_eq!(j["schema_version"], "1");
    assert_eq!(j["platform"], "icloud");
    assert_eq!(j["error"]["code"], "AUTH_REQUIRED");
    assert_eq!(j["error"]["message"], "login wall");
    assert!(
        j["error"]["remediation"].as_str().unwrap().contains("publicly shared"),
        "auth errors must say what to do about it"
    );
    // UnsupportedType also names what it actually resolved to, so a caller that
    // reached the video face through the image path can route onward.
    let u = MediaError::UnsupportedType {
        detail: "share resolves to a video".into(),
        resolved_as: "video/mp4".into(),
    };
    assert_eq!(u.to_json("icloud")["error"]["code"], "UNSUPPORTED_TYPE");
    assert_eq!(u.to_json("icloud")["error"]["resolved_as"], "video/mp4");
}

#[test]
fn asset_file_names_keep_the_giil_shape() {
    let a = Asset {
        source_url: "https://x/y.jpg".into(),
        method: "url-extraction".into(),
        content_type: "image/jpeg".into(),
        size: 1024,
        width: Some(4032),
        height: Some(3024),
        datetime: None,
        extension: "jpg".into(),
    };
    assert_eq!(a.file_name("icloud", "20240115_143245"), "icloud_20240115_143245_4032x3024.jpg");
    let no_dims = Asset { width: None, height: None, ..a.clone() };
    assert_eq!(no_dims.file_name("dropbox", "20240115_143245"), "dropbox_20240115_143245.jpg");
}

#[test]
fn asset_bound_is_bounded() {
    assert!(MAX_ASSET_BYTES > 0 && MAX_ASSET_BYTES < 4 * 1024 * 1024 * 1024);
}

// ---------------------------------------------------------------------------
// EXIF.
// ---------------------------------------------------------------------------

/// Build a minimal JPEG carrying a big-endian TIFF/Exif APP1 with DateTimeOriginal.
fn jpeg_with_exif(datetime: &str) -> Vec<u8> {
    let dt: Vec<u8> = datetime.bytes().collect();
    let mut tiff: Vec<u8> = Vec::new();
    tiff.extend_from_slice(b"MM"); // big-endian
    tiff.extend_from_slice(&[0x00, 0x2A]); // 42
    tiff.extend_from_slice(&[0x00, 0x00, 0x00, 0x08]); // IFD0 at 8
    tiff.extend_from_slice(&[0x00, 0x01]); // one entry
    tiff.extend_from_slice(&[0x90, 0x03]); // DateTimeOriginal
    tiff.extend_from_slice(&[0x00, 0x02]); // ASCII
    tiff.extend_from_slice(&(dt.len() as u32 + 1).to_be_bytes()); // count includes the NUL, as real writers do
    tiff.extend_from_slice(&[0x00, 0x00, 0x00, 0x18]); // value at offset 24
    tiff.extend_from_slice(&[0x00, 0x00]); // next IFD
    tiff.extend_from_slice(&dt);
    tiff.extend_from_slice(&[0x00]); // NUL terminator

    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend_from_slice(&tiff);
    let seglen = (app1.len() + 2) as u16;

    let mut jpeg: Vec<u8> = vec![0xFF, 0xD8];
    jpeg.extend_from_slice(&[0xFF, 0xE1]);
    jpeg.extend_from_slice(&seglen.to_be_bytes());
    jpeg.extend_from_slice(&app1);
    jpeg.extend_from_slice(&[0xFF, 0xD9]);
    jpeg
}

#[test]
fn exif_datetime_is_read_from_a_well_formed_jpeg() {
    let bytes = jpeg_with_exif("2024:01:15 14:32:45");
    assert_eq!(exif_datetime(&bytes).as_deref(), Some("2024-01-15T14:32:45Z"));
}

/// Share pages are attacker-controlled. A truncated or lying segment length must
/// produce `None`, never a panic and never an over-read.
#[test]
fn exif_walk_rejects_malformed_segments_without_panicking() {
    // Not a JPEG at all.
    assert_eq!(exif_datetime(b"not a jpeg at all"), None);
    assert_eq!(exif_datetime(&[]), None);
    assert_eq!(exif_datetime(&[0xFF]), None);

    // JPEG magic, then a segment length that runs past the end.
    let mut truncated = vec![0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF];
    truncated.extend_from_slice(b"Exif\0\0");
    assert_eq!(exif_datetime(&truncated), None);

    // A zero length is also invalid.
    assert_eq!(exif_datetime(&[0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x00]), None);

    // Well-formed header but a garbage TIFF magic.
    let mut bad_tiff = vec![0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x0C, b'E', b'x', b'i', b'f', 0, 0, b'X', b'Y'];
    bad_tiff.push(0xFF);
    bad_tiff.push(0xD9);
    assert_eq!(exif_datetime(&bad_tiff), None);
}

#[test]
fn exif_ignores_a_png() {
    assert_eq!(exif_datetime(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]), None);
}

// ---------------------------------------------------------------------------
// yt-dlp binary resolution.
// ---------------------------------------------------------------------------

#[test]
fn only_a_real_yt_dlp_binary_is_accepted() {
    assert!(webfold::media::video::is_acceptable_binary("/usr/bin/yt-dlp"));
    assert!(webfold::media::video::is_acceptable_binary("yt-dlp"));
    assert!(webfold::media::video::is_acceptable_binary("yt-dlp.exe"));
    // youtube-dl is a different, much older program with a different flag set.
    // Accepting it would silently degrade the whole format table.
    assert!(!webfold::media::video::is_acceptable_binary("youtube-dl"));
    assert!(!webfold::media::video::is_acceptable_binary("yt-dlp-malware"));
}

#[test]
fn release_asset_names_match_the_yt_dlp_matrix() {
    let f = webfold::media::video::release_asset_name;
    assert_eq!(f("linux", "x86_64"), Some("yt-dlp_linux"));
    assert_eq!(f("linux", "aarch64"), Some("yt-dlp_linux_aarch64"));
    assert_eq!(f("macos", "aarch64"), Some("yt-dlp_macos"));
    assert_eq!(f("windows", "x86_64"), Some("yt-dlp.exe"));
    // An unknown triple returns None rather than guessing a wrong binary.
    assert_eq!(f("freebsd", "riscv64"), None);
    assert_eq!(
        webfold::media::video::release_url("yt-dlp_linux"),
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux"
    );
}

#[test]
fn binary_sources_expose_their_path() {
    for src in [
        BinarySource::System("yt-dlp".into()),
        BinarySource::Cached("/c/yt-dlp".into()),
        BinarySource::Downloaded("/d/yt-dlp".into()),
    ] {
        assert!(!src.path().is_empty());
    }
}

// ---------------------------------------------------------------------------
// Format selection.
// ---------------------------------------------------------------------------

fn fmt(idx: usize, id: &str, h: Option<u32>, video: bool, audio: bool, abr: Option<f64>) -> Format {
    Format {
        index: idx,
        id: id.to_string(),
        ext: if video { "mp4".into() } else { "m4a".into() },
        resolution: None,
        width: h.map(|v| v * 16 / 9),
        height: h,
        fps: None,
        has_video: video,
        has_audio: audio,
        abr,
        filesize: None,
        approximate: false,
    }
}

#[test]
fn audio_only_picks_the_highest_bitrate_stream() {
    let formats = vec![
        fmt(0, "140", None, false, true, Some(128.0)),
        fmt(1, "251", None, false, true, Some(160.0)),
        fmt(2, "137", Some(1080), true, false, None),
    ];
    assert_eq!(select(&formats, &FormatSelector::AudioOnly), Some(1));
}

#[test]
fn max_height_respects_its_ceiling_and_prefers_the_taller_stream() {
    let formats = vec![
        fmt(0, "a", Some(480), true, true, None),
        fmt(1, "b", Some(720), true, true, None),
        fmt(2, "c", Some(1080), true, true, None),
    ];
    assert_eq!(select(&formats, &FormatSelector::MaxHeight(720)), Some(1));
    // Nothing at or below the ceiling must not silently return a taller stream.
    assert_eq!(select(&formats, &FormatSelector::MaxHeight(240)), None);
    assert_eq!(select(&formats, &FormatSelector::MaxHeight(4000)), Some(2));
}

#[test]
fn selection_by_index_and_id() {
    let formats = vec![fmt(0, "a", Some(360), true, true, None), fmt(1, "b", Some(720), true, true, None)];
    assert_eq!(select(&formats, &FormatSelector::Index(1)), Some(1));
    assert_eq!(select(&formats, &FormatSelector::Index(9)), None);
    assert_eq!(select(&formats, &FormatSelector::Id("a".into())), Some(0));
    assert_eq!(select(&formats, &FormatSelector::Id("nope".into())), None);
}

#[test]
fn best_prefers_a_muxed_stream_then_falls_back_to_video_only() {
    let muxed = vec![
        fmt(0, "v", Some(720), true, false, None),
        fmt(1, "a", None, false, true, Some(128.0)),
        fmt(2, "m", Some(1080), true, true, None),
    ];
    assert_eq!(select(&muxed, &FormatSelector::Best), Some(2));
    let video_only = vec![fmt(0, "v", Some(720), true, false, None)];
    assert_eq!(select(&video_only, &FormatSelector::Best), Some(0));
    assert_eq!(select(&[], &FormatSelector::Best), None);
}

#[test]
fn format_labels_read_for_a_picker() {
    let mut a = fmt(0, "137", Some(1080), true, true, None);
    a.fps = Some(60.0);
    assert_eq!(a.label(), "1080p60");
    a.fps = Some(30.0);
    assert_eq!(a.label(), "1080p");
    let audio = fmt(1, "251", None, false, true, Some(160.0));
    assert_eq!(audio.label(), "audio only (m4a) · 160kbps");
    // An approximate size is marked, so a picker never presents a guess as fact.
    let mut sized = fmt(2, "22", Some(720), true, true, None);
    sized.filesize = Some(13_000_000);
    assert_eq!(sized.size_display(), "12 MB");
    sized.approximate = true;
    assert_eq!(sized.size_display(), "~12 MB");
}

// ---------------------------------------------------------------------------
// Formatting.
// ---------------------------------------------------------------------------

#[test]
fn byte_formatting_switches_decimal_place_at_ten() {
    assert_eq!(format_bytes(0.0), "");
    assert_eq!(format_bytes(-5.0), "");
    assert_eq!(format_bytes(f64::NAN), "");
    assert_eq!(format_bytes(512.0), "512 B");
    assert_eq!(format_bytes(1024.0), "1.0 KB");
    assert_eq!(format_bytes(9.9 * 1024.0), "9.9 MB".replace("MB", "KB"));
    assert_eq!(format_bytes(13_000_000.0), "12 MB");
    assert_eq!(format_bytes(1_500_000_000.0), "1.4 GB");
    // The 9.9/10 switch is what stops a progress line flickering between
    // "9.9 KB" and "10 KB".
    assert_eq!(format_bytes(10.0 * 1024.0), "10 KB");
}

#[test]
fn duration_formatting_zero_pads_minutes_only_with_hours() {
    assert_eq!(format_duration(0.0), "");
    assert_eq!(format_duration(-1.0), "");
    assert_eq!(format_duration(5.0), "0:05");
    assert_eq!(format_duration(65.0), "1:05");
    assert_eq!(format_duration(3661.0), "1:01:01");
    assert_eq!(format_speed(1024.0 * 1024.0 * 12.0), "12 MB/s");
    assert_eq!(format_speed(0.0), "");
}

#[test]
fn wrapping_and_truncation_are_character_safe() {
    assert_eq!(wrap_text("the quick brown fox jumps", 10), vec!["the quick", "brown fox", "jumps"]);
    assert_eq!(wrap_text("", 10), Vec::<String>::new());
    // Multi-byte text must not be sliced mid-codepoint.
    let emoji = "👋👋👋👋👋";
    assert_eq!(truncate(emoji, 3), "👋👋…");
    assert_eq!(truncate("short", 10), "short");
}

#[test]
fn path_shortening_keeps_the_extension_and_collapses_home() {
    let home = "/home/dev";
    let long = format!("{home}/Downloads/some/deeply/nested/folder/a-very-long-video-filename.mp4");
    let out = shorten_path(&long, home, 30);
    assert!(out.starts_with("~/"), "{out}");
    assert!(out.ends_with(".mp4"), "{out}");
    assert!(out.contains('…'));
    // Short enough is returned untouched.
    assert_eq!(shorten_path("/a/b.mp4", home, 100), "/a/b.mp4");
}

// ---------------------------------------------------------------------------
// Base64.
// ---------------------------------------------------------------------------

/// Cross-checked against Python's `base64.b64encode`, because a hand-rolled
/// encoder is exactly the kind of thing that is subtly wrong at the padding
/// boundaries and never wrong in the middle.
#[test]
fn base64_matches_the_rfc_4648_reference_vectors() {
    let cases: &[(&[u8], &str)] = &[
        (b"", ""),
        (b"f", "Zg=="),
        (b"fo", "Zm8="),
        (b"foo", "Zm9v"),
        (b"foob", "Zm9vYg=="),
        (b"fooba", "Zm9vYmE="),
        (b"foobar", "Zm9vYmFy"),
        (b"Hello, world!", "SGVsbG8sIHdvcmxkIQ=="),
        // Bytes that exercise every sextet value, including the high bits.
        (&[0x00, 0x01, 0x02, 0x03, 0x04, 0x05], "AAECAwQF"),
        (&[0xff, 0xfe, 0xfd, 0xfc], "//79/A=="),
        (&[0x00, 0x00, 0x00, 0x00], "AAAAAA=="),
    ];
    for (raw, want) in cases {
        assert_eq!(
            webfold::media::base64_encode(raw),
            *want,
            "wrong encoding for {raw:?}"
        );
    }
}

#[test]
fn base64_is_chunk_length_agnostic() {
    // Padding depends on how many bytes were present, not on their values —
    // the bug a naive implementation makes by inspecting trailing zero bytes.
    assert_eq!(webfold::media::base64_encode(&[0, 0]), "AAA=");
    assert_eq!(webfold::media::base64_encode(&[0, 0, 0]), "AAAA");
    assert_eq!(webfold::media::base64_encode(&[0, 0, 0, 0]), "AAAAAA==");
    // Every length from 0..8 must produce a whole number of 4-char groups.
    for n in 0..8usize {
        let out = webfold::media::base64_encode(&vec![0xABu8; n]);
        assert_eq!(out.len() % 4, 0, "length {n} produced a partial group");
    }
}
