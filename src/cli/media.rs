//! CLI surface for the media acquisition face: `webfold media …`.
//!
//! Flag vocabulary is giil's, deliberately — a script written against giil's
//! `--json` / `--all` / `--print-url` should work here unchanged. What differs
//! is that the flags are parsed here rather than in a bash preamble, so a typo
//! is a usage error at exit 2 instead of a silently ignored argument.

use webfold::media::platform::{detect_platform, detect_video_platform, video_platforms};
use webfold::media::video::{is_acceptable_binary, FormatSelector};
use webfold::media::MediaError;

const USAGE: &str = "\
webfold media — acquire images from cloud share links, and video from yt-dlp sites.

  media platforms                       list supported share + video platforms
  media pull <url> [--output DIR] [--json | --base64 | --print-url]
                     [--timeout N] [--all] [--output DIR]
      Resolve a public share link (iCloud, Dropbox, Google Photos, Google Drive)
      to the underlying asset and save it.

  media formats <url> [--json] [--timeout N]
      Probe a video URL and list selectable formats with resolution and size.

  media fetch <url> [--format N|best|audio|max-h=N] [--output DIR] [--timeout N]
      Download a selected video format.

Output modes for `pull`:
  (default)     absolute path to the saved file on stdout
  --json        the full metadata payload
  --base64      base64 of the bytes on stdout, nothing written to disk
  --print-url   the resolved CDN URL, nothing downloaded

Exit codes: 0 ok · 1 capture failed · 2 usage · 10 network · 11 auth required
            12 not found · 13 unsupported type · 14 rate limited · 20 internal";

/// Parse `--flag value` and `--flag=value`, returning the value and advancing.
fn take_value(args: &[String], i: &mut usize, flag: &str) -> Option<String> {
    let a = &args[*i];
    if a == flag {
        let v = args.get(*i + 1).cloned()?;
        *i += 2;
        Some(v)
    } else if let Some(v) = a.strip_prefix(&format!("{flag}=")) {
        *i += 1;
        Some(v.to_string())
    } else {
        None
    }
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

/// Flags that consume the following argument as their value.
const VALUE_FLAGS: &[&str] = &["--output", "--format", "--timeout"];

/// The first positional argument after the subcommand, skipping flags.
///
/// Scanning rather than indexing: `media pull --json <url>` puts the URL at
/// index 4, and `args.get(3)` would silently yield `--json`.
fn positional(args: &[String]) -> Option<String> {
    let mut i = 3;
    while i < args.len() {
        let a = &args[i];
        if a.starts_with("--") {
            i += if a.contains('=') || !VALUE_FLAGS.contains(&a.as_str()) { 1 } else { 2 };
            continue;
        }
        if a.starts_with('-') && a.len() > 1 {
            i += 1;
            continue;
        }
        return Some(a.clone());
    }
    None
}

fn parse_u64(args: &[String], flag: &str, default: u64) -> u64 {
    let mut i = 0;
    match take_value(args, &mut i, flag) {
        Some(v) => v.parse().unwrap_or(default),
        None => default,
    }
}

/// Entry point. Returns the process exit code rather than exiting, so the
/// taxonomy can be tested.
pub async fn run(args: &[String]) -> i32 {
    let sub = args.get(2).map(String::as_str).unwrap_or("platforms");
    match sub {
        "platforms" => {
            platforms_cmd();
            0
        }
        "pull" => pull_cmd(args).await,
        "formats" => formats_cmd(args).await,
        "fetch" => fetch_cmd(args).await,
        other => {
            eprintln!("unknown media subcommand: {other}\n\n{USAGE}");
            2
        }
    }
}

fn platforms_cmd() {
    println!("share platforms (image acquisition):");
    for (key, label, url) in [
        ("icloud", "iCloud Photos", "https://share.icloud.com/photos/…"),
        ("dropbox", "Dropbox", "https://dropbox.com/s/… , /scl/fi/… , /sh/…"),
        ("gphotos", "Google Photos", "https://photos.app.goo.gl/… , photos.google.com/share/…"),
        ("gdrive", "Google Drive", "https://drive.google.com/file/d/… , /open?id=…"),
    ] {
        println!("  ✓ {label:<16} {url}   [{key}]");
    }
    println!("\nrecognised but not yet implemented:");
    for (key, label, url) in [
        ("onedrive", "OneDrive", "https://1drv.ms/…"),
        ("imgur", "Imgur", "https://imgur.com/…"),
        ("flickr", "Flickr", "https://www.flickr.com/photos/…"),
    ] {
        println!("  · {label:<16} {url}   [{key}]");
    }
    println!("\nvideo platforms (via yt-dlp):");
    for (key, label) in video_platforms() {
        println!("  ✓ {label:<16} [{key}]");
    }
    println!("  ✓ {:<16} any host yt-dlp can extract", "generic");
}

/// Report an error in the requested shape and return its exit code.
fn report(err: &MediaError, platform: &str, as_json: bool) -> i32 {
    if as_json {
        println!("{}", serde_json::to_string_pretty(&err.to_json(platform)).unwrap_or_default());
    } else {
        eprintln!("error [{}] {}", err.code(), err.detail());
        eprintln!("hint:  {}", err.remediation());
    }
    err.exit_code()
}

async fn pull_cmd(args: &[String]) -> i32 {
    let Some(url) = positional(args) else {
        eprintln!("usage: webfold media pull <url> [--output DIR] [--json|--base64|--print-url]\n\n{USAGE}");
        return 2;
    };
    let platform = detect_platform(&url);
    let as_json = has_flag(args, "--json");
    let as_base64 = has_flag(args, "--base64");
    let print_url = has_flag(args, "--print-url");
    if [as_json, as_base64, print_url].iter().filter(|b| **b).count() > 1 {
        eprintln!("--json, --base64 and --print-url are mutually exclusive");
        return 2;
    }
    let timeout = parse_u64(args, "--timeout", webfold::media::DEFAULT_TIMEOUT_SECS);
    let out_dir = {
        let mut i = 0;
        take_value(args, &mut i, "--output").unwrap_or_else(|| ".".to_string())
    };

    let resolution = match webfold::media::share::resolve_share(&url, timeout).await {
        Ok(r) => r,
        Err(e) => return report(&e, platform.key(), as_json),
    };

    if print_url {
        if as_json {
            println!(
                "{}",
                serde_json::json!({"ok": true, "schema_version": "1",
                    "platform": platform.key(), "sourceUrl": resolution.asset_url,
                    "method": resolution.method})
            );
        } else {
            println!("{}", resolution.asset_url);
        }
        return 0;
    }

    // The poster-frame guard lives inside `download_asset`, which refuses to
    // hand back anything that is not an image.
    let got = match webfold::media::share::download_asset(&resolution, timeout).await {
        Ok(a) => a,
        Err(e) => return report(&e, platform.key(), as_json),
    };
    let asset = &got.asset;

    if as_base64 {
        println!("{}", webfold::media::base64_encode(&got.bytes));
        return 0;
    }

    let stamp = asset.datetime.as_deref().map(sanitize_stamp).unwrap_or_else(|| "download".into());
    let name = asset.file_name(platform.key(), &stamp);
    let path = std::path::Path::new(&out_dir).join(name);
    if let Err(e) = std::fs::write(&path, &got.bytes) {
        return report(
            &MediaError::Internal { detail: format!("could not write {}: {e}", path.display()) },
            platform.key(),
            as_json,
        );
    }

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "ok": true, "schema_version": "1",
                "platform": platform.key(),
                "path": path.to_string_lossy(),
                "datetime": asset.datetime,
                "sourceUrl": asset.source_url,
                "method": asset.method,
                "size": asset.size,
                "content_type": asset.content_type,
                "width": asset.width,
                "height": asset.height,
            }))
            .unwrap_or_default()
        );
    } else {
        println!("{}", path.to_string_lossy());
    }
    0
}

/// Turn an ISO timestamp into giil's compact `YYYYmmdd_HHMMSS` filename form.
fn sanitize_stamp(iso: &str) -> String {
    iso.chars()
        .filter(|c| c.is_ascii_digit() || *c == 'T')
        .collect::<String>()
        .replace('T', "_")
        .trim_matches('_')
        .to_string()
}

async fn resolve_ytdlp(allow_download: bool) -> Result<String, MediaError> {
    match webfold::media::video::resolve_binary(allow_download).await? {
        Some(src) => {
            let p = src.path().to_string();
            if !is_acceptable_binary(&p) && std::path::Path::new(&p).exists() {
                return Err(MediaError::Usage {
                    detail: format!("{p} is not a yt-dlp binary"),
                });
            }
            Ok(p)
        }
        None => Err(MediaError::Usage {
            detail: "yt-dlp is not installed and could not be fetched automatically".into(),
        }),
    }
}

async fn formats_cmd(args: &[String]) -> i32 {
    let Some(url) = positional(args) else {
        eprintln!("usage: webfold media formats <url> [--json]\n\n{USAGE}");
        return 2;
    };
    let as_json = has_flag(args, "--json");
    let platform = detect_video_platform(&url);
    let binary = match resolve_ytdlp(true).await {
        Ok(b) => b,
        Err(e) => return report(&e, platform.key(), as_json),
    };
    let timeout = parse_u64(args, "--timeout", webfold::media::DEFAULT_TIMEOUT_SECS);
    let info = match webfold::media::video::probe(&binary, &url, timeout).await {
        Ok(i) => i,
        Err(e) => return report(&e, platform.key(), as_json),
    };

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "platform": info.platform.key(),
                "title": info.title,
                "uploader": info.uploader,
                "duration": info.duration,
                "duration_display": info.duration_display,
                "is_live": info.is_live,
                "formats": info.formats,
            }))
            .unwrap_or_default()
        );
        return 0;
    }
    println!("{}\n", info.title.as_deref().unwrap_or("(untitled)"));
    println!("{:<5} {:<12} {:<16} {:<10} {}", "#", "id", "resolution", "size", "kind");
    for f in &info.formats {
        println!(
            "{:<5} {:<12} {:<16} {:<10} {}",
            f.index,
            f.id,
            f.label(),
            f.size_display(),
            if f.has_audio && f.has_video {
                "video+audio"
            } else if f.has_video {
                "video"
            } else {
                "audio"
            }
        );
    }
    println!("\nduration {} · fetch with: webfold media fetch <url> --format <#|best|audio>", info.duration_display);
    0
}

async fn fetch_cmd(args: &[String]) -> i32 {
    let Some(url) = positional(args) else {
        eprintln!("usage: webfold media fetch <url> [--format N|best|audio|max-h=N] [--output DIR]\n\n{USAGE}");
        return 2;
    };
    let platform = detect_video_platform(&url);
    let as_json = has_flag(args, "--json");
    let selector = {
        let mut i = 0;
        match take_value(args, &mut i, "--format") {
            None => FormatSelector::Best,
            Some(v) if v == "best" => FormatSelector::Best,
            Some(v) if v == "audio" || v == "mp3" => FormatSelector::AudioOnly,
            Some(v) if v == "max" => FormatSelector::Best,
            Some(v) if v.starts_with("max-h=") => {
                let h = v.trim_start_matches("max-h=").to_string();
                match h.parse::<u32>() {
                    Ok(h) => FormatSelector::MaxHeight(h),
                    Err(_) => {
                        eprintln!("--format max-h=N needs a number, got {h}");
                        return 2;
                    }
                }
            }
            Some(v) => match v.parse::<usize>() {
                Ok(n) => FormatSelector::Index(n),
                Err(_) => {
                    eprintln!("--format needs N, best, audio or max-h=N — got {v}");
                    return 2;
                }
            },
        }
    };
    let out_dir = {
        let mut i = 0;
        take_value(args, &mut i, "--output").unwrap_or_else(|| ".".to_string())
    };
    let binary = match resolve_ytdlp(true).await {
        Ok(b) => b,
        Err(e) => return report(&e, platform.key(), as_json),
    };
    let timeout = parse_u64(args, "--timeout", webfold::media::DEFAULT_TIMEOUT_SECS);
    match webfold::media::video::download(&binary, &url, &selector, std::path::Path::new(&out_dir), timeout).await {
        Ok(path) => {
            let shown = path.to_string_lossy().to_string();
            if as_json {
                println!("{}", serde_json::json!({"ok": true, "platform": platform.key(), "output": shown}));
            } else {
                println!("{shown}");
            }
            0
        }
        Err(e) => report(&e, platform.key(), as_json),
    }
}
