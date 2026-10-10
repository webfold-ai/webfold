//! Rendered text/background colour resolution with alpha compositing.

use crate::css::{Rgba, StyleResolver};
use crate::dom::Document;

/// The colours a viewer actually sees for an element's text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextColors {
    /// Text colour composited over `bg` (opacity of the element and its ancestors applied).
    pub fg: Rgba,
    /// Opaque backdrop behind the text.
    pub bg: Rgba,
    /// `true` when a `background-image` (URL or gradient) sits in the backdrop stack, so the
    /// real pixels cannot be derived from CSS colours alone.
    pub bg_indeterminate: bool,
    /// Product of `opacity` along the ancestor chain.
    pub opacity: f32,
}

/// Opaque backdrop for painting something at `from`: the element's own background and its
/// ancestors' backgrounds composited bottom-up over the white canvas. The second value is
/// `true` when a background image is involved.
pub fn backdrop(doc: &Document, styles: &StyleResolver<'_>, from: usize) -> (Rgba, bool) {
    let mut layers = Vec::new();
    let mut indeterminate = false;
    let mut cur = Some(from);
    while let Some(i) = cur {
        let st = styles.style(i);
        if st.has_background_image() {
            indeterminate = true;
        }
        let bg = st.background_color();
        if !bg.is_transparent() {
            layers.push(bg.with_alpha_scaled(st.opacity()));
            if bg.is_opaque() && st.opacity() >= 0.999 {
                break;
            }
        }
        cur = doc.elements.get(i).and_then(|e| e.node.parent);
    }
    let mut out = Rgba::WHITE;
    for layer in layers.into_iter().rev() {
        out = layer.over(out);
    }
    (out, indeterminate)
}

/// Resolve the colours for text painted by `el`.
pub fn text_colors(doc: &Document, styles: &StyleResolver<'_>, el: usize) -> TextColors {
    let (bg, bg_indeterminate) = backdrop(doc, styles, el);
    let mut opacity = 1.0f32;
    let mut cur = Some(el);
    while let Some(i) = cur {
        opacity *= styles.style(i).opacity();
        cur = doc.elements.get(i).and_then(|e| e.node.parent);
    }
    let fg = styles.style(el).color().with_alpha_scaled(opacity).over(bg);
    TextColors {
        fg,
        bg,
        bg_indeterminate,
        opacity,
    }
}
