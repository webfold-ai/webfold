//! Human-facing formatting of sizes, durations and rates.
//!
//! Ported from yoinks' `src/lib/format.ts`. Kept as a module rather than
//! inlined because a format picker, a progress line and a JSON error message
//! all have to agree on how a number reads — three copies of "how do I print
//! this many bytes" is three chances to disagree in front of a user.
//!
//! Every function returns an empty string for a value that cannot be rendered,
//! matching upstream. That is not laziness: the caller is usually assembling a
//! table column, and an empty cell is correct where "NaN undefined" is not.

/// Render a byte count as `B` / `KB` / `MB` / `GB`.
///
/// One decimal below 10, rounded above — the switch-over is what stops a
/// progress readout from flickering between `9.9 MB` and `10 MB` and back.
pub fn format_bytes(bytes: f64) -> String {
    if !bytes.is_finite() || bytes <= 0.0 {
        return String::new();
    }
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 10.0 || unit == 0 {
        format!("{} {}", value.round(), UNITS[unit])
    } else {
        format!("{:.1} {}", value, UNITS[unit])
    }
}

/// Render seconds as `m:ss`, or `h:mm:ss` past an hour.
///
/// The minutes field is zero-padded only when hours are present, so a 5-second
/// clip reads `0:05` rather than `00:05`.
pub fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return String::new();
    }
    let total = seconds.round() as i64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    let mm = if h > 0 { format!("{m:02}") } else { format!("{m}") };
    let ss = format!("{s:02}");
    if h > 0 {
        format!("{h}:{mm}:{ss}")
    } else {
        format!("{mm}:{ss}")
    }
}

/// Shorten text to `max` characters, marking the cut with an ellipsis.
///
/// Counts characters, not bytes, so a multi-byte string is not sliced mid-codepoint.
pub fn truncate(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() > max {
        let mut out: String = chars[..max.saturating_sub(1)].iter().collect();
        out.push('…');
        out
    } else {
        text.to_string()
    }
}

/// Word-wrap into left-flush lines.
///
/// The break consumes the space rather than keeping it, so a continuation line
/// is not indented one cell past the first — which is what makes a wrapped
/// block look off-centre when it is meant to sit under a heading.
pub fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if line.is_empty() {
            line.push_str(word);
        } else if line.chars().count() + 1 + word.chars().count() <= width {
            line.push(' ');
            line.push_str(word);
        } else {
            lines.push(std::mem::take(&mut line));
            line.push_str(word);
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Render a transfer rate as `12.4 MB/s`.
pub fn format_speed(bytes_per_second: f64) -> String {
    if !bytes_per_second.is_finite() || bytes_per_second <= 0.0 {
        return String::new();
    }
    format!("{}/s", format_bytes(bytes_per_second))
}

/// Render an estimated time remaining. Aliases [`format_duration`]; both are
/// seconds, and a caller should not have to remember that.
pub fn format_eta(seconds: f64) -> String {
    format_duration(seconds)
}

/// Shorten a filesystem path for a narrow terminal column, collapsing `$HOME`
/// to `~` and preserving the extension.
///
/// A path is the one string a user most often needs to copy back verbatim, so
/// the extension is kept and only the middle is elided.
pub fn shorten_path(path: &str, home: &str, max: usize) -> String {
    let pretty = if !home.is_empty() && path.starts_with(home) {
        format!("~{}", &path[home.len()..])
    } else {
        path.to_string()
    };
    let count = pretty.chars().count();
    if count <= max {
        return pretty;
    }
    let ext: String = pretty
        .rsplit_once('.')
        .filter(|(stem, e)| !stem.is_empty() && e.len() <= 5 && !e.contains('/'))
        .map(|(_, e)| format!(".{e}"))
        .unwrap_or_default();
    let keep = max.saturating_sub(ext.chars().count() + 1);
    let head: String = pretty.chars().take(keep).collect();
    format!("{head}…{ext}")
}
