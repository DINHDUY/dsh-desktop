use serde::Serialize;
use std::fmt;

/// Stable, sanitized failures safe to send to the local setup window.
#[derive(Clone, Debug, Serialize)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
    pub fn io(_: std::io::Error) -> Self {
        Self::new(
            "storage",
            "Cannot access application files. Check permissions and available disk space.",
        )
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_release", message)
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;
