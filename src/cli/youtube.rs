use crate::{arg_usize, arg_val};
use webfold::youtube::chunk::{chunk_by_time, clock, to_srt, to_vtt};
use webfold::youtube::{NativePlayerPost, Transcript, YoutubeClient};

/// `webfold youtube transcript <url> [--lang auto|CODE] [--format text|srt|vtt|json]
/// [--chunk-secs N]`. The note about a language fallback goes to stderr, so stdout stays the
/// transcript alone.
pub(crate) fn youtube_cmd(args: &[String]) {
    match args.get(2).map(String::as_str) {
        Some("transcript") => transcript_cmd(args),
        _ => usage(),
    }
}

fn usage() -> ! {
    eprintln!(
        "webfold youtube transcript <url> [--lang auto|CODE] [--format text|srt|vtt|json] [--chunk-secs N]"
    );
    std::process::exit(2)
}

fn transcript_cmd(args: &[String]) {
    let Some(url) = args.get(3) else { usage() };
    let lang = arg_val(args, "--lang").unwrap_or_else(|| "auto".into());
    let format = arg_val(args, "--format").unwrap_or_else(|| "text".into());
    if !matches!(format.as_str(), "text" | "srt" | "vtt" | "json") {
        eprintln!("unknown --format {format:?}; expected text, srt, vtt or json");
        std::process::exit(2);
    }
    let chunk_secs = arg_usize(args, "--chunk-secs");
    if chunk_secs == Some(0) {
        eprintln!("--chunk-secs must be at least 1");
        std::process::exit(2);
    }
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("tokio runtime: {e}");
            std::process::exit(1);
        }
    };
    let client = YoutubeClient::new(
        webfold::fetch::native::NativeFetcher::new(),
        Box::new(NativePlayerPost),
    );
    let transcript = match rt.block_on(client.transcript(url, &lang)) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("youtube: {e}");
            std::process::exit(1);
        }
    };
    if let Some(note) = &transcript.note {
        eprintln!("note: {note}");
    }
    let out = match format.as_str() {
        "srt" => to_srt(&transcript.segments),
        "vtt" => to_vtt(&transcript.segments),
        "json" => json_output(&transcript, chunk_secs),
        _ => text_output(&transcript, chunk_secs),
    };
    print!("{out}");
}

/// Plain text, or with `--chunk-secs` one `[start-end] text` line per time window.
fn text_output(t: &Transcript, chunk_secs: Option<usize>) -> String {
    match chunk_secs {
        None => format!("{}\n", t.text),
        Some(secs) => {
            let window_ms = (secs as u64).saturating_mul(1000);
            let mut out = String::new();
            for c in chunk_by_time(&t.segments, window_ms) {
                out.push_str(&format!(
                    "[{}-{}] {}\n",
                    clock(c.start_ms),
                    clock(c.end_ms),
                    c.text
                ));
            }
            out
        }
    }
}

fn json_output(t: &Transcript, chunk_secs: Option<usize>) -> String {
    let segments: Vec<serde_json::Value> = t
        .segments
        .iter()
        .map(|s| serde_json::json!({ "start_ms": s.start_ms, "dur_ms": s.dur_ms, "text": s.text }))
        .collect();
    let mut doc = serde_json::json!({
        "video_id": t.video_id,
        "language": t.language,
        "kind": t.kind.as_str(),
        "note": t.note,
        "text": t.text,
        "segments": segments,
    });
    if let Some(secs) = chunk_secs {
        let window_ms = (secs as u64).saturating_mul(1000);
        let chunks: Vec<serde_json::Value> = chunk_by_time(&t.segments, window_ms)
            .into_iter()
            .map(|c| serde_json::json!({ "start_ms": c.start_ms, "end_ms": c.end_ms, "text": c.text }))
            .collect();
        doc["chunks"] = serde_json::Value::Array(chunks);
    }
    serde_json::to_string_pretty(&doc).unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"))
}
