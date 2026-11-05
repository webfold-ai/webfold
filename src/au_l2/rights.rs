//! `webfold::au_l2::rights` — per-record rights check for OAI-PMH
//! repositories.
//!
//! The rights gate reuses the existing `au_l0::rights::RefuseUnknown`
//! fail-closed implementation. The L6 worker (Operately project
//! `governance-source-rights-C2ieZkiIQgHZf4ijQwsey3`) replaces
//! `RefuseUnknown` with a full registry-backed implementation when
//! it lands; the trait is the integration point.
//!
//! ## Behaviour
//!
//! * Every `OaiRecord` carries a `SourceClaim` (the OAI-PMH reader
//!   builds it from the repository's `Identify` + the per-record
//!   `rights` Dublin Core field, when present).
//! * The caller runs `SourceRights::check(&claim)` and drops the
//!   record on `Err(RightsError)`. The reader does NOT call the
//!   gate itself; this matches the existing `au_l0::ckan` pattern
//!   (parse-then-gate).
//! * `RefuseUnknownInstitution` is a thin convenience: it primes
//!   the gate with the per-source licence and refuses everything
//!   else. Today the priming is done by hand; a future work item
//!   reads the rights statement from the Identify response and
//!   primes from that.
//!
//! ## Owner direction
//!
//! Unknown = REJECT. The fail-closed default is the L6 binding
//! (AU-LEGAL Part 10 §7) and stands until a license officer signs
//! the per-source override.

use std::collections::BTreeSet;

use crate::au_l0::rights::{RefuseUnknown, RightsError, SourceClaim, SourceRights};
use crate::au_l0::source::License;

use super::seed::{Institution, SeedLicence};

/// Errors specific to the AU-L2 rights check. The variants are a
/// strict subset of `au_l0::rights::RightsError` mapped to the AU-L2
/// context (institution row, repository, record). Surfaced for the
/// sink to log; the reader does NOT call this type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RightsGateError {
    /// The rights registry has no entry for this institution +
    /// repository. The most common refusal; mirrors
    /// `au_l0::rights::RightsError::UnknownSource`.
    UnknownInstitution {
        institution: String,
        repository: String,
    },
    /// The licence on the record is malformed. Mirrors
    /// `au_l0::rights::RightsError::MalformedLicense`.
    MalformedLicense,
    /// The rights layer returned an error that the AU-L2 layer
    /// chose not to specialise. Surfaces for the sink to log.
    Inner(RightsError),
}

impl std::fmt::Display for RightsGateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownInstitution {
                institution,
                repository,
            } => write!(
                f,
                "rights registry has no entry for institution={institution:?} repository={repository:?}"
            ),
            Self::MalformedLicense => write!(f, "rights licence on record is malformed"),
            Self::Inner(e) => write!(f, "rights gate: {e}"),
        }
    }
}

impl std::error::Error for RightsGateError {}

/// Thin convenience that builds a `RefuseUnknown` primed with the
/// per-source licence and refuses everything else. Today the
/// priming is hand-keyed; a future work item reads the rights
/// statement from the Identify response and primes from that.
pub struct RefuseUnknownInstitution {
    inner: RefuseUnknown,
}

impl RefuseUnknownInstitution {
    /// Build a gate primed with the per-source licence for each
    /// institution in the seed. The portal is a synthetic handle
    /// that the connector uses as a stable key (e.g. `unimelb`,
    /// `unsw`, `anu`, `adelaide`, `qut` for the five working
    /// OAI-PMH endpoints). The library consumer overrides the
    /// priming by calling `RefuseUnknown::allow` directly.
    pub fn new() -> Self {
        let mut inner = RefuseUnknown::new();
        // Prime the gate with the five working OAI-PMH repositories
        // observed live 2026-10-10. Every other repository will
        // fail closed.
        for priming in self::PRIMING {
            let lic = License {
                id: Some(priming.license_id.to_string()),
                title: Some(priming.license_title.to_string()),
                url: Some(priming.license_url.to_string()),
            };
            inner = inner.allow(priming.kind, priming.portal, &lic);
        }
        Self { inner }
    }

    /// Run the gate against a `SourceClaim`. Returns `Ok(())` when
    /// the record is admitted and `Err(RightsGateError)` otherwise.
    /// The reader surfaces this error to the sink; the harvest
    /// continues.
    pub fn check(&self, claim: &SourceClaim) -> Result<(), RightsGateError> {
        self.inner.check(claim).map_err(|e| match e {
            RightsError::UnknownSource { .. } => {
                // AU-L2 has institution + repository on the
                // SourceClaim.origin; surface the names for the
                // sink log.
                RightsGateError::UnknownInstitution {
                    institution: claim
                        .origin
                        .portal
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "<no portal>".into()),
                    repository: claim.origin.url.clone(),
                }
            }
            RightsError::MalformedLicense => RightsGateError::MalformedLicense,
            other => RightsGateError::Inner(other),
        })
    }

    /// Number of primed (kind, portal, licence) tuples. Useful for
    /// tests and operator UI. The inner `RefuseUnknown` exposes
    /// `has` for membership tests but not `len`; we count by
    /// iterating the `PRIMING` constant. This is the simplest
    /// path that survives a future refactor of `RefuseUnknown`
    /// (e.g. a switch to a hash-map-backed allow set): the count
    /// is the number of static priming tuples, not whatever the
    /// allow set happens to hold at runtime.
    pub fn primed_count(&self) -> usize {
        PRIMING.len()
    }
}

impl Default for RefuseUnknownInstitution {
    fn default() -> Self {
        Self::new()
    }
}

/// Trait impl so the AU-L2 gate can stand in for `au_l0::RefuseUnknown`
/// inside the OAI-PMH client's `Arc<dyn SourceRights>` slot. The
/// convenience [`RefuseUnknownInstitution::check`] still returns the
/// AU-L2-specialised `RightsGateError`; this trait method returns the
/// raw `RightsError` so the contract with the harvester is the same as
/// the AU-L0 gate.
impl SourceRights for RefuseUnknownInstitution {
    fn check(&self, claim: &SourceClaim) -> Result<(), RightsError> {
        self.inner.check(claim)
    }
}

/// One priming tuple: `(kind, portal, license_id, license_title, license_url)`.
struct Priming {
    kind: crate::au_l0::source::SourceKind,
    portal: &'static str,
    license_id: &'static str,
    license_title: &'static str,
    license_url: &'static str,
}

/// The five priming tuples for the five working OAI-PMH repositories
/// observed live 2026-10-10. `portal` is the institution's
/// `canonical_domain()`, the key [`claim_for`] writes, because
/// `RefuseUnknown::check` compares portals exactly. Each carries the licence statement
/// recorded on the OAI-PMH `Identify` page. The licence fields are
/// PROVISIONAL — they are the per-repository defaults read on this
/// turn; the L6 worker refines them when the registry lands.
const PRIMING: &[Priming] = &[
    Priming {
        kind: crate::au_l0::source::SourceKind::OaiPmh,
        portal: "unimelb.edu",
        license_id: "cc-by-4.0",
        license_title: "Creative Commons Attribution 4.0",
        license_url: "https://creativecommons.org/licenses/by/4.0/",
    },
    Priming {
        kind: crate::au_l0::source::SourceKind::OaiPmh,
        portal: "unsw.edu.au",
        license_id: "cc-by-4.0",
        license_title: "Creative Commons Attribution 4.0",
        license_url: "https://creativecommons.org/licenses/by/4.0/",
    },
    Priming {
        kind: crate::au_l0::source::SourceKind::OaiPmh,
        portal: "anu.edu.au",
        license_id: "cc-by-4.0",
        license_title: "Creative Commons Attribution 4.0",
        license_url: "https://creativecommons.org/licenses/by/4.0/",
    },
    Priming {
        kind: crate::au_l0::source::SourceKind::OaiPmh,
        portal: "adelaide.edu.au",
        license_id: "cc-by-4.0",
        license_title: "Creative Commons Attribution 4.0",
        license_url: "https://creativecommons.org/licenses/by/4.0/",
    },
    Priming {
        kind: crate::au_l0::source::SourceKind::OaiPmh,
        portal: "qut.edu.au",
        license_id: "cc-by-4.0",
        license_title: "Creative Commons Attribution 4.0",
        license_url: "https://creativecommons.org/licenses/by/4.0/",
    },
];

/// Build a `SourceClaim` for one OAI-PMH record, given the
/// institution and the licence statement read from the Identify
/// page. The caller (the OAI-PMH reader) supplies both; the
/// function is a thin builder.
pub fn claim_for(institution: &Institution, repository_url: &str, license: License) -> SourceClaim {
    SourceClaim {
        kind: crate::au_l0::source::SourceKind::OaiPmh,
        origin: crate::au_l0::source::SourceOrigin {
            kind: crate::au_l0::source::SourceKind::OaiPmh,
            portal: Some(institution.canonical_domain()),
            url: repository_url.to_string(),
            last_modified: None,
        },
        license,
    }
}

/// Translate a `SeedLicence` (the seed's per-row licence) to a
/// `License` (the rights gate's triple). The mapping is the
/// canonical SPDX-like identifier per
/// [`super::seed::SeedLicence::canonical_id`].
pub fn seed_licence_to_license(lic: SeedLicence) -> License {
    match lic {
        SeedLicence::Mit => License {
            id: Some("mit".into()),
            title: Some("MIT License".into()),
            url: Some("https://opensource.org/licenses/MIT".into()),
        },
        SeedLicence::CcByTwoPointFiveAu => License {
            id: Some("cc-by-2.5-au".into()),
            title: Some("Creative Commons Attribution 2.5 Australia".into()),
            url: Some("https://creativecommons.org/licenses/by/2.5/au/".into()),
        },
        SeedLicence::CcByThreeAu => License {
            id: Some("cc-by-3.0-au".into()),
            title: Some("Creative Commons Attribution 3.0 Australia".into()),
            url: Some("https://creativecommons.org/licenses/by/3.0/au/".into()),
        },
        SeedLicence::CcByFour => License {
            id: Some("cc-by-4.0".into()),
            title: Some("Creative Commons Attribution 4.0".into()),
            url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
        },
        SeedLicence::Provisional => License {
            id: Some("provisional".into()),
            title: None,
            url: None,
        },
    }
}

/// The set of unique (kind, portal, canonical_id) tuples the
/// library can resolve against. Returned for tests and the
/// operator UI. Today this is the five priming tuples above.
pub fn primed_set(_gate: &RefuseUnknownInstitution) -> BTreeSet<(String, String, String)> {
    // The inner `RefuseUnknown` does not expose its set publicly; we
    // re-derive from the PRIMING constant. This is the simplest
    // path that survives the trait refactor; a future change can
    // add `RefuseUnknown::primed_set() -> &BTreeSet<...>` if
    // required.
    PRIMING
        .iter()
        .map(|p| {
            (
                format!("{:?}", p.kind),
                p.portal.to_string(),
                p.license_id.to_string(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::au_l0::source::SourceKind;

    /// The RefuseUnknown gate's `is_empty` reports whether ANY
    /// priming has been done. The AU-L2 gate has 5 priming tuples,
    /// so `is_empty()` is `false` (primed). The operator counter
    /// `primed_count()` returns the number of static priming
    /// tuples (5 today). We pin both behaviours here so a future
    /// change to `RefuseUnknown` does not silently break the AU-L2
    /// layer.
    #[test]
    fn primed_count_is_five_after_new() {
        let gate = RefuseUnknownInstitution::new();
        assert!(!gate.inner.is_empty(), "primed gate is not empty");
        assert_eq!(gate.primed_count(), 5);
    }

    /// The primed set has the five OAI-PMH repositories observed
    /// live. A future change to PRIMING must update this test.
    #[test]
    fn primed_set_has_five_au_oai_pmh_repositories() {
        let gate = RefuseUnknownInstitution::new();
        let set = primed_set(&gate);
        assert_eq!(set.len(), 5);
        assert!(set.contains(&(
            "OaiPmh".to_string(),
            "unimelb.edu".to_string(),
            "cc-by-4.0".to_string()
        )));
        assert!(set.contains(&(
            "OaiPmh".to_string(),
            "unsw.edu.au".to_string(),
            "cc-by-4.0".to_string()
        )));
        assert!(set.contains(&(
            "OaiPmh".to_string(),
            "anu.edu.au".to_string(),
            "cc-by-4.0".to_string()
        )));
        assert!(set.contains(&(
            "OaiPmh".to_string(),
            "adelaide.edu.au".to_string(),
            "cc-by-4.0".to_string()
        )));
        assert!(set.contains(&(
            "OaiPmh".to_string(),
            "qut.edu.au".to_string(),
            "cc-by-4.0".to_string()
        )));
    }

    /// The default gate (no priming at all) refuses everything. The
    /// library consumer can call this with a hand-built
    /// `RefuseUnknown` if they want a clean slate; the default
    /// constructor is the production path.
    #[test]
    fn default_gate_refuses_unprimed_repository() {
        let empty = RefuseUnknownInstitution {
            inner: RefuseUnknown::new(),
        };
        let claim = SourceClaim {
            kind: SourceKind::OaiPmh,
            origin: crate::au_l0::source::SourceOrigin {
                kind: SourceKind::OaiPmh,
                portal: Some("uwa".into()),
                url: "https://research-repository.uwa.edu.au/oai/request".into(),
                last_modified: None,
            },
            license: License {
                id: Some("cc-by-4.0".into()),
                title: Some("CC BY 4.0".into()),
                url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
            },
        };
        let err = empty
            .check(&claim)
            .expect_err("uwa is not in the priming list");
        match err {
            RightsGateError::UnknownInstitution { institution, .. } => {
                assert_eq!(institution, "uwa");
            }
            other => panic!("expected UnknownInstitution, got {other:?}"),
        }
    }

    /// The primed gate admits a primed repository. A
    /// rights-statement-from-Identify path is a future work item;
    /// today the priming is hand-keyed per server.
    #[test]
    fn primed_gate_admits_primed_repository() {
        let gate = RefuseUnknownInstitution::new();
        let claim = SourceClaim {
            kind: SourceKind::OaiPmh,
            origin: crate::au_l0::source::SourceOrigin {
                kind: SourceKind::OaiPmh,
                portal: Some("unsw.edu.au".into()),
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
            .expect("primed gate accepts a primed OaiPmh record");
    }

    /// A claim built by `claim_for` for each primed institution is admitted: the
    /// priming keys are the same canonical domains `claim_for` writes.
    #[test]
    fn claim_for_primed_institutions_is_admitted() {
        let gate = RefuseUnknownInstitution::new();
        for domain in [
            "unimelb.edu",
            "unsw.edu.au",
            "anu.edu.au",
            "adelaide.edu.au",
            "qut.edu.au",
        ] {
            let institution = super::super::seed::INSTITUTIONS_AU
                .iter()
                .find(|row| row.canonical_domain() == domain)
                .expect("primed institution is in the seed");
            let claim = claim_for(
                institution,
                "https://repository.example/oai",
                License {
                    id: Some("cc-by-4.0".into()),
                    title: Some("CC BY 4.0".into()),
                    url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
                },
            );
            gate.check(&claim)
                .unwrap_or_else(|e| panic!("{domain}: claim_for claim refused: {e:?}"));
        }
    }

    /// `seed_licence_to_license` round-trips the five `SeedLicence`
    /// variants.
    #[test]
    fn seed_licence_to_license_canonical_id_round_trips() {
        for lic in [
            SeedLicence::Mit,
            SeedLicence::CcByTwoPointFiveAu,
            SeedLicence::CcByThreeAu,
            SeedLicence::CcByFour,
            SeedLicence::Provisional,
        ] {
            let mapped = seed_licence_to_license(lic);
            // `Provisional` has no `id` we can canonicalise; the
            // rest must round-trip via the seed's canonical id.
            if matches!(lic, SeedLicence::Provisional) {
                assert!(mapped.id.is_some());
                continue;
            }
            assert_eq!(
                mapped.canonical_id().as_deref(),
                Some(lic.canonical_id()),
                "seed_licence {:?} must round-trip via canonical_id",
                lic
            );
        }
    }
}
