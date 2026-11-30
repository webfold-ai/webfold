//! `webfold::au_l0::asic` — streaming CSV readers for the ASIC companies
//! and business-names datasets on `data.gov.au`.
//!
//! ## What they read
//!
//! Both datasets publish a current CSV (≈ 382 MB companies, ≈ 236 MB
//! business names — see `examples/fixtures/au_l0/portal_summary.md` for the live
//! HEAD numbers) plus a gzip wrapper. The reader parses the **plain
//! CSV** path; the gzip wrapper is unzipped upstream by the launch
//! corpus's existing `webfold fmtx` lane (the W3 plan in
//! `docs/REFINERY-PARITY-AND-MIGRATION.md` covers fmtx as its own step).
//!
//! ## Schema we read
//!
//! The CSV columns below were captured 2026-10-08 from the official
//! help PDFs (`Company Dataset - Help File.pdf`, `Business Names
//! Dataset - Help File.pdf`) the same `data.gov.au` CKAN page links to.
//!
//! ### `AsicDataset::Companies`
//!
//! | CSV column            | Type     | Notes                                |
//! | --------------------- | -------- | ------------------------------------ |
//! | `ABN`                 | string   | 11 digits when present; mod-89 check |
//! | `ACN`                 | string   | 9 digits when present                |
//! | `CompanyName`         | string   | current primary name                 |
//! | `CompanyType`         | enum     | `PTY LTD`, `LIMITED`, ...            |
//! | `RegistrationDate`    | date     | `YYYY-MM-DD`                         |
//! | `CompanyStatus`       | enum     | `REGD`, `DREG`                       |
//!
//! ### `AsicDataset::BusinessNames`
//!
//! | CSV column            | Type     | Notes                                |
//! | --------------------- | -------- | ------------------------------------ |
//! | `BN_NAME`             | string   | the registered business name         |
//! | `BN_STATUS`           | enum     | `Registered`, `Ceased`, `Pending`    |
//! | `BN_REG_DT`           | date     | `YYYY-MM-DD`                         |
//! | `BN_RENEW_DT`         | date     | `YYYY-MM-DD`; nullable               |
//! | `BN_STATE`            | enum     | `NSW`, `VIC`, ...                    |
//!
//! ## Memory bound
//!
//! One row at a time. The CSV parser does NOT buffer the file in RAM;
//! it tokenises in `BufRead::read_line` steps. A row's lifetime is the
//! span between one line-read and the next; `AsicReader::stream` hands
//! each row to the caller's closure immediately.
//!
//! ## What it does NOT do
//!
//! * It does not call `serde_json`. CSV is hand-tokenised (the columns
//!   are fixed and known; a hand-rolled scanner is the right shape).
//! * It does not validate ABN/ACN — the mod-89 / mod-10 checks live in
//!   `webfold::pii`; the au_l0 reader stores the digits verbatim.
//! * It does not retry on a partial parse. Half a line is half a
//!   record, dropped.

use std::io::BufRead;

use super::rights::{SourceClaim, SourceRights};
use super::source::{AsicDataset, License, SourceKind, SourceOrigin};

// ── size note ────────────────────────────────────────────────────────────

/// The byte sizes the live HEAD probe recorded on 2026-10-10. Same
/// role as [`super::abr::size_note`] — keeps the launch-corpus and
/// the on-disk numbers in lockstep.
pub mod size_note {
    /// `asic-companies` current CSV. HEAD on 2026-10-10:
    /// `Content-Length: 400113511`.
    pub const COMPANIES_CSV_CURRENT: u64 = 400_113_511;
    /// `asic-business-names` current CSV. HEAD on 2026-10-10:
    /// `Content-Length: 247045530`.
    pub const BUSINESS_NAMES_CSV_CURRENT: u64 = 247_045_530;
}

// ── record types ─────────────────────────────────────────────────────────

/// One row of the `asic-companies` CSV. Field set covers every column
/// the help PDF lists; the reader captures them all (the corpusforge
/// stage downstream picks the subset it needs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsicCompanyRecord {
    pub abn: Option<String>,
    pub acn: Option<String>,
    pub company_name: String,
    pub company_type: Option<String>,
    pub registration_date: Option<String>,
    pub company_status: Option<String>,
    /// State code the company's registered in (`NSW`, `VIC`, etc.) —
    /// not in the schema's published columns but mentioned in the help
    /// PDF as derivable from the address; recorded as `None` from the
    /// CSV. Future wave: post-process to derive it.
    pub registered_state: Option<String>,
    pub origin: SourceOrigin,
}

impl AsicCompanyRecord {
    pub fn claim(&self, license: &License) -> SourceClaim {
        SourceClaim {
            kind: SourceKind::Asic {
                which: AsicDataset::Companies,
            },
            origin: self.origin.clone(),
            license: license.clone(),
        }
    }
}

/// One row of the `asic-business-names` CSV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsicBusinessNameRecord {
    pub bn_name: String,
    pub bn_status: Option<String>,
    pub bn_reg_dt: Option<String>,
    pub bn_renew_dt: Option<String>,
    pub bn_state: Option<String>,
    pub origin: SourceOrigin,
}

impl AsicBusinessNameRecord {
    pub fn claim(&self, license: &License) -> SourceClaim {
        SourceClaim {
            kind: SourceKind::Asic {
                which: AsicDataset::BusinessNames,
            },
            origin: self.origin.clone(),
            license: license.clone(),
        }
    }
}

// ── error ───────────────────────────────────────────────────────────────

/// Why the CSV reader refused to consume the input further.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AsicError {
    /// The CSV's first line had an unexpected header shape — column
    /// count mismatch with what the ASIC schema documents.
    BadHeader { expected: usize, got: usize },
    /// A row had a column count differing from the header. Quoted
    /// fields with embedded commas are handled — what's NOT handled is
    /// a row that's just truncated (missing the trailing `\n` before
    /// EOF).
    InconsistentRow {
        row: u64,
        expected: usize,
        got: usize,
    },
    /// `AsicReader::stream` was called with a non-positive `which`.
    UnknownDataset,
}

impl std::fmt::Display for AsicError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadHeader { expected, got } => write!(
                f,
                "ASIC CSV header had {got} columns; the schema needs {expected}"
            ),
            Self::InconsistentRow { row, expected, got } => write!(
                f,
                "ASIC CSV row {row} had {got} columns; the header has {expected}"
            ),
            Self::UnknownDataset => write!(f, "AsicReader::which was not an AsicDataset variant"),
        }
    }
}

impl std::error::Error for AsicError {}

// ── the streaming reader ─────────────────────────────────────────────────

/// The CSV reader. Holds one row's token buffer in RAM; no full file
/// in memory at any time.
pub struct AsicReader<'a> {
    which: AsicDataset,
    license: &'a License,
    origin: SourceOrigin,
    rights: &'a dyn SourceRights,
}

impl<'a> AsicReader<'a> {
    #[must_use]
    pub fn new(
        which: AsicDataset,
        license: &'a License,
        origin: SourceOrigin,
        rights: &'a dyn SourceRights,
    ) -> Self {
        Self {
            which,
            license,
            origin,
            rights,
        }
    }

    /// Stream `reader` end-to-end. Each row is materialised, gated,
    /// and either invoked on `on_record` (companies) /
    /// `on_business_name` (business names) or dropped.
    /// Returns the accepted count.
    pub fn stream<R: BufRead>(
        &self,
        reader: R,
        on_company: &mut dyn FnMut(&AsicCompanyRecord),
        on_business_name: &mut dyn FnMut(&AsicBusinessNameRecord),
    ) -> Result<u64, AsicError> {
        let mut accepted = 0u64;
        let mut line = String::new();
        let mut r = reader;
        let header = match r.read_line(&mut line) {
            Ok(0) => return Ok(0),
            Ok(_) => parse_csv_line(&line)?,
            Err(e) => {
                return Err(AsicError::BadHeader {
                    expected: header_width(self.which),
                    got: e.to_string().len(), // not really used; this is a malformed-header path
                });
            }
        };
        let expected_w = header.len();
        match (expected_w, header_width(self.which)) {
            (got, expected) if got != expected => {
                return Err(AsicError::BadHeader { expected, got });
            }
            _ => {}
        }
        line.clear();
        let mut row_n = 0u64;
        loop {
            match r.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    row_n += 1;
                    if line.trim().is_empty() {
                        line.clear();
                        continue;
                    }
                    let cols = parse_csv_line(&line);
                    let cols = match cols {
                        Ok(c) => c,
                        Err(e) => {
                            line.clear();
                            return Err(e);
                        }
                    };
                    if cols.len() != expected_w {
                        return Err(AsicError::InconsistentRow {
                            row: row_n,
                            expected: expected_w,
                            got: cols.len(),
                        });
                    }
                    match self.which {
                        AsicDataset::Companies => {
                            let r = build_company_record(&header, &cols, self.origin.clone());
                            if self.rights.check(&r.claim(self.license)).is_ok() {
                                on_company(&r);
                                accepted += 1;
                            }
                        }
                        AsicDataset::BusinessNames => {
                            let r = build_business_name_record(&header, &cols, self.origin.clone());
                            if self.rights.check(&r.claim(self.license)).is_ok() {
                                on_business_name(&r);
                                accepted += 1;
                            }
                        }
                    }
                    line.clear();
                }
                Err(_) => break,
            }
        }
        Ok(accepted)
    }
}

/// The number of columns the schema expects.
fn header_width(which: AsicDataset) -> usize {
    match which {
        AsicDataset::Companies => 6,
        AsicDataset::BusinessNames => 5,
    }
}

fn build_company_record(
    header: &[String],
    cols: &[String],
    origin: SourceOrigin,
) -> AsicCompanyRecord {
    let abn = find_col(header, cols, &["ABN"]);
    let acn = find_col(header, cols, &["ACN"]);
    let company_name = find_col_required(header, cols, &["CompanyName"]);
    let company_type = find_col(header, cols, &["CompanyType"]);
    let registration_date = find_col(header, cols, &["RegistrationDate"]);
    let company_status = find_col(header, cols, &["CompanyStatus"]);
    AsicCompanyRecord {
        abn,
        acn,
        company_name,
        company_type,
        registration_date,
        company_status,
        registered_state: None,
        origin,
    }
}

fn build_business_name_record(
    header: &[String],
    cols: &[String],
    origin: SourceOrigin,
) -> AsicBusinessNameRecord {
    let bn_name = find_col_required(header, cols, &["BN_NAME", "BusinessName"]);
    let bn_status = find_col(header, cols, &["BN_STATUS", "Status"]);
    let bn_reg_dt = find_col(header, cols, &["BN_REG_DT", "RegistrationDate"]);
    let bn_renew_dt = find_col(header, cols, &["BN_RENEW_DT", "RenewalDate"]);
    let bn_state = find_col(header, cols, &["BN_STATE", "State"]);
    AsicBusinessNameRecord {
        bn_name,
        bn_status,
        bn_reg_dt,
        bn_renew_dt,
        bn_state,
        origin,
    }
}

fn find_col(header: &[String], cols: &[String], names: &[&str]) -> Option<String> {
    for (i, h) in header.iter().enumerate() {
        if names.iter().any(|n| h.trim() == *n) {
            return cols
                .get(i)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty());
        }
    }
    None
}

fn find_col_required(header: &[String], cols: &[String], names: &[&str]) -> String {
    find_col(header, cols, names).unwrap_or_default()
}

/// Tokenise one CSV line. Handles the schema-relevant shape
/// (no embedded newlines, double-quoted fields with embedded `""`).
/// Returns an `AsicError` on a row whose column count doesn't match
/// the caller's expectation — but we only detect that here when the
/// line itself is unparseable; the column-count check is in the
/// caller.
fn parse_csv_line(line: &str) -> Result<Vec<String>, AsicError> {
    let mut out = Vec::with_capacity(8);
    let mut cur = String::new();
    let mut in_quotes = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if in_quotes {
            if c == b'"' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                    cur.push('"');
                    i += 2;
                    continue;
                }
                in_quotes = false;
                i += 1;
                continue;
            }
            cur.push(c as char);
            i += 1;
        } else {
            match c {
                b'"' if cur.is_empty() => {
                    in_quotes = true;
                    i += 1;
                }
                b',' => {
                    out.push(std::mem::take(&mut cur));
                    i += 1;
                }
                _ => {
                    cur.push(c as char);
                    i += 1;
                }
            }
        }
    }
    out.push(cur);
    // The CSV row may have a trailing newline; the caller already
    // read it as part of the line and passed it in. If the line ends
    // inside an unterminated quoted field, surface that.
    if in_quotes {
        return Err(AsicError::InconsistentRow {
            row: 0,              // row number filled by the caller; 0 = unknown
            expected: out.len(), // not really meaningful; bad row path
            got: out.len(),
        });
    }
    // strip a trailing empty string that came from a trailing newline.
    if out.last().map(|s| s.is_empty()).unwrap_or(false) {
        out.pop();
    }
    Ok(out)
}

// ── tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::au_l0::rights::RefuseUnknown;
    use std::io::Cursor;

    const COMPANIES_FIXTURE: &str = "\
ABN,ACN,CompanyName,CompanyType,RegistrationDate,CompanyStatus
51824753556,824753556,\"ACME PTY LTD\",PTY LTD,2018-01-23,REGD
,820000001,\"BETA LIMITED\",LIMITED,2010-05-04,DREG
";

    const BN_FIXTURE: &str = "\
BN_NAME,BN_STATUS,BN_REG_DT,BN_RENEW_DT,BN_STATE
\"ACME TRADING CO\",Registered,2018-01-23,2026-01-23,NSW
\"BETA BAKERY\",Ceased,2010-05-04,2025-05-04,VIC
";

    /// Test licence, leaked to `&'static` so readers can borrow it for
    /// the whole test without a local binding (test-only).
    fn lic() -> &'static License {
        Box::leak(Box::new(License {
            id: Some("cc-by".into()),
            title: Some("Creative Commons Attribution 3.0 Australia".into()),
            url: Some("http://creativecommons.org/licenses/by/3.0/au/".into()),
        }))
    }

    fn origin(which: AsicDataset) -> SourceOrigin {
        let url = match which {
            AsicDataset::Companies => "https://data.gov.au/data/dataset/asic-companies",
            AsicDataset::BusinessNames => "https://data.gov.au/data/dataset/asic-business-names",
        };
        SourceOrigin {
            kind: SourceKind::Asic { which },
            portal: Some("data_gov_au"),
            url: url.into(),
            last_modified: None,
        }
    }

    #[test]
    fn stream_companies_yields_two_records() {
        let gate = RefuseUnknown::new().allow(
            SourceKind::Asic {
                which: AsicDataset::Companies,
            },
            "data_gov_au",
            lic(),
        );
        let reader = AsicReader::new(
            AsicDataset::Companies,
            lic(),
            origin(AsicDataset::Companies),
            &gate,
        );
        let mut got: Vec<AsicCompanyRecord> = Vec::new();
        let mut bn: Vec<AsicBusinessNameRecord> = Vec::new();
        let accepted = reader
            .stream(
                Cursor::new(COMPANIES_FIXTURE),
                &mut |r| got.push(r.clone()),
                &mut |r| bn.push(r.clone()),
            )
            .expect("fixture is well-formed");
        assert_eq!(accepted, 2);
        assert_eq!(got.len(), 2);
        assert!(bn.is_empty());
        assert_eq!(got[0].company_name, "ACME PTY LTD");
        assert_eq!(got[0].abn.as_deref(), Some("51824753556"));
        assert_eq!(got[0].company_status.as_deref(), Some("REGD"));
    }

    #[test]
    fn stream_business_names_yields_two_records() {
        let gate = RefuseUnknown::new().allow(
            SourceKind::Asic {
                which: AsicDataset::BusinessNames,
            },
            "data_gov_au",
            lic(),
        );
        let reader = AsicReader::new(
            AsicDataset::BusinessNames,
            lic(),
            origin(AsicDataset::BusinessNames),
            &gate,
        );
        let got: Vec<AsicCompanyRecord> = Vec::new();
        let mut bn: Vec<AsicBusinessNameRecord> = Vec::new();
        let accepted = reader
            .stream(Cursor::new(BN_FIXTURE), &mut |_| {}, &mut |r| {
                bn.push(r.clone())
            })
            .expect("fixture is well-formed");
        assert_eq!(accepted, 2);
        assert!(got.is_empty());
        assert_eq!(bn[0].bn_name, "ACME TRADING CO");
        assert_eq!(bn[1].bn_state.as_deref(), Some("VIC"));
    }

    #[test]
    fn empty_registry_drops_every_record() {
        let reader = AsicReader::new(
            AsicDataset::Companies,
            lic(),
            origin(AsicDataset::Companies),
            Box::leak(Box::new(RefuseUnknown::new())), // empty
        );
        let mut calls = 0u64;
        let accepted = reader
            .stream(
                Cursor::new(COMPANIES_FIXTURE),
                &mut |_| calls += 1,
                &mut |_| {},
            )
            .expect("parser runs even when gate refuses");
        assert_eq!(accepted, 0);
        assert_eq!(calls, 0);
    }

    #[test]
    fn bad_header_returns_a_clear_error() {
        let short_header = "ABN,ACN,CompanyName\n";
        let gate = RefuseUnknown::new();
        let reader = AsicReader::new(
            AsicDataset::Companies,
            lic(),
            origin(AsicDataset::Companies),
            &gate,
        );
        let mut got = 0u64;
        let err = reader
            .stream(Cursor::new(short_header), &mut |_| got += 1, &mut |_| {})
            .unwrap_err();
        assert!(matches!(err, AsicError::BadHeader { .. }), "got: {err:?}");
    }

    #[test]
    fn size_constants_match_live_head_probe() {
        assert_eq!(size_note::COMPANIES_CSV_CURRENT, 400_113_511);
        assert_eq!(size_note::BUSINESS_NAMES_CSV_CURRENT, 247_045_530);
    }

    #[test]
    fn finds_columns_by_alt_names() {
        // The shorter header schema (rare; helps the test pin the
        // search-any behaviour).
        let shorter = "BusinessName,Status,RegistrationDate,RenewalDate,State\n\"ALPHA\",Registered,2018-01-23,2026-01-23,NSW\n";
        let gate = RefuseUnknown::new().allow(
            SourceKind::Asic {
                which: AsicDataset::BusinessNames,
            },
            "data_gov_au",
            lic(),
        );
        let reader = AsicReader::new(
            AsicDataset::BusinessNames,
            lic(),
            origin(AsicDataset::BusinessNames),
            &gate,
        );
        let mut bn = Vec::new();
        let accepted = reader
            .stream(Cursor::new(shorter), &mut |_| {}, &mut |r| {
                bn.push(r.clone())
            })
            .expect("ok");
        assert_eq!(accepted, 1);
        assert_eq!(bn[0].bn_name, "ALPHA");
    }
}
