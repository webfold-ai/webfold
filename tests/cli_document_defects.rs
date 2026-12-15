//! Defects the Australian public-documents demo (Federal Register of Legislation and ABS files, run
//! through the prebuilt webfold 0.1.0 binary) exposed in the document CLI. Each test drives the real
//! binary on a small file and states what the output must be.
//!
//! `WEBFOLD_TEST_BIN=/path/to/older/webfold cargo test --test cli_document_defects` runs the same
//! tests against another binary: that is how the "before" numbers in the PR were taken.
//!
//! The OCR tests put stand-ins for `pdftoppm` and `tesseract` first on PATH, so they check what
//! webfold starts and what it prints, and need neither tool installed.

use std::io::Write as _;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn webfold() -> Command {
    match std::env::var_os("WEBFOLD_TEST_BIN") {
        Some(bin) => Command::new(bin),
        None => Command::new(env!("CARGO_BIN_EXE_webfold")),
    }
}

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

fn scratch(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("webfold-doc-defects-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(out: &[u8]) -> String {
    String::from_utf8_lossy(out).into_owned()
}

// ── PDFs built in memory ─────────────────────────────────────────────────────────────────────

/// One A4 page per entry: `(full-page image, text)`.
fn pdf(pages: &[(bool, Option<&str>)]) -> Vec<u8> {
    let mut objs: Vec<(u32, Vec<u8>)> = vec![
        (1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()),
        (
            3,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        ),
    ];
    let kids: Vec<String> = (0..pages.len())
        .map(|i| format!("{} 0 R", 10 + 2 * i))
        .collect();
    objs.push((
        2,
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} /MediaBox [0 0 595 842] >>",
            kids.join(" "),
            pages.len()
        )
        .into_bytes(),
    ));
    let mut image = b"<< /Type /XObject /Subtype /Image /Width 8 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 64 >>\nstream\n".to_vec();
    image.extend_from_slice(&[0x80; 64]);
    image.extend_from_slice(b"\nendstream");
    objs.push((4, image));
    for (i, (full_page_image, text)) in pages.iter().enumerate() {
        let mut content = String::new();
        if *full_page_image {
            content.push_str("q 595 0 0 842 0 0 cm /Im0 Do Q\n");
        }
        if let Some(t) = text {
            content.push_str(&format!("BT /F1 10 Tf 40 30 Td ({t}) Tj ET\n"));
        }
        objs.push((
            10 + 2 * i as u32,
            format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> /XObject << /Im0 4 0 R >> >> >>", 11 + 2 * i).into_bytes(),
        ));
        objs.push((
            11 + 2 * i as u32,
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            )
            .into_bytes(),
        ));
    }
    objs.sort_by_key(|(n, _)| *n);
    let max = objs.last().unwrap().0 as usize;
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = vec![0usize; max + 1];
    for (n, body) in &objs {
        offsets[*n as usize] = out.len();
        out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", max + 1).as_bytes());
    for off in &offsets[1..] {
        if *off == 0 {
            out.extend_from_slice(b"0000000000 65535 f \n");
        } else {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            max + 1
        )
        .as_bytes(),
    );
    out
}

/// A directory with `pdftoppm` and `tesseract` stand-ins; `calls` records every start.
struct Shims {
    dir: PathBuf,
}

impl Shims {
    fn new(tag: &str, page_count: u32) -> Self {
        let dir = scratch(tag);
        let write = |name: &str, body: String| {
            let path = dir.join(name);
            std::fs::File::create(&path)
                .unwrap()
                .write_all(body.as_bytes())
                .unwrap();
            // The stand-ins are shell scripts; only a Unix host needs the
            // executable bit. Windows compiles this test but does not run it
            // (the OCR stand-ins are /bin/sh scripts).
            #[cfg(unix)]
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let log = dir.join("calls.log");
        write(
            "pdftoppm",
            format!(
                "#!/bin/sh\necho \"pdftoppm\" >> '{log}'\nn=$2\nwhile [ $n -le $4 ] && [ $n -le {page_count} ]; do printf x > \"$9-$n.png\"; n=$((n+1)); done\n",
                log = log.display()
            ),
        );
        write(
            "tesseract",
            format!(
                "#!/bin/sh\nn=${{1##*-}}; n=${{n%.png}}\necho \"tesseract $n\" >> '{log}'\nprintf 'OCR TEXT page %s' \"$n\" > \"$2.txt\"\n",
                log = log.display()
            ),
        );
        Shims { dir }
    }

    fn run(&self, args: &[&str]) -> Output {
        let path = format!(
            "{}:{}",
            self.dir.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        webfold().args(args).env("PATH", path).output().unwrap()
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.dir.join("calls.log")).unwrap_or_default()
    }
}

// ── 1. `webfold pdf --no-ocr` stops OCR ──────────────────────────────────────────────────────

#[test]
fn no_ocr_flag_starts_neither_pdftoppm_nor_tesseract() {
    let shims = Shims::new("no-ocr", 1);
    let file = shims.dir.join("scan.pdf");
    std::fs::write(&file, pdf(&[(true, None)])).unwrap(); // an image page with no text at all
    let file = file.to_str().unwrap();
    // the flag after the file, and before it
    for args in [["pdf", file, "--no-ocr"], ["pdf", "--no-ocr", file]] {
        let out = shims.run(&args);
        assert!(
            out.status.success(),
            "`webfold {}` failed: {}",
            args.join(" "),
            text(&out.stderr)
        );
        assert_eq!(
            shims.calls(),
            "",
            "OCR started with --no-ocr ({}): {}",
            args.join(" "),
            text(&out.stderr)
        );
        assert!(
            text(&out.stderr).contains("OCR is off"),
            "no note about the unread page: {}",
            text(&out.stderr)
        );
    }
    // without the flag the same file does start OCR (so the stand-ins are on the path).
    // The OCR engine is the contract here: the page renderer may be in-process
    // (webfold's own PDF rendering) instead of the pdftoppm stand-in.
    let out = shims.run(&["pdf", file]);
    assert!(
        shims.calls().contains("tesseract"),
        "{}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    assert!(
        text(&out.stdout).contains("OCR TEXT page 1"),
        "{}",
        text(&out.stdout)
    );
}

#[test]
fn convert_accepts_no_ocr_for_pdf() {
    let shims = Shims::new("convert-no-ocr", 1);
    let file = shims.dir.join("scan.pdf");
    std::fs::write(&file, pdf(&[(true, None)])).unwrap();
    let out = shims.run(&["convert", file.to_str().unwrap(), "--no-ocr"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(shims.calls(), "");
}

// ── 2. a scanned page whose only text is a stamp is OCRed, page by page ──────────────────────

const STAMP: &str = "Federal Register of Legislative Instruments F2006B00784";

#[test]
fn stamp_only_scan_pages_are_read_by_ocr() {
    let shims = Shims::new("stamp", 3);
    let file = shims.dir.join("ordinance.pdf");
    std::fs::write(
        &file,
        pdf(&[
            (true, Some(STAMP)),
            (true, Some(STAMP)),
            (true, Some(STAMP)),
        ]),
    )
    .unwrap();
    let out = shims.run(&["pdf", file.to_str().unwrap()]);
    let md = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    for n in 1..=3 {
        assert!(
            md.contains(&format!("OCR TEXT page {n}")),
            "page {n} not OCRed: {md:?}"
        );
    }
    assert!(md.contains(STAMP), "the stamp is kept: {md:?}");
}

#[test]
fn mixed_document_ocrs_only_the_image_pages() {
    let shims = Shims::new("mixed", 3);
    let file = shims.dir.join("mixed.pdf");
    let body = "The Administrator may by notice in the Gazette declare a day a census day for the Territory and the schedule applies. ".repeat(4);
    std::fs::write(
        &file,
        pdf(&[
            (false, Some(&body)),
            (true, Some(STAMP)),
            (false, Some(&body)),
        ]),
    )
    .unwrap();
    let out = shims.run(&["pdf", file.to_str().unwrap()]);
    let md = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        md.contains("OCR TEXT page 2")
            && !md.contains("OCR TEXT page 1")
            && !md.contains("OCR TEXT page 3"),
        "{md:?}"
    );
    assert_eq!(
        md.matches("declare a day a census day").count(),
        8,
        "born-digital pages 1 and 3 keep their text: {md:?}"
    );
    let ocr_pages: Vec<&str> = shims
        .calls()
        .lines()
        .filter(|l| l.starts_with("tesseract"))
        .map(|_| "t")
        .collect();
    assert_eq!(
        ocr_pages.len(),
        1,
        "only page 2 was recognised:\n{}",
        shims.calls()
    );
}

#[test]
fn born_digital_pdf_never_starts_ocr() {
    let shims = Shims::new("born-digital", 1);
    let file = shims.dir.join("text.pdf");
    std::fs::write(
        &file,
        pdf(&[(false, Some("An ordinary born-digital page of text"))]),
    )
    .unwrap();
    let out = shims.run(&["pdf", file.to_str().unwrap()]);
    assert!(
        out.status.success() && text(&out.stdout).contains("ordinary born-digital page"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(shims.calls(), "");
}

// ── 3. legacy .doc ───────────────────────────────────────────────────────────────────────────

#[test]
fn convert_reads_a_word_97_binary_document() {
    let out = webfold()
        .arg("convert")
        .arg(data("word97-synthetic.doc"))
        .output()
        .unwrap();
    let md = text(&out.stdout);
    assert!(
        out.status.success(),
        "convert failed: {}",
        text(&out.stderr)
    );
    assert!(md.contains("Census Ordinance 1961."), "{md:.300}");
    // the table is rebuilt from the cell marks
    assert!(md.contains("| Householders | 210 |"), "{md:.400}");
}

#[test]
fn a_docx_saved_under_a_doc_name_is_read_by_content() {
    // 14 of the Register's 21 ".doc" downloads are OOXML packages (one of them is kept here, CC BY 4.0).
    let out = webfold()
        .arg("convert")
        .arg(data("au-register/census-regulations-1909-05-26.doc"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "convert failed: {}",
        text(&out.stderr)
    );
    assert!(
        text(&out.stdout).contains("Census"),
        "{:.300}",
        text(&out.stdout)
    );
}

#[test]
fn doc_errors_name_the_format_not_utf8() {
    let dir = scratch("doc-errors");
    let foreign = dir.join("notes.doc");
    std::fs::write(&foreign, b"\x00\x01\x02 not a word document \xff\xfe").unwrap();
    let out = webfold().arg("convert").arg(&foreign).output().unwrap();
    let err = text(&out.stderr);
    assert!(!out.status.success());
    assert!(err.contains(".doc") && !err.contains("UTF-8"), "{err}");
}

#[test]
fn a_word_binary_without_an_extension_is_read_by_its_content() {
    let dir = scratch("doc-sniff");
    let copy = dir.join("regulations");
    std::fs::copy(data("word97-synthetic.doc"), &copy).unwrap();
    let out = webfold().arg("convert").arg(&copy).output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("Census"));
}

// ── 4/5/6. DOCX, EPUB, XLSX output ───────────────────────────────────────────────────────────

#[test]
fn docx_picture_object_leaves_no_stray_line() {
    let out = webfold()
        .arg("convert")
        .arg(data("docx-picture-object.docx"))
        .output()
        .unwrap();
    let md = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(!md.contains("Embedded object"), "{md:?}");
    assert!(md.contains("Census and Statistics Act 1905"), "{md:?}");
}

#[test]
fn epub_empty_anchors_are_not_empty_links() {
    let out = webfold()
        .arg("convert")
        .arg(data("epub-empty-anchors.epub"))
        .output()
        .unwrap();
    let md = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(!md.contains("[]("), "{md:?}");
    assert!(
        md.contains("Census Ordinance 1980.") && md.contains("Notes to the Ordinance."),
        "{md:?}"
    );
}

#[test]
fn xlsx_cells_show_their_number_format() {
    let out = webfold()
        .arg("convert")
        .arg(data("xlsx-number-formats.xlsx"))
        .output()
        .unwrap();
    let md = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        md.contains("| Sep-2026 | 4.1 | 0.3 | 1,234,567.89 | 26% |"),
        "{md}"
    );
}

// ── 7. links in a saved HTML page ────────────────────────────────────────────────────────────

fn page(head: &str) -> String {
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>CPI</title>{head}</head><body><main><h1>CPI</h1>\
         <p>See <a href=\"/statistics/economy/cpi/aug-2026\">August</a> and <a href=\"methodology/2026\">the method</a> \
         and <a href=\"https://example.org/abs\">the source</a>.</p></main></body></html>"
    )
}

fn convert_html(tag: &str, html: &str, extra: &[&str]) -> String {
    let dir = scratch(tag);
    let file = dir.join("page.html");
    std::fs::write(&file, html).unwrap();
    // an absolute path: the page's base used to become file:///<dir>/page.html
    let out = webfold()
        .arg("convert")
        .arg(&file)
        .args(extra)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    text(&out.stdout)
}

#[test]
fn saved_page_links_resolve_against_its_canonical_url() {
    let md = convert_html(
        "canonical",
        &page(
            r#"<link rel="canonical" href="https://www.abs.gov.au/statistics/economy/cpi/latest-release" />"#,
        ),
        &[],
    );
    assert!(!md.contains("file://"), "{md}");
    assert!(
        md.contains("(https://www.abs.gov.au/statistics/economy/cpi/aug-2026)"),
        "{md}"
    );
    assert!(
        md.contains("(https://www.abs.gov.au/statistics/economy/cpi/methodology/2026)"),
        "{md}"
    );
    assert!(md.contains("(https://example.org/abs)"), "{md}");
}

#[test]
fn saved_page_og_url_is_used_when_there_is_no_canonical() {
    let md = convert_html(
        "og-url",
        &page(
            r#"<meta property="og:url" content="https://www.abs.gov.au/statistics/cpi/latest" />"#,
        ),
        &[],
    );
    assert!(
        md.contains("(https://www.abs.gov.au/statistics/economy/cpi/aug-2026)"),
        "{md}"
    );
}

#[test]
fn saved_page_base_element_wins_over_canonical() {
    let md = convert_html(
        "base-element",
        &page(
            r#"<base href="https://base.example/docs/"><link rel="canonical" href="https://www.abs.gov.au/x/y" />"#,
        ),
        &[],
    );
    assert!(
        md.contains("(https://base.example/statistics/economy/cpi/aug-2026)"),
        "{md}"
    );
    assert!(
        md.contains("(https://base.example/docs/methodology/2026)"),
        "{md}"
    );
}

#[test]
fn explicit_base_wins_over_everything() {
    let md = convert_html(
        "explicit-base",
        &page(r#"<link rel="canonical" href="https://www.abs.gov.au/x/y" />"#),
        &["--base", "https://mirror.example/a/b.html"],
    );
    assert!(
        md.contains("(https://mirror.example/statistics/economy/cpi/aug-2026)"),
        "{md}"
    );
}

#[test]
fn saved_page_without_any_base_keeps_links_as_written() {
    let md = convert_html("no-base", &page(""), &[]);
    assert!(!md.contains("file://"), "{md}");
    assert!(md.contains("(/statistics/economy/cpi/aug-2026)"), "{md}");
    assert!(md.contains("(https://example.org/abs)"), "{md}");
}
