//! Run history: one record per agent turn or Regenerate, kept in the project's
//! state file so "what produced this figure?" outlives the daemon.

use serde::{Deserialize, Serialize};

use crate::Access;

/// Oldest runs past this are dropped; a project that runs every day keeps most
/// of a year of provenance.
pub const MAX_TURNS: usize = 200;

/// What started a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Prompt,
    Regenerate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Turn {
    /// Sequence number, 1-based and never reused.
    pub n: u64,
    #[serde(default)]
    pub kind: Kind,
    /// The prompt that opened the run, or `regenerate <artifact>`.
    pub prompt: String,
    #[serde(default)]
    pub session: Option<String>,
    pub access: Access,
    pub started: u64,
    pub finished: u64,
    pub ok: bool,
    pub code: Option<i32>,
    pub error: Option<String>,
    /// Artifacts the run created or rewrote.
    pub artifacts: Vec<String>,
}
