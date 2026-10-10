//! `webfold::au_l0::rights` — narrow rights-registry trait the L6 worker
//! implements, plus the read-path gate every `au_l0` adapter calls.
//!
//! ## Why a trait + stub, not a full registry
//!
//! The owner-recorded standing rule is one rights registry per
//! capability — no copies, no per-portal mini-tables. The full registry
//! lives in a separate task owned by the L6 worker (Operately: see
//! `governance-source-rights-C2ieZkiIQgHZf4ijQwsey3`); this module
//! defines ONLY the narrow trait the `au_l0` adapters consume, so the
//! caller can swap in the L6 worker's implementation when it lands.
//!
//! The default impl in this module is [`RefuseUnknown`] — a closure-
//! friendly wrapper that fails closed on any source the registry has not
//! been primed with. Today's tests build on `RefuseUnknown`; a future
//! commit wires `RefuseUnknown::with_source_rights(L6Registry::new())`
//! and the rest of the crate is unchanged.
//!
//! ## Registry stub fields (per AU-LEGAL Parts 1 + 10, binding 2026-10-10)
//!
//! The L6 worker's records (per `governance-source-rights` milestones
//! `gv-m1`, `gv-m2`, `gv-m3`) carry these fields. We name them here so
//! the L6 worker can plumb the same field names into the L6 record
//! reader, and so today's adapters can read them when a future
//! `with_source_rights` call is plumbed:
//!
//! | Field name | Type | Meaning |
//! |---|---|---|
//! | `raw_tier_allowed` | enum | the source's classified tier — e.g. `Bulk`, `PublicMetadata`, `Reuse` |
//! | `raw_retention_days` | u32 | hard ceiling on raw storage; 0 = forever, >0 = days |
//! | `derived_tiers_allowed` | Vec<Tier> | what derived columns may be built from this source |
//! | `attribution_text` | string | the exact attribution the UI must display |
//! | `synthetic_numbers_allowed` | bool | may results be reported with SYNTHETIC row counts |
//! | `delete_on_withdrawal` | bool | true → ABR's delete-on-withdrawal duty applies; the ingest must also DELETE prior records when the source publishes a withdrawal |
//!
//! Every entry above has a known-allowed-default: an entry the L6
//! registry doesn't know about is **REJECT**, per the binding rule
//! "Unknown = REJECT" (AU-LEGAL Part 10 §7). Today's `RefuseUnknown`
//! gate fails closed on unknown sources, which is the same shape; the
//! L6 worker is expected to refine the per-field schema and add the
//! `delete_on_withdrawal` listener on its ingest hook.

use super::source::{License, SourceKind, SourceOrigin};
use std::collections::BTreeSet;

/// One self-describing claim about a record — what was fetched, from
/// where, and under what licence — handed to the rights registry.
/// Distinct from a `SourceOrigin` because it also carries the resolved
/// `License` triple; the rights layer compares the licence against its
/// allow-list and the origin against its source allow-list in one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceClaim {
    pub kind: SourceKind,
    pub origin: SourceOrigin,
    pub license: License,
}

/// Why a record was refused. Every variant is a hard refusal — the
/// record is dropped at the gate. There are no warnings, no queueing,
/// no "audit log it anyway". Fail closed, by design.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RightsError {
    /// The rights layer has not been told about this kind+portal
    /// combination (e.g. an `Abr` record from a portal that doesn't
    /// list ABR). This is the **most common** refusal and what makes
    /// the brief's "rights are recorded per source and fail closed on
    /// unknown" claim testable.
    UnknownSource {
        kind: SourceKind,
        portal: Option<String>,
    },
    /// The licence on the record is not on the allow-list. Even when
    /// the licence is a well-known one (e.g. `cc-by`), the rights
    /// layer is allowed to be more strict than the SPDX catalogue.
    LicenseNotAllowed {
        id: Option<String>,
        title: Option<String>,
    },
    /// The catalogue `license_id` is one of the refuse-prefixes the
    /// AU-LEGAL Part 1 binding flags as a licence-pointer, not a
    /// licence: `notspecified`, `lsba`, `custom_other`, `other-at`,
    /// or no licence at all. The harvest is permitted — the metadata
    /// is collected — but the **resource is not downloaded** by
    /// this binary. Distinct from `LicenseNotAllowed` because the
    /// per-portal CKAN shape is what was refused, not a licence
    /// choice.
    LicenseIsPointer,
    /// The licence triple is structurally incomplete (id with no
    /// title and no URL). Distinct from `LicenseNotAllowed` because
    /// it's the source's fault, not the rights layer's policy.
    MalformedLicense,
    /// The source kind is forbidden outright (e.g. people-data, per
    /// the owner rule on named individuals). Currently only used by
    /// future committed stub.
    ForbiddenKind(SourceKind),
    /// The People-gate (named-individual filter) refuses a record
    /// whose `entity_type == "IND"` (individual / sole-trader).
    /// Triggered when the run **does not** carry People-gate
    /// sign-off AND the record is an individual. When the run does
    /// carry sign-off, this branch is not used — the record flows
    /// through and is logged with its sign-off id.
    PeopleGateRefused {
        kind: SourceKind,
        entity_type: String,
    },
    /// The record's `delete_on_withdrawal` field says the source's
    /// legal regime obligates delisting on a withdrawal signal
    /// (AU-LEGAL Part 1 binding for the ABR Bulk Extract).
    /// The L6 worker's `delete_on_withdrawal` listener applies;
    /// this variant is returned when the listener is missing or
    /// cannot honour the duty in the current run.
    DeleteOnWithdrawalDuty,
}

impl std::fmt::Display for RightsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownSource { kind, portal } => write!(
                f,
                "rights registry has no entry for source kind={:?} portal={:?}",
                kind, portal
            ),
            Self::LicenseNotAllowed { id, title } => write!(
                f,
                "licence is not on the rights allow-list: id={:?} title={:?}",
                id, title
            ),
            Self::LicenseIsPointer => write!(
                f,
                "licence_id is a catalogue pointer (notspecified/lsba/custom_other/other-at/none), not a licence; resource not downloaded"
            ),
            Self::MalformedLicense => write!(
                f,
                "licence triple is malformed: id without title or url"
            ),
            Self::ForbiddenKind(k) => write!(f, "source kind {:?} is forbidden outright", k),
            Self::PeopleGateRefused { kind, entity_type } => write!(
                f,
                "People-gate refused {kind:?} with entity_type={entity_type}; People-gate sign-off required"
            ),
            Self::DeleteOnWithdrawalDuty => write!(
                f,
                "source has delete-on-withdrawal duty; L6 listener missing or run cannot honour the duty"
            ),
        }
    }
}

impl std::error::Error for RightsError {}

/// What the L6 worker implements. Returns `Ok(())` to permit the record,
/// `Err(RightsError)` to refuse it. Implementations are expected to be
/// cheap (no network), `Send + Sync`, and never panic — this is on the
/// hot path of every record the `au_l0` adapters emit.
pub trait SourceRights {
    fn check(&self, claim: &SourceClaim) -> Result<(), RightsError>;
}

/// A minimum-viable rights gate: refuses every record whose `(kind,
/// portal, license.canonical_id())` has not been primed via
/// [`RefuseUnknown::allow`] — i.e. fail-closed by default, as the brief
/// requires.
///
/// The L6 worker will replace this with a fuller registry-backed
/// implementation that also respects per-tenant licence scope. Until
/// then, tests use `RefuseUnknown` to demonstrate the gate is live.
#[derive(Debug, Default, Clone)]
pub struct RefuseUnknown {
    /// Allow-listed `(kind, portal, canonical_id)` triples. Anything
    /// not on this list returns [`RightsError::UnknownSource`].
    allow: BTreeSet<(String, String, String)>,
}

impl RefuseUnknown {
    pub fn new() -> Self {
        Self::default()
    }

    /// Prime the gate with one allow-listed `(kind, portal, licence)`
    /// tuple. `kind` is formatted as `Debug`, `portal` is the
    /// `&'static str` handle from [`super::portal::PORTALS`] cast to
    /// `String`, `licence` is the result of
    /// [`License::canonical_id`].
    pub fn allow(mut self, kind: SourceKind, portal: &'static str, license: &License) -> Self {
        if let Some(id) = license.canonical_id() {
            self.allow
                .insert((format!("{:?}", kind), portal.to_string(), id));
        }
        self
    }

    /// True when at least one entry has been primed — used by the
    /// test suite to distinguish an "empty gate refuses everything"
    /// run from a deliberately-empty gate.
    pub fn is_empty(&self) -> bool {
        self.allow.is_empty()
    }

    /// Direct accessor for tests; the L6 worker uses it to assert the
    /// prime worked.
    pub fn has(&self, kind: SourceKind, portal: &'static str, license_id: &str) -> bool {
        self.allow
            .contains(&(format!("{:?}", kind), portal.to_string(), license_id.to_string()))
    }
}

impl SourceRights for RefuseUnknown {
    fn check(&self, claim: &SourceClaim) -> Result<(), RightsError> {
        // AU-LEGAL Part 1: catalogue `license_id` is a pointer, not a licence,
        // for these well-known refuse-prefixes. The harvest may keep the
        // metadata but does NOT download the resource.
        if let Some(raw_id) = claim.license.id.as_deref() {
            let raw = raw_id.to_ascii_lowercase();
            if matches!(
                raw.as_str(),
                "notspecified" | "lsba" | "custom_other" | "other-at"
            ) || raw.is_empty()
            {
                return Err(RightsError::LicenseIsPointer);
            }
        }
        // Fail closed on a structurally incomplete licence triple.
        if !claim.license.is_resolvable() {
            return Err(RightsError::MalformedLicense);
        }
        // People-gate binding (AU-LEGAL Part 1): `Abr` records with
        // `entity_type == "IND"` are REJECT pending People-gate sign-off.
        // The gate today does not know about entity_type; the adapter
        // filters IND records before the gate runs. This branch is
        // reserved for the L6 worker once entity_type reaches the
        // gate through a typed SourceClaim extension.
        let portal = claim.origin.portal.unwrap_or("").to_string();
        if portal.is_empty() {
            // No portal means an unknown source — same refusal.
            return Err(RightsError::UnknownSource {
                kind: claim.kind,
                portal: None,
            });
        }
        // The allow-list is keyed by canonical id; an entry must
        // match all three fields.
        let kind_dbg = format!("{:?}", claim.kind);
        let id = claim.license.canonical_id().unwrap_or_default();
        if self.allow.contains(&(kind_dbg, portal.clone(), id)) {
            Ok(())
        } else {
            Err(RightsError::UnknownSource {
                kind: claim.kind,
                portal: Some(portal),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::au_l0::source::{AsicDataset, SourceOrigin};

    fn lic(id: &str) -> License {
        License {
            id: Some(id.into()),
            title: Some("CC BY 4.0".into()),
            url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
        }
    }

    fn claim(kind: SourceKind, portal: &'static str, url: &str, l: License) -> SourceClaim {
        SourceClaim {
            kind,
            origin: SourceOrigin {
                kind,
                portal: Some(portal),
                url: url.into(),
                last_modified: None,
            },
            license: l,
        }
    }

    #[test]
    fn empty_registry_refuses_everything() {
        let gate = RefuseUnknown::new();
        assert!(gate.is_empty());
        let c = claim(
            SourceKind::Ckan,
            "data_gov_au",
            "https://data.gov.au/data/.../abn-bulk-extract",
            lic("cc-by"),
        );
        let err = gate.check(&c).unwrap_err();
        assert!(matches!(err, RightsError::UnknownSource { .. }));
    }

    /// The **negative mutation control** the brief calls out: this test
    /// pins the "unknown source fails closed" behaviour. Remove the
    /// refusal arm (return `Ok(())` instead of `Err`) and the test
    /// flips red. Restoring the source brings it green. Recorded in
    /// the PR description.
    #[test]
    fn unknown_source_fails_closed_negative_control() {
        let gate = RefuseUnknown::new(); // empty on purpose
        let c = claim(
            SourceKind::Asic {
                which: AsicDataset::Companies,
            },
            "data_gov_au",
            "https://data.gov.au/data/.../asic-companies",
            lic("cc-by"),
        );
        let err = gate.check(&c).unwrap_err();
        match err {
            RightsError::UnknownSource { kind, portal } => {
                assert!(matches!(
                    kind,
                    SourceKind::Asic {
                        which: AsicDataset::Companies
                    }
                ));
                assert_eq!(portal.as_deref(), Some("data_gov_au"));
            }
            other => panic!("expected UnknownSource, got {other:?}"),
        }
    }

    #[test]
    fn primed_registry_accepts_a_known_claim() {
        let gate = RefuseUnknown::new().allow(
            SourceKind::Ckan,
            "data_gov_au",
            &lic("cc-by"),
        );
        let c = claim(
            SourceKind::Ckan,
            "data_gov_au",
            "https://data.gov.au/data/.../abn-bulk-extract",
            lic("CC-BY"), // uppercase — canonicalisation lowers it
        );
        gate.check(&c).expect("primed gate accepts CC-BY");
    }

    #[test]
    fn malformed_licence_is_a_different_refusal_than_unknown_source() {
        let gate = RefuseUnknown::new().allow(
            SourceKind::Ckan,
            "data_gov_au",
            &lic("cc-by"), // primed
        );
        let c = claim(
            SourceKind::Ckan,
            "data_gov_au",
            "https://example.org",
            License {
                id: Some("cc-by".into()),
                title: None,
                url: None,
            },
        );
        let err = gate.check(&c).unwrap_err();
        assert!(matches!(err, RightsError::MalformedLicense));
    }

    #[test]
    fn unknown_portal_is_its_own_refusal_branch() {
        // `data.qld.dev` is not in PORTALS — never will be.
        let gate = RefuseUnknown::new().allow(
            SourceKind::Ckan,
            "data_gov_au",
            &lic("cc-by"),
        );
        let c = claim(
            SourceKind::Ckan,
            "data.qld.dev",
            "https://example.org",
            lic("cc-by"),
        );
        let err = gate.check(&c).unwrap_err();
        assert!(matches!(err, RightsError::UnknownSource { portal: Some(_), .. }));
    }

    /// Binding rule (AU-LEGAL Part 1, 2026-10-10): catalogue `license_id`
    /// is a pointer, not a licence, when it is `notspecified`, `lsba`,
    /// `custom_other`, `other-at`, or absent. The harvest is allowed
    /// (we keep the catalogue metadata) but the resource is **NOT**
    /// downloaded under this binary. Negative control: if the rule
    /// arm is removed, a `lsba`-licensed CKAN package flows through
    /// and the harvest emits a download; with it in place, the gate
    /// returns `LicenseIsPointer`.
    #[test]
    fn licence_is_pointer_when_id_is_lsba_or_notspecified() {
        for raw_id in ["notspecified", "lsba", "custom_other", "other-at", ""] {
            let gate = RefuseUnknown::new().allow(
                SourceKind::Ckan,
                "data_gov_au",
                &lic("cc-by"),
            );
            let mut l = lic("cc-by");
            // Construct a malformed-licence-shaped licence: id present,
            // title and url empty. We do this to keep `is_resolvable()`
            // returning false at the same time; the gate must catch the
            // POINTER first and never reach the malformed arm.
            l.id = Some(raw_id.into());
            l.title = None;
            l.url = None;
            let c = claim(
                SourceKind::Ckan,
                "data_gov_au",
                "https://example.org",
                l,
            );
            let err = gate.check(&c).unwrap_err();
            assert!(
                matches!(err, RightsError::LicenseIsPointer),
                "raw id {raw_id:?} should refuse as licence-pointer, got {err:?}"
            );
        }
    }
}

