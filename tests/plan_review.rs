//! F1 typed plans: the registered component grammar, its port and effect
//! contracts, the finite plan bounds, and the graph validator's named refusals
//! for wrong port wiring, duplicated effect tokens, cycles and over-bound plans.
//!
//! Every fixture below is the validator's real input; the plan types live in
//! `webfold::acquisition::plan`. The negative control for the whole file is
//! `plan_review_refuses_a_wrong_port_wiring`: removing the wiring check from
//! `check_plan` in a throwaway copy turns that test red at its own diagnostic.

use webfold::acquisition::plan::{
    check_plan, CheckedPlan, Component, Effect, Plan, PlanEdge, PlanNode, PlanPolicy, PlanRefusal,
    PortKind,
};

/// The positive registered chain: Fetch -> DirectConversion -> ContentAdmission -> Render.
fn registered_chain() -> Plan {
    Plan {
        nodes: vec![
            PlanNode::new("fetch", Component::Fetch)
                .granting(Effect::Network, "net-1")
                .granting(Effect::Budget, "res-1"),
            PlanNode::new("convert", Component::DirectConversion)
                .granting(Effect::Pure, "capture-1"),
            PlanNode::new("admit", Component::ContentAdmission).granting(Effect::Pure, "capture-1"),
            PlanNode::new("render", Component::Render),
        ],
        edges: vec![
            PlanEdge::new("fetch", "convert"),
            PlanEdge::new("convert", "admit"),
            PlanEdge::new("admit", "render"),
        ],
    }
}

/// Assert one named refusal, with the name in the message so a red run attributes it.
fn assert_plan_refused(
    result: Result<CheckedPlan, PlanRefusal>,
    expected: PlanRefusal,
    what: &str,
) {
    match result {
        Ok(checked) => panic!(
            "{what}: expected refusal {}, got a validated plan with {} nodes",
            expected.name(),
            checked.nodes.len()
        ),
        Err(refusal) => assert_eq!(
            refusal,
            expected,
            "{what}: expected refusal {}, got {}",
            expected.name(),
            refusal.name()
        ),
    }
}

/// The registered straight-line strategy is admitted, in a topological order.
#[test]
fn plan_review_accepts_the_registered_fetch_to_render_strategy() {
    let checked = check_plan(&registered_chain(), &PlanPolicy::new(8, 8))
        .expect("the registered chain is typed, acyclic and within bounds");
    assert_eq!(checked.nodes.len(), 4, "the chain retains every node");
    assert_eq!(checked.edges.len(), 3, "the chain retains every edge");
    let position = |id: &str| {
        checked
            .order
            .iter()
            .position(|candidate| candidate == id)
            .unwrap_or_else(|| panic!("{id} is absent from the validated order"))
    };
    assert!(
        position("fetch") < position("convert")
            && position("convert") < position("admit")
            && position("admit") < position("render"),
        "the validated order is not topological: {:?}",
        checked.order
    );
    assert_eq!(
        checked.node("fetch").map(|node| node.component),
        Some(Component::Fetch),
        "the validated plan lost the fetch node"
    );
}

/// A pure conversion token is shareable: the same immutable capture under the
/// same policy may be named by two nodes, per the graph-sharing rule.
#[test]
fn plan_review_permits_a_shared_pure_conversion_grant() {
    let plan = Plan {
        nodes: vec![
            PlanNode::new("convert-a", Component::DirectConversion)
                .granting(Effect::Pure, "capture-1"),
            PlanNode::new("convert-b", Component::DirectConversion)
                .granting(Effect::Pure, "capture-1"),
        ],
        edges: Vec::new(),
    };
    check_plan(&plan, &PlanPolicy::new(4, 4))
        .expect("one immutable capture may be converted by two pure nodes");
}

/// The mandatory wrong-port case: a source output kind that is not the target's
/// registered input kind must reject, never pass as a wired edge.
#[test]
fn plan_review_refuses_a_wrong_port_wiring() {
    let plan = Plan {
        nodes: vec![
            PlanNode::new("convert", Component::DirectConversion),
            PlanNode::new("render", Component::Render),
        ],
        edges: vec![PlanEdge::new("convert", "render")],
    };
    assert_plan_refused(
        check_plan(&plan, &PlanPolicy::new(4, 4)),
        PlanRefusal::WrongPortWiring,
        "an ordered-blocks output wired into an admitted-blocks input",
    );
}

/// The mandatory effect-duplication case: one non-shareable budget token consumed
/// by two nodes must reject, even though both fetches are otherwise registered.
#[test]
fn plan_review_refuses_a_duplicated_effect_token() {
    let plan = Plan {
        nodes: vec![
            PlanNode::new("fetch-a", Component::Fetch)
                .granting(Effect::Network, "net-1")
                .granting(Effect::Budget, "res-1"),
            PlanNode::new("fetch-b", Component::Fetch)
                .granting(Effect::Network, "net-2")
                .granting(Effect::Budget, "res-1"),
        ],
        edges: Vec::new(),
    };
    assert_plan_refused(
        check_plan(&plan, &PlanPolicy::new(4, 4)),
        PlanRefusal::EffectDuplicated,
        "one budget reservation spent by two fetch nodes",
    );
}

/// A cycle cannot be a plan edge: loops are the coordinator's explicit fuel.
#[test]
fn plan_review_refuses_a_cyclic_plan() {
    let runtime = |id: &str, dom: &str, budget: &str| {
        PlanNode::new(id, Component::RuntimeExecution)
            .granting(Effect::MutableDom, dom)
            .granting(Effect::Budget, budget)
    };
    let plan = Plan {
        nodes: vec![
            runtime("first", "dom-1", "res-1"),
            runtime("second", "dom-2", "res-2"),
        ],
        edges: vec![
            PlanEdge::new("first", "second"),
            PlanEdge::new("second", "first"),
        ],
    };
    assert_plan_refused(
        check_plan(&plan, &PlanPolicy::new(4, 4)),
        PlanRefusal::PlanCycle,
        "two runtime executions forming a cycle",
    );
}

/// A node wired to itself is the smallest cycle and must reject.
#[test]
fn plan_review_refuses_a_self_looping_node() {
    let plan = Plan {
        nodes: vec![PlanNode::new("first", Component::RuntimeExecution)
            .granting(Effect::MutableDom, "dom-1")
            .granting(Effect::Budget, "res-1")],
        edges: vec![PlanEdge::new("first", "first")],
    };
    assert_plan_refused(
        check_plan(&plan, &PlanPolicy::new(4, 4)),
        PlanRefusal::PlanCycle,
        "a runtime node wired to itself",
    );
}

/// An effectful registered component with a declared effect and no grant must
/// reject: no network action executes without its reservation.
#[test]
fn plan_review_refuses_an_effectful_node_without_its_grant() {
    let plan = Plan {
        nodes: vec![PlanNode::new("fetch", Component::Fetch).granting(Effect::Network, "net-1")],
        edges: Vec::new(),
    };
    assert_plan_refused(
        check_plan(&plan, &PlanPolicy::new(4, 4)),
        PlanRefusal::MissingEffectGrant,
        "a fetch with a network grant but no budget reservation",
    );
}

/// A grant the component does not declare is extra authority, not an optional
/// capability, and must reject.
#[test]
fn plan_review_refuses_an_undeclared_effect_grant() {
    let plan = Plan {
        nodes: vec![PlanNode::new("convert", Component::DirectConversion)
            .granting(Effect::Network, "net-1")],
        edges: Vec::new(),
    };
    assert_plan_refused(
        check_plan(&plan, &PlanPolicy::new(4, 4)),
        PlanRefusal::UndeclaredEffect,
        "a direct conversion node granted a network effect",
    );
}

/// The finite bounds fail closed: an over-bound plan and a zero-bound policy
/// both refuse rather than run unbounded.
#[test]
fn plan_review_refuses_a_plan_beyond_its_finite_bounds() {
    assert_plan_refused(
        check_plan(&registered_chain(), &PlanPolicy::new(3, 8)),
        PlanRefusal::NodeBudgetExceeded,
        "a four-node chain under a three-node bound",
    );
    assert_plan_refused(
        check_plan(&registered_chain(), &PlanPolicy::new(8, 2)),
        PlanRefusal::EdgeBudgetExceeded,
        "a three-edge chain under a two-edge bound",
    );
    assert_plan_refused(
        check_plan(&registered_chain(), &PlanPolicy::new(0, 0)),
        PlanRefusal::NodeBudgetExceeded,
        "a zero-bound policy admits no plan",
    );
}

/// An empty plan has no executing node and is refused by name.
#[test]
fn plan_review_refuses_an_empty_plan() {
    assert_plan_refused(
        check_plan(&Plan::default(), &PlanPolicy::new(8, 8)),
        PlanRefusal::EmptyPlan,
        "a plan with no nodes",
    );
}

/// Node identities are unique and every edge endpoint must exist.
#[test]
fn plan_review_refuses_duplicate_and_unknown_node_identities() {
    let duplicate = Plan {
        nodes: vec![
            PlanNode::new("same", Component::Render),
            PlanNode::new("same", Component::Render),
        ],
        edges: Vec::new(),
    };
    assert_plan_refused(
        check_plan(&duplicate, &PlanPolicy::new(4, 4)),
        PlanRefusal::DuplicateNode,
        "two nodes sharing one id",
    );
    let unknown = Plan {
        nodes: vec![PlanNode::new("render", Component::Render)],
        edges: vec![PlanEdge::new("absent", "render")],
    };
    assert_plan_refused(
        check_plan(&unknown, &PlanPolicy::new(4, 4)),
        PlanRefusal::UnknownNode,
        "an edge from a node the plan does not declare",
    );
}

/// Every registered component resolves to registered port kinds and registered
/// effects; the registry is the authority the validator reads.
#[test]
fn plan_review_registers_every_component_with_typed_ports_and_declared_effects() {
    assert_eq!(Component::ALL.len(), 9, "nine components are registered");
    assert_eq!(Effect::ALL.len(), 6, "six effects are registered");
    assert_eq!(
        PortKind::ALL.len(),
        14,
        "fourteen port kinds are registered"
    );
    for component in Component::ALL {
        let registration = component.registration();
        assert!(
            PortKind::ALL.contains(&registration.input),
            "{} declares an unregistered input kind",
            component.name()
        );
        assert!(
            PortKind::ALL.contains(&registration.output),
            "{} declares an unregistered output kind",
            component.name()
        );
        for effect in registration
            .required
            .iter()
            .chain(registration.optional.iter())
        {
            assert!(
                Effect::ALL.contains(effect),
                "{} declares an unregistered effect {}",
                component.name(),
                effect.name()
            );
        }
    }
    assert_eq!(
        Component::Fetch.registration().required,
        &[Effect::Network, Effect::Budget],
        "fetch's declared effects changed without this test"
    );
    let mut names: Vec<&str> = Component::ALL.iter().map(|c| c.name()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(
        names.len(),
        Component::ALL.len(),
        "component names are not unique"
    );
}
