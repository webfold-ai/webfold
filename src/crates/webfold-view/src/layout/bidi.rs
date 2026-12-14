//! UAX #9 bidirectional reordering of a block's inline atoms, on the real layout path.
//!
//! The atoms of one block form one paragraph. Its text is the logical text of each atom: a
//! [`Word`]'s text, a space, and `U+FFFC` for an atomic inline. `unicode-bidi` resolves the
//! paragraph once (UAX #9 rules P2-P3, X1-X10, W1-W7, N0-N2, I1-I2) with the left-to-right base
//! direction, since this engine does not read `direction` or `dir`. Each line is then put in
//! display order by [`line_order`] (rules L1 and L2): rule L1 is applied here, and rule L2 is the
//! loop of [`visual_order`] over the verified kernels of `proof/extract_algebra.rs`. A word whose
//! characters fall in more than one visual run, or in a reversed run, is split into one word per
//! run, each drawn left to right, so the atoms of a line come out in display order.
//!
//! Rule L3 is applied to every reversed run ([`marks_after_base`]): a combining mark that the
//! reversal put before its base is moved back after it, so the shaper attaches it to the
//! character it applies to. Not applied: rule L4 (mirrored brackets in right-to-left runs); the
//! bundled faces carry no mirroring data.

use super::*;
use crate::html_extract::algebra;
use std::borrow::Cow;
use std::ops::Range;
use unicode_bidi::{BidiClass, BidiInfo, Level};

/// The paragraph text of `atoms`, and the byte range each atom occupies in it. A forced break
/// is not text and gets an empty range.
pub(super) fn paragraph_text(atoms: &[InlineAtom]) -> (String, Vec<Range<usize>>) {
    let mut text = String::new();
    let mut ranges = Vec::with_capacity(atoms.len());
    for atom in atoms {
        let start = text.len();
        match atom {
            InlineAtom::Word(w) => text.push_str(&w.s),
            InlineAtom::Space { .. } => text.push(' '),
            InlineAtom::Replaced(_) | InlineAtom::Box(_) => text.push('\u{FFFC}'),
            InlineAtom::Break(_) => {}
        }
        ranges.push(start..text.len());
    }
    (text, ranges)
}

/// Rule L2 over the resolved levels of one line, through the verified kernels: the passes run from
/// the highest level down to the lowest odd level, each reversing every maximal run of entries at
/// that level or higher (`MoliSpec.Text.passes`, `revRuns`). A line with no right-to-left level is
/// drawn in logical order, the identity (`MoliSpec.Text.l2_no_rtl_identity`). Returns, from the left
/// on screen, the index into `levels` of the character drawn there.
fn visual_order(levels: &[u8]) -> Vec<usize> {
    if !levels.iter().any(|&l| algebra::bidi_is_rtl(l)) {
        return (0..levels.len()).collect();
    }
    // The highest and lowest levels: a scan from the first level (`MoliSpec.Text.maxLevel`).
    let mut max = 0u8;
    let mut min = 0u8;
    if let Some((&first, rest)) = levels.split_first() {
        max = first;
        min = first;
        for &l in rest {
            max = algebra::bidi_level_max(max, l);
            min = algebra::bidi_level_min(min, l);
        }
    }
    let lo = algebra::bidi_lowest_odd(min);
    let mut order: Vec<(u8, usize)> = levels.iter().copied().zip(0..).collect();
    let mut k = max;
    while k >= 1 && algebra::bidi_pass_runs(lo, k) {
        reverse_runs(&mut order, k);
        k -= 1;
    }
    order.into_iter().map(|(_, i)| i).collect()
}

/// One pass of rule L2 (`MoliSpec.Text.revRuns`): every maximal run of entries at level `k` or
/// higher is reversed in place, and the other entries keep their place.
fn reverse_runs(order: &mut Vec<(u8, usize)>, k: u8) {
    let mut out = Vec::with_capacity(order.len());
    let mut i = 0;
    while i < order.len() {
        if algebra::bidi_in_pass(k, order[i].0) {
            let start = i;
            while i < order.len() && algebra::bidi_in_pass(k, order[i].0) {
                i += 1;
            }
            out.extend(order[start..i].iter().rev().copied());
        } else {
            out.push(order[i]);
            i += 1;
        }
    }
    *order = out;
}

/// Rules L1 and L2 for the characters of `span`, a byte range of the paragraph `text`.
///
/// Returns the level of every character of the span after rule L1 (the trailing whitespace and
/// isolate controls of the line, and whitespace before a segment or paragraph separator, take
/// the paragraph level), and the visual order (rule L2) of the characters that are not removed
/// by rule X9. Each entry is an index into the span's characters, left to right on screen.
pub(super) fn line_order(
    info: &BidiInfo<'_>,
    text: &str,
    span: Range<usize>,
) -> (Vec<Level>, Vec<usize>) {
    let para_level = info
        .paragraphs
        .iter()
        .find(|p| p.range.contains(&span.start))
        .map_or(Level::ltr(), |p| p.level);
    let bytes: Vec<usize> = text[span.clone()]
        .char_indices()
        .map(|(off, _)| span.start + off)
        .collect();
    let class = |i: usize| info.original_classes[bytes[i]];
    let mut levels: Vec<Level> = bytes.iter().map(|&b| info.levels[b]).collect();
    // Rule L1, scanning backwards from the end of the line.
    let mut trailing = true;
    for i in (0..bytes.len()).rev() {
        match class(i) {
            BidiClass::S | BidiClass::B => {
                levels[i] = para_level;
                trailing = true;
            }
            BidiClass::WS
            | BidiClass::FSI
            | BidiClass::LRI
            | BidiClass::RLI
            | BidiClass::PDI
            | BidiClass::BN
            | BidiClass::LRE
            | BidiClass::RLE
            | BidiClass::LRO
            | BidiClass::RLO
            | BidiClass::PDF
                if trailing =>
            {
                levels[i] = para_level;
            }
            _ => trailing = false,
        }
    }
    // Rule X9: the embedding and override controls and boundary-neutral characters are not
    // displayed and take no part in rule L2.
    let kept: Vec<usize> = (0..bytes.len())
        .filter(|&i| {
            !matches!(
                class(i),
                BidiClass::BN
                    | BidiClass::LRE
                    | BidiClass::RLE
                    | BidiClass::LRO
                    | BidiClass::RLO
                    | BidiClass::PDF
            )
        })
        .collect();
    let kept_levels: Vec<u8> = kept.iter().map(|&i| levels[i].number()).collect();
    let order = visual_order(&kept_levels)
        .into_iter()
        .map(|k| kept[k])
        .collect();
    (levels, order)
}

/// A visual run being assembled from the characters of one word.
struct Run<'a> {
    word: &'a Word,
    ai: usize,
    /// Byte offset of the run's first and last character in the paragraph text.
    first_byte: usize,
    last_byte: usize,
    /// Span-character index of the last character taken.
    last: usize,
    /// `+1` for a run in logical order, `-1` for a run that rule L2 reversed, `0` while the run
    /// holds one character.
    dir: isize,
    chars: usize,
    s: String,
}

impl Run<'_> {
    /// Appends the next character on screen (span-character index `j`) if it continues this run.
    fn try_push(&mut self, j: usize, byte: usize, ch: char) -> bool {
        let step = j as isize - self.last as isize;
        let continues = if self.chars == 1 {
            step == 1 || step == -1
        } else {
            step == self.dir
        };
        if !continues {
            return false;
        }
        if self.chars == 1 {
            self.dir = step;
        }
        self.last = j;
        self.last_byte = byte;
        self.chars += 1;
        self.s.push(ch);
        true
    }
}

/// Rule L3 for a run that rule L2 reversed: each sequence of combining marks (bidi class NSM)
/// and the base the reversal put after them is reversed again, so the base comes first and its
/// marks follow in logical order. Marks with no base in the run (their base is in another run)
/// keep their place at its end.
fn marks_after_base(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut marks: Vec<char> = Vec::new();
    for c in s.chars() {
        if unicode_bidi::bidi_class(c) == BidiClass::NSM {
            marks.push(c);
        } else {
            out.push(c);
            out.extend(marks.drain(..).rev());
        }
    }
    out.extend(marks);
    out
}

/// The atom a finished run becomes. A run that is the whole word in logical order keeps the
/// atom unchanged; any other run is a new word whose width is measured from its own text, with
/// rule L3 applied when the run is reversed.
fn finish_run<'a>(
    atoms: &'a [InlineAtom],
    ranges: &[Range<usize>],
    text: &str,
    env: &RichEnv<'_>,
    run: Run<'a>,
) -> Cow<'a, InlineAtom> {
    let atom_last = text[..ranges[run.ai].end]
        .char_indices()
        .next_back()
        .map_or(0, |(b, _)| b);
    if run.dir >= 0 && run.first_byte == ranges[run.ai].start && run.last_byte == atom_last {
        return Cow::Borrowed(&atoms[run.ai]);
    }
    let s = if run.dir < 0 {
        marks_after_base(&run.s)
    } else {
        run.s
    };
    let rt = run.word.rt.map(|rt0| RunInfo {
        w: env
            .text
            .advance_spaced(rt0.face, rt0.px as f32, &s, rt0.ls)
            .round() as i64,
        ..rt0
    });
    Cow::Owned(InlineAtom::Word(Word {
        s,
        ink: run.word.ink,
        scale: run.word.scale,
        owner: run.word.owner,
        rt,
        path: run.word.path.clone(),
    }))
}

/// The atoms of one line (`line`: indices into `atoms`, in logical order and contiguous in the
/// paragraph) in display order. A line with no right-to-left character is returned as it is.
pub(super) fn visual_line<'a>(
    atoms: &'a [InlineAtom],
    text: &str,
    info: &BidiInfo<'_>,
    ranges: &[Range<usize>],
    line: &[usize],
    env: &RichEnv<'_>,
) -> Vec<Cow<'a, InlineAtom>> {
    let identity = || line.iter().map(|&ai| Cow::Borrowed(&atoms[ai])).collect();
    let (Some(&first), Some(&last)) = (line.first(), line.last()) else {
        return Vec::new();
    };
    let span = ranges[first].start..ranges[last].end;
    // The (byte, atom) of every span character, in logical order.
    let mut chars: Vec<(usize, usize, char)> = Vec::new();
    for &ai in line {
        let r = &ranges[ai];
        chars.extend(
            text[r.clone()]
                .char_indices()
                .map(|(o, c)| (r.start + o, ai, c)),
        );
    }
    let (levels, order) = line_order(info, text, span);
    debug_assert_eq!(levels.len(), chars.len());
    if !levels.iter().any(|l| algebra::bidi_is_rtl(l.number())) {
        return identity();
    }
    let mut out: Vec<Cow<'a, InlineAtom>> = Vec::with_capacity(line.len());
    let mut run: Option<Run<'a>> = None;
    for &j in &order {
        let (byte, ai, ch) = chars[j];
        let InlineAtom::Word(word) = &atoms[ai] else {
            // A space, an atomic inline: one character, drawn as it is.
            if let Some(r) = run.take() {
                out.push(finish_run(atoms, ranges, text, env, r));
            }
            out.push(Cow::Borrowed(&atoms[ai]));
            continue;
        };
        let continued = run
            .as_mut()
            .is_some_and(|r| r.ai == ai && r.try_push(j, byte, ch));
        if !continued {
            if let Some(r) = run.take() {
                out.push(finish_run(atoms, ranges, text, env, r));
            }
            run = Some(Run {
                word,
                ai,
                first_byte: byte,
                last_byte: byte,
                last: j,
                dir: 0,
                chars: 1,
                s: ch.to_string(),
            });
        }
    }
    if let Some(r) = run.take() {
        out.push(finish_run(atoms, ranges, text, env, r));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFORMANCE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tests/fixtures/text/BidiCharacterTest-16.0.0.txt"
    );

    /// Every vector of the Unicode 16.0.0 `BidiCharacterTest.txt`, run through the same
    /// [`line_order`] the layout uses: the resolved levels (rule L1 applied) and the visual order
    /// (rule L2) of every character that rule X9 does not remove.
    /// The text of each run that `html` paints at the viewport width used by the tests.
    fn drawn_text(html: &str) -> Vec<String> {
        crate::layout::tests::drawn_runs_at(html, 800)
            .into_iter()
            .map(|(s, _)| s)
            .collect()
    }

    /// A right-to-left word between left-to-right words is drawn in display order: its glyphs
    /// come out reversed, and the left-to-right words keep their place.
    #[test]
    fn rtl_word_between_ltr_words_is_drawn_in_display_order() {
        assert_eq!(
            drawn_text("<p>abc \u{5d0}\u{5d1}\u{5d2} def</p>"),
            ["abc", "\u{5d2}\u{5d1}\u{5d0}", "def"]
        );
    }

    /// Two right-to-left words around a left-to-right one: each word is reversed in place.
    #[test]
    fn rtl_words_around_ltr_word_each_reverse_in_place() {
        assert_eq!(
            drawn_text("<p>\u{5d0}\u{5d1} cd \u{5d2}\u{5d3}</p>"),
            ["\u{5d1}\u{5d0}", "cd", "\u{5d3}\u{5d2}"]
        );
    }

    /// An override control reverses a Latin run inside one word, and the surrounding characters
    /// are split into their own runs at the level boundary.
    #[test]
    fn override_control_splits_word_into_display_order_runs() {
        assert_eq!(
            drawn_text("<p>x\u{202e}abc\u{202c}y</p>"),
            ["x", "cba", "y"]
        );
    }

    /// Rule L3: in a reversed run a combining mark stays after its base, so the shaper attaches
    /// it to the character it was written on, under an override and in Hebrew.
    #[test]
    fn a_combining_mark_follows_its_base_in_a_reversed_run() {
        assert_eq!(
            drawn_text("<p>x\u{202e}a\u{301}b\u{202c}y</p>"),
            ["x", "ba\u{301}", "y"]
        );
        assert_eq!(
            drawn_text("<p>\u{5d0}\u{5b8}\u{5d1}</p>"),
            ["\u{5d1}\u{5d0}\u{5b8}"]
        );
        assert_eq!(
            drawn_text("<p>\u{5d0}\u{5b8}\u{5c1}\u{5d1}\u{5bc}</p>"),
            ["\u{5d1}\u{5bc}\u{5d0}\u{5b8}\u{5c1}"]
        );
    }

    /// Plain left-to-right text takes the unchanged path: one run per word.
    #[test]
    fn ltr_text_keeps_one_run_per_word() {
        assert_eq!(
            drawn_text("<p>hello brave world</p>"),
            ["hello", "brave", "world"]
        );
    }

    #[test]
    fn bidi_character_test_vectors_all_pass() {
        let data = std::fs::read_to_string(CONFORMANCE).expect("BidiCharacterTest fixture");
        let mut vectors = 0usize;
        let mut failures: Vec<String> = Vec::new();
        for line in data.lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = line.split(';').collect();
            assert_eq!(fields.len(), 5, "malformed vector: {line}");
            let text: String = fields[0]
                .split_whitespace()
                .map(|h| char::from_u32(u32::from_str_radix(h, 16).expect("hex")).expect("scalar"))
                .collect();
            let para = match fields[1] {
                "0" => Some(Level::ltr()),
                "1" => Some(Level::rtl()),
                _ => None,
            };
            let info = BidiInfo::new(&text, para);
            let expected_para: u8 = fields[2].parse().expect("paragraph level");
            let (levels, order) = line_order(&info, &text, 0..text.len());
            let want_levels: Vec<&str> = fields[3].split_whitespace().collect();
            let want_order: Vec<usize> = fields[4]
                .split_whitespace()
                .map(|n| n.parse().expect("index"))
                .collect();
            vectors += 1;
            let para_ok = info.paragraphs[0].level.number() == expected_para;
            let levels_ok = want_levels.len() == levels.len()
                && want_levels
                    .iter()
                    .zip(&levels)
                    .all(|(w, got)| *w == "x" || w.parse::<u8>().ok() == Some(got.number()));
            if !para_ok || !levels_ok || order != want_order {
                failures.push(line.to_string());
            }
        }
        assert!(
            vectors > 90_000,
            "fixture holds the full vector set, got {vectors}"
        );
        assert!(
            failures.is_empty(),
            "{} of {vectors} vectors fail; first: {:?}",
            failures.len(),
            failures.first()
        );
    }
}
