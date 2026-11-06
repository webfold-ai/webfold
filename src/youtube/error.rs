//! Errors for the YouTube transcript path. Each variant names one cause, so a caller never
//! receives an empty transcript where the video had none.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YoutubeError {
    /// The input is not a recognised YouTube watch, short, live, embed or youtu.be URL.
    InvalidUrl,
    /// A video id candidate is not exactly 11 characters of `[A-Za-z0-9_-]`.
    InvalidVideoId,
    /// The player response reports the video as private.
    Private,
    /// The player response reports the video as age-restricted.
    AgeRestricted,
    /// The player response reports the video as removed or unavailable; carries the reason.
    Unavailable(String),
    /// Sign-in is required (members-only and similar); carries the reason.
    LoginRequired(String),
    /// The service asked the client to prove it is not a bot.
    BotCheck,
    /// A consent interstitial was returned instead of the requested data.
    ConsentWall,
    /// The service rate-limited the request (HTTP 429).
    RateLimited,
    /// The player response reports a playability status not covered above.
    Unplayable { status: String, reason: String },
    /// The video has no caption tracks.
    NoCaptions,
    /// Caption tracks exist but the selected caption body was empty.
    EmptyCaptions,
    /// The player response or caption body could not be parsed; carries a description.
    Parse(String),
    /// The HTTP layer returned a non-success status.
    Http { status: u16 },
    /// The transport failed before a response; carries the transport's message.
    Fetch(String),
}

impl fmt::Display for YoutubeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            YoutubeError::InvalidUrl => write!(f, "not a supported YouTube video URL"),
            YoutubeError::InvalidVideoId => {
                write!(
                    f,
                    "invalid video id: expected 11 characters of [A-Za-z0-9_-]"
                )
            }
            YoutubeError::Private => write!(f, "video is private"),
            YoutubeError::AgeRestricted => write!(f, "video is age-restricted"),
            YoutubeError::Unavailable(reason) => write!(f, "video is unavailable: {reason}"),
            YoutubeError::LoginRequired(reason) => write!(f, "sign-in required: {reason}"),
            YoutubeError::BotCheck => {
                write!(f, "YouTube asked for a bot check; no transcript fetched")
            }
            YoutubeError::ConsentWall => {
                write!(f, "YouTube returned a consent page; no transcript fetched")
            }
            YoutubeError::RateLimited => write!(f, "YouTube rate-limited the request (HTTP 429)"),
            YoutubeError::Unplayable { status, reason } => {
                write!(f, "video not playable ({status}): {reason}")
            }
            YoutubeError::NoCaptions => write!(f, "this video has no caption tracks"),
            YoutubeError::EmptyCaptions => write!(f, "the caption track returned no content"),
            YoutubeError::Parse(detail) => write!(f, "parse error: {detail}"),
            YoutubeError::Http { status } => write!(f, "HTTP status {status}"),
            YoutubeError::Fetch(detail) => write!(f, "fetch failed: {detail}"),
        }
    }
}

impl std::error::Error for YoutubeError {}
