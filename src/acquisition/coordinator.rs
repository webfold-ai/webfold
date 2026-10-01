//! Finite response-to-runtime strategy selection for tiered acquisition.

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
