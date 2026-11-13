//! Bounded extraction state: the explicit open/close stack and the output budget that the
//! tokenizer in [`super`] drives over one HTML source.
//!
//! The production scan (`super::scan_blocks_for_page`) drives a `DepthGate` for a whole
//! source: every non-void open tag enters its stack and every matching end tag leaves it, so
//! nesting is bounded by a counter rather than by the input; depth overflow discards partial
//! blocks. `DepthGate` makes exactly [`BoundedExtraction`]'s open/close decisions but keeps no
//! refusal log and holds names as source byte ranges. `extract_traced` owns a
//! [`BoundedExtraction`], walks the same source with the same byte helpers and emits one
//! [`TracedBlock`] per text run, in source order, with the byte span of the run and the number
//! of open elements enclosing it.
//!
//! Which route enforces which bound, read before changing one:
//!
//! | bound | enforced by | refusal |
//! |---|---|---|
//! | `max_depth` | production `to_blocks` via `DepthGate` (empty result, no partial blocks) and `extract_traced` | [`ExtractionRefusal::DepthExceeded`] (`extract_traced` only) |
//! | `max_output_bytes`, `max_blocks` | `extract_traced` | [`ExtractionRefusal::OutputExceeded`], [`ExtractionRefusal::BlockLimitExceeded`] |
//! | malformed end tag | [`BoundedExtraction::close`], which returns it; the production scan's `DepthGate` ignores it, as `BoundedExtraction` would, and keeps its own tolerant emission, because a mismatched end tag is legal HTML | [`ExtractionRefusal::UnexpectedClose`], [`ExtractionRefusal::MismatchedClose`] |
//! | element still open at end of source | [`BoundedExtraction::finish`], `extract_traced` | [`ExtractionRefusal::UnclosedElements`] |
//!
//! Every [`BoundedExtraction`] path returns `Result`; `DepthGate` answers `open` with a
//! refusal flag. No bound is met by truncating silently. Non-claims: this is
//! not an HTML validator, not a CommonMark renderer, and not the markdown output path — the
//! production markdown blocks remain [`super::Block`].

/// Nesting bound for one source. Existing callers nest far below it: the deepest fixture in the
/// test suite is 65 `<div>` (`tests/redoc_acquisition_review.rs:233`).
pub const DEFAULT_MAX_DEPTH: usize = 256;

/// Output bytes per source byte before the extracted text is refused rather than truncated.
/// Markdown is a small multiple of its source, so a wide factor keeps the bound from firing on
/// ordinary pages; a pathological one still cannot grow output without limit.
const OUTPUT_BYTES_PER_SOURCE_BYTE: usize = 16;

/// Floor for `max_output_bytes`, so a short source is not refused on its first block.
const MIN_OUTPUT_BYTES: usize = 4 << 20;

/// Emitted-block count bound.
const DEFAULT_MAX_BLOCKS: usize = 1 << 20;

/// Bounds for one bounded extraction. Depth counts open elements, output counts bytes of
/// emitted block text, blocks counts emitted blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtractionBounds {
    pub max_depth: usize,
    pub max_output_bytes: usize,
    pub max_blocks: usize,
}

impl ExtractionBounds {
    /// Bounds for a source of `source_bytes` bytes: [`DEFAULT_MAX_DEPTH`] deep, output bounded
    /// by a wide multiple of the source with `MIN_OUTPUT_BYTES` as the floor.
    pub fn for_source(source_bytes: usize) -> Self {
        Self {
            max_depth: DEFAULT_MAX_DEPTH,
            max_output_bytes: source_bytes
                .saturating_mul(OUTPUT_BYTES_PER_SOURCE_BYTE)
                .max(MIN_OUTPUT_BYTES),
            max_blocks: DEFAULT_MAX_BLOCKS,
        }
    }
}

impl Default for ExtractionBounds {
    fn default() -> Self {
        Self {
            max_depth: DEFAULT_MAX_DEPTH,
            max_output_bytes: MIN_OUTPUT_BYTES,
            max_blocks: DEFAULT_MAX_BLOCKS,
        }
    }
}

/// A named refusal. Every bound and every malformed end tag has its own variant; the
/// `UnclosedElements` case is the end-of-source check, not an overflow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractionRefusal {
    /// An end tag arrived with nothing open.
    UnexpectedClose { tag: String, offset: usize },
    /// An end tag arrived that does not match the innermost open element.
    MismatchedClose {
        expected: String,
        found: String,
        offset: usize,
    },
    /// The source ended with elements still open.
    UnclosedElements { open: Vec<String> },
    /// Opening this element would exceed `max_depth`.
    DepthExceeded { limit: usize, offset: usize },
    /// Emitting this block would exceed `max_output_bytes`.
    OutputExceeded { limit: usize, emitted: usize },
    /// Emitting this block would exceed `max_blocks`.
    BlockLimitExceeded { limit: usize },
}

impl ExtractionRefusal {
    /// Stable short name for the refusal, used in messages and in receipts.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnexpectedClose { .. } => "unexpected-close",
            Self::MismatchedClose { .. } => "mismatched-close",
            Self::UnclosedElements { .. } => "unclosed-elements",
            Self::DepthExceeded { .. } => "depth-exceeded",
            Self::OutputExceeded { .. } => "output-exceeded",
            Self::BlockLimitExceeded { .. } => "block-limit-exceeded",
        }
    }

    /// Source byte offset the refusal was raised at, where the refusal has one.
    pub fn offset(&self) -> Option<usize> {
        match self {
            Self::UnexpectedClose { offset, .. }
            | Self::MismatchedClose { offset, .. }
            | Self::DepthExceeded { offset, .. } => Some(*offset),
            Self::UnclosedElements { .. }
            | Self::OutputExceeded { .. }
            | Self::BlockLimitExceeded { .. } => None,
        }
    }
}

impl std::fmt::Display for ExtractionRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnexpectedClose { tag, offset } => {
                write!(
                    f,
                    "unexpected-close: </{tag}> at byte {offset} with nothing open"
                )
            }
            Self::MismatchedClose {
                expected,
                found,
                offset,
            } => write!(
                f,
                "mismatched-close: </{found}> at byte {offset} closes <{expected}>"
            ),
            Self::UnclosedElements { open } => {
                write!(
                    f,
                    "unclosed-elements: {} still open: {}",
                    open.len(),
                    open.join(", ")
                )
            }
            Self::DepthExceeded { limit, offset } => {
                write!(
                    f,
                    "depth-exceeded: byte {offset} is deeper than the limit of {limit}"
                )
            }
            Self::OutputExceeded { limit, emitted } => write!(
                f,
                "output-exceeded: {emitted} bytes exceed the limit of {limit}"
            ),
            Self::BlockLimitExceeded { limit } => {
                write!(f, "block-limit-exceeded: more than {limit} blocks")
            }
        }
    }
}

impl std::error::Error for ExtractionRefusal {}

/// Elements whose end tag HTML makes optional, and which therefore do not count toward the
/// depth bound: a document may leave thousands of them open without nesting. The tag stack still
/// records them, so `extract_traced` still refuses a source that leaves them unclosed.
const OPTIONAL_END_TAG: [&[u8]; 16] = [
    b"p",
    b"li",
    b"dt",
    b"dd",
    b"option",
    b"optgroup",
    b"tr",
    b"td",
    b"th",
    b"thead",
    b"tbody",
    b"tfoot",
    b"rt",
    b"rp",
    b"colgroup",
    b"body",
];

/// Inline formatting elements. Authoring tools leave these unclosed, one more per paragraph, and the
/// HTML parsing algorithm re-opens them ("reconstruct the active formatting elements") rather than
/// treating the pile as structural nesting, so they do not count toward the depth bound either. A real
/// page (solutions.moen.com, 531 `<strong>` opened, 272 deep) was refused whole at the bound and
/// returned no text at all. Block-level nesting is still bounded.
const INLINE_FORMATTING: [&[u8]; 12] = [
    b"b", b"strong", b"i", b"em", b"u", b"s", b"strike", b"small", b"big", b"font", b"tt", b"code",
];

/// Whether an element counts toward the depth bound: it must be neither void, nor one of the
/// elements HTML lets stand unclosed, nor an inline formatting element.
pub fn counts_toward_depth(tag: &[u8]) -> bool {
    !super::scan::is_void_tag(tag)
        && !OPTIONAL_END_TAG.iter().any(|known| super::eqi(tag, known))
        && !INLINE_FORMATTING.iter().any(|known| super::eqi(tag, known))
}

/// One open element: its normalised name, the source byte offset of its start tag, and its
/// depth (1 for the outermost counted element).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenTag {
    pub tag: String,
    pub offset: usize,
    pub depth: usize,
}

/// One extracted text run, in source order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TracedBlock {
    /// The run's text with character references decoded, exactly as the scanner's text branch
    /// decodes them.
    pub text: String,
    /// Source byte offset of the run's first character.
    pub start: usize,
    /// Source byte offset one past the run's last character.
    pub end: usize,
    /// Open elements enclosing the run, counted as the depth bound counts (see
    /// [`counts_toward_depth`]); 0 at the top level.
    pub depth: usize,
}

/// The bounded extraction state: an explicit open/close stack, an output budget, and a log of
/// every refusal raised. `open`, `close`, `push_block` and `finish` are the whole interface and
/// every one of them returns `Result`.
#[derive(Debug, Clone)]
pub struct BoundedExtraction {
    bounds: ExtractionBounds,
    open: Vec<OpenTag>,
    nesting: usize,
    blocks: Vec<TracedBlock>,
    refusals: Vec<ExtractionRefusal>,
    output_bytes: usize,
}

/// The depth half of [`BoundedExtraction`] for the streaming scanner: the same open/close
/// and refusal decisions, with element names held as byte ranges of the source instead of
/// owned strings, and no refusal log. O(1) per tag, no allocation beyond the stack.
#[derive(Debug)]
pub(crate) struct DepthGate {
    max_depth: usize,
    open: Vec<(usize, usize)>,
    nesting: usize,
}

impl DepthGate {
    pub(crate) fn new(bounds: ExtractionBounds) -> Self {
        Self {
            max_depth: bounds.max_depth,
            open: Vec::new(),
            nesting: 0,
        }
    }

    /// Mirrors [`BoundedExtraction::open`]: `false` exactly when that call refuses.
    pub(crate) fn open(&mut self, src: &[u8], name: (usize, usize)) -> bool {
        let counted = counts_toward_depth(&src[name.0..name.1]);
        if counted && self.nesting >= self.max_depth {
            return false;
        }
        if counted {
            self.nesting += 1;
        }
        self.open.push(name);
        true
    }

    /// Mirrors [`BoundedExtraction::close`]: pops only a case-insensitively matching
    /// innermost element; a refused close leaves the stack as it was.
    pub(crate) fn close(&mut self, src: &[u8], name: (usize, usize)) {
        let Some(&(start, end)) = self.open.last() else {
            return;
        };
        let innermost = &src[start..end];
        if !innermost.eq_ignore_ascii_case(&src[name.0..name.1]) {
            return;
        }
        self.open.pop();
        if counts_toward_depth(innermost) {
            self.nesting = self.nesting.saturating_sub(1);
        }
    }
}

impl BoundedExtraction {
    pub fn new(bounds: ExtractionBounds) -> Self {
        Self {
            bounds,
            open: Vec::new(),
            nesting: 0,
            blocks: Vec::new(),
            refusals: Vec::new(),
            output_bytes: 0,
        }
    }

    pub fn bounds(&self) -> ExtractionBounds {
        self.bounds
    }

    /// Number of elements currently open, counted or not.
    pub fn depth(&self) -> usize {
        self.open.len()
    }

    /// Nesting depth against the bound: the open elements whose end tag HTML requires.
    pub fn nesting_depth(&self) -> usize {
        self.nesting
    }

    /// The open stack, outermost first.
    pub fn open_stack(&self) -> &[OpenTag] {
        &self.open
    }

    /// Every refusal raised so far, in the order raised.
    pub fn refusals(&self) -> &[ExtractionRefusal] {
        &self.refusals
    }

    /// Blocks emitted so far, in source order.
    pub fn blocks(&self) -> &[TracedBlock] {
        &self.blocks
    }

    /// Bytes of block text emitted so far.
    pub fn output_bytes(&self) -> usize {
        self.output_bytes
    }

    /// Push one element. Refuses [`ExtractionRefusal::DepthExceeded`] when this element would
    /// make the nesting depth exceed `max_depth`; the refused element is not pushed. Elements
    /// HTML lets stand unclosed are pushed without counting (see [`counts_toward_depth`]).
    pub fn open(&mut self, tag: &[u8], offset: usize) -> Result<OpenTag, ExtractionRefusal> {
        let counted = counts_toward_depth(tag);
        if counted && self.nesting >= self.bounds.max_depth {
            let refusal = ExtractionRefusal::DepthExceeded {
                limit: self.bounds.max_depth,
                offset,
            };
            self.refusals.push(refusal.clone());
            return Err(refusal);
        }
        if counted {
            self.nesting += 1;
        }
        let entry = OpenTag {
            tag: String::from_utf8_lossy(tag).into_owned(),
            offset,
            depth: self.nesting,
        };
        self.open.push(entry.clone());
        Ok(entry)
    }

    /// Pop the element the end tag names. Refuses
    /// [`ExtractionRefusal::UnexpectedClose`] on an empty stack and
    /// [`ExtractionRefusal::MismatchedClose`] when the innermost open element is a different tag;
    /// in both cases the stack is left as it was.
    pub fn close(&mut self, tag: &[u8], offset: usize) -> Result<OpenTag, ExtractionRefusal> {
        let refusal = match self.open.last() {
            None => Some(ExtractionRefusal::UnexpectedClose {
                tag: String::from_utf8_lossy(tag).into_owned(),
                offset,
            }),
            Some(innermost) if !innermost.tag.as_bytes().eq_ignore_ascii_case(tag) => {
                Some(ExtractionRefusal::MismatchedClose {
                    expected: innermost.tag.clone(),
                    found: String::from_utf8_lossy(tag).into_owned(),
                    offset,
                })
            }
            Some(_) => None,
        };
        match refusal {
            Some(refusal) => {
                self.refusals.push(refusal.clone());
                Err(refusal)
            }
            None => {
                let popped = self
                    .open
                    .pop()
                    .expect("a matched close implies a non-empty stack");
                if counts_toward_depth(popped.tag.as_bytes()) {
                    self.nesting = self.nesting.saturating_sub(1);
                }
                Ok(popped)
            }
        }
    }

    /// Emit one text run covering source bytes `start..end`, at the current depth. Refuses
    /// [`ExtractionRefusal::BlockLimitExceeded`] or [`ExtractionRefusal::OutputExceeded`] rather
    /// than emitting a partial block.
    pub fn push_block(
        &mut self,
        text: &str,
        start: usize,
        end: usize,
    ) -> Result<&TracedBlock, ExtractionRefusal> {
        let emitted = self.output_bytes.saturating_add(text.len());
        let refusal = if self.blocks.len() >= self.bounds.max_blocks {
            Some(ExtractionRefusal::BlockLimitExceeded {
                limit: self.bounds.max_blocks,
            })
        } else if emitted > self.bounds.max_output_bytes {
            Some(ExtractionRefusal::OutputExceeded {
                limit: self.bounds.max_output_bytes,
                emitted,
            })
        } else {
            None
        };
        if let Some(refusal) = refusal {
            self.refusals.push(refusal.clone());
            return Err(refusal);
        }
        self.output_bytes = emitted;
        self.blocks.push(TracedBlock {
            text: text.to_string(),
            start,
            end,
            depth: self.nesting,
        });
        Ok(self.blocks.last().expect("a block was just pushed"))
    }

    /// The extracted blocks, in source order. Refuses
    /// [`ExtractionRefusal::UnclosedElements`] if any element is still open.
    pub fn finish(self) -> Result<Vec<TracedBlock>, ExtractionRefusal> {
        if !self.open.is_empty() {
            let refusal = ExtractionRefusal::UnclosedElements {
                open: self.open.iter().map(|entry| entry.tag.clone()).collect(),
            };
            return Err(refusal);
        }
        Ok(self.blocks)
    }

    /// The blocks and every refusal raised, for a caller that records refusals instead of
    /// refusing the whole extraction.
    pub fn into_parts(self) -> (Vec<TracedBlock>, Vec<ExtractionRefusal>) {
        (self.blocks, self.refusals)
    }
}

/// Walk one HTML source with the scanner's own byte helpers and return its text runs in source
/// order, each with its byte span and nesting depth.
///
/// Strict about the stack: a malformed end tag, an element left open at end of source, a depth
/// overflow and an output overflow each return their named refusal. Comments, doctypes and
/// processing instructions are skipped, and `script`/`style` bodies are skipped verbatim as the
/// production scan skips them.
pub fn extract_traced(
    html: &str,
    bounds: ExtractionBounds,
) -> Result<Vec<TracedBlock>, ExtractionRefusal> {
    use super::scan;

    let b = html.as_bytes();
    let n = b.len();
    let mut state = BoundedExtraction::new(bounds);
    let mut i = 0usize;
    while i < n {
        if b[i] != b'<' {
            let start = i;
            while i < n && b[i] != b'<' {
                i += 1;
            }
            // Byte offsets come from this same slice, so the ranges are char boundaries.
            let text = super::decode_entities(&html[start..i]);
            if !text.trim().is_empty() {
                state.push_block(&text, start, i)?;
            }
            continue;
        }
        if i + 3 < n && &b[i + 1..i + 4] == b"!--" {
            i = super::find(b, i + 4, b"-->").map_or(n, |end| end + 3);
            continue;
        }
        if i + 1 < n && (b[i + 1] == b'!' || b[i + 1] == b'?') {
            i = super::memchr(b, i, b'>').map_or(n, |end| end + 1);
            continue;
        }
        let close = i + 1 < n && b[i + 1] == b'/';
        let name_start = i + if close { 2 } else { 1 };
        if !b.get(name_start).is_some_and(u8::is_ascii_alphabetic) {
            i += 1;
            continue;
        }
        let mut j = name_start;
        while j < n && !b[j].is_ascii_whitespace() && !matches!(b[j], b'>' | b'/') {
            j += 1;
        }
        let tag = &b[name_start..j.min(n)];
        let normalised = tag
            .iter()
            .any(u8::is_ascii_uppercase)
            .then(|| tag.to_ascii_lowercase());
        let tag = normalised.as_deref().unwrap_or(tag);
        let Some(tag_close) = scan::tag_end(b, j) else {
            // An unterminated start tag ends the source with the stack as it stands.
            break;
        };
        let self_close = tag_close > name_start && b[tag_close - 1] == b'/';
        i = tag_close + 1;

        if close {
            state.close(tag, name_start)?;
            continue;
        }
        if self_close || scan::is_void_tag(tag) {
            continue;
        }
        state.open(tag, name_start)?;
        if super::eqi(tag, b"script") || super::eqi(tag, b"style") {
            let end_tag: &[u8] = if super::eqi(tag, b"script") {
                b"</script"
            } else {
                b"</style"
            };
            // An unterminated raw-text element stays open, so `finish` refuses it.
            let Some(body_end) = scan::rawtext_end(b, i, end_tag) else {
                break;
            };
            state.close(tag, body_end)?;
            i = super::find(b, body_end, b">").map_or(n, |end| end + 1);
        }
    }
    state.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `DepthGate` must make `BoundedExtraction`'s decisions on every open and close, including
    /// mismatched and unexpected closes, uncounted elements and the depth bound.
    #[test]
    fn depth_gate_matches_bounded_extraction() {
        let src = b"div DIV p span li br td x";
        let names: Vec<(usize, usize)> = {
            let mut at = 0;
            src.split(|b| *b == b' ')
                .map(|word| {
                    let range = (at, at + word.len());
                    at += word.len() + 1;
                    range
                })
                .collect()
        };
        // (open?, name index): closes of the wrong name, of nothing, and past the bound.
        let ops: &[(bool, usize)] = &[
            (false, 0),
            (true, 0),
            (true, 2),
            (false, 3),
            (true, 3),
            (true, 4),
            (true, 5),
            (false, 1),
            (false, 2),
            (false, 3),
            (true, 6),
            (true, 7),
            (true, 0),
            (true, 1),
            (false, 7),
            (false, 6),
            (false, 1),
            (false, 1),
            (true, 2),
            (true, 2),
            (true, 2),
            (false, 2),
            (false, 0),
            (false, 0),
        ];
        let bounds = ExtractionBounds {
            max_depth: 4,
            ..ExtractionBounds::default()
        };
        let mut gate = DepthGate::new(bounds);
        let mut state = BoundedExtraction::new(bounds);
        for (step, &(open, index)) in ops.iter().enumerate() {
            let name = names[index];
            let tag = &src[name.0..name.1];
            if open {
                assert_eq!(
                    gate.open(src, name),
                    state.open(tag, 0).is_ok(),
                    "open at step {step}"
                );
            } else {
                gate.close(src, name);
                let _ = state.close(tag, 0);
            }
            assert_eq!(gate.nesting, state.nesting, "nesting at step {step}");
            let open_names: Vec<&[u8]> = gate.open.iter().map(|&(a, b)| &src[a..b]).collect();
            let state_names: Vec<&[u8]> = state.open.iter().map(|tag| tag.tag.as_bytes()).collect();
            assert_eq!(open_names, state_names, "stack at step {step}");
        }
        assert!(
            state.refusals().len() >= 3,
            "the sequence must exercise refusals"
        );
    }
}
