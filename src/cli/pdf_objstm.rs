//! Bounded adapter for PDFs whose catalog and page-tree objects are stored in
//! Flate-compressed object streams. The pinned parser scans indirect objects
//! directly, so this adapter expands only `/Type /ObjStm` members before retrying it.

use std::collections::BTreeSet;
use std::io::{self, Read};

use superdocuments::pdf::parser::{Document, Object};

const MAX_OBJECT_STREAMS: usize = 128;
const MAX_OBJECTS: usize = 32_768;
const MAX_STREAM_BYTES: usize = 32 * 1024 * 1024;
const MAX_EXPANDED_BYTES: usize = 64 * 1024 * 1024;

/// Add ordinary indirect-object spellings for supported compressed objects.
/// The input limit is enforced by the caller and expanded stream data is bounded here.
pub(crate) fn expand_object_streams(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let document = Document::parse(bytes).map_err(invalid_pdf)?;
    let literal_ids = literal_object_ids(bytes)?;
    let mut seen_ids = literal_ids.clone();
    let mut output = bytes.to_vec();
    let mut expanded_total = 0usize;
    let mut stream_count = 0usize;
    let mut object_count = 0usize;

    for id in literal_ids.iter().copied() {
        let Some(Object::Stream(dict, raw)) = document.object(id) else {
            continue;
        };
        if !is_name(dict, "Type", "ObjStm") {
            continue;
        }
        stream_count = stream_count.checked_add(1).ok_or_else(limit_error)?;
        if stream_count > MAX_OBJECT_STREAMS {
            return Err(limit_error());
        }

        let decoded = decode_object_stream(dict, raw)?;
        expanded_total = expanded_total
            .checked_add(decoded.len())
            .filter(|total| *total <= MAX_EXPANDED_BYTES)
            .ok_or_else(limit_error)?;
        let count = dict_uint(dict, "N").ok_or_else(|| invalid_data("ObjStm has invalid /N"))?;
        let first =
            dict_uint(dict, "First").ok_or_else(|| invalid_data("ObjStm has invalid /First"))?;
        if count == 0 || count > MAX_OBJECTS || first > decoded.len() {
            return Err(invalid_data("ObjStm /N or /First is out of bounds"));
        }
        object_count = object_count
            .checked_add(count)
            .filter(|total| *total <= MAX_OBJECTS)
            .ok_or_else(limit_error)?;

        let pairs = parse_object_stream_header(&decoded[..first], count)?;
        let body = &decoded[first..];
        let mut previous = None;
        for (index, (object_id, offset)) in pairs.iter().copied().enumerate() {
            if object_id == 0 || !seen_ids.insert(object_id) {
                return Err(invalid_data(
                    "ObjStm contains duplicate or reserved object id",
                ));
            }
            let end = pairs.get(index + 1).map_or(body.len(), |pair| pair.1);
            if offset >= end || end > body.len() || previous.is_some_and(|p| offset <= p) {
                return Err(invalid_data("ObjStm member offset is out of bounds"));
            }
            previous = Some(offset);
            let member = trim_pdf_space(&body[offset..end]);
            if member.is_empty() {
                return Err(invalid_data("ObjStm member is empty"));
            }
            output.extend_from_slice(format!("\n{object_id} 0 obj\n").as_bytes());
            output.extend_from_slice(member);
            output.extend_from_slice(b"\nendobj\n");
            if output.len() > superdocuments::pdf::MAX_PDF_BYTES {
                return Err(limit_error());
            }
        }
    }

    if stream_count == 0 {
        return Ok(bytes.to_vec());
    }
    Ok(output)
}

fn decode_object_stream(
    dict: &superdocuments::pdf::parser::Dict,
    raw: &[u8],
) -> io::Result<Vec<u8>> {
    match dict.get(&"Filter".to_string()) {
        None => {
            if raw.len() > MAX_STREAM_BYTES {
                Err(limit_error())
            } else {
                Ok(raw.to_vec())
            }
        }
        Some(Object::Name(filter)) if filter == "FlateDecode" => {
            let decoder = flate2::read::ZlibDecoder::new(raw);
            let mut limited = decoder.take((MAX_STREAM_BYTES + 1) as u64);
            let mut decoded = Vec::new();
            limited.read_to_end(&mut decoded)?;
            if decoded.len() > MAX_STREAM_BYTES {
                return Err(limit_error());
            }
            Ok(decoded)
        }
        _ => Err(invalid_data("ObjStm uses an unsupported filter")),
    }
}

fn parse_object_stream_header(header: &[u8], count: usize) -> io::Result<Vec<(u32, usize)>> {
    let mut cursor = 0;
    let mut pairs = Vec::with_capacity(count);
    for _ in 0..count {
        let id = read_decimal(header, &mut cursor)
            .and_then(|value| u32::try_from(value).ok())
            .ok_or_else(|| invalid_data("ObjStm header has invalid object id"))?;
        let offset = read_decimal(header, &mut cursor)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| invalid_data("ObjStm header has invalid offset"))?;
        pairs.push((id, offset));
    }
    if header[cursor..].iter().any(|byte| !is_pdf_space(*byte)) {
        return Err(invalid_data("ObjStm header has trailing data"));
    }
    Ok(pairs)
}

fn read_decimal(bytes: &[u8], cursor: &mut usize) -> Option<u64> {
    while bytes.get(*cursor).is_some_and(|byte| is_pdf_space(*byte)) {
        *cursor += 1;
    }
    let start = *cursor;
    while bytes.get(*cursor).is_some_and(u8::is_ascii_digit) {
        *cursor += 1;
    }
    if start == *cursor {
        return None;
    }
    std::str::from_utf8(&bytes[start..*cursor])
        .ok()?
        .parse()
        .ok()
}

fn literal_object_ids(bytes: &[u8]) -> io::Result<BTreeSet<u32>> {
    let mut ids = BTreeSet::new();
    for (position, _) in bytes
        .windows(4)
        .enumerate()
        .filter(|(_, part)| *part == b" obj")
    {
        let Some((generation, before_generation)) = read_back_uint(bytes, position) else {
            continue;
        };
        let Some((id, _)) = read_back_uint(bytes, before_generation) else {
            continue;
        };
        if generation > u16::MAX as u32 {
            continue;
        }
        ids.insert(id);
        if ids.len() > MAX_OBJECTS {
            return Err(limit_error());
        }
    }
    Ok(ids)
}

fn read_back_uint(bytes: &[u8], end: usize) -> Option<(u32, usize)> {
    let mut cursor = end;
    while cursor > 0 && is_pdf_space(bytes[cursor - 1]) {
        cursor -= 1;
    }
    let token_end = cursor;
    while cursor > 0 && bytes[cursor - 1].is_ascii_digit() {
        cursor -= 1;
    }
    if cursor == token_end {
        return None;
    }
    let value = std::str::from_utf8(&bytes[cursor..token_end])
        .ok()?
        .parse()
        .ok()?;
    Some((value, cursor))
}

fn dict_uint(dict: &superdocuments::pdf::parser::Dict, key: &str) -> Option<usize> {
    match dict.get(&key.to_string()) {
        Some(Object::Int(value)) => usize::try_from(*value).ok(),
        _ => None,
    }
}

fn is_name(dict: &superdocuments::pdf::parser::Dict, key: &str, expected: &str) -> bool {
    matches!(dict.get(&key.to_string()), Some(Object::Name(value)) if value == expected)
}

fn trim_pdf_space(mut bytes: &[u8]) -> &[u8] {
    while bytes.first().is_some_and(|byte| is_pdf_space(*byte)) {
        bytes = &bytes[1..];
    }
    while bytes.last().is_some_and(|byte| is_pdf_space(*byte)) {
        bytes = &bytes[..bytes.len() - 1];
    }
    bytes
}

fn is_pdf_space(byte: u8) -> bool {
    matches!(byte, 0 | 9 | 10 | 12 | 13 | 32)
}

fn invalid_pdf(error: superdocuments::pdf::parser::PdfError) -> io::Error {
    match error {
        superdocuments::pdf::parser::PdfError::Parse(message) => invalid_data(message),
    }
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn limit_error() -> io::Error {
    invalid_data("PDF object-stream limits exceeded")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bounded_object_stream_header_and_rejects_bad_offsets() {
        assert_eq!(
            parse_object_stream_header(b"2 0 3 12 \n", 2).unwrap(),
            [(2, 0), (3, 12)]
        );
        assert!(parse_object_stream_header(b"2 0 3 nope", 2).is_err());
        assert!(parse_object_stream_header(b"2 0 trailing", 1).is_err());
    }

    #[test]
    fn unsupported_filters_fail_closed() {
        let mut dict = superdocuments::pdf::parser::Dict::default();
        dict.put("Filter".to_string(), Object::Name("LZWDecode".to_string()));
        assert!(decode_object_stream(&dict, b"data").is_err());
    }

    #[test]
    fn rejects_unfiltered_and_inflated_object_streams_above_byte_limit() {
        let dict = superdocuments::pdf::parser::Dict::default();
        let oversized = vec![b' '; MAX_STREAM_BYTES + 1];
        assert!(decode_object_stream(&dict, &oversized).is_err());

        let mut flate_dict = superdocuments::pdf::parser::Dict::default();
        flate_dict.put(
            "Filter".to_string(),
            Object::Name("FlateDecode".to_string()),
        );
        let mut compressed = Vec::new();
        {
            use std::io::Write;
            let mut encoder =
                flate2::write::ZlibEncoder::new(&mut compressed, flate2::Compression::fast());
            encoder.write_all(&oversized).unwrap();
            encoder.finish().unwrap();
        }
        assert!(decode_object_stream(&flate_dict, &compressed).is_err());
    }

    #[test]
    fn expands_the_cli_fixture_catalog_and_rejects_inconsistent_member_count() {
        let fixture = include_bytes!("../../examples/fixtures/cli-examples/doc.pdf");
        let expanded = expand_object_streams(fixture).unwrap();
        let document = Document::parse(&expanded).unwrap();
        assert_ne!(document.root(), 0);
        assert!(document.markdown().contains("The Streaming Law"));

        let mut malformed = fixture.to_vec();
        let marker = b"/N 17";
        let position = malformed
            .windows(marker.len())
            .position(|window| window == marker)
            .expect("fixture object stream count");
        malformed[position + marker.len() - 2..position + marker.len()].copy_from_slice(b"99");
        assert!(expand_object_streams(&malformed).is_err());
    }

    fn unfiltered_objstm(stream_id: u32, members: &[(u32, &str)]) -> String {
        let mut body = String::new();
        let mut pairs = Vec::new();
        for (id, object) in members {
            pairs.push((*id, body.len()));
            body.push_str(object);
            body.push('\n');
        }
        let header = pairs
            .iter()
            .map(|(id, offset)| format!("{id} {offset} "))
            .collect::<String>();
        let first = header.len();
        let stream = format!("{header}{body}");
        format!(
            "{stream_id} 0 obj\n<< /Type /ObjStm /N {} /First {first} /Length {} >>\nstream\n{stream}endstream\nendobj\n",
            pairs.len(),
            stream.len()
        )
    }

    #[test]
    fn expands_valid_unfiltered_members() {
        let pdf = format!(
            "%PDF-1.5\n{}",
            unfiltered_objstm(
                20,
                &[
                    (2, "<< /Type /Catalog >>"),
                    (3, "<< /Type /Pages /Kids [] /Count 0 >>"),
                ]
            )
        );
        let expanded = expand_object_streams(pdf.as_bytes()).unwrap();
        let document = Document::parse(&expanded).unwrap();
        assert_eq!(document.root(), 2);
    }

    #[test]
    fn rejects_duplicate_compressed_ids_within_and_across_streams() {
        let duplicate_within = format!(
            "%PDF-1.5\n{}",
            unfiltered_objstm(
                20,
                &[(2, "<< /Type /Catalog >>"), (2, "<< /Type /Catalog >>"),]
            )
        );
        assert!(expand_object_streams(duplicate_within.as_bytes()).is_err());

        let duplicate_across = format!(
            "%PDF-1.5\n{}{}",
            unfiltered_objstm(20, &[(2, "<< /Type /Catalog >>")]),
            unfiltered_objstm(21, &[(2, "<< /Type /Catalog >>")]),
        );
        assert!(expand_object_streams(duplicate_across.as_bytes()).is_err());
    }
}
