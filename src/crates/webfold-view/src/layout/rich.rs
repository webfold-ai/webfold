//! Rich-mode style properties: everything the legacy [`super::BoxStyle`] never carried
//! (fonts, backgrounds, gradients, shadows, per-side borders, opacity, overflow, positioning,
//! lists, animation hints). Parsed from the same cascade declarations as `BoxStyle`.

use super::ops::{
    BorderStyle, Color, ColorStop, Gradient, GradientKind, Ink, RadialExtent, StopPos,
};
use super::style::{len_f32, parse_color_rgba, split_top, split_ws_top, LenCtx};
use super::Display;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Position {
    #[default]
    Static,
    Relative,
    Absolute,
    Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Overflow {
    #[default]
    Visible,
    Hidden,
    Scroll,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// The `white-space` values (CSS Text 3 section 3). The predicates on a value are the verified
/// kernels of `proof/extract_algebra.rs`, through their `u8` codes (`WhiteSpace::code`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WhiteSpace {
    #[default]
    Normal,
    Pre,
    PreWrap,
    NoWrap,
    PreLine,
    BreakSpaces,
}

impl WhiteSpace {
    /// The code the `white-space` kernels take: 0 normal, 1 pre, 2 nowrap, 3 pre-wrap, 4 pre-line,
    /// 5 break-spaces.
    pub(super) fn code(self) -> u8 {
        match self {
            WhiteSpace::Normal => 0,
            WhiteSpace::Pre => 1,
            WhiteSpace::NoWrap => 2,
            WhiteSpace::PreWrap => 3,
            WhiteSpace::PreLine => 4,
            WhiteSpace::BreakSpaces => 5,
        }
    }

    /// Whether segment breaks (newlines) are kept as forced line breaks. Only `normal` and
    /// `nowrap` collapse them into spaces.
    pub(super) fn keeps_newlines(self) -> bool {
        !matches!(self, WhiteSpace::Normal | WhiteSpace::NoWrap)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextTransform {
    #[default]
    None,
    Upper,
    Lower,
    Capitalize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListStyle {
    #[default]
    Disc,
    Circle,
    Square,
    Decimal,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum LineHeight {
    #[default]
    Normal,
    /// A unit-less multiplier (inherited as a number).
    Mult(f32),
    /// A computed length in CSS px (inherited as a length).
    Px(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ObjectFit {
    #[default]
    Fill,
    Contain,
    Cover,
    None,
    ScaleDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnimFill {
    #[default]
    None,
    Forwards,
    Backwards,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Len {
    Px(f32),
    Pct(f32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BgPos {
    pub frac: f32,
    pub px: f32,
}

impl Default for BgPos {
    fn default() -> Self {
        BgPos { frac: 0.0, px: 0.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum BgSize {
    #[default]
    Auto,
    Cover,
    Contain,
    Dims(Option<Len>, Option<Len>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum BgImage {
    Gradient(Gradient),
    Url(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct BgLayer {
    pub image: BgImage,
    pub size: BgSize,
    pub pos: (BgPos, BgPos),
    pub repeat: (bool, bool),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowSpec {
    pub dx: i64,
    pub dy: i64,
    pub blur: i64,
    pub spread: i64,
    /// `None` = `currentcolor`.
    pub color: Option<(Color, u8)>,
    pub inset: bool,
}

/// `outline` as specified: painted outside the border edge, never takes space. `width == 0` or a `none` style draws nothing
/// (and suppresses the user-agent focus ring).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutlineSpec {
    pub width: i64,
    pub color: Option<(Color, u8)>,
    pub offset: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SideBorder {
    pub width: Option<i64>,
    pub style: Option<BorderStyleSpec>,
    pub color: Option<(Color, u8)>,
}

/// `BorderStyle` plus "specified but unsupported" (`double`, `groove`, ... draw as solid).
pub type BorderStyleSpec = BorderStyle;

#[derive(Debug, Clone, Default)]
pub struct RichStyle {
    pub display: Option<Display>,
    /// Flex container and flex item properties (see `flex`).
    pub flex: super::flex::FlexStyle,
    /// Grid container and grid item properties (see `grid`).
    pub grid: super::grid::GridStyle,
    /// `display: inline-block` (and friends): laid out as one atom in the inline flow.
    pub inline_block: bool,
    /// `display: flow-root`: a block formatting context root (CSS Display 3).
    pub flow_root: bool,
    /// `display: table-cell` or `table-caption`: a block container that establishes a block
    /// formatting context (CSS 2.1 9.4.1), as do table cells and captions in the UA stylesheet.
    pub table_box: bool,
    /// `float` as specified: 0 `none`, 1 `left`, 2 `right` (see `float`; computed through
    /// `algebra::float_effective`).
    pub float_code: u8,
    /// `clear` as specified: 0 `none`, 1 `left`, 2 `right`, 3 `both` (computed through
    /// `algebra::float_clear_effective`).
    pub clear_code: u8,
    /// `vertical-align`: `1` = super, `-1` = sub, `0` = baseline.
    pub valign: Option<i8>,
    pub visibility_hidden: Option<bool>,
    pub opacity: Option<f32>,
    pub overflow_x: Overflow,
    pub overflow_y: Overflow,
    pub position: Position,
    pub z_index: Option<i32>,
    pub off_top: Option<i64>,
    pub off_right: Option<i64>,
    pub off_bottom: Option<i64>,
    pub off_left: Option<i64>,
    pub bg_alpha: Option<u8>,
    bg_images: Vec<Option<BgImage>>,
    bg_sizes: Vec<BgSize>,
    bg_poss: Vec<(BgPos, BgPos)>,
    bg_repeats: Vec<(bool, bool)>,
    pub shadows: Vec<ShadowSpec>,
    /// `[top, right, bottom, left]`.
    pub borders: [SideBorder; 4],
    /// `outline-*` as specified, `None` when no declaration set any of them.
    pub outline: Option<OutlineSpec>,
    /// `border-radius: 50%` style percentages (resolved against the border box at layout).
    pub radius_pct: Option<f32>,
    pub font_px: Option<f32>,
    pub family: Option<String>,
    pub weight: Option<u16>,
    pub italic: Option<bool>,
    pub color: Option<(Color, u8)>,
    pub line_height: Option<LineHeight>,
    pub text_align: Option<Align>,
    pub text_deco: Option<u8>,
    pub text_transform: Option<TextTransform>,
    pub white_space: Option<WhiteSpace>,
    pub letter_spacing: Option<i64>,
    pub list_style: Option<ListStyle>,
    pub object_fit: ObjectFit,
    pub anim_name: Option<String>,
    pub anim_fill: AnimFill,
    pub anim_infinite: bool,
}

pub const DECO_UNDERLINE: u8 = 1;
pub const DECO_OVERLINE: u8 = 2;
pub const DECO_LINE_THROUGH: u8 = 4;

impl RichStyle {
    /// The background layers, top-most first.
    pub fn bg_layers(&self) -> Vec<BgLayer> {
        let mut out = Vec::new();
        for (i, img) in self.bg_images.iter().enumerate() {
            let Some(image) = img.clone() else { continue };
            let pick = |len: usize| if len == 0 { None } else { Some(i % len) };
            out.push(BgLayer {
                image,
                size: pick(self.bg_sizes.len())
                    .and_then(|k| self.bg_sizes.get(k).copied())
                    .unwrap_or_default(),
                pos: pick(self.bg_poss.len())
                    .and_then(|k| self.bg_poss.get(k).copied())
                    .unwrap_or_default(),
                repeat: pick(self.bg_repeats.len())
                    .and_then(|k| self.bg_repeats.get(k).copied())
                    .unwrap_or((true, true)),
            });
        }
        out
    }

    /// Resolve the four borders: `(width, style, ink)` per side after CSS rules (a side draws
    /// only if its style is not `none`; the default width is `medium` = 3px; the default colour
    /// is `current`).
    pub fn resolved_borders(&self, current: Ink) -> [(i64, BorderStyle, Ink); 4] {
        let mut out = [(0, BorderStyle::None, current); 4];
        for (i, b) in self.borders.iter().enumerate() {
            let style = b.style.unwrap_or(BorderStyle::None);
            let width = if style == BorderStyle::None {
                0
            } else {
                b.width.unwrap_or(3).max(0)
            };
            let ink = match b.color {
                Some((c, 255)) => Ink::Custom(c),
                Some((c, a)) => Ink::Rgba(c, a),
                None => current,
            };
            out[i] = (
                width,
                if width == 0 { BorderStyle::None } else { style },
                ink,
            );
        }
        out
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Font-size and font shorthand
// ─────────────────────────────────────────────────────────────────────────────

/// Resolve a `font-size` value against the parent's size.
pub fn resolve_font_px(val: &str, parent_px: f32, rem: f32) -> Option<f32> {
    let v = val.trim().to_ascii_lowercase();
    let kw = match v.as_str() {
        "xx-small" => Some(9.0),
        "x-small" => Some(10.0),
        "small" => Some(13.0),
        "medium" => Some(16.0),
        "large" => Some(18.0),
        "x-large" => Some(24.0),
        "xx-large" => Some(32.0),
        "xxx-large" => Some(48.0),
        "smaller" => Some(parent_px / 1.2),
        "larger" => Some(parent_px * 1.2),
        _ => None,
    };
    if kw.is_some() {
        return kw;
    }
    let ctx = LenCtx {
        em: parent_px,
        rem,
        vw: 0.0,
        vh: 0.0,
        pct_base: Some(parent_px),
    };
    len_f32(&v, &ctx).filter(|p| *p >= 0.0)
}

fn weight_of(v: &str) -> Option<u16> {
    match v.trim().to_ascii_lowercase().as_str() {
        "normal" => Some(400),
        "bold" | "bolder" => Some(700),
        "lighter" => Some(300),
        n => n.parse::<u16>().ok().filter(|w| (1..=1000).contains(w)),
    }
}

fn parse_line_height(v: &str, font_px: f32, rem: f32) -> Option<LineHeight> {
    let v = v.trim();
    if v.eq_ignore_ascii_case("normal") {
        return Some(LineHeight::Normal);
    }
    if let Ok(n) = v.parse::<f32>() {
        return (n >= 0.0).then_some(LineHeight::Mult(n));
    }
    let ctx = LenCtx {
        em: font_px,
        rem,
        vw: 0.0,
        vh: 0.0,
        pct_base: Some(font_px),
    };
    len_f32(v, &ctx).map(|p| LineHeight::Px(p.round() as i64))
}

// ─────────────────────────────────────────────────────────────────────────────
// Gradients
// ─────────────────────────────────────────────────────────────────────────────

const DEG_PER_RAD: f32 = 57.295_78;

fn parse_angle(tok: &str) -> Option<f32> {
    let t = tok.trim().to_ascii_lowercase();
    if let Some(n) = t.strip_suffix("deg") {
        return n.trim().parse().ok();
    }
    if let Some(n) = t.strip_suffix("grad") {
        return n.trim().parse::<f32>().ok().map(|g| g * 0.9);
    }
    if let Some(n) = t.strip_suffix("rad") {
        return n.trim().parse::<f32>().ok().map(|r| r * DEG_PER_RAD);
    }
    if let Some(n) = t.strip_suffix("turn") {
        return n.trim().parse::<f32>().ok().map(|r| r * 360.0);
    }
    None
}

fn stop_pos(tok: &str) -> Option<StopPos> {
    let t = tok.trim();
    if let Some(p) = t.strip_suffix('%') {
        return p
            .trim()
            .parse::<f32>()
            .ok()
            .map(|f| StopPos::Frac(f / 100.0));
    }
    let ctx = LenCtx {
        em: 16.0,
        rem: 16.0,
        vw: 0.0,
        vh: 0.0,
        pct_base: None,
    };
    len_f32(t, &ctx).map(StopPos::Px)
}

/// Parse one gradient colour-stop list entry into 1-2 stops.
fn parse_stop(part: &str, out: &mut Vec<ColorStop>) -> bool {
    let toks = split_ws_top(part.trim());
    let Some(first) = toks.first() else {
        return false;
    };
    let (color, rest) = match parse_color_rgba(first) {
        Some(c) => (c, &toks[1..]),
        None => match toks.last().and_then(|l| parse_color_rgba(l)) {
            Some(c) => (c, &toks[..toks.len() - 1]),
            None => return false,
        },
    };
    let positions: Vec<StopPos> = rest.iter().filter_map(|t| stop_pos(t)).collect();
    if positions.is_empty() {
        out.push(ColorStop {
            color: color.0,
            alpha: color.1,
            pos: StopPos::Auto,
        });
    } else {
        for p in positions.into_iter().take(2) {
            out.push(ColorStop {
                color: color.0,
                alpha: color.1,
                pos: p,
            });
        }
    }
    true
}

fn pos_keyword(tok: &str) -> Option<f32> {
    match tok {
        "left" | "top" => Some(0.0),
        "center" => Some(0.5),
        "right" | "bottom" => Some(1.0),
        t => t
            .strip_suffix('%')
            .and_then(|p| p.parse::<f32>().ok())
            .map(|p| p / 100.0),
    }
}

/// Parse `linear-gradient(...)`, `radial-gradient(...)` and their `repeating-` forms.
pub fn parse_gradient(tok: &str) -> Option<Gradient> {
    let tok = tok.trim();
    let open = tok.find('(')?;
    if !tok.ends_with(')') {
        return None;
    }
    let name = tok[..open].trim().to_ascii_lowercase();
    let inner = &tok[open + 1..tok.len() - 1];
    let repeating = name.starts_with("repeating-");
    let base = name.trim_start_matches("repeating-");
    let parts = split_top(inner, ',');
    let mut stops = Vec::new();
    let mut first_is_config = false;
    let kind = match base {
        "linear-gradient" => {
            let head = parts.first()?.trim();
            let hl = head.to_ascii_lowercase();
            let mut kind = GradientKind::Linear {
                angle_deg: 180.0,
                corner: None,
            };
            if let Some(a) = parse_angle(&hl) {
                kind = GradientKind::Linear {
                    angle_deg: a,
                    corner: None,
                };
                first_is_config = true;
            } else if let Some(rest) = hl.strip_prefix("to ") {
                let words: Vec<&str> = rest.split_whitespace().collect();
                let (mut sx, mut sy) = (0i8, 0i8);
                for w in &words {
                    match *w {
                        "left" => sx = -1,
                        "right" => sx = 1,
                        "top" => sy = -1,
                        "bottom" => sy = 1,
                        _ => return None,
                    }
                }
                kind = match (sx, sy) {
                    (0, -1) => GradientKind::Linear {
                        angle_deg: 0.0,
                        corner: None,
                    },
                    (1, 0) => GradientKind::Linear {
                        angle_deg: 90.0,
                        corner: None,
                    },
                    (0, 1) => GradientKind::Linear {
                        angle_deg: 180.0,
                        corner: None,
                    },
                    (-1, 0) => GradientKind::Linear {
                        angle_deg: 270.0,
                        corner: None,
                    },
                    (x, y) if x != 0 && y != 0 => GradientKind::Linear {
                        angle_deg: 0.0,
                        corner: Some((x, y)),
                    },
                    _ => return None,
                };
                first_is_config = true;
            }
            kind
        }
        "radial-gradient" => {
            let head = parts.first()?.trim().to_ascii_lowercase();
            let mut circle = false;
            let mut extent = RadialExtent::FarthestCorner;
            let (mut cx, mut cy) = (0.5f32, 0.5f32);
            let is_color_first = split_ws_top(&head)
                .first()
                .is_some_and(|t| parse_color_rgba(t).is_some());
            if !is_color_first {
                first_is_config = true;
                let (shape_part, at_part) = match head.split_once(" at ") {
                    Some((a, b)) => (a.to_string(), Some(b.to_string())),
                    None => match head.strip_prefix("at ") {
                        Some(b) => (String::new(), Some(b.to_string())),
                        None => (head.clone(), None),
                    },
                };
                for w in shape_part.split_whitespace() {
                    match w {
                        "circle" => circle = true,
                        "ellipse" => circle = false,
                        "closest-side" => extent = RadialExtent::ClosestSide,
                        "farthest-side" => extent = RadialExtent::FarthestSide,
                        "closest-corner" => extent = RadialExtent::ClosestCorner,
                        "farthest-corner" => extent = RadialExtent::FarthestCorner,
                        _ => {}
                    }
                }
                if let Some(at) = at_part {
                    let w: Vec<&str> = at.split_whitespace().collect();
                    match w.as_slice() {
                        [a] => {
                            if matches!(*a, "top" | "bottom") {
                                cy = pos_keyword(a).unwrap_or(0.5);
                            } else {
                                cx = pos_keyword(a).unwrap_or(0.5);
                            }
                        }
                        [a, b] => {
                            if matches!(*a, "top" | "bottom") || matches!(*b, "left" | "right") {
                                cy = pos_keyword(a).unwrap_or(0.5);
                                cx = pos_keyword(b).unwrap_or(0.5);
                            } else {
                                cx = pos_keyword(a).unwrap_or(0.5);
                                cy = pos_keyword(b).unwrap_or(0.5);
                            }
                        }
                        _ => {}
                    }
                }
            }
            GradientKind::Radial {
                circle,
                cx,
                cy,
                extent,
            }
        }
        _ => return None,
    };
    for part in parts.iter().skip(usize::from(first_is_config)) {
        parse_stop(part, &mut stops);
    }
    if stops.len() < 2 {
        return None;
    }
    Some(Gradient {
        kind,
        stops,
        repeating,
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// Backgrounds
// ─────────────────────────────────────────────────────────────────────────────

fn parse_bg_image(tok: &str) -> Option<Option<BgImage>> {
    let t = tok.trim();
    if t.eq_ignore_ascii_case("none") {
        return Some(None);
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("url(") && t.ends_with(')') {
        let inner = t[4..t.len() - 1]
            .trim()
            .trim_matches(|c| c == '"' || c == '\'');
        return Some(Some(BgImage::Url(inner.to_string())));
    }
    if lower.contains("gradient(") {
        return parse_gradient(t).map(|g| Some(BgImage::Gradient(g)));
    }
    None
}

fn parse_len_or_pct(tok: &str, ctx: &LenCtx) -> Option<Len> {
    let t = tok.trim();
    if let Some(p) = t.strip_suffix('%') {
        return p.trim().parse::<f32>().ok().map(Len::Pct);
    }
    let mut c = *ctx;
    c.pct_base = None;
    len_f32(t, &c).map(Len::Px)
}

fn parse_bg_size(val: &str, ctx: &LenCtx) -> BgSize {
    let v = val.trim().to_ascii_lowercase();
    match v.as_str() {
        "cover" => BgSize::Cover,
        "contain" => BgSize::Contain,
        "auto" | "auto auto" => BgSize::Auto,
        _ => {
            let t: Vec<&str> = v.split_whitespace().collect();
            let one = |s: &str| {
                if s == "auto" {
                    None
                } else {
                    parse_len_or_pct(s, ctx)
                }
            };
            match t.as_slice() {
                [a] => BgSize::Dims(one(a), None),
                [a, b] => BgSize::Dims(one(a), one(b)),
                _ => BgSize::Auto,
            }
        }
    }
}

fn parse_bg_pos(val: &str, ctx: &LenCtx) -> (BgPos, BgPos) {
    let v = val.trim().to_ascii_lowercase();
    let toks: Vec<&str> = v.split_whitespace().collect();
    let one = |t: &str| -> BgPos {
        match t {
            "left" | "top" => BgPos { frac: 0.0, px: 0.0 },
            "center" => BgPos { frac: 0.5, px: 0.0 },
            "right" | "bottom" => BgPos { frac: 1.0, px: 0.0 },
            t => match parse_len_or_pct(t, ctx) {
                Some(Len::Pct(p)) => BgPos {
                    frac: p / 100.0,
                    px: 0.0,
                },
                Some(Len::Px(p)) => BgPos { frac: 0.0, px: p },
                None => BgPos::default(),
            },
        }
    };
    let center = BgPos { frac: 0.5, px: 0.0 };
    match toks.as_slice() {
        [] => (BgPos::default(), BgPos::default()),
        [a] => {
            if matches!(*a, "top" | "bottom") {
                (center, one(a))
            } else {
                (one(a), center)
            }
        }
        [a, b, ..] => {
            if matches!(*a, "top" | "bottom") || matches!(*b, "left" | "right") {
                (one(b), one(a))
            } else {
                (one(a), one(b))
            }
        }
    }
}

fn parse_bg_repeat(val: &str) -> (bool, bool) {
    match val.trim().to_ascii_lowercase().as_str() {
        "no-repeat" => (false, false),
        "repeat-x" => (true, false),
        "repeat-y" => (false, true),
        "repeat" | "space" | "round" => (true, true),
        s => {
            let t: Vec<&str> = s.split_whitespace().collect();
            match t.as_slice() {
                [a, b] => (*a != "no-repeat", *b != "no-repeat"),
                _ => (true, true),
            }
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Shadows
// ─────────────────────────────────────────────────────────────────────────────

fn parse_shadows(val: &str, ctx: &LenCtx) -> Vec<ShadowSpec> {
    if val.trim().eq_ignore_ascii_case("none") {
        return Vec::new();
    }
    let mut c = *ctx;
    c.pct_base = None;
    let mut out = Vec::new();
    for item in split_top(val, ',') {
        let mut inset = false;
        let mut nums: Vec<f32> = Vec::new();
        let mut color = None;
        for t in split_ws_top(item) {
            if t.eq_ignore_ascii_case("inset") {
                inset = true;
            } else if let Some(c2) = parse_color_rgba(t) {
                color = Some(c2);
            } else if let Some(n) = len_f32(t, &c) {
                nums.push(n);
            }
        }
        if nums.len() < 2 {
            continue;
        }
        let g = |i: usize| nums.get(i).copied().unwrap_or(0.0);
        out.push(ShadowSpec {
            dx: g(0).round() as i64,
            dy: g(1).round() as i64,
            blur: g(2).max(0.0).round() as i64,
            spread: g(3).round() as i64,
            color,
            inset,
        });
    }
    out
}

// ─────────────────────────────────────────────────────────────────────────────
// Borders
// ─────────────────────────────────────────────────────────────────────────────

fn border_style_of(v: &str) -> Option<BorderStyle> {
    Some(match v.trim().to_ascii_lowercase().as_str() {
        "none" | "hidden" => BorderStyle::None,
        "solid" | "double" | "groove" | "ridge" | "inset" | "outset" => BorderStyle::Solid,
        "dashed" => BorderStyle::Dashed,
        "dotted" => BorderStyle::Dotted,
        _ => return None,
    })
}

fn border_width_of(v: &str, ctx: &LenCtx) -> Option<i64> {
    match v.trim().to_ascii_lowercase().as_str() {
        "thin" => Some(1),
        "medium" => Some(3),
        "thick" => Some(5),
        t => len_f32(t, ctx).map(|f| f.round() as i64),
    }
}

fn parse_side_shorthand(val: &str, ctx: &LenCtx) -> SideBorder {
    let mut b = SideBorder {
        width: None,
        style: None,
        color: None,
    };
    for t in split_ws_top(val) {
        if let Some(s) = border_style_of(t) {
            b.style = Some(s);
        } else if let Some(w) = border_width_of(t, ctx) {
            b.width = Some(w);
        } else if let Some(c) = parse_color_rgba(t) {
            b.color = Some(c);
        }
    }
    b
}

// ─────────────────────────────────────────────────────────────────────────────
// Declaration application
// ─────────────────────────────────────────────────────────────────────────────

fn decorations(v: &str) -> u8 {
    let mut d = 0;
    for w in v.split_whitespace() {
        match w.to_ascii_lowercase().as_str() {
            "underline" => d |= DECO_UNDERLINE,
            "overline" => d |= DECO_OVERLINE,
            "line-through" => d |= DECO_LINE_THROUGH,
            _ => {}
        }
    }
    d
}

fn overflow_of(v: &str) -> Overflow {
    match v.trim().to_ascii_lowercase().as_str() {
        "hidden" | "clip" => Overflow::Hidden,
        "scroll" => Overflow::Scroll,
        "auto" | "overlay" => Overflow::Auto,
        _ => Overflow::Visible,
    }
}

/// Apply one declaration to `r`. `font_px` is this element's own resolved font size (used for
/// `em` inside `line-height`), `rem` the root size.
pub(super) fn apply_rich(
    r: &mut RichStyle,
    prop: &str,
    val: &str,
    ctx: &LenCtx,
    font_px: f32,
    rem: f32,
) {
    let val = val.trim();
    let lower = val.to_ascii_lowercase();
    super::flex::apply_flex(&mut r.flex, prop, val, ctx);
    super::grid::apply_grid(&mut r.grid, prop, val, ctx);
    let len = |t: &str| len_f32(t, ctx).map(|f| f.round() as i64);
    match prop {
        "vertical-align" => {
            r.valign = match lower.as_str() {
                "super" => Some(1),
                "sub" => Some(-1),
                "baseline" | "top" | "middle" | "bottom" | "text-top" | "text-bottom" => Some(0),
                _ => r.valign,
            }
        }
        "float" => {
            r.float_code = match lower.as_str() {
                "left" => 1,
                "right" => 2,
                _ => 0,
            }
        }
        "clear" => {
            r.clear_code = match lower.as_str() {
                "left" => 1,
                "right" => 2,
                "both" => 3,
                _ => 0,
            }
        }
        "display" => {
            r.flow_root = lower == "flow-root";
            r.table_box = matches!(lower.as_str(), "table-cell" | "table-caption");
            r.inline_block = matches!(
                lower.as_str(),
                "inline-block" | "inline-flex" | "inline-grid" | "inline-table"
            );
            r.display = match lower.as_str() {
                "none" => Some(Display::None),
                "block" | "list-item" | "flex" | "grid" | "table" | "flow-root" | "table-row"
                | "table-row-group" | "table-header-group" | "table-footer-group" => {
                    Some(Display::Block)
                }
                "inline" | "inline-block" | "inline-flex" | "inline-grid" | "inline-table"
                | "contents" | "table-cell" => Some(Display::Inline),
                _ => r.display,
            }
        }
        "visibility" => {
            r.visibility_hidden = match lower.as_str() {
                "hidden" | "collapse" => Some(true),
                "visible" => Some(false),
                _ => r.visibility_hidden,
            }
        }
        "opacity" => {
            if let Ok(o) = lower.trim_end_matches('%').parse::<f32>() {
                let o = if lower.ends_with('%') { o / 100.0 } else { o };
                r.opacity = Some(o.clamp(0.0, 1.0));
            }
        }
        "overflow" => {
            let t: Vec<&str> = val.split_whitespace().collect();
            match t.as_slice() {
                [a] => {
                    r.overflow_x = overflow_of(a);
                    r.overflow_y = overflow_of(a);
                }
                [a, b, ..] => {
                    r.overflow_x = overflow_of(a);
                    r.overflow_y = overflow_of(b);
                }
                _ => {}
            }
        }
        "overflow-x" => r.overflow_x = overflow_of(val),
        "overflow-y" => r.overflow_y = overflow_of(val),
        "position" => {
            r.position = match lower.as_str() {
                "relative" | "sticky" => Position::Relative,
                "absolute" => Position::Absolute,
                "fixed" => Position::Fixed,
                _ => Position::Static,
            }
        }
        "z-index" => r.z_index = lower.parse::<i32>().ok(),
        "top" => r.off_top = len(val),
        "right" => r.off_right = len(val),
        "bottom" => r.off_bottom = len(val),
        "left" => r.off_left = len(val),
        "background" | "background-color" => {
            let color_tok = if prop == "background" {
                split_ws_top(val)
                    .into_iter()
                    .find(|t| parse_color_rgba(t).is_some())
            } else {
                Some(val)
            };
            if let Some((_, a)) = color_tok.and_then(parse_color_rgba) {
                r.bg_alpha = Some(a);
            } else if prop == "background" {
                r.bg_alpha = Some(0);
            }
            if prop == "background" {
                // Shorthand: reset all layer properties, then read what is present.
                r.bg_images.clear();
                r.bg_sizes.clear();
                r.bg_poss.clear();
                r.bg_repeats.clear();
                for layer in split_top(val, ',') {
                    let mut img = None;
                    let mut repeat = (true, true);
                    let mut pos_tokens: Vec<&str> = Vec::new();
                    let mut size_tokens: Vec<&str> = Vec::new();
                    let mut after_slash = false;
                    let is_size = |t: &str| {
                        matches!(
                            t.to_ascii_lowercase().as_str(),
                            "cover" | "contain" | "auto"
                        ) || parse_len_or_pct(t, ctx).is_some()
                    };
                    for t in split_ws_top(layer) {
                        let tl = t.to_ascii_lowercase();
                        let is_func = t.contains('(');
                        if is_func {
                            if let Some(i) = parse_bg_image(t) {
                                img = i;
                            }
                        } else if t == "/" {
                            after_slash = true;
                        } else if let Some((a, b)) = t.split_once('/') {
                            if !a.is_empty() {
                                pos_tokens.push(a);
                            }
                            after_slash = true;
                            if !b.is_empty() {
                                size_tokens.push(b);
                            }
                        } else if after_slash && size_tokens.len() < 2 && is_size(t) {
                            size_tokens.push(t);
                        } else if matches!(
                            tl.as_str(),
                            "repeat" | "no-repeat" | "repeat-x" | "repeat-y" | "space" | "round"
                        ) {
                            repeat = parse_bg_repeat(t);
                        } else if tl == "none" {
                            img = None;
                        } else if parse_color_rgba(t).is_none()
                            && !matches!(
                                tl.as_str(),
                                "fixed"
                                    | "scroll"
                                    | "local"
                                    | "border-box"
                                    | "padding-box"
                                    | "content-box"
                            )
                        {
                            pos_tokens.push(t);
                        }
                    }
                    r.bg_images.push(img);
                    r.bg_repeats.push(repeat);
                    r.bg_poss.push(parse_bg_pos(&pos_tokens.join(" "), ctx));
                    r.bg_sizes.push(if size_tokens.is_empty() {
                        BgSize::Auto
                    } else {
                        parse_bg_size(&size_tokens.join(" "), ctx)
                    });
                }
            }
        }
        "background-image" => {
            r.bg_images = split_top(val, ',')
                .into_iter()
                .map(|t| parse_bg_image(t).unwrap_or(None))
                .collect();
        }
        "background-size" => {
            r.bg_sizes = split_top(val, ',')
                .into_iter()
                .map(|t| parse_bg_size(t, ctx))
                .collect();
        }
        "background-position" => {
            r.bg_poss = split_top(val, ',')
                .into_iter()
                .map(|t| parse_bg_pos(t, ctx))
                .collect();
        }
        "background-repeat" => {
            r.bg_repeats = split_top(val, ',')
                .into_iter()
                .map(parse_bg_repeat)
                .collect();
        }
        "box-shadow" => r.shadows = parse_shadows(val, ctx),
        "outline" => {
            let b = parse_side_shorthand(val, ctx);
            let drawn = !(lower == "none" || lower == "0") && b.style != Some(BorderStyle::None);
            let offset = r.outline.map_or(0, |o| o.offset);
            r.outline = Some(OutlineSpec {
                // `auto` and the other styles this renderer has no strokes for draw solid
                width: if drawn {
                    b.width.unwrap_or(3).max(0)
                } else {
                    0
                },
                color: b.color,
                offset,
            });
        }
        "outline-width" => {
            let o = r.outline.get_or_insert(OutlineSpec {
                width: 3,
                color: None,
                offset: 0,
            });
            o.width = border_width_of(val, ctx).unwrap_or(o.width).max(0);
        }
        "outline-color" => {
            let o = r.outline.get_or_insert(OutlineSpec {
                width: 3,
                color: None,
                offset: 0,
            });
            o.color = parse_color_rgba(val).or(o.color);
        }
        "outline-style" => {
            let o = r.outline.get_or_insert(OutlineSpec {
                width: 3,
                color: None,
                offset: 0,
            });
            if lower == "none" || lower == "hidden" {
                o.width = 0;
            }
        }
        "outline-offset" => {
            let o = r.outline.get_or_insert(OutlineSpec {
                width: 3,
                color: None,
                offset: 0,
            });
            if let Some(v) = len(val) {
                o.offset = v;
            }
        }
        "border" => {
            let b = parse_side_shorthand(val, ctx);
            let b = if lower == "none" || lower == "0" {
                SideBorder {
                    width: Some(0),
                    style: Some(BorderStyle::None),
                    color: None,
                }
            } else {
                // The shorthand resets unspecified longhands to their initial values.
                SideBorder {
                    width: b.width,
                    style: b.style.or(Some(BorderStyle::None)),
                    color: b.color,
                }
            };
            r.borders = [b; 4];
        }
        "border-top" | "border-right" | "border-bottom" | "border-left" => {
            let i = match prop {
                "border-top" => 0,
                "border-right" => 1,
                "border-bottom" => 2,
                _ => 3,
            };
            let b = parse_side_shorthand(val, ctx);
            r.borders[i] = SideBorder {
                width: b.width,
                style: b.style.or(Some(BorderStyle::None)),
                color: b.color,
            };
        }
        "border-width" => {
            let t: Vec<&str> = val.split_whitespace().collect();
            let get = |i: usize| t.get(i).and_then(|x| border_width_of(x, ctx));
            let n = t.len();
            let idx = |side: usize| match (n, side) {
                (1, _) => 0,
                (2, 0) | (2, 2) => 0,
                (2, _) => 1,
                (3, 0) => 0,
                (3, 2) => 2,
                (3, _) => 1,
                (_, s) => s,
            };
            for side in 0..4 {
                r.borders[side].width = get(idx(side));
            }
        }
        "border-style" => {
            let t: Vec<&str> = val.split_whitespace().collect();
            let n = t.len();
            for side in 0..4usize {
                let i = match (n, side) {
                    (1, _) => 0,
                    (2, 0) | (2, 2) => 0,
                    (2, _) => 1,
                    (3, 0) => 0,
                    (3, 2) => 2,
                    (3, _) => 1,
                    (_, s) => s,
                };
                r.borders[side].style = t.get(i).and_then(|x| border_style_of(x));
            }
        }
        "border-color" => {
            let t = split_ws_top(val);
            let n = t.len();
            for side in 0..4usize {
                let i = match (n, side) {
                    (1, _) => 0,
                    (2, 0) | (2, 2) => 0,
                    (2, _) => 1,
                    (3, 0) => 0,
                    (3, 2) => 2,
                    (3, _) => 1,
                    (_, s) => s,
                };
                r.borders[side].color = t.get(i).and_then(|x| parse_color_rgba(x));
            }
        }
        "border-top-width" | "border-right-width" | "border-bottom-width" | "border-left-width" => {
            let i = ["top", "right", "bottom", "left"]
                .iter()
                .position(|s| prop.contains(s))
                .unwrap_or(0);
            r.borders[i].width = border_width_of(val, ctx);
        }
        "border-top-style" | "border-right-style" | "border-bottom-style" | "border-left-style" => {
            let i = ["top", "right", "bottom", "left"]
                .iter()
                .position(|s| prop.contains(s))
                .unwrap_or(0);
            r.borders[i].style = border_style_of(val);
        }
        "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color" => {
            let i = ["top", "right", "bottom", "left"]
                .iter()
                .position(|s| prop.contains(s))
                .unwrap_or(0);
            r.borders[i].color = parse_color_rgba(val);
        }
        "border-radius" => {
            let first = val.split(['/', ' ']).find(|t| !t.is_empty()).unwrap_or("");
            if first.ends_with('%') {
                r.radius_pct = first
                    .trim_end_matches('%')
                    .parse::<f32>()
                    .ok()
                    .map(|p| p / 100.0);
            } else {
                r.radius_pct = None;
            }
        }
        "font-family" => r.family = Some(val.to_string()),
        "font-weight" => r.weight = weight_of(val).or(r.weight),
        "font-style" => {
            r.italic = Some(matches!(lower.as_str(), "italic" | "oblique"));
        }
        "font" => {
            // [style] [variant] [weight] size[/line-height] family
            let toks = split_ws_top(val);
            let mut i = 0;
            let mut italic = false;
            let mut weight = None;
            while i < toks.len() {
                let t = toks[i].to_ascii_lowercase();
                if t == "italic" || t == "oblique" {
                    italic = true;
                } else if let Some(w) = weight_of(&t).filter(|_| t != "normal") {
                    weight = Some(w);
                } else if t == "normal" || t == "small-caps" {
                } else {
                    break;
                }
                i += 1;
            }
            if i < toks.len() {
                let (size_tok, lh_tok) = match toks[i].split_once('/') {
                    Some((a, b)) => (a, Some(b)),
                    None => (toks[i], None),
                };
                if resolve_font_px(size_tok, font_px, rem).is_some() {
                    r.italic = Some(italic);
                    r.weight = Some(weight.unwrap_or(400));
                    if let Some(lh) = lh_tok {
                        r.line_height = parse_line_height(lh, font_px, rem);
                    }
                    if i + 1 < toks.len() {
                        r.family = Some(toks[i + 1..].join(" "));
                    }
                }
            }
        }
        "color" => {
            if let Some(c) = parse_color_rgba(val) {
                r.color = Some(c);
            }
        }
        "line-height" => r.line_height = parse_line_height(val, font_px, rem).or(r.line_height),
        "text-align" => {
            r.text_align = match lower.as_str() {
                "center" => Some(Align::Center),
                "right" | "end" => Some(Align::Right),
                "left" | "start" | "justify" => Some(Align::Left),
                _ => r.text_align,
            }
        }
        "text-decoration" | "text-decoration-line" => r.text_deco = Some(decorations(val)),
        "text-transform" => {
            r.text_transform = match lower.as_str() {
                "uppercase" => Some(TextTransform::Upper),
                "lowercase" => Some(TextTransform::Lower),
                "capitalize" => Some(TextTransform::Capitalize),
                "none" => Some(TextTransform::None),
                _ => r.text_transform,
            }
        }
        "white-space" => {
            r.white_space = match lower.as_str() {
                "pre" => Some(WhiteSpace::Pre),
                "pre-wrap" => Some(WhiteSpace::PreWrap),
                "pre-line" => Some(WhiteSpace::PreLine),
                "break-spaces" => Some(WhiteSpace::BreakSpaces),
                "nowrap" => Some(WhiteSpace::NoWrap),
                "normal" => Some(WhiteSpace::Normal),
                _ => r.white_space,
            }
        }
        "letter-spacing" => {
            r.letter_spacing = if lower == "normal" { Some(0) } else { len(val) };
        }
        "list-style" | "list-style-type" => {
            for w in lower.split_whitespace() {
                let s = match w {
                    "disc" => Some(ListStyle::Disc),
                    "circle" => Some(ListStyle::Circle),
                    "square" => Some(ListStyle::Square),
                    "decimal" | "decimal-leading-zero" => Some(ListStyle::Decimal),
                    "lower-alpha" | "lower-latin" => Some(ListStyle::LowerAlpha),
                    "upper-alpha" | "upper-latin" => Some(ListStyle::UpperAlpha),
                    "lower-roman" => Some(ListStyle::LowerRoman),
                    "upper-roman" => Some(ListStyle::UpperRoman),
                    "none" => Some(ListStyle::None),
                    _ => None,
                };
                if s.is_some() {
                    r.list_style = s;
                }
            }
        }
        "object-fit" => {
            r.object_fit = match lower.as_str() {
                "contain" => ObjectFit::Contain,
                "cover" => ObjectFit::Cover,
                "none" => ObjectFit::None,
                "scale-down" => ObjectFit::ScaleDown,
                _ => ObjectFit::Fill,
            }
        }
        "animation" => {
            // `name duration timing delay count direction fill-mode ...` in any order.
            r.anim_name = None;
            r.anim_fill = AnimFill::None;
            r.anim_infinite = false;
            for t in split_ws_top(val) {
                let tl = t.to_ascii_lowercase();
                match tl.as_str() {
                    "forwards" => r.anim_fill = AnimFill::Forwards,
                    "backwards" => r.anim_fill = AnimFill::Backwards,
                    "both" => r.anim_fill = AnimFill::Both,
                    "infinite" => r.anim_infinite = true,
                    "none" | "normal" | "reverse" | "alternate" | "alternate-reverse"
                    | "linear" | "ease" | "ease-in" | "ease-out" | "ease-in-out" | "step-start"
                    | "step-end" | "running" | "paused" => {}
                    _ if tl.ends_with('s')
                        && tl
                            .trim_end_matches("ms")
                            .trim_end_matches('s')
                            .parse::<f32>()
                            .is_ok() => {}
                    _ if tl.parse::<f32>().is_ok() => {}
                    _ if tl.contains('(') => {}
                    _ => {
                        if r.anim_name.is_none() {
                            r.anim_name = Some(t.to_string());
                        }
                    }
                }
            }
        }
        "animation-name" => {
            r.anim_name = if lower == "none" {
                None
            } else {
                Some(val.to_string())
            }
        }
        "animation-fill-mode" => {
            r.anim_fill = match lower.as_str() {
                "forwards" => AnimFill::Forwards,
                "backwards" => AnimFill::Backwards,
                "both" => AnimFill::Both,
                _ => AnimFill::None,
            }
        }
        "animation-iteration-count" => r.anim_infinite = lower == "infinite",
        _ => {}
    }
}
