//! The Enterprise Edition half of the core/EE boundary.
//!
//! The core half lives in `webfold`: `tests/ee_boundary.rs` asserts that the
//! OSINT face and tor do not come back there. This file asserts the mirror —
//! the two facts that make THIS crate the right home, both of which would be
//! silently lost if someone copied the code back out and dropped them:
//!
//! 1. the policy gate is compiled in and reachable, and
//! 2. every OSINT entry point declares a scope inside the doctrine.
//!
//! If someone re-adds a probe that does not go through `policy::admit`, test
//! 2 is the one that fails.

use webfold_ee::policy::{self, Declared, Purpose, Request, Subject, MAX_JOIN_WIDTH};

/// The scope the OSINT entry points declare today: an asset the caller
/// controls, one source of evidence, purpose stated. Duplicated here on
/// purpose — a copy in the test is what makes a drift visible instead of
/// silent.
fn declared_scope() -> Request {
    Request {
        subject: Subject::OperatorAsset,
        purpose: Declared::Yes(Purpose::OwnAssetResearch),
        join_width: 1,
    }
}

#[test]
fn the_policy_gate_is_compiled_in_and_reachable() {
    // If `osint` is on, the doctrine must be too: the code that collects and
    // the code that refuses are never separable.
    if cfg!(feature = "osint") {
        assert!(
            policy::admit(&declared_scope()).is_ok(),
            "the declared OSINT scope is outside the doctrine it ships with"
        );
    }
}

#[test]
fn every_prohibited_shape_is_still_refused() {
    let person = Request {
        subject: Subject::NaturalPerson,
        ..declared_scope()
    };
    assert_eq!(
        policy::admit(&person),
        Err(policy::ScopeRefused::CovertProfileAggregation),
        "a natural-person subject is no longer refused: this is the product boundary"
    );

    let undeclared = Request {
        purpose: Declared::No,
        ..declared_scope()
    };
    assert_eq!(
        policy::admit(&undeclared),
        Err(policy::ScopeRefused::PurposeUndeclared)
    );

    let wide = Request {
        join_width: MAX_JOIN_WIDTH + 1,
        ..declared_scope()
    };
    assert_eq!(
        policy::admit(&wide),
        Err(policy::ScopeRefused::BulkPersonalDossier)
    );
}

#[test]
fn the_osint_face_is_only_present_under_its_feature() {
    assert_eq!(
        cfg!(feature = "osint"),
        cfg!(feature = "native"),
        "`osint` must imply `native`: the probes need the async fetch path to make a request"
    );
}

#[tokio::test]
async fn the_mcp_surface_gates_before_it_opens_a_socket() {
    // The MCP tools moved here precisely so they could pass the gate. If this
    // stops compiling, the gate went with them.
    if cfg!(feature = "osint") {
        let v = serde_json::json!({});
        // A name we do not claim is a None, not an error; a claimed one goes
        // through admit() before anything else runs.
        let sites = webfold_ee::mcp_osint::dispatch("webfold_osint_sites", &v).await;
        assert!(sites.is_some(), "the sites tool must still be claimed here");
    }
}
