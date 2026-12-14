// Copyright 2026 TWN Group Pty Ltd
//! The bundled font set and the font policy.
//!
//! # Font policy
//!
//! * **The renderer never reads a host font.** There is no `fontconfig`, no directory scan and
//!   no `std::fs` call anywhere on the paint path: every glyph comes from the twelve TrueType
//!   files compiled into the binary (`assets/fonts/`, subsets of Liberation Fonts 2.1.5 under
//!   the SIL OFL 1.1; see `THIRD-PARTY-NOTICES.md`). Hence the same page renders with the same
//!   glyph shapes on every host, whatever is installed there.
//! * **`font-family` is resolved only against the bundle.** Each name in the CSS list is
//!   lower-cased, unquoted and looked up in a fixed alias table (e.g. `arial`, `helvetica`,
//!   `system-ui` and `sans-serif` -> Sans; `times new roman`, `georgia`, `serif` -> Serif;
//!   `courier new`, `consolas`, `monospace` -> Mono). Unknown names are skipped, exactly as a
//!   browser skips an uninstalled font. If the whole list is exhausted the default family
//!   (Serif, the browsers' standard font) is used.
//! * **Weight and style** map to the four faces per family: weight `>= 600` is Bold, any
//!   `italic`/`oblique` is the real Italic face (no synthetic slant, no synthetic bold).
//! * **Coverage** is Basic Latin, Latin-1, a few Latin Extended-A letters and common
//!   punctuation/arrows. Anything else renders as the font's `.notdef` box (deterministic
//!   "tofu"), never as a fallback to a host font.
//! * **Shaping:** every run is shaped once by [`super::shape`]: GSUB `ccmp`/`rlig`/`liga`
//!   ligatures (`liga` and `clig` only at zero letter-spacing), GPOS `kern` pairs (skipping
//!   the glyphs a lookup ignores), GPOS `mark` attachment of combining marks, and letter-spacing
//!   once per cluster. Measurement, painting and PDF output all read that one run. There are no
//!   complex scripts and no bidi shaping; the mono faces have no Latin ligatures and no kerning,
//!   as a monospace face should not.

use super::font::{Font, FontError};
use super::shape::{shape, ShapedRun};

/// Index of a face inside a [`FontBook`].
pub type FaceId = u8;

/// The three bundled families.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Sans,
    Serif,
    Mono,
}

/// One face of the book.
#[derive(Debug, Clone)]
pub struct Face {
    pub font: Font,
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
}

/// Rounded vertical text metrics for one face at one pixel size, in CSS px.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineMetrics {
    pub ascent: i64,
    pub descent: i64,
    pub line_gap: i64,
}

/// A set of faces. Face `i` is `family * 4 + (bold ? 1 : 0) + (italic ? 2 : 0)` for the bundled
/// book.
#[derive(Debug, Clone)]
pub struct FontBook {
    faces: Vec<Face>,
}

/// Family aliases, in the order checked. Unknown names fall through.
fn family_of(name: &str) -> Option<Family> {
    Some(match name {
        "sans-serif" | "arial" | "helvetica" | "helvetica neue" | "liberation sans" | "arimo"
        | "system-ui" | "ui-sans-serif" | "-apple-system" | "blinkmacsystemfont" | "segoe ui"
        | "roboto" | "inter" | "verdana" | "tahoma" | "trebuchet ms" | "calibri" | "open sans"
        | "lato" | "webfold sans" | "emoji" => Family::Sans,
        "serif" | "times" | "times new roman" | "liberation serif" | "tinos" | "georgia"
        | "ui-serif" | "cambria" | "palatino" | "garamond" | "webfold serif" => Family::Serif,
        "monospace" | "ui-monospace" | "courier" | "courier new" | "liberation mono"
        | "cousine" | "consolas" | "menlo" | "monaco" | "sf mono" | "dejavu sans mono"
        | "lucida console" | "webfold mono" => Family::Mono,
        _ => return None,
    })
}

impl FontBook {
    /// Build a book from `(family, bold, italic, ttf bytes)` entries. The slot order is
    /// whatever the caller passes; [`FontBook::resolve`] searches by attributes.
    pub fn from_faces(
        entries: &[(Family, bool, bool, &'static [u8])],
    ) -> Result<FontBook, FontError> {
        let mut faces = Vec::with_capacity(entries.len());
        for (family, bold, italic, data) in entries {
            faces.push(Face {
                font: Font::parse(data)?,
                family: *family,
                bold: *bold,
                italic: *italic,
            });
        }
        Ok(FontBook { faces })
    }

    /// The bundled book. `None` when the `bundled-fonts` feature is off (or, impossibly, when a
    /// bundled file fails to parse; the unit tests parse every one).
    pub fn bundled() -> Option<&'static FontBook> {
        #[cfg(feature = "bundled-fonts")]
        {
            static BOOK: std::sync::OnceLock<Option<FontBook>> = std::sync::OnceLock::new();
            BOOK.get_or_init(|| {
                use Family::*;
                FontBook::from_faces(&[
                    (
                        Sans,
                        false,
                        false,
                        include_bytes!("../../../../../assets/fonts/webfold-sans-regular.ttf"),
                    ),
                    (
                        Sans,
                        true,
                        false,
                        include_bytes!("../../../../../assets/fonts/webfold-sans-bold.ttf"),
                    ),
                    (
                        Sans,
                        false,
                        true,
                        include_bytes!("../../../../../assets/fonts/webfold-sans-italic.ttf"),
                    ),
                    (
                        Sans,
                        true,
                        true,
                        include_bytes!("../../../../../assets/fonts/webfold-sans-bolditalic.ttf"),
                    ),
                    (
                        Serif,
                        false,
                        false,
                        include_bytes!("../../../../../assets/fonts/webfold-serif-regular.ttf"),
                    ),
                    (
                        Serif,
                        true,
                        false,
                        include_bytes!("../../../../../assets/fonts/webfold-serif-bold.ttf"),
                    ),
                    (
                        Serif,
                        false,
                        true,
                        include_bytes!("../../../../../assets/fonts/webfold-serif-italic.ttf"),
                    ),
                    (
                        Serif,
                        true,
                        true,
                        include_bytes!("../../../../../assets/fonts/webfold-serif-bolditalic.ttf"),
                    ),
                    (
                        Mono,
                        false,
                        false,
                        include_bytes!("../../../../../assets/fonts/webfold-mono-regular.ttf"),
                    ),
                    (
                        Mono,
                        true,
                        false,
                        include_bytes!("../../../../../assets/fonts/webfold-mono-bold.ttf"),
                    ),
                    (
                        Mono,
                        false,
                        true,
                        include_bytes!("../../../../../assets/fonts/webfold-mono-italic.ttf"),
                    ),
                    (
                        Mono,
                        true,
                        true,
                        include_bytes!("../../../../../assets/fonts/webfold-mono-bolditalic.ttf"),
                    ),
                ])
                .ok()
            })
            .as_ref()
        }
        #[cfg(not(feature = "bundled-fonts"))]
        {
            None
        }
    }

    pub fn len(&self) -> usize {
        self.faces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    pub fn face(&self, id: FaceId) -> Option<&Face> {
        self.faces.get(id as usize)
    }

    /// Resolve a CSS `font-family` list (see the module docs for the policy) plus weight and
    /// style to a face. Always returns a valid id for a non-empty book.
    pub fn resolve(&self, family_list: &str, weight: u16, italic: bool) -> FaceId {
        let mut fam = Family::Serif;
        for name in family_list.split(',') {
            let n = name
                .trim()
                .trim_matches(|c| c == '"' || c == '\'')
                .trim()
                .to_ascii_lowercase();
            if let Some(f) = family_of(&n) {
                fam = f;
                break;
            }
        }
        self.pick(fam, weight >= 600, italic)
    }

    /// The face for an exact `(family, bold, italic)`; the nearest (regular upright of the
    /// family, then face 0) when the book lacks it.
    pub fn pick(&self, family: Family, bold: bool, italic: bool) -> FaceId {
        let find = |b: bool, i: bool| {
            self.faces
                .iter()
                .position(|f| f.family == family && f.bold == b && f.italic == i)
        };
        find(bold, italic)
            .or_else(|| find(bold, false))
            .or_else(|| find(false, false))
            .unwrap_or(0) as FaceId
    }

    /// Iterate the code points that are drawn: tabs count as spaces; other control characters,
    /// zero-width marks and bidi controls are dropped.
    pub fn glyph_chars(text: &str) -> impl Iterator<Item = char> + '_ {
        text.chars().filter_map(|c| match c {
            '\t' => Some(' '),
            '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '\u{00AD}' => None,
            // Bidi marks and embedding/override/isolate controls: never drawn (UAX #9 X9).
            '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => None,
            c if (c as u32) < 0x20 || c == '\u{7F}' => None,
            c => Some(c),
        })
    }

    /// A whole CSS px size in 1/64 px. It saturates instead of overflowing: a size past
    /// `u64::MAX / 64` px is `u64::MAX`, which the shaper clamps to the largest size its kernels
    /// take, never a product that wrapped to a small size.
    pub fn size64(px: i64) -> u64 {
        (px.max(0) as u64).saturating_mul(64)
    }

    /// The shaped run of `text` in face `id` (see [`super::shape`]): `size64` is the size and
    /// `ls64` the letter-spacing, both in 1/64 CSS px. An unknown face gives an empty run.
    pub fn shape_run(&self, id: FaceId, size64: u64, text: &str, ls64: i64) -> ShapedRun {
        match self.face(id) {
            Some(face) => shape(&face.font, text, size64, ls64),
            None => ShapedRun {
                glyphs: Vec::new(),
                width: 0,
            },
        }
    }

    /// Advance width of `text` in CSS px at `px`: the width of its shaped run (glyph advances,
    /// kerning and mark placement; no letter-spacing).
    pub fn advance(&self, id: FaceId, px: f32, text: &str) -> f32 {
        self.advance_spaced(id, px, text, 0)
    }

    /// Advance width of `text` in CSS px at `px` with `ls` CSS px of letter-spacing, from the
    /// same shaped run that paints it.
    pub fn advance_spaced(&self, id: FaceId, px: f32, text: &str, ls: i64) -> f32 {
        let size64 = (px.max(0.0) * 64.0).round() as u64;
        self.shape_run(id, size64, text, ls.saturating_mul(64))
            .width as f32
            / 64.0
    }

    /// Ascent/descent/line-gap rounded to whole CSS px at `px`.
    pub fn line_metrics(&self, id: FaceId, px: f32) -> LineMetrics {
        let Some(face) = self.face(id) else {
            return LineMetrics {
                ascent: 0,
                descent: 0,
                line_gap: 0,
            };
        };
        let (a, d, g) = face.font.vertical_metrics();
        let s = px / face.font.units_per_em() as f32;
        LineMetrics {
            ascent: (a as f32 * s).round() as i64,
            descent: (-(d as f32) * s).round() as i64,
            line_gap: (g as f32 * s).round() as i64,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_huge_px_size_saturates_instead_of_wrapping() {
        assert_eq!(FontBook::size64(16), 16 * 64);
        assert_eq!(FontBook::size64(-3), 0);
        // 2^58 px is 2^64 in 1/64 px: a plain product wraps to a zero size and an empty run.
        let huge = 1i64 << 58;
        assert_eq!(FontBook::size64(huge), u64::MAX);
        assert_eq!(FontBook::size64(i64::MAX), u64::MAX);
        let book = FontBook::bundled().expect("bundled fonts");
        let sans = book.resolve("sans-serif", 400, false);
        let run = book.shape_run(sans, FontBook::size64(huge), "a", 0);
        assert!(run.width > 0, "the run keeps its advance");
        assert_eq!(run, book.shape_run(sans, u64::MAX, "a", 0));
    }

    fn book() -> &'static FontBook {
        FontBook::bundled().expect("bundled fonts are compiled in by default")
    }

    #[test]
    fn all_twelve_bundled_faces_parse_with_sane_metrics() {
        let b = book();
        assert_eq!(b.len(), 12);
        for id in 0..12u8 {
            let f = b.face(id).expect("face");
            assert_eq!(f.font.units_per_em(), 2048);
            let (a, d, _) = f.font.vertical_metrics();
            assert!(a > 1500 && d < -300, "ascent {a} descent {d}");
            assert!(f.font.num_glyphs() > 200);
        }
        assert!(b.face(12).is_none());
    }

    #[test]
    fn resolve_follows_the_alias_table_and_defaults_to_serif() {
        let b = book();
        let fam = |s: &str| b.face(b.resolve(s, 400, false)).unwrap().family;
        assert_eq!(fam("Arial, sans-serif"), Family::Sans);
        assert_eq!(fam("'Helvetica Neue', Helvetica"), Family::Sans);
        assert_eq!(fam("system-ui"), Family::Sans);
        assert_eq!(fam("Georgia, serif"), Family::Serif);
        assert_eq!(fam("\"Courier New\", monospace"), Family::Mono);
        assert_eq!(fam("ui-monospace"), Family::Mono);
        // Unknown names are skipped, the next known one wins, an exhausted list is serif.
        assert_eq!(fam("NoSuchFont, Arial"), Family::Sans);
        assert_eq!(fam("NoSuchFont"), Family::Serif);
        assert_eq!(fam(""), Family::Serif);
        // Case-insensitive.
        assert_eq!(fam("ARIAL"), Family::Sans);
    }

    #[test]
    fn weight_and_style_pick_the_matching_face() {
        let b = book();
        let f = |w, i| b.face(b.resolve("sans-serif", w, i)).unwrap();
        assert!(!f(400, false).bold && !f(400, false).italic);
        assert!(f(600, false).bold && f(700, false).bold && !f(599, false).bold);
        assert!(f(400, true).italic && !f(400, true).bold);
        assert!(f(700, true).bold && f(700, true).italic);
    }

    #[test]
    fn advances_are_proportional_for_sans_and_fixed_for_mono() {
        let b = book();
        let sans = b.resolve("sans-serif", 400, false);
        let mono = b.resolve("monospace", 400, false);
        let (wi, ww) = (b.advance(sans, 16.0, "i"), b.advance(sans, 16.0, "W"));
        assert!(ww > wi * 2.0, "W {ww} is much wider than i {wi}");
        let (mi, mw) = (b.advance(mono, 16.0, "i"), b.advance(mono, 16.0, "W"));
        assert_eq!(mi, mw, "monospace advance is constant");
        // Liberation Sans is metric-compatible with Arial: 'A' is 1366/2048 em.
        let a16 = b.advance(sans, 2048.0, "A");
        assert!((a16 - 1366.0).abs() < 1.0, "A advance {a16}");
        // Width scales linearly with size and adds up over the string.
        let s = b.advance(sans, 10.0, "abc");
        let parts =
            b.advance(sans, 10.0, "a") + b.advance(sans, 10.0, "b") + b.advance(sans, 10.0, "c");
        assert!((s - parts).abs() < 1e-4);
        assert!((b.advance(sans, 20.0, "abc") - 2.0 * s).abs() < 1e-3);
    }

    #[test]
    fn glyph_lookup_and_notdef() {
        let f = &book().face(0).unwrap().font;
        assert_ne!(f.glyph_index('A'), 0);
        assert_ne!(f.glyph_index('\u{2022}'), 0, "bullet is bundled");
        assert_eq!(f.glyph_index('\u{4e2d}'), 0, "CJK is not: .notdef");
        assert_eq!(
            f.glyph_index('\u{1F600}'),
            0,
            "astral plane is not: .notdef"
        );
        assert!(f.advance_units(f.glyph_index(' ')) > 0);
        assert!(
            f.outline(f.glyph_index(' ')).is_none(),
            "space has no outline"
        );
    }

    #[test]
    fn control_characters_are_not_drawn_and_tabs_are_spaces() {
        let drawn: String = FontBook::glyph_chars("a\tb\u{0}\u{200B}c\n").collect();
        assert_eq!(drawn, "a bc");
    }

    /// The advance the pre-kerning code computed: per-glyph `hmtx` sum, nothing else.
    fn unkerned_sum(b: &FontBook, id: FaceId, px: f32, text: &str) -> f32 {
        let face = b.face(id).unwrap();
        let upem = face.font.units_per_em() as f32;
        let mut total = 0.0f32;
        for ch in FontBook::glyph_chars(text) {
            let gid = face.font.glyph_index(ch);
            total += face.font.advance_units(gid) as f32 * px / upem;
        }
        total
    }

    #[test]
    fn bundled_faces_carry_liberation_kerning() {
        // Pair values from the legacy `kern` tables of the Liberation 2.1.5 sources (read
        // with fontTools), which the subsets' GPOS `kern` lookups must reproduce.
        // Faces are ordered sans, serif, mono × regular, bold, italic, bold italic.
        const PAIRS: [(char, char); 6] = [
            ('A', 'V'),
            ('T', 'o'),
            ('W', 'a'),
            ('Y', 'o'),
            ('V', 'A'),
            ('A', 'A'),
        ];
        const EXPECTED: [[i16; 6]; 8] = [
            [-152, -227, -76, -188, -152, 0],
            [-152, -152, -76, -152, -152, 0],
            [-113, -188, -37, -113, -113, 0],
            [-152, -76, -37, -76, -152, 0],
            [-264, -143, -164, -205, -264, 0],
            [-264, -188, -113, -227, -264, 0],
            [-102, -188, -188, -188, -152, 0],
            [-152, -188, -152, -227, -152, 0],
        ];
        let b = book();
        for id in 0..12u8 {
            let f = &b.face(id).unwrap().font;
            let got: Vec<i16> = PAIRS
                .iter()
                .map(|(l, r)| f.pair_adjust_units(f.glyph_index(*l), f.glyph_index(*r)))
                .collect();
            let want = EXPECTED
                .get(usize::from(id))
                .map_or(&[0i16; 6][..], |row| &row[..]);
            assert_eq!(got, want, "face {id}");
        }
        // Monospace faces are never kerned, so their advance is the per-glyph sum.
        let text = "AV To Wa Yo Hello, world!";
        // Advances are rounded to 1/64 px per glyph (`MoliSpec.Shaping.scaleN`), so the sum
        // differs from the exact float sum by at most half a unit per glyph.
        let slack = text.chars().count() as f32 / 128.0;
        for id in 8..12u8 {
            let got = b.advance(id, 16.0, text);
            let want = unkerned_sum(b, id, 16.0, text);
            assert!((got - want).abs() <= slack, "face {id}: {got} vs {want}");
        }
        assert!(b.advance(0, 16.0, text) < unkerned_sum(b, 0, 16.0, text));
    }

    #[test]
    fn kerned_pair_shrinks_advance_and_unkerned_pair_does_not() {
        // Liberation Sans kerns AV by -152/2048 em; the same value is put in a synthetic kern
        // table over the bundled glyphs with their own kerning removed, so it is the only source.
        let base = crate::render::font::tests::unkerned_sans_bytes();
        let probe = Font::parse(base).unwrap();
        let (a, v) = (probe.glyph_index('A'), probe.glyph_index('V'));
        let kern = crate::render::font::tests::kern_table(&[(a, v, -152)]);
        let data = crate::render::font::tests::with_table(base, b"kern", &kern);
        let b = FontBook::from_faces(&[(Family::Sans, false, false, data)]).unwrap();

        let px = 16.0f32;
        let plain = b.advance(0, px, "A") + b.advance(0, px, "V");
        let kerned = b.advance(0, px, "AV");
        let expected_shift = -152.0 * px / 2048.0;
        assert!(
            (kerned - (plain + expected_shift)).abs() < 1e-4,
            "AV {kerned} vs {plain} + {expected_shift}"
        );
        assert!(kerned < plain);
        // Unkerned pairs and the reversed order are unchanged.
        assert_eq!(
            b.advance(0, px, "VA"),
            b.advance(0, px, "V") + b.advance(0, px, "A")
        );
        assert_eq!(b.advance(0, px, "AA"), b.advance(0, px, "A") * 2.0);
        // "AVAV" has two AV pairs (the VA pair is unkerned), so its kern shift is applied twice.
        let quad = b.advance(0, px, "AVAV");
        assert!((quad - 2.0 * kerned).abs() < 1e-3, "AVAV {quad}");
    }

    #[test]
    fn glyph_rasterisation_is_anti_aliased_and_repeatable() {
        let f = &book().face(0).unwrap().font;
        let gid = f.glyph_index('O');
        let m = f.raster_glyph(gid, 32.0, 0.0).expect("O has an outline");
        assert_eq!(
            m,
            f.raster_glyph(gid, 32.0, 0.0).unwrap(),
            "same input, same mask"
        );
        assert!(m.alpha.iter().any(|a| *a == 255), "solid interior pixels");
        assert!(
            m.alpha.iter().any(|a| (1..255).contains(a)),
            "anti-aliased edge pixels"
        );
        // The counter of the O is empty: the centre pixel is uncovered.
        let (cx, cy) = (m.w as usize / 2, m.h as usize / 2);
        assert!(m.alpha[cy * m.w as usize + cx] < 16);
        // A different sub-pixel phase gives a different mask; a bigger size a bigger one.
        assert_ne!(m.alpha, f.raster_glyph(gid, 32.0, 0.5).unwrap().alpha);
        assert!(f.raster_glyph(gid, 64.0, 0.0).unwrap().w > m.w);
        // Composite glyphs (accented letters) rasterise too.
        assert!(f.raster_glyph(f.glyph_index('\u{e9}'), 24.0, 0.0).is_some());
        // Degenerate sizes are refused rather than panicking.
        assert!(f.raster_glyph(gid, 0.0, 0.0).is_none());
        assert!(f.raster_glyph(gid, f32::NAN, 0.0).is_none());
    }

    /// Shaping throughput on the 100 KB corpus (`tests/fixtures/text/shaping-corpus-100k.txt`):
    /// every line is measured by [`FontBook::advance`], the call layout makes per text run,
    /// and the glyphs drawn per second are reported. Run with
    /// `cargo test --release --lib shaping_throughput -- --ignored --nocapture`.
    #[test]
    #[ignore = "wall-clock measurement, run explicitly in release"]
    fn shaping_throughput_on_100kb_corpus() {
        const CORPUS: &str =
            include_str!("../../../../../tests/fixtures/text/shaping-corpus-100k.txt");
        let b = book();
        let id = b.pick(Family::Sans, false, false);
        let lines: Vec<&str> = CORPUS.lines().collect();
        let glyphs_per_pass: usize = lines.iter().map(|l| FontBook::glyph_chars(l).count()).sum();
        const PASSES: usize = 50;
        let mut sink = 0.0f32;
        let t0 = std::time::Instant::now();
        for _ in 0..PASSES {
            for l in &lines {
                sink += b.advance(id, 16.0, l);
            }
        }
        let secs = t0.elapsed().as_secs_f64();
        assert!(sink.is_finite());
        let total = (glyphs_per_pass * PASSES) as f64;
        eprintln!(
            "shaping: {} bytes corpus, {} glyphs/pass, {} passes, {:.3} s, {:.0} glyphs/s",
            CORPUS.len(),
            glyphs_per_pass,
            PASSES,
            secs,
            total / secs
        );
    }
}
