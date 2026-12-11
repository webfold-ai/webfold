//! Rules for data tables: `empty-table-header`, `scope-attr-valid`, `table-duplicate-name`,
//! `table-fake-caption`, `td-has-header`, `td-headers-attr` and `th-has-data-cells`. Header
//! relations come from the table grid (`super::grid`): a header applies to the cells in its row
//! and column, or to the cells that name it in their `headers` attribute.

use super::grid::{all_cells, build, table_rows, Grid};
use super::util::{
    attr, attr_nonblank, collapse, descendants, element_children, explicit_role, has_attr, node,
    tag_of, text_of, undecided, verdict, View,
};
use crate::a11y::{is_focusable, is_valid_aria_role};
use crate::dom::Document;
use crate::lighthouse::artifacts::AxeNode;
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};
use std::collections::{HashMap, HashSet};

const LANDMARK_ROLES: &[&str] = &[
    "banner",
    "complementary",
    "contentinfo",
    "form",
    "main",
    "navigation",
    "region",
    "search",
];

pub(super) const EMPTY_TABLE_HEADER: RuleDef = RuleDef {
    id: "empty-table-header",
    impact: "minor",
    tags: &["cat.name-role-value", "best-practice"],
    check: check_empty_table_header,
};

pub(super) const SCOPE_ATTR_VALID: RuleDef = RuleDef {
    id: "scope-attr-valid",
    impact: "moderate",
    tags: &["cat.tables", "best-practice"],
    check: check_scope_attr_valid,
};

pub(super) const TABLE_DUPLICATE_NAME: RuleDef = RuleDef {
    id: "table-duplicate-name",
    impact: "minor",
    tags: &["cat.tables", "best-practice", "RGAAv4", "RGAA-5.2.1"],
    check: check_table_duplicate_name,
};

pub(super) const TABLE_FAKE_CAPTION: RuleDef = RuleDef {
    id: "table-fake-caption",
    impact: "serious",
    tags: &[
        "cat.tables",
        "experimental",
        "wcag2a",
        "wcag131",
        "section508",
        "section508.22.g",
        "EN-301-549",
        "EN-9.1.3.1",
        "RGAAv4",
        "RGAA-5.4.1",
    ],
    check: check_table_fake_caption,
};

pub(super) const TD_HAS_HEADER: RuleDef = RuleDef {
    id: "td-has-header",
    impact: "critical",
    tags: &[
        "cat.tables",
        "experimental",
        "wcag2a",
        "wcag131",
        "section508",
        "section508.22.g",
        "TTv5",
        "TT14.b",
        "EN-301-549",
        "EN-9.1.3.1",
        "RGAAv4",
        "RGAA-5.7.4",
    ],
    check: check_td_has_header,
};

pub(super) const TD_HEADERS_ATTR: RuleDef = RuleDef {
    id: "td-headers-attr",
    impact: "serious",
    tags: &[
        "cat.tables",
        "wcag2a",
        "wcag131",
        "section508",
        "section508.22.g",
        "TTv5",
        "TT14.b",
        "EN-301-549",
        "EN-9.1.3.1",
        "RGAAv4",
        "RGAA-5.7.4",
    ],
    check: check_td_headers_attr,
};

pub(super) const TH_HAS_DATA_CELLS: RuleDef = RuleDef {
    id: "th-has-data-cells",
    impact: "serious",
    tags: &[
        "cat.tables",
        "wcag2a",
        "wcag131",
        "section508",
        "section508.22.g",
        "TTv5",
        "TT14.b",
        "EN-301-549",
        "EN-9.1.3.1",
        "RGAAv4",
        "RGAA-5.7.1",
    ],
    check: check_th_has_data_cells,
};

// ── Table classification ────────────────────────────────────────────────────────────────

/// axe's data-table test, without its border-and-size heuristic for tables with no structural
/// markup: a table is a data table when it says so with a role, a summary, a caption, a thead or
/// tfoot, a colgroup, a th, or editable content.
pub fn is_data_table(view: &View<'_>, table: usize) -> bool {
    let doc = view.doc;
    let role = explicit_role(doc, table);
    if matches!(role.as_deref(), Some("presentation" | "none")) && !is_focusable(doc, table) {
        return false;
    }
    if editable_ancestor_or_self(doc, table) {
        return true;
    }
    if matches!(role.as_deref(), Some("grid" | "treegrid" | "table")) {
        return true;
    }
    if role.as_deref().is_some_and(|r| LANDMARK_ROLES.contains(&r)) {
        return true;
    }
    if attr(doc, table, "datatable").as_deref() == Some("0") {
        return false;
    }
    if attr(doc, table, "summary").is_some_and(|v| !v.is_empty()) {
        return true;
    }
    let children = element_children(doc, table);
    if children.iter().any(|&c| {
        matches!(
            tag_of(doc, c).as_str(),
            "thead" | "tfoot" | "caption" | "colgroup"
        )
    }) {
        return true;
    }
    all_cells(doc, table)
        .into_iter()
        .any(|c| tag_of(doc, c) == "th")
}

fn editable_ancestor_or_self(doc: &Document, el: usize) -> bool {
    let mut cur = Some(el);
    while let Some(i) = cur {
        if attr(doc, i, "contenteditable").as_deref() == Some("true") {
            return true;
        }
        cur = super::util::parent_of(doc, i);
    }
    false
}

/// The data tables visible to assistive technology.
fn data_tables(view: &View<'_>) -> Vec<usize> {
    view.visible_elements(|el| tag_of(view.doc, el) == "table" && is_data_table(view, el))
}

/// axe's `isDataTable` in full — the fallback chain that [`is_data_table`] leaves out, for the
/// tables with no structural markup at all (no `th`, no caption, no summary, no `thead`).
/// `table-fake-caption` reads this one because `data-table-matches` is that rule's `matches`, and
/// `td-has-header` reads it because `data-table-large-matches` asks `isDataTable` too. The other
/// table rules keep the shared prefix they were ported against, so that moving one rule's
/// applicability moves that rule's verdict and no other.
fn is_data_table_by_axe(view: &View<'_>, table: usize) -> bool {
    let doc = view.doc;
    let role = explicit_role(doc, table);
    if matches!(role.as_deref(), Some("presentation" | "none")) && !is_focusable(doc, table) {
        return false;
    }
    if attr(doc, table, "datatable").as_deref() == Some("0") {
        return false;
    }
    if is_data_table(view, table) {
        return true;
    }
    let rows = table_rows(doc, table);
    let cells = all_cells(doc, table);
    // A cell that carries a header's markup (or a header role) makes the table a data table.
    if cells.iter().any(|&c| cell_says_header(doc, c)) {
        return true;
    }
    // A table nested in a table is a layout table.
    if descendants(doc, table)
        .into_iter()
        .any(|c| tag_of(doc, c) == "table")
    {
        return false;
    }
    // One row, or a sample row of one plain cell, is a layout table.
    if rows.len() < 2 {
        return false;
    }
    let sample = rows[rows.len().div_ceil(2)];
    let sample_cells = super::grid::cells_of_row(doc, sample);
    let spans = sample_cells.iter().any(|&c| {
        attr(doc, c, "colspan")
            .and_then(|v| v.trim().parse::<i64>().ok())
            .is_some_and(|n| n > 1)
    });
    if sample_cells.len() == 1 && !spans {
        return false;
    }
    // Many columns make a data table.
    if sample_cells.len() >= 5 {
        return true;
    }
    // Borders around the cells make a data table.
    if cells.iter().any(|&c| {
        ["top", "right", "bottom", "left"]
            .iter()
            .any(|&side| view.style(c).border_visible(side))
    }) {
        return true;
    }
    // Rows painted with a background of their own, or differently from each other, make a data
    // table.
    let backgrounds: Vec<_> = rows
        .iter()
        .map(|&r| view.style(r).background_color())
        .collect();
    if backgrounds.iter().any(|bg| !bg.is_transparent())
        || backgrounds.windows(2).any(|w| w[0] != w[1])
    {
        return true;
    }
    // Many rows make a data table.
    if rows.len() >= 20 {
        return true;
    }
    // A table nearly as wide as the viewport, or with few cells, is a layout table.
    if view
        .rect(table)
        .is_some_and(|r| r.w > (view.viewport.0 as f64 * 0.95) as i64)
    {
        return false;
    }
    if cells.len() < 10 {
        return false;
    }
    // A table holding an embedded object is a layout table.
    if descendants(doc, table).into_iter().any(|c| {
        matches!(
            tag_of(doc, c).as_str(),
            "object" | "embed" | "iframe" | "applet"
        )
    }) {
        return false;
    }
    true
}

/// Does the cell carry a header's markup: a `scope`, `headers` or `abbr` attribute, a header role,
/// or an `abbr` element as its only child?
fn cell_says_header(doc: &Document, cell: usize) -> bool {
    if ["scope", "headers", "abbr"]
        .iter()
        .any(|name| has_attr(doc, cell, name))
    {
        return true;
    }
    if explicit_role(doc, cell).is_some_and(|r| r == "columnheader" || r == "rowheader") {
        return true;
    }
    let children = element_children(doc, cell);
    children.len() == 1 && tag_of(doc, children[0]) == "abbr"
}

// ── Cell classification ─────────────────────────────────────────────────────────────────

/// The scope a header declares: `col`, `row`, or `auto` for a th with no valid scope. `None` for a td.
fn scope(doc: &Document, cell: usize) -> Option<&'static str> {
    if tag_of(doc, cell) != "th" {
        return None;
    }
    Some(
        match attr(doc, cell, "scope")
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("col" | "colgroup") => "col",
            Some("row" | "rowgroup") => "row",
            _ => "auto",
        },
    )
}

fn is_column_header(doc: &Document, cell: usize) -> bool {
    matches!(scope(doc, cell), Some("col" | "auto"))
}

fn is_row_header(doc: &Document, cell: usize) -> bool {
    matches!(scope(doc, cell), Some("row" | "auto"))
}

/// A th, or a cell with a rowheader or columnheader role.
fn is_header(doc: &Document, cell: usize) -> bool {
    tag_of(doc, cell) == "th"
        || matches!(
            explicit_role(doc, cell).as_deref(),
            Some("rowheader" | "columnheader")
        )
}

/// A data cell: it has content (an element or text), and is a td or a cell/gridcell role.
fn is_data_cell(doc: &Document, cell: usize) -> bool {
    let has_content =
        !element_children(doc, cell).is_empty() || !text_of(doc, cell, None).is_empty();
    if !has_content {
        return false;
    }
    match explicit_role(doc, cell).as_deref() {
        Some(r) => matches!(r, "cell" | "gridcell"),
        None => tag_of(doc, cell) == "td",
    }
}

fn has_content(doc: &Document, cell: usize) -> bool {
    !text_of(doc, cell, None).is_empty()
}

fn has_label(doc: &Document, cell: usize) -> bool {
    attr_nonblank(doc, cell, "aria-label").is_some()
        || attr_nonblank(doc, cell, "aria-labelledby").is_some()
}

/// The header cells that apply to `cell`: the cells named in its `headers` attribute when any of
/// them exist, otherwise the header cells found above and to the left of it in the grid.
pub fn headers_of(doc: &Document, cell: usize, grid: &Grid) -> Vec<usize> {
    if let Some(raw) = attr(doc, cell, "headers") {
        let named: Vec<usize> = raw
            .split_ascii_whitespace()
            .filter_map(|id| doc.get_element_by_id(id))
            .collect();
        if !named.is_empty() {
            return named;
        }
    }
    let Some((x, y)) = grid.position(cell) else {
        return Vec::new();
    };
    let mut out = traverse_headers(doc, grid, cell, x, y, true);
    out.extend(traverse_headers(doc, grid, cell, x, y, false));
    out
}

/// Scan the rectangle a header applies to. For row headers that is the cell's row band to its
/// left; for column headers, its column band above it.
fn traverse_headers(
    doc: &Document,
    grid: &Grid,
    cell: usize,
    x: usize,
    y: usize,
    rows: bool,
) -> Vec<usize> {
    let (cspan, rspan) = grid.span(cell);
    let row_start = y + rspan - 1;
    let col_start = x + cspan - 1;
    let (row_end, col_end) = if rows { (y, 0) } else { (0, x) };
    let mut seen = Vec::new();
    for row in (row_end..=row_start).rev() {
        for col in (col_end..=col_start).rev() {
            if let Some(c) = grid.at(col, row) {
                seen.push(c);
            }
        }
    }
    seen.into_iter()
        .filter(|&c| {
            if rows {
                is_row_header(doc, c)
            } else {
                is_column_header(doc, c)
            }
        })
        .collect()
}

fn push_unique(list: &mut Vec<usize>, el: usize) {
    if !list.contains(&el) {
        list.push(el);
    }
}

// ── empty-table-header ───────────────────────────────────────────────────────────────────

/// The header cells of the page: a `th` with no role attribute, or a cell that says it is a row
/// or a column header.
fn header_cells(view: &View<'_>) -> Vec<usize> {
    view.visible_elements(|el| match attr(view.doc, el, "role") {
        Some(role) => {
            let role = role.trim();
            role == "rowheader" || role == "columnheader"
        }
        None => tag_of(view.doc, el) == "th",
    })
}

/// The text a screen reader reads inside the cell: the text of its subtree, and the alternative
/// text of the images in it (axe's `subtreeText`).
fn header_text(view: &View<'_>, cell: usize) -> String {
    let doc = view.doc;
    let mut out = view.visible_text(cell);
    if out.trim().is_empty() {
        for d in descendants(doc, cell) {
            if tag_of(doc, d) == "img" {
                if let Some(alt) = attr_nonblank(doc, d, "alt") {
                    out.push(' ');
                    out.push_str(&alt);
                }
            }
        }
    }
    collapse(&out)
}

/// `empty-table-header`: a table header must hold text a screen reader can read.
///
/// **Facts read:** the text of the cell and of the images in it. They are always in the
/// document, so the rule has no undecided case.
fn check_empty_table_header(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let headers = header_cells(&view);
    if headers.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = headers
        .into_iter()
        .filter(|&h| header_text(&view, h).trim().is_empty())
        .map(|h| {
            node(
                doc,
                h,
                "The table header cell has no text for a screen reader to read.",
            )
        })
        .collect();
    verdict(bad)
}

// ── scope-attr-valid ────────────────────────────────────────────────────────────────────

/// The `scope` values a header cell may carry.
const SCOPE_VALUES: &[&str] = &["row", "col", "rowgroup", "colgroup"];

/// `scope-attr-valid`: the `scope` attribute belongs on a `th`, and its value must be one of
/// `row`, `col`, `rowgroup` or `colgroup`.
///
/// **Facts read:** the tag of the cell and its `scope` attribute. They are always in the
/// document, so the rule has no undecided case.
fn check_scope_attr_valid(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let cells: Vec<usize> = view.visible_elements(|el| {
        has_attr(doc, el, "scope") && matches!(tag_of(doc, el).as_str(), "td" | "th")
    });
    if cells.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = cells
        .into_iter()
        .filter_map(|c| {
            let value = attr(doc, c, "scope").unwrap_or_default().to_lowercase();
            let value_ok = SCOPE_VALUES.contains(&value.as_str());
            let tag_ok = tag_of(doc, c) == "th";
            if value_ok && tag_ok {
                return None;
            }
            let why = if !tag_ok {
                "In HTML 5, the scope attribute may only be used on a table header element (<th>)."
            } else {
                "The value of the scope attribute may only be 'row', 'col', 'rowgroup' or 'colgroup'."
            };
            Some(node(doc, c, why))
        })
        .collect();
    verdict(bad)
}

// ── table-duplicate-name ────────────────────────────────────────────────────────────────

fn check_table_duplicate_name(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let tables = view.visible_elements(|el| tag_of(cx.doc, el) == "table");
    if tables.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = tables
        .into_iter()
        .filter(|&t| summary_repeats_caption(cx.doc, t))
        .map(|t| {
            node(
                cx.doc,
                t,
                "The summary attribute repeats the caption, so screen reader users hear the same text twice.",
            )
        })
        .collect();
    verdict(bad)
}

fn summary_repeats_caption(doc: &Document, table: usize) -> bool {
    let Some(caption) = element_children(doc, table)
        .into_iter()
        .find(|&c| tag_of(doc, c) == "caption")
    else {
        return false;
    };
    let caption_text = collapse(&text_of(doc, caption, None)).to_lowercase();
    let Some(summary) = attr(doc, table, "summary") else {
        return false;
    };
    let summary = collapse(&summary).to_lowercase();
    !caption_text.is_empty() && !summary.is_empty() && summary == caption_text
}

// ── table-fake-caption ──────────────────────────────────────────────────────────────────

fn check_table_fake_caption(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let tables: Vec<usize> = view
        .visible_elements(|el| tag_of(cx.doc, el) == "table" && is_data_table_by_axe(&view, el));
    if tables.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = tables
        .into_iter()
        .filter(|&t| caption_is_faked(cx.doc, t))
        .map(|t| {
            node(
                cx.doc,
                t,
                "The first row is one merged cell that acts as a caption; use a caption element instead.",
            )
        })
        .collect();
    verdict(bad)
}

/// True when the first row of a multi-row, multi-column table is a single cell spanning the width.
fn caption_is_faked(doc: &Document, table: usize) -> bool {
    let grid = build(doc, table);
    if table_rows(doc, table).len() <= 1 || grid.rows() <= 1 || grid.cols() <= 1 {
        return false;
    }
    let Some(first) = grid.cells.first() else {
        return false;
    };
    !(0..first.len().saturating_sub(1)).any(|i| first[i] != first[i + 1] && first[i + 1].is_some())
}

// ── td-has-header ───────────────────────────────────────────────────────────────────────

/// axe's large-table test: at least three rows, and the first three rows each have three columns.
///
/// axe's `data-table-large-matches` is `isDataTable(node)` **and** `tableArray[0..3]` each with three
/// or more cells, so the data-table question is axe's full `isDataTable` chain and not the port's
/// shorter prefix ([`is_data_table`], which wants a `th`, a `thead`, a `caption` or a `summary`).
/// The difference is a whole class of table: a headerless grid whose first row spans every column as
/// its caption. axe fails it (`td-has-header`, because the cells have no headers at all); with the
/// prefix it was `NotApplicable`, and the bench measured that miss — `td-has-header` violation in
/// axe-core against not-applicable here, on the `table-fake-caption` fixture, the one pair in 22 050.
fn is_large_data_table(view: &View<'_>, table: usize) -> bool {
    if !is_data_table_by_axe(view, table) {
        return false;
    }
    let grid = build(view.doc, table);
    grid.rows() >= 3 && grid.cells.iter().take(3).all(|row| row.len() >= 3)
}

fn check_td_has_header(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let tables: Vec<usize> = view
        .visible_elements(|el| tag_of(cx.doc, el) == "table")
        .into_iter()
        .filter(|&t| is_large_data_table(&view, t))
        .collect();
    if tables.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut bad = Vec::new();
    for table in tables {
        let grid = build(cx.doc, table);
        for cell in all_cells(cx.doc, table) {
            if !has_content(cx.doc, cell) || !is_data_cell(cx.doc, cell) || has_label(cx.doc, cell)
            {
                continue;
            }
            let headers = headers_of(cx.doc, cell, &grid);
            if !headers.iter().any(|&h| has_content(cx.doc, h)) {
                bad.push(node(
                    cx.doc,
                    cell,
                    "The data cell has no header cell with text associated with it.",
                ));
            }
        }
    }
    verdict(bad)
}

// ── td-headers-attr ─────────────────────────────────────────────────────────────────────

/// The role a cell plays for the headers check: its valid explicit role, else its implicit role.
fn cell_role(doc: &Document, cell: usize) -> String {
    if let Some(r) = explicit_role(doc, cell).filter(|r| is_valid_aria_role(r)) {
        return r;
    }
    if tag_of(doc, cell) == "th" {
        if scope(doc, cell) == Some("row") {
            "rowheader".to_string()
        } else {
            "columnheader".to_string()
        }
    } else {
        "cell".to_string()
    }
}

/// Violations and undecided cells for one table's `headers` attributes. Like axe, only the first
/// failing category is reported for a table.
fn headers_attr_problems(view: &View<'_>, table: usize) -> (Vec<AxeNode>, Vec<AxeNode>) {
    let doc = view.doc;
    let cells = all_cells(doc, table);
    let mut role_by_id: HashMap<String, String> = HashMap::new();
    for &cell in &cells {
        if let Some(id) = attr_nonblank(doc, cell, "id") {
            role_by_id.insert(id, cell_role(doc, cell));
        }
    }
    let mut self_ref = Vec::new();
    let mut not_in_table = Vec::new();
    let mut not_header = Vec::new();
    let mut empty = Vec::new();
    for &cell in &cells {
        if !has_attr(doc, cell, "headers") || view.hidden(cell) {
            continue;
        }
        let raw = attr(doc, cell, "headers").unwrap_or_default();
        let tokens: Vec<&str> = raw.split_ascii_whitespace().collect();
        if tokens.is_empty() {
            push_unique(&mut empty, cell);
            continue;
        }
        let id = attr_nonblank(doc, cell, "id");
        for token in tokens {
            if id.as_deref() == Some(token) {
                push_unique(&mut self_ref, cell);
            } else {
                match role_by_id.get(token) {
                    None => push_unique(&mut not_in_table, cell),
                    Some(r) if !matches!(r.as_str(), "columnheader" | "rowheader") => {
                        push_unique(&mut not_header, cell)
                    }
                    Some(_) => {}
                }
            }
        }
    }
    let to_nodes = |list: &[usize], why: &str| -> Vec<AxeNode> {
        list.iter().map(|&c| node(doc, c, why)).collect()
    };
    if !self_ref.is_empty() {
        (
            to_nodes(
                &self_ref,
                "The headers attribute refers to the cell itself.",
            ),
            Vec::new(),
        )
    } else if !not_in_table.is_empty() {
        (
            to_nodes(
                &not_in_table,
                "The headers attribute refers to an id that is not a cell in this table.",
            ),
            Vec::new(),
        )
    } else if !not_header.is_empty() {
        (
            to_nodes(
                &not_header,
                "The headers attribute refers to a cell that is not a header cell.",
            ),
            Vec::new(),
        )
    } else if !empty.is_empty() {
        (
            Vec::new(),
            to_nodes(&empty, "The headers attribute is empty."),
        )
    } else {
        (Vec::new(), Vec::new())
    }
}

fn check_td_headers_attr(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let tables: Vec<usize> = view.visible_elements(|el| {
        tag_of(cx.doc, el) == "table"
            && match explicit_role(cx.doc, el).filter(|r| is_valid_aria_role(r)) {
                None => true,
                Some(r) => matches!(r.as_str(), "table" | "grid" | "treegrid"),
            }
    });
    if tables.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut violations = Vec::new();
    let mut unknown = Vec::new();
    for table in tables {
        let (v, u) = headers_attr_problems(&view, table);
        violations.extend(v);
        unknown.extend(u);
    }
    if !violations.is_empty() {
        verdict(violations)
    } else {
        undecided(unknown)
    }
}

// ── th-has-data-cells ───────────────────────────────────────────────────────────────────

/// Header cells that no data cell refers to. axe reports these as undecided rather than failed.
fn orphan_headers(doc: &Document, table: usize) -> Vec<usize> {
    let cells = all_cells(doc, table);
    let grid = build(doc, table);
    let mut referenced: HashSet<String> = HashSet::new();
    for &c in &cells {
        for name in ["headers", "aria-labelledby"] {
            if let Some(v) = attr(doc, c, name) {
                referenced.extend(v.split_ascii_whitespace().map(str::to_string));
            }
        }
    }
    cells
        .iter()
        .copied()
        .filter(|&h| has_content(doc, h) && is_header(doc, h))
        .filter(|&h| {
            if attr_nonblank(doc, h, "id").is_some_and(|id| referenced.contains(&id)) {
                return false;
            }
            !header_has_data_cell(doc, &grid, h)
        })
        .collect()
}

fn header_has_data_cell(doc: &Document, grid: &Grid, header: usize) -> bool {
    let Some((x, y)) = grid.position(header) else {
        return false;
    };
    let serves = |c: usize, by_row: bool| {
        if by_row {
            !is_row_header(doc, c) && headers_of(doc, c, grid).contains(&header)
        } else {
            !is_column_header(doc, c) && headers_of(doc, c, grid).contains(&header)
        }
    };
    if is_column_header(doc, header) {
        let below = (y..grid.rows()).filter_map(|r| grid.at(x, r));
        if below.into_iter().any(|c| serves(c, false)) {
            return true;
        }
    }
    if is_row_header(doc, header) {
        let right = (x..grid.cols()).filter_map(|c| grid.at(c, y));
        return right.into_iter().any(|c| serves(c, true));
    }
    false
}

fn check_th_has_data_cells(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let tables = data_tables(&view);
    if tables.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad: Vec<AxeNode> = tables
        .into_iter()
        .flat_map(|t| orphan_headers(cx.doc, t))
        .map(|h| {
            node(
                cx.doc,
                h,
                "The header cell has no data cell that it applies to.",
            )
        })
        .collect();
    undecided(bad)
}
