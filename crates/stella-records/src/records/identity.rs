//! What a recorded name rests on.
//!
//! The ledgers name who decided. Nothing in Stella signs anybody in, so a name
//! is only as good as the place it came from, and the bare string says nothing
//! about that. The basis says it, beside the name.

use serde::{Deserialize, Serialize};

/// Where a name in a ledger came from, strongest first. None of them is a
/// sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentityBasis {
    /// The operating system named the account the command ran under.
    OsAccount,
    /// The Git configuration names it. Anyone at that account can change it.
    GitConfig,
    /// An environment variable names it. Whoever starts the command sets it.
    Environment,
    /// The person running the command typed the name in.
    Stated,
}

impl IdentityBasis {
    /// The words a report puts after the name.
    pub fn describe(self) -> &'static str {
        match self {
            Self::OsAccount => "operating system account",
            Self::GitConfig => "from the Git configuration",
            Self::Environment => "from an environment variable",
            Self::Stated => "stated, not checked",
        }
    }
}
