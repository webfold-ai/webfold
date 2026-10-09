//! Typed strategy plans: the finite typed graph of acquisition components, the
//! port kinds and effects each component registers, and the graph validator that
//! admits a plan inside its declared bounds or names the refusal.
//!
//! The grammar is §2 of `docs/VERIFIED-RECOVERY-ENGINE.md`: a plan is a directed
//! graph of registered components, each edge carries one port kind from the
//! source's registered output to the target's registered input, and effectful
//! components carry capability/budget grants. The validator checks, in order:
//! finite node/edge bounds, unique node ids, known edge endpoints, each node's
//! declared effect grants, non-duplication of non-shareable effect tokens, acyclicity,
//! and port wiring. Every check fails closed: an empty plan is refused and a zero
//! policy bound admits nothing.
//!
//! | check | refusal | what it stops |
//! |---|---|---|
//! | plan non-empty | `empty_plan` | a plan with no executing node |
//! | finite bounds | `node_budget_exceeded`, `edge_budget_exceeded` | a graph past the policy's node/edge bound |
//! | node identity | `duplicate_node`, `unknown_node` | a repeated node id or an edge to an absent node |
//! | effect grants | `undeclared_effect`, `missing_effect_grant` | a grant the component does not declare, or a declared required effect with no grant |
//! | token identity | `effect_duplicated` | one non-shareable token consumed by two nodes |
//! | acyclicity | `plan_cycle` | a self-loop or cycle (loops are the coordinator's explicit fuel, not a plan edge) |
//! | port wiring | `wrong_port_wiring` | an edge whose source output kind is not the target's input kind |
//!
//! [`Effect::Pure`] is shareable: the same immutable capture converted under the
//! same policy may be named by more than one node. `Effect::Network`,
//! `Effect::MutableDom`, `Effect::Cookies`, `Effect::Sessions` and
//! `Effect::Budget` are not shareable, and one token of any of them identifies one
//! effect instance, so two nodes naming the same token are refused rather than
//! coalesced. F1 validates the graph only: it executes nothing and proves nothing.
//! The source-refinement proof over these bodies is F2; candidate selection over
//! validated graphs is F3.

use std::collections::{BTreeMap, VecDeque};

/// A registered port kind: what one plan edge carries between two components.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PortKind {
    /// A request URL with its authorization and reservation.
    AuthorizedUrl,
    /// A fetch response's bounded body under the request policy.
    CapturedHtml,
    /// Conversion output: ordered content blocks.
    OrderedBlocks,
    /// Content admission output: admitted blocks and exclusions.
    AdmittedBlocks,
    /// Render output: Markdown.
    Markdown,
    /// A captured document, and the mutated source an execution produces.
    CapturedDocument,
    /// A hydration input: eligible source-backed payload.
    EligiblePayload,
    /// Hydration output: scoped content or explicit absence.
    ScopedContent,
    /// An OpenAPI selection input: eligible shell pointer.
    ShellPointer,
    /// OpenAPI selection output: the selected operation.
    SelectedOperation,
    /// A readiness input: target checks and observations.
    TargetChecks,
    /// Readiness output: the accepted snapshot.
    AcceptedSnapshot,
    /// A frame-traversal input: an authorized observed frame and its budget.
    AuthorizedFrame,
    /// A frame-traversal output: a child observation.
    ChildObservation,
}

impl PortKind {
    /// Every registered port kind.
    pub const ALL: &'static [PortKind] = &[
        PortKind::AuthorizedUrl,
        PortKind::CapturedHtml,
        PortKind::OrderedBlocks,
        PortKind::AdmittedBlocks,
        PortKind::Markdown,
        PortKind::CapturedDocument,
        PortKind::EligiblePayload,
        PortKind::ScopedContent,
        PortKind::ShellPointer,
        PortKind::SelectedOperation,
        PortKind::TargetChecks,
        PortKind::AcceptedSnapshot,
        PortKind::AuthorizedFrame,
        PortKind::ChildObservation,
    ];

    /// The recorded name of one port kind.
    pub fn name(self) -> &'static str {
        match self {
            PortKind::AuthorizedUrl => "authorized_url",
            PortKind::CapturedHtml => "captured_html",
            PortKind::OrderedBlocks => "ordered_blocks",
            PortKind::AdmittedBlocks => "admitted_blocks",
            PortKind::Markdown => "markdown",
            PortKind::CapturedDocument => "captured_document",
            PortKind::EligiblePayload => "eligible_payload",
            PortKind::ScopedContent => "scoped_content",
            PortKind::ShellPointer => "shell_pointer",
            PortKind::SelectedOperation => "selected_operation",
            PortKind::TargetChecks => "target_checks",
            PortKind::AcceptedSnapshot => "accepted_snapshot",
            PortKind::AuthorizedFrame => "authorized_frame",
            PortKind::ChildObservation => "child_observation",
        }
    }
}

/// A registered effect: the authority one node consumes when it acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effect {
    /// A network request.
    Network,
    /// Mutable DOM state under execution.
    MutableDom,
    /// Cookie state.
    Cookies,
    /// Session state.
    Sessions,
    /// A budget reservation.
    Budget,
    /// Pure conversion of an immutable capture.
    Pure,
}

impl Effect {
    /// Every registered effect.
    pub const ALL: &'static [Effect] = &[
        Effect::Network,
        Effect::MutableDom,
        Effect::Cookies,
        Effect::Sessions,
        Effect::Budget,
        Effect::Pure,
    ];

    /// The recorded name of one effect.
    pub fn name(self) -> &'static str {
        match self {
            Effect::Network => "network",
            Effect::MutableDom => "mutable_dom",
            Effect::Cookies => "cookies",
            Effect::Sessions => "sessions",
            Effect::Budget => "budget",
            Effect::Pure => "pure",
        }
    }

    /// Whether one token of this effect may be named by more than one node.
    ///
    /// Pure conversion of one immutable capture under one policy may be shared;
    /// every other effect identifies one consumed effect instance.
    pub fn shareable(self) -> bool {
        self == Effect::Pure
    }
}

/// The registered contract of one component: its typed ports and its effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Registration {
    /// The port kind this component reads.
    pub input: PortKind,
    /// The port kind this component writes.
    pub output: PortKind,
    /// The effects every node of this component must grant.
    pub required: &'static [Effect],
    /// The effects a node of this component may additionally grant.
    pub optional: &'static [Effect],
}

impl Registration {
    /// Whether this contract declares `effect` at all.
    pub fn declares(self, effect: Effect) -> bool {
        self.required.contains(&effect) || self.optional.contains(&effect)
    }
}

/// A registered acquisition component from the typed component graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Component {
    /// Authorized URL and reservation -> response with final URL and bounded body.
    Fetch,
    /// Captured HTML and extraction policy -> ordered blocks.
    DirectConversion,
    /// Eligible source-backed payload and target -> scoped content or absence.
    SupportedHydration,
    /// Eligible shell pointer and operation target -> selected operation or error.
    SelectedOpenApiRecovery,
    /// Captured document and declared script capability -> observation and mutated source.
    RuntimeExecution,
    /// Target checks and bounded observations -> accepted snapshot or unresolved state.
    Readiness,
    /// Authorized observed frame and remaining budget -> child observation.
    FrameTraversal,
    /// Policy and content facts -> admitted blocks and exclusions.
    ContentAdmission,
    /// Ordered admitted blocks -> Markdown.
    Render,
}

impl Component {
    /// Every registered component.
    pub const ALL: &'static [Component] = &[
        Component::Fetch,
        Component::DirectConversion,
        Component::SupportedHydration,
        Component::SelectedOpenApiRecovery,
        Component::RuntimeExecution,
        Component::Readiness,
        Component::FrameTraversal,
        Component::ContentAdmission,
        Component::Render,
    ];

    /// The recorded name of one component.
    pub fn name(self) -> &'static str {
        match self {
            Component::Fetch => "fetch",
            Component::DirectConversion => "direct_conversion",
            Component::SupportedHydration => "supported_hydration",
            Component::SelectedOpenApiRecovery => "selected_openapi_recovery",
            Component::RuntimeExecution => "runtime_execution",
            Component::Readiness => "readiness",
            Component::FrameTraversal => "frame_traversal",
            Component::ContentAdmission => "content_admission",
            Component::Render => "render",
        }
    }

    /// The registered contract of this component.
    pub fn registration(self) -> Registration {
        match self {
            Component::Fetch => Registration {
                input: PortKind::AuthorizedUrl,
                output: PortKind::CapturedHtml,
                required: &[Effect::Network, Effect::Budget],
                optional: &[Effect::Cookies, Effect::Sessions],
            },
            Component::DirectConversion => Registration {
                input: PortKind::CapturedHtml,
                output: PortKind::OrderedBlocks,
                required: &[],
                optional: &[Effect::Pure],
            },
            Component::SupportedHydration => Registration {
                input: PortKind::EligiblePayload,
                output: PortKind::ScopedContent,
                required: &[],
                optional: &[Effect::Pure],
            },
            Component::SelectedOpenApiRecovery => Registration {
                input: PortKind::ShellPointer,
                output: PortKind::SelectedOperation,
                required: &[Effect::Network, Effect::Budget],
                optional: &[Effect::Cookies, Effect::Sessions],
            },
            Component::RuntimeExecution => Registration {
                input: PortKind::CapturedDocument,
                output: PortKind::CapturedDocument,
                required: &[Effect::MutableDom, Effect::Budget],
                optional: &[Effect::Cookies, Effect::Sessions],
            },
            Component::Readiness => Registration {
                input: PortKind::TargetChecks,
                output: PortKind::AcceptedSnapshot,
                required: &[Effect::Budget],
                optional: &[],
            },
            Component::FrameTraversal => Registration {
                input: PortKind::AuthorizedFrame,
                output: PortKind::ChildObservation,
                required: &[Effect::Budget],
                optional: &[],
            },
            Component::ContentAdmission => Registration {
                input: PortKind::OrderedBlocks,
                output: PortKind::AdmittedBlocks,
                required: &[],
                optional: &[Effect::Pure],
            },
            Component::Render => Registration {
                input: PortKind::AdmittedBlocks,
                output: PortKind::Markdown,
                required: &[],
                optional: &[Effect::Pure],
            },
        }
    }
}

/// One effect grant on a node: the effect and the exact token that authorises it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectGrant {
    /// The granted effect.
    pub effect: Effect,
    /// The capability or reservation token. Two nodes naming the same token for
    /// a non-shareable effect are refused as a duplication.
    pub token: String,
}

impl EffectGrant {
    /// One grant of `effect` under `token`.
    pub fn new(effect: Effect, token: impl Into<String>) -> Self {
        Self {
            effect,
            token: token.into(),
        }
    }
}

/// One node of a plan: a registered component and its effect grants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanNode {
    /// The node's unique identifier inside one plan.
    pub id: String,
    /// The registered component this node executes.
    pub component: Component,
    /// The effect grants this node carries.
    pub grants: Vec<EffectGrant>,
}

impl PlanNode {
    /// A node of `component` with no grants yet.
    pub fn new(id: impl Into<String>, component: Component) -> Self {
        Self {
            id: id.into(),
            component,
            grants: Vec::new(),
        }
    }

    /// The same node with one more grant.
    pub fn granting(mut self, effect: Effect, token: impl Into<String>) -> Self {
        self.grants.push(EffectGrant::new(effect, token));
        self
    }

    /// The grant of `effect` on this node, if it carries one.
    pub fn grant_of(&self, effect: Effect) -> Option<&EffectGrant> {
        self.grants.iter().find(|grant| grant.effect == effect)
    }
}

/// One directed edge: the source node's output kind feeds the target node's input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanEdge {
    /// The source node id.
    pub from: String,
    /// The target node id.
    pub to: String,
}

impl PlanEdge {
    /// One edge from `from` to `to`.
    pub fn new(from: impl Into<String>, to: impl Into<String>) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
        }
    }
}

/// A proposed plan graph: the unvalidated input to [`check_plan`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// The plan's nodes.
    pub nodes: Vec<PlanNode>,
    /// The plan's directed edges.
    pub edges: Vec<PlanEdge>,
}

impl Plan {
    /// An empty plan.
    pub fn new() -> Self {
        Self::default()
    }

    /// The same plan with one more edge.
    pub fn edge(mut self, from: impl Into<String>, to: impl Into<String>) -> Self {
        self.edges.push(PlanEdge::new(from, to));
        self
    }
}

/// The finite bounds one plan is checked against.
///
/// The bounds fail closed: `max_nodes = 0` or `max_edges = 0` admits nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanPolicy {
    /// The most nodes the plan may contain.
    pub max_nodes: usize,
    /// The most edges the plan may contain.
    pub max_edges: usize,
}

impl PlanPolicy {
    /// A policy admitting at most `max_nodes` nodes and `max_edges` edges.
    pub fn new(max_nodes: usize, max_edges: usize) -> Self {
        Self {
            max_nodes,
            max_edges,
        }
    }
}

/// A validated plan: every node, edge and grant checked, in topological order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedPlan {
    /// The validated nodes, in plan order.
    pub nodes: Vec<PlanNode>,
    /// The validated edges, in plan order.
    pub edges: Vec<PlanEdge>,
    /// A topological order of node ids; one entry per node.
    pub order: Vec<String>,
}

impl CheckedPlan {
    /// The validated node with `id`, if the plan declares it.
    pub fn node(&self, id: &str) -> Option<&PlanNode> {
        self.nodes.iter().find(|node| node.id == id)
    }

    /// The number of validated nodes.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether the plan has no nodes. A validated plan is never empty.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

/// The named reason one proposed plan was not admitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanRefusal {
    /// The plan names no executing node.
    EmptyPlan,
    /// The node count exceeds the policy's `max_nodes`.
    NodeBudgetExceeded,
    /// The edge count exceeds the policy's `max_edges`.
    EdgeBudgetExceeded,
    /// Two nodes share one identifier.
    DuplicateNode,
    /// An edge names a node the plan does not declare.
    UnknownNode,
    /// The edge graph contains a cycle, including a self-loop.
    PlanCycle,
    /// An edge's source output kind is not the target's registered input kind.
    WrongPortWiring,
    /// A grant names an effect the node's component does not declare.
    UndeclaredEffect,
    /// A required effect of the node's component has no grant.
    MissingEffectGrant,
    /// Two nodes consume the same non-shareable effect token.
    EffectDuplicated,
}

impl PlanRefusal {
    /// The recorded name of one refusal.
    pub fn name(self) -> &'static str {
        match self {
            PlanRefusal::EmptyPlan => "empty_plan",
            PlanRefusal::NodeBudgetExceeded => "node_budget_exceeded",
            PlanRefusal::EdgeBudgetExceeded => "edge_budget_exceeded",
            PlanRefusal::DuplicateNode => "duplicate_node",
            PlanRefusal::UnknownNode => "unknown_node",
            PlanRefusal::PlanCycle => "plan_cycle",
            PlanRefusal::WrongPortWiring => "wrong_port_wiring",
            PlanRefusal::UndeclaredEffect => "undeclared_effect",
            PlanRefusal::MissingEffectGrant => "missing_effect_grant",
            PlanRefusal::EffectDuplicated => "effect_duplicated",
        }
    }
}

/// Validate one plan graph against its finite bounds.
///
/// The checks run in the order the refusals table lists: empty, bounds, node
/// identities, edge endpoints, effect grants, non-shareable token uniqueness,
/// acyclicity (Kahn), port wiring. The first violated check names the refusal.
/// On success the plan is returned with a topological node order that the
/// coordinator's remaining fuel can schedule one decision at a time.
///
/// Temporal cost is O(v + e + g log g) in the nodes `v`, the edges `e` and the
/// grants `g`: one pass per node and edge, one `BTreeMap` probe per node id and
/// per grant token (O(log v) and O(log g), closing at the found key), and Kahn's
/// queue closing each edge exactly once. Spatial cost is O(v + e + g): the index,
/// indegree and adjacency vectors plus one cloned plan for the checked result.
pub fn check_plan(plan: &Plan, policy: &PlanPolicy) -> Result<CheckedPlan, PlanRefusal> {
    if plan.nodes.is_empty() {
        return Err(PlanRefusal::EmptyPlan);
    }
    if plan.nodes.len() > policy.max_nodes {
        return Err(PlanRefusal::NodeBudgetExceeded);
    }
    if plan.edges.len() > policy.max_edges {
        return Err(PlanRefusal::EdgeBudgetExceeded);
    }

    let mut index: BTreeMap<&str, usize> = BTreeMap::new();
    for (position, node) in plan.nodes.iter().enumerate() {
        if index.insert(node.id.as_str(), position).is_some() {
            return Err(PlanRefusal::DuplicateNode);
        }
    }
    for edge in &plan.edges {
        if !index.contains_key(edge.from.as_str()) || !index.contains_key(edge.to.as_str()) {
            return Err(PlanRefusal::UnknownNode);
        }
    }

    // Grants: every grant must be declared by the component, every required
    // effect must have one, and one non-shareable token must not be consumed twice.
    let mut consumed: BTreeMap<(Effect, &str), ()> = BTreeMap::new();
    for node in &plan.nodes {
        let registration = node.component.registration();
        for grant in &node.grants {
            if !registration.declares(grant.effect) {
                return Err(PlanRefusal::UndeclaredEffect);
            }
        }
        for effect in registration.required {
            if node.grant_of(*effect).is_none() {
                return Err(PlanRefusal::MissingEffectGrant);
            }
        }
        for grant in &node.grants {
            if !grant.effect.shareable()
                && consumed
                    .insert((grant.effect, grant.token.as_str()), ())
                    .is_some()
            {
                return Err(PlanRefusal::EffectDuplicated);
            }
        }
    }

    // Acyclicity and topological order: Kahn's queue over the raw edge graph.
    let mut indegree = vec![0usize; plan.nodes.len()];
    let mut outgoing: Vec<Vec<usize>> = vec![Vec::new(); plan.nodes.len()];
    for edge in &plan.edges {
        let from = index[edge.from.as_str()];
        let to = index[edge.to.as_str()];
        outgoing[from].push(to);
        indegree[to] += 1;
    }
    let mut ready: VecDeque<usize> = indegree
        .iter()
        .enumerate()
        .filter(|(_, degree)| **degree == 0)
        .map(|(position, _)| position)
        .collect();
    let mut order = Vec::with_capacity(plan.nodes.len());
    while let Some(position) = ready.pop_front() {
        order.push(plan.nodes[position].id.clone());
        for &next in &outgoing[position] {
            indegree[next] -= 1;
            if indegree[next] == 0 {
                ready.push_back(next);
            }
        }
    }
    if order.len() != plan.nodes.len() {
        return Err(PlanRefusal::PlanCycle);
    }

    // Port wiring: the source's registered output kind is the kind the target reads.
    for edge in &plan.edges {
        let from = &plan.nodes[index[edge.from.as_str()]];
        let to = &plan.nodes[index[edge.to.as_str()]];
        if from.component.registration().output != to.component.registration().input {
            return Err(PlanRefusal::WrongPortWiring);
        }
    }

    Ok(CheckedPlan {
        nodes: plan.nodes.clone(),
        edges: plan.edges.clone(),
        order,
    })
}
