//! Copies of a pad's contents that can leave this computer, and the ways to take and bring them.

pub mod bundle;
pub mod flow;
pub mod import_auth;
pub mod ipfs;
pub mod kubo;

use popperpad_core::{object, Json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pass,
    Fail,
    Skip,
}

impl Status {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::Skip => "skip",
        }
    }
}

/// One thing that was looked at, and what was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationCheck {
    pub name: &'static str,
    pub status: Status,
    pub detail: String,
}

impl VerificationCheck {
    #[must_use]
    pub fn new(name: &'static str, status: Status, detail: impl Into<String>) -> Self {
        Self {
            name,
            status,
            detail: detail.into(),
        }
    }

    #[must_use]
    pub fn passed(name: &'static str) -> Self {
        Self::new(name, Status::Pass, "")
    }

    /// Passed or failed, without a word about it.
    #[must_use]
    pub fn whether(name: &'static str, holds: bool) -> Self {
        let status = if holds { Status::Pass } else { Status::Fail };
        Self::new(name, status, "")
    }

    #[must_use]
    pub fn failed(name: &'static str, detail: impl Into<String>) -> Self {
        Self::new(name, Status::Fail, detail)
    }
}

impl From<VerificationCheck> for Json {
    fn from(check: VerificationCheck) -> Self {
        object! {"name" => check.name, "status" => check.status.as_str(), "detail" => check.detail}
    }
}

/// What a check of a bundle found. It is good if nothing failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationReport {
    /// Empty if the bundle could not be read.
    pub bundle_root: String,
    pub checks: Vec<VerificationCheck>,
}

impl VerificationReport {
    #[must_use]
    pub fn ok(&self) -> bool {
        self.checks.iter().all(|check| check.status != Status::Fail)
    }
}
