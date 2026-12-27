use std::fmt;

/// Failure of an upstream call or of reading its response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No response: DNS, TLS, connection or timeout.
    Transport(String),
    /// A response with a non-2xx status, and the reason the API gave.
    Status(u16, String),
    /// A 2xx response that is not the expected shape.
    Parse(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Transport(e) => write!(f, "request failed: {e}"),
            Error::Status(status, reason) if reason.is_empty() => write!(f, "Polymarket returned HTTP {status}"),
            Error::Status(status, reason) => write!(f, "Polymarket returned HTTP {status}: {reason}"),
            Error::Parse(e) => write!(f, "unexpected Polymarket response: {e}"),
        }
    }
}

impl std::error::Error for Error {}
