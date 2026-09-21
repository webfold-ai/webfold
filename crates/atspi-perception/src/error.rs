use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("AT-SPI bus error: {0}")]
    AtSpi(#[from] atspi::AtspiError),

    #[error("D-Bus error: {0}")]
    Zbus(#[from] zbus::Error),

    #[error("unsupported operation: {0}")]
    Unsupported(&'static str),

    /// The handle resolved to a real, previously-observed element, but that element's role,
    /// name, or bounds have since changed — acting on it now could hit the wrong target.
    #[error("stale_ref: {handle} no longer matches the element it was observed on — re-observe before acting")]
    StaleRef { handle: String },

    /// The handle was never minted by an observation (typo, a different session, or one that
    /// predates a server restart) — distinct from [`Error::StaleRef`], which means the element
    /// itself moved on, not that the handle was never valid.
    #[error("unknown_ref: {0} was never returned by an observation, or has expired")]
    UnknownRef(String),
}

pub type Result<T> = std::result::Result<T, Error>;
