//! One entry per crawled page, index-aligned with `pages`. Fetches linked stylesheets, lays the page out at a desktop and a mobile viewport, runs the a11y rule engine, and records element geometry and computed-style facts.
//!
//! Contract: this file owns `LayoutFacts` and `collect`. Add fields to `LayoutFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.
//!
//! Pipeline per page (all of it webfold's own code, no browser):
//! 1. `sheets` fetches the `<link rel=stylesheet>` sheets through `cx.backend` (cached across pages) and
//!    follows `@import` one level. The linked text sorts before the document's `<style>` text.
//! 2. `css_scan::flatten_media` resolves `@media` against each viewport, so layout and the cascade see
//!    the same rules a browser would apply at that width.
//! 3. `crate::layout::layout_with` (rich mode when a font is bundled) gives the geometry at 1280x800 and
//!    390x844. The layout's own sheet is rebuilt from the flattened text and the document's `<style>`
//!    blocks are cleared in a copy of the DOM, so no rule is applied twice.
//! 4. `crate::a11y::audit_all` runs the WCAG rules on the same merged sheet at the desktop viewport.
//! 5. `elements` and `derived` read computed style, geometry and text into the fact types below.

mod css_scan;
mod derived;
mod elements;
mod sheets;
#[cfg(test)]
mod tests;

use super::ProbeCx;
use crate::a11y::{audit_all, rule_catalog, ViewportParams};
use crate::css::{parse_stylesheet, Stylesheet};
use crate::dom::Document;
use crate::headless::build_dom_tree;
use crate::layout::{
    collect_stylesheet as layout_sheet_of, layout_with, Layout, LayoutOptions, RichEnv,
};
use crate::render::{FontBook, ImageStore, NoImages};
use crate::seo_audit::CrawledPage;

/// Desktop viewport the layout and the a11y audit run at, in CSS px.
pub const DESKTOP_VIEWPORT: (i64, i64) = (1280, 800);
/// Mobile viewport the layout runs at, in CSS px.
pub const MOBILE_VIEWPORT: (i64, i64) = (390, 844);
/// Elements that get an `ElementFact` per page; later elements in document order are dropped.
pub const MAX_ELEMENT_FACTS: usize = 3000;

/// An axis-aligned box in CSS px, from webfold's layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

/// See the module doc. Every field is empty or `None` when the fact was not collected.
#[derive(Debug, Clone, Default)]
pub struct LayoutFacts {
    /// Why collection failed or was skipped, when it was (a non-2xx page, a page beyond
    /// `max_render_pages`, `options.render` off, or a panic while collecting).
    pub error: Option<String>,
    /// `"rich"` when the vector-font layout ran (the screenshot layout), `"legacy"` when no font is
    /// bundled, empty when the page was skipped.
    pub layout_mode: String,
    /// One entry per linked stylesheet (at most 20, document order). Empty when the page has none.
    pub stylesheets: Vec<SheetFact>,
    /// Geometry at the desktop viewport (1280x800). Zero when skipped.
    pub desktop: ViewportFacts,
    /// Geometry at the mobile viewport (390x844). Zero when skipped.
    pub mobile: ViewportFacts,
    /// Every finding of `a11y::audit_all` at the desktop viewport. Empty when skipped.
    pub a11y: Vec<A11yFact>,
    /// Ids of every rule in `a11y::rule_catalog()`, in catalog order. Empty when skipped.
    pub a11y_rules_run: Vec<String>,
    /// Computed-style and geometry facts for the first `MAX_ELEMENT_FACTS` elements in document order.
    pub elements: Vec<ElementFact>,
    /// True when the page has more elements than `elements` holds. The derived lists below read
    /// `elements`, except `hidden_text` which walks the whole tree.
    pub elements_truncated: bool,
    /// Links and controls whose mobile box is under 48x48 CSS px, as `"selector (WxH)"`.
    pub tap_targets_small_mobile: Vec<String>,
    /// Pairs of links or controls at mobile whose boxes are less than 8 px apart (Euclidean gap
    /// between the rectangles), as `"a ~ b (gap Npx)"`. Nested pairs are skipped. Capped at 500 targets.
    pub tap_targets_close_mobile: Vec<String>,
    /// Elements with their own text whose mobile computed font size is under 12 px, as `"selector (Npx)"`.
    pub small_text_mobile: Vec<String>,
    /// Computed font size of `<body>` at the mobile viewport (`None` when the page has no body).
    pub base_font_px_mobile: Option<f64>,
    /// `position: fixed` or `sticky` elements with a mobile box, with the fraction of the mobile
    /// viewport they cover (their box clipped to the viewport).
    pub fixed_overlays: Vec<OverlayFact>,
    /// Text hidden from the reader. Each entry is the outermost hidden element (its descendants are
    /// not repeated) that has text in its subtree.
    pub hidden_text: Vec<HiddenTextFact>,
    /// Images whose desktop or mobile box touches the first viewport. Boxes with zero size stay in
    /// the list, so an image without width/height is still reported.
    pub above_fold_images: Vec<ImageBoxFact>,
    /// Every `<img>` among the first `MAX_ELEMENT_FACTS` elements, with both viewport boxes.
    pub images: Vec<ImageBoxFact>,
    /// The largest image or text block at the desktop viewport (area clipped to the viewport). This is
    /// the LCP candidate. `None` when nothing has a visible area.
    pub largest_above_fold_desktop: Option<LargestFact>,
    /// The same at the mobile viewport.
    pub largest_above_fold_mobile: Option<LargestFact>,
    /// Facts read from the stylesheet text.
    pub css: CssFacts,
    /// Width in px of the `<title>` text at 20 px in the bundled sans font. `None` when the title is empty.
    pub title_px: Option<f64>,
    /// Width in px of the meta description at 14 px in the bundled sans font. `None` when absent or empty.
    pub description_px: Option<f64>,
    /// `content` of the first `<meta name=viewport>`, trimmed. `None` when absent.
    pub viewport_meta: Option<String>,
    /// True when the viewport meta says `user-scalable=no` or `user-scalable=0`.
    pub user_scalable_no: bool,
    /// The `maximum-scale` value of the viewport meta, when it parses.
    pub maximum_scale: Option<f32>,
}

/// Geometry of one viewport. All zero when the page was not laid out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ViewportFacts {
    pub width: i64,
    pub height: i64,
    /// Scrollable content width (the larger of the painted extent and the viewport). Above `width`
    /// means horizontal scroll.
    pub content_width: i64,
    /// Scrollable content height.
    pub content_height: i64,
}

/// One stylesheet link of the page.
#[derive(Debug, Clone, Default)]
pub struct SheetFact {
    /// The absolute URL the `<link>` resolved to.
    pub url: String,
    /// HTTP status of the fetch (after redirects). 0 when the request failed.
    pub status: u16,
    /// Body size in bytes as fetched.
    pub bytes: usize,
    /// Absolute URLs of the `@import` rules the sheet contains (followed one level).
    pub imports: Vec<String>,
    /// Why the sheet was not used, when it was not (HTTP error, failed fetch, over 1 MB).
    pub note: Option<String>,
}

/// One finding of the a11y engine, copied from `A11yFinding`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A11yFact {
    pub rule: String,
    /// WCAG success criterion, e.g. `"1.4.3"`.
    pub sc: String,
    /// `"A"`, `"AA"` or `"AAA"`.
    pub level: String,
    /// `"minor"`, `"moderate"`, `"serious"` or `"critical"`.
    pub severity: String,
    /// `"deterministic"` or `"advisory"`.
    pub confidence: String,
    pub selector: String,
    pub message: String,
    /// Document index of the element, when the finding is about one.
    pub el_idx: Option<usize>,
}

/// One element of the page with the facts the rule families read. Colours are the composited
/// as-rendered values from `a11y::effective_colors`, and are only set for elements with their own text.
#[derive(Debug, Clone, Default)]
pub struct ElementFact {
    pub el_idx: usize,
    /// Lower-case tag name.
    pub tag: String,
    /// Stable CSS path from `a11y::css_path`.
    pub selector: String,
    pub id: Option<String>,
    /// Class names in attribute order.
    pub classes: Vec<String>,
    pub desktop: Option<Rect>,
    pub mobile: Option<Rect>,
    /// Computed font size at the desktop viewport, in px.
    pub font_px: Option<f64>,
    /// Computed font size at the mobile viewport, in px.
    pub font_px_mobile: Option<f64>,
    /// Effective text colour as `#rrggbb`. `None` when the element has no own text.
    pub color: Option<String>,
    /// Effective background colour as `#rrggbb`. `None` when the element has no own text.
    pub background: Option<String>,
    /// WCAG contrast ratio of `color` over `background`. `None` when the element has no own text.
    pub contrast: Option<f64>,
    /// Computed `display`, when the cascade declares it.
    pub display: Option<String>,
    /// Computed `visibility`, when declared.
    pub visibility: Option<String>,
    /// Computed `position` at the desktop viewport, when declared.
    pub position: Option<String>,
    /// Computed `position` at the mobile viewport, when declared.
    pub position_mobile: Option<String>,
    /// Computed `opacity` (1.0 when undeclared).
    pub opacity: Option<f64>,
    /// True for an `<a>` with an `href`.
    pub is_link: bool,
    /// True for `button`, `select`, `textarea`, a non-hidden `input`, or an element whose `role` is a
    /// widget role.
    pub is_control: bool,
    /// Non-whitespace characters of the element's own text nodes.
    pub text_chars: usize,
    /// `href` resolved against the page URL.
    pub href: Option<String>,
    /// `src` resolved against the page URL (for `img`, `iframe`, `video`, `audio`, `source`).
    pub src: Option<String>,
}

/// A fixed or sticky element at the mobile viewport.
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayFact {
    pub selector: String,
    /// Fraction of the mobile viewport covered, 0.0 to 1.0.
    pub viewport_coverage: f64,
}

/// Text that is not shown to the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HiddenTextFact {
    pub selector: String,
    /// One of `"display:none"`, `"visibility:hidden"`, `"opacity:0"`, `"font-size:0"`,
    /// `"text-indent off-screen"`, `"zero-size box"`, `"foreground equals background"`.
    pub reason: String,
    /// Non-whitespace characters of text in the element's subtree.
    pub chars: usize,
}

/// An `<img>` with its boxes at both viewports.
#[derive(Debug, Clone, Default)]
pub struct ImageBoxFact {
    /// `src` resolved against the page URL.
    pub src: Option<String>,
    pub selector: String,
    pub desktop: Option<Rect>,
    pub mobile: Option<Rect>,
    /// True when both `width` and `height` attributes are present and non-empty.
    pub has_width_height_attrs: bool,
    /// The `loading` attribute, as written.
    pub loading_attr: Option<String>,
    /// The `fetchpriority` attribute, as written.
    pub fetchpriority_attr: Option<String>,
}

/// The LCP candidate at one viewport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LargestFact {
    /// `"image"` or `"text"`.
    pub kind: String,
    pub selector: String,
    /// The image `src` for an image candidate.
    pub src: Option<String>,
    /// Visible area in px, clipped to the viewport.
    pub area: i64,
}

/// A `@font-face` rule.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FontFaceFact {
    pub family: String,
    /// The first `url(...)` of `src`, or the raw `src` value when it has none.
    pub src: Option<String>,
    pub font_display: Option<String>,
}

/// Facts read from the page's stylesheet text (linked sheets and `<style>` blocks, `@media` unresolved).
#[derive(Debug, Clone, Default)]
pub struct CssFacts {
    /// Distinct colour values declared, normalised to `#rrggbb` (or `#rrggbbaa` with alpha) where the
    /// colour parser reads them, and kept as written for `var(...)`. Capped at 500.
    pub colors: Vec<String>,
    /// Distinct `font-family` names declared, quotes removed, in first-seen order.
    pub font_families: Vec<String>,
    pub font_face: Vec<FontFaceFact>,
    /// True when any `@media` condition mentions `prefers-reduced-motion`.
    pub has_reduced_motion_query: bool,
    /// True when any declaration sets an `animation*` or `transition*` property.
    pub has_animation_or_transition: bool,
    /// Selectors with `:focus` that set `outline: none|0` (or `outline-style: none`) when no rule in the
    /// page styles `:focus` or `:focus-visible` with a box-shadow, border, background or outline.
    pub focus_outline_removed: Vec<String>,
    /// True when a link with text computes `text-decoration` (or `-line`) to `none`.
    pub link_decoration_removed: bool,
    /// Distinct `@media` conditions, without the `@media` keyword.
    pub media_queries: Vec<String>,
    /// Bytes of style rules (selector plus block) whose selectors match no element. A rule with a
    /// dynamic pseudo-class (`:hover`, `:focus`, `:checked`, ...) is judged on its static part; a rule
    /// with a pseudo-element or an unparsed selector counts as used.
    pub unused_rule_bytes: usize,
    /// Bytes of every style rule, including those inside `@media`.
    pub total_rule_bytes: usize,
    /// True when the unused-rule check ran out of its match budget, so `unused_rule_bytes` is a lower bound.
    pub unused_check_truncated: bool,
    /// Deepest `@import` nesting seen: 0 none, 1 a linked sheet imports one, 2 an imported sheet imports
    /// again (not followed).
    pub import_chain_depth: usize,
}

/// One entry per crawled page, index-aligned with `pages`. Fetches linked stylesheets, lays the page out at a desktop and a mobile viewport, runs the a11y rule engine, and records element geometry and computed-style facts.
///
/// Only the first `cx.options.max_render_pages` pages with a 2xx status are laid out. The others get an
/// entry whose `error` says why. Uses `rendered[i].rendered_html` when `rendered[i].ran`, else `pages[i].html`.
pub fn collect(
    cx: &ProbeCx<'_>,
    pages: &[CrawledPage],
    rendered: &[super::render::RenderFacts],
) -> Vec<LayoutFacts> {
    if !cx.options.render {
        return pages
            .iter()
            .map(|_| skipped("layout skipped: options.render is off"))
            .collect();
    }
    let book = FontBook::bundled();
    let mut cache = sheets::SheetCache::default();
    let mut budget = cx.options.max_render_pages;
    let mut out = Vec::with_capacity(pages.len());
    for (i, page) in pages.iter().enumerate() {
        if !(200..300).contains(&page.status) {
            out.push(skipped(&format!("skipped: HTTP status {}", page.status)));
            continue;
        }
        if budget == 0 {
            out.push(skipped("skipped: beyond max_render_pages"));
            continue;
        }
        budget -= 1;
        let html = match rendered.get(i) {
            Some(r) if r.ran && !r.rendered_html.is_empty() => r.rendered_html.as_str(),
            _ => page.html.as_str(),
        };
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            page_facts(cx, page, html, &mut cache, book)
        }));
        out.push(match run {
            Ok(Ok(facts)) => facts,
            Ok(Err(e)) => LayoutFacts {
                error: Some(e),
                ..LayoutFacts::default()
            },
            Err(payload) => LayoutFacts {
                error: Some(format!("panic: {}", panic_text(payload.as_ref()))),
                ..LayoutFacts::default()
            },
        });
    }
    out
}

fn skipped(why: &str) -> LayoutFacts {
    LayoutFacts {
        error: Some(why.to_string()),
        ..LayoutFacts::default()
    }
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown".to_string())
}

/// Every fact for one page. Errors here are reported as the page's `error`.
fn page_facts(
    cx: &ProbeCx<'_>,
    page: &CrawledPage,
    html: &str,
    cache: &mut sheets::SheetCache,
    book: Option<&'static FontBook>,
) -> Result<LayoutFacts, String> {
    let doc = build_dom_tree(html, &page.url);
    let order = elements::tree_order(&doc);
    let linked = sheets::assemble(cx, cache, &doc, &order, &page.url);
    // Linked sheets first, then the document's own <style> blocks: the source order of the cascade.
    let raw = format!("{}\n{}", linked.text, sheets::style_text(&doc, &order));
    let (dw, dh) = DESKTOP_VIEWPORT;
    let (mw, mh) = MOBILE_VIEWPORT;
    let flat_desk = css_scan::flatten_media(&raw, &css_scan::media_for(dw, dh), 0);
    let flat_mob = css_scan::flatten_media(&raw, &css_scan::media_for(mw, mh), 0);
    let csheet_desk = cascade_sheet(&doc, &flat_desk);
    let csheet_mob = cascade_sheet(&doc, &flat_mob);

    // Layout works on a copy whose <style> blocks are emptied: the layout reads its own sheet from
    // the flattened text, and reading the blocks again would apply every rule twice.
    let mut ldoc = doc.clone();
    for &idx in &order {
        if ldoc.elements[idx].tag_name.eq_ignore_ascii_case("style") {
            ldoc.set_text_content(idx, "");
        }
    }
    let images = NoImages;
    let store = ImageStore::new(&images);
    let env = book.map(|text| RichEnv {
        text,
        images: &store,
        animation: Default::default(),
        scrollbar_w: 0,
        caret: false,
    });
    let lay_desk = layout_at(&ldoc, &flat_desk, dw, dh, env.as_ref());
    let lay_mob = layout_at(&ldoc, &flat_mob, mw, mh, env.as_ref());

    let findings = audit_all(&doc, &csheet_desk, ViewportParams::new(dw, dh));
    let a11y = findings
        .into_iter()
        .map(|f| A11yFact {
            rule: f.rule.to_string(),
            sc: f.sc.to_string(),
            level: f.level.as_str().to_string(),
            severity: f.severity.as_str().to_string(),
            confidence: f.confidence.as_str().to_string(),
            selector: f.selector,
            message: f.message,
            el_idx: f.el_idx,
        })
        .collect();

    let views = elements::Views::new(
        &doc,
        &page.url,
        &csheet_desk,
        &csheet_mob,
        rect_map(&lay_desk),
        rect_map(&lay_mob),
    );
    let facts = elements::element_facts(&views, &order);
    let capped = facts.len() >= MAX_ELEMENT_FACTS;
    let (tap_small, tap_close) = derived::tap_targets(&facts);
    let body_px = order
        .iter()
        .find(|&&i| doc.elements[i].tag_name.eq_ignore_ascii_case("body"))
        .map(|&i| views.mob.style(i).font_size_px());
    let (title_px, description_px) = derived::title_and_description(&doc, book);
    let (viewport_meta, user_scalable_no, maximum_scale) = derived::viewport_meta(&doc, &order);
    let (images, above_fold_images) = derived::images(&facts, &views, dw, dh, mw, mh);

    Ok(LayoutFacts {
        error: None,
        layout_mode: if book.is_some() { "rich" } else { "legacy" }.to_string(),
        stylesheets: linked.sheets,
        desktop: viewport_facts(dw, dh, &lay_desk),
        mobile: viewport_facts(mw, mh, &lay_mob),
        a11y,
        a11y_rules_run: rule_catalog().iter().map(|r| r.id.to_string()).collect(),
        elements_truncated: capped,
        tap_targets_small_mobile: tap_small,
        tap_targets_close_mobile: tap_close,
        small_text_mobile: derived::small_text(&facts),
        base_font_px_mobile: body_px,
        fixed_overlays: derived::overlays(&facts, mw, mh),
        hidden_text: derived::hidden_text(&views),
        above_fold_images,
        images,
        largest_above_fold_desktop: derived::largest(&facts, false, dw, dh),
        largest_above_fold_mobile: derived::largest(&facts, true, mw, mh),
        css: css_scan::css_facts(&views, &raw, &order, linked.import_depth),
        title_px,
        description_px,
        viewport_meta,
        user_scalable_no,
        maximum_scale,
        elements: facts,
    })
}

/// The cascade sheet for one viewport: flattened text parsed as CSS, with the document's registered
/// custom properties.
fn cascade_sheet(doc: &Document, flat: &str) -> Stylesheet {
    let mut sheet = parse_stylesheet(flat);
    sheet
        .properties
        .extend(doc.registered_props.iter().cloned());
    sheet
}

/// Lay the document out at one viewport. Rich mode when `env` is set, legacy otherwise.
fn layout_at(doc: &Document, flat: &str, w: i64, h: i64, env: Option<&RichEnv<'_>>) -> Layout {
    let sheet = layout_sheet_of(&build_dom_tree(&format!("<style>{flat}</style>"), ""));
    layout_with(
        doc,
        &LayoutOptions {
            viewport_w: w,
            viewport_h: h,
            rich: env,
            extra_sheet: Some(&sheet),
        },
    )
}

fn rect_map(layout: &Layout) -> std::collections::HashMap<usize, Rect> {
    layout
        .rects
        .iter()
        .map(|r| {
            (
                r.el_idx,
                Rect {
                    x: r.x,
                    y: r.y,
                    w: r.w,
                    h: r.h,
                },
            )
        })
        .collect()
}

fn viewport_facts(w: i64, h: i64, layout: &Layout) -> ViewportFacts {
    let (cw, ch) = layout.content_size(w, h);
    ViewportFacts {
        width: w,
        height: h,
        content_width: cw,
        content_height: ch,
    }
}

/// Lower-case hex of a colour, `#rrggbb`.
pub(super) fn hex_rgb(r: u8, g: u8, b: u8) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}
