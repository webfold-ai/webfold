//! The table grid: cells placed on a (column, row) lattice with colspan and rowspan, as the HTML
//! table model lays them out. Rows come from the table's own tr children and from its thead,
//! tbody and tfoot sections, in the order the table model uses (head, body, foot).

use super::util::{attr, element_children, leading_int, tag_of};
use crate::dom::Document;
use std::collections::HashMap;

/// Largest colspan or rowspan the grid honours; a larger value is clamped.
pub const MAX_SPAN: usize = 1000;

/// A table laid out as a lattice of cell references.
pub struct Grid {
    /// `cells[row][col]`: the cell element that covers that slot. Padded to a rectangle.
    pub cells: Vec<Vec<Option<usize>>>,
    /// The slot where each cell starts.
    origin: HashMap<usize, (usize, usize)>,
    /// `(colspan, rowspan)` of each cell, with rowspan 0 resolved to the rows left in the table.
    spans: HashMap<usize, (usize, usize)>,
}

/// The `tr` elements of a table, in table-model order.
pub fn table_rows(doc: &Document, table: usize) -> Vec<usize> {
    let (mut head, mut body, mut foot) = (Vec::new(), Vec::new(), Vec::new());
    for child in element_children(doc, table) {
        match tag_of(doc, child).as_str() {
            "tr" => body.push(child),
            "thead" => head.extend(rows_of_section(doc, child)),
            "tbody" => body.extend(rows_of_section(doc, child)),
            "tfoot" => foot.extend(rows_of_section(doc, child)),
            _ => {}
        }
    }
    head.into_iter().chain(body).chain(foot).collect()
}

fn rows_of_section(doc: &Document, section: usize) -> Vec<usize> {
    element_children(doc, section)
        .into_iter()
        .filter(|&r| tag_of(doc, r) == "tr")
        .collect()
}

/// The td and th children of a row, in order.
pub fn cells_of_row(doc: &Document, row: usize) -> Vec<usize> {
    element_children(doc, row)
        .into_iter()
        .filter(|&c| matches!(tag_of(doc, c).as_str(), "td" | "th"))
        .collect()
}

/// Every cell of the table, row by row.
pub fn all_cells(doc: &Document, table: usize) -> Vec<usize> {
    table_rows(doc, table)
        .into_iter()
        .flat_map(|r| cells_of_row(doc, r))
        .collect()
}

fn span_attr(doc: &Document, cell: usize, name: &str) -> Option<usize> {
    attr(doc, cell, name)
        .as_deref()
        .and_then(leading_int)
        .map(|n| n.clamp(0, MAX_SPAN as i64) as usize)
}

/// Lay the table out as the HTML table model does.
pub fn build(doc: &Document, table: usize) -> Grid {
    let rows = table_rows(doc, table);
    let row_count = rows.len();
    let mut cells: Vec<Vec<Option<usize>>> = Vec::new();
    let mut origin = HashMap::new();
    let mut spans = HashMap::new();

    for (r, &row) in rows.iter().enumerate() {
        if cells.len() <= r {
            cells.push(Vec::new());
        }
        let mut col = 0;
        for cell in cells_of_row(doc, row) {
            while cells[r].get(col).is_some_and(|s| s.is_some()) {
                col += 1;
            }
            let colspan = span_attr(doc, cell, "colspan").unwrap_or(1).max(1);
            let rowspan = match span_attr(doc, cell, "rowspan") {
                None => 1,
                Some(0) => row_count.saturating_sub(r).max(1),
                Some(n) => n,
            };
            origin.insert(cell, (col, r));
            spans.insert(cell, (colspan, rowspan));
            for dr in 0..rowspan {
                let rr = r + dr;
                while cells.len() <= rr {
                    cells.push(Vec::new());
                }
                for dc in 0..colspan {
                    let cc = col + dc;
                    let line = &mut cells[rr];
                    if line.len() <= cc {
                        line.resize(cc + 1, None);
                    }
                    line[cc] = Some(cell);
                }
            }
            col += colspan;
        }
    }

    let width = cells.iter().map(Vec::len).max().unwrap_or(0);
    for line in cells.iter_mut() {
        line.resize(width, None);
    }
    Grid {
        cells,
        origin,
        spans,
    }
}

impl Grid {
    /// Number of rows in the lattice.
    pub fn rows(&self) -> usize {
        self.cells.len()
    }

    /// Number of columns in the lattice.
    pub fn cols(&self) -> usize {
        self.cells.first().map_or(0, Vec::len)
    }

    /// The cell covering slot `(col, row)`.
    pub fn at(&self, col: usize, row: usize) -> Option<usize> {
        self.cells.get(row)?.get(col).copied().flatten()
    }

    /// The slot where `cell` starts.
    pub fn position(&self, cell: usize) -> Option<(usize, usize)> {
        self.origin.get(&cell).copied()
    }

    /// `(colspan, rowspan)` of `cell`; `(1, 1)` for a cell the grid does not know.
    pub fn span(&self, cell: usize) -> (usize, usize) {
        self.spans.get(&cell).copied().unwrap_or((1, 1))
    }
}
