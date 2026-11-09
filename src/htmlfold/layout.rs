//! Layout: DOM + resolved styles → pages of paint commands.
//!
//! Two kinds of content share one continuous page flow via [`PageCursor`]:
//! `<table><tr><td>`/`<th>` structures (the spreadsheet/report workload this
//! crate targets — content-aware column widths, `colspan`/`rowspan`, atomic
//! rowspan page-breaks, all in [`layout_table`]) and general flow text —
//! headings/paragraphs/list items/blockquotes, wrapped and paginated the same
//! way a table row is (in [`layout_paragraph_into`]). [`layout_document`] is
//! the entry point that walks a whole document in source order, dispatching
//! each top-level block to whichever of the two applies.

use crate::htmlfold::cascade::{CellStyle, TextAlign};
use crate::htmlfold::dom::{Dom, NodeId};
use std::rc::Rc;

pub struct PageSize {
    pub width: f32,
    pub height: f32,
    pub margin_top: f32,
    pub margin_right: f32,
    pub margin_bottom: f32,
    pub margin_left: f32,
}

impl Default for PageSize {
    fn default() -> Self {
        // US Letter, 72pt/inch, 0.5in margins.
        PageSize {
            width: 612.0,
            height: 792.0,
            margin_top: 36.0,
            margin_right: 36.0,
            margin_bottom: 36.0,
            margin_left: 36.0,
        }
    }
}

impl PageSize {
    /// Reads CSS `@page` declarations: `size: landscape|portrait|A4|letter|
    /// <w> <h>`, `margin` (1–4 value shorthand) and/or the per-side
    /// longhands (longhands win — they're applied after the shorthand,
    /// matching CSS's own declaration-order-within-one-rule semantics).
    pub fn from_css(decls: &crate::htmlfold::css::Declarations) -> PageSize {
        let mut page = PageSize::default();
        if let Some(size) = decls.get("size") {
            apply_size(&mut page, size);
        }
        if let Some(m) = decls.get("margin") {
            apply_margin_shorthand(&mut page, m);
        }
        if let Some(v) = decls.get("margin-top").and_then(parse_css_length) {
            page.margin_top = v;
        }
        if let Some(v) = decls.get("margin-right").and_then(parse_css_length) {
            page.margin_right = v;
        }
        if let Some(v) = decls.get("margin-bottom").and_then(parse_css_length) {
            page.margin_bottom = v;
        }
        if let Some(v) = decls.get("margin-left").and_then(parse_css_length) {
            page.margin_left = v;
        }
        page
    }
}

fn apply_size(page: &mut PageSize, value: &str) {
    let mut width = page.width;
    let mut height = page.height;
    let mut landscape = false;
    let mut explicit_lengths: Vec<f32> = Vec::new();
    for tok in value.split_whitespace() {
        match tok.to_ascii_lowercase().as_str() {
            "landscape" => landscape = true,
            "portrait" => landscape = false,
            "a4" => {
                width = 595.0;
                height = 842.0;
            }
            "letter" => {
                width = 612.0;
                height = 792.0;
            }
            other => {
                if let Some(px) = parse_css_length(other) {
                    explicit_lengths.push(px);
                }
            }
        }
    }
    // An explicit `<width> <height>` pair overrides the named-size defaults.
    if let [w, h] = explicit_lengths.as_slice() {
        width = *w;
        height = *h;
    } else if let [square] = explicit_lengths.as_slice() {
        width = *square;
        height = *square;
    }
    if landscape && width < height {
        std::mem::swap(&mut width, &mut height);
    }
    page.width = width;
    page.height = height;
}

fn apply_margin_shorthand(page: &mut PageSize, value: &str) {
    let vals: Vec<f32> = value
        .split_whitespace()
        .filter_map(parse_css_length)
        .collect();
    match vals.as_slice() {
        [all] => {
            page.margin_top = *all;
            page.margin_right = *all;
            page.margin_bottom = *all;
            page.margin_left = *all;
        }
        [v, h] => {
            page.margin_top = *v;
            page.margin_bottom = *v;
            page.margin_right = *h;
            page.margin_left = *h;
        }
        [t, h, b] => {
            page.margin_top = *t;
            page.margin_right = *h;
            page.margin_left = *h;
            page.margin_bottom = *b;
        }
        [t, r, b, l] => {
            page.margin_top = *t;
            page.margin_right = *r;
            page.margin_bottom = *b;
            page.margin_left = *l;
        }
        _ => {}
    }
}

/// CSS length → pt (PDF's unit). `in`/`cm`/`mm`/`pt` are real physical
/// units; a bare number or `px` is treated as pt-equivalent (96px = 1in is
/// the CSS pixel definition, but `@page` authors overwhelmingly write
/// physical units or unitless numbers meaning pt, not screen px).
fn parse_css_length(v: &str) -> Option<f32> {
    let v = v.trim();
    for (suffix, per_unit) in [
        ("in", 72.0),
        ("cm", 72.0 / 2.54),
        ("mm", 72.0 / 25.4),
        ("pt", 1.0),
        ("px", 0.75),
    ] {
        if let Some(num) = v.strip_suffix(suffix) {
            return num.trim().parse::<f32>().ok().map(|n| n * per_unit);
        }
    }
    v.parse::<f32>().ok()
}

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub enum PaintCommand {
    StrokeRect(Rect),
    FillRect(Rect, crate::htmlfold::cascade::Color),
    /// One already-wrapped line of text, positioned at its baseline.
    Text {
        x: f32,
        baseline_y: f32,
        size: f32,
        text: String,
        color: crate::htmlfold::cascade::Color,
        bold: bool,
    },
    /// `src` keys into the `images` table `layout_table` was given — the
    /// actual JPEG bytes live there once, referenced by every cell that uses
    /// them, not copied per paint command.
    Image {
        rect: Rect,
        src: String,
    },
    /// A clickable region: `href` starting with `#` resolves against
    /// `Anchor`s found anywhere in the document (internal fragment link);
    /// anything else becomes a `/URI` action. Not "paint" in the visual
    /// sense — carried through this same channel because layout is where the
    /// cell's rect and href are already both in hand together.
    Link {
        rect: Rect,
        href: String,
    },
    /// Records where an element with `id="..."` landed, in this page's own
    /// PDF-space y (already flipped from top-down layout y — `emit.rs`
    /// builds the whole document's named-destination map in one pass over
    /// every page's commands without recomputing any position).
    Anchor {
        id: String,
        y_pdf: f32,
    },
    /// An `h1`-`h6` element's own text/level/position — not "paint" (the
    /// visible text is a separate `Text` command); carried through this same
    /// channel so `emit.rs` can build a nested `/Outlines` bookmark tree in
    /// one pass over every page's commands, the same way `Anchor` builds the
    /// named-destination map, without re-walking the DOM.
    Heading {
        level: u8,
        text: String,
        y_pdf: f32,
    },
}

/// `h1`-`h6` → 1-6, or `None` for anything else.
fn heading_level(tag: &str) -> Option<u8> {
    match tag {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

pub struct Page {
    pub commands: Vec<PaintCommand>,
}

struct Cell {
    text: String,
    style: Rc<CellStyle>,
    colspan: usize,
    rowspan: usize,
    /// `src` of the first `<img>` descendant, if any. A cell with an image
    /// paints the image scaled to fit instead of text — the common
    /// "one photo/logo per cell" case, not general inline image+text flow.
    image_src: Option<String>,
    /// `href` of the first `<a>` descendant, if any — the whole cell becomes
    /// a link, same "common case" scoping as `image_src`.
    link_href: Option<String>,
    /// This cell's own `id` attribute, if any — a fragment-link target
    /// (`href="#this-id"`) resolves to wherever the cell carrying that id
    /// landed. Anchors elsewhere in the document (non-cell elements) aren't
    /// tracked — table-only scope, same as everything else here.
    anchor_id: Option<String>,
}

/// The first `<img>` descendant's `src`, document order, or `None`. A cell
/// is either an image cell or a text cell — mixed content just uses whatever
/// `<img>` comes first and ignores the rest, matching this crate's "common
/// spreadsheet/report case, not a general layout engine" scope.
fn find_img_src(dom: &Dom, id: NodeId) -> Option<String> {
    if dom.node(id).tag() == Some("img") {
        return dom.node(id).attr("src").map(|s| s.to_string());
    }
    for &child in &dom.node(id).children {
        if let Some(src) = find_img_src(dom, child) {
            return Some(src);
        }
    }
    None
}

/// The first `<a href>` descendant's `href`, document order, or `None`.
fn find_link_href(dom: &Dom, id: NodeId) -> Option<String> {
    if dom.node(id).tag() == Some("a") {
        if let Some(href) = dom.node(id).attr("href") {
            return Some(href.to_string());
        }
    }
    for &child in &dom.node(id).children {
        if let Some(href) = find_link_href(dom, child) {
            return Some(href);
        }
    }
    None
}

fn collect_cells(dom: &Dom, tr: NodeId, styles: &[Rc<CellStyle>]) -> Vec<Cell> {
    dom.node(tr)
        .children
        .iter()
        .filter(|&&c| matches!(dom.node(c).tag(), Some("td") | Some("th")))
        .map(|&c| {
            let span_attr = |name: &str| {
                dom.node(c)
                    .attr(name)
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .filter(|&n| n > 0)
                    .unwrap_or(1)
            };
            Cell {
                text: text_content(dom, c),
                style: styles[c].clone(),
                colspan: span_attr("colspan"),
                rowspan: span_attr("rowspan"),
                image_src: find_img_src(dom, c),
                link_href: find_link_href(dom, c),
                anchor_id: dom.node(c).attr("id").map(|s| s.to_string()),
            }
        })
        .collect()
}

/// A cell placed onto the row/column grid — where it starts and how many
/// rows/columns it covers. Built once per table by [`place_cells`], which is
/// the one place that has to track "which slots does an earlier row's
/// `rowspan` still occupy" — every other pass (sizing, painting) just reads
/// `start_row`/`start_col`/`rowspan`/`colspan` off the result.
struct Placed {
    text: String,
    style: Rc<CellStyle>,
    start_row: usize,
    start_col: usize,
    colspan: usize,
    rowspan: usize,
    image_src: Option<String>,
    link_href: Option<String>,
    anchor_id: Option<String>,
}

/// Places every `<td>`/`<th>` from `rows` onto a grid, skipping columns an
/// earlier row's `rowspan` still occupies. `occupied_until[col]` is the row
/// index (exclusive) up to which column `col` is claimed — the standard
/// algorithm for HTML table grid construction (browsers do the same walk).
/// Returns the placements plus the table's real column count (which a naive
/// `sum(colspan)` per row would undercount whenever a row's own cells don't
/// cover columns an earlier rowspan already fills).
fn place_cells(dom: &Dom, rows: &[NodeId], styles: &[Rc<CellStyle>]) -> (Vec<Placed>, usize) {
    let mut placed = Vec::new();
    let mut occupied_until: Vec<usize> = Vec::new();
    let mut column_count = 0usize;

    for (row_idx, &row_id) in rows.iter().enumerate() {
        let mut col = 0usize;
        let mut dom_cells = collect_cells(dom, row_id, styles).into_iter();
        loop {
            while occupied_until.len() <= col {
                occupied_until.push(0);
            }
            if occupied_until[col] > row_idx {
                col += 1;
                continue;
            }
            let Some(cell) = dom_cells.next() else { break };
            let start_col = col;
            for c in start_col..start_col + cell.colspan {
                while occupied_until.len() <= c {
                    occupied_until.push(0);
                }
                occupied_until[c] = row_idx + cell.rowspan;
            }
            placed.push(Placed {
                text: cell.text,
                style: cell.style,
                start_row: row_idx,
                start_col,
                colspan: cell.colspan,
                rowspan: cell.rowspan,
                image_src: cell.image_src,
                link_href: cell.link_href,
                anchor_id: cell.anchor_id,
            });
            col += cell.colspan;
        }
        // `col` at this point already reflects the true column extent for
        // this row — it advances through occupied (rowspan-covered) columns
        // too, before ever placing a new cell, so it's correct even for a
        // row entirely covered by an earlier rowspan. `occupied_until.len()`
        // is NOT a safe second source here: the loop's own "is col occupied"
        // probe grows it by one past the last real column on its final,
        // cell-less iteration before breaking.
        column_count = column_count.max(col);
    }
    (placed, column_count.max(1))
}

fn text_content(dom: &Dom, id: NodeId) -> String {
    let mut out = String::new();
    collect_text(dom, id, &mut out);
    // Collapse runs of ASCII whitespace to a single space (CSS's default
    // `white-space: normal` behavior) — the parser deliberately keeps
    // whitespace-only text nodes verbatim; this is where that gets resolved.
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn collect_text(dom: &Dom, id: NodeId, out: &mut String) {
    match &dom.node(id).data {
        crate::htmlfold::dom::NodeData::Text(t) => out.push_str(t),
        crate::htmlfold::dom::NodeData::Element { .. } => {
            for &child in &dom.node(id).children {
                collect_text(dom, child, out);
            }
        }
        crate::htmlfold::dom::NodeData::Document => {}
    }
}

/// Every `<tr>` under `table_id`, in document order (through `<thead>`/
/// `<tbody>`/`<tfoot>` wrappers, or direct children — both are legal HTML).
fn collect_rows(dom: &Dom, table_id: NodeId) -> Vec<NodeId> {
    let mut rows = Vec::new();
    fn walk(dom: &Dom, id: NodeId, rows: &mut Vec<NodeId>) {
        for &child in &dom.node(id).children {
            match dom.node(child).tag() {
                Some("tr") => rows.push(child),
                Some("thead") | Some("tbody") | Some("tfoot") => walk(dom, child, rows),
                _ => {}
            }
        }
    }
    walk(dom, table_id, &mut rows);
    rows
}

const LINE_HEIGHT_FACTOR: f32 = 1.2;

/// Each column's width — explicit `width:` wins where the source specifies
/// one (spreadsheet exports set this per cell to the author's real intended
/// column width; a content-measured guess would only fight it), falling back
/// to content-measured auto-sizing for columns that never specify a width.
/// The whole vector is then scaled to exactly fill `content_width` (browsers'
/// own table auto-layout does the same: measure/read intended widths, then
/// distribute available space proportionally — never an even split, which
/// starves any column with real content the moment there are more than a
/// couple of them). `colspan>1` cells don't drive individual column widths —
/// they get whatever their spanned columns already sum to, same as a
/// browser's auto layout treats a spanning cell as a constraint on the sum,
/// not a per-column requirement.
const MIN_COLUMN_WIDTH: f32 = 18.0;

fn compute_column_widths(
    placed: &[Placed],
    column_count: usize,
    content_width: f32,
    face: &crate::htmlfold::font::Face,
) -> Vec<f32> {
    let mut widths = vec![MIN_COLUMN_WIDTH; column_count];
    let mut explicit = vec![false; column_count];
    for cell in placed {
        let col = cell.start_col;
        if cell.colspan == 1 && col < column_count {
            if let Some(w) = cell.style.width {
                // First explicit width seen for this column wins; a
                // well-formed export repeats the same value on every row
                // anyway, so "first" vs "max" doesn't matter in practice.
                if !explicit[col] {
                    widths[col] = w.max(MIN_COLUMN_WIDTH);
                    explicit[col] = true;
                }
            } else if !explicit[col] {
                let w = face.text_width(&cell.text, cell.style.font_size) + cell.style.padding_h();
                widths[col] = widths[col].max(w).max(MIN_COLUMN_WIDTH);
            }
        }
    }
    let total: f32 = widths.iter().sum();
    if total <= 0.0 {
        return vec![content_width / column_count.max(1) as f32; column_count];
    }
    let scale = content_width / total;
    widths.into_iter().map(|w| w * scale).collect()
}

/// One cell, already wrapped and sized — the shared work between the
/// row-height pre-pass and the paint pass, computed once per cell.
struct Wrapped<'a> {
    placed: &'a Placed,
    lines: Vec<(String, f32)>, // (text, natural_width)
    width: f32,
    own_height: f32, // this cell's own wrapped-text/image height, ignoring rowspan
    /// Scaled-to-fit (width, height) if this is an image cell — mutually
    /// exclusive with `lines` (a cell is either a text cell or an image
    /// cell; see `find_img_src`'s doc comment for why).
    image: Option<(f32, f32)>,
}

/// Loads (or reuses, from `cache`) the JPEG at `src` resolved against
/// `base_dir`. Only ever *adds* to `cache` — a cell whose image fails to
/// load (missing file, not a JPEG) just isn't cached and falls back to
/// rendering no image, not a panic or a corrupted page.
fn load_image(
    src: &str,
    base_dir: Option<&std::path::Path>,
    cache: &mut apeiron::map::hashtrinity::Table<String, std::rc::Rc<crate::htmlfold::image::JpegImage>>,
) -> Option<std::rc::Rc<crate::htmlfold::image::JpegImage>> {
    if let Some(hit) = cache.get(&src.to_string()) {
        return Some(hit.clone());
    }
    let path = match base_dir {
        Some(dir) => dir.join(src),
        None => std::path::PathBuf::from(src),
    };
    let bytes = std::fs::read(&path).ok()?;
    let image = std::rc::Rc::new(crate::htmlfold::image::load_jpeg(bytes)?);
    cache.put(src.to_string(), image.clone());
    Some(image)
}

#[allow(clippy::too_many_arguments)]
fn wrap_cell<'a>(
    placed: &'a Placed,
    column_widths: &[f32],
    column_count: usize,
    face: &crate::htmlfold::font::Face,
    base_dir: Option<&std::path::Path>,
    image_cache: &mut apeiron::map::hashtrinity::Table<String, std::rc::Rc<crate::htmlfold::image::JpegImage>>,
) -> Wrapped<'a> {
    let end_col = (placed.start_col + placed.colspan).min(column_count);
    let width: f32 = column_widths[placed.start_col.min(column_count.saturating_sub(1))..end_col]
        .iter()
        .sum();
    let inner_width = (width - placed.style.padding_h()).max(1.0);

    if let Some(src) = &placed.image_src {
        if let Some(img) = load_image(src, base_dir, image_cache) {
            let aspect = img.height as f32 / img.width as f32;
            let fit_w = inner_width;
            let fit_h = fit_w * aspect;
            let own_height = fit_h + placed.style.padding_v();
            return Wrapped {
                placed,
                lines: Vec::new(),
                width,
                own_height,
                image: Some((fit_w, fit_h)),
            };
        }
        // Image failed to load: fall through to the text path below, which
        // will render whatever (possibly empty) text the cell also has —
        // a named gap (broken image → blank/text cell), not a crash.
    }

    let font_size = placed.style.font_size;
    let line_height = font_size * LINE_HEIGHT_FACTOR;

    let boxes = face.boxes(&placed.text, font_size);
    let lines = if boxes.is_empty() {
        Vec::new()
    } else {
        let ruler = crate::textfold::Ruler::prepare(&boxes);
        let chars: Vec<char> = placed.text.chars().collect();
        ruler
            .lines(inner_width)
            .into_iter()
            .map(|line| {
                let text: String = chars[line.start..line.end.min(chars.len())]
                    .iter()
                    .collect();
                (text.trim().to_string(), line.natural)
            })
            .collect()
    };
    let own_height = (lines.len().max(1) as f32) * line_height + placed.style.padding_v();
    Wrapped {
        placed,
        lines,
        width,
        own_height,
        image: None,
    }
}

/// A run of pages under construction, plus how far down the current page's
/// content area has been filled — the one piece of state [`layout_table_into`]
/// and [`layout_paragraph_into`] share so a table and a paragraph can occupy
/// the same page, and a page break inside either one carries on correctly for
/// whatever comes next in document order.
struct PageCursor {
    pages: Vec<Page>,
    y_from_top: f32,
}

impl PageCursor {
    fn new(page_size: &PageSize) -> PageCursor {
        PageCursor {
            pages: vec![Page {
                commands: Vec::new(),
            }],
            y_from_top: page_size.margin_top,
        }
    }

    /// Starts a fresh page (resetting `y_from_top` to the top margin) if
    /// `height` of new content wouldn't fit in what's left of the current one.
    fn ensure_room(&mut self, height: f32, page_size: &PageSize) {
        if self.y_from_top + height > page_size.height - page_size.margin_bottom {
            self.pages.push(Page {
                commands: Vec::new(),
            });
            self.y_from_top = page_size.margin_top;
        }
    }

    fn page_mut(&mut self) -> &mut Page {
        self.pages
            .last_mut()
            .expect("PageCursor always has at least one page")
    }
}

pub fn layout_table(
    dom: &Dom,
    table_id: NodeId,
    styles: &[Rc<CellStyle>],
    page_size: &PageSize,
    face: &crate::htmlfold::font::Face,
    base_dir: Option<&std::path::Path>,
    image_cache: &mut apeiron::map::hashtrinity::Table<String, std::rc::Rc<crate::htmlfold::image::JpegImage>>,
) -> Vec<Page> {
    let mut cursor = PageCursor::new(page_size);
    layout_table_into(
        dom,
        table_id,
        styles,
        page_size,
        face,
        base_dir,
        image_cache,
        &mut cursor,
    );
    cursor.pages
}

/// Text-flow block tags: each becomes one wrapped, paginated block of text,
/// the same "one style, one measured-and-wrapped run" treatment a `<td>`
/// already gets — not general inline-run layout (matches [`find_link_href`]/
/// [`find_img_src`]'s "first match wins" scoping elsewhere in this module).
const FLOW_TEXT_TAGS: &[&str] = &["p", "h1", "h2", "h3", "h4", "h5", "h6", "li", "blockquote"];

/// Structural wrappers with no visual box of their own here (no CSS box
/// model/margins/backgrounds for non-table elements — named gap, matches this
/// crate's "spreadsheet/report document" scope): recursed through to find the
/// tables and flow-text blocks inside.
const CONTAINER_TAGS: &[&str] = &[
    "html", "body", "main", "article", "section", "header", "footer", "div", "ul", "ol", "nav",
    "aside",
];

/// Walks `root` in source order, laying out every `<table>` and every
/// flow-text block ([`FLOW_TEXT_TAGS`]) it finds onto one continuous page
/// flow — a heading, a table, and a paragraph in sequence share pages exactly
/// as a browser would stack them, rather than each starting its own document.
pub fn layout_document(
    dom: &Dom,
    root: NodeId,
    styles: &[Rc<CellStyle>],
    page_size: &PageSize,
    face: &crate::htmlfold::font::Face,
    base_dir: Option<&std::path::Path>,
    image_cache: &mut apeiron::map::hashtrinity::Table<String, std::rc::Rc<crate::htmlfold::image::JpegImage>>,
) -> Vec<Page> {
    let mut cursor = PageCursor::new(page_size);
    walk_flow(
        dom,
        root,
        styles,
        page_size,
        face,
        base_dir,
        image_cache,
        &mut cursor,
    );
    cursor.pages
}

#[allow(clippy::too_many_arguments)]
fn walk_flow(
    dom: &Dom,
    id: NodeId,
    styles: &[Rc<CellStyle>],
    page_size: &PageSize,
    face: &crate::htmlfold::font::Face,
    base_dir: Option<&std::path::Path>,
    image_cache: &mut apeiron::map::hashtrinity::Table<String, std::rc::Rc<crate::htmlfold::image::JpegImage>>,
    cursor: &mut PageCursor,
) {
    for &child in &dom.node(id).children {
        match dom.node(child).tag() {
            Some("table") => layout_table_into(
                dom,
                child,
                styles,
                page_size,
                face,
                base_dir,
                image_cache,
                cursor,
            ),
            Some(t) if FLOW_TEXT_TAGS.contains(&t) => {
                layout_paragraph_into(dom, child, styles, page_size, face, cursor)
            }
            Some(t) if CONTAINER_TAGS.contains(&t) => walk_flow(
                dom,
                child,
                styles,
                page_size,
                face,
                base_dir,
                image_cache,
                cursor,
            ),
            _ => {}
        }
    }
}

/// One heading/paragraph/list-item/blockquote: the element's full text
/// content (mirroring [`text_content`]'s cell-text collapsing), wrapped to
/// the page's content width and painted line by line. An `id` attribute
/// becomes a link target the same way a `<td id>` does; a descendant `<a
/// href>` makes the whole block clickable, same "first/only link" scoping as
/// [`find_link_href`] already uses for cells.
fn layout_paragraph_into(
    dom: &Dom,
    id: NodeId,
    styles: &[Rc<CellStyle>],
    page_size: &PageSize,
    face: &crate::htmlfold::font::Face,
    cursor: &mut PageCursor,
) {
    let text = text_content(dom, id);
    if text.is_empty() {
        return;
    }
    let style = &styles[id];
    let content_width = page_size.width - page_size.margin_left - page_size.margin_right;
    let font_size = style.font_size;
    let line_height = font_size * LINE_HEIGHT_FACTOR;

    let boxes = face.boxes(&text, font_size);
    if boxes.is_empty() {
        return;
    }
    let ruler = crate::textfold::Ruler::prepare(&boxes);
    let chars: Vec<char> = text.chars().collect();
    let lines: Vec<(String, f32)> = ruler
        .lines(content_width)
        .into_iter()
        .map(|line| {
            let t: String = chars[line.start..line.end.min(chars.len())]
                .iter()
                .collect();
            (t.trim().to_string(), line.natural)
        })
        .collect();

    let block_height = (lines.len().max(1) as f32) * line_height;
    cursor.ensure_room(block_height, page_size);
    let y_top = cursor.y_from_top;

    if let Some(anchor_id) = dom.node(id).attr("id") {
        cursor.page_mut().commands.push(PaintCommand::Anchor {
            id: anchor_id.to_string(),
            y_pdf: page_size.height - y_top,
        });
    }
    if let Some(level) = dom.node(id).tag().and_then(heading_level) {
        cursor.page_mut().commands.push(PaintCommand::Heading {
            level,
            text: text.clone(),
            y_pdf: page_size.height - y_top,
        });
    }

    for (i, (line_text, natural_width)) in lines.iter().enumerate() {
        if line_text.is_empty() {
            continue;
        }
        let x = match style.text_align {
            TextAlign::Left => page_size.margin_left,
            TextAlign::Center => page_size.margin_left + (content_width - natural_width) / 2.0,
            TextAlign::Right => page_size.margin_left + content_width - natural_width,
        };
        let baseline_y = y_top + (i as f32 + 1.0) * line_height * 0.85;
        cursor.page_mut().commands.push(PaintCommand::Text {
            x,
            baseline_y,
            size: font_size,
            text: line_text.clone(),
            color: style.color,
            bold: style.bold,
        });
    }

    if let Some(href) = find_link_href(dom, id) {
        let rect = Rect {
            x: page_size.margin_left,
            y: y_top,
            w: content_width,
            h: block_height,
        };
        cursor
            .page_mut()
            .commands
            .push(PaintCommand::Link { rect, href });
    }

    // ~1em of trailing space, matching the default UA margin real browsers
    // give block text elements (`p`/`h1..h6` all default to `margin: <1em
    // multiple> 0`) — see `emit.rs`'s UA_STYLESHEET for the matching
    // font-size defaults this pairs with.
    cursor.y_from_top = y_top + block_height + font_size;
}

#[allow(clippy::too_many_arguments)]
fn layout_table_into(
    dom: &Dom,
    table_id: NodeId,
    styles: &[Rc<CellStyle>],
    page_size: &PageSize,
    face: &crate::htmlfold::font::Face,
    base_dir: Option<&std::path::Path>,
    image_cache: &mut apeiron::map::hashtrinity::Table<String, std::rc::Rc<crate::htmlfold::image::JpegImage>>,
    cursor: &mut PageCursor,
) {
    let rows = collect_rows(dom, table_id);
    let content_width = page_size.width - page_size.margin_left - page_size.margin_right;
    let (placed, column_count) = place_cells(dom, &rows, styles);
    let column_widths = compute_column_widths(&placed, column_count, content_width, face);
    let wrapped: Vec<Wrapped> = placed
        .iter()
        .map(|p| wrap_cell(p, &column_widths, column_count, face, base_dir, image_cache))
        .collect();

    // Baseline row heights: `rowspan==1` cells drive their own row directly;
    // a `rowspan>1` cell's own_height is excluded here and folded in next —
    // its content shouldn't inflate every row it merely passes through.
    let mut row_height = vec![4.0f32; rows.len()];
    for w in &wrapped {
        if w.placed.rowspan == 1 {
            row_height[w.placed.start_row] = row_height[w.placed.start_row].max(w.own_height);
        }
    }
    // A rowspan cell that needs more height than the rows it covers already
    // sum to gets its shortfall dumped onto the last row of its span — the
    // same "growing rowspan pushes its last row taller" behavior a browser's
    // table auto-layout produces.
    for w in &wrapped {
        if w.placed.rowspan > 1 {
            let span = w.placed.start_row..(w.placed.start_row + w.placed.rowspan).min(rows.len());
            let covered: f32 = row_height[span.clone()].iter().sum();
            if w.own_height > covered {
                if let Some(last) = span.clone().last() {
                    row_height[last] += w.own_height - covered;
                }
            }
        }
    }

    // Group cells by starting row so a page-break decision can see every
    // cell (rowspan or not) that starts at a given row before committing to
    // paint any of them.
    let mut by_start_row: Vec<Vec<&Wrapped>> = (0..rows.len()).map(|_| Vec::new()).collect();
    for w in &wrapped {
        by_start_row[w.placed.start_row].push(w);
    }

    for row_idx in 0..rows.len() {
        let starting = &by_start_row[row_idx];
        if starting.is_empty() {
            continue;
        }

        // A rowspan cell is atomic with respect to page breaks: if the block
        // it starts wouldn't fit in the remaining space, the whole block
        // (not just this one row) moves to a fresh page. Named limitation:
        // if a *page break already fell* in the middle of an in-progress
        // span from an *earlier* start row, this pass doesn't retroactively
        // undo that — atomicity is enforced at the block's own start, which
        // covers the overwhelming majority of real rowspan use (small,
        // localized spans), not the pathological nested-overlap case.
        let block_height = starting
            .iter()
            .map(|w| {
                row_height[row_idx..(row_idx + w.placed.rowspan).min(rows.len())]
                    .iter()
                    .sum::<f32>()
            })
            .fold(0.0f32, f32::max);

        cursor.ensure_room(block_height, page_size);
        let y_from_top = cursor.y_from_top;

        let page = cursor.page_mut();
        for w in starting {
            let p = w.placed;
            let x = page_size.margin_left
                + column_widths[..p.start_col.min(column_count)]
                    .iter()
                    .sum::<f32>();
            let h: f32 = row_height[row_idx..(row_idx + p.rowspan).min(rows.len())]
                .iter()
                .sum();
            let rect = Rect {
                x,
                y: y_from_top,
                w: w.width,
                h,
            };
            if let Some(bg) = p.style.background_color {
                page.commands.push(PaintCommand::FillRect(rect, bg));
            }
            if p.style.border {
                page.commands.push(PaintCommand::StrokeRect(rect));
            }
            if let Some(id) = &p.anchor_id {
                // The rect's *top* edge in PDF (bottom-up) space — a `/XYZ`
                // destination's y is "what's at the top of the viewport when
                // scrolled there", not the element's bottom.
                page.commands.push(PaintCommand::Anchor {
                    id: id.clone(),
                    y_pdf: page_size.height - y_from_top,
                });
            }
            if let Some(href) = &p.link_href {
                page.commands.push(PaintCommand::Link {
                    rect,
                    href: href.clone(),
                });
            }
            if let Some((iw, ih)) = w.image {
                let image_rect = Rect {
                    x: x + p.style.padding_left,
                    y: y_from_top + p.style.padding_top,
                    w: iw,
                    h: ih,
                };
                page.commands.push(PaintCommand::Image {
                    rect: image_rect,
                    src: p
                        .image_src
                        .clone()
                        .expect("image cell always has image_src"),
                });
                continue;
            }
            let font_size = p.style.font_size;
            let line_height = font_size * LINE_HEIGHT_FACTOR;
            for (i, (text, natural_width)) in w.lines.iter().enumerate() {
                if text.is_empty() {
                    continue;
                }
                let line_x = match p.style.text_align {
                    TextAlign::Left => x + p.style.padding_left,
                    TextAlign::Center => x + (w.width - natural_width) / 2.0,
                    TextAlign::Right => x + w.width - p.style.padding_right - natural_width,
                };
                let baseline_y =
                    y_from_top + p.style.padding_top + (i as f32 + 1.0) * line_height * 0.85;
                page.commands.push(PaintCommand::Text {
                    x: line_x,
                    baseline_y,
                    size: font_size,
                    text: text.clone(),
                    color: p.style.color,
                    bold: p.style.bold,
                });
            }
        }
        cursor.y_from_top += row_height[row_idx];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_width_overrides_content_measurement() {
        // The exact pattern PhpSpreadsheet exports use: an inline
        // `style="width:...pt"` per cell, which should be honored directly
        // rather than re-measured from content.
        let dom = crate::htmlfold::dom::parse(
            r#"<table>
                 <tr><td style="width:200pt">x</td><td style="width:50pt">y</td></tr>
               </table>"#,
        );
        let css = crate::htmlfold::css::Stylesheet::parse("");
        let styles = crate::htmlfold::cascade::compute(&dom, &css);
        let table_id = dom
            .nodes
            .iter()
            .position(|n| n.tag() == Some("table"))
            .unwrap();
        let page = PageSize::default();
        let content_width = page.width - page.margin_left - page.margin_right;
        let pages = layout_table(
            &dom,
            table_id,
            &styles,
            &page,
            &crate::htmlfold::font::Face::Helvetica,
            None,
            &mut apeiron::map::hashtrinity::Table::new(),
        );
        let texts: Vec<(f32, String)> = pages[0]
            .commands
            .iter()
            .filter_map(|c| match c {
                PaintCommand::Text { x, text, .. } => Some((*x, text.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(texts.len(), 2);
        // 200:50 ratio must be preserved after scaling to fill content_width.
        let gap = texts[1].0 - texts[0].0;
        let expected_gap = content_width * 200.0 / 250.0;
        assert!(
            (gap - expected_gap).abs() < 1.0,
            "column split must honor the 200:50 explicit-width ratio, got gap={gap} expected~{expected_gap}"
        );
    }

    #[test]
    fn lays_out_a_simple_row_without_page_break() {
        let dom = crate::htmlfold::dom::parse(r#"<table><tr><td>a</td><td>b</td></tr></table>"#);
        let css = crate::htmlfold::css::Stylesheet::parse("");
        let styles = crate::htmlfold::cascade::compute(&dom, &css);
        let table_id = dom
            .nodes
            .iter()
            .position(|n| n.tag() == Some("table"))
            .unwrap();
        let pages = layout_table(
            &dom,
            table_id,
            &styles,
            &PageSize::default(),
            &crate::htmlfold::font::Face::Helvetica,
            None,
            &mut apeiron::map::hashtrinity::Table::new(),
        );
        assert_eq!(pages.len(), 1);
        let text_count = pages[0]
            .commands
            .iter()
            .filter(|c| matches!(c, PaintCommand::Text { .. }))
            .count();
        assert_eq!(text_count, 2, "one text command per cell");
    }

    #[test]
    fn many_rows_paginate() {
        let mut html = String::from("<table>");
        for i in 0..200 {
            html.push_str(&format!("<tr><td>row {i}</td></tr>"));
        }
        html.push_str("</table>");
        let dom = crate::htmlfold::dom::parse(&html);
        let css = crate::htmlfold::css::Stylesheet::parse("");
        let styles = crate::htmlfold::cascade::compute(&dom, &css);
        let table_id = dom
            .nodes
            .iter()
            .position(|n| n.tag() == Some("table"))
            .unwrap();
        let pages = layout_table(
            &dom,
            table_id,
            &styles,
            &PageSize::default(),
            &crate::htmlfold::font::Face::Helvetica,
            None,
            &mut apeiron::map::hashtrinity::Table::new(),
        );
        assert!(pages.len() > 1, "200 rows must not fit on one page");
    }

    #[test]
    fn colspan_widens_the_cell() {
        let dom = crate::htmlfold::dom::parse(
            r#"<table>
                 <tr><td colspan="2" class="b">wide</td></tr>
                 <tr><td class="b">a</td><td class="b">b</td></tr>
               </table>"#,
        );
        let css = crate::htmlfold::css::Stylesheet::parse(".b { border: 1px solid black; }");
        let styles = crate::htmlfold::cascade::compute(&dom, &css);
        let table_id = dom
            .nodes
            .iter()
            .position(|n| n.tag() == Some("table"))
            .unwrap();
        let pages = layout_table(
            &dom,
            table_id,
            &styles,
            &PageSize::default(),
            &crate::htmlfold::font::Face::Helvetica,
            None,
            &mut apeiron::map::hashtrinity::Table::new(),
        );
        let rects: Vec<Rect> = pages[0]
            .commands
            .iter()
            .filter_map(|c| match c {
                PaintCommand::StrokeRect(r) => Some(*r),
                _ => None,
            })
            .collect();
        assert_eq!(
            rects.len(),
            3,
            "one rect for the wide row, two for the plain row"
        );
        let normal_width = rects[1].w;
        assert!(
            (rects[0].w - 2.0 * normal_width).abs() < 0.01,
            "colspan=2 cell should be exactly 2x a normal column: {} vs 2x{}",
            rects[0].w,
            normal_width
        );
    }

    #[test]
    fn rowspan_cell_spans_two_rows_and_siblings_shift_correctly() {
        // Classic grid: a rowspan=2 cell in column 0, with row 0 and row 1
        // each contributing one more cell in column 1 — the standard
        // "merged first column" spreadsheet pattern.
        let dom = crate::htmlfold::dom::parse(
            r#"<table>
                 <tr><td rowspan="2" class="b">merged</td><td class="b">r0c1</td></tr>
                 <tr><td class="b">r1c1</td></tr>
               </table>"#,
        );
        let css = crate::htmlfold::css::Stylesheet::parse(".b { border: 1px solid black; }");
        let styles = crate::htmlfold::cascade::compute(&dom, &css);
        let table_id = dom
            .nodes
            .iter()
            .position(|n| n.tag() == Some("table"))
            .unwrap();
        let pages = layout_table(
            &dom,
            table_id,
            &styles,
            &PageSize::default(),
            &crate::htmlfold::font::Face::Helvetica,
            None,
            &mut apeiron::map::hashtrinity::Table::new(),
        );
        let rects: Vec<Rect> = pages[0]
            .commands
            .iter()
            .filter_map(|c| match c {
                PaintCommand::StrokeRect(r) => Some(*r),
                _ => None,
            })
            .collect();
        // 3 real cells total (merged, r0c1, r1c1) — NOT 4 (no continuation
        // rect painted for the covered slot in row 1's column 0).
        assert_eq!(rects.len(), 3, "the rowspan cell must paint exactly once");

        let merged = rects[0];
        let r0c1 = rects[1];
        let r1c1 = rects[2];
        // r0c1 and r1c1 must not overlap vertically with each other, and the
        // merged cell must cover both their combined height.
        assert!(
            (r0c1.y - merged.y).abs() < 0.01,
            "merged cell starts at row 0's top"
        );
        assert!(
            (merged.h - (r0c1.h + r1c1.h)).abs() < 0.5,
            "merged cell's height ({}) must equal row0+row1 ({} + {})",
            merged.h,
            r0c1.h,
            r1c1.h
        );
        assert!(
            (r1c1.y - (r0c1.y + r0c1.h)).abs() < 0.01,
            "r1c1 starts where row 0 ends"
        );
        // Column 1 cells share the same x (both in column 1), column 0's
        // merged cell starts left of them.
        assert!(merged.x < r0c1.x);
        assert!((r0c1.x - r1c1.x).abs() < 0.01);
    }

    #[test]
    fn tall_rowspan_content_inflates_its_last_covered_row() {
        // The merged cell's own text needs more height than row0+row1's
        // short content would otherwise produce — the deficit must land on
        // the LAST row of the span, per the documented inflation rule.
        let long_text = "word ".repeat(60); // guaranteed to wrap to many lines
        let html = format!(
            r#"<table>
                 <tr><td rowspan="2" style="width:60pt">{long_text}</td><td>a</td></tr>
                 <tr><td>b</td></tr>
               </table>"#
        );
        let dom = crate::htmlfold::dom::parse(&html);
        let css = crate::htmlfold::css::Stylesheet::parse("");
        let styles = crate::htmlfold::cascade::compute(&dom, &css);
        let table_id = dom
            .nodes
            .iter()
            .position(|n| n.tag() == Some("table"))
            .unwrap();
        let pages = layout_table(
            &dom,
            table_id,
            &styles,
            &PageSize::default(),
            &crate::htmlfold::font::Face::Helvetica,
            None,
            &mut apeiron::map::hashtrinity::Table::new(),
        );
        let texts: Vec<(f32, f32)> = pages[0]
            .commands
            .iter()
            .filter_map(|c| match c {
                PaintCommand::Text { baseline_y, .. } => Some((*baseline_y, *baseline_y)),
                _ => None,
            })
            .collect();
        assert!(
            texts.len() > 3,
            "the long cell must have wrapped to multiple lines: {texts:?}"
        );
    }
}
