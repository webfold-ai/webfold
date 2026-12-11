//! Rich-mode text: the measurement trait the layout is generic over, the inherited text
//! properties, and the per-run metrics the inline formatter needs.

use super::ops::{Color, Ink};
use super::rich::{Align, LineHeight, ListStyle, TextTransform, WhiteSpace};

/// How layout asks a font backend for metrics. Implemented by `render::fontbook::FontBook`;
/// layout itself never sees font bytes.
pub trait TextMeasure: Sync {
    /// Resolve a CSS `font-family` list + weight + style to an opaque face id.
    fn resolve_face(&self, family: &str, weight: u16, italic: bool) -> u8;
    /// Advance width of `text` at `px` CSS px: glyph advances plus pair kerning, matching
    /// where the painter places the glyphs.
    fn advance(&self, face: u8, px: f32, text: &str) -> f32;
    /// Advance width of `text` at `px` CSS px with `ls` CSS px of letter-spacing. The default
    /// adds `ls` once per character; a shaping measure overrides it so that spacing follows
    /// the clusters it paints.
    fn advance_spaced(&self, face: u8, px: f32, text: &str, ls: i64) -> f32 {
        self.advance(face, px, text) + (ls * text.chars().count() as i64) as f32
    }
    /// `(ascent, descent, line_gap)` in whole CSS px at `px`.
    fn line_metrics(&self, face: u8, px: f32) -> (i64, i64, i64);
}

/// Intrinsic image dimensions, looked up by absolute URL.
pub trait ImageSizer {
    fn intrinsic_size(&self, url: &str) -> Option<(u32, u32)>;
}

/// An [`ImageSizer`] that knows no images (every `<img>` falls back to declared sizes).
pub struct NoImageSizes;

impl ImageSizer for NoImageSizes {
    fn intrinsic_size(&self, _url: &str) -> Option<(u32, u32)> {
        None
    }
}

/// Which frame of a CSS animation a screenshot shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnimationMode {
    /// The settled end state: finite animations are finished (`animation-fill-mode:
    /// forwards|both` keeps the last keyframe), infinite ones show their base style.
    #[default]
    Settled,
    /// The first frame (t = 0): the first keyframe is applied.
    Initial,
}

/// Everything rich layout needs beyond the document.
pub struct RichEnv<'a> {
    pub text: &'a dyn TextMeasure,
    pub images: &'a dyn ImageSizer,
    pub animation: AnimationMode,
    /// Width reserved (and drawn) for a scrollbar on `overflow: scroll|auto` boxes; `0` hides
    /// scrollbars and reserves nothing.
    pub scrollbar_w: i64,
    /// Draw a text caret in `autofocus` text fields.
    pub caret: bool,
}

/// Text properties that inherit down the tree.
#[derive(Debug, Clone)]
pub struct Inh {
    pub px: f32,
    pub family: String,
    pub weight: u16,
    pub italic: bool,
    pub color: (Color, u8),
    pub line_h: LineHeight,
    pub align: Align,
    pub ws: WhiteSpace,
    pub tt: TextTransform,
    pub ls: i64,
    pub hidden: bool,
    pub list: ListStyle,
    /// Text decorations propagated from ancestors (`text-decoration` does not inherit but
    /// decorates all descendant text).
    pub deco: u8,
    /// Baseline shift in CSS px (positive = raised), accumulated from `vertical-align`.
    pub shift: i64,
    pub rem: f32,
    /// Custom properties (`--*`) inherited from the parent and cascaded on this element;
    /// shared (`Rc`) so a subtree with no `--*` declaration clones a pointer, not a map.
    pub vars: std::rc::Rc<std::collections::BTreeMap<String, String>>,
}

impl Default for Inh {
    fn default() -> Self {
        Inh {
            px: 16.0,
            family: "serif".to_string(),
            weight: 400,
            italic: false,
            color: (Color(0, 0, 0), 255),
            line_h: LineHeight::Normal,
            align: Align::Left,
            ws: WhiteSpace::Normal,
            tt: TextTransform::None,
            ls: 0,
            hidden: false,
            list: ListStyle::Disc,
            deco: 0,
            shift: 0,
            rem: 16.0,
            vars: std::rc::Rc::new(std::collections::BTreeMap::new()),
        }
    }
}

impl Inh {
    pub fn ink(&self) -> Ink {
        if self.hidden {
            return Ink::Rgba(self.color.0, 0);
        }
        match self.color {
            (c, 255) => Ink::Custom(c),
            (c, a) => Ink::Rgba(c, a),
        }
    }
}

/// Measured facts about one text run, in whole CSS px.
#[derive(Debug, Clone, Copy)]
pub struct RunInfo {
    pub px: i64,
    pub face: u8,
    /// Ascent/descent *including half-leading* from `line-height` (so a line is the max of
    /// these over its atoms).
    pub asc: i64,
    pub desc: i64,
    pub w: i64,
    pub ls: i64,
    pub deco: u8,
    /// Baseline shift in CSS px (positive = raised).
    pub shift: i64,
}

/// Measure `text` for `inh`.
pub fn measure_run(env: &super::RichEnv<'_>, inh: &Inh, text: &str) -> RunInfo {
    let face = env.text.resolve_face(&inh.family, inh.weight, inh.italic);
    let px_i = inh.px.round().max(1.0) as i64;
    let pxf = px_i as f32;
    let w = env.text.advance_spaced(face, pxf, text, inh.ls).round() as i64;
    let (a, d, gap) = env.text.line_metrics(face, pxf);
    let content = a + d;
    let line = match inh.line_h {
        LineHeight::Normal => content + gap,
        LineHeight::Mult(m) => (pxf * m).round() as i64,
        LineHeight::Px(p) => p,
    };
    let lead = line - content;
    let half = lead.div_euclid(2);
    RunInfo {
        px: px_i,
        face,
        asc: a + half + inh.shift.max(0),
        desc: d + (lead - half) + (-inh.shift).max(0),
        w,
        ls: inh.ls,
        deco: inh.deco,
        shift: inh.shift,
    }
}

/// Apply `text-transform`.
pub fn transform_text(s: &str, tt: TextTransform) -> String {
    match tt {
        TextTransform::None => s.to_string(),
        TextTransform::Upper => s.to_uppercase(),
        TextTransform::Lower => s.to_lowercase(),
        TextTransform::Capitalize => {
            let mut out = String::with_capacity(s.len());
            let mut start = true;
            for c in s.chars() {
                if start && c.is_alphabetic() {
                    out.extend(c.to_uppercase());
                    start = false;
                } else {
                    out.push(c);
                    if c.is_whitespace() {
                        start = true;
                    } else if c.is_alphanumeric() {
                        start = false;
                    }
                }
            }
            out
        }
    }
}

/// `1 -> "a"`, `27 -> "aa"` (bijective base 26).
pub fn alpha_marker(mut n: i64, upper: bool) -> String {
    if n <= 0 {
        return n.to_string();
    }
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        let c = (n % 26) as u8;
        out.push(if upper { b'A' + c } else { b'a' + c });
        n /= 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// Roman numerals for `1..=3999` (decimal otherwise).
pub fn roman_marker(n: i64, upper: bool) -> String {
    if !(1..=3999).contains(&n) {
        return n.to_string();
    }
    let table = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut n = n;
    let mut s = String::new();
    for (v, r) in table {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    if upper {
        s.to_uppercase()
    } else {
        s
    }
}
