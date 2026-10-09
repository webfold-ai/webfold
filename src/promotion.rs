//! Promotion registry and admission adapter for recovery/optimization candidates.
//!
//! Implements the admission contract in `docs/VERIFIED-RECOVERY-ENGINE.md` §4 and
//! the F4 row of §7: admission binds the source, extraction, certificate, registry
//! and evaluator identities, and the certificate is bound to its exact expected
//! type — never to a caller's theorem-name string or a Boolean approval. A stale
//! certificate, a wrong-type candidate, a vacuous candidate and a candidate whose
//! certificate was altered after issue are refused with a typed [`Refusal`], and
//! only a candidate that passes is appended to the registry.
//!
//! Partiality: [`Registry::promote`] returns `Result<Registered, Refusal>`; every
//! refusal names the identity or mismatch that caused it.

use sha2::{Digest, Sha256};

/// SHA-256 lowercase hex digest over `bytes`, matching the repository's
/// provenance encoding (`tools/corpus_review/check_repair_provenance.py`).
pub fn digest(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let out = hasher.finalize();
    let mut hex = String::with_capacity(out.len() * 2);
    for byte in out {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Component/port kinds from the strategy grammar
/// (`docs/VERIFIED-RECOVERY-ENGINE.md` §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PortType {
    Fetch,
    DirectConversion,
    SupportedHydration,
    SelectedOpenApiRecovery,
    RuntimeExecution,
    Readiness,
    FrameTraversal,
    ContentAdmission,
    Render,
}

impl PortType {
    /// Stable tag used in identity digests.
    pub fn tag(self) -> &'static str {
        match self {
            PortType::Fetch => "fetch",
            PortType::DirectConversion => "direct_conversion",
            PortType::SupportedHydration => "supported_hydration",
            PortType::SelectedOpenApiRecovery => "selected_openapi_recovery",
            PortType::RuntimeExecution => "runtime_execution",
            PortType::Readiness => "readiness",
            PortType::FrameTraversal => "frame_traversal",
            PortType::ContentAdmission => "content_admission",
            PortType::Render => "render",
        }
    }
}

/// One reachable witness supplied with a certificate (F3 terminal classes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WitnessCase {
    /// A reachable case where the candidate is accepted.
    Acceptance { case: u32 },
    /// A reachable case where the candidate explicitly refuses.
    Refusal { case: u32 },
}

/// The identities the registry currently binds against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryIdentity {
    pub source: String,
    pub extraction: String,
    /// Digest over the pins and every registered entry; moves on promotion.
    pub registry: String,
    pub evaluator: String,
}

/// Identities recorded on a certificate at issue time. `certificate` is the
/// content digest over the statement and witness cases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CertificateIdentity {
    pub source: String,
    pub extraction: String,
    pub registry: String,
    pub evaluator: String,
    pub certificate: String,
}

/// A checked certificate as presented by a candidate. `theorem_name` is
/// diagnostic only: admission never trusts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Certificate {
    pub theorem_name: String,
    pub statement: PortType,
    pub identities: CertificateIdentity,
    pub witness: Vec<WitnessCase>,
}

/// A candidate component seeking admission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub component: String,
    pub declared: PortType,
    pub certificate: Certificate,
}

/// A promoted registry entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registered {
    pub component: String,
    pub port: PortType,
    /// Content digest of the certificate that admitted it.
    pub certificate: String,
    pub witness_cases: usize,
}

/// Why a candidate did not promote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A bound identity no longer equals the current registry's.
    StaleCertificate {
        identity: &'static str,
        bound: String,
        current: String,
    },
    /// The certificate digest does not match its own statement/witness content.
    CertificateIdentityMismatch { bound: String, computed: String },
    /// The candidate declares a different statement type than its certificate.
    WrongType {
        declared: PortType,
        certified: PortType,
    },
    /// The certificate carries no reachable witness case.
    VacuousWitness { component: String },
    /// The component already exists in the promotion corpus.
    DuplicateComponent { component: String },
}

/// Content digest over a certificate's statement and witness; the theorem-name
/// string is deliberately excluded.
pub fn certificate_digest(statement: PortType, witness: &[WitnessCase]) -> String {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(statement.tag().as_bytes());
    for case in witness {
        match case {
            WitnessCase::Acceptance { case } => {
                bytes.extend_from_slice(b"|acc:");
                bytes.extend_from_slice(case.to_string().as_bytes());
            }
            WitnessCase::Refusal { case } => {
                bytes.extend_from_slice(b"|ref:");
                bytes.extend_from_slice(case.to_string().as_bytes());
            }
        }
    }
    digest(&bytes)
}

/// The protected promotion corpus: current identities plus accepted entries.
///
/// The candidate cannot edit this registry, the pinned identities, or the
/// checker; [`Registry::promote`] re-verifies every binding on each call.
pub struct Registry {
    identity: RegistryIdentity,
    entries: Vec<Registered>,
}

impl Registry {
    /// Pin the current source, extraction and evaluator identities.
    pub fn new(source: &[u8], extraction: &[u8], evaluator: &str) -> Self {
        let mut registry = Registry {
            identity: RegistryIdentity {
                source: digest(source),
                extraction: digest(extraction),
                registry: String::new(),
                evaluator: digest(evaluator.as_bytes()),
            },
            entries: Vec::new(),
        };
        registry.recompute_registry_identity();
        registry
    }

    /// The identities admission currently binds against.
    pub fn identity(&self) -> &RegistryIdentity {
        &self.identity
    }

    /// Accepted entries, in promotion order.
    pub fn entries(&self) -> &[Registered] {
        &self.entries
    }

    /// Move the pinned source, extraction and evaluator identities; every
    /// certificate issued before this call becomes stale.
    pub fn rebind(&mut self, source: &[u8], extraction: &[u8], evaluator: &str) {
        self.identity.source = digest(source);
        self.identity.extraction = digest(extraction);
        self.identity.evaluator = digest(evaluator.as_bytes());
        self.recompute_registry_identity();
    }

    /// Issue a candidate certificate against the current identities. Only the
    /// checker/promotion path is expected to call this; the adapter re-verifies
    /// everything it returns.
    pub fn issue(
        &self,
        component: &str,
        statement: PortType,
        theorem_name: &str,
        witness: Vec<WitnessCase>,
    ) -> Candidate {
        Candidate {
            component: component.to_string(),
            declared: statement,
            certificate: Certificate {
                theorem_name: theorem_name.to_string(),
                statement,
                identities: CertificateIdentity {
                    source: self.identity.source.clone(),
                    extraction: self.identity.extraction.clone(),
                    registry: self.identity.registry.clone(),
                    evaluator: self.identity.evaluator.clone(),
                    certificate: certificate_digest(statement, &witness),
                },
                witness,
            },
        }
    }

    /// Promote `candidate` when every binding holds; otherwise refuse.
    ///
    /// O(e + w) time over `e` registered entries and `w` witness cases
    /// (duplicate scan plus certificate digest), O(1) auxiliary space.
    pub fn promote(&mut self, candidate: &Candidate) -> Result<Registered, Refusal> {
        if let Some(existing) = self
            .entries
            .iter()
            .find(|entry| entry.component == candidate.component)
        {
            return Err(Refusal::DuplicateComponent {
                component: existing.component.clone(),
            });
        }

        let certificate = &candidate.certificate;
        let computed = certificate_digest(certificate.statement, &certificate.witness);
        if computed != certificate.identities.certificate {
            return Err(Refusal::CertificateIdentityMismatch {
                bound: certificate.identities.certificate.clone(),
                computed,
            });
        }

        for (identity, bound, current) in [
            (
                "source",
                &certificate.identities.source,
                &self.identity.source,
            ),
            (
                "extraction",
                &certificate.identities.extraction,
                &self.identity.extraction,
            ),
            (
                "registry",
                &certificate.identities.registry,
                &self.identity.registry,
            ),
            (
                "evaluator",
                &certificate.identities.evaluator,
                &self.identity.evaluator,
            ),
        ] {
            if bound != current {
                return Err(Refusal::StaleCertificate {
                    identity,
                    bound: bound.clone(),
                    current: current.clone(),
                });
            }
        }

        if candidate.declared != certificate.statement {
            return Err(Refusal::WrongType {
                declared: candidate.declared,
                certified: certificate.statement,
            });
        }

        if certificate.witness.is_empty() {
            return Err(Refusal::VacuousWitness {
                component: candidate.component.clone(),
            });
        }

        let registered = Registered {
            component: candidate.component.clone(),
            port: certificate.statement,
            certificate: certificate.identities.certificate.clone(),
            witness_cases: certificate.witness.len(),
        };
        self.entries.push(registered.clone());
        self.recompute_registry_identity();
        Ok(registered)
    }

    /// Registry identity is the digest over the pins and every entry, so any
    /// promotion or rebind moves it and stales earlier certificates.
    fn recompute_registry_identity(&mut self) {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(self.identity.source.as_bytes());
        bytes.push(0x1f);
        bytes.extend_from_slice(self.identity.extraction.as_bytes());
        bytes.push(0x1f);
        bytes.extend_from_slice(self.identity.evaluator.as_bytes());
        for entry in &self.entries {
            bytes.push(0x1f);
            bytes.extend_from_slice(entry.component.as_bytes());
            bytes.push(0x1e);
            bytes.extend_from_slice(entry.port.tag().as_bytes());
            bytes.push(0x1e);
            bytes.extend_from_slice(entry.certificate.as_bytes());
        }
        self.identity.registry = digest(&bytes);
    }
}
