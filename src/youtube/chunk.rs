//! Rendering of caption segments: plain text, time-windowed chunks that carry their own
//! start and end for citation, and SubRip and WebVTT files.

use super::timedtext::Segment;

/// A run of consecutive cues that fall in one time window. `start_ms` is the first cue's start
/// and `end_ms` the latest cue end inside the window, so a retrieval index can cite a timestamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// Every non-empty cue text, joined by one space.
#[must_use]
pub fn join_text(segments: &[Segment]) -> String {
    segments
        .iter()
        .map(|s| s.text.as_str())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Group cues by the window their start falls in (`start_ms / window_ms`). Cues are taken in
/// start-time order; a cue belongs to the window where it starts, even if it runs past the edge.
/// Windows whose cues are all empty produce no chunk. A `window_ms` of zero is treated as one.
#[must_use]
pub fn chunk_by_time(segments: &[Segment], window_ms: u64) -> Vec<Chunk> {
    let window = window_ms.max(1);
    let mut ordered: Vec<&Segment> = segments.iter().collect();
    ordered.sort_by_key(|s| s.start_ms);

    let mut out: Vec<Chunk> = Vec::new();
    let mut current: Option<(u64, Chunk)> = None;
    for seg in ordered {
        let index = seg.start_ms / window;
        let end = seg.start_ms.saturating_add(seg.dur_ms);
        match current.as_mut() {
            Some((idx, chunk)) if *idx == index => {
                chunk.end_ms = chunk.end_ms.max(end);
                if !seg.text.is_empty() {
                    if !chunk.text.is_empty() {
                        chunk.text.push(' ');
                    }
                    chunk.text.push_str(&seg.text);
                }
            }
            _ => {
                if let Some((_, done)) = current.take() {
                    if !done.text.is_empty() {
                        out.push(done);
                    }
                }
                current = Some((
                    index,
                    Chunk {
                        start_ms: seg.start_ms,
                        end_ms: end,
                        text: seg.text.clone(),
                    },
                ));
            }
        }
    }
    if let Some((_, done)) = current {
        if !done.text.is_empty() {
            out.push(done);
        }
    }
    out
}

/// SubRip: numbered cues with `HH:MM:SS,mmm --> HH:MM:SS,mmm`. Cues with empty text are skipped.
#[must_use]
pub fn to_srt(segments: &[Segment]) -> String {
    let mut out = String::new();
    let mut n = 0usize;
    for seg in segments.iter().filter(|s| !s.text.is_empty()) {
        n += 1;
        out.push_str(&format!(
            "{n}\n{} --> {}\n{}\n\n",
            stamp(seg.start_ms, ','),
            stamp(seg.start_ms.saturating_add(seg.dur_ms), ','),
            seg.text
        ));
    }
    out
}

/// WebVTT: a `WEBVTT` header, then `HH:MM:SS.mmm --> HH:MM:SS.mmm` cues. Text has `&`, `<` and
/// `>` escaped as the format requires. Cues with empty text are skipped.
#[must_use]
pub fn to_vtt(segments: &[Segment]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for seg in segments.iter().filter(|s| !s.text.is_empty()) {
        out.push_str(&format!(
            "{} --> {}\n{}\n\n",
            stamp(seg.start_ms, '.'),
            stamp(seg.start_ms.saturating_add(seg.dur_ms), '.'),
            escape_vtt(&seg.text)
        ));
    }
    out
}

/// `M:SS`, or `H:MM:SS` from one hour: the label shown for a chunk's start and end.
#[must_use]
pub fn clock(ms: u64) -> String {
    let total = ms / 1000;
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// `HH:MM:SS<sep>mmm`.
fn stamp(ms: u64, sep: char) -> String {
    let h = ms / 3_600_000;
    let m = (ms / 60_000) % 60;
    let s = (ms / 1000) % 60;
    let frac = ms % 1000;
    format!("{h:02}:{m:02}:{s:02}{sep}{frac:03}")
}

fn escape_vtt(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start_ms: u64, dur_ms: u64, text: &str) -> Segment {
        Segment {
            start_ms,
            dur_ms,
            text: text.to_string(),
        }
    }

    fn sample() -> Vec<Segment> {
        vec![
            seg(0, 1500, "one"),
            seg(1500, 2000, "two"),
            seg(3000, 500, ""),
            seg(61_000, 2000, "three"),
            seg(119_000, 1000, "four"),
            seg(120_000, 4000, "five"),
        ]
    }

    #[test]
    fn join_text_skips_empty_cues() {
        assert_eq!(join_text(&sample()), "one two three four five");
        assert_eq!(join_text(&[]), "");
    }

    #[test]
    fn chunks_by_sixty_second_windows_with_citable_bounds() {
        let got = chunk_by_time(&sample(), 60_000);
        assert_eq!(
            got,
            vec![
                Chunk {
                    start_ms: 0,
                    end_ms: 3500,
                    text: "one two".into()
                },
                // "four" starts at 119 s, inside the 60-120 s window, and ends at 120 s.
                Chunk {
                    start_ms: 61_000,
                    end_ms: 120_000,
                    text: "three four".into()
                },
                Chunk {
                    start_ms: 120_000,
                    end_ms: 124_000,
                    text: "five".into()
                },
            ]
        );
    }

    #[test]
    fn chunks_are_ordered_even_when_input_is_not() {
        let mut shuffled = sample();
        shuffled.reverse();
        assert_eq!(
            chunk_by_time(&shuffled, 60_000),
            chunk_by_time(&sample(), 60_000)
        );
    }

    #[test]
    fn zero_window_is_one_millisecond_not_a_panic() {
        let got = chunk_by_time(&sample(), 0);
        assert_eq!(got.len(), 5);
        assert!(chunk_by_time(&[], 60_000).is_empty());
    }

    #[test]
    fn srt_numbers_cues_and_uses_comma_milliseconds() {
        let got = to_srt(&sample()[..2]);
        assert_eq!(
            got,
            "1\n00:00:00,000 --> 00:00:01,500\none\n\n2\n00:00:01,500 --> 00:00:03,500\ntwo\n\n"
        );
    }

    #[test]
    fn srt_skips_empty_and_formats_hours() {
        let got = to_srt(&[seg(3_723_004, 1000, "late")]);
        assert_eq!(got, "1\n01:02:03,004 --> 01:02:04,004\nlate\n\n");
        assert!(!to_srt(&sample()).contains("\n\n\n"));
    }

    #[test]
    fn vtt_header_dots_and_escaping() {
        let got = to_vtt(&[seg(1000, 500, "a < b & c"), seg(2000, 0, "")]);
        assert_eq!(
            got,
            "WEBVTT\n\n00:00:01.000 --> 00:00:01.500\na &lt; b &amp; c\n\n"
        );
    }

    #[test]
    fn clock_labels() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(65_999), "1:05");
        assert_eq!(clock(3_600_000), "1:00:00");
    }
}
