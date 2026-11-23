//! Everything gathered for one page. This file owns `Artifacts` and `gather`.

/// What webfold gathered for one page. Every field is empty when it was not gathered.
#[derive(Debug, Clone, Default)]
pub struct Artifacts {
    /// Why gathering failed or was skipped, when it was.
    pub error: Option<String>,
}
