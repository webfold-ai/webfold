use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("io error opening /dev/uinput: {0}")]
    Io(#[from] std::io::Error),

    #[error("character {0:?} has no mapped keycode")]
    UnmappedChar(char),
}

pub type Result<T> = std::result::Result<T, Error>;
