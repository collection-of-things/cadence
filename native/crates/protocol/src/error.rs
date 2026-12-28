use std::fmt;

/// A failed route or backend call. `message` is written for the listener.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CadenceError {
    pub message: String,
    /// `unauthenticated` makes the UI offer Sign in instead of "Try again".
    pub code: Option<String>,
    pub retriable: bool,
}

pub type Result<T, E = CadenceError> = std::result::Result<T, E>;

impl CadenceError {
    pub const UNAUTHENTICATED: &'static str = "unauthenticated";

    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), code: None, retriable: true }
    }

    /// An error that trying again will not fix.
    pub fn fatal(message: impl Into<String>) -> Self {
        Self { message: message.into(), code: None, retriable: false }
    }

    pub fn unauthenticated(message: impl Into<String>) -> Self {
        Self::fatal(message).with_code(Self::UNAUTHENTICATED)
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }
}

impl fmt::Display for CadenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CadenceError {}
