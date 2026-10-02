//! Finite response-to-runtime strategy selection for tiered acquisition.

use crate::acquisition::frames::{
    check_frames, FrameAuthority, FrameObservation, FramePlan, FramePolicy, FrameRefusal, FrameTree,
};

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
