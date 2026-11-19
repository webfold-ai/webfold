//! The Office and CSV readers as the `webfold` binary reaches them: through
//! `webfold::document::convert_bytes`, on files written by real producers
//! (python-docx, python-pptx, openpyxl, LibreOffice). Fixtures: `tests/fixtures/office/`.
#![cfg(feature = "native")]

use std::fs;

fn convert(name: &str) -> String {
    let ext = name.rsplit('.').next().expect("extension");
    let data = fs::read(format!("tests/fixtures/office/{name}")).expect("fixture");
    webfold::document::convert_bytes(ext, &data).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn xlsx_has_workbook_names_in_tab_order_real_dates_and_booleans() {
    for name in ["basic.xlsx", "lo.xlsx"] {
        let md = convert(name);
        assert!(
            md.find("## Costs").unwrap() < md.find("## Revenue").unwrap(),
            "{name}: {md}"
        );
        assert!(
            md.contains("| A & B | 2026-11-07 | 1234.5 | TRUE |"),
            "{name}: {md}"
        );
        // The fixtures' number format is `yyyy-mm-dd h:mm:ss`: superdocuments now shows a cell the way its format shows it
        // (Excel prints 3:04:05, not 03:04:05); its CHANGELOG, "cells show what their number format shows".
        assert!(
            md.contains("| C<D | 2026-01-02 3:04:05 | 0.25 | FALSE |"),
            "{name}: {md}"
        );
    }
}

#[test]
fn legacy_xls_agrees_with_xlsx_on_the_same_workbook() {
    let md = convert("basic.xls");
    assert!(md.contains("## Costs") && md.contains("## Revenue"), "{md}");
    assert!(
        md.contains("| A & B | 2026-11-07 | 1234.5 | TRUE |"),
        "{md}"
    );
    assert!(
        md.contains("| C<D | 2026-01-02 03:04:05 | 0.25 | FALSE |"),
        "{md}"
    );
    assert!(
        !md.contains("\n\n\n"),
        "no run of blank lines between sheets: {md}"
    );
}

#[test]
fn csv_keeps_quoted_newlines_pipes_and_ampersands() {
    let md = convert("mixed.csv");
    assert_eq!(
        md,
        "| name | qty | note |\n| --- | --- | --- |\n| Tom & Jerry | 3 | line1<br>line2 |\n| plain | 4.5 | pipe \\| here |\n"
    );
}

#[test]
fn docx_and_pptx_use_the_structure_readers() {
    let docx = convert("basic.docx");
    // superdocuments now writes DOCX in the Pandoc layout: the title is a YAML metadata block, not a level-1
    // heading (its CHANGELOG, `convert_bytes`). The document is still the same content in the same order.
    assert!(
        docx.starts_with("---\ntitle: \"Quarterly Report\"\n---\n\n# Overview"),
        "{docx}"
    );
    assert!(
        docx.contains("- First bullet") && docx.contains("1. Step one"),
        "{docx}"
    );
    assert!(docx.contains("**Bold part** and *italic part*"), "{docx}");
    let pptx = convert("basic.pptx");
    assert!(
        pptx.starts_with("## Slide 1: Second slide"),
        "slides in presentation order: {pptx}"
    );
    assert!(pptx.contains("**Notes:** Speaker note here"), "{pptx}");
}

#[test]
fn rtf_written_by_libreoffice_keeps_its_heading_and_merged_cell() {
    let md = convert("rich.rtf");
    assert!(md.starts_with("# Rich Document"), "{md}");
    assert!(md.contains("| Merged head |  | Third |"), "{md}");
}
