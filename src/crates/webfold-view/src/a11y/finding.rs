//! The stable finding type, rule registry types and the shared audit context.

use super::accname::NameComputer;
use crate::css::{ComputedStyle, Rgba, StyleResolver, Stylesheet};
use crate::dom::{ChildRef, Document};
use crate::layout::{self, ElementRect};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// WCAG conformance level of the success criterion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    A,
    AA,
    AAA,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::A => "A",
            Level::AA => "AA",
            Level::AAA => "AAA",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Minor,
    Moderate,
    Serious,
    Critical,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Minor => "minor",
            Severity::Moderate => "moderate",
            Severity::Serious => "serious",
            Severity::Critical => "critical",
        }
    }
}

/// Whether a finding follows from the DOM/CSS alone (`Deterministic`) or depends on a
/// heuristic or on intent the static page cannot reveal (`Advisory`, needs human review).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Confidence {
    Deterministic,
    Advisory,
}

impl Confidence {
    pub fn as_str(self) -> &'static str {
        match self {
            Confidence::Deterministic => "deterministic",
            Confidence::Advisory => "advisory",
        }
    }
}

/// One accessibility finding. `selector` is a stable CSS path (see [`css_path`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A11yFinding {
    /// Stable rule id (see [`rule_catalog`](super::rule_catalog)).
    pub rule: &'static str,
    /// WCAG success criterion number, e.g. `"1.4.3"`.
    pub sc: &'static str,
    pub level: Level,
    pub severity: Severity,
    pub confidence: Confidence,
    /// Document index of the offending element, when the finding is about one.
    pub el_idx: Option<usize>,
    pub selector: String,
    pub message: String,
    /// Machine-checkable facts behind the finding (measured values, attribute values).
    pub evidence: String,
}

impl A11yFinding {
    pub fn is_advisory(&self) -> bool {
        self.confidence == Confidence::Advisory
    }

    /// A single stable line: `sc|rule|level|severity|confidence|selector|message`.
    pub fn summary_line(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}",
            self.sc,
            self.rule,
            self.level.as_str(),
            self.severity.as_str(),
            self.confidence.as_str(),
            self.selector,
            self.message
        )
    }
}

/// Rule-level determinism, documented in the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleKind {
    /// Every finding the rule emits is [`Confidence::Deterministic`].
    Deterministic,
    /// Every finding the rule emits is [`Confidence::Advisory`].
    Advisory,
    /// The rule emits both; each finding says which.
    Mixed,
}

pub type RuleFn = fn(&AuditCx<'_>) -> Vec<A11yFinding>;

#[derive(Clone, Copy)]
pub struct RuleInfo {
    pub id: &'static str,
    pub sc: &'static str,
    pub level: Level,
    pub kind: RuleKind,
    /// What is checked and what limits the check.
    pub doc: &'static str,
    pub run: RuleFn,
}

/// Viewport used for geometry-dependent rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewportParams {
    pub width: i64,
    pub height: i64,
    /// Width at which SC 1.4.10 Reflow is evaluated (320 CSS px = 1280px at 400% zoom).
    pub reflow_width: i64,
}

impl Default for ViewportParams {
    fn default() -> Self {
        ViewportParams {
            width: 1280,
            height: 720,
            reflow_width: 320,
        }
    }
}

impl ViewportParams {
    pub fn new(width: i64, height: i64) -> Self {
        ViewportParams {
            width,
            height,
            ..ViewportParams::default()
        }
    }
}

/// Everything a rule needs, with per-document caches.
pub struct AuditCx<'a> {
    pub doc: &'a Document,
    pub sheet: &'a Stylesheet,
    pub viewport: ViewportParams,
    pub styles: &'a StyleResolver<'a>,
    pub names: NameComputer<'a>,
    elements: OnceCell<Vec<usize>>,
    rendered: RefCell<HashMap<usize, bool>>,
    geometry: OnceCell<Vec<ElementRect>>,
    reflow_geometry: OnceCell<Vec<ElementRect>>,
}

impl<'a> AuditCx<'a> {
    pub fn new(
        doc: &'a Document,
        sheet: &'a Stylesheet,
        viewport: ViewportParams,
        styles: &'a StyleResolver<'a>,
    ) -> Self {
        AuditCx {
            doc,
            sheet,
            viewport,
            styles,
            names: NameComputer::with_styles(doc, styles),
            elements: OnceCell::new(),
            rendered: RefCell::new(HashMap::new()),
            geometry: OnceCell::new(),
            reflow_geometry: OnceCell::new(),
        }
    }

    /// Every element reachable from the document element, in document order (root included).
    pub fn elements(&self) -> &[usize] {
        self.elements.get_or_init(|| {
            let mut out = Vec::new();
            if let Some(root) = self.doc.document_element {
                out.push(root);
                self.doc.walk_children(root, &mut |i, _| out.push(i));
            }
            out
        })
    }

    pub fn tag(&self, el: usize) -> String {
        self.doc
            .elements
            .get(el)
            .map(|e| e.tag_name.to_ascii_lowercase())
            .unwrap_or_default()
    }

    pub fn attr(&self, el: usize, key: &str) -> Option<&'a str> {
        self.doc.elements.get(el)?.attr(key)
    }

    pub fn has_attr(&self, el: usize, key: &str) -> bool {
        self.attr(el, key).is_some()
    }

    pub fn attr_lower(&self, el: usize, key: &str) -> Option<String> {
        self.attr(el, key).map(|v| v.trim().to_ascii_lowercase())
    }

    pub fn parent(&self, el: usize) -> Option<usize> {
        self.doc.elements.get(el).and_then(|e| e.node.parent)
    }

    pub fn style(&self, el: usize) -> Rc<ComputedStyle> {
        self.styles.style(el)
    }

    pub fn role(&self, el: usize) -> String {
        super::roles::effective_role(self.doc, el)
    }

    pub fn name(&self, el: usize) -> String {
        self.names.name(el)
    }

    /// Own non-whitespace text (direct text-node children only).
    pub fn own_text(&self, el: usize) -> String {
        let mut out = String::new();
        if let Some(e) = self.doc.elements.get(el) {
            for c in &e.node.children {
                if let ChildRef::Text(i) = c {
                    if let Some(n) = self.doc.nodes.get(*i) {
                        out.push_str(&n.node_value);
                        out.push(' ');
                    }
                }
            }
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Not removed from rendering by `display:none`, `hidden`, or a non-rendered tag, on the
    /// element or any ancestor.
    pub fn is_rendered(&self, el: usize) -> bool {
        if let Some(v) = self.rendered.borrow().get(&el) {
            return *v;
        }
        let own = {
            let st = self.style(el);
            !st.display_none()
                && !matches!(
                    self.tag(el).as_str(),
                    "script" | "style" | "template" | "head" | "title" | "meta" | "link"
                )
        };
        let v = own && self.parent(el).is_none_or(|p| self.is_rendered(p));
        self.rendered.borrow_mut().insert(el, v);
        v
    }

    /// Rendered and not `visibility:hidden`.
    pub fn is_visible(&self, el: usize) -> bool {
        self.is_rendered(el) && !self.style(el).visibility_hidden()
    }

    /// Hidden from assistive technology: `aria-hidden="true"` on the element or an ancestor.
    pub fn is_aria_hidden(&self, el: usize) -> bool {
        let mut cur = Some(el);
        while let Some(i) = cur {
            if self
                .attr_lower(i, "aria-hidden")
                .is_some_and(|v| v == "true")
            {
                return true;
            }
            cur = self.parent(i);
        }
        false
    }

    /// Disabled: natively, via `aria-disabled="true"`, on the element or an ancestor control.
    pub fn is_disabled(&self, el: usize) -> bool {
        if crate::css::natively_disabled(self.doc, el) {
            return true;
        }
        let mut cur = Some(el);
        while let Some(i) = cur {
            if self
                .attr_lower(i, "aria-disabled")
                .is_some_and(|v| v == "true")
            {
                return true;
            }
            cur = self.parent(i);
        }
        false
    }

    /// Layout rectangles at the audit viewport (computed once).
    pub fn geometry(&self) -> &[ElementRect] {
        self.geometry.get_or_init(|| {
            layout::layout_page_with_geometry(self.doc, self.viewport.width, self.viewport.height).1
        })
    }

    /// Layout rectangles at the reflow viewport (computed once).
    pub fn reflow_geometry(&self) -> &[ElementRect] {
        self.reflow_geometry.get_or_init(|| {
            layout::layout_page_with_geometry(
                self.doc,
                self.viewport.reflow_width,
                self.viewport.height,
            )
            .1
        })
    }

    pub fn selector(&self, el: usize) -> String {
        css_path(self.doc, el)
    }

    /// Build a finding about `el`.
    #[allow(clippy::too_many_arguments)]
    pub fn finding(
        &self,
        info: (&'static str, &'static str, Level),
        severity: Severity,
        confidence: Confidence,
        el: Option<usize>,
        message: impl Into<String>,
        evidence: impl Into<String>,
    ) -> A11yFinding {
        A11yFinding {
            rule: info.0,
            sc: info.1,
            level: info.2,
            severity,
            confidence,
            el_idx: el,
            selector: el.map(|e| self.selector(e)).unwrap_or_default(),
            message: message.into(),
            evidence: evidence.into(),
        }
    }
}

fn escape_ident(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            out.push(c);
        } else {
            out.push('\\');
            out.push(c);
        }
    }
    out
}

fn element_children(doc: &Document, parent: usize) -> Vec<usize> {
    doc.elements
        .get(parent)
        .map(|p| {
            p.node
                .children
                .iter()
                .filter_map(|c| match c {
                    ChildRef::Element(i) => Some(*i),
                    ChildRef::Text(_) => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A stable CSS path for `el_idx`: `tag#id` when the id is unique in the document, otherwise
/// the chain from the nearest uniquely-identified ancestor (or the root) with
/// `:nth-of-type(n)` added wherever same-tag siblings exist.
pub fn css_path(doc: &Document, el_idx: usize) -> String {
    let unique_id = |i: usize| -> Option<String> {
        let id = doc
            .elements
            .get(i)?
            .id
            .as_deref()
            .filter(|s| !s.is_empty())?;
        let n = doc
            .elements
            .iter()
            .filter(|e| e.id.as_deref() == Some(id))
            .count();
        (n == 1).then(|| id.to_string())
    };
    let mut segs = Vec::new();
    let mut cur = Some(el_idx);
    while let Some(i) = cur {
        let Some(e) = doc.elements.get(i) else {
            break;
        };
        let tag = e.tag_name.to_ascii_lowercase();
        if let Some(id) = unique_id(i) {
            segs.push(format!("{tag}#{}", escape_ident(&id)));
            break;
        }
        let mut seg = tag.clone();
        if let Some(p) = e.node.parent {
            let same: Vec<usize> = element_children(doc, p)
                .into_iter()
                .filter(|s| {
                    doc.elements
                        .get(*s)
                        .is_some_and(|x| x.tag_name.eq_ignore_ascii_case(&tag))
                })
                .collect();
            if same.len() > 1 {
                if let Some(pos) = same.iter().position(|s| *s == i) {
                    seg.push_str(&format!(":nth-of-type({})", pos + 1));
                }
            }
        }
        segs.push(seg);
        cur = e.node.parent;
    }
    segs.reverse();
    segs.join(" > ")
}

// ── colour helpers ──────────────────────────────────────────────────────────────────────

fn channel_luminance(c: u8) -> f64 {
    let v = f64::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG relative luminance of an (opaque) colour.
pub fn relative_luminance(c: Rgba) -> f64 {
    0.2126 * channel_luminance(c.r)
        + 0.7152 * channel_luminance(c.g)
        + 0.0722 * channel_luminance(c.b)
}

/// WCAG contrast ratio of two opaque colours (double precision, unrounded).
pub fn contrast(a: Rgba, b: Rgba) -> f64 {
    let (l1, l2) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn hex(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}
