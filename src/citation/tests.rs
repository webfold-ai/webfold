//! One test per rule in `docs/CITATION-GRAPH-SPEC.md`, plus the fail-closed
//! case. The mutation control for the archive pointer is
//! [`fail_closed_without_an_archive_pointer`].

use chrono::{Duration, TimeZone, Utc};

use super::*;

const PAYLOAD: &[u8] = b"WARC/1.0\r\n\r\n";
const URL: &str = "https://Example.COM/Profile/alice";

/// A captured record: `PAYLOAD` at offset 4096 of a gzipped WARC.
fn archive() -> ArchiveRef {
    ArchiveRef::new(
        "corpus/2026-10-05.warc.gz",
        "<urn:uuid:2b1f0e6c-0000-4000-8000-000000000001>",
        4096,
        PAYLOAD.len() as u64,
        ArchiveRef::payload_digest(PAYLOAD),
        URL,
    )
}

/// The canonical valid claim: `(entity:alice, name) = "Alice Smith"`,
/// observed 2026-10-01 → 2026-10-05, archived.
fn builder() -> StatementBuilder {
    StatementBuilder::new(
        "entity:alice",
        "name",
        PropType::Name,
        "Alice Smith",
        "webfold.probe.username",
        URL,
    )
    .seen_between(
        Utc.with_ymd_and_hms(2026, 10, 1, 0, 0, 0).unwrap(),
        Utc.with_ymd_and_hms(2026, 10, 5, 0, 0, 0).unwrap(),
    )
    .archive(archive())
}

// ── §1 content addressing ───────────────────────────────────────────────

#[test]
fn identical_claims_share_a_content_id() {
    let a = builder().build().unwrap();
    let b = builder().build().unwrap();
    assert_eq!(
        a.id(),
        b.id(),
        "two agents citing the same claim must agree"
    );
    assert_eq!(a.id().len(), 64, "content id is a hex sha256");
    assert!(a.id().chars().all(|c| c.is_ascii_hexdigit()));
    assert!(a.verify_integrity());
}

#[test]
fn a_different_capture_is_a_different_citation() {
    let a = builder().build().unwrap();
    let b = builder()
        .archive(ArchiveRef::new(
            "corpus/other.warc.gz",
            "<urn:uuid:2b1f0e6c-0000-4000-8000-000000000002>",
            8192,
            PAYLOAD.len() as u64,
            ArchiveRef::payload_digest(PAYLOAD),
            URL,
        ))
        .build()
        .unwrap();
    assert_ne!(
        a.id(),
        b.id(),
        "same sentence, different capture, different id"
    );
}

#[test]
fn the_content_key_cannot_be_forged_by_field_boundary_shifting() {
    // Length-prefixed serialisation: ("ab", "c") and ("a", "bc") must not
    // serialise to the same bytes.
    let ab = StatementBuilder::new("ab", "c", PropType::Text, "v", "d", "o")
        .archive(archive())
        .build()
        .unwrap();
    let a_bc = StatementBuilder::new("a", "bc", PropType::Text, "v", "d", "o")
        .archive(archive())
        .build()
        .unwrap();
    assert_ne!(ab.id(), a_bc.id(), "no concatenation collisions");
}

// ── §1 tamper evidence ──────────────────────────────────────────────────

#[test]
fn mutating_any_field_breaks_integrity() {
    let mut s = builder().build().unwrap();
    let good = s.id().to_string();
    s.value = "Mallory".into();
    assert!(!s.verify_integrity(), "value mutation must be detectable");
    s.value = "Alice Smith".into();
    assert!(
        s.verify_integrity(),
        "restoring the value restores integrity"
    );

    s.last_seen = Utc.with_ymd_and_hms(2030, 1, 1, 0, 0, 0).unwrap();
    assert!(!s.verify_integrity());
    assert_eq!(
        s.id(),
        good,
        "the stored id is frozen; integrity is the check"
    );
}

// ── §1 canonical_id vs entity_id (the citation-to-citation seam) ────────

#[test]
fn a_claim_observed_on_one_entity_is_canonical_to_another() {
    let s = builder().canonical_to("Q5").build().unwrap();
    assert_eq!(s.entity_id(), "entity:alice");
    assert_eq!(s.canonical_id(), "Q5");
    // Renaming the observed entity leaves the canonical link intact.
    let renamed = StatementBuilder::new(
        "entity:alice-2",
        "name",
        PropType::Name,
        "Alice Smith",
        "webfold.probe.username",
        URL,
    )
    .canonical_to("Q5")
    .seen_between(
        Utc.with_ymd_and_hms(2026, 10, 1, 0, 0, 0).unwrap(),
        Utc.with_ymd_and_hms(2026, 10, 5, 0, 0, 0).unwrap(),
    )
    .archive(archive())
    .build()
    .unwrap();
    assert_eq!(renamed.entity_id(), "entity:alice-2");
    assert_eq!(renamed.canonical_id(), s.canonical_id());
    assert_ne!(renamed.id(), s.id(), "the observation itself did change");
}

#[test]
fn canonical_id_defaults_to_the_entity_and_may_not_be_empty() {
    let s = builder().build().unwrap();
    assert_eq!(s.canonical_id(), s.entity_id());
    assert_eq!(
        builder().canonical_to("  ").build().unwrap_err(),
        CitationError::MissingCanonical
    );
}

// ── §1 dataset + origin ────────────────────────────────────────────────

#[test]
fn every_statement_names_its_dataset_and_origin() {
    let s = builder().build().unwrap();
    assert_eq!(s.dataset(), "webfold.probe.username");
    assert_eq!(s.origin(), URL);
    assert_eq!(
        StatementBuilder::new(
            "entity:alice",
            "name",
            PropType::Name,
            "Alice Smith",
            "d",
            "  "
        )
        .archive(archive())
        .build()
        .unwrap_err(),
        CitationError::MissingOrigin,
        "who produced the claim has to be named"
    );
}

// ── §1 first_seen vs last_seen (a stale answer must be visibly stale) ───

#[test]
fn freshness_is_two_fields_and_a_stale_claim_says_so() {
    let s = builder().build().unwrap();
    assert_ne!(s.first_seen(), s.last_seen());
    assert_eq!(s.first_seen().date_naive().to_string(), "2026-10-01");
    assert_eq!(s.last_seen().date_naive().to_string(), "2026-10-05");
    assert!(
        s.staleness_secs() > 0,
        "observed 2026-10-05, so it is stale"
    );

    let fresh = builder()
        .seen_between(Utc::now() - Duration::seconds(1), Utc::now())
        .build()
        .unwrap();
    assert!(
        fresh.staleness_secs() <= 1,
        "observed now, so it is not stale"
    );
}

#[test]
fn freshness_running_backwards_is_refused() {
    assert!(matches!(
        builder()
            .seen_between(
                Utc.with_ymd_and_hms(2026, 10, 5, 0, 0, 0).unwrap(),
                Utc.with_ymd_and_hms(2026, 10, 1, 0, 0, 0).unwrap()
            )
            .build()
            .unwrap_err(),
        CitationError::FreshnessInverted { .. }
    ));
}

// ── §1 value vs original_value ──────────────────────────────────────────

#[test]
fn normalisation_keeps_the_literal_it_came_from() {
    let s = builder().original_value(" Alice  Smith ").build().unwrap();
    assert_eq!(s.value(), "Alice Smith");
    assert_eq!(s.original_value(), Some(" Alice  Smith "));
}

#[test]
fn original_value_is_dropped_when_it_adds_nothing() {
    let s = builder().original_value("Alice Smith").build().unwrap();
    assert_eq!(s.value(), "Alice Smith");
    assert_eq!(s.original_value(), None, "no second spelling to keep");
}

#[test]
fn a_country_value_is_normalised_but_the_literal_survives() {
    let s = StatementBuilder::new(
        "entity:alice",
        "country",
        PropType::Country,
        "au",
        "webfold.probe.username",
        URL,
    )
    .original_value("au")
    .archive(archive())
    .build()
    .unwrap();
    assert_eq!(s.value(), "AU");
    assert_eq!(s.original_value(), Some("au"));
}

// ── §1 prop_type from a schema ──────────────────────────────────────────

#[test]
fn a_date_property_cannot_hold_a_name() {
    assert_eq!(
        StatementBuilder::new(
            "entity:alice",
            "birthDate",
            PropType::Date,
            "Alice Smith",
            "webfold.probe.username",
            URL,
        )
        .archive(archive())
        .build()
        .unwrap_err(),
        CitationError::PropTypeMismatch {
            prop: "birthDate".into(),
            expected: "date",
            got: "Alice Smith".into(),
        }
    );
}

#[test]
fn date_admissibility_is_calendar_valid() {
    assert!(PropType::Date.accepts("2026-10-05"));
    assert!(PropType::Date.accepts("2026-10"));
    assert!(PropType::Date.accepts("2026"));
    assert!(PropType::Date.accepts("2024-02-29"), "2024 is a leap year");
    assert!(!PropType::Date.accepts("2026-02-30"));
    assert!(!PropType::Date.accepts("2026-13-01"));
    assert!(!PropType::Date.accepts("05/10/2026"));
    assert!(!PropType::Date.accepts(""));
}

#[test]
fn typed_properties_admit_their_own_kind_and_refuse_others() {
    assert!(PropType::Email.accepts("a@example.com"));
    assert!(!PropType::Email.accepts("a@example"));
    assert!(!PropType::Name.accepts("alice@example.com"));
    assert!(PropType::Url.accepts("https://example.com/"));
    assert!(PropType::Url.accepts("urn:uuid:1"));
    assert!(!PropType::Url.accepts("example.com"));
    assert!(PropType::Phone.accepts("+61 2 5550 0000"));
    assert!(!PropType::Phone.accepts("call alice"));
    assert!(PropType::Number.accepts("42"));
    assert!(!PropType::Number.accepts("forty two"));
    assert!(!PropType::Country.accepts("aus"));
    assert!(PropType::Text.accepts("anything at all"));
}

#[test]
fn a_statement_needs_an_entity_and_a_property() {
    assert_eq!(
        StatementBuilder::new("", "name", PropType::Text, "v", "d", "o")
            .archive(archive())
            .build()
            .unwrap_err(),
        CitationError::MissingEntity
    );
    assert_eq!(
        StatementBuilder::new("entity:alice", " ", PropType::Text, "v", "d", "o")
            .archive(archive())
            .build()
            .unwrap_err(),
        CitationError::MissingProperty
    );
}

// ── §1 external / lang ─────────────────────────────────────────────────

#[test]
fn external_and_lang_are_recorded_separately() {
    let s = builder().lang("en").external(true).build().unwrap();
    assert_eq!(s.lang(), Some("en"));
    assert!(s.is_external());
    assert_eq!(builder().build().unwrap().lang(), None);
    assert!(!builder().build().unwrap().is_external());
    assert_ne!(s.id(), builder().lang("en").build().unwrap().id());
}

// ── §2 the archive pointer: fail closed, and verify without the source ──

#[test]
fn fail_closed_without_an_archive_pointer() {
    let unarchived = StatementBuilder::new(
        "entity:alice",
        "name",
        PropType::Name,
        "Alice Smith",
        "webfold.probe.username",
        URL,
    );
    assert_eq!(
        unarchived.build().unwrap_err(),
        CitationError::MissingArchive,
        "an unsourced claim is not a citation"
    );
    // And with everything else present it still refuses.
    assert_eq!(
        builder_no_archive().build().unwrap_err(),
        CitationError::MissingArchive
    );
}

/// The full claim with the pointer deliberately omitted.
fn builder_no_archive() -> StatementBuilder {
    let mut b = builder();
    b.archive = None;
    b
}

#[test]
fn a_citation_still_verifies_when_the_source_is_deleted() {
    let s = builder().build().unwrap();
    // The WARC is gone; the bytes are re-supplied from elsewhere. The digest
    // travels with the statement, so the check needs no archive.
    assert!(s.archive().verify(PAYLOAD));
    assert!(!s.archive().verify(b"tampered"));
    assert!(
        !s.archive().verify(b"WARC/1.0\r\n\r\0"),
        "a same-length payload must fail on the digest, not the length"
    );
}

#[test]
fn the_pointer_uses_the_existing_surt_coordinate() {
    let s = builder().build().unwrap();
    assert_eq!(s.archive().surt, surt_for(URL));
    assert_eq!(s.archive().surt, "https://com,example./Profile/alice");
    assert_eq!(
        s.archive().path.to_string_lossy(),
        "corpus/2026-10-05.warc.gz"
    );
    assert_eq!(s.archive().offset, 4096);
    assert_eq!(s.archive().length, PAYLOAD.len() as u64);
}

#[test]
fn a_pointer_past_the_end_of_its_warc_is_not_a_citation() {
    let s = builder().build().unwrap();
    let end = s.archive().offset + s.archive().length;
    assert!(s.archive().within_file(end));
    assert!(!s.archive().within_file(end - 1));
    let overflow = ArchiveRef::new("p", "r", u64::MAX, 2, "d", "https://x.example/");
    assert!(
        !overflow.within_file(u64::MAX),
        "offset+length must not wrap"
    );
}
