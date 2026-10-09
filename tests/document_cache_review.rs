use webfold::document::{convert_bytes, DocumentCache};

#[test]
fn reused_identity_checks_source_bytes() {
    let mut cache = DocumentCache::new();
    for input in [b"a,b\nx,1\n".as_slice(), b"c,d\ny,2\n".as_slice()] {
        let mut out = Vec::new();
        cache.convert(1, "csv", input, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            convert_bytes("csv", input).unwrap()
        );
    }
    assert_eq!(cache.hits(), 0);
    assert_eq!(cache.misses(), 2);
}

#[test]
fn reused_identity_checks_format_even_when_bytes_are_equal() {
    use std::io::{Cursor, Write};
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, xml) in [
        ("word/document.xml", "<w:document><w:p><w:r><w:t>Document</w:t></w:r></w:p></w:document>"),
        ("xl/worksheets/sheet1.xml", "<worksheet><sheetData><row><c r=\"A1\" t=\"inlineStr\"><is><t>Sheet</t></is></c></row></sheetData></worksheet>"),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(xml.as_bytes()).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let mut cache = DocumentCache::new();
    for extension in ["xlsx", "docx", "xlsm", "xlsx"] {
        let mut out = Vec::new();
        cache.convert(1, extension, &bytes, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            convert_bytes(extension, &bytes).unwrap()
        );
    }
}

#[test]
fn entry_and_payload_limits_are_enforced_without_losing_output() {
    let mut cache = DocumentCache::with_limits(2, 1024);
    for id in 0..8 {
        let mut out = Vec::new();
        cache.convert(id, "csv", b"a,b\nx,y\n", &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            convert_bytes("csv", b"a,b\nx,y\n").unwrap()
        );
        assert!(cache.retained_entries() <= 2);
        assert!(cache.retained_payload_bytes() <= 1024);
    }
    cache.clear();
    assert_eq!(cache.retained_entries(), 0);
    assert_eq!(cache.retained_payload_bytes(), 0);
    for (entries, bytes) in [(0, 1024), (2, 0), (2, 1)] {
        let mut cache = DocumentCache::with_limits(entries, bytes);
        for _ in 0..2 {
            cache
                .convert(1, "csv", b"a,b\nx,y\n", &mut Vec::new())
                .unwrap();
        }
        assert_eq!(cache.retained_entries(), 0);
        assert_eq!(cache.hits(), 0);
        assert_eq!(cache.misses(), 2);
    }
}

#[test]
fn changed_bytes_in_rendered_formats_cannot_hit() {
    let mut cache = DocumentCache::new();
    for bytes in [b"{\\rtf1 first}".as_slice(), b"{\\rtf1 second}".as_slice()] {
        let mut out = Vec::new();
        cache.convert(1, "rtf", bytes, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            convert_bytes("rtf", bytes).unwrap()
        );
    }
    assert_eq!(cache.hits(), 0);
}
