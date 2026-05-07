use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("AT-SPI bus error: {0}")]
    AtSpi(#[from] atspi::AtspiError),

    #[error("D-Bus error: {0}")]
    Zbus(#[from] zbus::Error),

    #[error("node not found: {0}")]
    NodeNotFound(String),

    #[error("unsupported operation: {0}")]
    Unsupported(&'static str),
}

pub type Result<T> = std::result::Result<T, Error>;
