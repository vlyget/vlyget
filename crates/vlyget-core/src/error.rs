//! What went wrong, whether anything changed, and what to do next.

use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

/// Each has its own exit code, which docs/exit-codes.md lists. They never change meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Failed,
    Usage,
    NotFound,
    Untrusted,
    NeedsAnswer,
    Network,
    Busy,
    AppRunning,
    Withdrawn,
    Conflict,
    Problems,
    Cancelled,
}

impl Kind {
    pub fn exit_code(self) -> i32 {
        match self {
            Kind::Failed => 1,
            Kind::Usage => 2,
            Kind::NotFound => 3,
            Kind::Untrusted => 4,
            Kind::NeedsAnswer => 5,
            Kind::Network => 6,
            Kind::Busy => 7,
            Kind::AppRunning => 8,
            Kind::Withdrawn => 9,
            Kind::Conflict => 10,
            Kind::Problems => 11,
            Kind::Cancelled => 12,
        }
    }

    /// For `--json`.
    pub fn code(self) -> &'static str {
        match self {
            Kind::Failed => "failed",
            Kind::Usage => "usage",
            Kind::NotFound => "not-found",
            Kind::Untrusted => "untrusted",
            Kind::NeedsAnswer => "needs-answer",
            Kind::Network => "network",
            Kind::Busy => "busy",
            Kind::AppRunning => "app-running",
            Kind::Withdrawn => "withdrawn",
            Kind::Conflict => "conflict",
            Kind::Problems => "problems",
            Kind::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Error {
    pub kind: Kind,
    pub what: String,
    /// What is different now. None if nothing is.
    pub changed: Option<String>,
    pub next: String,
}

impl Error {
    pub fn new(kind: Kind, what: impl Into<String>, next: impl Into<String>) -> Self {
        Self { kind, what: what.into(), changed: None, next: next.into() }
    }

    pub fn failed(what: impl Into<String>, next: impl Into<String>) -> Self {
        Self::new(Kind::Failed, what, next)
    }

    /// For a package or catalog that can't be used.
    pub fn untrusted(what: impl Into<String>) -> Self {
        Self::new(Kind::Untrusted, what, "Don't use this file. Get it again from where vlyth publishes it.")
    }

    pub fn with_changed(mut self, changed: impl Into<String>) -> Self {
        self.changed = Some(changed.into());
        self
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}\n{}", self.what, self.changed.as_deref().unwrap_or("Nothing was changed."))?;
        if self.next.is_empty() { Ok(()) } else { write!(f, "\n{}", self.next) }
    }
}

impl std::error::Error for Error {}

/// Says what was being done when Windows refused it.
pub trait Doing<T> {
    fn doing(self, what: impl FnOnce() -> String) -> Result<T>;
}

impl<T, E: fmt::Display> Doing<T> for std::result::Result<T, E> {
    fn doing(self, what: impl FnOnce() -> String) -> Result<T> {
        self.map_err(|error| Error::failed(format!("Could not {}: {error}", what()), ""))
    }
}
