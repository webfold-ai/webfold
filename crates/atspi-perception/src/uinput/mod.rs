pub mod bridge;
pub mod error;
pub mod keyboard;
pub mod pointer;

pub use bridge::UinputBridge;
pub use error::Error;
pub use keyboard::Keyboard;
pub use pointer::{Button, Pointer, ScrollAxis};

/// Result type for everything this crate reports; see [`Error`].
pub type Result<T> = std::result::Result<T, Error>;
