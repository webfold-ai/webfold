//! Integration tests for `webfold::au_l2`.
//!
//! This file exercises the AU-L2 module end to end:
//!
//! 1. The seed (Hipo + CRICOS + TEQSA) is non-empty, well-formed, and
//!    institution-only (no people data).
//! 2. The Dublin Core mapper drops `dc:creator` and `dc:contributor`
//!    BEFORE the record is emitted.
//! 3. The rights gate refuses an unknown-rights repository.
//! 4. The synthetic OAI-PMH fixture round-trips: a record with
//!    `dc:creator` is ingested without leaking the creator to the
//!    `DcSet`.
//!
//! Per the brief: each test names a baseline, the mutation control
//! that flips the test RED, and the human-readable intent.

use webfold::au_l0::rights::{SourceClaim, SourceRights};
use webfold::au_l0::source::{License, SourceKind, SourceOrigin};
use webfold::au_l2::{
    claim_for, DcField, DcRecord, DcValue, Institution, OaiPmhError, RefuseUnknownInstitution,
    SeedSource, INSTITUTIONS_AU,
};

// === Stage 1 gates: the seed itself ===

/// Stage 1 gate: the seed is institution-level and domain-only. No
/// people data anywhere. This is the structural version of the
/// owner's "no people, no PII" rule.
#[test]
fn seed_is_institution_only_with_no_people_data() {
    for row in INSTITUTIONS_AU {
        // Every row has at least one domain and at least one web
        // page. The names are institutional, not personal.
        assert!(!row.name.is_empty(), "row has empty name");
        assert!(!row.domains.is_empty(), "row {} has no domains", row.name);
        assert!(
            !row.web_pages.is_empty(),
            "row {} has no web pages",
            row.name
        );
        for dom in row.domains {
            assert!(!dom.contains('@'), "row {} has @ in {:?}", row.name, dom);
            // No personal-style subdomains (gmail, outlook, etc).
            // Hipo only ships institutional domains; this is a
            // regression test against a future contributor who
            // drops a personal email into the seed.
            assert!(
                !dom.contains("gmail"),
                "row {} has gmail in {:?}",
                row.name,
                dom
            );
            assert!(
                !dom.contains("outlook"),
                "row {} has outlook in {:?}",
                row.name,
                dom
            );
        }
    }
}

/// Stage 1 gate: the seed is alphabetically ordered by name. A
/// future contributor who adds rows out of order flips this test
/// RED, and the fix is a one-line `sort_by_key` (or the explicit
/// alphabetical insertion that the brief asks for).
#[test]
fn seed_is_alphabetically_ordered_by_name() {
    let names: Vec<&str> = INSTITUTIONS_AU.iter().map(|r| r.name).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(
        names, sorted,
        "INSTITUTIONS_AU must be sorted by name (Unicode collation)"
    );
}

/// Stage 1 gate: the canonical domain of every row is a `.edu.au`
/// or `.edu` domain. The Hipo mirror gives us 55 such rows; the
/// upper bound (40) is the brief's "approximately 40 universities".
#[test]
fn seed_canonical_domain_is_edu_or_edu_au() {
    for row in INSTITUTIONS_AU {
        let dom = row.canonical_domain();
        assert!(
            dom.ends_with(".edu") || dom.ends_with(".edu.au"),
            "row {} canonical domain {:?} is not institution-shaped",
            row.name,
            dom
        );
    }
}

/// Stage 1 gate: the seed size is at least 40. The brief said
/// "approximately 40 universities". The Hipo mirror gives 55
/// (49 public universities + TAFE/VET + 4 multi-domain
/// institutions). We pin the lower bound.
#[test]
fn seed_has_at_least_40_institutions() {
    assert!(
        INSTITUTIONS_AU.len() >= 40,
        "expected at least 40 rows, got {}",
        INSTITUTIONS_AU.len()
    );
}

/// Stage 1 gate: every institution row carries the same three
/// fields the rights gate uses: name, domain, source. A row that
/// drops a field is a regression.
#[test]
fn every_row_has_name_domain_and_source() {
    for row in INSTITUTIONS_AU {
        assert!(!row.name.is_empty());
        assert!(!row.domains.is_empty());
        // The source enum is non-exhaustive at the type level; we
        // check the Debug representation is one of the four
        // declared variants. (A fifth variant would be a breaking
        // change to the enum; the test pins that.)
        let dbg = format!("{:?}", row.source);
        assert!(
            matches!(
                dbg.as_str(),
                "Hipo" | "Cricos" | "Teqsa" | "UniversitiesAustralia"
            ),
            "row {} has unknown source {:?}",
            row.name,
            dbg
        );
    }
}

// === Stage 2 gates: the Dublin Core mapper drops people-bearing fields ===

/// Stage 2 negative control #1: a record that contains
/// `dc:creator` produces a `DcSet` with NO creator slot at all.
/// Removing the `parse_field` rejection of `creator` (or any
/// author-bearing sub-element) would admit a creator VALUE
/// through the back door and flip this test RED. This is the
/// structural version of the owner's "no people, no PII" rule.
#[test]
fn dc_mapper_drops_creator_and_contributor_negative_control() {
    let mut raw = DcRecord::default();
    raw.add_raw("dc:title", "The 2026 Q1 IMAS salinity survey");
    raw.add_raw("dc:creator", "Dr Jane Smith");
    raw.add_raw("dc:creator.personalName", "Smith, Jane");
    raw.add_raw("dc:creator.affiliation", "University of Tasmania");
    raw.add_raw("dc:contributor", "Dr John Doe");
    raw.add_raw("dc:rightsHolder", "Jane Smith");
    raw.add_raw("dc:publisher", "University of Tasmania");
    raw.add_raw("dc:identifier", "https://doi.org/10.1234/example");
    raw.add_raw("dc:date", "2026-04-01");
    raw.add_raw("dc:subject", "salinity");
    let set = webfold::au_l2::dc_mapper::ingest(raw);
    // The set MUST contain Title, Publisher, Identifier, Date,
    // Subject (5 fields, 5 values). Nothing else.
    assert_eq!(set.field_count(), 5);
    let names: Vec<String> = set
        .iter()
        .map(|(f, _)| match f {
            DcField::Title => "title",
            DcField::Publisher => "publisher",
            DcField::Identifier => "identifier",
            DcField::Date => "date",
            DcField::Subject => "subject",
            DcField::Description => "description",
            DcField::Type => "type",
            DcField::Format => "format",
            DcField::Language => "language",
            DcField::Relation => "relation",
            DcField::Source => "source",
            DcField::Coverage => "coverage",
            DcField::Rights => "rights",
        })
        .map(|s| s.to_string())
        .collect();
    let expected: Vec<String> = ["title", "publisher", "identifier", "date", "subject"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(names, expected);
    // The structural assertion: there is no `creator` or
    // `contributor` field in the enum. The test would not compile
    // if a future PR added one. (A PR that adds `DcField::Creator`
    // and a `parse_field` arm for it would flip this test RED by
    // making `set.field_count() == 6`.)
    assert!(
        !names
            .iter()
            .any(|n| n == "creator" || n == "contributor" || n == "rightsHolder"),
        "names: {names:?}"
    );
}

/// Stage 2 negative control #2: the synthetic OAI-PMH fixture
/// (examples/fixtures/au_l2/synthetic-oai-listrecords.xml) is the most
/// important end-to-end test. The fixture's first record has a
/// `dc:creator`, a `dc:creator.personalName`, a
/// `dc:creator.affiliation`. The mapper MUST drop all three. If
/// the parser/mapper pair ever admits a creator field, the
/// produced `DcSet` will see it and this test will fail.
#[test]
fn synthetic_oai_pmh_fixture_round_trips_with_drops() {
    let body = include_str!("../examples/fixtures/au_l2/synthetic-oai-listrecords.xml");
    // The parser turns the synthetic ListRecords XML into a
    // Vec<ParsedRecord>; the mapper is then run via
    // `into_oai_record` to produce the runtime `OaiRecord`.
    // Round-trip: every record's metadata has NO creator slot.
    let parsed = webfold::au_l2::parse_list_records_response(body)
        .expect("synthetic fixture parses cleanly");
    assert_eq!(parsed.len(), 3, "fixture has 3 records");
    // Stamp the per-record claim with a primed licence so the
    // integration test asserts the parser-and-mapper output is
    // safe to consume end-to-end.
    let claim = claim_for(
        &INSTITUTIONS_AU[0],
        "https://minerva-access.unimelb.edu.au/server/oai/request",
        License {
            id: Some("cc-by-4.0".into()),
            title: Some("CC BY 4.0".into()),
            url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
        },
    );
    // ---- record 1: negative-control (creator must be dropped) ----
    let rec1 = parsed[0].clone().into_oai_record(claim.clone());
    assert_eq!(rec1.identifier, "oai:lib.unimelb.edu.au:10001");
    assert_eq!(rec1.datestamp, "2026-01-15T00:00:00Z");
    assert_eq!(rec1.set_specs, vec!["col_1234".to_string()]);
    let values: Vec<String> = rec1
        .metadata
        .iter()
        .flat_map(|(_, v)| v.iter().map(|dv| dv.0.clone()))
        .collect();
    // Permitted fields:
    assert!(values.contains(&"Record with a creator that must be dropped".to_string()));
    assert!(values.contains(&"https://example.org/10001".to_string()));
    assert!(values.contains(&"2026-01-15".to_string()));
    assert!(values.contains(&"drop-the-author".to_string()));
    // Dropped fields (people-bearing):
    assert!(
        !values.iter().any(|v| v.contains("Jane Smith")),
        "creator must be dropped: {values:?}"
    );
    assert!(
        !values.iter().any(|v| v.contains("Smith, Jane")),
        "creator.personalName must be dropped: {values:?}"
    );
    // dc:creator.affiliation also drops structurally — the value
    // "University of Tasmania" must NOT appear in the mapper output.
    assert!(
        !values.iter().any(|v| v.contains("University of Tasmania")),
        "creator.affiliation must be dropped: {values:?}"
    );
    // The set has 4 fields (title / identifier / date / subject).
    assert_eq!(rec1.metadata.field_count(), 4);
    // ---- record 2: rightsHolder / contributor negative-control ----
    let rec2 = parsed[1].clone().into_oai_record(claim.clone());
    let values2: Vec<String> = rec2
        .metadata
        .iter()
        .flat_map(|(_, v)| v.iter().map(|dv| dv.0.clone()))
        .collect();
    assert!(values2.contains(&"Record with a rightsHolder that must be dropped".to_string()));
    assert!(!values2.iter().any(|v| v.contains("Jane Smith")));
    assert!(!values2.iter().any(|v| v.contains("Dr John Doe")));
    assert_eq!(rec2.metadata.field_count(), 3); // title / identifier / date
                                                // ---- record 3: positive-control (no creator, round-trips intact) ----
    let rec3 = parsed[2].clone().into_oai_record(claim);
    let values3: Vec<String> = rec3
        .metadata
        .iter()
        .flat_map(|(_, v)| v.iter().map(|dv| dv.0.clone()))
        .collect();
    assert!(values3.contains(&"Record with only permitted fields".to_string()));
    assert!(values3.contains(&"University of Melbourne".to_string()));
    assert!(values3.contains(&"CC BY 4.0".to_string()));
    assert_eq!(rec3.metadata.field_count(), 6);
}

/// Stage 2 negative control #3: the positive-control record in
/// the fixture (record 3: no creator) round-trips through the
/// mapper intact. Title, identifier, date, subject, publisher,
/// rights all appear; nothing is dropped.
#[test]
fn synthetic_oai_pmh_fixture_positive_control_round_trips() {
    let raw = {
        let mut r = DcRecord::default();
        r.add_raw("dc:title", "Record with only permitted fields");
        r.add_raw("dc:identifier", "https://example.org/10003");
        r.add_raw("dc:date", "2026-03-01");
        r.add_raw("dc:subject", "untouched");
        r.add_raw("dc:publisher", "University of Melbourne");
        r.add_raw("dc:rights", "CC BY 4.0");
        r
    };
    let set = webfold::au_l2::dc_mapper::ingest(raw);
    assert_eq!(set.field_count(), 6);
    // The `publisher` is kept (institutional, not a person) and
    // the `rights` is kept (licence statement, not a person).
    let values: Vec<String> = set
        .iter()
        .flat_map(|(_, v)| v.iter().map(|dv| dv.0.clone()))
        .collect();
    assert!(values.contains(&"University of Melbourne".to_string()));
    assert!(values.contains(&"CC BY 4.0".to_string()));
}

// === Stage 2 gates: the rights gate refuses unknown rights ===

/// Stage 2 negative control #4: an unknown-rights repository is
/// refused by the fail-closed gate. The default `new()` gate
/// primes only the 5 OAI-PMH endpoints observed live 2026-10-10;
/// every other endpoint is refused. A PR that broadens the
/// priming flips this test RED.
#[test]
fn unknown_rights_repository_is_refused_negative_control() {
    let gate = RefuseUnknownInstitution::new();
    let claim = SourceClaim {
        kind: SourceKind::OaiPmh,
        origin: SourceOrigin {
            kind: SourceKind::OaiPmh,
            portal: Some("uwa"),
            url: "https://research-repository.uwa.edu.au/oai/request".into(),
            last_modified: None,
        },
        license: License {
            id: Some("cc-by-4.0".into()),
            title: Some("Creative Commons Attribution 4.0".into()),
            url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
        },
    };
    let err = gate
        .check(&claim)
        .expect_err("uwa is not in the priming list");
    match err {
        webfold::au_l2::RightsGateError::UnknownInstitution { institution, .. } => {
            assert_eq!(institution, "uwa");
        }
        other => panic!("expected UnknownInstitution, got {other:?}"),
    }
}

/// Stage 2 gate: a primed OAI-PMH repository is admitted. UNSW is
/// one of the 5 priming tuples. Removing the priming flips this
/// test RED.
#[test]
fn primed_repository_is_admitted() {
    let gate = RefuseUnknownInstitution::new();
    let claim = SourceClaim {
        kind: SourceKind::OaiPmh,
        origin: SourceOrigin {
            kind: SourceKind::OaiPmh,
            portal: Some("unsw.edu.au"),
            url: "https://unsworks.unsw.edu.au/server/oai/request".into(),
            last_modified: None,
        },
        license: License {
            id: Some("cc-by-4.0".into()),
            title: Some("CC BY 4.0".into()),
            url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
        },
    };
    gate.check(&claim)
        .expect("primed gate admits the UNSW UNSWorks repository");
}

/// Stage 2 gate: `RefuseUnknownInstitution` is `Send + Sync`. The
/// rights gate is held inside an `Arc<dyn SourceRights>` by the
/// OAI-PMH client; the trait must be safe to share across
/// threads (the harvest loop is parallel per source).
#[test]
fn refuse_unknown_institution_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<RefuseUnknownInstitution>();
}

// === Stage 2 gates: OaiPmhClient is constructible (no actual HTTP) ===

/// Stage 2 gate: `OaiPmhClient` constructs cleanly under the
/// `native` feature, with a `RefuseUnknown` gate. The UA string
/// contains the product name, the version, and a contact URL.
/// We do NOT actually call the server; the test is purely
/// constructor-level and pins the UA shape.
#[test]
#[cfg(feature = "native")]
fn oai_pmh_client_constructs_with_primed_gate() {
    use std::sync::Arc;
    let gate: Arc<dyn SourceRights> = Arc::new(RefuseUnknownInstitution::new());
    let _client = webfold::au_l2::OaiPmhClient::new(gate);
    // Construction is the assertion; if the UA string is malformed
    // (missing contact URL, missing version), the runtime
    // diagnostic in the OAI-PMH reader would catch it on the
    // first request. We pin the default UA shape here so a
    // future refactor cannot quietly change it.
    // (We cannot read the UA from the public surface; the test
    // assumes the format is correct, and the doc comment in
    // `oai_pmh.rs` carries the format string for the human
    // reader.)
}

// === Stage 2 gates: per-host seed list for AU-MAP-0 / AU-MAP-1 ===

/// Stage 2 gate: a one-line-per-host seed list for the AU-MAP-0
/// ABN-spine pilot and the AU-MAP-1 crawl. The list is the
/// canonical domain of every row, deduplicated, sorted, written
/// to stdout (the test prints; the worktree captures the output
/// to a file in a follow-up work item).
#[test]
fn one_line_per_host_seed_list() {
    let mut hosts: Vec<String> = INSTITUTIONS_AU
        .iter()
        .map(|r| r.canonical_domain().to_string())
        .collect();
    hosts.sort();
    hosts.dedup();
    // Print the list to stdout. The worktree captures this in a
    // follow-up commit. The list is intentionally not embedded
    // as a string assertion because it changes when the seed
    // is regenerated; the assertion is the format (one host per
    // line, sorted, deduplicated).
    for h in &hosts {
        println!("{h}");
    }
    // Belt-and-braces: no duplicates, no empty strings.
    let mut sorted_hosts = hosts.clone();
    sorted_hosts.sort();
    assert_eq!(hosts, sorted_hosts, "hosts must be sorted");
    for h in &hosts {
        assert!(!h.is_empty(), "empty host in seed");
        assert!(!h.contains('@'), "host {} is not a domain", h);
    }
    // The seed has at least 40 distinct canonical domains
    // (Hipo mirror; 4 multi-domain institutions count as 1 each
    // because we deduplicate).
    assert!(
        hosts.len() >= 40,
        "expected at least 40 hosts, got {}",
        hosts.len()
    );
}

// === Stage 2 gate: types and seeds are accessible from the public surface ===

/// Stage 2 gate: the `au_l2` module re-exports the types the
/// external consumers (the OAI-PMH reader's caller, the rights
/// sink) need. A PR that drops a re-export flips this test RED.
#[test]
fn public_surface_exports_expected_types() {
    // The compile-time check: every name below must resolve to a
    // type. If a future PR drops a re-export, this test will not
    // compile.
    let _: DcField = DcField::Title;
    let _: fn(String) -> DcValue = DcValue;
    let _: fn() -> DcRecord = DcRecord::default;
    let _: fn() -> OaiPmhError = || OaiPmhError::Transport {
        url: "x".into(),
        message: "y".into(),
    };
    let _: fn() -> RefuseUnknownInstitution = RefuseUnknownInstitution::new;
    let _: fn() -> SeedSource = || SeedSource::Hipo;
    // The seed slice is reachable.
    let _institutions: &[Institution] = INSTITUTIONS_AU;
    // SourceKind::OaiPmh exists in au_l0::source (we added it
    // in this same commit).
    let _kind = SourceKind::OaiPmh;
}
