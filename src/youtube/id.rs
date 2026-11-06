//! Video-id extraction from YouTube URLs and bare ids. No URL crate: the grammar accepted here
//! is the subset the reference crate accepts, parsed by hand so a malformed input cannot panic.

use super::error::YoutubeError;

/// Hosts accepted for YouTube video URLs (the reference crate's list). `www.` is stripped
/// before the lookup, so `www.youtube.de` matches `youtube.de`.
const VALID_HOSTS: &[&str] = &[
    "youtube.com",
    "www.youtube.com",
    "m.youtube.com",
    "youtu.be",
    "youtube.co.uk",
    "youtube.de",
    "youtube.fr",
    "youtube.jp",
    "youtube.ca",
    "youtube.es",
    "youtube.com.br",
    "youtube.co.in",
    "youtube.co.kr",
];

/// A validated video id: exactly 11 characters of `[A-Za-z0-9_-]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VideoId(String);

impl VideoId {
    /// Validate a raw id string.
    ///
    /// # Errors
    /// `InvalidVideoId` unless the input is exactly 11 characters of `[A-Za-z0-9_-]`.
    pub fn parse(raw: &str) -> Result<Self, YoutubeError> {
        if raw.len() == 11
            && raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            Ok(VideoId(raw.to_string()))
        } else {
            Err(YoutubeError::InvalidVideoId)
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Extract the video id from a watch, `youtu.be`, shorts, live, embed or mobile URL, with or
/// without scheme, or accept a bare 11-character id. Tracking parameters are ignored.
///
/// # Errors
/// `InvalidUrl` when the host is not a YouTube host, the path is not a video path, or the URL
/// has userinfo or a port. `InvalidVideoId` when the extracted id fails validation.
pub fn extract_video_id(raw: &str) -> Result<VideoId, YoutubeError> {
    let input = raw.trim();
    if !input.contains('/') && !input.contains(':') && !input.contains('?') {
        return VideoId::parse(input);
    }

    let rest = if let Some(r) = strip_scheme_ci(input, "https://") {
        r
    } else if let Some(r) = strip_scheme_ci(input, "http://") {
        r
    } else if input.contains("://") {
        return Err(YoutubeError::InvalidUrl);
    } else {
        input
    };

    let path_start = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..path_start];
    if authority.contains('@') || authority.contains(':') {
        return Err(YoutubeError::InvalidUrl);
    }
    let host = authority.to_ascii_lowercase();
    let bare = host.strip_prefix("www.").unwrap_or(&host);
    if !VALID_HOSTS.contains(&host.as_str()) && !VALID_HOSTS.contains(&bare) {
        return Err(YoutubeError::InvalidUrl);
    }

    let after_host = &rest[path_start..];
    let (path, query) = match after_host.find('?') {
        Some(q) => (&after_host[..q], &after_host[q + 1..]),
        None => (after_host, ""),
    };
    let path = path.split('#').next().unwrap_or("");
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();

    let candidate: Option<&str> = if bare == "youtu.be" {
        segments.first().copied()
    } else if segments.first() == Some(&"watch") {
        query
            .split(['&', '#'])
            .filter_map(|pair| pair.split_once('='))
            .find(|(k, _)| *k == "v")
            .map(|(_, v)| v)
    } else if matches!(segments.first(), Some(&"shorts" | &"live" | &"embed")) {
        segments.get(1).copied()
    } else {
        None
    };

    match candidate {
        Some(id) => VideoId::parse(id),
        None => Err(YoutubeError::InvalidUrl),
    }
}

/// Case-insensitive scheme strip that never slices inside a multi-byte character.
fn strip_scheme_ci<'a>(input: &'a str, scheme: &str) -> Option<&'a str> {
    let head = input.get(..scheme.len())?;
    if head.eq_ignore_ascii_case(scheme) {
        input.get(scheme.len()..)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: &str) -> String {
        match extract_video_id(raw) {
            Ok(v) => v.as_str().to_string(),
            Err(e) => panic!("expected id from {raw:?}, got {e}"),
        }
    }

    #[test]
    fn watch_url_with_tracking_params() {
        assert_eq!(
            id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&si=abc&t=30s"),
            "dQw4w9WgXcQ"
        );
    }

    #[test]
    fn short_link_and_scheme_less_forms() {
        assert_eq!(id("https://youtu.be/dQw4w9WgXcQ"), "dQw4w9WgXcQ");
        assert_eq!(id("youtu.be/dQw4w9WgXcQ"), "dQw4w9WgXcQ");
        assert_eq!(id("youtube.com/watch?v=dQw4w9WgXcQ"), "dQw4w9WgXcQ");
        assert_eq!(
            id("HTTPS://WWW.YOUTUBE.COM/watch?v=dQw4w9WgXcQ"),
            "dQw4w9WgXcQ"
        );
    }

    #[test]
    fn shorts_live_embed_and_mobile() {
        assert_eq!(
            id("https://www.youtube.com/shorts/dQw4w9WgXcQ"),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            id("https://www.youtube.com/live/dQw4w9WgXcQ?feature=share"),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            id("https://www.youtube.com/embed/dQw4w9WgXcQ"),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            id("https://m.youtube.com/watch?v=dQw4w9WgXcQ"),
            "dQw4w9WgXcQ"
        );
    }

    #[test]
    fn international_domain_and_bare_id() {
        assert_eq!(
            id("https://youtube.co.uk/watch?v=dQw4w9WgXcQ"),
            "dQw4w9WgXcQ"
        );
        assert_eq!(id("dQw4w9WgXcQ"), "dQw4w9WgXcQ");
        assert_eq!(id("abc-_09ABCz"), "abc-_09ABCz");
    }

    #[test]
    fn rejects_other_hosts_and_paths() {
        for raw in [
            "https://vimeo.com/12345",
            "https://youtube.com.evil.example/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/channel/UCxyz123",
            "https://user@www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com:443/watch?v=dQw4w9WgXcQ",
            "ftp://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/watch",
        ] {
            assert_eq!(
                extract_video_id(raw),
                Err(YoutubeError::InvalidUrl),
                "{raw:?}"
            );
        }
        assert_eq!(extract_video_id(""), Err(YoutubeError::InvalidVideoId));
        assert_eq!(extract_video_id("   "), Err(YoutubeError::InvalidVideoId));
    }

    #[test]
    fn rejects_bad_id_lengths_and_characters() {
        assert_eq!(
            extract_video_id("https://youtu.be/short"),
            Err(YoutubeError::InvalidVideoId)
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQQ"),
            Err(YoutubeError::InvalidVideoId)
        );
        assert_eq!(
            extract_video_id("dQw4w9W!cQ@"),
            Err(YoutubeError::InvalidVideoId)
        );
        assert_eq!(
            extract_video_id("https://youtu.be/dQw4w9W%20cQ"),
            Err(YoutubeError::InvalidVideoId)
        );
    }

    #[test]
    fn multibyte_input_does_not_panic() {
        assert!(extract_video_id("ééééééééééééé").is_err());
        assert!(extract_video_id("é://").is_err());
    }
}
