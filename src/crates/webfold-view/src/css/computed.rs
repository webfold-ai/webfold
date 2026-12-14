//! Computed style: the cascade result after shorthand expansion, inheritance, `var()`
//! substitution and relative `font-size` resolution.
//!
//! Values are kept as normalised strings (this is not a typed CSS value system); typed
//! accessors exist for the properties accessibility rules need (colours, font size/weight,
//! visibility, outline/border visibility, opacity).

use super::color::{parse_css_color, parse_length_px, Rgba};
use super::selector::{MatchState, StateSet};
use super::{cascade_full_indexed, RuleIndex, Stylesheet};
use crate::dom::Document;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

/// Properties that inherit by default. Custom properties (`--*`) always inherit.
const INHERITED: &[&str] = &[
    "color",
    "font-family",
    "font-size",
    "font-style",
    "font-weight",
    "font-variant",
    "line-height",
    "letter-spacing",
    "word-spacing",
    "text-align",
    "text-indent",
    "text-transform",
    "text-shadow",
    "white-space",
    "visibility",
    "cursor",
    "direction",
    "list-style-type",
    "list-style-position",
    "quotes",
    "caret-color",
    "color-scheme",
    "pointer-events",
    "word-break",
    "overflow-wrap",
];

/// Properties whose change counts as a visible state indicator (SC 2.4.7 comparison).
pub const VISUAL_PROPERTIES: &[&str] = &[
    "outline-style",
    "outline-width",
    "outline-color",
    "outline-offset",
    "box-shadow",
    "background-color",
    "background-image",
    "color",
    "text-decoration-line",
    "text-decoration-color",
    "text-decoration-thickness",
    "text-shadow",
    "opacity",
    "filter",
    "transform",
    "font-weight",
    "font-style",
    "border-top-width",
    "border-top-style",
    "border-top-color",
    "border-right-width",
    "border-right-style",
    "border-right-color",
    "border-bottom-width",
    "border-bottom-style",
    "border-bottom-color",
    "border-left-width",
    "border-left-style",
    "border-left-color",
    "fill",
    "stroke",
];

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ComputedStyle {
    /// Every property except custom properties.
    values: BTreeMap<String, String>,
    /// Custom properties (`--*`). They all inherit, and a page can define thousands on `:root`,
    /// so a child shares its parent's map and copies it only when it declares its own.
    vars: Rc<BTreeMap<String, String>>,
}

impl ComputedStyle {
    pub fn get(&self, prop: &str) -> Option<&str> {
        if prop.starts_with("--") {
            self.vars.get(prop).map(String::as_str)
        } else {
            self.values.get(prop).map(String::as_str)
        }
    }

    /// All properties in name order. `--` names sort before every other property name, so the
    /// custom properties come first.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.vars
            .iter()
            .chain(self.values.iter())
            .map(|(k, v)| (k.as_str(), v.as_str()))
    }

    fn set(&mut self, prop: &str, val: &str) {
        self.values.insert(prop.to_string(), val.trim().to_string());
    }

    fn lower(&self, prop: &str) -> Option<String> {
        self.get(prop).map(|v| v.trim().to_ascii_lowercase())
    }

    /// The element's text colour (`color`), black when never declared. `currentcolor` cannot
    /// occur here (it is resolved to the inherited value while computing).
    pub fn color(&self) -> Rgba {
        self.get("color")
            .and_then(parse_css_color)
            .unwrap_or(Rgba::BLACK)
    }

    /// `background-color`, transparent when not declared.
    pub fn background_color(&self) -> Rgba {
        self.get("background-color")
            .and_then(parse_css_color)
            .unwrap_or(Rgba::TRANSPARENT)
    }

    /// True when the element paints a `background-image` (URL or gradient), which makes a
    /// pixel-exact contrast computation impossible.
    pub fn has_background_image(&self) -> bool {
        self.lower("background-image")
            .is_some_and(|v| v != "none" && !v.is_empty())
    }

    /// Computed font size in CSS px (16 when undeclared anywhere up the chain).
    pub fn font_size_px(&self) -> f64 {
        self.get("font-size")
            .and_then(|v| parse_length_px(v, 16.0))
            .unwrap_or(16.0)
    }

    /// Numeric font weight (400 when undeclared).
    pub fn font_weight(&self) -> u32 {
        self.get("font-weight")
            .and_then(|v| v.trim().parse::<u32>().ok())
            .unwrap_or(400)
    }

    pub fn opacity(&self) -> f32 {
        self.get("opacity")
            .and_then(|v| {
                let v = v.trim();
                match v.strip_suffix('%') {
                    Some(p) => p.parse::<f32>().ok().map(|x| x / 100.0),
                    None => v.parse::<f32>().ok(),
                }
            })
            .unwrap_or(1.0)
            .clamp(0.0, 1.0)
    }

    pub fn display_none(&self) -> bool {
        self.lower("display").is_some_and(|v| v == "none")
    }

    /// `visibility: hidden | collapse`.
    pub fn visibility_hidden(&self) -> bool {
        self.lower("visibility")
            .is_some_and(|v| v == "hidden" || v == "collapse")
    }

    /// WCAG large text: at least 24px, or at least 18.66px (14pt) and bold (700+).
    pub fn is_large_text(&self) -> bool {
        let px = self.font_size_px();
        px >= 24.0 || (px >= 18.66 && self.font_weight() >= 700)
    }

    fn length_is_zero(v: &str) -> bool {
        parse_length_px(v, 16.0).is_some_and(|px| px.abs() < f64::EPSILON)
    }

    /// Does the element paint an outline? `auto` always does; other styles need a non-zero
    /// width and a non-transparent colour.
    pub fn outline_visible(&self) -> bool {
        let style = self.lower("outline-style").unwrap_or_else(|| "none".into());
        if style == "none" || style == "hidden" {
            return false;
        }
        if style == "auto" {
            return true;
        }
        if self.get("outline-width").is_some_and(Self::length_is_zero) {
            return false;
        }
        match self.get("outline-color").map(str::trim) {
            Some(c) if !c.eq_ignore_ascii_case("currentcolor") => parse_css_color(c)
                .map(|c| !c.is_transparent())
                .unwrap_or(true),
            _ => true,
        }
    }

    /// Is the border on `side` (`top|right|bottom|left`) painted?
    pub fn border_visible(&self, side: &str) -> bool {
        let style = self
            .lower(&format!("border-{side}-style"))
            .unwrap_or_else(|| "none".into());
        if style == "none" || style == "hidden" {
            return false;
        }
        !self
            .get(&format!("border-{side}-width"))
            .is_some_and(Self::length_is_zero)
    }

    /// The border colour on `side`; `currentcolor`/missing resolves to the text colour.
    pub fn border_color(&self, side: &str) -> Rgba {
        self.get(&format!("border-{side}-color"))
            .and_then(parse_css_color)
            .unwrap_or_else(|| self.color())
    }

    /// Normalised values of [`VISUAL_PROPERTIES`] (lowercase, single spaces); properties that
    /// are unset are absent.
    pub fn visual_signature(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for p in VISUAL_PROPERTIES {
            if let Some(v) = self.get(p) {
                let norm = v
                    .to_ascii_lowercase()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                out.insert((*p).to_string(), norm);
            }
        }
        out
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Value helpers
// ─────────────────────────────────────────────────────────────────────────────

/// Split on top-level whitespace (outside parentheses and quotes).
fn split_ws(v: &str) -> Vec<&str> {
    let b = v.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut start: Option<usize> = None;
    for (i, &c) in b.iter().enumerate() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            b'"' | b'\'' => {
                quote = Some(c);
                start.get_or_insert(i);
            }
            b'(' => {
                depth += 1;
                start.get_or_insert(i);
            }
            b')' => depth -= 1,
            c if c.is_ascii_whitespace() && depth <= 0 => {
                if let Some(s) = start.take() {
                    out.push(&v[s..i]);
                }
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if let Some(s) = start {
        out.push(&v[s..]);
    }
    out
}

fn is_line_style(t: &str) -> bool {
    matches!(
        t,
        "none"
            | "hidden"
            | "dotted"
            | "dashed"
            | "solid"
            | "double"
            | "groove"
            | "ridge"
            | "inset"
            | "outset"
            | "auto"
    )
}

fn is_width_token(t: &str) -> bool {
    matches!(t, "thin" | "medium" | "thick") || parse_length_px(t, 16.0).is_some()
}

fn is_color_token(t: &str) -> bool {
    t == "currentcolor" || parse_css_color(t).is_some()
}

/// Expand a 1-4 value box shorthand into (top, right, bottom, left).
fn box_values<'a>(toks: &[&'a str]) -> Option<[&'a str; 4]> {
    match toks.len() {
        1 => Some([toks[0]; 4]),
        2 => Some([toks[0], toks[1], toks[0], toks[1]]),
        3 => Some([toks[0], toks[1], toks[2], toks[1]]),
        4 => Some([toks[0], toks[1], toks[2], toks[3]]),
        _ => None,
    }
}

fn font_size_keyword(t: &str) -> Option<f64> {
    Some(match t {
        "xx-small" => 9.0,
        "x-small" => 10.0,
        "small" => 13.0,
        "medium" => 16.0,
        "large" => 18.0,
        "x-large" => 24.0,
        "xx-large" => 32.0,
        _ => return None,
    })
}

fn resolve_font_size(v: &str, parent_px: f64) -> Option<f64> {
    let t = v.trim().to_ascii_lowercase();
    if let Some(k) = font_size_keyword(&t) {
        return Some(k);
    }
    match t.as_str() {
        "smaller" => return Some(parent_px / 1.2),
        "larger" => return Some(parent_px * 1.2),
        _ => {}
    }
    if let Some(p) = t.strip_suffix('%') {
        return p.trim().parse::<f64>().ok().map(|x| parent_px * x / 100.0);
    }
    parse_length_px(&t, parent_px)
}

fn fmt_px(px: f64) -> String {
    let r = (px * 100.0).round() / 100.0;
    if (r - r.round()).abs() < f64::EPSILON {
        format!("{}px", r as i64)
    } else {
        format!("{r}px")
    }
}

fn normalize_weight(v: &str) -> String {
    match v.trim().to_ascii_lowercase().as_str() {
        "normal" => "400".into(),
        "bold" | "bolder" => "700".into(),
        "lighter" => "300".into(),
        other => other.to_string(),
    }
}

/// Substitute `var(--name[, fallback])` references. `None` when a reference cannot be resolved
/// (the declaration is then invalid at computed-value time).
pub(crate) fn substitute_vars(
    value: &str,
    vars: &BTreeMap<String, String>,
    depth: u8,
) -> Option<String> {
    if !value.contains("var(") {
        return Some(value.to_string());
    }
    if depth > 8 {
        return None;
    }
    let mut out = String::new();
    let mut rest = value;
    while let Some(pos) = rest.find("var(") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 4..];
        // Find the matching close paren.
        let mut depth_p = 1i32;
        let mut end = None;
        for (i, c) in after.char_indices() {
            match c {
                '(' => depth_p += 1,
                ')' => {
                    depth_p -= 1;
                    if depth_p == 0 {
                        end = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let end = end?;
        let inner = &after[..end];
        let (name, fallback) = match inner.split_once(',') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (inner.trim(), None),
        };
        // A reference whose value is the guaranteed-invalid value (a cycle, an
        // over-deep chain) takes the fallback: CSS Custom Properties §3.
        let resolved = match vars
            .get(name)
            .and_then(|v| substitute_vars(v, vars, depth + 1))
        {
            Some(v) => v,
            None => substitute_vars(fallback?, vars, depth + 1)?,
        };
        out.push_str(&resolved);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

// ─────────────────────────────────────────────────────────────────────────────
// Declaration application
// ─────────────────────────────────────────────────────────────────────────────

fn apply_outline(s: &mut ComputedStyle, val: &str) {
    let (mut w, mut st, mut c) = (
        "medium".to_string(),
        "none".to_string(),
        "currentcolor".to_string(),
    );
    for t in split_ws(val) {
        let tl = t.to_ascii_lowercase();
        if is_line_style(&tl) {
            st = tl;
        } else if is_color_token(&tl) {
            c = tl;
        } else if is_width_token(&tl) {
            w = tl;
        }
    }
    s.set("outline-width", &w);
    s.set("outline-style", &st);
    s.set("outline-color", &c);
}

fn apply_border_side(s: &mut ComputedStyle, side: &str, val: &str) {
    let (mut w, mut st, mut c) = (
        "medium".to_string(),
        "none".to_string(),
        "currentcolor".to_string(),
    );
    for t in split_ws(val) {
        let tl = t.to_ascii_lowercase();
        if is_line_style(&tl) {
            st = tl;
        } else if is_color_token(&tl) {
            c = tl;
        } else if is_width_token(&tl) {
            w = tl;
        }
    }
    s.set(&format!("border-{side}-width"), &w);
    s.set(&format!("border-{side}-style"), &st);
    s.set(&format!("border-{side}-color"), &c);
}

fn apply_background(s: &mut ComputedStyle, val: &str) {
    let mut color = "transparent".to_string();
    let mut image = "none".to_string();
    for t in split_ws(val) {
        let tl = t.to_ascii_lowercase();
        if tl.contains("url(") || tl.contains("gradient(") {
            image = t.to_string();
        } else if parse_css_color(&tl).is_some() {
            color = tl;
        }
    }
    s.set("background-color", &color);
    s.set("background-image", &image);
}

fn apply_font_shorthand(s: &mut ComputedStyle, val: &str, parent_px: f64) {
    let toks = split_ws(val);
    let mut weight = "400".to_string();
    let mut style = "normal".to_string();
    for (i, t) in toks.iter().enumerate() {
        let tl = t.to_ascii_lowercase();
        let (size_part, lh_part) = match tl.split_once('/') {
            Some((a, b)) => (a.to_string(), Some(b.to_string())),
            None => (tl.clone(), None),
        };
        let is_size = font_size_keyword(&size_part).is_some()
            || matches!(size_part.as_str(), "smaller" | "larger")
            || (size_part.chars().any(|c| c.is_ascii_digit())
                && (size_part.ends_with('%')
                    || size_part.chars().any(|c| c.is_ascii_alphabetic())));
        if is_size {
            if let Some(px) = resolve_font_size(&size_part, parent_px) {
                s.set("font-size", &fmt_px(px));
                s.set("font-weight", &weight);
                s.set("font-style", &style);
                if let Some(lh) = lh_part {
                    s.set("line-height", &lh);
                }
                if let Some(fam) = toks.get(i + 1..) {
                    s.set("font-family", &fam.join(" "));
                }
                return;
            }
        }
        match tl.as_str() {
            "bold" | "bolder" => weight = "700".into(),
            "lighter" => weight = "300".into(),
            "italic" | "oblique" => style = tl.clone(),
            n if n.parse::<u32>().is_ok_and(|w| (100..=900).contains(&w)) => weight = n.into(),
            _ => {}
        }
    }
}

fn apply_declaration(s: &mut ComputedStyle, parent: Option<&ComputedStyle>, prop: &str, raw: &str) {
    let val = raw.trim();
    let lower = val.to_ascii_lowercase();
    let parent_px = parent.map_or(16.0, ComputedStyle::font_size_px);
    // CSS-wide keywords.
    match lower.as_str() {
        "inherit" => {
            match parent.and_then(|p| p.get(prop)) {
                Some(v) => {
                    let v = v.to_string();
                    s.set(prop, &v);
                }
                None => {
                    s.values.remove(prop);
                }
            }
            return;
        }
        "initial" => {
            s.values.remove(prop);
            return;
        }
        "unset" | "revert" | "revert-layer" => {
            if INHERITED.contains(&prop) {
                if let Some(v) = parent.and_then(|p| p.get(prop)) {
                    let v = v.to_string();
                    s.set(prop, &v);
                    return;
                }
            }
            s.values.remove(prop);
            return;
        }
        _ => {}
    }
    match prop {
        "outline" => apply_outline(s, val),
        "border" => {
            for side in SIDES {
                apply_border_side(s, side, val);
            }
        }
        "border-top" | "border-right" | "border-bottom" | "border-left" => {
            apply_border_side(s, &prop["border-".len()..], val);
        }
        "border-width" | "border-style" | "border-color" => {
            let kind = &prop["border-".len()..];
            if let Some(vals) = box_values(&split_ws(val)) {
                for (side, v) in SIDES.iter().zip(vals) {
                    s.set(&format!("border-{side}-{kind}"), v);
                }
            }
        }
        "background" => apply_background(s, val),
        "font" => apply_font_shorthand(s, val, parent_px),
        "font-size" => {
            if let Some(px) = resolve_font_size(val, parent_px) {
                s.set("font-size", &fmt_px(px));
            }
        }
        "font-weight" => s.set(prop, &normalize_weight(val)),
        "color" if lower == "currentcolor" => {
            if let Some(v) = parent.and_then(|p| p.get("color")) {
                let v = v.to_string();
                s.set("color", &v);
            }
        }
        "text-decoration" => {
            let mut lines = Vec::new();
            let mut color = None;
            for t in split_ws(&lower) {
                if matches!(t, "none" | "underline" | "overline" | "line-through") {
                    lines.push(t);
                } else if parse_css_color(t).is_some() {
                    color = Some(t);
                }
            }
            s.set(
                "text-decoration-line",
                if lines.is_empty() {
                    "none".to_string()
                } else {
                    lines.join(" ")
                }
                .as_str(),
            );
            if let Some(c) = color {
                s.set("text-decoration-color", c);
            }
            s.set(prop, val);
        }
        _ => s.set(prop, val),
    }
}

fn compute_with_parent(
    doc: &Document,
    el_idx: usize,
    author: &Stylesheet,
    author_index: Option<&RuleIndex>,
    ms: &MatchState,
    parent: Option<&ComputedStyle>,
) -> ComputedStyle {
    let decls = cascade_full_indexed(doc, el_idx, author, author_index, ms, true);
    let mut style = ComputedStyle::default();
    if let Some(p) = parent {
        for (k, v) in &p.values {
            if INHERITED.contains(&k.as_str()) {
                style.values.insert(k.clone(), v.clone());
            }
        }
        style.vars = Rc::clone(&p.vars);
    }
    let registered = &author.properties;
    for r in registered.iter().filter(|r| !r.inherits) {
        // a non-inheriting registered property starts from its initial value on every element
        let vars = Rc::make_mut(&mut style.vars);
        match &r.initial {
            Some(i) => {
                vars.insert(r.name.clone(), i.clone());
            }
            None => {
                vars.remove(&r.name);
            }
        }
    }
    for d in &decls {
        if d.property.starts_with("--") {
            let v = d.value.trim();
            if let Some(r) = registered.iter().find(|r| r.name == d.property) {
                if !v.contains("var(") && !super::matches_syntax(&r.syntax, v) {
                    continue; // invalid for the registered syntax: the declaration computes as `unset`
                }
            }
            Rc::make_mut(&mut style.vars).insert(d.property.clone(), v.to_string());
        }
    }
    for r in registered {
        if let Some(i) = &r.initial {
            if !style.vars.contains_key(&r.name) {
                Rc::make_mut(&mut style.vars).insert(r.name.clone(), i.clone());
            }
        }
    }
    for d in &decls {
        if d.property.starts_with("--") {
            continue;
        }
        let Some(value) = substitute_vars(&d.value, &style.vars, 0) else {
            continue; // invalid at computed-value time: behaves as `unset`, i.e. keep inherited
        };
        apply_declaration(&mut style, parent, &d.property, &value);
    }
    style
        .values
        .entry("font-size".to_string())
        .or_insert_with(|| "16px".to_string());
    style
}

/// Ancestor chain of `el_idx`, root first, ending with `el_idx`.
fn chain_to_root(doc: &Document, el_idx: usize) -> Vec<usize> {
    let mut chain = vec![el_idx];
    let mut cur = doc.elements.get(el_idx).and_then(|e| e.node.parent);
    while let Some(p) = cur {
        if chain.len() > doc.elements.len() {
            break;
        }
        chain.push(p);
        cur = doc.elements.get(p).and_then(|e| e.node.parent);
    }
    chain.reverse();
    chain
}

/// Computed style of `el_idx` in its default (no forced interaction state) condition,
/// including the UA stylesheet, the author sheet, inline `style=""`, inheritance and `var()`.
pub fn computed_style(doc: &Document, sheet: &Stylesheet, el_idx: usize) -> ComputedStyle {
    computed_style_with_state(doc, sheet, el_idx, StateSet::NONE)
}

/// Computed style of `el_idx` while `states` are forced on it (`:hover`, `:focus`,
/// `:focus-visible`, `:active`, `:checked`, `:disabled`). Ancestors see `:hover`/`:active`/
/// `:focus-within` as browsers do.
pub fn computed_style_with_state(
    doc: &Document,
    sheet: &Stylesheet,
    el_idx: usize,
    states: StateSet,
) -> ComputedStyle {
    computed_style_with_state_indexed(doc, sheet, None, el_idx, states)
}

/// Computed style of `el_idx` under an explicit match state (`ms.target` carries `:focus`/`:hover` for its ancestors too).
pub fn computed_style_matching(
    doc: &Document,
    sheet: &Stylesheet,
    el_idx: usize,
    ms: &MatchState,
) -> ComputedStyle {
    let mut parent: Option<ComputedStyle> = None;
    for idx in chain_to_root(doc, el_idx) {
        parent = Some(compute_with_parent(
            doc,
            idx,
            sheet,
            None,
            ms,
            parent.as_ref(),
        ));
    }
    parent.unwrap_or_default()
}

fn computed_style_with_state_indexed(
    doc: &Document,
    sheet: &Stylesheet,
    index: Option<&RuleIndex>,
    el_idx: usize,
    states: StateSet,
) -> ComputedStyle {
    let ms = if states.is_none() {
        MatchState::NONE
    } else {
        MatchState::forced(el_idx, states)
    };
    let mut parent: Option<ComputedStyle> = None;
    for idx in chain_to_root(doc, el_idx) {
        parent = Some(compute_with_parent(
            doc,
            idx,
            sheet,
            index,
            &ms,
            parent.as_ref(),
        ));
    }
    parent.unwrap_or_default()
}

/// Caches default-state computed styles so auditing a whole document does not recompute each
/// ancestor chain per element, and indexes the sheet's rules so each element is matched only
/// against rules that can apply to it.
pub struct StyleResolver<'a> {
    doc: &'a Document,
    sheet: &'a Stylesheet,
    index: RuleIndex,
    cache: RefCell<HashMap<usize, Rc<ComputedStyle>>>,
}

impl<'a> StyleResolver<'a> {
    pub fn new(doc: &'a Document, sheet: &'a Stylesheet) -> Self {
        StyleResolver {
            doc,
            sheet,
            index: RuleIndex::new(sheet),
            cache: RefCell::new(HashMap::new()),
        }
    }

    pub fn style(&self, el_idx: usize) -> Rc<ComputedStyle> {
        if let Some(hit) = self.cache.borrow().get(&el_idx) {
            return Rc::clone(hit);
        }
        let mut parent: Option<Rc<ComputedStyle>> = None;
        for idx in chain_to_root(self.doc, el_idx) {
            let cached = self.cache.borrow().get(&idx).cloned();
            let st = match cached {
                Some(s) => s,
                None => {
                    let computed = Rc::new(compute_with_parent(
                        self.doc,
                        idx,
                        self.sheet,
                        Some(&self.index),
                        &MatchState::NONE,
                        parent.as_deref(),
                    ));
                    self.cache.borrow_mut().insert(idx, Rc::clone(&computed));
                    computed
                }
            };
            parent = Some(st);
        }
        parent.unwrap_or_default()
    }

    pub fn style_with_state(&self, el_idx: usize, states: StateSet) -> ComputedStyle {
        computed_style_with_state_indexed(self.doc, self.sheet, Some(&self.index), el_idx, states)
    }
}
