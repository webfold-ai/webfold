//! One error type. Every error carries the operation and the path or command it concerns, so a
//! failure names what was being done and to what.

use std::fmt;

/// A failure with context.
#[derive(Debug)]
pub struct Error {
    context: String,
    detail: String,
}

/// Result alias used across the crate.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// An error with an operation `context` and a `detail`.
    pub fn new(context: impl Into<String>, detail: impl fmt::Display) -> Self {
        Self {
            context: context.into(),
            detail: detail.to_string(),
        }
    }

    /// Wrap an I/O error with the operation it came from.
    pub fn io(context: impl Into<String>, err: &std::io::Error) -> Self {
        Self::new(context, err)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.context, self.detail)
    }
}

impl std::error::Error for Error {}
