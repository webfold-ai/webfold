//! Finite response-to-runtime strategy selection for tiered acquisition.

use crate::acquisition::frames::{
    check_frames, FrameAuthority, FrameObservation, FramePlan, FramePolicy, FrameRefusal, FrameTree,
};
use crate::html_extract::{AriaHiddenPolicy, ExtractionOptions, FormContentPolicy};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResponseKind {
    Clean,
    Blocked,
    Empty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeCapability {
    DomNavigation,
    ConversionOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strategy {
    ReturnMarkdown,
    DomNavigation,
    OpenApiThenDomNavigation,
    RefuseBlocked,
    PreserveEmpty,
}

/// Select the response action supported by the current runtime capability.
pub fn select_strategy(kind: ResponseKind, capability: RuntimeCapability) -> Strategy {
    use ResponseKind::{Blocked, Clean, Empty};
    use RuntimeCapability::{ConversionOnly, DomNavigation as CanNavigate};
    use Strategy::{
        DomNavigation, OpenApiThenDomNavigation, PreserveEmpty, RefuseBlocked, ReturnMarkdown,
    };

    match (kind, capability) {
        (Clean, CanNavigate | ConversionOnly) => ReturnMarkdown,
        (Blocked, CanNavigate) => DomNavigation,
        (Blocked, ConversionOnly) => RefuseBlocked,
        (Empty, CanNavigate) => OpenApiThenDomNavigation,
        (Empty, ConversionOnly) => PreserveEmpty,
    }
}

/// The page operation one request names, by its effect on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeOperation {
    /// Assign to the document or the page's own state.
    DomMutation,
    /// Invoke a page function.
    DomInvocation,
}

impl RuntimeOperation {
    /// The recorded name of one operation.
    pub fn name(self) -> &'static str {
        match self {
            RuntimeOperation::DomMutation => "dom_mutation",
            RuntimeOperation::DomInvocation => "dom_invocation",
        }
    }
}

/// Whether the runtime implements the requested operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionSupport {
    Supported,
    Unsupported,
}

/// The named reason one request was not executed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The runtime has no implementation for the requested operation.
    UnsupportedOperation,
}

impl Refusal {
    /// The recorded name of one refusal.
    pub fn name(self) -> &'static str {
        match self {
            Refusal::UnsupportedOperation => "unsupported_operation",
        }
    }
}

/// The plan the runtime follows for one requested operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionPlan {
    /// Run the operation against the page and record the run.
    Execute(RuntimeOperation),
    /// Run nothing, and record the refusal.
    Refuse {
        operation: RuntimeOperation,
        refusal: Refusal,
    },
}

/// Select the execution plan for a requested operation under the runtime's support.
pub fn select_execution(operation: RuntimeOperation, support: ExecutionSupport) -> ExecutionPlan {
    match support {
        ExecutionSupport::Supported => ExecutionPlan::Execute(operation),
        ExecutionSupport::Unsupported => ExecutionPlan::Refuse {
            operation,
            refusal: Refusal::UnsupportedOperation,
        },
    }
}

/// The recorded result of one planned execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionOutcome {
    Executed {
        operation: RuntimeOperation,
    },
    Refused {
        operation: RuntimeOperation,
        refusal: Refusal,
    },
}

impl ExecutionOutcome {
    /// The recorded name of one executed or refused request.
    ///
    /// O(1) in the two enum variants: a match and one `format!`, with no scan.
    pub fn name(&self) -> String {
        match self {
            ExecutionOutcome::Executed { operation } => format!("executed_{}", operation.name()),
            ExecutionOutcome::Refused { operation, refusal } => {
                format!("refused_{}_{}", refusal.name(), operation.name())
            }
        }
    }

    /// The refusal recorded for this request, if it was refused.
    pub fn refusal(&self) -> Option<Refusal> {
        match self {
            ExecutionOutcome::Executed { .. } => None,
            ExecutionOutcome::Refused { refusal, .. } => Some(*refusal),
        }
    }
}

/// The frame plan for one observed page, under the authority of its own root URL.
///
/// The requested root fixes the authority: a request whose root is not `http`/`https`
/// never reaches the traversal and is refused as `non_http_frame_url`, and the
/// traversal's own bounds (`FramePolicy`) decide every child edge against that
/// authority. This is the whole coordinator surface for frames — the bound
/// classes, their named refusals and the requested-content decision live in
/// [`crate::acquisition::frames`].
pub fn select_frames(
    root_url: &str,
    root_id: &str,
    children: &[FrameObservation],
    policy: &FramePolicy,
) -> Result<FramePlan, FrameRefusal> {
    let root = FrameAuthority::of(root_url)?;
    check_frames(
        &FrameTree {
            root_url,
            root_id,
            children,
        },
        policy,
    )
}

/// The conversion route that applies a request's extraction policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyRoute {
    /// The tiered fetch/classify/recover/navigate path. Its conversion sites run
    /// the built-in default extraction options.
    Tiered,
    /// The rendered acquisition path: browser navigation, then conversion of the
    /// captured documents under the request's options.
    Rendered,
}

impl PolicyRoute {
    /// The recorded name of one policy route.
    pub fn name(self) -> &'static str {
        match self {
            PolicyRoute::Tiered => "tiered",
            PolicyRoute::Rendered => "rendered",
        }
    }
}

/// The named reason a request's explicit extraction policy was not carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyRefusal {
    /// The selected route converts with its built-in default options only, so a
    /// non-default request is refused rather than silently converted under the
    /// default.
    RouteDefaultsOnly,
}

impl PolicyRefusal {
    /// The recorded name of one refusal.
    pub fn name(self) -> &'static str {
        match self {
            PolicyRefusal::RouteDefaultsOnly => "route_defaults_only",
        }
    }
}

/// The stable name of one pair of extraction options, axis by axis.
///
/// Both axes are named so a dropped option changes the recorded outcome instead
/// of hiding behind the other axis or a default.
///
/// O(1) in the two axis enums: two matches and one `format!`.
fn policy_name(options: &ExtractionOptions) -> String {
    let aria_hidden = match options.aria_hidden {
        AriaHiddenPolicy::ExcludeSubtree => "aria_hidden_default",
        AriaHiddenPolicy::IncludeSubtree => "aria_hidden_include_subtree",
    };
    let form_content = match options.form_content {
        FormContentPolicy::ExcludeOrdinaryFormText => "form_content_default",
        FormContentPolicy::IncludeNonControlText => "form_content_include_non_control_text",
    };
    format!("{aria_hidden}_{form_content}")
}

/// The recorded result of routing one request's extraction policy to its
/// conversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyOutcome {
    /// The route applies exactly these options.
    Carried {
        route: PolicyRoute,
        options: ExtractionOptions,
    },
    /// The route's conversion applies only built-in defaults; the explicit request
    /// is refused by name.
    Refused {
        route: PolicyRoute,
        refusal: PolicyRefusal,
    },
}

impl PolicyOutcome {
    /// The recorded name of one carried or refused policy request.
    ///
    /// O(1): one match, the axis-name match and one `format!`, with no scan.
    pub fn name(&self) -> String {
        match self {
            PolicyOutcome::Carried { route, options } => {
                format!("policy_carried_{}_{}", route.name(), policy_name(options))
            }
            PolicyOutcome::Refused { route, refusal } => {
                format!("policy_refused_{}_{}", route.name(), refusal.name())
            }
        }
    }

    /// The refusal recorded for this request, if it was refused.
    pub fn refusal(&self) -> Option<PolicyRefusal> {
        match self {
            PolicyOutcome::Carried { .. } => None,
            PolicyOutcome::Refused { refusal, .. } => Some(*refusal),
        }
    }

    /// The options the route applies, if the request was carried.
    pub fn carried_options(&self) -> Option<ExtractionOptions> {
        match self {
            PolicyOutcome::Carried { options, .. } => Some(*options),
            PolicyOutcome::Refused { .. } => None,
        }
    }
}

/// Route one request's extraction policy to the conversion that applies it.
///
/// A default request is carried on every route unchanged. A non-default request
/// routed to the tiered path is refused as `route_defaults_only`: that path's
/// conversion sites run the built-in default options, and refusing by name keeps
/// a dropped `aria_hidden`/`form_content` option observable instead of converting
/// the response under a policy the caller never asked for. The rendered path
/// carries the requested pair to its captured-document conversion.
pub fn select_policy(route: PolicyRoute, options: &ExtractionOptions) -> PolicyOutcome {
    match route {
        PolicyRoute::Rendered => PolicyOutcome::Carried {
            route,
            options: *options,
        },
        PolicyRoute::Tiered if *options == ExtractionOptions::default() => PolicyOutcome::Carried {
            route,
            options: *options,
        },
        PolicyRoute::Tiered => PolicyOutcome::Refused {
            route,
            refusal: PolicyRefusal::RouteDefaultsOnly,
        },
    }
}
