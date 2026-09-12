//! PDF base-14 Helvetica metrics (the standard AFM widths — public, part of
//! the PDF spec's required base fonts, not proprietary). No font file, no
//! embedding: `/BaseFont /Helvetica` is legal PDF with zero bytes shipped.
//! Advances are in 1000-unit em space, matching AFM/PDF convention.

/// ASCII 32..127, index 0 = space. Standard Helvetica AFM widths.
const ASCII_ADVANCE: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278,
    278, // space..'/'
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584,
    556, // '0'..'?'
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722,
    778, // '@'..'O'
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469,
    556, // 'P'..'_'
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556,
    556, // '`'..'o'
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, // 'p'..DEL-1
];
const DEFAULT_ADVANCE: u16 = 556;

/// Advance width of `c` at `font_size` px, in the same units cell layout
/// works in (px, not 1000-unit em) — the AFM value scaled by `font_size/1000`.
pub fn advance(c: char, font_size: f32) -> f32 {
    let units = if (' '..='\u{7e}').contains(&c) {
        ASCII_ADVANCE[c as usize - ' ' as usize]
    } else {
        DEFAULT_ADVANCE
    };
    f32::from(units) * font_size / 1000.0
}

pub fn text_width(text: &str, font_size: f32) -> f32 {
    text.chars().map(|c| advance(c, font_size)).sum()
}

/// Build textfold `Box`es for `text` at `font_size`, using the AFM table
/// directly instead of `crate::textfold::prefill` — that function measures via a
/// loaded `fontdue::Font`, which the base-14 (unembedded) path has none of.
/// Still rides `crate::textfold::Ruler` for the actual line-breaking; only the
/// *measurement* step differs from the fontdue-backed path.
pub fn boxes(text: &str, font_size: f32) -> Vec<crate::textfold::Box> {
    text.chars()
        .map(|c| {
            let adv = advance(c, font_size);
            match c {
                '\n' => crate::textfold::Box::hard_break(),
                ' ' => crate::textfold::Box::space(adv, adv * 0.5),
                _ => crate::textfold::Box::glyph(adv),
            }
        })
        .collect()
}

/// A loaded, embeddable TrueType/OpenType font. Keeps the original file bytes
/// (needed for `/FontFile2`) alongside the parsed `fontdue::Font` (needed for
/// measurement and glyph-index lookup) — real text shaping/measurement for
/// scripts the base-14 AFM table can't cover (anything outside WinAnsi).
pub struct RealFont {
    font: fontdue::Font,
    pub bytes: Vec<u8>,
    units_per_em: f32,
}

impl RealFont {
    pub fn load(bytes: Vec<u8>) -> Result<RealFont, String> {
        let font = fontdue::Font::from_bytes(bytes.as_slice(), fontdue::FontSettings::default())
            .map_err(|e| format!("failed to parse font: {e}"))?;
        let units_per_em = font.units_per_em();
        Ok(RealFont {
            font,
            bytes,
            units_per_em,
        })
    }

    fn advance(&self, c: char, font_size: f32) -> f32 {
        self.font.metrics(c, font_size).advance_width
    }

    /// The glyph id for `c` — the PDF embedding uses `/CIDToGIDMap /Identity`,
    /// so this value serves as both the CID (what the content stream's
    /// `Identity-H`-encoded string bytes select) and the GID (what the
    /// embedded font file itself indexes by). `0` (`.notdef`) if the font
    /// has no glyph for `c`.
    pub fn glyph_id(&self, c: char) -> u16 {
        self.font.lookup_glyph_index(c)
    }

    /// (ascent, descent, cap_height) in PDF's 1000-unit-em `/FontDescriptor`
    /// convention, scaled from the font's own units-per-em.
    pub fn descriptor_metrics(&self) -> (f32, f32, f32) {
        let scale = 1000.0 / self.units_per_em;
        let line = self
            .font
            .horizontal_line_metrics(self.units_per_em)
            .unwrap_or(fontdue::LineMetrics {
                ascent: self.units_per_em * 0.8,
                descent: -self.units_per_em * 0.2,
                line_gap: 0.0,
                new_line_size: self.units_per_em,
            });
        let cap_height = self.font.metrics('H', self.units_per_em).height as f32;
        (
            line.ascent * scale,
            line.descent * scale,
            cap_height * scale,
        )
    }
}

/// A face is either the built-in AFM Helvetica (no font file, no embedding)
/// or a loaded, embeddable font. `layout.rs` measures/wraps through this so
/// it never needs to know which case it's in.
pub enum Face {
    Helvetica,
    Real(RealFont),
}

impl Face {
    pub fn advance(&self, c: char, font_size: f32) -> f32 {
        match self {
            Face::Helvetica => advance(c, font_size),
            Face::Real(f) => f.advance(c, font_size),
        }
    }

    pub fn text_width(&self, text: &str, font_size: f32) -> f32 {
        text.chars().map(|c| self.advance(c, font_size)).sum()
    }

    pub fn boxes(&self, text: &str, font_size: f32) -> Vec<crate::textfold::Box> {
        text.chars()
            .map(|c| {
                let adv = self.advance(c, font_size);
                match c {
                    '\n' => crate::textfold::Box::hard_break(),
                    ' ' => crate::textfold::Box::space(adv, adv * 0.5),
                    _ => crate::textfold::Box::glyph(adv),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_known_widths() {
        // "AVA" at 1000px em-equivalent: A=667, V=667, A=667 (Helvetica AFM).
        assert_eq!(text_width("AVA", 1000.0), 667.0 + 667.0 + 667.0);
    }

    #[test]
    fn box_count_matches_char_count() {
        let text = "Hello World";
        assert_eq!(boxes(text, 12.0).len(), text.chars().count());
    }

    #[test]
    fn real_font_loads_and_measures() {
        let path = "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf";
        let Ok(bytes) = std::fs::read(path) else {
            eprintln!("skipping: {path} not present on this machine");
            return;
        };
        let font = RealFont::load(bytes).expect("valid TTF parses");
        let face = Face::Real(font);
        let w = face.text_width("Hi", 12.0);
        assert!(w > 0.0, "measured width must be positive");
        let (ascent, descent, _cap) = match &face {
            Face::Real(f) => f.descriptor_metrics(),
            _ => unreachable!(),
        };
        assert!(
            ascent > 0.0 && descent < 0.0,
            "ascent positive, descent negative by PDF convention"
        );
    }

    #[test]
    fn real_font_glyph_id_nonzero_for_ascii() {
        let path = "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf";
        let Ok(bytes) = std::fs::read(path) else {
            eprintln!("skipping: {path} not present on this machine");
            return;
        };
        let font = RealFont::load(bytes).expect("valid TTF parses");
        assert_ne!(
            font.glyph_id('A'),
            0,
            "a real font must have a glyph for 'A'"
        );
    }
}
