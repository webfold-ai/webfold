//! Caption bodies in the three formats the player serves: legacy XML `<text start dur>`, srv3
//! XML `<p t d><s>`, and json3 `events[].segs[].utf8`. The XML reader is a bounded tag scanner,
//! not a full XML parser: it resolves the five predefined entities and numeric references, and
//! it never indexes a string at a byte position it has not checked. Malformed input yields
//! `Parse`, never a panic.

use super::error::YoutubeError;
use super::tracks::html_wall;
use serde::Deserialize;

/// One timed caption cue. Times are integer milliseconds from the start of the video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub start_ms: u64,
    pub dur_ms: u64,
    pub text: String,
}

/// Which cues to drop. Both default to `false`: every cue the body contains is kept.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ParseOptions {
    /// Drop cues whose text is empty after whitespace normalisation.
    pub drop_empty: bool,
    /// Drop cues whose text is only `[Music]` and music symbols.
    pub drop_music: bool,
}

/// Timings above this many seconds are treated as malformed and clamped to zero.
const MAX_SECS: f64 = 1.0e9;

/// Refuse a body that is empty or is an HTML page instead of captions.
///
/// # Errors
/// `EmptyCaptions` for a blank body; `ConsentWall`, `BotCheck` or `Parse` for an HTML page.
pub fn check_caption_body(body: &str) -> Result<(), YoutubeError> {
    if body.trim().is_empty() {
        return Err(YoutubeError::EmptyCaptions);
    }
    match html_wall(body) {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Parse a caption body, choosing the format from its first character: `{` is json3, `<` is XML.
///
/// # Errors
/// `Parse` for any other first character, or for malformed content.
pub fn parse_captions(body: &str, opts: ParseOptions) -> Result<Vec<Segment>, YoutubeError> {
    match body.trim_start().as_bytes().first() {
        Some(b'{') => parse_json3(body, opts),
        Some(b'<') => parse_xml(body, opts),
        _ => Err(YoutubeError::Parse(
            "unrecognised caption format".to_string(),
        )),
    }
}

struct Cue {
    start_ms: u64,
    dur_ms: u64,
    /// One entry per `<s>` run; text outside any `<s>` goes into the current (or first) run.
    parts: Vec<String>,
}

impl Cue {
    fn push_text(&mut self, s: &str) {
        match self.parts.last_mut() {
            Some(last) => last.push_str(s),
            None => self.parts.push(s.to_string()),
        }
    }
}

/// Parse legacy `<text>` or srv3 `<p>` XML. A cue's `<s>` runs are joined with a space; text
/// fragments inside one run are concatenated directly, so an entity split is not a word break.
///
/// # Errors
/// `Parse` for an unterminated tag or comment. Unclosed cues at end of input are kept.
pub fn parse_xml(body: &str, opts: ParseOptions) -> Result<Vec<Segment>, YoutubeError> {
    let mut out = Vec::new();
    let mut cue: Option<Cue> = None;
    // `pos` only ever holds the index just past an ASCII delimiter, so it is a char boundary.
    let mut pos = 0usize;
    while pos < body.len() {
        let rest = &body[pos..];
        let Some(lt) = rest.find('<') else {
            if let Some(c) = cue.as_mut() {
                c.push_text(&decode_entities(rest));
            }
            break;
        };
        if lt > 0 {
            if let Some(c) = cue.as_mut() {
                c.push_text(&decode_entities(&rest[..lt]));
            }
        }
        let tag_start = pos + lt;
        let after = &body[tag_start..];

        if let Some(inner) = after.strip_prefix("<!--") {
            let end = inner
                .find("-->")
                .ok_or_else(|| YoutubeError::Parse("unterminated comment".to_string()))?;
            pos = tag_start + 4 + end + 3;
            continue;
        }
        if let Some(inner) = after.strip_prefix("<![CDATA[") {
            let end = inner
                .find("]]>")
                .ok_or_else(|| YoutubeError::Parse("unterminated CDATA".to_string()))?;
            if let Some(c) = cue.as_mut() {
                c.push_text(&inner[..end]);
            }
            pos = tag_start + 9 + end + 3;
            continue;
        }

        let gt = after
            .find('>')
            .ok_or_else(|| YoutubeError::Parse("unterminated tag".to_string()))?;
        pos = tag_start + gt + 1;
        let inner = &after[1..gt];
        if inner.is_empty() || inner.starts_with('?') || inner.starts_with('!') {
            continue;
        }

        if let Some(closing) = inner.strip_prefix('/') {
            if matches!(tag_name(closing), "text" | "p") {
                if let Some(c) = cue.take() {
                    emit(c, opts, &mut out);
                }
            }
            continue;
        }

        let self_closing = inner.ends_with('/');
        let start_tag = if self_closing {
            &inner[..inner.len() - 1]
        } else {
            inner
        };
        let name = tag_name(start_tag);
        let attrs = &start_tag[name.len()..];
        match name {
            "text" | "p" => {
                if let Some(c) = cue.take() {
                    emit(c, opts, &mut out);
                }
                if !self_closing {
                    let (start_ms, dur_ms) = timing(attrs);
                    cue = Some(Cue {
                        start_ms,
                        dur_ms,
                        parts: Vec::new(),
                    });
                }
            }
            "s" => {
                if let Some(c) = cue.as_mut() {
                    if !self_closing {
                        c.parts.push(String::new());
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(c) = cue.take() {
        emit(c, opts, &mut out);
    }
    Ok(out)
}

/// Parse a json3 caption body: one segment per event that carries `segs`.
///
/// # Errors
/// `Parse` when the body is not JSON of the expected shape.
pub fn parse_json3(body: &str, opts: ParseOptions) -> Result<Vec<Segment>, YoutubeError> {
    #[derive(Deserialize)]
    struct Doc {
        events: Option<Vec<Event>>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Event {
        t_start_ms: Option<i64>,
        d_duration_ms: Option<i64>,
        segs: Option<Vec<Seg>>,
    }
    #[derive(Deserialize)]
    struct Seg {
        utf8: Option<String>,
    }

    let doc: Doc = serde_json::from_str(body)
        .map_err(|e| YoutubeError::Parse(format!("json3 captions: {e}")))?;
    let mut out = Vec::new();
    for ev in doc.events.unwrap_or_default() {
        let Some(segs) = ev.segs else {
            continue;
        };
        let mut raw = String::new();
        for seg in segs {
            if let Some(u) = seg.utf8 {
                raw.push_str(&u);
            }
        }
        let text = normalize_ws(&decode_entities(&raw));
        let start_ms = to_u64(ev.t_start_ms.unwrap_or(0));
        let dur_ms = to_u64(ev.d_duration_ms.unwrap_or(0));
        push_cue(start_ms, dur_ms, text, opts, &mut out);
    }
    Ok(out)
}

fn emit(c: Cue, opts: ParseOptions, out: &mut Vec<Segment>) {
    let text = c
        .parts
        .iter()
        .map(|p| normalize_ws(p))
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    push_cue(c.start_ms, c.dur_ms, text, opts, out);
}

fn push_cue(start_ms: u64, dur_ms: u64, text: String, opts: ParseOptions, out: &mut Vec<Segment>) {
    if text.is_empty() && opts.drop_empty {
        return;
    }
    if opts.drop_music && is_music_only(&text) {
        return;
    }
    out.push(Segment {
        start_ms,
        dur_ms,
        text,
    });
}

/// The element name: the text up to the first whitespace or `/`.
fn tag_name(s: &str) -> &str {
    s.split(|c: char| c.is_whitespace() || c == '/')
        .next()
        .unwrap_or("")
}

/// Start and duration in milliseconds. Seconds attributes (`start`, `dur`) win over the srv3
/// millisecond attributes (`t`, `d`) when both are present, as in the reference crate.
fn timing(attrs: &str) -> (u64, u64) {
    let (mut start_s, mut dur_s, mut t_ms, mut d_ms) = (None, None, None, None);
    for (key, value) in attributes(attrs) {
        match key {
            "start" => start_s = secs_to_ms(value),
            "dur" => dur_s = secs_to_ms(value),
            "t" => t_ms = millis(value),
            "d" => d_ms = millis(value),
            _ => {}
        }
    }
    let start = start_s.or(t_ms).unwrap_or(0);
    let dur = dur_s.or(d_ms).unwrap_or(0);
    (start, dur)
}

fn secs_to_ms(value: &str) -> Option<u64> {
    let v: f64 = value.trim().parse().ok()?;
    if v.is_finite() && (0.0..=MAX_SECS).contains(&v) {
        Some((v * 1000.0).round() as u64)
    } else {
        None
    }
}

fn millis(value: &str) -> Option<u64> {
    let v: f64 = value.trim().parse().ok()?;
    if v.is_finite() && (0.0..=MAX_SECS * 1000.0).contains(&v) {
        Some(v.round() as u64)
    } else {
        None
    }
}

fn to_u64(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}

/// Attribute pairs of one start tag. Accepts `name="v"` and `name='v'`; a token that is not
/// followed by `=` and a quoted value is skipped.
fn attributes(s: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = s;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        let key_end = rest
            .find(|c: char| c == '=' || c.is_whitespace())
            .unwrap_or(rest.len());
        let key = &rest[..key_end];
        let after_key = rest[key_end..].trim_start();
        let Some(after_eq) = after_key.strip_prefix('=') else {
            rest = after_key;
            continue;
        };
        let value_src = after_eq.trim_start();
        let Some(quote) = value_src.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            break;
        };
        let inner = &value_src[1..];
        let Some(end) = inner.find(quote) else {
            break;
        };
        out.push((key, &inner[..end]));
        rest = &inner[end + 1..];
    }
    out
}

/// Resolve the five predefined XML entities, `&nbsp;`, and decimal or hex character references.
/// Unknown or invalid references are kept literally. One pass only: `&amp;lt;` becomes `&lt;`.
#[must_use]
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        // Bound the lookahead by characters, so the cut never lands inside a multi-byte char.
        let end = after.char_indices().nth(12).map_or(after.len(), |(i, _)| i);
        let window = &after[..end];
        if let Some(semi) = window.find(';') {
            if let Some(ch) = resolve_entity(&after[..semi]) {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn resolve_entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            let digits = name.strip_prefix('#')?;
            let code = match digits.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => digits.parse::<u32>().ok()?,
            };
            char::from_u32(code).filter(|c| *c != '\0')
        }
    }
}

/// Collapse every whitespace run (including newlines) to one space and trim the ends.
#[must_use]
pub fn normalize_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// True when the text has a music marker (`[Music]` or a music note) and nothing else.
fn is_music_only(text: &str) -> bool {
    let lower = text.to_lowercase();
    let has_marker =
        lower.contains("[music]") || text.contains('\u{266a}') || text.contains('\u{266b}');
    if !has_marker {
        return false;
    }
    lower
        .replace("[music]", "")
        .chars()
        .all(|c| c.is_whitespace() || c == '\u{266a}' || c == '\u{266b}')
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEGACY: &str = include_str!("../../tests/fixtures/youtube/captions_legacy.xml");
    const SRV3: &str = include_str!("../../tests/fixtures/youtube/captions_srv3.xml");
    const JSON3: &str = include_str!("../../tests/fixtures/youtube/captions.json3");

    fn keep_all() -> ParseOptions {
        ParseOptions::default()
    }

    fn drop_empty() -> ParseOptions {
        ParseOptions {
            drop_empty: true,
            drop_music: false,
        }
    }

    fn seg(start_ms: u64, dur_ms: u64, text: &str) -> Segment {
        Segment {
            start_ms,
            dur_ms,
            text: text.to_string(),
        }
    }

    #[test]
    fn legacy_xml_timings_entities_and_whitespace() {
        let got = parse_xml(LEGACY, drop_empty());
        assert_eq!(
            got,
            Ok(vec![
                seg(0, 1500, "Synthetic line one & entities <ok>"),
                seg(1500, 2250, "Quote \"q\" and apostrophe 'a' A"),
                seg(3750, 1000, "[Music]"),
                seg(4750, 1250, "Line with newline and spaces"),
            ])
        );
    }

    #[test]
    fn empty_cue_is_kept_unless_flagged() {
        let kept = parse_xml(LEGACY, keep_all());
        let Ok(kept) = kept else { panic!("must parse") };
        assert_eq!(kept.len(), 5);
        assert_eq!(kept[2], seg(3750, 0, ""));
    }

    #[test]
    fn music_only_cue_is_dropped_only_when_flagged() {
        let opts = ParseOptions {
            drop_empty: true,
            drop_music: true,
        };
        let got = parse_xml(LEGACY, opts);
        let Ok(got) = got else { panic!("must parse") };
        assert_eq!(got.len(), 3);
        assert!(got.iter().all(|s| s.text != "[Music]"));
    }

    #[test]
    fn srv3_nested_runs_join_with_space() {
        let got = parse_xml(SRV3, drop_empty());
        assert_eq!(
            got,
            Ok(vec![
                seg(1360, 1680, "Hello world!"),
                seg(3000, 2000, "Second & line"),
            ])
        );
    }

    #[test]
    fn json3_events_segments_and_entities() {
        let got = parse_json3(JSON3, drop_empty());
        assert_eq!(
            got,
            Ok(vec![
                seg(0, 1200, "Synthetic json3 & line"),
                seg(2100, 1000, "[Music]"),
                seg(3900, 1000, "Caf\u{e9} \u{2014} dash"),
            ])
        );
        let kept = parse_json3(JSON3, keep_all());
        let Ok(kept) = kept else { panic!("must parse") };
        assert_eq!(kept.len(), 4);
        assert_eq!(kept[1], seg(1200, 900, ""));
    }

    #[test]
    fn dispatch_picks_format_from_first_character() {
        assert_eq!(parse_captions(JSON3, drop_empty()).map(|v| v.len()), Ok(3));
        assert_eq!(parse_captions(SRV3, drop_empty()).map(|v| v.len()), Ok(2));
        assert!(matches!(
            parse_captions("plain text", keep_all()),
            Err(YoutubeError::Parse(_))
        ));
        assert!(matches!(
            parse_captions("", keep_all()),
            Err(YoutubeError::Parse(_))
        ));
    }

    #[test]
    fn entity_decoding_predefined_numeric_and_invalid() {
        assert_eq!(
            decode_entities("&amp;&lt;&gt;&quot;&apos;&nbsp;&#65;&#x42;&#X43;"),
            "&<>\"' ABC"
        );
        assert_eq!(
            decode_entities("&#0;&#xD800;&bogus;&amp"),
            "&#0;&#xD800;&bogus;&amp"
        );
        assert_eq!(decode_entities("&amp;lt;"), "&lt;");
        assert_eq!(
            decode_entities("caf\u{e9} &amp; \u{e9}"),
            "caf\u{e9} & \u{e9}"
        );
    }

    #[test]
    fn entity_decoding_never_slices_inside_multibyte_text() {
        let s = "&\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9};";
        assert_eq!(decode_entities(s), s);
        // The entity is short, but the twelve-byte mark falls inside a two-byte character.
        assert_eq!(
            decode_entities("&amp;\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}"),
            "&\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}"
        );
        // A three-byte character straddles byte twelve of the lookahead.
        assert_eq!(
            decode_entities("&amp;\u{20ac}\u{20ac}\u{20ac}\u{20ac}"),
            "&\u{20ac}\u{20ac}\u{20ac}\u{20ac}"
        );
    }

    #[test]
    fn timing_attributes_quotes_and_bad_values() {
        let xml = "<transcript><text start='2' dur='1'>a</text>\
                   <text start=\"-2\" dur=\"NaN\">b</text>\
                   <text dur=\"0.5\" start=\"1e3\">c</text></transcript>";
        assert_eq!(
            parse_xml(xml, keep_all()),
            Ok(vec![
                seg(2000, 1000, "a"),
                seg(0, 0, "b"),
                seg(1_000_000, 500, "c")
            ])
        );
    }

    #[test]
    fn seconds_attributes_win_over_srv3_milliseconds() {
        let xml = r#"<timedtext><p start="2" t="9000" dur="1" d="9000">a</p><p t="5000" d="700">b</p></timedtext>"#;
        assert_eq!(
            parse_xml(xml, keep_all()),
            Ok(vec![seg(2000, 1000, "a"), seg(5000, 700, "b")])
        );
    }

    #[test]
    fn comments_cdata_and_self_closing_are_handled() {
        let xml = "<?xml version=\"1.0\"?><!-- note --><transcript>\
                   <text start=\"0\" dur=\"1\"><![CDATA[raw &amp; kept]]></text>\
                   <text start=\"1\" dur=\"1\"/>\
                   <text start=\"2\" dur=\"1\">after</text></transcript>";
        assert_eq!(
            parse_xml(xml, drop_empty()),
            Ok(vec![
                seg(0, 1000, "raw &amp; kept"),
                seg(2000, 1000, "after")
            ])
        );
    }

    #[test]
    fn unclosed_cue_at_end_is_kept() {
        assert_eq!(
            parse_xml("<text start=\"1\" dur=\"1\">tail", keep_all()),
            Ok(vec![seg(1000, 1000, "tail")])
        );
    }

    #[test]
    fn malformed_input_is_an_error_or_empty_never_a_panic() {
        assert!(matches!(
            parse_xml("<text start=\"1\"", keep_all()),
            Err(YoutubeError::Parse(_))
        ));
        assert!(matches!(
            parse_xml("<!-- open", keep_all()),
            Err(YoutubeError::Parse(_))
        ));
        assert!(matches!(
            parse_json3("{", keep_all()),
            Err(YoutubeError::Parse(_))
        ));
        assert!(matches!(
            parse_json3("{\"events\":[{\"tStartMs\":\"x\"}]}", keep_all()),
            Err(YoutubeError::Parse(_))
        ));
        for junk in [
            "<<<<&&&;;;",
            "\u{e9}<text start='\u{e9}'>\u{e9}</text>",
            "<text start=\"1\" dur=>x</text>",
            "<text =\"1\" start>x</text>",
            "<>",
            "</>",
            "<s>",
            "<text",
            "&",
            "<text start=\"1\" dur=\"1\">\u{1F600}&#x1F600;</text>",
        ] {
            let _ = parse_xml(junk, keep_all());
            let _ = parse_captions(junk, drop_empty());
        }
        let emoji = parse_xml(
            "<text start=\"1\" dur=\"1\">\u{1F600}&#x1F600;</text>",
            keep_all(),
        );
        assert_eq!(emoji, Ok(vec![seg(1000, 1000, "\u{1F600}\u{1F600}")]));
    }

    #[test]
    fn check_body_refuses_empty_and_html() {
        assert_eq!(check_caption_body("  \n"), Err(YoutubeError::EmptyCaptions));
        assert_eq!(
            check_caption_body(include_str!(
                "../../tests/fixtures/youtube/consent_page.html"
            )),
            Err(YoutubeError::ConsentWall)
        );
        assert_eq!(check_caption_body(LEGACY), Ok(()));
    }

    #[test]
    fn music_detection_requires_a_marker_and_nothing_else() {
        assert!(is_music_only("[Music]"));
        assert!(is_music_only(" [music] \u{266a}"));
        assert!(!is_music_only("[Music] hello"));
        assert!(!is_music_only("hello"));
        assert!(!is_music_only(""));
    }
}
