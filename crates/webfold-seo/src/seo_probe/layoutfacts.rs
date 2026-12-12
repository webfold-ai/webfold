//! One entry per crawled page, index-aligned with `pages`. Fetches linked stylesheets, lays the page out at a desktop and a mobile viewport, runs the a11y rule engine, and records element geometry and computed-style facts.
//!
//! Contract: this file owns `LayoutFacts` and `collect`. Add fields to `LayoutFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.
//!
//! Pipeline per page (all of it webfold's own code, no browser):
//! 1. `sheets` fetches the `<link rel=stylesheet>` sheets through `cx.backend` (cached across pages) and
//!    follows `@import` one level. The linked text sorts before the document's `<style>` text. Relative
//!    `url(...)` values are made absolute against the sheet they sit in.
//! 2. `css_scan::flatten_media` resolves `@media` against each viewport, so layout and the cascade see
//!    the same rules a browser would apply at that width.
//! 3. `crate::layout::layout_with` (rich mode when a font is bundled) gives the geometry at 1280x800,
//!    390x844 and 412x823 (Lighthouse's mobile viewport). The layout's own sheet is rebuilt from the
//!    flattened text and the document's `<style>` blocks are cleared in a copy of the DOM, so no rule is
//!    applied twice. Image natural sizes from `collect_with_images` reach layout as intrinsic sizes.
//! 4. `crate::a11y::audit_all` runs the WCAG rules on the same merged sheet at the desktop viewport, and
//!    `crate::lighthouse::axe::run` runs the axe-style rules at 412x823.
//! 5. `elements`, `derived`, `anim`, `fold`, `controls`, `tree` and `doctype` read computed style,
//!    geometry, the tree and the served HTML into the fact types below.

mod anim;
mod controls;
mod css_scan;
mod derived;
mod doctype;
mod elements;
mod fold;
mod injected;
mod intrinsic;
mod sheets;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_wave3;
mod tree;

use super::linkscan::ImageFact;
use super::ProbeCx;
use crate::a11y::{audit_all, rule_catalog, ViewportParams};
use crate::css::{parse_stylesheet, Stylesheet};
use crate::dom::Document;
use crate::headless::build_dom_tree;
use crate::layout::{
    collect_stylesheet as layout_sheet_of, layout_with, Layout, LayoutOptions, RichEnv,
};
use crate::lighthouse::artifacts::Accessibility;
use crate::lighthouse::axe::{self, AxeCx};
use crate::render::page::{render_page, RenderOptions};
use crate::render::FontBook;
use crate::seo_audit::CrawledPage;
use intrinsic::NaturalSizes;

/// Desktop viewport the layout and the a11y audit run at, in CSS px.
pub const DESKTOP_VIEWPORT: (i64, i64) = (1280, 800);
/// Mobile viewport the layout runs at, in CSS px.
pub const MOBILE_VIEWPORT: (i64, i64) = (390, 844);
/// Lighthouse's mobile emulation viewport, in CSS px. The axe-style rules run here.
pub const LIGHTHOUSE_MOBILE_VIEWPORT: (i64, i64) = (412, 823);
/// Lighthouse's desktop viewport (1350x940), where its desktop audits measure and run axe.
pub const LIGHTHOUSE_DESKTOP_VIEWPORT: (i64, i64) = (1350, 940);
/// The device scale factor Lighthouse emulates for each form factor: 1.75 on mobile, 1 on desktop.
const MOBILE_DEVICE_SCALE: f32 = 1.75;
/// Elements that get an `ElementFact` per page; later elements in document order are dropped.
pub const MAX_ELEMENT_FACTS: usize = 3000;

/// Pages with more elements than this are not laid out a second time for injected content.
pub const MAX_INJECTED_ELEMENTS: usize = 5000;

/// The layout shift one inserted element caused: the elements it moved, attributed to it. The shift is scored once,
/// as the layout-shift metric scores a frame (see `injected`).
#[derive(Debug, Clone, PartialEq)]
pub struct InjectedShift {
    /// Selector of the element the script inserted (the cause).
    pub inserted: String,
    /// Selectors of the elements that moved, in document order.
    pub moved: Vec<String>,
    /// The largest move of any moved element, in CSS px.
    pub max_move_px: f64,
    /// Share of the mobile viewport covered by the moved boxes, before and after.
    pub impact: f64,
    /// `max_move_px` over the viewport height, capped at 1.
    pub distance: f64,
    /// `impact * distance`.
    pub score: f64,
}

/// An axis-aligned box in CSS px, from webfold's layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

/// The viewports one page is laid out at, in CSS px.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Dims {
    pub dw: i64,
    pub dh: i64,
    pub mw: i64,
    pub mh: i64,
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
    /// Linked sheets (one per `<link rel=stylesheet>`, at most 20, document order), then inline
    /// `<style>` blocks (at most 20, document order, `inline` set). Empty when the page has neither.
    pub stylesheets: Vec<SheetFact>,
    /// Geometry at the desktop viewport (1280x800). Zero when skipped.
    pub desktop: ViewportFacts,
    /// Geometry at the mobile viewport (390x844). Zero when skipped.
    pub mobile: ViewportFacts,
    /// Geometry at Lighthouse's mobile viewport (412x823), the one `axe` ran at. Zero when skipped.
    pub lighthouse_mobile: ViewportFacts,
    /// Geometry at Lighthouse's desktop viewport (1350x940). Zero when skipped.
    pub lighthouse_desktop: ViewportFacts,
    /// The axe-style rule results at 1350x940. Default when skipped.
    pub axe_desktop: Accessibility,
    /// The final screenshot of the page at Lighthouse's mobile viewport (412x823, scale 1.75). Only for the
    /// first page of a run; None for the others, when the render failed, or when the page was skipped.
    pub final_screenshot_mobile: Option<ScreenshotFact>,
    /// The final screenshot of the page at Lighthouse's desktop viewport (1350x940). Same rules as above.
    pub final_screenshot_desktop: Option<ScreenshotFact>,
    /// Every finding of `a11y::audit_all` at the desktop viewport. Empty when skipped.
    pub a11y: Vec<A11yFact>,
    /// Ids of every rule in `a11y::rule_catalog()`, in catalog order. Empty when skipped.
    pub a11y_rules_run: Vec<String>,
    /// The axe-style rule results of `lighthouse::axe::run` at 412x823. Default (empty, version
    /// `""`) when skipped.
    pub axe: Accessibility,
    /// Computed-style and geometry facts for the first `MAX_ELEMENT_FACTS` elements in document order.
    pub elements: Vec<ElementFact>,
    /// True when the page has more elements than `elements` holds. The derived lists below read
    /// `elements`, except `hidden_text` which walks the whole tree.
    pub elements_truncated: bool,
    /// Layout shifts from content that script inserted after the page was served: an element that was in the
    /// served document and is laid out somewhere else after the script ran. Empty when the script inserted
    /// nothing, when the page had more than `MAX_INJECTED_ELEMENTS` elements, or when the served layout did not run.
    pub injected_shifts: Vec<InjectedShift>,
    /// Why `injected_shifts` was not computed when the script inserted elements, or the served layout could not be made.
    pub injected_note: Option<String>,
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
    /// the list, so an image without width/height is still reported. Includes CSS background images.
    pub above_fold_images: Vec<ImageBoxFact>,
    /// Every `<img>` of the document, with both viewport boxes, plus one entry per element among the first
    /// `MAX_ELEMENT_FACTS` whose `background-image` is a URL (`is_css_background` set). Each entry is in
    /// document order; an element with both gets two entries.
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
    /// Images whose natural size reached layout: `<img>` elements whose resolved `src` has a size in
    /// the `collect_with_images` slice. Zero when `collect` (no image facts) was used.
    pub intrinsic_sizes_applied: usize,
    /// Element counts and the deepest and widest elements (see `DomFacts`).
    pub dom: DomFacts,
    /// The document type declaration of the served HTML. `None` when the page has none.
    pub doctype: Option<DoctypeFact>,
    /// Every input, select and textarea, in document order. Empty when there are none or skipped.
    pub inputs: Vec<InputFact>,
    /// Every form, in document order, with its field count. Empty when there are none or skipped.
    pub forms: Vec<FormBoxFact>,
    /// Elements with a CSS animation or a running transition, in document order (at most 1000).
    pub animations: Vec<AnimationFact>,
    /// Visible content boxes inside the first viewport (text, images, CSS backgrounds), largest first
    /// by the larger of their two viewport areas (at most 200). Empty when skipped.
    pub above_fold_blocks: Vec<AboveFoldBlock>,
}

/// A PNG the render produced, with its pixel size.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScreenshotFact {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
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

/// One stylesheet of the page: a linked sheet or an inline `<style>` block.
#[derive(Debug, Clone, Default)]
pub struct SheetFact {
    /// The absolute URL the `<link>` resolved to. Empty for an inline block.
    pub url: String,
    /// HTTP status of the fetch (after redirects). 0 when the request failed, and for an inline block
    /// (nothing was fetched).
    pub status: u16,
    /// Body size in bytes as fetched (the text length for an inline block).
    pub bytes: usize,
    /// Absolute URLs of the `@import` rules the sheet contains (followed one level).
    pub imports: Vec<String>,
    /// Why the sheet was not used, when it was not (HTTP error, failed fetch, over 1 MB).
    pub note: Option<String>,
    /// The sheet text, comment-stripped, as fetched or as written: at most 512 KB per sheet and 4 MB
    /// per page. `None` when no text was kept (a failed fetch, or the page budget is spent).
    pub content: Option<String>,
    /// True for an inline `<style>` block.
    pub inline: bool,
    /// The `media` attribute of the `<link>` or `<style>`, trimmed. `None` when absent.
    pub media: Option<String>,
    /// True when the element sits inside `<head>`.
    pub in_head: bool,
    /// Bytes of style rules in this sheet whose selectors match no element. Computed in the same pass
    /// as `CssFacts::unused_rule_bytes`, over the sheet's own text (its `@import`s included for a link).
    /// `None` when the check did not run for the sheet.
    pub unused_bytes: Option<u64>,
    /// True when the sheet is in the head and its media query is absent or matches the mobile viewport.
    pub render_blocking: bool,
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
    /// The computed `background-image` URL, resolved (against the sheet that declared it, or the page
    /// for inline styles). `None` when the image is `none`, a gradient, or absent.
    pub background_image: Option<String>,
    /// Computed `text-decoration-line` (or the declared `text-decoration`). `none` when no rule declares a
    /// decoration, which is the computed initial value.
    pub text_decoration: Option<String>,
    /// Computed numeric `font-weight` at the desktop viewport (400 when undeclared).
    pub font_weight: Option<u16>,
    /// The `el_idx` of the parent element. `None` for the root element.
    pub parent_idx: Option<usize>,
    /// The opening tag as written, `<tag attr="value" ...>`, capped at 200 characters.
    pub snippet: String,
}

/// A fixed or sticky element at the mobile viewport.
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayFact {
    pub selector: String,
    /// Fraction of the mobile viewport covered, 0.0 to 1.0.
    pub viewport_coverage: f64,
}

/// Text that is not shown to the reader.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HiddenTextFact {
    pub selector: String,
    /// One of `"display:none"`, `"visibility:hidden"`, `"opacity:0"`, `"font-size:0"`,
    /// `"text-indent off-screen"`, `"zero-size box"`, `"foreground equals background"`.
    pub reason: String,
    /// Non-whitespace characters of text in the element's subtree.
    pub chars: usize,
    /// The subtree's text with whitespace runs collapsed, at most 500 characters.
    pub text: String,
    /// Links (`<a href>`) in the subtree, the element itself included.
    pub link_count: usize,
}

/// An `<img>` or a CSS background image with its boxes at both viewports.
#[derive(Debug, Clone, Default)]
pub struct ImageBoxFact {
    /// `src` resolved against the page URL (for an `<img>`), or the `background-image` URL.
    pub src: Option<String>,
    pub selector: String,
    pub desktop: Option<Rect>,
    pub mobile: Option<Rect>,
    /// True when both `width` and `height` attributes are present and non-empty. Always false for a
    /// CSS background entry.
    pub has_width_height_attrs: bool,
    /// The `loading` attribute, as written.
    pub loading_attr: Option<String>,
    /// The `fetchpriority` attribute, as written.
    pub fetchpriority_attr: Option<String>,
    /// Displayed box at Lighthouse's mobile viewport (412x823). None when the element has no box there.
    pub lighthouse_mobile: Option<Rect>,
    /// Displayed box at Lighthouse's desktop viewport (1350x940). None when the element has no box there.
    pub lighthouse_desktop: Option<Rect>,
    /// Width and height both fixed by CSS at the desktop viewport (a length each), or an
    /// `aspect-ratio` other than `auto` with one of them.
    pub css_sized: bool,
    /// True for an entry made from an element's `background-image` URL rather than an `<img>`.
    pub is_css_background: bool,
    /// Computed `object-fit`, as the style engine gives it (`fill` when not set).
    pub object_fit: Option<String>,
    /// Computed `image-rendering`.
    pub image_rendering: Option<String>,
    /// Computed `position` (`static`, `relative`, `absolute`, `fixed`, `sticky`).
    pub position: Option<String>,
    /// Computed `aspect-ratio`, as written (`auto` when not set).
    pub aspect_ratio: Option<String>,
    /// True when the desktop box touches the 1280x800 viewport (zero-size boxes at the edge count).
    pub in_viewport_desktop: bool,
    /// True when the mobile box touches the 390x844 viewport.
    pub in_viewport_mobile: bool,
    /// The `alt` attribute as written (`Some("")` for an empty one). `None` for a CSS background and
    /// for an `<img>` without `alt`.
    pub alt: Option<String>,
    /// True when the `<img>` has a `srcset` attribute.
    pub has_srcset: bool,
    /// True when the `<img>`'s parent is a `<picture>`.
    pub in_picture: bool,
    /// The opening tag of the element, capped at 200 characters.
    pub snippet: String,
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
    /// The opening tag of the element, capped at 200 characters.
    pub snippet: String,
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

/// Element counts of the served DOM (from the parsed tree, not the rendered one).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DomFacts {
    /// Elements inside `<body>`, the body itself not counted.
    pub total_body_elements: usize,
    /// Depth of the deepest element, counting `<html>` as 1 (over the whole tree).
    pub max_depth: usize,
    /// The first element at `max_depth`, as a CSS path.
    pub max_depth_selector: Option<String>,
    /// The most child elements of any one element (text nodes not counted).
    pub max_children: usize,
    /// The first element with `max_children`, as a CSS path.
    pub max_children_selector: Option<String>,
}

/// The document type declaration. `None` on `LayoutFacts` when the served HTML has none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoctypeFact {
    /// The name token, as written (`html` for `<!DOCTYPE html>`).
    pub name: String,
    /// The `PUBLIC` identifier, quotes removed. Empty when absent.
    pub public_id: String,
    /// The system identifier (after `PUBLIC`, or after `SYSTEM`), quotes removed. Empty when absent.
    pub system_id: String,
    /// True when the declaration selects quirks mode, following the HTML standard's table of names and
    /// public and system identifiers.
    pub quirks_mode: bool,
}

/// An `<input>`, `<select>` or `<textarea>`.
#[derive(Debug, Clone, Default)]
pub struct InputFact {
    pub el_idx: usize,
    /// Lower-case tag name.
    pub tag: String,
    /// The `type` of an `<input>`, lower-case. `None` for other tags and when absent.
    pub input_type: Option<String>,
    pub name: Option<String>,
    pub id: Option<String>,
    pub autocomplete: Option<String>,
    pub placeholder: Option<String>,
    /// Text of the `<label>` elements that name this control (`for` = its id, or an enclosing label),
    /// whitespace collapsed, each capped at 200 characters.
    pub labels: Vec<String>,
    /// The `onpaste` attribute as written.
    pub onpaste: Option<String>,
    /// The `toolname` attribute of the enclosing form, trimmed.
    pub form_tool_name: Option<String>,
    /// The `tooldescription` attribute of the enclosing form, trimmed.
    pub form_tool_description: Option<String>,
    pub selector: String,
    pub snippet: String,
}

/// A `<form>`.
#[derive(Debug, Clone, Default)]
pub struct FormBoxFact {
    pub selector: String,
    pub snippet: String,
    /// The `toolname` attribute, trimmed, when non-empty.
    pub tool_name: Option<String>,
    /// The `tooldescription` attribute, trimmed, when non-empty.
    pub tool_description: Option<String>,
    /// Input, select and textarea descendants that take a value a visitor fills in (hidden, submit,
    /// button, reset and image inputs are not counted).
    pub field_count: usize,
}

/// An element with a CSS animation or a transition that runs.
#[derive(Debug, Clone, Default)]
pub struct AnimationFact {
    pub selector: String,
    pub snippet: String,
    /// The `animation-name` values, joined with `, `. `None` for a transition-only element.
    pub animation_name: Option<String>,
    /// The properties animated: those of each named `@keyframes` block, and the `transition-property`
    /// of each transition whose duration is above zero (`all` when it names none).
    pub properties: Vec<String>,
    /// True when `properties` is non-empty and every property is `transform`, `opacity` or `filter`.
    pub composited: bool,
}

/// A visible content box inside the first viewport.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AboveFoldBlock {
    /// CSS path of the element.
    pub selector: String,
    /// `"text"` (own text), `"image"` (an `<img>`) or `"background"` (a CSS `background-image`).
    pub kind: &'static str,
    /// The image `src` or the background URL. `None` for text.
    pub src: Option<String>,
    /// Visible area inside the 390x844 viewport, in px (0 when hidden or outside it).
    pub area_mobile: i64,
    /// Visible area inside the 1280x800 viewport, in px (0 when hidden or outside it).
    pub area_desktop: i64,
    /// First family of the computed `font-family`, for a text block. `None` otherwise.
    pub font_family: Option<String>,
}

/// One entry per crawled page, index-aligned with `pages`. Fetches linked stylesheets, lays the page out at a desktop and a mobile viewport, runs the a11y rule engine, and records element geometry and computed-style facts.
///
/// Only the first `cx.options.max_render_pages` pages with a 2xx status are laid out. The others get an
/// entry whose `error` says why. Uses `rendered[i].rendered_html` when `rendered[i].ran`, else `pages[i].html`.
/// Image natural sizes are not known here, so no image gets an intrinsic size; use `collect_with_images`.
pub fn collect(
    cx: &ProbeCx<'_>,
    pages: &[CrawledPage],
    rendered: &[super::render::RenderFacts],
) -> Vec<LayoutFacts> {
    collect_with_images(cx, pages, rendered, &[])
}

/// As [`collect`], and each `<img>` whose resolved `src` matches an image fact with a natural size gets
/// that size during layout (the layout's intrinsic size for an image without width and height).
pub fn collect_with_images(
    cx: &ProbeCx<'_>,
    pages: &[CrawledPage],
    rendered: &[super::render::RenderFacts],
    images: &[ImageFact],
) -> Vec<LayoutFacts> {
    if !cx.options.render {
        return pages
            .iter()
            .map(|_| skipped("layout skipped: options.render is off"))
            .collect();
    }
    let book = FontBook::bundled();
    let natural = NaturalSizes::new(images);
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
            page_facts(cx, page, html, &mut cache, book, &natural, i == 0)
        }));
        let mut facts = match run {
            Ok(Ok(facts)) => facts,
            Ok(Err(e)) => LayoutFacts {
                error: Some(e),
                ..LayoutFacts::default()
            },
            Err(payload) => LayoutFacts {
                error: Some(format!("panic: {}", panic_text(payload.as_ref()))),
                ..LayoutFacts::default()
            },
        };
        // Content inserted after the load finished: lay the document out as the load left it too, and compare.
        if let Some(r) = rendered.get(i) {
            if r.ran && r.html_at_load.is_some() && facts.error.is_none() {
                injected_layout(cx, page, &mut facts, r, &mut cache, book, &natural);
            }
        }
        out.push(facts);
    }
    out
}

/// The shifts of content inserted after the load finished (by a timer or other queued work): the document as the load
/// left it is laid out at the mobile viewport and matched with `facts`, which is the layout after that work ran.
/// Content a script inserts while the document loads is in both layouts and shifts nothing. Pages over
/// `MAX_INJECTED_ELEMENTS` are not compared.
fn injected_layout(
    cx: &ProbeCx<'_>,
    page: &CrawledPage,
    facts: &mut LayoutFacts,
    render: &super::render::RenderFacts,
    cache: &mut sheets::SheetCache,
    book: Option<&'static FontBook>,
    natural: &NaturalSizes,
) {
    if render.rendered_node_count > MAX_INJECTED_ELEMENTS {
        facts.injected_note = Some(format!(
            "the page has {} nodes, more than {MAX_INJECTED_ELEMENTS}: script-inserted content is not compared",
            render.rendered_node_count
        ));
        return;
    }
    let Some(at_load) = render.html_at_load.as_deref() else {
        return;
    };
    let served = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        page_facts(cx, page, at_load, cache, book, natural, false)
    }));
    match served {
        Ok(Ok(served)) => {
            facts.injected_shifts = injected::injected_shifts(
                &served.elements,
                &facts.elements,
                MOBILE_VIEWPORT.1 as f64,
            );
        }
        Ok(Err(e)) => {
            facts.injected_note = Some(format!("the layout at load could not be made: {e}"))
        }
        Err(_) => facts.injected_note = Some("the layout at load panicked".to_string()),
    }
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

/// The Lighthouse viewports' stylesheets and their cascades, when the options ask for Lighthouse.
struct LighthouseSheets {
    flat_lh: String,
    flat_lhd: String,
    csheet_lh: Stylesheet,
    csheet_lhd: Stylesheet,
}

/// Every fact for one page. Errors here are reported as the page's `error`.
fn page_facts(
    cx: &ProbeCx<'_>,
    page: &CrawledPage,
    html: &str,
    cache: &mut sheets::SheetCache,
    book: Option<&'static FontBook>,
    natural: &NaturalSizes,
    capture: bool,
) -> Result<LayoutFacts, String> {
    let doc = build_dom_tree(html, &page.url);
    let order = elements::tree_order(&doc);
    let parents = tree::parent_map(&doc, &order);
    let mut budget = sheets::PAGE_CONTENT_BYTES;
    let linked = sheets::assemble(cx, cache, &doc, &order, &parents, &page.url, &mut budget);
    let blocks = sheets::style_blocks(&doc, &order, &parents);
    let import_depth = linked.import_depth;
    let mut spans = linked.spans;
    let mut raw = linked.text;
    // The linked sheets alone: the first `linked_len` bytes of `raw`.
    let linked_len = raw.len();
    let link_count = linked.sheets.len();
    // Linked sheets first, then the document's own <style> blocks: the source order of the cascade.
    raw.push('\n');
    for block in &blocks {
        let start = raw.len();
        raw.push_str(&sheets::absolutize_urls(&block.text, &page.url));
        raw.push('\n');
        spans.push((start, raw.len()));
    }
    let dims = Dims {
        dw: DESKTOP_VIEWPORT.0,
        dh: DESKTOP_VIEWPORT.1,
        mw: MOBILE_VIEWPORT.0,
        mh: MOBILE_VIEWPORT.1,
    };
    let (dw, dh, mw, mh) = (dims.dw, dims.dh, dims.mw, dims.mh);
    let (lw, lh) = LIGHTHOUSE_MOBILE_VIEWPORT;
    let (ldw, ldh) = LIGHTHOUSE_DESKTOP_VIEWPORT;
    let flat_desk = css_scan::flatten_media(&raw, &css_scan::media_for(dw, dh), 0);
    let flat_mob = css_scan::flatten_media(&raw, &css_scan::media_for(mw, mh), 0);
    let csheet_desk = cascade_sheet(&doc, &flat_desk);
    let csheet_mob = cascade_sheet(&doc, &flat_mob);
    // Lighthouse's viewports (mobile for axe and the element boxes, desktop for axe and the desktop
    // boxes) are only needed by the Lighthouse audits: they are laid out only when asked for.
    let want_lh = cx.options.lighthouse;
    let lighthouse_sheets = want_lh.then(|| {
        let flat_lh = css_scan::flatten_media(&raw, &css_scan::media_for(lw, lh), 0);
        let flat_lhd = css_scan::flatten_media(&raw, &css_scan::media_for(ldw, ldh), 0);
        let csheet_lh = cascade_sheet(&doc, &flat_lh);
        let csheet_lhd = cascade_sheet(&doc, &flat_lhd);
        LighthouseSheets {
            flat_lh,
            flat_lhd,
            csheet_lh,
            csheet_lhd,
        }
    });

    // Layout works on a copy whose <style> blocks are emptied: the layout reads its own sheet from
    // the flattened text, and reading the blocks again would apply every rule twice.
    let mut ldoc = doc.clone();
    for &idx in &order {
        if ldoc.elements[idx].tag_name.eq_ignore_ascii_case("style") {
            ldoc.set_text_content(idx, "");
        }
    }
    let env = book.map(|text| RichEnv {
        text,
        images: natural,
        animation: Default::default(),
        scrollbar_w: 0,
        caret: false,
    });
    let intrinsic_sizes_applied = intrinsic::apply(&mut ldoc, &order, natural, env.is_none());
    let lay_desk = layout_at(&ldoc, &flat_desk, dw, dh, env.as_ref());
    let lay_mob = layout_at(&ldoc, &flat_mob, mw, mh, env.as_ref());
    let lay_lh = lighthouse_sheets
        .as_ref()
        .map(|s| layout_at(&ldoc, &s.flat_lh, lw, lh, env.as_ref()));
    let lay_lhd = lighthouse_sheets
        .as_ref()
        .map(|s| layout_at(&ldoc, &s.flat_lhd, ldw, ldh, env.as_ref()));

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
    let axe = match (&lighthouse_sheets, &lay_lh) {
        (Some(s), Some(lay)) => axe::run(&AxeCx {
            doc: &doc,
            sheet: &s.csheet_lh,
            rects: &lay.rects,
            viewport_width: lw,
            viewport_height: lh,
        }),
        _ => Accessibility::default(),
    };
    let axe_desktop = match (&lighthouse_sheets, &lay_lhd) {
        (Some(s), Some(lay)) => axe::run(&AxeCx {
            doc: &doc,
            sheet: &s.csheet_lhd,
            rects: &lay.rects,
            viewport_width: ldw,
            viewport_height: ldh,
        }),
        _ => Accessibility::default(),
    };

    let views = elements::Views::new(
        &doc,
        &page.url,
        &csheet_desk,
        &csheet_mob,
        rect_map(&lay_desk),
        rect_map(&lay_mob),
    );
    let facts = elements::element_facts(&views, &order, &parents);
    let capped = facts.len() >= MAX_ELEMENT_FACTS;
    let (tap_small, tap_close) = derived::tap_targets(&facts);
    let body_px = order
        .iter()
        .find(|&&i| doc.elements[i].tag_name.eq_ignore_ascii_case("body"))
        .map(|&i| views.mob.style(i).font_size_px());
    let (title_px, description_px) = derived::title_and_description(&doc, book);
    let (viewport_meta, user_scalable_no, maximum_scale) = derived::viewport_meta(&doc, &order);
    let lh_rects = match (&lay_lh, &lay_lhd) {
        (Some(mobile), Some(desktop)) => (rect_map(mobile), rect_map(desktop)),
        _ => Default::default(),
    };
    let (mut images, mut above_fold_images) =
        derived::images(&facts, &views, &parents, dims, &lh_rects);
    if capped {
        // Element facts stop at the cap, but every `<img>` of the document is listed: a long page's later images
        // still have their boxes. (CSS background images after the cap are not listed.)
        let later: Vec<ElementFact> = order
            .iter()
            .skip(MAX_ELEMENT_FACTS)
            .filter(|&&i| doc.elements[i].tag_name.eq_ignore_ascii_case("img"))
            .map(|&i| elements::element_fact(&views, i, &parents))
            .collect();
        let (more, more_above) = derived::images(&later, &views, &parents, dims, &lh_rects);
        images.extend(more);
        above_fold_images.extend(more_above);
    }
    let (final_screenshot_mobile, final_screenshot_desktop) = if capture && want_lh {
        let linked_css = &raw[..linked_len];
        (
            capture_final(&doc, linked_css, (lw, lh), MOBILE_DEVICE_SCALE).ok(),
            capture_final(&doc, linked_css, (ldw, ldh), 1.0).ok(),
        )
    } else {
        (None, None)
    };
    let (css, span_unused) = css_scan::css_facts(&views, &raw, &order, import_depth, &spans);

    let mobile_media = css_scan::media_for(mw, mh);
    let mut stylesheets = linked.sheets;
    for (i, sheet) in stylesheets.iter_mut().enumerate() {
        sheet.unused_bytes = span_unused.get(i).map(|&n| n as u64);
        sheet.render_blocking =
            sheets::blocks_render(sheet.in_head, sheet.media.as_deref(), &mobile_media);
    }
    let inline_unused = span_unused.get(link_count..).unwrap_or(&[]);
    stylesheets.extend(sheets::inline_facts(
        &blocks,
        inline_unused,
        &mut budget,
        &mobile_media,
    ));
    let (inputs, forms) = controls::controls(&doc, &order, &parents);

    Ok(LayoutFacts {
        error: None,
        layout_mode: if book.is_some() { "rich" } else { "legacy" }.to_string(),
        stylesheets,
        desktop: viewport_facts(dw, dh, &lay_desk),
        mobile: viewport_facts(mw, mh, &lay_mob),
        lighthouse_mobile: lay_lh
            .as_ref()
            .map_or_else(ViewportFacts::default, |l| viewport_facts(lw, lh, l)),
        lighthouse_desktop: lay_lhd
            .as_ref()
            .map_or_else(ViewportFacts::default, |l| viewport_facts(ldw, ldh, l)),
        axe_desktop,
        final_screenshot_mobile,
        final_screenshot_desktop,
        a11y,
        a11y_rules_run: rule_catalog().iter().map(|r| r.id.to_string()).collect(),
        axe,
        elements_truncated: capped,
        injected_shifts: Vec::new(),
        injected_note: None,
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
        css,
        title_px,
        description_px,
        viewport_meta,
        user_scalable_no,
        maximum_scale,
        intrinsic_sizes_applied,
        dom: tree::dom_facts(&doc, &order, &parents),
        doctype: doctype::doctype(&page.html),
        inputs,
        forms,
        animations: anim::animations(&views, &order, &raw),
        above_fold_blocks: fold::above_fold_blocks(&facts, &views, dims),
        elements: facts,
    })
}

/// The cascade sheet for one viewport: flattened text parsed as CSS, with the document's registered
/// custom properties.
/// Render the page at one viewport with the linked sheets (the document's own `<style>` blocks are
/// already in the document). The PNG and its pixel size, or the renderer's reason it failed.
fn capture_final(
    doc: &Document,
    linked_css: &str,
    viewport: (i64, i64),
    device_scale_factor: f32,
) -> Result<ScreenshotFact, String> {
    let (w, h) = viewport;
    let flat = css_scan::flatten_media(linked_css, &css_scan::media_for(w, h), 0);
    let sheet = parse_stylesheet(&flat);
    let opts = RenderOptions {
        viewport_w: u32::try_from(w).unwrap_or(0),
        viewport_h: u32::try_from(h).unwrap_or(0),
        device_scale_factor,
        ..RenderOptions::default()
    };
    let shot = render_page(doc, Some(&sheet), &opts).map_err(|e| format!("{e:?}"))?;
    Ok(ScreenshotFact {
        png: shot.bytes,
        width: shot.pixel_width,
        height: shot.pixel_height,
    })
}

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
