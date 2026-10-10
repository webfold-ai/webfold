//! Video format enumeration and download, via the yt-dlp binary.
//!
//! Ported from yoinks. What that project actually does is worth being precise
//! about, because "port yoinks to Rust" sounds like porting a downloader and is
//! not: of its 1,943 lines, 1,227 are an Ink/React terminal UI and the whole
//! engine is 340 lines that resolve a yt-dlp binary and `spawn` it. The
//! extraction surface is yt-dlp itself — ~1,800 site extractors, signed-cipher
//! player-JS evaluation, n-parameter derivation — which is re-broken weekly by
//! the sites it targets and has no smaller correct answer.
//!
//! So this module takes the same shape yoinks does, and the parts that *are*
//! portable are reproduced faithfully:
//!
//! - the binary-resolution ladder (system → cached → download from releases)
//! - the `-J` probe and the format table built from it
//! - selection by index, by format id, by height, or audio-only
//!
//! Everything degrades rather than fails when yt-dlp is absent: [`resolve_binary`]
//! returns `None` and the caller reports a dependency error with a remediation,
//! instead of the whole media surface being unavailable.

use serde::{Deserialize, Serialize};

use crate::fetch::{FetchBackend, FetchOptions};

use super::format::{format_bytes, format_duration};
use super::platform::{detect_video_platform, VideoPlatform};
use super::MediaError;

/// Where a resolved yt-dlp binary lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BinarySource {
    /// Found on `PATH`.
    System(String),
    /// A previously downloaded copy under the user's cache dir.
    Cached(String),
    /// Fetched from the yt-dlp GitHub releases during this call.
    Downloaded(String),
}

impl BinarySource {
    pub fn path(&self) -> &str {
        match self {
            BinarySource::System(p) | BinarySource::Cached(p) | BinarySource::Downloaded(p) => p,
        }
    }
}

/// The release asset name for this platform and architecture.
///
/// Names are yt-dlp's own; an unknown triple returns `None` rather than
/// guessing, because a wrong guess downloads a binary that cannot run.
pub fn release_asset_name(target_os: &str, target_arch: &str) -> Option<&'static str> {
    Some(match (target_os, target_arch) {
        ("linux", "x86_64") => "yt-dlp_linux",
        ("linux", "aarch64") => "yt-dlp_linux_aarch64",
        ("macos", "x86_64") => "yt-dlp_macos",
        ("macos", "aarch64") => "yt-dlp_macos",
        ("windows", "x86_64") => "yt-dlp.exe",
        ("windows", "aarch64") => "yt-dlp.exe",
        _ => return None,
    })
}

/// Candidate binary names on `PATH`, in the order they are tried.
///
/// yt-dlp is packaged under several names depending on the distro; `youtube-dl`
/// is last because it is a *different, much older program* with a different flag
/// set, and accepting it would silently degrade the format table.
const PATH_CANDIDATES: &[&str] = &["yt-dlp"];

/// True when the given name is an acceptable yt-dlp binary.
pub fn is_acceptable_binary(name: &str) -> bool {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    matches!(base, "yt-dlp" | "yt-dlp.exe" | "yt_dlp")
}

/// The cache directory for the downloaded binary, honouring `$XDG_CACHE_HOME`.
pub fn cache_dir() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("XDG_CACHE_HOME") {
        if !dir.is_empty() {
            return std::path::PathBuf::from(dir).join("webfold").join("yt-dlp");
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    std::path::PathBuf::from(home)
        .join(".cache")
        .join("webfold")
        .join("yt-dlp")
}

/// The download URL for a release asset.
pub fn release_url(asset: &str) -> String {
    format!("https://github.com/yt-dlp/yt-dlp/releases/latest/download/{asset}")
}

/// Walk the resolution ladder: system, then cache, then download.
///
/// Returns the resolved source. `allow_download: false` stops after the cache,
/// which is what a caller wants when it is about to run a probe and should not
/// spend the user's bandwidth without saying so.
pub async fn resolve_binary(allow_download: bool) -> Result<Option<BinarySource>, MediaError> {
    // 1. Already on PATH.
    for candidate in PATH_CANDIDATES {
        if which(candidate).is_some() {
            return Ok(Some(BinarySource::System(candidate.to_string())));
        }
    }

    // 2. A copy we downloaded previously.
    let cached = cache_dir().join(if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" });
    if cached.is_file() {
        return Ok(Some(BinarySource::Cached(cached.to_string_lossy().into_owned())));
    }

    if !allow_download {
        return Ok(None);
    }

    // 3. Fetch the standalone binary.
    let os = std::env::consts::OS;
    let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
    let asset = release_asset_name(os, arch).ok_or_else(|| {
        MediaError::Usage {
            detail: format!("no yt-dlp release binary for {os}/{arch}; install yt-dlp manually"),
        }
    })?;
    // Fetched through webfold's own fetch face, not a raw client, so the SSRF
    // destination policy and the per-domain rate limiter both apply.
    let fetcher = crate::fetch::native::NativeFetcher::new();
    let opts = FetchOptions {
        timeout_ms: 120_000,
        ..FetchOptions::default()
    };
    let res = fetcher
        .fetch(&release_url(asset), &opts)
        .await
        .map_err(|e| MediaError::Network { detail: format!("could not fetch yt-dlp: {e}") })?;
    if res.status != 200 {
        return Err(MediaError::Network {
            detail: format!(
                "yt-dlp release fetch returned HTTP {} for {asset}",
                res.status
            ),
        });
    }
    let bytes = res.body;
    if let Some(parent) = cached.parent() {
        std::fs::create_dir_all(parent).map_err(|e| MediaError::Internal {
            detail: format!("could not create {}: {e}", parent.display()),
        })?;
    }
    std::fs::write(&cached, bytes).map_err(|e| MediaError::Internal {
        detail: format!("could not write {}: {e}", cached.display()),
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&cached, std::fs::Permissions::from_mode(0o755));
    }
    Ok(Some(BinarySource::Downloaded(cached.to_string_lossy().into_owned())))
}

/// Locate an executable on `PATH`.
fn which(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// The subset of yt-dlp's `-J` output this module reads.
///
/// Every field is optional and defaulted: yt-dlp's schema is not versioned, it
/// grows fields between releases, and a missing field must degrade the table
/// rather than fail the probe.
#[derive(Clone, Debug, Default, Deserialize)]
struct ProbeJson {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    uploader: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    extractor: Option<String>,
    #[serde(default)]
    is_live: Option<bool>,
    #[serde(default)]
    formats: Vec<FormatJson>,
    /// yt-dlp emits `requested_formats` for a merged A+V stream.
    #[serde(default)]
    requested_formats: Vec<FormatJson>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct FormatJson {
    #[serde(default)]
    format_id: Option<String>,
    #[serde(default)]
    ext: Option<String>,
    #[serde(default)]
    height: Option<f64>,
    #[serde(default)]
    width: Option<f64>,
    #[serde(default)]
    fps: Option<f64>,
    #[serde(default)]
    vcodec: Option<String>,
    #[serde(default)]
    acodec: Option<String>,
    #[serde(default)]
    tbr: Option<f64>,
    #[serde(default)]
    filesize: Option<f64>,
    /// yt-dlp computes this when the exact size is unknown.
    #[serde(default)]
    filesize_approx: Option<f64>,
    #[serde(default)]
    abr: Option<f64>,
    #[serde(default)]
    protocol: Option<String>,
}

/// One selectable stream.
#[derive(Clone, Debug, Serialize)]
pub struct Format {
    pub index: usize,
    pub id: String,
    pub ext: String,
    pub resolution: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub has_video: bool,
    pub has_audio: bool,
    /// Audio bitrate in kbps, for audio-only entries.
    pub abr: Option<f64>,
    /// Best available size estimate, exact or approximate.
    pub filesize: Option<u64>,
    /// True when [`Format::filesize`] came from `filesize_approx`.
    pub approximate: bool,
}

impl Format {
    /// `1080p60` / `audio only (m4a) · 128kbps` — the column a picker shows.
    pub fn label(&self) -> String {
        if !self.has_video {
            let bitrate = self
                .abr
                .map(|a| format!(" · {}kbps", a.round() as u64))
                .unwrap_or_default();
            return format!("audio only ({}){bitrate}", self.ext);
        }
        match (self.height, self.fps) {
            (Some(h), Some(f)) if f > 30.0 => format!("{h}p{}", f.round() as u64),
            (Some(h), _) => format!("{h}p"),
            _ => self.ext.clone(),
        }
    }

    /// Size rendered for display; empty when the origin gave no estimate.
    pub fn size_display(&self) -> String {
        self.filesize
            .map(|b| {
                let s = format_bytes(b as f64);
                if self.approximate && !s.is_empty() {
                    format!("~{s}")
                } else {
                    s
                }
            })
            .unwrap_or_default()
    }
}

/// What a probe found.
#[derive(Clone, Debug, Serialize)]
pub struct MediaInfo {
    pub platform: VideoPlatform,
    pub title: Option<String>,
    pub uploader: Option<String>,
    pub duration: Option<f64>,
    pub duration_display: String,
    pub is_live: bool,
    pub formats: Vec<Format>,
}

/// Probe a URL with `yt-dlp -J` and build the format table.
///
/// `--no-playlist` because a single URL that expands to fifty entries is not
/// what the caller asked for, and `--no-warnings` because yt-dlp's warnings go
/// to stderr and would otherwise contaminate a captured pipe.
pub async fn probe(binary: &str, url: &str, timeout_secs: u64) -> Result<MediaInfo, MediaError> {
    let output = run_ytdlp(
        binary,
        &["-J", "--no-playlist", "--no-warnings", url],
        timeout_secs,
    )
    .await?;

    let parsed: ProbeJson = serde_json::from_slice(&output).map_err(|e| MediaError::CaptureFailure {
        detail: format!("could not parse yt-dlp probe output: {e}"),
    })?;

    // A merged A+V entry appears in `formats` already combined; `requested_formats`
    // names its two halves. Nothing to do, but the field must be accepted.
    let _ = &parsed.requested_formats;

    let formats: Vec<Format> = parsed
        .formats
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            // Skip storyboard/metadata pseudo-formats — they are not selectable
            // output and their presence in a picker is just noise.
            let ext = f.ext.as_deref().unwrap_or("");
            !(f.protocol.as_deref() == Some("mhtml") || ext == "mhtml")
        })
        .map(|(i, f)| build_format(i, f))
        .collect();

    Ok(MediaInfo {
        platform: detect_video_platform(url),
        title: parsed.title,
        uploader: parsed.uploader,
        duration: parsed.duration,
        duration_display: format_duration(parsed.duration.unwrap_or(0.0)),
        is_live: parsed.is_live.unwrap_or(false),
        formats,
    })
}

fn build_format(index: usize, f: &FormatJson) -> Format {
    let vcodec = f.vcodec.as_deref().unwrap_or("none");
    let acodec = f.acodec.as_deref().unwrap_or("none");
    let has_video = vcodec != "none";
    let has_audio = acodec != "none";
    let (filesize, approximate) = match (f.filesize, f.filesize_approx) {
        (Some(v), _) => (Some(v as u64), false),
        (None, Some(v)) => (Some(v as u64), true),
        (None, None) => (None, false),
    };
    Format {
        index,
        id: f.format_id.clone().unwrap_or_else(|| index.to_string()),
        ext: f.ext.clone().unwrap_or_default(),
        resolution: match (f.width, f.height) {
            (Some(w), Some(h)) => Some(format!("{w}x{h}")),
            _ => None,
        },
        width: f.width.map(|v| v as u32),
        height: f.height.map(|v| v as u32),
        fps: f.fps,
        has_video,
        has_audio,
        abr: f.abr,
        filesize,
        approximate,
    }
}

/// How the caller asked for a format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatSelector {
    /// The n-th entry in the table.
    Index(usize),
    /// An exact yt-dlp format id.
    Id(String),
    /// The best stream at or below this height.
    MaxHeight(u32),
    /// Audio only, the usual MP3 case.
    AudioOnly,
    /// yt-dlp's own "best available" choice.
    Best,
}

/// Resolve a selector against a probed format table.
///
/// Returns the index into the table. `AudioOnly` prefers the highest-bitrate
/// audio-only stream, which is the one a user picking "mp3" means.
pub fn select(formats: &[Format], selector: &FormatSelector) -> Option<usize> {
    match selector {
        FormatSelector::Index(i) => formats.get(*i).map(|_| *i),
        FormatSelector::Id(id) => formats.iter().position(|f| &f.id == id),
        FormatSelector::MaxHeight(max) => formats
            .iter()
            .enumerate()
            .filter(|(_, f)| f.has_video && f.height.map(|h| h <= *max).unwrap_or(false))
            // Prefer the taller stream, then the higher bitrate.
            .max_by(|(_, a), (_, b)| {
                let ha = a.height.unwrap_or(0) as i64;
                let hb = b.height.unwrap_or(0) as i64;
                ha.cmp(&hb).then(a.fps.unwrap_or(0.0).total_cmp(&b.fps.unwrap_or(0.0)))
            })
            .map(|(i, _)| i),
        FormatSelector::AudioOnly => formats
            .iter()
            .enumerate()
            .filter(|(_, f)| !f.has_video && f.has_audio)
            .max_by(|(_, a), (_, b)| abr_of(a).total_cmp(&abr_of(b)))
            .map(|(i, _)| i),
        FormatSelector::Best => formats
            .iter()
            .enumerate()
            .filter(|(_, f)| f.has_video && f.has_audio)
            .max_by(|(_, a), (_, b)| {
                a.height
                    .unwrap_or(0)
                    .cmp(&b.height.unwrap_or(0))
                    .then(a.fps.unwrap_or(0.0).total_cmp(&b.fps.unwrap_or(0.0)))
            })
            .map(|(i, _)| i)
            .or_else(|| formats.iter().position(|f| f.has_video)),
    }
}

fn abr_of(f: &Format) -> f64 {
    f.abr.unwrap_or(0.0)
}

/// Download a selected format.
pub async fn download(
    binary: &str,
    url: &str,
    selector: &FormatSelector,
    out_dir: &std::path::Path,
    timeout_secs: u64,
) -> Result<std::path::PathBuf, MediaError> {
    std::fs::create_dir_all(out_dir).map_err(|e| MediaError::Internal {
        detail: format!("could not create {}: {e}", out_dir.display()),
    })?;
    let selector_arg = match selector {
        FormatSelector::Index(i) => format!("{i}"),
        FormatSelector::Id(id) => format!("{id}"),
        FormatSelector::MaxHeight(h) => format!("bestvideo[height<={h}]+bestaudio/best[height<={h}]"),
        FormatSelector::AudioOnly => "bestaudio".to_string(),
        FormatSelector::Best => "best".to_string(),
    };
    let out_tmpl = out_dir.join("%(title).80s.%(ext)s");
    run_ytdlp(
        binary,
        &[
            "--no-playlist",
            "--no-warnings",
            "-f",
            &selector_arg,
            "-o",
            &out_tmpl.to_string_lossy(),
            url,
        ],
        timeout_secs,
    )
    .await?;
    Ok(out_tmpl)
}

/// Run yt-dlp and return stdout.
///
/// Uses `std::process` on a blocking thread rather than `tokio::process`: the
/// tokio `process` feature is not enabled for this crate, and turning it on
/// would pull signal-handling machinery into every target — including the
/// non-native one — for a face that only exists under `native` anyway.
///
/// stdout and stderr go to temporary files rather than pipes. A `-J` probe can
/// emit well over a pipe buffer's 64 KB, and a child that blocks writing to a
/// full pipe while we block waiting for it to exit is a deadlock that a timeout
/// cannot rescue. Files also make kill-on-timeout clean: the child is actually
/// killed, rather than abandoned with the join handle dropped.
///
/// A non-zero exit is mapped back onto the media taxonomy where the message is
/// recognisable, because "yt-dlp exited with code 1" is not something a caller
/// can act on and "this link is private" is.
async fn run_ytdlp(binary: &str, args: &[&str], timeout_secs: u64) -> Result<Vec<u8>, MediaError> {
    let binary_owned = binary.to_string();
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let timeout = std::time::Duration::from_secs(timeout_secs);

    let joined = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, MediaError> {
        let dir = std::env::temp_dir().join(format!("webfold-ytdlp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| MediaError::Internal {
            detail: format!("could not create {}: {e}", dir.display()),
        })?;
        let out_path = dir.join("stdout");
        let err_path = dir.join("stderr");
        let open = |p: &std::path::Path| -> std::io::Result<std::fs::File> { std::fs::File::create(p) };
        let out_file = open(&out_path).map_err(|e| MediaError::Internal { detail: e.to_string() })?;
        let err_file = open(&err_path).map_err(|e| MediaError::Internal { detail: e.to_string() })?;

        let mut child = std::process::Command::new(&binary_owned)
            .args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::from(out_file))
            .stderr(std::process::Stdio::from(err_file))
            .spawn()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    MediaError::Usage {
                        detail: format!("yt-dlp binary not found at {binary_owned}"),
                    }
                } else {
                    MediaError::Internal {
                        detail: format!("could not run yt-dlp: {e}"),
                    }
                }
            })?;

        let deadline = std::time::Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {}
                Err(e) => {
                    return Err(MediaError::Internal {
                        detail: format!("could not wait for yt-dlp: {e}"),
                    })
                }
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_dir_all(&dir);
                return Err(MediaError::Network {
                    detail: format!("yt-dlp timed out after {timeout_secs}s"),
                });
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };

        let stdout = std::fs::read(&out_path).unwrap_or_default();
        let stderr = std::fs::read(&err_path).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);

        if !status.map(|s| s.success()).unwrap_or(false) {
            return Err(classify_ytdlp_error(&String::from_utf8_lossy(&stderr), status.and_then(|s| s.code())));
        }
        Ok(stdout)
    })
    .await;

    match joined {
        Ok(r) => r,
        Err(e) => Err(MediaError::Internal {
            detail: format!("yt-dlp task failed: {e}"),
        }),
    }
}

/// Map a yt-dlp stderr message onto the shared taxonomy.
fn classify_ytdlp_error(stderr: &str, code: Option<i32>) -> MediaError {
    let s = stderr.to_ascii_lowercase();
    let detail = stderr.trim().lines().last().unwrap_or("yt-dlp failed").to_string();
    let _ = code;
    if s.contains("private") || s.contains("sign in") || s.contains("login required")
        || s.contains("members-only") || s.contains("account")
    {
        MediaError::AuthRequired { detail }
    } else if s.contains("unavailable") || s.contains("removed") || s.contains("404")
        || s.contains("does not exist") || s.contains("no video formats")
    {
        MediaError::NotFound { detail }
    } else if s.contains("unsupported url") {
        MediaError::Usage { detail }
    } else if s.contains("timed out") || s.contains("connection") || s.contains("unable to download")
        || s.contains("getaddrinfo") || s.contains("temporary failure")
    {
        MediaError::Network { detail }
    } else if s.contains("429") || s.contains("rate limit") || s.contains("too many requests") {
        MediaError::RateLimited { detail }
    } else {
        MediaError::CaptureFailure { detail }
    }
}
