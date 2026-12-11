//! CLI errors and their exit codes (see docs/AUTOMATION_CONTRACT.md).

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// Error returned by the API, or a network/server error → 1.
    Api(String),
    /// Local error (file, configuration…) → 1.
    Other(String),
    /// Incorrect usage → 2.
    Usage(String),
    /// Not authenticated or key rejected → 3.
    Auth(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn code(&self) -> i32 {
        match self {
            Error::Api(_) | Error::Other(_) => 1,
            Error::Usage(_) => 2,
            Error::Auth(_) => 3,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Api(m) | Error::Other(m) | Error::Usage(m) => f.write_str(m),
            Error::Auth(m) => write!(f, "{m}\n  Run `rustmail-cli login` to save a valid key (or check RUSTMAIL_TOKEN)."),
        }
    }
}

pub fn usage(m: impl Into<String>) -> Error {
    Error::Usage(m.into())
}

pub fn other(m: impl Into<String>) -> Error {
    Error::Other(m.into())
}
