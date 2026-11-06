//! Player-response parsing (caption-track list, playability classification) and caption-track
//! selection. Pure: the request itself lives in `mod.rs`.

use super::error::YoutubeError;
use serde::Deserialize;

/// Language codes tried, in order, when `language` is `auto` and the player names no default.
/// Matches the reference crate's `AUTO_DETECT_ORDER`.
pub const AUTO_DETECT_ORDER: &[&str] = &[
    "en", "es", "fr", "de", "tr", "pt", "ja", "ko", "zh", "it", "ru", "ar",
];

/// `asr` is YouTube's auto-generated track; anything else is treated as a creator-uploaded one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Manual,
    Asr,
}

impl TrackKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            TrackKind::Manual => "manual",
            TrackKind::Asr => "asr",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptionTrack {
    /// Caption endpoint, always an https URL on a youtube.com host.
    pub base_url: String,
    /// BCP-47 code as YouTube reports it (case preserved, e.g. `pt-BR`).
    pub language_code: String,
    pub kind: TrackKind,
    /// Display name, e.g. `English (auto-generated)`.
    pub name: Option<String>,
}

/// The caption tracks of one player response, with the default track's base URL when the
/// response names one (`captions.playerCaptionsTracklistRenderer.defaultCaptionTrackIndex`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerTracks {
    pub tracks: Vec<CaptionTrack>,
    pub default_base_url: Option<String>,
}

/// A caption track chosen for a request, with a note when the choice is not the one asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice<'a> {
    pub track: &'a CaptionTrack,
    pub note: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayerResponse {
    playability_status: Option<Playability>,
    captions: Option<Captions>,
}

#[derive(Deserialize)]
struct Playability {
    status: String,
    reason: Option<String>,
}

#[derive(Deserialize)]
struct Captions {
    #[serde(rename = "playerCaptionsTracklistRenderer")]
    renderer: Option<Renderer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Renderer {
    caption_tracks: Option<Vec<RawTrack>>,
    default_caption_track_index: Option<i64>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct RawTrack {
    base_url: Option<String>,
    language_code: Option<String>,
    kind: Option<String>,
    name: Option<RawName>,
}

#[derive(Deserialize, Clone)]
struct RawName {
    #[serde(rename = "simpleText")]
    simple_text: Option<String>,
    runs: Option<Vec<RawRun>>,
}

#[derive(Deserialize, Clone)]
struct RawRun {
    text: Option<String>,
}

/// Parse a `/youtubei/v1/player` response: fail on a playability status that is not OK, and
/// otherwise return the caption tracks (empty when the video has none).
///
/// # Errors
/// `ConsentWall`, `BotCheck` or `Parse` when the body is an HTML page or not valid JSON; the
/// classified playability error when `playabilityStatus` is not `OK`.
pub fn parse_player_response(body: &str) -> Result<PlayerTracks, YoutubeError> {
    if let Some(wall) = html_wall(body) {
        return Err(wall);
    }
    let resp: PlayerResponse = serde_json::from_str(body)
        .map_err(|e| YoutubeError::Parse(format!("player response: {e}")))?;
    if let Some(ps) = &resp.playability_status {
        if let Some(err) = classify_playability(&ps.status, ps.reason.as_deref()) {
            return Err(err);
        }
    }
    let renderer = resp.captions.and_then(|c| c.renderer);
    let (raw, default_index) = match renderer {
        Some(r) => (
            r.caption_tracks.unwrap_or_default(),
            r.default_caption_track_index,
        ),
        None => (Vec::new(), None),
    };
    let tracks: Vec<CaptionTrack> = raw.iter().cloned().filter_map(to_track).collect();
    // The index refers to the unfiltered list; resolve it to the track's URL before filtering.
    let default_base_url = default_index
        .and_then(|i| usize::try_from(i).ok())
        .and_then(|i| raw.get(i))
        .and_then(|t| t.base_url.clone())
        .filter(|u| is_youtube_https(u));
    Ok(PlayerTracks {
        tracks,
        default_base_url,
    })
}

/// Map a non-OK `playabilityStatus` to a specific error. `None` for `OK`.
#[must_use]
pub fn classify_playability(status: &str, reason: Option<&str>) -> Option<YoutubeError> {
    if status == "OK" {
        return None;
    }
    let text = reason.unwrap_or("").trim();
    let lower = text.to_ascii_lowercase();
    let shown = if text.is_empty() {
        "no reason given".to_string()
    } else {
        text.to_string()
    };
    if lower.contains("not a bot")
        || lower.contains("not a robot")
        || lower.contains("unusual traffic")
    {
        return Some(YoutubeError::BotCheck);
    }
    if status == "AGE_CHECK_REQUIRED"
        || lower.contains("age-restricted")
        || lower.contains("age restricted")
        || lower.contains("confirm your age")
    {
        return Some(YoutubeError::AgeRestricted);
    }
    if lower.contains("private") {
        return Some(YoutubeError::Private);
    }
    if lower.contains("unavailable")
        || lower.contains("removed")
        || lower.contains("terminated")
        || lower.contains("no longer available")
    {
        return Some(YoutubeError::Unavailable(shown));
    }
    if status == "LOGIN_REQUIRED" {
        return Some(YoutubeError::LoginRequired(shown));
    }
    Some(YoutubeError::Unplayable {
        status: status.to_string(),
        reason: shown,
    })
}

/// Detect an HTML page (consent interstitial, bot check, error page) returned where JSON or
/// caption XML was expected. `None` for a body that does not start with `<` or is not HTML.
#[must_use]
pub fn html_wall(body: &str) -> Option<YoutubeError> {
    let t = body.trim_start();
    if !t.starts_with('<') {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if lower.contains("consent.youtube.com") || lower.contains("consent.google.com") {
        return Some(YoutubeError::ConsentWall);
    }
    if lower.contains("unusual traffic")
        || lower.contains("not a robot")
        || lower.contains("not a bot")
    {
        return Some(YoutubeError::BotCheck);
    }
    if lower.starts_with("<!doctype html") || lower.starts_with("<html") {
        return Some(YoutubeError::Parse("unexpected HTML response".to_string()));
    }
    None
}

/// The Innertube player request body, identical to the reference crate's (ANDROID client).
#[must_use]
pub fn innertube_body(video_id: &str) -> serde_json::Value {
    serde_json::json!({
        "context": {
            "client": {
                "clientName": "ANDROID",
                "clientVersion": "20.10.38",
                "androidSdkVersion": 30,
                "hl": "en",
                "gl": "US"
            }
        },
        "videoId": video_id
    })
}

/// Choose the track to fetch.
///
/// `auto` (or empty): the player's default track when named; otherwise the first of
/// `AUTO_DETECT_ORDER` with a track; otherwise the best overall track.
///
/// A specific code: exact match, then base-language match (`en` for `en-US`, or the reverse),
/// then the best overall track with a note saying which language was used.
///
/// Within any one language, a manual track beats an auto-generated one.
///
/// # Errors
/// `NoCaptions` when `tracks` is empty.
pub fn choose_track<'a>(
    tracks: &'a [CaptionTrack],
    language: &str,
    default_base_url: Option<&str>,
) -> Result<Choice<'a>, YoutubeError> {
    if tracks.is_empty() {
        return Err(YoutubeError::NoCaptions);
    }
    let requested = language.trim().to_ascii_lowercase();
    if requested.is_empty() || requested == "auto" {
        if let Some(url) = default_base_url {
            if let Some(t) = tracks.iter().find(|t| t.base_url == url) {
                return Ok(Choice {
                    track: t,
                    note: None,
                });
            }
        }
        for lang in AUTO_DETECT_ORDER {
            if let Some(t) = best(tracks, |code| base_language(code) == *lang) {
                return Ok(Choice {
                    track: t,
                    note: None,
                });
            }
        }
        let t = best_overall(tracks)?;
        return Ok(Choice {
            track: t,
            note: None,
        });
    }
    if let Some(t) = best(tracks, |code| code.eq_ignore_ascii_case(&requested)) {
        return Ok(Choice {
            track: t,
            note: None,
        });
    }
    let wanted_base = base_language(&requested).to_string();
    if let Some(t) = best(tracks, |code| {
        base_language(code).eq_ignore_ascii_case(&wanted_base)
    }) {
        return Ok(Choice {
            track: t,
            note: None,
        });
    }
    let t = best_overall(tracks)?;
    let note = format!(
        "requested language '{requested}' not available; using '{}' ({})",
        t.language_code,
        t.kind.as_str()
    );
    Ok(Choice {
        track: t,
        note: Some(note),
    })
}

/// The first manual track whose code matches, else the first auto-generated one.
fn best(tracks: &[CaptionTrack], pred: impl Fn(&str) -> bool) -> Option<&CaptionTrack> {
    let mut asr: Option<&CaptionTrack> = None;
    for t in tracks {
        if !pred(&t.language_code) {
            continue;
        }
        if t.kind == TrackKind::Manual {
            return Some(t);
        }
        if asr.is_none() {
            asr = Some(t);
        }
    }
    asr
}

fn best_overall(tracks: &[CaptionTrack]) -> Result<&CaptionTrack, YoutubeError> {
    best(tracks, |_| true)
        .or_else(|| tracks.first())
        .ok_or(YoutubeError::NoCaptions)
}

/// `en` for `en-US`; the whole code when there is no hyphen.
fn base_language(code: &str) -> &str {
    code.split('-').next().unwrap_or(code)
}

fn to_track(raw: RawTrack) -> Option<CaptionTrack> {
    let base_url = raw.base_url.filter(|u| is_youtube_https(u))?;
    let language_code = raw.language_code?.trim().to_string();
    if language_code.is_empty() {
        return None;
    }
    let kind = if raw.kind.as_deref() == Some("asr") {
        TrackKind::Asr
    } else {
        TrackKind::Manual
    };
    let name = raw.name.and_then(name_text);
    Some(CaptionTrack {
        base_url,
        language_code,
        kind,
        name,
    })
}

fn name_text(name: RawName) -> Option<String> {
    if let Some(s) = name.simple_text.filter(|s| !s.trim().is_empty()) {
        return Some(s);
    }
    let joined: String = name
        .runs
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| r.text)
        .collect();
    let trimmed = joined.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Only `https://` URLs whose host is `youtube.com` or a subdomain of it, without userinfo.
/// Caption URLs come from the player response; this keeps the fetch on YouTube's own hosts.
fn is_youtube_https(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    host == "youtube.com" || host.ends_with(".youtube.com")
}

#[cfg(test)]
mod tests {
    use super::*;

    const MULTI: &str = include_str!("../../tests/fixtures/youtube/player_multi_language.json");
    const BOT: &str = include_str!("../../tests/fixtures/youtube/player_bot_check.json");
    const PRIVATE: &str = include_str!("../../tests/fixtures/youtube/player_private.json");
    const UNAVAILABLE: &str = include_str!("../../tests/fixtures/youtube/player_unavailable.json");
    const AGE: &str = include_str!("../../tests/fixtures/youtube/player_age_restricted.json");
    const CONSENT: &str = include_str!("../../tests/fixtures/youtube/consent_page.html");
    const NO_CAPTIONS: &str = include_str!("../../tests/fixtures/youtube/player_no_captions.json");

    fn track(code: &str, kind: TrackKind, url: &str) -> CaptionTrack {
        CaptionTrack {
            base_url: url.to_string(),
            language_code: code.to_string(),
            kind,
            name: None,
        }
    }

    fn multi() -> PlayerTracks {
        match parse_player_response(MULTI) {
            Ok(p) => p,
            Err(e) => panic!("fixture must parse: {e}"),
        }
    }

    #[test]
    fn fixture_yields_tracks_and_drops_non_youtube_host() {
        let p = multi();
        let codes: Vec<&str> = p.tracks.iter().map(|t| t.language_code.as_str()).collect();
        assert_eq!(codes, ["fr", "en", "en", "pt-BR"]);
        assert_eq!(p.tracks[1].kind, TrackKind::Asr);
        assert_eq!(p.tracks[0].kind, TrackKind::Manual);
        assert_eq!(
            p.tracks[1].name.as_deref(),
            Some("English (auto-generated)")
        );
        assert_eq!(p.tracks[0].name.as_deref(), Some("French"));
    }

    #[test]
    fn default_index_resolves_to_its_url_before_filtering() {
        // defaultCaptionTrackIndex 2 names the manual English track in the unfiltered list.
        let p = multi();
        assert_eq!(
            p.default_base_url.as_deref(),
            Some("https://www.youtube.com/api/timedtext?v=SYNTH000001&lang=en")
        );
    }

    #[test]
    fn auto_uses_player_default_track() {
        let p = multi();
        let c = choose_track(&p.tracks, "auto", p.default_base_url.as_deref());
        let Ok(c) = c else { panic!("auto must choose") };
        assert_eq!(c.track.language_code, "en");
        assert_eq!(c.track.kind, TrackKind::Manual);
        assert!(c.note.is_none());
    }

    #[test]
    fn player_default_beats_english_preference() {
        let tracks = vec![
            track("en", TrackKind::Manual, "u-en"),
            track("fr", TrackKind::Manual, "u-fr"),
        ];
        let c = choose_track(&tracks, "auto", Some("u-fr"));
        assert_eq!(c.map(|c| c.track.base_url.clone()), Ok("u-fr".to_string()));
    }

    #[test]
    fn auto_without_default_prefers_english_then_order() {
        let tracks = vec![
            track("fr", TrackKind::Manual, "u-fr"),
            track("es", TrackKind::Manual, "u-es"),
            track("de", TrackKind::Asr, "u-de"),
        ];
        let c = choose_track(&tracks, "", None);
        assert_eq!(c.map(|c| c.track.base_url.clone()), Ok("u-es".to_string()));
    }

    #[test]
    fn auto_falls_back_to_manual_then_first_when_no_preferred_language() {
        let tracks = vec![
            track("xx", TrackKind::Asr, "u-xx"),
            track("yy", TrackKind::Manual, "u-yy"),
        ];
        let c = choose_track(&tracks, "auto", None);
        assert_eq!(c.map(|c| c.track.base_url.clone()), Ok("u-yy".to_string()));
        let only_asr = vec![track("xx", TrackKind::Asr, "u-xx")];
        let c = choose_track(&only_asr, "auto", None);
        assert_eq!(c.map(|c| c.track.base_url.clone()), Ok("u-xx".to_string()));
    }

    #[test]
    fn exact_match_prefers_manual_over_asr_of_same_language() {
        let p = multi();
        let c = choose_track(&p.tracks, "EN", None);
        let Ok(c) = c else { panic!("en must match") };
        assert_eq!(c.track.kind, TrackKind::Manual);
        assert!(c.note.is_none());
    }

    #[test]
    fn base_language_match_in_either_direction() {
        let p = multi();
        let pt = choose_track(&p.tracks, "pt", None);
        assert_eq!(
            pt.map(|c| c.track.language_code.clone()),
            Ok("pt-BR".to_string())
        );
        let en_us = choose_track(&p.tracks, "en-US", None);
        assert_eq!(en_us.map(|c| c.track.kind), Ok(TrackKind::Manual));
    }

    #[test]
    fn unmatched_language_falls_back_to_manual_with_note() {
        let p = multi();
        let c = choose_track(&p.tracks, "de", None);
        let Ok(c) = c else {
            panic!("fallback must choose a track")
        };
        assert_eq!(c.track.language_code, "fr");
        let note = c.note.unwrap_or_default();
        assert!(
            note.contains("'de'") && note.contains("'fr'") && note.contains("manual"),
            "{note}"
        );
    }

    #[test]
    fn no_tracks_is_no_captions() {
        assert_eq!(
            choose_track(&[], "auto", None),
            Err(YoutubeError::NoCaptions)
        );
        let p = parse_player_response(NO_CAPTIONS);
        assert_eq!(p.map(|p| p.tracks.len()), Ok(0));
    }

    #[test]
    fn playability_failures_are_classified() {
        assert_eq!(
            parse_player_response(BOT).err(),
            Some(YoutubeError::BotCheck)
        );
        assert_eq!(
            parse_player_response(PRIVATE).err(),
            Some(YoutubeError::Private)
        );
        assert!(matches!(
            parse_player_response(UNAVAILABLE).err(),
            Some(YoutubeError::Unavailable(_))
        ));
        assert_eq!(
            parse_player_response(AGE).err(),
            Some(YoutubeError::AgeRestricted)
        );
    }

    #[test]
    fn unknown_playability_status_is_unplayable_not_ok() {
        let json = r#"{"playabilityStatus":{"status":"CONTENT_CHECK_REQUIRED","reason":"Check"}}"#;
        assert!(matches!(
            parse_player_response(json).err(),
            Some(YoutubeError::Unplayable { .. })
        ));
    }

    #[test]
    fn consent_page_is_a_consent_wall() {
        assert_eq!(
            parse_player_response(CONSENT).err(),
            Some(YoutubeError::ConsentWall)
        );
    }

    #[test]
    fn malformed_json_is_parse_error_not_panic() {
        for body in ["", "{", "[1,2", "null", "{\"captions\": 5}", "\u{feff}{}"] {
            assert!(
                matches!(parse_player_response(body), Err(YoutubeError::Parse(_))),
                "{body:?} must be a parse error"
            );
        }
    }

    #[test]
    fn non_youtube_or_userinfo_urls_are_rejected() {
        assert!(is_youtube_https(
            "https://www.youtube.com/api/timedtext?x=1"
        ));
        assert!(is_youtube_https("https://youtube.com:443/x"));
        assert!(!is_youtube_https("http://www.youtube.com/x"));
        assert!(!is_youtube_https("https://evil.example/www.youtube.com"));
        assert!(!is_youtube_https("https://www.youtube.com@evil.example/x"));
        assert!(!is_youtube_https("https://notyoutube.com/x"));
    }

    #[test]
    fn innertube_body_matches_reference_shape() {
        let v = innertube_body("dQw4w9WgXcQ");
        assert_eq!(v["videoId"], "dQw4w9WgXcQ");
        assert_eq!(v["context"]["client"]["clientName"], "ANDROID");
        assert_eq!(v["context"]["client"]["androidSdkVersion"], 30);
    }
}
