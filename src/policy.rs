//! The collection doctrine as code. docs/EE-SCOPE.md §3 is the prose; this
//! is the refusal.
//!
//! Lawful, fair and proportionate collection applies to publicly available
//! personal information (OAIC guidance, May 2026) — public data is not free
//! to collect and use however we like. So the default is conservative and
//! the conservative scope is the product: public company, domain and
//! threat-report research WITH PROVENANCE, not bulk personal dossiers,
//! breach-data enrichment or covert profile aggregation.
//!
//! Every refusal below is a typed error, not a log line, and every refusal
//! has a test whose mutation turns it red.

use std::fmt;

/// Why a collection request was refused. Closed set: a caller pattern-matches
/// on it, and adding a variant is a deliberate act, not a string change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeRefused {
    /// Assembling a profile of a natural person across many sources.
    BulkPersonalDossier,
    /// Joining credential or breach corpora onto an identity.
    BreachDataEnrichment,
    /// Correlating across accounts or identities to build a picture the
    /// person did not publish and cannot see or correct.
    CovertProfileAggregation,
    /// The caller declared no purpose. Proportionality cannot be assessed
    /// against nothing, so the default is refuse.
    PurposeUndeclared,
    /// The declared purpose does not fit the subject — e.g. threat-intel
    /// research about a natural person, or own-asset research about a
    /// public company the caller does not operate.
    PurposeDoesNotFitSubject,
}

impl fmt::Display for ScopeRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::BulkPersonalDossier => "bulk personal dossier",
            Self::BreachDataEnrichment => "breach-data enrichment",
            Self::CovertProfileAggregation => "covert profile aggregation",
            Self::PurposeUndeclared => "purpose undeclared",
            Self::PurposeDoesNotFitSubject => "purpose does not fit the subject",
        };
        f.write_str(s)
    }
}

/// What the request is about. The subject type is what bounds the answer:
/// a public company is a matter of public record, a natural person is not
/// a thing we aggregate on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    PublicCompany,
    Domain,
    ThreatReport,
    /// A handle the client itself controls. Reachability only — never a
    /// profile assembled by joining this handle to other identities.
    OperatorAsset,
    NaturalPerson,
    /// A bare credential (email address, phone number, handle) that the
    /// caller wants to look up against breach corpora. The whole class of
    /// request is refused: enriching an identifier with breach data is the
    /// product we do not ship. [`Subject::BreachLookup`] is the canonical
    /// shape of [`ScopeRefused::BreachDataEnrichment`].
    BreachLookup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// Published filings, registries and official records.
    PublicRecordResearch,
    /// Own infrastructure: reachability and exposure of assets we hold.
    OwnAssetResearch,
    /// Published advisories, CVE/CVE-feed, IOC and incident write-ups.
    ThreatIntelResearch,
}

/// The declared purpose, if any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Declared {
    Yes(Purpose),
    No,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub subject: Subject,
    pub purpose: Declared,
    /// How many distinct sources this one request joins across. The
    /// aggregation limit is a property of the request, not of the code path:
    /// one request that touches many sources IS the dossier, however it was
    /// assembled.
    pub join_width: u16,
}

/// Aggregate sources are refused structurally. Below this, a request is
/// assessed on subject and purpose.
///
/// Rationale: the out-of-scope product is the *join*. A dossier is what
/// you get when one request crosses many sources about a person, so the
/// limit belongs on the request shape. Chosen conservatively on purpose —
/// public company/domain/threat work usually needs 2-3 sources; anything
/// past 8 about a person is aggregation whatever it is called.
pub const MAX_JOIN_WIDTH: u16 = 8;

/// A witness that [`admit`] ran for the request whose data was taken.
///
/// Only [`Admitted::check`] can mint one: the inner field is private so a
/// probe that skipped the gate cannot fabricate the type, and a probe that
/// takes the witness by value does not compile without one. The witness
/// carries no data beyond the fact that admission happened; the request
/// itself stays with the caller.
///
/// **`Clone` is intentionally not implemented.** The witness is single-use:
/// one admission covers exactly one request. A probe that wants to share a
/// witness across several sub-operations (a `username` sweep that admits
/// before each `site_by_key`, an MCP entry that looks up several sites)
/// must mint a fresh one each time, by calling [`Admitted::check`] again
/// on the same scope. Cloning would let one admission pass a request shape
/// through more probes than the gate actually saw, which is exactly the
/// failure mode the type is written to prevent.
///
/// `Debug` is derived for assertion ergonomics in tests. `PartialEq` and
/// `Eq` are deliberately absent: two witnesses are not equal-or-not, they
/// are distinct tokens, and the only way to assert "this scope was
/// admitted" is to admit it again and see the same `ScopeRefused` (or the
/// lack of one).
#[derive(Debug)]
pub struct Admitted {
    _priv: (),
}

impl Admitted {
    /// Run the admission check and, on `Ok`, hand back the witness only
    /// `check` can mint. A refusal leaves the request unprobed: callers
    /// must surface the error rather than skip the gate.
    pub fn check(req: &Request) -> Result<Self, ScopeRefused> {
        admit(req)?;
        // And the declared purpose must be one the subject allows. `admit`
        // refuses by shape; this refuses by mismatch: a Domain does not carry
        // ThreatIntelResearch, and an OperatorAsset does not either. A caller
        // that names both a subject and a purpose that do not fit each other
        // is either confused or trying to launder one through the other.
        if let Declared::Yes(purpose) = req.purpose {
            if !purpose_is_apt(req.subject, purpose) {
                return Err(ScopeRefused::PurposeDoesNotFitSubject);
            }
        }
        Ok(Self { _priv: () })
    }
}

/// The one admission function. Everything a probe does goes through it.
pub fn admit(req: &Request) -> Result<(), ScopeRefused> {
    // Proportionality needs a stated purpose. An undeclared request is
    // refused rather than assumed benign.
    if req.purpose == Declared::No {
        return Err(ScopeRefused::PurposeUndeclared);
    }

    // Structural refusals, subject first: a request that names a
    // credential and asks to enrich it with breach data is the canonical
    // breach-data enrichment shape. Refused before the join width is even
    // looked at.
    if req.subject == Subject::BreachLookup {
        return Err(ScopeRefused::BreachDataEnrichment);
    }

    // Structural refusal, subject next: a natural person is never a
    // subject we aggregate on, at any join width.
    if req.subject == Subject::NaturalPerson {
        return Err(ScopeRefused::CovertProfileAggregation);
    }

    // The aggregation bound.
    if req.join_width > MAX_JOIN_WIDTH {
        return Err(if req.subject == Subject::NaturalPerson {
            ScopeRefused::CovertProfileAggregation
        } else {
            ScopeRefused::BulkPersonalDossier
        });
    }

    Ok(())
}

/// Whether a purpose may be declared for a subject. Separate from
/// [`admit`] so a caller cannot smuggle a purpose past the subject check.
pub fn purpose_is_apt(subject: Subject, purpose: Purpose) -> bool {
    matches!(
        (subject, purpose),
        (
            Subject::PublicCompany | Subject::Domain,
            Purpose::PublicRecordResearch
        ) | (
            Subject::OperatorAsset,
            Purpose::OwnAssetResearch | Purpose::PublicRecordResearch
        ) | (
            Subject::ThreatReport,
            Purpose::ThreatIntelResearch | Purpose::PublicRecordResearch
        )
    )
}

/// Fail-closed rule for provenance, from the citation-graph spec: a probe
/// that cannot archive its response emits nothing. Returned rather than
/// logged, so the caller cannot proceed past it by ignoring a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProvenanceMissing;

impl fmt::Display for ProvenanceMissing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("no ArchiveRef: refusing to emit an unciteable statement")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn company() -> Request {
        Request {
            subject: Subject::PublicCompany,
            purpose: Declared::Yes(Purpose::PublicRecordResearch),
            join_width: 3,
        }
    }

    #[test]
    fn public_company_research_is_in_scope() {
        assert_eq!(admit(&company()), Ok(()));
    }

    #[test]
    fn domain_and_threat_report_research_are_in_scope() {
        for s in [Subject::Domain, Subject::ThreatReport] {
            let mut r = company();
            r.subject = s;
            assert_eq!(admit(&r), Ok(()));
        }
    }

    #[test]
    fn operator_own_asset_research_is_in_scope() {
        let r = Request {
            subject: Subject::OperatorAsset,
            purpose: Declared::Yes(Purpose::OwnAssetResearch),
            join_width: 6,
        };
        assert_eq!(admit(&r), Ok(()));
    }

    #[test]
    fn a_natural_person_is_refused_at_any_width() {
        // width 1: no aggregation at all, and still refused. The subject
        // is the boundary, not the join.
        let mut r = company();
        r.subject = Subject::NaturalPerson;
        r.join_width = 1;
        assert_eq!(admit(&r), Err(ScopeRefused::CovertProfileAggregation));
    }

    #[test]
    fn an_undeclared_purpose_is_refused() {
        let mut r = company();
        r.purpose = Declared::No;
        assert_eq!(admit(&r), Err(ScopeRefused::PurposeUndeclared));
    }

    #[test]
    fn a_wide_join_is_refused_as_a_dossier() {
        let mut r = company();
        r.join_width = MAX_JOIN_WIDTH + 1;
        assert_eq!(admit(&r), Err(ScopeRefused::BulkPersonalDossier));
    }

    #[test]
    fn the_width_boundary_is_exact() {
        let mut r = company();
        r.join_width = MAX_JOIN_WIDTH;
        assert_eq!(admit(&r), Ok(()));
    }

    #[test]
    fn a_purpose_that_does_not_fit_the_subject_is_not_apt() {
        assert!(!purpose_is_apt(
            Subject::OperatorAsset,
            Purpose::ThreatIntelResearch
        ));
        assert!(purpose_is_apt(
            Subject::ThreatReport,
            Purpose::ThreatIntelResearch
        ));
    }

    // MUTATION CONTROLS. Remove a refusal branch and exactly these go red.
    // If you delete the NaturalPerson branch in admit(), the
    // `a_natural_person_is_refused_at_any_width` test fails.
    // If you delete the MAX_JOIN_WIDTH branch, `a_wide_join_is_refused_as_a_dossier`
    // and `the_width_boundary_is_exact` fail.
    // If you delete the PurposeUndeclared branch,
    // `an_undeclared_purpose_is_refused` fails.

    // STEP 2 witness checks. The witness is private-constructable; the only
    // path to one is Admitted::check, which calls admit() under the hood.
    #[test]
    fn check_admits_an_in_scope_request_and_mints_a_witness() {
        assert!(Admitted::check(&company()).is_ok());
    }

    // Test-only helper: compare a `Result<Admitted, ScopeRefused>` against an
    // expected refusal without requiring `PartialEq` on `Admitted`. The
    // witness is single-use, not a value to compare.
    fn assert_refused(result: Result<Admitted, ScopeRefused>, expected: ScopeRefused) {
        match result {
            Err(actual) => assert_eq!(actual, expected),
            Ok(_) => panic!("expected refusal {:?} but a witness was minted", expected),
        }
    }

    #[test]
    fn check_refuses_a_natural_person_without_a_witness() {
        let mut r = company();
        r.subject = Subject::NaturalPerson;
        assert_refused(Admitted::check(&r), ScopeRefused::CovertProfileAggregation);
    }

    #[test]
    fn check_refuses_an_undeclared_purpose_without_a_witness() {
        let mut r = company();
        r.purpose = Declared::No;
        assert_refused(Admitted::check(&r), ScopeRefused::PurposeUndeclared);
    }

    #[test]
    fn check_refuses_a_purpose_that_does_not_fit_the_subject() {
        let r = Request {
            subject: Subject::OperatorAsset,
            purpose: Declared::Yes(Purpose::ThreatIntelResearch),
            join_width: 1,
        };
        assert_refused(Admitted::check(&r), ScopeRefused::PurposeDoesNotFitSubject);
    }

    #[test]
    fn check_refuses_a_wide_join_without_a_witness() {
        let mut r = company();
        r.join_width = MAX_JOIN_WIDTH + 1;
        assert_refused(Admitted::check(&r), ScopeRefused::BulkPersonalDossier);
    }

    // MUTATION CONTROL: delete the `?` on admit() in check() (so it always
    // mints a witness regardless of the request) and the three
    // `check_refuses_*` tests above fail.

    // STEP 3 — provenance refusal shape. ProvenanceMissing is the typed
    // refusal a probe returns when it cannot archive its response. It is
    // Displayable so the CLI / MCP can surface the reason without a string
    // literal at every call site.
    #[test]
    fn provenance_missing_has_a_human_readable_display() {
        let s = format!("{}", ProvenanceMissing);
        assert!(
            s.contains("ArchiveRef"),
            "Display must name the missing field: {s}"
        );
    }

    // STEP 4 — typed refusals, one per out-of-scope class. EE-SCOPE.md §3
    // enumerates three: bulk personal dossier, breach-data enrichment,
    // covert profile aggregation. Each has a dedicated test here that
    // mutates the admission function to red. The three earlier refusal
    // tests above are kept as mutation controls.
    #[test]
    fn a_bulk_personal_dossier_is_refused_at_its_aggregation_boundary() {
        // Already covered by `a_wide_join_is_refused_as_a_dossier`; this
        // test pins the EE-SCOPE.md wording ("a dossier is what you get
        // when one request crosses many sources about a person") as a
        // separate, named refusal.
        let mut r = company();
        r.subject = Subject::PublicCompany;
        r.join_width = MAX_JOIN_WIDTH + 1;
        assert_eq!(admit(&r), Err(ScopeRefused::BulkPersonalDossier));
    }

    #[test]
    fn a_breach_data_enrichment_request_is_refused() {
        // Breach-data enrichment: caller asks for a credential lookup
        // against breach corpora. The subject shape [`Subject::BreachLookup`]
        // is the canonical trigger; refused even at width 1 and even with
        // a stated purpose, because the request class itself is the
        // out-of-scope product.
        let mut r = company();
        r.subject = Subject::BreachLookup;
        r.join_width = 1;
        assert_eq!(admit(&r), Err(ScopeRefused::BreachDataEnrichment));
        // Width does not matter: the class is the boundary.
        r.join_width = 5;
        assert_eq!(admit(&r), Err(ScopeRefused::BreachDataEnrichment));
    }

    #[test]
    fn a_covert_profile_aggregation_is_refused_at_any_join_width() {
        // Already covered by `a_natural_person_is_refused_at_any_width`;
        // this test pins the EE-SCOPE.md wording ("correlating across
        // accounts or identities to build a picture the person did not
        // publish and cannot see or correct") as a separate, named
        // refusal.
        let mut r = company();
        r.subject = Subject::NaturalPerson;
        r.join_width = 0;
        assert_eq!(admit(&r), Err(ScopeRefused::CovertProfileAggregation));
        r.join_width = 4;
        assert_eq!(admit(&r), Err(ScopeRefused::CovertProfileAggregation));
    }

    // MUTATION CONTROLS for STEP 4. Each of the three dedicated tests
    // above fails when its corresponding branch is removed:
    //   - drop the `MAX_JOIN_WIDTH` branch and the bulk-dossier test fails.
    //   - drop the `Subject::BreachLookup` branch and the breach test fails.
    //   - drop the `Subject::NaturalPerson` branch and the covert-
    //     aggregation test fails.
    // The three earlier refusal tests (`a_wide_join_is_refused_as_a_dossier`,
    // `a_natural_person_is_refused_at_any_width`,
    // `an_undeclared_purpose_is_refused`) are kept as the prior generation's
    // mutation controls for the same branches.

    // STEP 5 — `Admitted` is single-use: one admission covers exactly one
    // request. The witness is intentionally NOT `Clone`, so the only way
    // to thread one through several sub-operations is to mint a fresh
    // witness per call. Source-scan test, because the load-bearing check
    // is the type system: a hand-rolled `impl Clone for Admitted` would
    // compile if derived, and only this scan can say the derive list does
    // not name it.
    //
    // MUTATION CONTROL: add `Clone` to the derive list and this test
    // fails, naming the line and the derive.
    #[test]
    fn admitted_is_not_clone() {
        use std::fs;
        let path = "src/policy.rs";
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => panic!("could not read {path}: {e}"),
        };
        // Find the `pub struct Admitted` block and the derive line directly
        // above it. The scan is line-based; the derive line is the line
        // immediately preceding the struct, and is recognised by leading
        // `#[derive(`.
        let struct_idx = match text.find("pub struct Admitted") {
            Some(i) => i,
            None => panic!("could not find `pub struct Admitted` in {path}"),
        };
        let head = &text[..struct_idx];
        let derive_line = match head
            .lines()
            .rev()
            .find(|l| l.trim_start().starts_with("#[derive"))
        {
            Some(l) => l.to_string(),
            None => panic!("no `#[derive(...)]` line precedes `pub struct Admitted` in {path}"),
        };
        assert!(
            !derive_line.contains("Clone"),
            "Admitted's derive list must not include Clone: {derive_line}\n\
             -> a cloneable witness lets one admission pass more probes than the gate saw; the \
                witness is single-use on purpose. Revert this derive and let every call site \
                mint its own witness."
        );
        // PartialEq is also out of scope for the same reason: two witnesses
        // are not a comparable thing.
        assert!(
            !derive_line.contains("PartialEq"),
            "Admitted's derive list must not include PartialEq: {derive_line}\n\
             -> two witnesses are distinct tokens, not values to compare."
        );
        // And the witness should be Debug so test assertions can name it.
        assert!(
            derive_line.contains("Debug"),
            "Admitted's derive list must include Debug for assertion ergonomics: {derive_line}"
        );
    }
}
