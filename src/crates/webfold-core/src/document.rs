//! Webfold's document face: a compatibility wrapper over `superdocuments::document`.
//!
//! Bounded DOCX/DOCM/PPTX/XLSX/XLSM/XLSB/ODF/EPUB/RTF conversion is delegated to
//! Superdocuments. Webfold keeps the CSV compatibility parser/table renderer, the bounded
//! rendered-output cache, and legacy binary XLS support in this adapter.
//!
//! Cached conversions retain rendered Markdown under Webfold's byte and entry limits. Direct
//! `convert_streaming` calls continue to use Superdocuments' write-through paths for delegated
//! formats; `.xls` and CSV use Webfold adapters.

use std::io::{Cursor, Write};

mod cache;
mod table;
pub use cache::DocumentCache;
pub use superdocuments::document::{fingerprint_bytes, DocCoord, DocFormat, LiftedDoc};

fn markdown_table(rows: &[Vec<String>]) -> String {
    let mut out = Vec::new();
    table::write(rows, &mut out).expect("writing a table to Vec cannot fail");
    String::from_utf8(out).expect("table rendering preserves UTF-8")
}

fn csv_delimiter(data: &str) -> char {
    let mut counts = [0usize; 3];
    let mut quoted = false;
    let mut chars = data.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            if quoted && chars.peek() == Some(&'"') {
                chars.next();
            } else {
                quoted = !quoted;
            }
        } else if !quoted {
            if matches!(ch, '\r' | '\n') {
                break;
            }
            match ch {
                ',' => counts[0] += 1,
                ';' => counts[1] += 1,
                '\t' => counts[2] += 1,
                _ => {}
            }
        }
    }
    [',', ';', '\t'][counts
        .iter()
        .enumerate()
        .max_by_key(|(index, count)| (*count, usize::MAX - index))
        .map_or(0, |(index, _)| index)]
}

fn decode_csv(data: &[u8]) -> Result<String, String> {
    if data.starts_with(&[0xff, 0xfe]) || data.starts_with(&[0xfe, 0xff]) {
        let little = data[0] == 0xff;
        let payload = &data[2..];
        if payload.len() % 2 != 0 {
            return Err("odd UTF-16 CSV byte length".into());
        }
        let units: Vec<u16> = payload
            .chunks_exact(2)
            .map(|pair| {
                if little {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                }
            })
            .collect();
        String::from_utf16(&units).map_err(|e| e.to_string())
    } else {
        String::from_utf8(
            data.strip_prefix(&[0xef, 0xbb, 0xbf])
                .unwrap_or(data)
                .to_vec(),
        )
        .map_err(|e| e.to_string())
    }
}

fn csv_rows(data: &str, delimiter: char) -> Result<Vec<Vec<String>>, String> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = data.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ch if ch == delimiter && !quoted => row.push(std::mem::take(&mut cell)),
            '\r' | '\n' if !quoted => {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            _ => cell.push(ch),
        }
    }
    if quoted {
        return Err("unterminated CSV quote".into());
    }
    if !row.is_empty() || !cell.is_empty() || data.ends_with('"') {
        row.push(cell);
        rows.push(row);
    }
    Ok(rows)
}

/// Convert an in-memory document to Markdown. Unsupported extensions return an
/// error rather than silently interpreting binary Office bytes as text.
pub fn convert_bytes(extension: &str, data: &[u8]) -> Result<String, String> {
    if extension.eq_ignore_ascii_case("xls") {
        return xls(data);
    }
    if extension.eq_ignore_ascii_case("csv") {
        let decoded = decode_csv(data)?;
        return csv_rows(&decoded, csv_delimiter(&decoded)).map(|rows| markdown_table(&rows));
    }
    superdocuments::document::convert_bytes(extension, data)
}

/// Convert with a fresh bounded Webfold cache.
pub fn convert_cached<W: Write>(
    identity: u64,
    extension: &str,
    data: &[u8],
    out: &mut W,
) -> Result<(), String> {
    let mut cache = DocumentCache::new();
    cache.convert(identity, extension, data, out)
}

pub fn convert_path(path: &std::path::Path) -> Result<String, String> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .ok_or("missing document extension")?;
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    convert_bytes(extension, &data)
}

/// Write-through conversion: delegated formats use Superdocuments' writer API. CSV is parsed
/// into rows for Webfold's compatibility renderer, and XLS is converted locally, before writing.
/// The writer bounds output buffering; CSV decoding and row parsing still materialize input data.
pub fn convert_streaming<W: Write>(
    extension: &str,
    data: &[u8],
    out: &mut W,
) -> Result<(), String> {
    if extension.eq_ignore_ascii_case("xls") {
        let md = xls(data)?;
        return out.write_all(md.as_bytes()).map_err(|e| e.to_string());
    }
    if extension.eq_ignore_ascii_case("csv") {
        let decoded = decode_csv(data)?;
        let rows = csv_rows(&decoded, csv_delimiter(&decoded))?;
        return table::write(&rows, out);
    }
    superdocuments::document::convert_streaming(extension, data, out)
}

/// One XLS cell as text: dates and times as dates and times (sheetfold's `Display` prints the
/// serial number, so 2026-11-07 came out as 46333), booleans as TRUE/FALSE like the XLSX reader.
fn xls_cell(cell: &sheetfold::Data) -> String {
    use sheetfold::Data;
    match cell {
        Data::DateTime(value) if value.is_datetime() => {
            let (year, month, day, hour, minute, second, _) = value.to_ymd_hms_milli();
            if (hour, minute, second) == (0, 0, 0) {
                format!("{year:04}-{month:02}-{day:02}")
            } else {
                format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
            }
        }
        Data::DateTime(value) => {
            // A duration: whole hours may pass 24, so count seconds, not a clock face.
            let total = (value.as_f64() * 86_400.0).round() as i64;
            format!(
                "{:02}:{:02}:{:02}",
                total / 3600,
                total % 3600 / 60,
                total % 60
            )
        }
        Data::Bool(value) => if *value { "TRUE" } else { "FALSE" }.to_owned(),
        other => other.to_string(),
    }
}

/// Legacy binary XLS: one `## <sheet>` section with a Markdown table per worksheet.
fn xls(data: &[u8]) -> Result<String, String> {
    use sheetfold::Reader as _;
    let sheets = sheetfold::Xls::new(Cursor::new(data))
        .map_err(|e| e.to_string())?
        .worksheets();
    let mut out = String::new();
    for (name, range) in sheets {
        let rows: Vec<Vec<String>> = range
            .rows()
            .map(|row| row.iter().map(xls_cell).collect())
            .collect();
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&format!(
            "## {}\n\n{}",
            name.replace('\n', " "),
            markdown_table(&rows).trim_end()
        ));
    }
    Ok(out.trim_end().to_string())
}
