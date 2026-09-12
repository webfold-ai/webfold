//! PDF base-14 font metrics — Helvetica, Times, Courier, Symbol, ZapfDingbats.
//!
//! AFM widths (PDF spec § 9.6.2.2) — public, no font file, no embedding.
//! fontdue is gone; AFM table replaces it for all 5 PDF built-in fonts.
//! Custom TTF embedding was removed with the RealFont type.

use ruler::pdf_base14;

/// PDF font face — base-14 only. Custom TTF support was removed with fontdue.
#[derive(Clone, Copy, Debug)]
pub enum Face {
    Helvetica,
    Times,
    Courier,
    Symbol,
    ZapfDingbats,
}

impl Face {
    /// Build `Box`es for `text` at `font_size` px via the AFM table.
    pub fn boxes(self, text: &str, font_size: f32) -> Vec<ruler::Box> {
        pdf_base14::boxes(text, font_size)
    }
}
