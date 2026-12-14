//! A bounded literal player-response subset; no JavaScript is evaluated.
//! Only a public playable video's description is emitted, never comments or captions.
use serde::Deserialize;

const MAX_SCRIPT: usize = 1024 * 1024;
const MAX_DESCRIPTION: usize = 32 * 1024;
const MAX_HTML: usize = 128 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayerResponse {
    playability_status: Playability,
    video_details: VideoDetails,
}

#[derive(Deserialize)]
struct Playability {
    status: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VideoDetails {
    video_id: String,
    is_private: bool,
    is_crawlable: bool,
    short_description: String,
}

/// Accept one complete, literal assignment and a supported HTTPS watch URL.
/// The caller supplies the original requested URL, before any HTML base override,
/// and verifies that this is an eligible inline script in visible page content.
/// JSON fields outside the typed public schema are ignored, not rendered.
pub(super) fn description_html(script: &str, outer_page_url: &str) -> Option<String> {
    if script.len() > MAX_SCRIPT {
        return None;
    }
    let requested_id = requested_video_id(outer_page_url)?;
    let mut rest = trivia(script)?;
    let declared = rest.starts_with("var");
    if let Some(declaration) = rest.strip_prefix("var") {
        if !declaration.as_bytes().first()?.is_ascii_whitespace() {
            return None;
        }
        rest = trivia(declaration)?;
    }
    rest = if declared {
        rest.strip_prefix("ytInitialPlayerResponse")?
    } else {
        rest.strip_prefix("ytInitialPlayerResponse")
            .or_else(|| rest.strip_prefix("window.ytInitialPlayerResponse"))?
    };
    rest = trivia(rest)?.strip_prefix('=')?;
    rest = trivia(rest)?;
    if !rest.starts_with('{') {
        return None;
    }
    let mut values = serde_json::Deserializer::from_str(rest).into_iter::<PlayerResponse>();
    let response = values.next()?.ok()?;
    let tail = trivia(&rest[values.byte_offset()..])?;
    let tail = tail.strip_prefix(';').unwrap_or(tail);
    if !trivia(tail)?.is_empty() {
        return None;
    }
    let details = response.video_details;
    if response.playability_status.status != "OK" || details.is_private || !details.is_crawlable {
        return None;
    }
    if details.video_id != requested_id {
        return None;
    }
    if details.short_description.is_empty() || details.short_description.len() > MAX_DESCRIPTION {
        return None;
    }
    // Each source line becomes a paragraph. The ordinary scanner normalises
    // whitespace; characters are escaped here so description text cannot add tags.
    let mut html = String::new();
    for line in details.short_description.lines() {
        if line.trim().is_empty() {
            continue;
        }
        append(&mut html, "<p>")?;
        for ch in line.chars() {
            let literal = match ch {
                '&' => "&amp;",
                '<' => "&lt;",
                '>' => "&gt;",
                '"' => "&quot;",
                '\'' => "&#39;",
                _ => {
                    let mut bytes = [0; 4];
                    append(&mut html, ch.encode_utf8(&mut bytes))?;
                    continue;
                }
            };
            append(&mut html, literal)?;
        }
        append(&mut html, "</p>")?;
    }
    (!html.is_empty()).then_some(html)
}

fn append(output: &mut String, text: &str) -> Option<()> {
    if output.len().checked_add(text.len())? > MAX_HTML {
        return None;
    }
    output.push_str(text);
    Some(())
}

// Only whitespace and complete JS comments belong to the surrounding subset.
// HTML-like comments, strings, expressions and nested statements never match.
fn trivia(mut input: &str) -> Option<&str> {
    loop {
        input = input.trim_start_matches(|ch: char| ch.is_ascii_whitespace());
        if let Some(comment) = input.strip_prefix("//") {
            input = comment.find(['\r', '\n']).map_or("", |end| &comment[end..]);
        } else if let Some(comment) = input.strip_prefix("/*") {
            input = &comment[comment.find("*/")? + 2..];
        } else {
            return Some(input);
        }
    }
}

fn requested_video_id(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    if !matches!(host, "youtube.com" | "www.youtube.com" | "m.youtube.com") {
        return None;
    }
    let path = path.split('#').next()?;
    let query = path.strip_prefix("watch?")?;
    let mut id = None;
    for part in query.split('&') {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        if name == "v" {
            if id.is_some() {
                return None;
            }
            id = Some(value);
        }
    }
    let id = id?;
    (id.len() == 11
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')))
    .then_some(id)
}
