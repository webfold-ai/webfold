//! Focused promotion-admission review (`docs/VERIFIED-RECOVERY-ENGINE.md` §4, task F4).
//!
//! Each refusal fixture constructs a candidate that must not promote and pins the
//! exact typed diagnostic. The fixtures were written before the refusal checks
//! existed and were observed failing against the pass-through `promote`; the
//! negative control then disables one refusal in a throwaway copy and this target
//! must redden on the named test (see the task receipt).

use webfold::promotion::{certificate_digest, PortType, Refusal, Registry, WitnessCase};

fn registry() -> Registry {
    Registry::new(b"source-set-v1", b"extraction-v1", "evaluator-v1")
}

fn acceptance(case: u32) -> WitnessCase {
    WitnessCase::Acceptance { case }
}

#[test]
fn promotion_accepts_current_certificate_with_matching_type_and_witness() {
    let mut registry = registry();
    let candidate = registry.issue(
        "fetch-native",
        PortType::Fetch,
        "acquisition_budget_reservation",
        vec![acceptance(977), WitnessCase::Refusal { case: 155 }],
    );
    let before = registry.identity().registry.clone();
    let promoted = registry
        .promote(&candidate)
        .expect("a current certificate with matching type and witness must promote");
    assert_eq!(promoted.component, "fetch-native");
    assert_eq!(promoted.port, PortType::Fetch);
    assert_eq!(promoted.witness_cases, 2);
    assert_eq!(
        promoted.certificate,
        candidate.certificate.identities.certificate
    );
    assert_eq!(registry.entries(), &[promoted]);
    assert_ne!(
        registry.identity().registry,
        before,
        "promotion must move the registry identity"
    );
}

#[test]
fn promotion_refuses_stale_certificate_after_source_rebind() {
    let mut registry = registry();
    let stale = registry.issue("fetch-native", PortType::Fetch, "t", vec![acceptance(1)]);
    registry.rebind(b"source-set-v2", b"extraction-v1", "evaluator-v1");
    match registry.promote(&stale) {
        Err(Refusal::StaleCertificate {
            identity,
            bound,
            current,
        }) => {
            assert_eq!(identity, "source", "the moved identity must be named");
            assert_eq!(bound, stale.certificate.identities.source);
            assert_eq!(current, registry.identity().source);
            assert_ne!(bound, current);
        }
        other => panic!("stale source certificate promoted or refused wrongly: {other:?}"),
    }
    assert!(
        registry.entries().is_empty(),
        "a refusal must not append an entry"
    );
}

#[test]
fn promotion_refuses_stale_certificate_after_registry_moves() {
    let mut registry = registry();
    let stale = registry.issue("fetch-native", PortType::Fetch, "t", vec![acceptance(1)]);
    let live = registry.issue("render-md", PortType::Render, "t2", vec![acceptance(2)]);
    registry
        .promote(&live)
        .expect("live candidate must promote");
    let current = registry.identity().registry.clone();
    assert_eq!(
        registry.promote(&stale),
        Err(Refusal::StaleCertificate {
            identity: "registry",
            bound: stale.certificate.identities.registry.clone(),
            current,
        })
    );
    assert_eq!(
        registry.entries().len(),
        1,
        "only the live candidate is registered"
    );
}

#[test]
fn promotion_refuses_wrong_type_candidate_with_matching_theorem_name() {
    let mut registry = registry();
    let mut candidate = registry.issue(
        "conversion",
        PortType::DirectConversion,
        "ordered_emission",
        vec![acceptance(7)],
    );
    candidate.declared = PortType::Render;
    assert_eq!(
        registry.promote(&candidate),
        Err(Refusal::WrongType {
            declared: PortType::Render,
            certified: PortType::DirectConversion,
        })
    );
    // The matching theorem-name string does not change the verdict: the check is
    // on the exact statement type, not on the caller's label.
    assert_eq!(candidate.certificate.theorem_name, "ordered_emission");
    assert!(registry.entries().is_empty());
}

#[test]
fn promotion_refuses_vacuous_candidate_with_empty_witness() {
    let mut registry = registry();
    let candidate = registry.issue("render-md", PortType::Render, "render_ordered", Vec::new());
    assert!(candidate.certificate.witness.is_empty());
    assert_eq!(
        registry.promote(&candidate),
        Err(Refusal::VacuousWitness {
            component: "render-md".to_string(),
        })
    );
    assert!(registry.entries().is_empty());
}

#[test]
fn promotion_refuses_certificate_altered_after_issue() {
    let mut registry = registry();
    let mut candidate = registry.issue(
        "render-md",
        PortType::Render,
        "render_ordered",
        vec![acceptance(1)],
    );
    candidate.certificate.witness.push(acceptance(2));
    let declared_digest = candidate.certificate.identities.certificate.clone();
    let recomputed = certificate_digest(
        candidate.certificate.statement,
        &candidate.certificate.witness,
    );
    match registry.promote(&candidate) {
        Err(Refusal::CertificateIdentityMismatch { bound, computed }) => {
            assert_eq!(bound, declared_digest);
            assert_eq!(computed, recomputed);
            assert_ne!(bound, computed);
        }
        other => panic!("altered certificate promoted or refused wrongly: {other:?}"),
    }
    assert!(registry.entries().is_empty());
}

#[test]
fn promotion_refuses_duplicate_component() {
    let mut registry = registry();
    let first = registry.issue("fetch-native", PortType::Fetch, "t", vec![acceptance(1)]);
    registry.promote(&first).expect("first promotion must pass");
    let again = registry.issue("fetch-native", PortType::Fetch, "t", vec![acceptance(1)]);
    assert_eq!(
        registry.promote(&again),
        Err(Refusal::DuplicateComponent {
            component: "fetch-native".to_string(),
        })
    );
    assert_eq!(registry.entries().len(), 1);
}
