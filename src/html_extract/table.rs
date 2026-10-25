//! Table state for the existing byte scanner. Spans are not expanded.
//! Nested grids become cell text; excessive padding uses unpadded row lines.

use super::{heading_level, Walk};
use std::borrow::Cow;

/// A cell is a byte range of its table's `arena`, not a `String` of its own: a 90,000-row table
/// otherwise allocates once per cell. Only the open cell ever grows, and it always ends at the
/// arena's tail, so appending a further part to it stays contiguous.
#[derive(Clone, Copy)]
struct Cell {
    start: usize,
    end: usize,
    header: bool,
}

struct Context {
    prefix: String,
    pre_depth: i32,
    list_depth: usize,
    blockquote_depth: usize,
    ordered: Vec<bool>,
    emph: Vec<u8>,
    href_stack: Vec<String>,
}

impl Context {
    fn take(w: &mut Walk) -> Self {
        Self {
            prefix: std::mem::take(&mut w.prefix),
            pre_depth: std::mem::replace(&mut w.pre_depth, 0),
            list_depth: std::mem::replace(&mut w.list_depth, 0),
            blockquote_depth: w.blockquote_depth,
            ordered: std::mem::take(&mut w.ordered),
            emph: std::mem::take(&mut w.emph),
            href_stack: std::mem::take(&mut w.href_stack),
        }
    }

    fn restore(self, w: &mut Walk) {
        w.prefix = self.prefix;
        w.pre_depth = self.pre_depth;
        w.list_depth = self.list_depth;
        w.blockquote_depth = self.blockquote_depth;
        w.ordered = self.ordered;
        w.emph = self.emph;
        w.href_stack = self.href_stack;
    }
}

pub(super) struct Table {
    arena: String,
    rows: Vec<Vec<Cell>>,
    row: Vec<Cell>,
    cell: Option<Cell>,
    loose: String,
    links: Vec<String>,
    code_depth: usize,
    context: Context,
}

fn append_part(target: &mut String, part: &str) {
    if !part.is_empty() {
        if !target.is_empty() {
            target.push_str("<br>");
        }
        target.push_str(part);
    }
}

/// Add `part` to the open cell (`<br>` between parts), at the arena's tail.
fn append_cell(arena: &mut String, cell: &mut Cell, part: &str) {
    if !part.is_empty() {
        debug_assert_eq!(cell.end, arena.len());
        if cell.end > cell.start {
            arena.push_str("<br>");
        }
        arena.push_str(part);
        cell.end = arena.len();
    }
}

fn write_row<'a>(output: &mut String, cells: impl Iterator<Item = &'a str>) {
    if !output.is_empty() {
        output.push('\n');
    }
    output.push_str("| ");
    for (i, cell) in cells.enumerate() {
        if i > 0 {
            output.push_str(" | ");
        }
        output.push_str(cell);
    }
    output.push_str(" |");
}

impl Table {
    fn md(&self, cell: &Cell) -> &str {
        &self.arena[cell.start..cell.end]
    }

    fn flatten(&self) -> String {
        let mut output = self.loose.clone();
        for row in &self.rows {
            let text = row
                .iter()
                .map(|cell| self.md(cell))
                .collect::<Vec<_>>()
                .join(" / ");
            append_part(&mut output, &text);
        }
        output
    }

    fn markdown(&self) -> String {
        let width = self.rows.iter().map(Vec::len).max().unwrap_or(0);
        if width == 0 {
            return self.loose.clone();
        }
        let header = self.rows[0].iter().all(|cell| cell.header);
        let source_cells = self
            .rows
            .iter()
            .fold(0usize, |count, row| count.saturating_add(row.len()));
        // Include a possible blank header and the separator in the expansion
        // budget. The extra width permits one separator for a rectangular grid.
        let budget = source_cells.saturating_mul(2).saturating_add(width);
        let grid_slots = self
            .rows
            .len()
            .checked_add(usize::from(!header) + 1)
            .and_then(|rows| rows.checked_mul(width));
        let rectangular = grid_slots.is_some_and(|slots| slots <= budget);
        let mut output = String::new();
        if rectangular {
            if header {
                write_row(
                    &mut output,
                    (0..width).map(|i| self.rows[0].get(i).map_or("", |cell| self.md(cell))),
                );
            } else {
                write_row(&mut output, (0..width).map(|_| ""));
            }
            write_row(&mut output, (0..width).map(|_| "---"));
            for row in self.rows.iter().skip(usize::from(header)) {
                write_row(
                    &mut output,
                    (0..width).map(|i| row.get(i).map_or("", |cell| self.md(cell))),
                );
            }
        } else {
            // Preserve source cells, order and markup without padded allocation.
            // These lines are deliberately not presented as a rectangular grid.
            for row in &self.rows {
                write_row(&mut output, row.iter().map(|cell| self.md(cell)));
            }
        }
        if !self.loose.is_empty() {
            output.insert_str(0, &format!("{}\n\n", self.loose));
        }
        output
    }
}

fn cell_boundary(tag: &[u8]) -> bool {
    heading_level(tag).is_some()
        || matches!(
            tag,
            b"p" | b"div"
                | b"section"
                | b"article"
                | b"main"
                | b"dd"
                | b"dt"
                | b"figcaption"
                | b"caption"
                | b"blockquote"
                | b"ul"
                | b"ol"
                | b"li"
                | b"hr"
        )
}

impl Walk {
    pub(super) fn table_flush(&mut self) -> bool {
        let Some(table) = self.tables.last_mut() else {
            return false;
        };
        let trimmed = self.cur.trim();
        // most cells hold no newline; only allocate when one has to be rewritten
        let part: Cow<'_, str> = if trimmed.contains('\n') {
            Cow::Owned(trimmed.replace('\n', "<br>"))
        } else {
            Cow::Borrowed(trimmed)
        };
        if let Some(cell) = table.cell.as_mut() {
            append_cell(&mut table.arena, cell, &part);
        } else {
            append_part(&mut table.loose, &part);
        }
        table.links.append(&mut self.cur_links);
        self.cur.clear();
        self.sp = true;
        true
    }

    pub(super) fn table_text(&mut self, text: &str, verbatim: bool) -> bool {
        let Some(table) = self.tables.last() else {
            return false;
        };
        let code = table.code_depth > 0 || self.pre_depth > 0;
        for c in text.chars() {
            if verbatim && matches!(c, '\n' | '\r') {
                self.cur.push_str("<br>");
            } else if !verbatim && c.is_whitespace() {
                if !self.sp {
                    self.cur.push(' ');
                    self.sp = true;
                }
            } else {
                if c == '|' || (c == '\\' && !code) {
                    self.cur.push('\\');
                }
                self.cur.push(c);
                self.sp = false;
            }
        }
        true
    }

    pub(super) fn table_atom<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.tables.is_empty() {
            Cow::Borrowed(text)
        } else {
            Cow::Owned(text.replace('\\', "\\\\").replace('|', "\\|"))
        }
    }

    fn finish_table_cell(&mut self) {
        if self.tables.last().is_none_or(|table| table.cell.is_none()) {
            self.flush();
            return;
        }
        // Repair unclosed inline markup locally so it cannot spill into the
        // next cell or the surrounding document.
        while let Some(href) = self.href_stack.pop() {
            self.cur.push_str(&format!("]({})", self.table_atom(&href)));
            if !href.is_empty() {
                self.cur_links.push(href);
            }
        }
        while let Some(mark) = self.emph.pop() {
            self.cur.push_str(if mark == 2 { "**" } else { "*" });
        }
        let table = self.tables.last_mut().unwrap();
        if self.pre_depth > 0 {
            self.cur.push('`');
        }
        for _ in 0..table.code_depth {
            self.cur.push('`');
        }
        table.code_depth = 0;
        self.pre_depth = 0;
        self.flush();
        let table = self.tables.last_mut().unwrap();
        if let Some(cell) = table.cell.take() {
            table.row.push(cell);
        }
        self.prefix.clear();
        self.ordered.clear();
        self.list_depth = 0;
    }

    fn finish_table_row(&mut self) {
        self.finish_table_cell();
        let table = self.tables.last_mut().unwrap();
        if !table.row.is_empty() {
            table.rows.push(std::mem::take(&mut table.row));
        }
    }

    fn start_table_cell(&mut self, header: bool) {
        self.finish_table_cell();
        self.ordered.clear();
        self.list_depth = 0;
        let table = self.tables.last_mut().unwrap();
        let at = table.arena.len();
        table.cell = Some(Cell {
            start: at,
            end: at,
            header,
        });
    }

    pub(super) fn table_hidden(&mut self, tag: &[u8]) {
        if !self.tables.is_empty() {
            if matches!(tag, b"td" | b"th") {
                self.start_table_cell(tag == b"th");
                self.finish_table_cell();
            } else if tag == b"tr" {
                self.finish_table_row();
            }
        }
    }

    pub(super) fn table_open(&mut self, tag: &[u8], self_close: bool) -> bool {
        if tag == b"table" {
            self.flush();
            let context = Context::take(self);
            self.tables.push(Table {
                arena: String::new(),
                rows: Vec::new(),
                row: Vec::new(),
                cell: None,
                loose: String::new(),
                links: Vec::new(),
                code_depth: 0,
                context,
            });
            if self_close {
                self.finish_table();
            }
            return true;
        }
        if self.tables.is_empty() {
            return false;
        }
        match tag {
            b"tr" => self.finish_table_row(),
            b"td" | b"th" => {
                self.start_table_cell(tag == b"th");
                if self_close {
                    self.finish_table_cell();
                }
            }
            b"thead" | b"tbody" | b"tfoot" => self.finish_table_row(),
            b"br" => self.flush(),
            b"pre" => {
                self.flush();
                self.pre_depth += 1;
                self.cur.push('`');
            }
            b"code" if self.pre_depth == 0 => {
                self.tables.last_mut().unwrap().code_depth += 1;
                return false;
            }
            b"ul" | b"ol" => {
                self.flush();
                self.ordered.push(tag == b"ol");
                self.list_depth += 1;
            }
            _ if cell_boundary(tag) => {
                self.flush();
                if let Some(level) = heading_level(tag) {
                    self.cur
                        .push_str(&format!("{} ", "#".repeat(level as usize)));
                } else if tag == b"li" {
                    self.cur
                        .push_str(if *self.ordered.last().unwrap_or(&false) {
                            "1. "
                        } else {
                            "- "
                        });
                } else if tag == b"hr" {
                    self.cur.push_str("---");
                    self.flush();
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn table_close(&mut self, tag: &[u8]) -> bool {
        if self.tables.is_empty() {
            return false;
        }
        match tag {
            b"table" => self.finish_table(),
            b"tr" | b"thead" | b"tbody" | b"tfoot" => self.finish_table_row(),
            b"td" | b"th" => self.finish_table_cell(),
            b"ul" | b"ol" => {
                self.flush();
                self.ordered.pop();
                self.list_depth = self.list_depth.saturating_sub(1);
            }
            b"pre" => {
                if self.pre_depth > 0 {
                    self.cur.push('`');
                    self.pre_depth -= 1;
                }
                self.flush();
            }
            b"code" if self.pre_depth == 0 => {
                let table = self.tables.last_mut().unwrap();
                if table.code_depth == 0 {
                    return true;
                }
                table.code_depth -= 1;
                return false;
            }
            _ if cell_boundary(tag) => self.flush(),
            _ => return false,
        }
        true
    }

    pub(super) fn finish_table(&mut self) {
        self.finish_table_row();
        let table = self.tables.pop().unwrap();
        let nested = !self.tables.is_empty();
        let markdown = if nested {
            table.flatten()
        } else {
            table.markdown()
        };
        table.context.restore(self);
        let prefix = std::mem::take(&mut self.prefix);
        self.cur = markdown;
        self.cur_links = table.links;
        self.flush();
        self.prefix = prefix;
    }
}
