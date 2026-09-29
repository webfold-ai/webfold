//! Webfold's document face: a compatibility wrapper over `superdocuments::document`.
//!
//! The bounded DOCX/DOCM/PPTX/XLSX/XLSM/XLSB/ODF/EPUB/RTF/CSV converter and the streaming
//! `DocumentCache` live in Superdocuments; this module re-exports them under the path Webfold
//! has always published. The one format kept here is legacy binary XLS, which Superdocuments
//! deliberately leaves out: it goes through the calamine-apeiron reader.
//!
//! `DocumentCache` / `convert_cached` are Superdocuments' own and do not cover XLS; call
//! `convert_bytes` / `convert_path` / `convert_streaming` for `.xls` input.

use calamine::Reader as _;
use std::io::{Cursor, Write};

pub use superdocuments::document::{
    convert_cached, fingerprint_bytes, DocCoord, DocFormat, DocumentCache, LiftedDoc,
};

/// Convert an in-memory document to Markdown. Unsupported extensions return an
/// error rather than silently interpreting binary Office bytes as text.
pub fn convert_bytes(extension: &str, data: &[u8]) -> Result<String, String> {
    if extension.eq_ignore_ascii_case("xls") {
        return xls(data);
    }
    superdocuments::document::convert_bytes(extension, data)
}

pub fn convert_path(path: &std::path::Path) -> Result<String, String> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .ok_or("missing document extension")?;
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    convert_bytes(extension, &data)
}

/// Write-through conversion: streaming formats write straight to `out` (see
/// `superdocuments::document::convert_streaming`); XLS is converted, then written once.
pub fn convert_streaming<W: Write>(
    extension: &str,
    data: &[u8],
    out: &mut W,
) -> Result<(), String> {
    if extension.eq_ignore_ascii_case("xls") {
        let md = xls(data)?;
        return out.write_all(md.as_bytes()).map_err(|e| e.to_string());
    }
    superdocuments::document::convert_streaming(extension, data, out)
}

/// Legacy binary XLS: one `## <sheet>` section with a Markdown table per worksheet.
fn xls(data: &[u8]) -> Result<String, String> {
    let sheets = calamine::Xls::new(Cursor::new(data))
        .map_err(|e| e.to_string())?
        .worksheets();
    let mut out = String::new();
    for (name, range) in sheets {
        let rows: Vec<Vec<String>> = range
            .rows()
            .map(|row| row.iter().map(ToString::to_string).collect())
            .collect();
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&format!(
            "## {}\n\n{}",
            name.replace('\n', " "),
            markdown_table(&rows)
        ));
    }
    Ok(out.trim_end().to_string())
}

fn markdown_table(rows: &[Vec<String>]) -> String {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    for (row_index, row) in rows.iter().enumerate() {
        out.push('|');
        for col in 0..width {
            out.push(' ');
            out.push_str(&row.get(col).map_or("", String::as_str).replace('|', "\\|"));
            out.push_str(" |");
        }
        out.push('\n');
        if row_index == 0 {
            out.push('|');
            for _ in 0..width {
                out.push_str(" --- |");
            }
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_xls_formats_delegate_to_superdocuments() {
        let csv = b"Name,Score\nAda,42\n";
        assert_eq!(
            convert_bytes("csv", csv).unwrap(),
            superdocuments::document::convert_bytes("csv", csv).unwrap()
        );
        let mut streamed = Vec::new();
        convert_streaming("CSV", csv, &mut streamed).unwrap();
        assert!(String::from_utf8(streamed)
            .unwrap()
            .contains("| Ada | 42 |"));
    }

    #[test]
    fn xls_is_handled_here_not_rejected() {
        // Not a valid XLS: the error must come from the calamine reader, not from
        // Superdocuments' "legacy XLS remains in the Webfold adapter" refusal.
        let err = convert_bytes("XLS", b"not an xls file").unwrap_err();
        assert!(!err.contains("compatibility adapter"), "{err}");
    }

    #[test]
    fn markdown_table_escapes_pipes_and_pads_rows() {
        let rows = vec![
            vec!["a".to_string(), "b|c".to_string()],
            vec!["1".to_string()],
        ];
        assert_eq!(
            markdown_table(&rows),
            "| a | b\\|c |\n| --- | --- |\n| 1 |  |\n"
        );
    }
}
