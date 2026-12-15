//! YouTube transcripts: the Innertube player request the reference crate makes, the caption
//! track it names, and the caption body. Logic lives in the submodules; this file is the
//! network glue. Nothing here evaluates JavaScript, scrapes a watch page, or evades a bot check.
//!
//! The glue is written against the real `FetchBackend` and `transport` signatures but has not
//! been compiled in the sandbox, because webfold's pinned git dependencies are unavailable.

pub mod chunk;
pub mod error;
pub mod id;
pub mod timedtext;
pub mod tracks;

use crate::http_header::header_value;
use std::future::Future;
use std::pin::Pin;

use crate::fetch::{FetchBackend, FetchOptions, FetchResponse};
use chunk::join_text;
use error::YoutubeError;
use timedtext::{ParseOptions, Segment};
use tracks::{choose_track, innertube_body, parse_player_response, TrackKind};

/// The Innertube player endpoint the reference crate POSTs to.
pub const INNERTUBE_URL: &str = "https://www.youtube.com/youtubei/v1/player";

/// The `User-Agent` the reference crate sends on every YouTube request.
pub const USER_AGENT: &str = "com.google.android.youtube/20.10.38 (Linux; U; Android 11) gzip";

/// The one POST the transcript path makes. `FetchBackend` only issues GET requests, so the
/// player request goes through this seam.
pub trait PlayerPost: Send + Sync {
    fn post_json<'a>(
        &'a self,
        url: &'a str,
        user_agent: &'a str,
        body: Vec<u8>,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>>;
}

/// Fetches transcripts. `B` carries the caption GETs; the player POST goes through `player`.
pub struct YoutubeClient<B: FetchBackend> {
    backend: B,
    player: Box<dyn PlayerPost>,
}

/// A fetched transcript. `note` is set when the requested language was not available and
/// another track was used instead; it says which one.
#[derive(Debug, Clone, PartialEq)]
pub struct Transcript {
    pub video_id: String,
    pub language: String,
    pub kind: TrackKind,
    pub note: Option<String>,
    pub segments: Vec<Segment>,
    pub text: String,
}

impl<B: FetchBackend> YoutubeClient<B> {
    #[must_use]
    pub fn new(backend: B, player: Box<dyn PlayerPost>) -> Self {
        Self { backend, player }
    }

    /// Fetch and parse the transcript of `url`. `language` is a BCP-47 code or `auto`.
    ///
    /// # Errors
    /// The `YoutubeError` variant names the cause: an invalid URL, a private, age-restricted or
    /// unavailable video, a bot or consent wall, a rate limit, no caption tracks, an empty
    /// caption body, or a transport or parse failure.
    pub async fn transcript(&self, url: &str, language: &str) -> Result<Transcript, YoutubeError> {
        let id = id::extract_video_id(url)?;
        let body = serde_json::to_vec(&innertube_body(id.as_str()))
            .map_err(|e| YoutubeError::Parse(e.to_string()))?;
        let player = self
            .player
            .post_json(INNERTUBE_URL, USER_AGENT, body)
            .await
            .map_err(YoutubeError::Fetch)?;
        check_status(player.status)?;
        let player_body = String::from_utf8_lossy(&player.body);
        let listing = parse_player_response(&player_body)?;

        let choice = choose_track(
            &listing.tracks,
            language,
            listing.default_base_url.as_deref(),
        )?;
        let caption_url = choice.track.base_url.clone();
        let language_code = choice.track.language_code.clone();
        let kind = choice.track.kind;
        let note = choice.note;

        let opts = FetchOptions {
            user_agent: Some(USER_AGENT.to_string()),
            follow_redirects: true,
            max_redirects: 3,
            timeout_ms: 15_000,
            ..Default::default()
        };
        let captions = self
            .backend
            .fetch(&caption_url, &opts)
            .await
            .map_err(YoutubeError::Fetch)?;
        check_status(captions.status)?;
        let caption_body = String::from_utf8_lossy(&captions.body);
        timedtext::check_caption_body(&caption_body)?;
        let segments = timedtext::parse_captions(
            &caption_body,
            ParseOptions {
                drop_empty: true,
                drop_music: false,
            },
        )?;
        if segments.is_empty() {
            return Err(YoutubeError::EmptyCaptions);
        }
        let text = join_text(&segments);
        Ok(Transcript {
            video_id: id.as_str().to_string(),
            language: language_code,
            kind,
            note,
            segments,
            text,
        })
    }
}

fn check_status(status: u16) -> Result<(), YoutubeError> {
    match status {
        200..=299 => Ok(()),
        429 => Err(YoutubeError::RateLimited),
        _ => Err(YoutubeError::Http { status }),
    }
}

/// The player POST over webfold's native transport, with the same URL, JSON body and headers
/// as the reference crate. The destination check is `fetch::hop_guard::check_url`; the transport
/// dials on its own, so this path does not pin the address the way `NativeFetcher` does.
#[cfg(feature = "native")]
pub struct NativePlayerPost;

#[cfg(feature = "native")]
impl PlayerPost for NativePlayerPost {
    fn post_json<'a>(
        &'a self,
        url: &'a str,
        user_agent: &'a str,
        body: Vec<u8>,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            crate::fetch::hop_guard::check_url(url)?;
            let client = transport::http_client::Client::builder().build();
            let mut headers = transport::http_types::HeaderMap::new();
            headers.insert("User-Agent", header_value(user_agent));
            headers.insert("Content-Type", header_value("application/json"));
            let resp = client
                .post(url)
                .headers(&headers)
                .body(body)
                .send()
                .await
                .map_err(|e| format!("POST {url}: {e}"))?;
            let status = resp.status().as_u16();
            let resp_headers: Vec<(String, String)> = resp
                .headers()
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
                .collect();
            let bytes = resp.bytes().await.to_vec();
            Ok(FetchResponse {
                status,
                headers: resp_headers,
                body: bytes,
            })
        })
    }
}
