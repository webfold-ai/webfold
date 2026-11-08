//! Paper text to chunks: markdown normalisation, reference pruning and character-window chunking.
//!
//! Port of the reference crate's `content.rs` (`prepare_paper`, `prune_markdown`, `chunk_text`).
//! Differences: byte-indexed, with char offsets tracked alongside, so no `Vec<char>` copy; no
//! hierarchical segmentation (it needed the reference's TF-IDF and clustering modules, which the
//! hosted API never requested); and each chunk carries a stable id.

use serde::{Deserialize, Serialize};

use super::atom::Paper;

/// Default window size in characters.
pub const DEFAULT_CHUNK_CHARS: usize = 4_000;
/// Default overlap between consecutive windows, in characters.
pub const DEFAULT_CHUNK_OVERLAP: usize = 200;
/// Smallest window accepted. Smaller requests are raised to this, as the reference did.
pub const MIN_CHUNK_CHARS: usize = 1_000;

/// How to prepare one paper's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrepOptions {
    pub prune_references: bool,
    pub chunk_chars: usize,
    pub chunk_overlap: usize,
}

impl Default for PrepOptions {
    fn default() -> Self {
        Self {
            prune_references: true,
            chunk_chars: DEFAULT_CHUNK_CHARS,
            chunk_overlap: DEFAULT_CHUNK_OVERLAP,
        }
    }
}

/// One window of the pruned text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chunk {
    /// `<paper id>#<index>-<fnv1a64 of text, hex>`. The same text yields the same id on every run.
    pub id: String,
    pub index: usize,
    /// Character offsets into `pruned_markdown`, half-open.
    pub start_char: usize,
    pub end_char: usize,
    pub text: String,
}

/// A paper with its pruned text and chunks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreparedPaper {
    pub paper: Paper,
    /// The representation the text came from: `html` or `pdf`.
    pub source: String,
    /// The version that was fetched, when the caller named one; otherwise arXiv served the latest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// The paper's own BibTeX citation, built from its metadata.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bibtex: String,
    /// Representations tried before `source`, each with the reason it was not used.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallbacks: Vec<String>,
    pub pruned_markdown: String,
    pub chunks: Vec<Chunk>,
}

/// Normalises, prunes and chunks `markdown` for `paper`.
#[must_use]
pub fn prepare(paper: Paper, source: &str, markdown: &str, opts: PrepOptions) -> PreparedPaper {
    let normalized = normalize_markdown(markdown);
    let pruned = prune_markdown(&normalized, opts.prune_references);
    let chunk_chars = opts.chunk_chars.max(MIN_CHUNK_CHARS);
    let overlap = opts.chunk_overlap.min(chunk_chars.saturating_sub(1));
    let chunks = chunk_spans(&pruned, chunk_chars, overlap)
        .into_iter()
        .enumerate()
        .map(|(index, span)| {
            let text = pruned[span.start..span.end].to_owned();
            Chunk {
                id: format!("{}#{index}-{:016x}", paper.id, fnv1a64(text.as_bytes())),
                index,
                start_char: span.start_char,
                end_char: span.end_char,
                text,
            }
        })
        .collect();
    PreparedPaper {
        paper,
        source: source.to_owned(),
        version: None,
        bibtex: String::new(),
        fallbacks: Vec::new(),
        pruned_markdown: pruned,
        chunks,
    }
}

/// FNV-1a, 64-bit. Fixed constants, so chunk ids do not depend on the standard hasher.
#[must_use]
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Collapses trailing spaces and runs of blank lines to one blank line, and trims the ends.
#[must_use]
pub fn normalize_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut previous_blank = false;
    for line in text.lines() {
        let trimmed_end = line.trim_end();
        if trimmed_end.trim().is_empty() {
            if !previous_blank {
                out.push('\n');
            }
            previous_blank = true;
            continue;
        }
        previous_blank = false;
        out.push_str(trimmed_end);
        out.push('\n');
    }
    out.trim().to_owned()
}

/// Drops the reference section and noise lines (`arXiv:` stamps, copyright, preprint notices).
///
/// A reference heading skips until the next heading of the same or higher level, so an appendix
/// after the bibliography is kept. An unmarked `References` line skips until any heading.
#[must_use]
pub fn prune_markdown(text: &str, prune_references: bool) -> String {
    let mut lines: Vec<&str> = Vec::new();
    // Heading level of the reference section being skipped (0 = unmarked line).
    let mut skipping_level: Option<usize> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if prune_references && is_reference_heading(trimmed) {
            skipping_level = Some(heading_level(trimmed));
            continue;
        }
        if let Some(level) = skipping_level {
            let this = heading_level(trimmed);
            if this == 0 || (level > 0 && this > level) {
                continue;
            }
            skipping_level = None;
        }
        if is_noise_line(trimmed) {
            continue;
        }
        lines.push(line.trim_end());
    }
    collapse_blank_lines(&lines.join("\n"))
}

/// A window's byte range and its character offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub start_char: usize,
    pub end_char: usize,
}

/// Splits `text` into windows of at most `chunk_chars` characters, each ending at a paragraph,
/// sentence or word boundary when one falls in the window's last 40%. Consecutive windows share
/// `overlap` characters. Blank windows are dropped. Every boundary is a char boundary.
///
/// The break search works on bytes: `\n`, `.`, and ` ` are ASCII, so a byte match is always a
/// char boundary.
#[must_use]
pub fn chunk_spans(text: &str, chunk_chars: usize, overlap: usize) -> Vec<Span> {
    let chunk_chars = chunk_chars.max(1);
    let n = text.len();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut start_char = 0usize;
    while start < n {
        let (end, is_final) = match char_offset_after(text, start, chunk_chars) {
            Some(e) => (e, false),
            None => (n, true),
        };
        let actual_end = if is_final {
            n
        } else {
            break_point(text, start, end).unwrap_or(end)
        };
        let piece = &text[start..actual_end];
        let end_char = start_char + piece.chars().count();
        if !piece.trim().is_empty() {
            out.push(Span {
                start,
                end: actual_end,
                start_char,
                end_char,
            });
        }
        if actual_end >= n {
            break;
        }
        if actual_end <= start {
            // Unreachable with a non-empty window; advance one character to guarantee progress.
            let step = text[start..].chars().next().map_or(1, char::len_utf8);
            start += step;
            start_char += 1;
            continue;
        }
        let step_chars = end_char - start_char;
        let back = overlap.min(step_chars.saturating_sub(1));
        start = back_chars(text, actual_end, back);
        start_char = end_char - back;
    }
    out
}

/// Byte index of the character `k` positions after `start`, i.e. the exclusive end of a window
/// of `k` characters. `None` when fewer than `k + 1` characters remain.
fn char_offset_after(text: &str, start: usize, k: usize) -> Option<usize> {
    text[start..].char_indices().nth(k).map(|(i, _)| start + i)
}

/// Byte index `k` characters before `end`.
fn back_chars(text: &str, end: usize, k: usize) -> usize {
    if k == 0 {
        return end;
    }
    text[..end]
        .char_indices()
        .rev()
        .nth(k - 1)
        .map_or(0, |(i, _)| i)
}

/// Best break in `[start, end)`: a blank line, then `. `, then a space, searched backwards from
/// the window's last 40%. `None` for windows under 100 characters or with no break.
fn break_point(text: &str, start: usize, end: usize) -> Option<usize> {
    let window = &text[start..end];
    if window.chars().count() < 100 {
        return None;
    }
    // Any byte index works as a search start: the matches below are ASCII, so they are always
    // char boundaries whatever the start.
    let search = start + window.len() * 6 / 10;
    let b = text.as_bytes();
    let last = end.saturating_sub(1);
    for i in (search..last).rev() {
        if b[i] == b'\n' && b[i + 1] == b'\n' {
            return Some(i);
        }
    }
    for i in (search..last).rev() {
        if b[i] == b'.' && b[i + 1] == b' ' {
            return Some(i + 1);
        }
    }
    (search..end).rev().find(|&i| b[i] == b' ')
}

fn collapse_blank_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut previous_blank = false;
    for line in text.lines() {
        if line.trim().is_empty() {
            if !previous_blank {
                out.push('\n');
            }
            previous_blank = true;
            continue;
        }
        previous_blank = false;
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out.trim().to_owned()
}

/// ATX heading level (`## x` gives 2), or 0 when the line is not a heading.
fn heading_level(line: &str) -> usize {
    let level = line.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&level) && line[level..].starts_with([' ', '\t']) {
        level
    } else {
        0
    }
}

fn is_reference_heading(line: &str) -> bool {
    let stripped = line
        .trim()
        .trim_start_matches('#')
        .trim()
        .to_ascii_lowercase();
    stripped == "references"
        || stripped == "bibliography"
        || stripped == "acknowledgments"
        || stripped == "acknowledgements"
        || stripped.starts_with("references and")
        || stripped.starts_with("references &")
        || stripped.starts_with("references notes")
        || stripped.starts_with("bibliography and")
}

fn is_noise_line(line: &str) -> bool {
    if line.is_empty() {
        return false;
    }
    let lower = line.to_ascii_lowercase();
    lower.starts_with("arxiv:")
        || lower.starts_with("copyright")
        || lower.starts_with("preprint")
        || lower.starts_with("available at")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(id: &str) -> Paper {
        Paper::bare(id)
    }

    #[test]
    fn normalizes_blank_runs_and_crlf() {
        assert_eq!(normalize_markdown("a\r\n\r\n\r\nb"), "a\n\nb");
        assert_eq!(normalize_markdown("x  \n\n\n\ny "), "x\n\ny");
    }

    #[test]
    fn prunes_reference_section() {
        assert_eq!(
            prune_markdown("Intro\n\nReferences\n[1] one\n[2] two", true),
            "Intro"
        );
        assert_eq!(
            prune_markdown("Intro\n\n### References\n[1] one", true),
            "Intro"
        );
        assert_eq!(
            prune_markdown(
                "Intro\n\n## Acknowledgments\nThanks.\n\nReferences\n[1] one",
                true
            ),
            "Intro"
        );
        assert_eq!(
            prune_markdown("Body\n\n# References and Notes\n[1] foo", true),
            "Body"
        );
    }

    #[test]
    fn keeps_appendix_after_references() {
        let input =
            "Intro\n\n## References\n[1] one\n### Sub-list\n[2] two\n\n## Appendix A\nDetails.";
        assert_eq!(
            prune_markdown(input, true),
            "Intro\n\n## Appendix A\nDetails."
        );
    }

    #[test]
    fn unmarked_references_end_at_any_heading() {
        let input = "Intro\n\nReferences\n[1] one\n\n# Appendix\nMore.";
        assert_eq!(prune_markdown(input, true), "Intro\n\n# Appendix\nMore.");
    }

    #[test]
    fn hashtag_text_does_not_end_a_reference_skip() {
        assert_eq!(
            prune_markdown("Intro\n\n## References\n#1 one\n[2] two", true),
            "Intro"
        );
    }

    #[test]
    fn pruning_can_be_disabled_and_noise_is_removed() {
        assert_eq!(
            prune_markdown("Intro\n\nReferences\n[1] one", false),
            "Intro\n\nReferences\n[1] one"
        );
        assert_eq!(
            prune_markdown(
                "arXiv:2611.00001v1 [cs.IR] 1 Nov 2026\nBody.\nCopyright 2026 X.\nPreprint.",
                false
            ),
            "Body."
        );
    }

    #[test]
    fn short_text_is_one_chunk_with_offsets() {
        let spans = chunk_spans("para one\n\npara two", 4_000, 200);
        assert_eq!(spans.len(), 1);
        assert_eq!((spans[0].start_char, spans[0].end_char), (0, 18));
    }

    #[test]
    fn blank_text_has_no_chunks() {
        assert!(chunk_spans("   \n\n  ", 1_000, 100).is_empty());
        assert!(chunk_spans("", 1_000, 100).is_empty());
    }

    #[test]
    fn long_text_is_covered_without_gaps_and_stops() {
        let text = "word ".repeat(150) + ".\n\n";
        let text = text.repeat(40); // about 30k characters
        let spans = chunk_spans(&text, 4_000, 200);
        assert!(spans.len() >= 8 && spans.len() <= 12, "{}", spans.len());
        assert_eq!(spans.first().map(|s| s.start), Some(0));
        assert_eq!(spans.last().map(|s| s.end), Some(text.len()));
        for w in spans.windows(2) {
            assert!(w[1].start < w[0].end, "gap between windows");
            assert!(w[1].start > w[0].start, "no progress");
        }
    }

    #[test]
    fn char_offsets_match_the_text_for_multibyte_input() {
        // 3-byte and 4-byte characters, so byte and char offsets diverge.
        let unit = "α β γ δ ε 🙂 ζ η θ ι κ λ μ ν ξ ο π ρ σ τ υ φ χ ψ ω. ";
        let text = unit.repeat(400);
        let spans = chunk_spans(&text, 1_000, 100);
        assert!(spans.len() > 3);
        let chars: Vec<char> = text.chars().collect();
        for s in &spans {
            let from_chars: String = chars[s.start_char..s.end_char].iter().collect();
            assert_eq!(from_chars, text[s.start..s.end], "chunk offsets disagree");
        }
    }

    #[test]
    fn prepare_clamps_window_and_gives_stable_ids() {
        let md = "Intro sentence here. ".repeat(300) + "\n\nReferences\n[1] ref";
        let opts = PrepOptions {
            prune_references: true,
            chunk_chars: 10,
            chunk_overlap: 500,
        };
        let a = prepare(paper("2611.00001"), "html", &md, opts);
        let b = prepare(paper("2611.00001"), "html", &md, opts);
        assert_eq!(a, b, "same input must give identical chunks and ids");
        assert!(!a.pruned_markdown.contains("[1] ref"));
        assert!(a
            .chunks
            .iter()
            .all(|c| c.end_char - c.start_char <= MIN_CHUNK_CHARS));
        assert!(a.chunks[0].id.starts_with("2611.00001#0-"));
        assert_eq!(a.source, "html");
    }

    #[test]
    fn overlap_is_capped_below_window_size() {
        let md = "x".repeat(5_000);
        let opts = PrepOptions {
            prune_references: true,
            chunk_chars: 1_000,
            chunk_overlap: 10_000,
        };
        let p = prepare(paper("1"), "pdf", &md, opts);
        assert!(p.chunks.len() >= 2 && p.chunks.len() < 10_000);
    }

    #[test]
    fn chunk_ids_depend_on_text_not_only_position() {
        let a = "alpha ".repeat(300);
        let b = "omega ".repeat(300);
        let opts = PrepOptions {
            prune_references: false,
            chunk_chars: 1_000,
            chunk_overlap: 0,
        };
        let pa = prepare(paper("1"), "pdf", &a, opts);
        let pb = prepare(paper("1"), "pdf", &b, opts);
        assert_eq!(pa.chunks.len(), pb.chunks.len());
        assert_ne!(
            pa.chunks[0].id, pb.chunks[0].id,
            "same index, different text"
        );
    }

    #[test]
    fn fnv_matches_known_vector() {
        // FNV-1a 64 of "a" is af63dc4c8601ec8c.
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
