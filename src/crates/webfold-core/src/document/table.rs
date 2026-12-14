//! Shared bounded-padding Markdown table rendering for direct and cached rows.
use std::io::Write;

pub(super) struct Plan {
    width: usize,
    rectangular: bool,
}

impl Plan {
    pub(super) fn new(widths: impl Iterator<Item = usize>) -> Self {
        let (mut width, mut cells, mut rows) = (0usize, 0usize, 0usize);
        for count in widths {
            width = width.max(count);
            cells = cells.saturating_add(count);
            rows = rows.saturating_add(1);
        }
        let budget = cells.saturating_mul(2).saturating_add(width);
        let rectangular = rows
            .checked_add(1)
            .and_then(|count| count.checked_mul(width))
            .is_some_and(|slots| slots <= budget);
        Self { width, rectangular }
    }

    pub(super) fn row<'a, W: Write>(
        &self,
        cells: impl Iterator<Item = &'a str>,
        first: bool,
        line: &mut String,
        out: &mut W,
    ) -> Result<(), String> {
        if self.width == 0 {
            return Ok(());
        }
        line.clear();
        line.push('|');
        let mut count = 0;
        for cell in cells {
            line.push(' ');
            let mut chars = cell.chars().peekable();
            while let Some(ch) = chars.next() {
                match ch {
                    '|' => line.push_str("\\|"),
                    '\r' | '\n' => {
                        if ch == '\r' && chars.peek() == Some(&'\n') {
                            chars.next();
                        }
                        line.push_str("<br>");
                    }
                    _ => line.push(ch),
                }
            }
            line.push_str(" |");
            count += 1;
        }
        if self.rectangular {
            for _ in count..self.width {
                line.push_str("  |");
            }
        }
        line.push('\n');
        out.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
        if first && self.rectangular {
            line.clear();
            line.push('|');
            for _ in 0..self.width {
                line.push_str(" --- |");
            }
            line.push('\n');
            out.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

pub(super) fn write<W: Write>(rows: &[Vec<String>], out: &mut W) -> Result<(), String> {
    let plan = Plan::new(rows.iter().map(Vec::len));
    let mut line = String::new();
    for (index, row) in rows.iter().enumerate() {
        plan.row(row.iter().map(String::as_str), index == 0, &mut line, out)?;
    }
    Ok(())
}
