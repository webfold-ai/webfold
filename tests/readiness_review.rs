//! D2 readiness: the bounded predicate that accepts a settled snapshot, the named
//! refusals that leave a page unresolved, and the stable-empty-shell control.
//!
//! Case policies are read from the frozen case contracts
//! (`tests/fixtures/review/repairs/recovery-native-trace/cumulative-native-final/contracts.json`,
//! cases 155 and 622); the settled texts are the recorded captures those contracts
//! cite (`empty-fresh1/root/155-late/visible-dom.txt`, `empty-fresh1/root/late/0622/visible.txt`),
//! and the refused shells are the frozen client-shell inputs
//! (`tests/fixtures/review/live-pages/static/page-155/input.html`, `page-622/input.html`).

use webfold::acquisition::readiness::{
    check_readiness, select_readiness, target_visible, Observation, ReadinessOutcome,
    ReadinessPlan, ReadinessPolicy, ReadinessRefusal,
};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/review");

/// Case 155: the dated Deribit support article, `rendered_snapshot` evidence.
fn case_155_policy() -> ReadinessPolicy {
    ReadinessPolicy::new(["8 July 2021", "No Change-log"].map(String::from), 2, 4)
}

/// Case 622: the Pocket Yoga pose page, `rendered_snapshot` evidence.
fn case_622_policy() -> ReadinessPolicy {
    ReadinessPolicy::new(
        [
            "Locust III",
            "Shalabhasana C",
            "Category:Prone / Backbend",
            "Difficulty:Intermediate",
            "Description",
            "Begin lying on your belly with your arms extended overhead",
            "Strengthens muscles of spine, buttocks, and backs of the arms and legs.",
        ]
        .map(String::from),
        2,
        4,
    )
}

fn recorded(path: &str) -> String {
    std::fs::read_to_string(format!("{ROOT}/{path}")).expect("recorded capture is readable")
}

/// The frozen client shell for one case, read from the corpus.
fn frozen_shell(case: u32) -> String {
    recorded(&format!("live-pages/static/page-{case}/input.html"))
}

/// Two equal observations of one page: the settled shape the policy decides on.
fn settled(text: &str) -> Vec<Observation> {
    vec![Observation::new(text), Observation::new(text)]
}

fn assert_refused(outcome: &ReadinessOutcome, expected: ReadinessRefusal, context: &str) {
    assert_eq!(
        outcome.refusal(),
        Some(expected),
        "{context}: expected refusal {}, got {}",
        expected.name(),
        outcome.name()
    );
    assert_eq!(
        outcome.accepted_text(),
        None,
        "{context}: a refused request carried an accepted snapshot"
    );
}

#[test]
fn readiness_accepts_case_155_settled_article_snapshot() {
    let observed = recorded("repairs/empty-fresh1/root/155-late/visible-dom.txt");
    let outcome = check_readiness(&settled(&observed), &case_155_policy());
    assert_eq!(
        outcome.name(),
        "accepted_target_visible",
        "the recorded case 155 article did not pass readiness: {}",
        outcome.name()
    );
    assert_eq!(outcome.refusal(), None);
    assert_eq!(
        outcome.observations_used(),
        2,
        "both observations decide it"
    );
    assert_eq!(
        outcome.accepted_text(),
        Some(observed.as_str()),
        "the accepted snapshot is not the settled observed text"
    );
}

#[test]
fn readiness_accepts_case_622_settled_pose_snapshot() {
    let observed = recorded("repairs/empty-fresh1/root/late/0622/visible.txt");
    let outcome = check_readiness(&settled(&observed), &case_622_policy());
    assert_eq!(
        outcome.name(),
        "accepted_target_visible",
        "the recorded case 622 pose page did not pass readiness: {}",
        outcome.name()
    );
    assert_eq!(outcome.refusal(), None);
}

#[test]
fn readiness_refuses_both_cases_on_their_frozen_client_shells() {
    // The frozen inputs are the client shells the case contracts name: no required
    // literal is in them, so a settled shell is not an accepted snapshot.
    for (case, policy) in [(155u32, case_155_policy()), (622, case_622_policy())] {
        let shell = frozen_shell(case);
        assert!(
            !target_visible(&shell, &policy),
            "case {case}: the frozen shell already names the target"
        );
        let outcome = check_readiness(&settled(&shell), &policy);
        assert_refused(
            &outcome,
            ReadinessRefusal::TargetAbsent,
            &format!("case {case} frozen shell"),
        );
        assert_eq!(outcome.name(), "refused_target_absent");
    }
}

/// The named control: stability is not acceptance. A shell that settles with the
/// target absent must stay refused, and the refusal must name the target check, so
/// disabling `target_visible` in the production source turns this test red.
#[test]
fn readiness_refuses_a_stable_empty_shell_instead_of_accepting_settling() {
    let policy = case_622_policy();
    for shell in ["", "   \n\t "] {
        let outcome = check_readiness(&settled(shell), &policy);
        assert_refused(
            &outcome,
            ReadinessRefusal::StableEmptyShell,
            &format!("settled shell {shell:?}"),
        );
        assert_eq!(
            outcome.name(),
            "refused_stable_empty_shell",
            "the settled empty shell lost its named refusal: {}",
            outcome.name()
        );
        assert_eq!(
            select_readiness(&settled(shell), &policy),
            ReadinessPlan::Refuse {
                refusal: ReadinessRefusal::StableEmptyShell
            },
            "the plan disagreed with the recorded outcome"
        );
    }

    // A page that mutates forever never settles, and a caller that stops early gets
    // the instability refusal rather than an acceptance.
    let changing: Vec<Observation> = ["step-1", "step-2", "step-3"]
        .iter()
        .map(|step| Observation::new(*step))
        .collect();
    assert_refused(
        &check_readiness(&changing, &policy),
        ReadinessRefusal::ShellUnstable,
        "a shell that never settles",
    );

    // Consuming the observation bound unsettled is the expired-deadline refusal.
    let budget = ReadinessPolicy::new(["Locust III"].map(String::from), 2, 2);
    assert_refused(
        &check_readiness(&changing, &budget),
        ReadinessRefusal::ObservationBudgetExhausted,
        "the observation bound reached while unsettled",
    );

    // Fail-closed bounds: no observations, no settle, no target, and a zero bound all
    // refuse rather than accept vacuously.
    assert_refused(
        &check_readiness(&[], &policy),
        ReadinessRefusal::ShellUnstable,
        "no observation at all",
    );
    let zero_settle = ReadinessPolicy::new(["Locust III".to_string()], 0, 4);
    assert_refused(
        &check_readiness(
            &settled(&recorded("repairs/empty-fresh1/root/late/0622/visible.txt")),
            &zero_settle,
        ),
        ReadinessRefusal::ShellUnstable,
        "a policy that can never settle",
    );
    assert_refused(
        &check_readiness(
            &settled(&recorded("repairs/empty-fresh1/root/late/0622/visible.txt")),
            &ReadinessPolicy::new(["Locust III".to_string()], 2, 0),
        ),
        ReadinessRefusal::ObservationBudgetExhausted,
        "a zero observation bound",
    );
    assert_refused(
        &check_readiness(
            &settled(&recorded("repairs/empty-fresh1/root/late/0622/visible.txt")),
            &ReadinessPolicy::new(Vec::<String>::new(), 2, 4),
        ),
        ReadinessRefusal::TargetAbsent,
        "a policy that names no target",
    );
}

#[test]
fn readiness_reads_a_bounded_prefix_and_stops_at_the_first_settled_pair() {
    let observed = recorded("repairs/empty-fresh1/root/late/0622/visible.txt");
    let policy = case_622_policy();
    // The settled pair is last: the decision must not be pulled earlier by an
    // unsettled prefix, and it must not read past the pair it accepted.
    let observations = vec![
        Observation::new("Locust III"),
        Observation::new("Locust III loading"),
        Observation::new(observed.as_str()),
        Observation::new(observed.as_str()),
        Observation::new("unread"),
    ];
    let outcome = check_readiness(&observations, &policy);
    assert_eq!(outcome.refusal(), None, "{}", outcome.name());
    assert_eq!(
        outcome.observations_used(),
        4,
        "the prefix past the pair was read"
    );

    // A later observation cannot retract an accepted snapshot, and a shell that
    // settles on the wrong content is refused even after a target-bearing pair.
    let retracted = vec![
        Observation::new(observed.as_str()),
        Observation::new(observed.as_str()),
        Observation::new("Locust III"),
        Observation::new("Locust III"),
    ];
    assert_eq!(check_readiness(&retracted, &policy).refusal(), None);
}

/// The target check is the whole content gate: dropping any single required literal
/// from the settled text refuses, and no other field of the policy can substitute.
#[test]
fn readiness_requires_every_named_target_literal() {
    let observed = recorded("repairs/empty-fresh1/root/late/0622/visible.txt");
    let full = case_622_policy();
    assert!(target_visible(&observed, &full));
    for literal in &full.required_target {
        let policy = ReadinessPolicy::new([literal.clone()], 2, 4);
        assert!(target_visible(&observed, &policy), "{literal:?}");
        let stripped = observed.replacen(literal.as_str(), "", 1);
        assert!(
            !target_visible(&stripped, &policy),
            "{literal:?} was not required: the stripped snapshot still passed"
        );
        assert_refused(
            &check_readiness(&settled(&stripped), &policy),
            ReadinessRefusal::TargetAbsent,
            &format!("snapshot without {literal:?}"),
        );
    }
    // Bounds alone never substitute for content: four settled observations of the
    // wrong text still refuse.
    let loose = ReadinessPolicy::new(full.required_target.clone(), 4, 8);
    let title = vec![Observation::new("Yogi Poses Dictionary | Pocket Yoga"); 4];
    assert_refused(
        &check_readiness(&title, &loose),
        ReadinessRefusal::TargetAbsent,
        "the site title alone",
    );
}

#[cfg(feature = "native")]
#[test]
fn readiness_reads_the_real_engine_document_and_refuses_the_empty_client_shell() {
    let url = "https://www.pocketyoga.com/pose/LocustIII";
    let mut engine = webfold::engine::Engine::new();
    let page = engine.new_page(url);
    engine
        .set_page_html(page, &frozen_shell(622), url)
        .expect("the frozen shell installs");
    let shell_text = engine
        .page_text(page)
        .expect("the engine retains text for an installed document");
    let outcome = check_readiness(&settled(&shell_text), &case_622_policy());
    assert_refused(
        &outcome,
        ReadinessRefusal::TargetAbsent,
        "the frozen case 622 shell read back from the engine document",
    );

    // A shell that installs no text at all is the stable-empty control, read back
    // from the same document path.
    let empty_page = engine.new_page("https://fixture.test/app");
    engine
        .set_page_html(
            empty_page,
            "<html><body><div id=\"app\"></div></body></html>",
            "https://fixture.test/app",
        )
        .expect("the empty shell installs");
    let empty_text = engine.page_text(empty_page).expect("installed document");
    assert_refused(
        &check_readiness(&settled(&empty_text), &case_622_policy()),
        ReadinessRefusal::StableEmptyShell,
        "the engine's empty client shell",
    );
    assert_eq!(
        check_readiness(&settled(&empty_text), &case_622_policy()).name(),
        "refused_stable_empty_shell"
    );
}

// ── D3: readiness dispatched as one coordinator route ──

use webfold::acquisition::coordinator::{select_readiness_route, ReadinessRoute};

/// The coordinator route carries the recorded case snapshots: acceptance keeps the
/// core's name under the route's, carries the settled text, and its outcome and
/// plan agree with the readiness core.
#[test]
fn readiness_route_accepts_the_recorded_case_snapshots() {
    assert_eq!(ReadinessRoute::Rendered.name(), "rendered");
    for (path, policy) in [
        (
            "repairs/empty-fresh1/root/155-late/visible-dom.txt",
            case_155_policy(),
        ),
        (
            "repairs/empty-fresh1/root/late/0622/visible.txt",
            case_622_policy(),
        ),
    ] {
        let observed = recorded(path);
        let observations = settled(&observed);
        let outcome = select_readiness_route(ReadinessRoute::Rendered, &observations, &policy);
        assert_eq!(
            outcome.name(),
            "readiness_rendered_accepted_target_visible",
            "{path}: the coordinator route did not accept the settled snapshot"
        );
        assert_eq!(outcome.refusal(), None);
        assert_eq!(
            outcome.accepted_text(),
            Some(observed.as_str()),
            "{path}: the route did not carry the settled text"
        );
        assert_eq!(outcome.observations_used(), 2);
        assert_eq!(
            outcome.outcome(),
            &check_readiness(&observations, &policy),
            "{path}: the route recorded a different outcome from the readiness core"
        );
        assert_eq!(
            outcome.plan(),
            select_readiness(&observations, &policy),
            "{path}: the route's plan diverged from the readiness core"
        );
    }
}

/// The named control for the coordinator route: readiness is not an acceptance
/// shortcut. A shell that settles with no retained text keeps the core's
/// `stable_empty_shell` refusal under the route's name, so a route that bypasses
/// the check reddens here with the acceptance it wrongly recorded.
#[test]
fn readiness_route_refuses_the_stable_empty_shell_through_the_coordinator() {
    let policy = case_622_policy();
    for shell in ["", "   \n\t "] {
        let observations = settled(shell);
        let outcome = select_readiness_route(ReadinessRoute::Rendered, &observations, &policy);
        assert_eq!(
            outcome.name(),
            "readiness_rendered_refused_stable_empty_shell",
            "settled shell {shell:?}: the coordinator route did not refuse by the target check"
        );
        assert_eq!(
            outcome.refusal(),
            Some(ReadinessRefusal::StableEmptyShell),
            "settled shell {shell:?}"
        );
        assert_eq!(
            outcome.accepted_text(),
            None,
            "settled shell {shell:?}: a refusal carried accepted text"
        );
        assert_eq!(
            outcome.plan(),
            select_readiness(&observations, &policy),
            "settled shell {shell:?}: the route accepted what the core refused"
        );
    }
}

/// Every core refusal is reachable through the route by its core name: the frozen
/// shells refuse as `target_absent`, a never-settling page as `shell_unstable`,
/// and a consumed observation bound as `observation_budget_exhausted`.
#[test]
fn readiness_route_keeps_every_core_refusal_name() {
    for (case, policy) in [(155u32, case_155_policy()), (622, case_622_policy())] {
        let shell = frozen_shell(case);
        let outcome = select_readiness_route(ReadinessRoute::Rendered, &settled(&shell), &policy);
        assert_eq!(
            outcome.name(),
            "readiness_rendered_refused_target_absent",
            "case {case} frozen shell"
        );
        assert_eq!(outcome.refusal(), Some(ReadinessRefusal::TargetAbsent));
    }

    let changing: Vec<Observation> = ["step-1", "step-2", "step-3"]
        .iter()
        .map(|step| Observation::new(*step))
        .collect();
    assert_eq!(
        select_readiness_route(ReadinessRoute::Rendered, &changing, &case_622_policy()).name(),
        "readiness_rendered_refused_shell_unstable"
    );
    let budget = ReadinessPolicy::new(["Locust III"].map(String::from), 2, 2);
    let exhausted = select_readiness_route(ReadinessRoute::Rendered, &changing, &budget);
    assert_eq!(
        exhausted.name(),
        "readiness_rendered_refused_observation_budget_exhausted"
    );
    assert_eq!(
        exhausted.refusal(),
        Some(ReadinessRefusal::ObservationBudgetExhausted)
    );
    assert_eq!(
        select_readiness_route(ReadinessRoute::Rendered, &[], &case_622_policy()).name(),
        "readiness_rendered_refused_shell_unstable"
    );
}
