//! Declaration parsing: the legacy [`BoxStyle`] subset plus the rich-mode [`RichStyle`].
//!
//! `apply_declaration` is the single place a `property: value` pair — from either a `<style>`
//! rule or an inline attribute — turns into a [`BoxStyle`] field, so cascade and inline styling
//! can never drift into two different parsers understanding two different property sets. The
//! rich mode adds a [`LenCtx`] (so `em`/`rem`/`%`/`vw` resolve) and a second struct for the
//! properties the legacy box model never carried (backgrounds, shadows, fonts, ...).

use super::colors;
use super::ops::Color;
use crate::dom::Document;

/// Four box-model sides, each an override (`None` = "use the UA default").
#[derive(Debug, Clone, Copy, Default)]
pub struct Edge {
    pub top: Option<i64>,
    pub right: Option<i64>,
    pub bottom: Option<i64>,
    pub left: Option<i64>,
}

impl Edge {
    pub(super) fn resolve(self, ua: (i64, i64, i64, i64)) -> (i64, i64, i64, i64) {
        (
            self.top.unwrap_or(ua.0),
            self.right.unwrap_or(ua.1),
            self.bottom.unwrap_or(ua.2),
            self.left.unwrap_or(ua.3),
        )
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct BoxStyle {
    pub width: Option<i64>,
    pub height: Option<i64>,
    /// `min-width` / `max-width` / `min-height` / `max-height` in px. They clamp `width`/`height`
    /// (and, for replaced controls, the intrinsic size) after `box-sizing` is applied.
    pub min_width: Option<i64>,
    pub max_width: Option<i64>,
    pub min_height: Option<i64>,
    pub max_height: Option<i64>,
    /// `box-sizing: border-box` — `width`/`height` then include padding and border. Default
    /// (`false`) is `content-box`, the CSS initial value.
    pub border_box: bool,
    pub margin: Edge,
    pub padding: Edge,
    pub border: Option<i64>,
    pub relative: bool,
    pub top: i64,
    pub left: i64,
    /// `margin-left: auto` — set by that longhand or by the `margin` shorthand's relevant slot.
    /// See the module doc comment: only takes effect with an explicit `width`.
    pub margin_left_auto: bool,
    /// `margin-right: auto` — same as `margin_left_auto`, mirrored.
    pub margin_right_auto: bool,
    /// `font-size` in `px`. `None` means "no override" — the tag-based default in `font_scale`
    /// applies. See `font_scale_from_px` for the px→integer-scale conversion.
    pub font_size_px: Option<i64>,
    /// `background` / `background-color` — a solid fill color. `None` = no background paint.
    pub background: Option<Color>,
    /// `color` — the text ink for this element's own text and inline descendants (see the
    /// module doc comment: same block-level-only scope as `font-size`).
    pub text_color: Option<Color>,
    /// `border-color`, or the color token in the `border` shorthand (`"1px solid #333"`).
    /// `None` keeps the UA default (`Ink::ControlBorder`).
    pub border_color: Option<Color>,
    /// `border-radius` in `px`, single uniform value only. `0` = square corners (the default).
    pub border_radius: i64,
}

/// Unit context for lengths in rich mode. `None` everywhere in the legacy mode, which only
/// understands `px` and bare numbers.
#[derive(Debug, Clone, Copy)]
pub struct LenCtx {
    pub em: f32,
    pub rem: f32,
    pub vw: f32,
    pub vh: f32,
    /// Base for `%` (the containing block's width); `None` makes `%` unresolvable.
    pub pct_base: Option<f32>,
}

pub(super) fn parse_px(v: &str) -> Option<i64> {
    let v = v.trim();
    let v = v.strip_suffix("px").unwrap_or(v);
    v.parse::<f64>().ok().map(|f| f.round() as i64)
}

/// `f32` length in CSS px, or `None`. Understands `px em rem % pt vw vh vmin vmax cm mm in pc`
/// and a bare `0`/number (treated as px, matching the legacy parser).
pub(super) fn len_f32(v: &str, ctx: &LenCtx) -> Option<f32> {
    let v = v.trim();
    if v.is_empty() {
        return None;
    }
    let split = v
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+' || c == 'e'))
        .unwrap_or(v.len());
    // `e` only belongs to the number if followed by a digit/sign (1e3), not a unit like `em`.
    let (num, unit) = if split < v.len() || !v.ends_with(|c: char| c.is_ascii_digit()) {
        let mut sp = split;
        if v[..sp].ends_with('e') {
            sp -= 1;
        }
        (&v[..sp], &v[sp..])
    } else {
        (v, "")
    };
    let n: f32 = num.parse().ok()?;
    if !n.is_finite() {
        return None;
    }
    let unit = unit.trim().to_ascii_lowercase();
    Some(match unit.as_str() {
        "" | "px" => n,
        "em" => n * ctx.em,
        "rem" => n * ctx.rem,
        "%" => n * ctx.pct_base? / 100.0,
        "pt" => n * 4.0 / 3.0,
        "pc" => n * 16.0,
        "in" => n * 96.0,
        "cm" => n * 96.0 / 2.54,
        "mm" => n * 96.0 / 25.4,
        "vw" => n * ctx.vw / 100.0,
        "vh" => n * ctx.vh / 100.0,
        "vmin" => n * ctx.vw.min(ctx.vh) / 100.0,
        "vmax" => n * ctx.vw.max(ctx.vh) / 100.0,
        _ => return None,
    })
}

/// Parse a length: legacy (`px` only) when `ctx` is `None`, unit-aware otherwise.
pub(super) fn parse_len(v: &str, ctx: Option<&LenCtx>) -> Option<i64> {
    match ctx {
        None => parse_px(v),
        Some(c) => len_f32(v, c).map(|f| f.round() as i64),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Colors
// ─────────────────────────────────────────────────────────────────────────────

/// Parse a hex color: `#RGB`/`#RGBA` (each digit doubled) or `#RRGGBB`/`#RRGGBBAA`.
fn parse_hex_rgba(v: &str) -> Option<(Color, u8)> {
    let v = v.trim().strip_prefix('#')?;
    if !v.is_ascii() {
        return None;
    }
    let hex = |s: &str| u8::from_str_radix(s, 16).ok();
    match v.len() {
        3 | 4 => {
            let r = hex(&v[0..1].repeat(2))?;
            let g = hex(&v[1..2].repeat(2))?;
            let b = hex(&v[2..3].repeat(2))?;
            let a = if v.len() == 4 {
                hex(&v[3..4].repeat(2))?
            } else {
                255
            };
            Some((Color(r, g, b), a))
        }
        6 | 8 => {
            let a = if v.len() == 8 { hex(&v[6..8])? } else { 255 };
            Some((Color(hex(&v[0..2])?, hex(&v[2..4])?, hex(&v[4..6])?), a))
        }
        _ => None,
    }
}

fn alpha_u8(s: &str) -> Option<u8> {
    let s = s.trim();
    let f = if let Some(p) = s.strip_suffix('%') {
        p.trim().parse::<f32>().ok()? / 100.0
    } else {
        s.parse::<f32>().ok()?
    };
    Some((f.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> Color {
    let h = h - 360.0 * (h / 360.0).floor();
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h / 60.0;
    let x = c * (1.0 - ((hp - 2.0 * (hp / 2.0).floor()) - 1.0).abs());
    let (r1, g1, b1) = match hp as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let ch = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    Color(ch(r1), ch(g1), ch(b1))
}

/// Split on `sep` at parenthesis depth 0 (and outside quotes).
pub(super) fn split_top(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, 0usize);
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth -= 1,
            (None, c) if c == sep && depth == 0 => {
                out.push(&s[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

/// Split on whitespace at parenthesis depth 0.
pub(super) fn split_ws_top(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, None::<usize>);
    for (i, c) in s.char_indices() {
        match c {
            '(' => {
                depth += 1;
                start.get_or_insert(i);
            }
            ')' => depth -= 1,
            c if c.is_whitespace() && depth == 0 => {
                if let Some(st) = start.take() {
                    out.push(&s[st..i]);
                }
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if let Some(st) = start {
        out.push(&s[st..]);
    }
    out
}

/// Parse any `<color>` with alpha: `#hex`, `rgb()/rgba()` (comma or space syntax, `/ alpha`),
/// `hsl()/hsla()`, a CSS named color, or `transparent` (alpha 0).
pub fn parse_color_rgba(v: &str) -> Option<(Color, u8)> {
    let v = v.trim();
    if v.starts_with('#') {
        return parse_hex_rgba(v);
    }
    let lower = v.to_ascii_lowercase();
    if lower == "transparent" {
        return Some((Color(0, 0, 0), 0));
    }
    let func = |name: &str| -> Option<&str> {
        lower
            .strip_prefix(name)
            .and_then(|s| s.strip_prefix('('))
            .and_then(|s| s.strip_suffix(')'))
    };
    let args = |inner: &str| -> Vec<String> {
        inner
            .replace('/', " ")
            .replace(',', " ")
            .split_whitespace()
            .map(str::to_string)
            .collect()
    };
    if let Some(inner) = func("rgba").or_else(|| func("rgb")) {
        let p = args(inner);
        if p.len() < 3 {
            return None;
        }
        let chan = |s: &str| {
            let f = if let Some(pc) = s.strip_suffix('%') {
                pc.parse::<f64>().ok()? * 255.0 / 100.0
            } else {
                s.parse::<f64>().ok()?
            };
            Some(f.round().clamp(0.0, 255.0) as u8)
        };
        let a = match p.get(3) {
            Some(a) => alpha_u8(a)?,
            None => 255,
        };
        return Some((Color(chan(&p[0])?, chan(&p[1])?, chan(&p[2])?), a));
    }
    if let Some(inner) = func("hsla").or_else(|| func("hsl")) {
        let p = args(inner);
        if p.len() < 3 {
            return None;
        }
        let h: f32 = p[0].trim_end_matches("deg").parse().ok()?;
        let s: f32 = p[1].trim_end_matches('%').parse::<f32>().ok()? / 100.0;
        let l: f32 = p[2].trim_end_matches('%').parse::<f32>().ok()? / 100.0;
        let a = match p.get(3) {
            Some(a) => alpha_u8(a)?,
            None => 255,
        };
        return Some((hsl_to_rgb(h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0)), a));
    }
    colors::lookup(&lower).map(|(r, g, b)| (Color(r, g, b), 255))
}

/// Parse any `<color>` value this engine understands, dropping alpha. `transparent` and
/// anything unparsable (`currentColor`, a CSS variable, ...) return `None` and the caller
/// leaves the previous/default color in place.
pub fn parse_color(v: &str) -> Option<Color> {
    match parse_color_rgba(v) {
        Some((_, 0)) | None => None,
        Some((c, _)) => Some(c),
    }
}

/// Parse one margin-shorthand token. `auto` is a real keyword, not just an unparsed length: for
/// a vertical (top/bottom) slot it computes to `0` (matching CSS 2.1 — this engine never gives
/// normal-flow blocks vertical auto-margin centering), for a horizontal (left/right) slot it also
/// computes to `0` *by default* but the caller records the returned `bool` so `layout_block` can
/// later replace that `0` with real leftover space once the box's width is known.
fn parse_margin_token(tok: &str, ctx: Option<&LenCtx>) -> (Option<i64>, bool) {
    if tok.eq_ignore_ascii_case("auto") {
        (Some(0), true)
    } else {
        // Saturated to `±2^25` px, the range of Chromium's `LayoutUnit` in px, so no margin can
        // overflow the layout arithmetic that adds it to a position (flex items included).
        (
            parse_len(tok, ctx).map(|v| v.clamp(-MARGIN_PX_LIM, MARGIN_PX_LIM)),
            false,
        )
    }
}

/// Largest margin kept, in px (`2^25`, see [`parse_margin_token`]).
const MARGIN_PX_LIM: i64 = 1 << 25;

/// Expand a 1-4 value box shorthand into `(top, right, bottom, left)` tokens.
fn expand4<'a>(toks: &[&'a str]) -> Option<(&'a str, &'a str, &'a str, &'a str)> {
    match toks.len() {
        1 => Some((toks[0], toks[0], toks[0], toks[0])),
        2 => Some((toks[0], toks[1], toks[0], toks[1])),
        3 => Some((toks[0], toks[1], toks[2], toks[1])),
        4 => Some((toks[0], toks[1], toks[2], toks[3])),
        _ => None,
    }
}

/// Apply one already-split `property: value` declaration onto `s`, overwriting whatever that
/// property previously held. Unsupported properties are silently ignored — this is deliberately
/// not a full CSS engine, just enough to size, place, color, and scale-text boxes.
///
/// Called once per declaration, in increasing-precedence order, so each call's plain
/// "overwrite if the new value parses, else keep the old one" behavior *is* the cascade merge.
/// `ctx` is `None` for the legacy mode (px-only lengths, single-value `padding`) and `Some` in
/// rich mode (units, percentages, 1-4 value `padding`).
pub(super) fn apply_declaration(s: &mut BoxStyle, prop: &str, val: &str, ctx: Option<&LenCtx>) {
    let prop = prop.trim().to_ascii_lowercase();
    let val = val.trim();
    let rich = ctx.is_some();
    match prop.as_str() {
        "width" => s.width = parse_len(val, ctx).or(s.width),
        "height" => s.height = parse_len(val, ctx).or(s.height),
        "min-width" => s.min_width = parse_len(val, ctx).or(s.min_width),
        "max-width" => s.max_width = parse_len(val, ctx).or(s.max_width),
        "min-height" => s.min_height = parse_len(val, ctx).or(s.min_height),
        "max-height" => s.max_height = parse_len(val, ctx).or(s.max_height),
        "box-sizing" => s.border_box = val.eq_ignore_ascii_case("border-box"),
        "margin" => {
            // 1/2/3/4-value shorthand, CSS 2.1 §8.3.
            let toks: Vec<&str> = val.split_whitespace().collect();
            let Some((t, r, b, l)) = expand4(&toks) else {
                return; // malformed — ignore this declaration entirely
            };
            let (top, _) = parse_margin_token(t, ctx);
            let (right, right_auto) = parse_margin_token(r, ctx);
            let (bottom, _) = parse_margin_token(b, ctx);
            let (left, left_auto) = parse_margin_token(l, ctx);
            s.margin = Edge {
                top,
                right,
                bottom,
                left,
            };
            s.margin_right_auto = right_auto;
            s.margin_left_auto = left_auto;
        }
        "margin-top" => s.margin.top = parse_margin_token(val, ctx).0,
        "margin-right" => {
            let (v, auto) = parse_margin_token(val, ctx);
            s.margin.right = v;
            s.margin_right_auto = auto;
        }
        "margin-bottom" => s.margin.bottom = parse_margin_token(val, ctx).0,
        "margin-left" => {
            let (v, auto) = parse_margin_token(val, ctx);
            s.margin.left = v;
            s.margin_left_auto = auto;
        }
        "padding" => {
            if rich {
                let toks: Vec<&str> = val.split_whitespace().collect();
                if let Some((t, r, b, l)) = expand4(&toks) {
                    s.padding = Edge {
                        top: parse_len(t, ctx),
                        right: parse_len(r, ctx),
                        bottom: parse_len(b, ctx),
                        left: parse_len(l, ctx),
                    };
                }
            } else if let Some(p) = parse_px(val) {
                s.padding = Edge {
                    top: Some(p),
                    right: Some(p),
                    bottom: Some(p),
                    left: Some(p),
                };
            }
        }
        "padding-top" => s.padding.top = parse_len(val, ctx),
        "padding-right" => s.padding.right = parse_len(val, ctx),
        "padding-bottom" => s.padding.bottom = parse_len(val, ctx),
        "padding-left" => s.padding.left = parse_len(val, ctx),
        "border" => {
            // Shorthand `1px solid #333` — first token is the width, any token that parses
            // as a color is the border color. `none`/`hidden` is no border at all.
            let toks = split_ws_top(val);
            if toks
                .iter()
                .any(|t| t.eq_ignore_ascii_case("none") || t.eq_ignore_ascii_case("hidden"))
            {
                s.border = Some(0);
                return;
            }
            let w = toks.first().and_then(|t| parse_len(t, ctx));
            s.border = w.or(Some(1));
            for t in &toks {
                if let Some(c) = parse_color(t) {
                    s.border_color = Some(c);
                }
            }
        }
        "border-width" => {
            let w = val
                .split_whitespace()
                .next()
                .and_then(|t| parse_len(t, ctx));
            s.border = w.or(Some(1));
        }
        "border-color" => s.border_color = parse_color(val).or(s.border_color),
        "border-radius" => {
            let first = val.split(['/', ' ']).find(|t| !t.is_empty()).unwrap_or("");
            s.border_radius = parse_len(first, ctx).unwrap_or(s.border_radius)
        }
        "background" | "background-color" => {
            if rich {
                // Rich mode: `transparent` clears; a `background` shorthand without a colour
                // token resets the colour (CSS shorthand semantics).
                let tok = if prop == "background" {
                    split_ws_top(val)
                        .into_iter()
                        .find(|t| parse_color_rgba(t).is_some())
                } else {
                    Some(val)
                };
                match tok.and_then(parse_color_rgba) {
                    Some((c, a)) if a > 0 => s.background = Some(c),
                    Some(_) => s.background = None,
                    None if prop == "background" => s.background = None,
                    None => {}
                }
            } else {
                s.background = parse_color(val).or(s.background)
            }
        }
        "color" => s.text_color = parse_color(val).or(s.text_color),
        "position" => s.relative = val.eq_ignore_ascii_case("relative"),
        "top" => s.top = parse_len(val, ctx).unwrap_or(0),
        "left" => s.left = parse_len(val, ctx).unwrap_or(0),
        "font-size" => s.font_size_px = parse_len(val, ctx).or(s.font_size_px),
        _ => {}
    }
}

/// Marker `layout::cx::rich_stylesheet` leaves on a declaration value that was `!important`.
pub(super) const IMPORTANT_MARK: char = '\u{E003}';

/// Split `style="..."` on `;` (outside parentheses/quotes, so `url(data:...;base64,...)`
/// survives) into `(property, value, important)` declarations.
pub(super) fn split_declarations(style: &str) -> Vec<(&str, &str, bool)> {
    split_top(style, ';')
        .into_iter()
        .filter_map(|d| d.split_once(':'))
        .map(|(p, v)| {
            let v = v.trim();
            let stripped = strip_important(v);
            (p.trim(), stripped, stripped.len() != v.len())
        })
        .collect()
}

/// An element's declarations in CSS cascade order (lowest precedence first, so "last write
/// wins" is the cascade): author rules, inline `style=""`, author `!important`, inline
/// `!important` (CSS Cascade 4 §6.1). Author importance needs a sheet built by
/// [`super::cx::rich_stylesheet`] (`!important` survives there as [`IMPORTANT_MARK`]); a sheet
/// from `css::collect_stylesheet` has already lost it and cascades as before.
pub(super) fn cascade_ordered(
    doc: &Document,
    el_idx: usize,
    sheet: &crate::css::Stylesheet,
    index: Option<&crate::css::RuleIndex>,
) -> Vec<(String, String)> {
    let mut normal: Vec<(String, String)> = Vec::new();
    let mut important: Vec<(String, String)> = Vec::new();
    let none = match_state();
    for (p, v) in crate::css::cascade_declarations_indexed(doc, el_idx, sheet, index, &none) {
        let p = p.to_ascii_lowercase();
        match v.trim_end().strip_suffix(IMPORTANT_MARK) {
            Some(bare) => important.push((p, bare.trim_end().to_string())),
            None => normal.push((p, v.to_string())),
        }
    }
    if let Some(st) = doc.elements.get(el_idx).and_then(|e| e.attr("style")) {
        let mut inline_important = Vec::new();
        for (p, v, imp) in split_declarations(st) {
            let item = (p.to_ascii_lowercase(), v.to_string());
            if imp {
                inline_important.push(item);
            } else {
                normal.push(item);
            }
        }
        normal.extend(important);
        normal.extend(inline_important);
        return normal;
    }
    normal.extend(important);
    normal
}

fn strip_important(v: &str) -> &str {
    match v.to_ascii_lowercase().find("!important") {
        Some(i) => v[..i].trim_end(),
        None => v,
    }
}

/// Split `style="..."` on `;` into `property: value` declarations and apply each in order.
pub(super) fn apply_style_string(s: &mut BoxStyle, style: &str) {
    for decl in style.split(';') {
        let Some((prop, val)) = decl.split_once(':') else {
            continue;
        };
        apply_declaration(s, prop, val, None);
    }
}

/// Parse a `style="..."` attribute alone, with no cascade — used for the replaced-element
/// leaves (`replaced_atom`) and by this module's own tests. Production block-level layout goes
/// through `resolve_style` instead, which layers this same parsing on top of the `<style>`
/// cascade.
pub fn parse_style(style: &str) -> BoxStyle {
    let mut s = BoxStyle::default();
    apply_style_string(&mut s, style);
    s
}

/// The real entry point: resolve `el_idx`'s final effective style by running the CSS cascade
/// over every `<style>` rule that matches it (`css::cascade_declarations` — already sorted
/// lowest-to-highest precedence), applying each matched declaration in that order, and only
/// *then* layering this element's own inline `style="..."` on top. Inline always wins over any
/// stylesheet rule regardless of specificity (CSS2 §6.4.1) — putting it last, unconditionally,
/// is what implements that rule; it's not a specificity comparison at all.
pub fn resolve_style(doc: &Document, el_idx: usize, sheet: &crate::css::Stylesheet) -> BoxStyle {
    resolve_style_with(
        doc,
        el_idx,
        sheet,
        None,
        has_marks(sheet),
        &CustomProps::default(),
    )
    .0
}

/// [`resolve_style`] against a [`LayoutSheet`], whose rule index and importance marks are
/// computed once for the whole layout instead of per element. `parent_vars` are the custom
/// properties inherited from the element's parent (CSS Custom Properties §2: custom properties
/// inherit).
pub(super) fn resolve_layout_style(
    doc: &Document,
    el_idx: usize,
    sheet: &LayoutSheet,
    parent_vars: &CustomProps,
) -> (BoxStyle, CustomProps) {
    resolve_style_with(
        doc,
        el_idx,
        &sheet.sheet,
        Some(&sheet.index),
        sheet.marks,
        parent_vars,
    )
}

/// Custom properties (`--x`) in effect on one element: the inherited parent map overridden by
/// the element's own `--*` declarations in cascade order.
pub(super) type CustomProps = std::collections::BTreeMap<String, String>;

/// Compute an element's custom-property map from its parent's and its own declarations (in
/// increasing precedence). A `--*` declaration whose value is the guaranteed-invalid value is
/// still stored: it becomes invalid only when some `var()` uses it, which is what lets a
/// fallback apply (CSS Custom Properties §3).
pub(super) fn custom_properties<'a>(
    parent: &CustomProps,
    decls: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> CustomProps {
    let mut vars = parent.clone();
    for (p, v) in decls {
        if p.starts_with("--") {
            vars.insert(p.trim().to_string(), v.trim().to_string());
        }
    }
    vars
}

/// Substitute `var()` in every non-custom declaration against `vars` and apply the
/// invalid-at-computed-value-time rule: when a reference cannot be resolved the declaration is
/// dropped together with every earlier declaration of the same property, so that property
/// computes to `unset` (inherit for an inherited property, initial for the rest) instead of to
/// the previous cascade winner. Returns the surviving declarations in cascade order.
pub(super) fn substitute_declarations(
    decls: &[(String, String)],
    vars: &CustomProps,
) -> Vec<(String, String)> {
    use crate::css::computed::substitute_vars;
    let mut poisoned: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for (p, v) in decls {
        if !p.starts_with("--") && substitute_vars(v, vars, 0).is_none() {
            poisoned.insert(p.as_str());
        }
    }
    let mut out = Vec::with_capacity(decls.len());
    for (p, v) in decls {
        if p.starts_with("--") || poisoned.contains(p.as_str()) {
            continue;
        }
        if let Some(v) = substitute_vars(v, vars, 0) {
            out.push((p.clone(), v));
        }
    }
    out
}

fn resolve_style_with(
    doc: &Document,
    el_idx: usize,
    sheet: &crate::css::Stylesheet,
    index: Option<&crate::css::RuleIndex>,
    marks: bool,
    parent_vars: &CustomProps,
) -> (BoxStyle, CustomProps) {
    let mut s = BoxStyle::default();
    let mut decls: Vec<(String, String)> = Vec::new();
    if marks {
        decls = cascade_ordered(doc, el_idx, sheet, index);
    } else {
        let none = match_state();
        for (prop, val) in
            crate::css::cascade_declarations_indexed(doc, el_idx, sheet, index, &none)
        {
            decls.push((prop.to_string(), val.to_string()));
        }
        if let Some(el) = doc.elements.get(el_idx) {
            if let Some(style) = el.attr("style") {
                // Inline `!important` still wins over the (importance-blind) sheet.
                let mut imp = Vec::new();
                for (p, v, i) in split_declarations(style) {
                    if i {
                        imp.push((p.to_string(), v.to_string()));
                    } else {
                        decls.push((p.to_string(), v.to_string()));
                    }
                }
                decls.extend(imp);
            }
        }
    }
    let vars = custom_properties(
        parent_vars,
        decls.iter().map(|(p, v)| (p.as_str(), v.as_str())),
    );
    for (prop, val) in substitute_declarations(&decls, &vars) {
        apply_declaration(&mut s, &prop, &val, None);
    }
    (s, vars)
}

/// Does `sheet` carry importance sentinels (built by `rich_stylesheet`)?
/// The layout's stylesheet together with what every element's cascade needs from it,
/// computed once: the rule index and whether any declaration carries [`IMPORTANT_MARK`].
pub(super) struct LayoutSheet {
    sheet: crate::css::Stylesheet,
    index: crate::css::RuleIndex,
    marks: bool,
}

impl LayoutSheet {
    pub(super) fn new(sheet: crate::css::Stylesheet) -> LayoutSheet {
        LayoutSheet {
            index: crate::css::RuleIndex::new(&sheet),
            marks: has_marks(&sheet),
            sheet,
        }
    }

    pub(super) fn index(&self) -> &crate::css::RuleIndex {
        &self.index
    }
}

impl std::ops::Deref for LayoutSheet {
    type Target = crate::css::Stylesheet;
    fn deref(&self) -> &crate::css::Stylesheet {
        &self.sheet
    }
}

fn has_marks(sheet: &crate::css::Stylesheet) -> bool {
    sheet.rules.iter().any(|r| {
        r.declarations
            .iter()
            .any(|(_, v)| v.contains(IMPORTANT_MARK))
    })
}

thread_local! {
    static FOCUSED: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Run `f` with element `focused` taken as the one holding focus: `:focus`, `:focus-visible` and (for its ancestors)
/// `:focus-within` match while it runs, and it gets the user-agent focus ring unless the page styled its `outline`.
/// Keyboard modality is assumed, so `:focus-visible` matches wherever `:focus` does.
pub fn with_focus<R>(focused: Option<usize>, f: impl FnOnce() -> R) -> R {
    let prev = FOCUSED.with(|c| c.replace(focused));
    let out = f();
    FOCUSED.with(|c| c.set(prev));
    out
}

/// The element holding focus for the layout in progress.
pub(super) fn focused_element() -> Option<usize> {
    FOCUSED.with(std::cell::Cell::get)
}

/// What the cascade matches state pseudo-classes against: nothing, or the focused element.
fn match_state() -> crate::css::MatchState {
    match focused_element() {
        Some(idx) => crate::css::MatchState::forced(
            idx,
            crate::css::StateSet {
                focus: true,
                focus_visible: true,
                ..crate::css::StateSet::NONE
            },
        ),
        None => crate::css::MatchState::NONE,
    }
}
