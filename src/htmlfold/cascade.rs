//! Cascade: DOM + [`Stylesheet`] → one [`CellStyle`] per element, folded once.
//!
//! Two-level cache, `Table<u128, Table<u32, Rc<CellStyle>>>` — outer key is
//! the element's *matched rule set* (sorted rule indices, interned to a
//! `u128`), inner key is the parent style's identity. Two elements matching
//! the identical rule set, under the identical parent style, are guaranteed
//! to resolve to the identical `CellStyle` *by construction* — the cache
//! can't be wrong about that regardless of which raw classes produced the
//! match, which is the exact bug an earlier attempt hit tonight by keying on
//! a guessed-relevant class subset instead of the actual matched rules.

use crate::htmlfold::css::Stylesheet;
use crate::htmlfold::dom::{Dom, NodeData, NodeId};
use apeiron::map::hashtrinity::Table;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub u8, pub u8, pub u8);

impl Color {
    pub const BLACK: Color = Color(0, 0, 0);
}

/// The resolved style properties this engine understands. Deliberately
/// leaner than a browser's full computed-style set — grown as real fixtures
/// need more, not speculatively.
#[derive(Clone, Debug, PartialEq)]
pub struct CellStyle {
    pub color: Color,
    pub background_color: Option<Color>,
    pub font_size: f32,
    pub bold: bool,
    pub italic: bool,
    pub text_align: TextAlign,
    pub border: bool,
    pub padding_top: f32,
    pub padding_right: f32,
    pub padding_bottom: f32,
    pub padding_left: f32,
    /// Explicit `width:` (spreadsheet exports set this per cell, in pt/px, to
    /// the author's real intended column width) — `None` falls back to
    /// content-measured auto-sizing. Non-inherited, like `border`/`padding`.
    pub width: Option<f32>,
}

impl CellStyle {
    pub fn padding_h(&self) -> f32 {
        self.padding_left + self.padding_right
    }
    pub fn padding_v(&self) -> f32 {
        self.padding_top + self.padding_bottom
    }
}

impl Default for CellStyle {
    fn default() -> Self {
        CellStyle {
            color: Color::BLACK,
            background_color: None,
            font_size: 12.0,
            bold: false,
            italic: false,
            text_align: TextAlign::Left,
            border: false,
            padding_top: 2.0,
            padding_right: 2.0,
            padding_bottom: 2.0,
            padding_left: 2.0,
            width: None,
        }
    }
}

/// Whether inheriting `own`'s declarations into `inherited`'s baseline
/// actually changes each field — used only to decide sharing, not correctness.
impl CellStyle {
    fn merge(&mut self, decls: &crate::htmlfold::css::Declarations) {
        if let Some(v) = decls.get("color") {
            if let Some(c) = parse_color(v) {
                self.color = c;
            }
        }
        if let Some(v) = decls
            .get("background-color")
            .or_else(|| decls.get("background"))
        {
            self.background_color = parse_color(v);
        }
        if let Some(v) = decls.get("font-size") {
            if let Some(px) = parse_length(v) {
                self.font_size = px;
            }
        }
        if let Some(v) = decls.get("font-weight") {
            self.bold = v == "bold" || v.parse::<u32>().is_ok_and(|n| n >= 600);
        }
        if let Some(v) = decls.get("font-style") {
            self.italic = v == "italic" || v == "oblique";
        }
        if let Some(v) = decls.get("text-align") {
            self.text_align = match v {
                "center" => TextAlign::Center,
                "right" => TextAlign::Right,
                _ => TextAlign::Left,
            };
        }
        if let Some(v) = decls.get("border") {
            self.border = v != "none" && !v.trim_start().starts_with('0');
        }
        // Shorthand first (TRBL order, 1-4 values, same shape as CSS
        // `margin`), then longhands — applied after, so a longhand always
        // wins over a shorthand regardless of source order. Real CSS
        // considers source order between the two; PhpSpreadsheet-style
        // exports use one form or the other, not both mixed in one rule, so
        // this simplification doesn't cost real-world correctness here.
        if let Some(v) = decls.get("padding") {
            let vals: Vec<f32> = v.split_whitespace().filter_map(parse_length).collect();
            let (t, r, b, l) = match vals.as_slice() {
                [all] => (*all, *all, *all, *all),
                [v, h] => (*v, *h, *v, *h),
                [t, h, b] => (*t, *h, *b, *h),
                [t, r, b, l] => (*t, *r, *b, *l),
                _ => (
                    self.padding_top,
                    self.padding_right,
                    self.padding_bottom,
                    self.padding_left,
                ),
            };
            self.padding_top = t;
            self.padding_right = r;
            self.padding_bottom = b;
            self.padding_left = l;
        }
        if let Some(v) = decls.get("padding-top").and_then(parse_length) {
            self.padding_top = v;
        }
        if let Some(v) = decls.get("padding-right").and_then(parse_length) {
            self.padding_right = v;
        }
        if let Some(v) = decls.get("padding-bottom").and_then(parse_length) {
            self.padding_bottom = v;
        }
        if let Some(v) = decls.get("padding-left").and_then(parse_length) {
            self.padding_left = v;
        }
        if let Some(v) = decls.get("width") {
            if let Some(px) = parse_length(v) {
                self.width = Some(px);
            }
        }
    }

    /// Non-inherited properties reset to default on a fresh element — CSS's
    /// own rule (background/border/padding don't inherit; color/font do).
    fn start_from_inherited(parent: &CellStyle) -> CellStyle {
        CellStyle {
            color: parent.color,
            background_color: None,
            font_size: parent.font_size,
            bold: parent.bold,
            italic: parent.italic,
            text_align: parent.text_align,
            border: false,
            padding_top: CellStyle::default().padding_top,
            padding_right: CellStyle::default().padding_right,
            padding_bottom: CellStyle::default().padding_bottom,
            padding_left: CellStyle::default().padding_left,
            width: None,
        }
    }
}

fn parse_length(v: &str) -> Option<f32> {
    let v = v.trim();
    let num = v.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
    num.parse::<f32>().ok()
}

fn parse_color(v: &str) -> Option<Color> {
    let v = v.trim();
    if let Some(hex) = v.strip_prefix('#') {
        let hex = if hex.len() == 3 {
            hex.chars().flat_map(|c| [c, c]).collect::<String>()
        } else {
            hex.to_string()
        };
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some(Color(r, g, b));
        }
        return None;
    }
    if let Some(inner) = v.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<u8> = inner
            .split(',')
            .filter_map(|p| p.trim().parse().ok())
            .collect();
        if parts.len() == 3 {
            return Some(Color(parts[0], parts[1], parts[2]));
        }
        return None;
    }
    match v {
        "black" => Some(Color(0, 0, 0)),
        "white" => Some(Color(255, 255, 255)),
        "red" => Some(Color(255, 0, 0)),
        "green" => Some(Color(0, 128, 0)),
        "blue" => Some(Color(0, 0, 255)),
        "gray" | "grey" => Some(Color(128, 128, 128)),
        _ => None,
    }
}

/// Interns an `Rc<CellStyle>`'s identity to a small `u32` — see `MergeCache`
/// below. `keep_alive` holds a clone of every `Rc` it assigns an id to, which
/// is what makes the pointer-derived key safe: while this struct lives, none
/// of those addresses can be freed and handed to an unrelated later `Rc::new`.
#[derive(Default)]
struct StyleIdentity {
    by_ptr: Table<usize, u32>,
    keep_alive: Vec<Rc<CellStyle>>,
}

impl StyleIdentity {
    fn id_for(&mut self, style: &Rc<CellStyle>) -> u32 {
        let ptr = Rc::as_ptr(style) as usize;
        if let Some(&id) = self.by_ptr.get(&ptr) {
            return id;
        }
        let id = self.keep_alive.len() as u32;
        self.keep_alive.push(style.clone());
        self.by_ptr.put(ptr, id);
        id
    }
}

/// Interns a sorted `Vec<usize>` of matched rule indices to a `u128` — up to
/// four rule indices packed directly (16 bits each, plenty for any real
/// stylesheet), overflow falls back to a per-element key (never shared, but
/// still correct) rather than lossily truncating.
fn pack_rule_set(rules: &[usize]) -> u128 {
    if rules.len() > 6 || rules.iter().any(|&r| r > u16::MAX as usize) {
        return u128::MAX; // sentinel: caller must use a precise key instead
    }
    let mut key = 0u128;
    for (i, &r) in rules.iter().enumerate() {
        key |= (r as u128 + 1) << (i * 20);
    }
    key
}

#[derive(Default)]
pub struct MergeCache {
    identity: StyleIdentity,
    by_key: Table<u128, Table<u32, Rc<CellStyle>>>,
    // Rule sets too large for `pack_rule_set` (rare) skip the shared cache
    // and resolve directly every time — correct, just not deduplicated.
}

impl MergeCache {
    fn get_or_insert(
        &mut self,
        rule_key: u128,
        inherited: &Rc<CellStyle>,
        resolve: impl FnOnce() -> CellStyle,
    ) -> Rc<CellStyle> {
        if rule_key == u128::MAX {
            return Rc::new(resolve());
        }
        let parent_id = self.identity.id_for(inherited);
        if let Some(hit) = self
            .by_key
            .get(&rule_key)
            .and_then(|inner| inner.get(&parent_id))
        {
            return hit.clone();
        }
        let value = resolve();
        let result = if value == **inherited {
            inherited.clone()
        } else {
            Rc::new(value)
        };
        let mut fresh: Table<u32, Rc<CellStyle>> = Table::new();
        fresh.put(parent_id, result.clone());
        self.by_key.insert_with(rule_key, fresh, |_new, mut old| {
            old.put(parent_id, result.clone());
            old
        });
        result
    }
}

/// One `Rc<CellStyle>` per DOM node, in document order (index = `NodeId`).
pub fn compute(dom: &Dom, css: &Stylesheet) -> Vec<Rc<CellStyle>> {
    let mut out = vec![Rc::new(CellStyle::default()); dom.nodes.len()];
    let mut cache = MergeCache::default();
    let root_style = Rc::new(CellStyle::default());
    walk(dom, dom.root(), root_style, css, &mut cache, &mut out);
    out
}

fn walk(
    dom: &Dom,
    id: NodeId,
    inherited: Rc<CellStyle>,
    css: &Stylesheet,
    cache: &mut MergeCache,
    out: &mut [Rc<CellStyle>],
) {
    let is_element = matches!(&dom.node(id).data, NodeData::Element { .. });
    let style = if is_element {
        let mut matched = css.matching_rules(dom, id);
        // An inline `style` attribute is inherently per-element — two
        // elements matching the identical stylesheet rule set can still have
        // completely different inline overrides, so `rule_key` alone (which
        // only reflects stylesheet rules) cannot safely key the shared cache
        // for them. Route through the same "never share" path `precise`
        // already provides rather than inventing a second mechanism.
        let precise = dom.node(id).attr("style").is_some()
            || (css.needs_precise_match_ids && dom.node(id).attr("id").is_some());
        let rule_key = if precise {
            u128::MAX
        } else {
            matched.sort_unstable();
            pack_rule_set(&matched)
        };
        cache.get_or_insert(rule_key, &inherited, || {
            let mut resolved = CellStyle::start_from_inherited(&inherited);
            for &rule_index in &matched {
                resolved.merge(&css.rule(rule_index).declarations);
            }
            if let Some(inline) = dom.node(id).attr("style") {
                resolved.merge(&crate::htmlfold::css::Declarations(parse_inline(inline)));
            }
            resolved
        })
    } else {
        inherited.clone()
    };
    out[id] = style.clone();
    for &child in &dom.node(id).children {
        walk(dom, child, style.clone(), css, cache, out);
    }
}

fn parse_inline(style_attr: &str) -> Vec<(String, String)> {
    style_attr
        .split(';')
        .filter_map(|decl| decl.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_declarations_resolve_and_inherit() {
        let dom =
            crate::htmlfold::dom::parse(r#"<div style="color:#ff0000"><p class="x">hi</p></div>"#);
        let css = Stylesheet::parse(".x { font-weight: bold; }");
        let styles = compute(&dom, &css);
        let p = dom.nodes.iter().position(|n| n.tag() == Some("p")).unwrap();
        assert_eq!(
            styles[p].color,
            Color(255, 0, 0),
            "color inherits from the div's inline style"
        );
        assert!(styles[p].bold, "font-weight from the class rule applies");
    }

    #[test]
    fn identical_rule_sets_share_the_same_rc() {
        // The tonight-bug regression test, one level up: cells under
        // differently-classed (but CSS-irrelevant) rows must not just match
        // the same rules (css.rs already covers that) but actually SHARE one
        // Rc<CellStyle> once resolved.
        let dom = crate::htmlfold::dom::parse(
            r#"<table><tr class="row0"><td class="c">a</td></tr><tr class="row1"><td class="c">b</td></tr></table>"#,
        );
        let css = Stylesheet::parse(".c { font-weight: bold; }");
        let styles = compute(&dom, &css);
        let cells: Vec<NodeId> = dom
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.tag() == Some("td"))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(cells.len(), 2);
        assert!(
            Rc::ptr_eq(&styles[cells[0]], &styles[cells[1]]),
            "must share one Rc, not fork per row"
        );
    }

    #[test]
    fn inline_style_never_shares_across_elements_with_the_same_matched_rules() {
        // Found by layout.rs's explicit-width test: two elements with an
        // empty (or otherwise identical) matched-rule set both pack to the
        // same `rule_key`. Without special-casing inline style, the second
        // element's own `style="..."` was silently discarded on a cache hit
        // — the cache never even ran its resolve closure for it. This is the
        // same *class* of bug as the row0/row1 fork-tonight collision, just
        // from a different, missed source of per-element data.
        let dom = crate::htmlfold::dom::parse(
            r#"<table><tr>
                 <td style="width:200pt">a</td>
                 <td style="width:50pt">b</td>
               </tr></table>"#,
        );
        let css = Stylesheet::parse("");
        let styles = compute(&dom, &css);
        let cells: Vec<NodeId> = dom
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.tag() == Some("td"))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(cells.len(), 2);
        assert_eq!(styles[cells[0]].width, Some(200.0));
        assert_eq!(
            styles[cells[1]].width,
            Some(50.0),
            "second cell's own inline width must not be lost to a cache hit"
        );
    }

    #[test]
    fn non_inherited_properties_do_not_leak_to_children() {
        let dom = crate::htmlfold::dom::parse(r#"<div class="bordered"><p>x</p></div>"#);
        let css =
            Stylesheet::parse(".bordered { border: 1px solid black; background-color: red; }");
        let styles = compute(&dom, &css);
        let p = dom.nodes.iter().position(|n| n.tag() == Some("p")).unwrap();
        assert!(!styles[p].border, "border must not inherit");
        assert_eq!(
            styles[p].background_color, None,
            "background must not inherit"
        );
    }

    #[test]
    fn padding_longhands_override_shorthand_per_side() {
        let dom = crate::htmlfold::dom::parse(r#"<td class="x">a</td>"#);
        let css = Stylesheet::parse(".x { padding: 10px; padding-top: 2px; padding-bottom: 3px; }");
        let styles = compute(&dom, &css);
        let td = dom
            .nodes
            .iter()
            .position(|n| n.tag() == Some("td"))
            .unwrap();
        assert_eq!(styles[td].padding_top, 2.0);
        assert_eq!(styles[td].padding_bottom, 3.0);
        assert_eq!(
            styles[td].padding_left, 10.0,
            "unset longhand keeps the shorthand's value"
        );
        assert_eq!(styles[td].padding_right, 10.0);
    }
}
