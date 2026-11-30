//! Structured errors for the in-process service layer.
//!
//! Every service entry point returns [`DomainError`] instead of printing,
//! exiting or panicking. The CLI adapter maps a returned error back to its
//! existing message text and exit code, so callers that never render anything
//! (a future web server, an integration test) still get a typed rejection.
//!
//! The variants are deliberately coarse: they describe *what the caller did
//! wrong or what is missing*, not which engine rule refused a specific move.
//! Rule-level refusals keep their detailed message in [`DomainError::Engine`]
//! so the CLI text does not change.

use std::fmt;

/// A structured service-layer rejection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainError {
    /// The request itself is malformed: an invalid dice expression, a missing
    /// required field, an impossible option combination.
    InvalidRequest { detail: String },
    /// A named combatant or content entry does not exist.
    NotFound { kind: &'static str, query: String },
    /// A name matches more than one combatant.
    Ambiguous {
        query: String,
        candidates: Vec<String>,
    },
    /// The content sources (campaign manifest, rule packs) could not be loaded.
    MissingContent { detail: String },
    /// The state file is missing, unreadable or belongs to an incompatible
    /// schema; nothing was written.
    StateUnavailable { path: String, detail: String },
    /// A player reaction is pending, so a new state write is refused.
    PendingReaction { prompt: String },
    /// No reaction is pending, so an answer cannot be applied.
    NoPendingReaction,
    /// The reaction id is no longer current (already answered, superseded, or
    /// replayed from a different save / seed context).
    StaleReaction { detail: String },
    /// A state write step failed; the message names the stage that already
    /// wrote, because these multi-file writes are not a transaction.
    Storage { detail: String },
    /// The rules engine refused the action. The message is the existing
    /// user-facing text, preserved verbatim.
    Engine { detail: String },
    /// A stored pending command names an operation this service entry point
    /// does not cover; the CLI keeps its own continuation path for those.
    UnsupportedOriginal { command: String },
}

impl DomainError {
    /// Stable machine-readable label for logs and assertions.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::InvalidRequest { .. } => "invalid_request",
            Self::NotFound { .. } => "not_found",
            Self::Ambiguous { .. } => "ambiguous",
            Self::MissingContent { .. } => "missing_content",
            Self::StateUnavailable { .. } => "state_unavailable",
            Self::PendingReaction { .. } => "pending_reaction",
            Self::NoPendingReaction => "no_pending_reaction",
            Self::StaleReaction { .. } => "stale_reaction",
            Self::Storage { .. } => "storage",
            Self::Engine { .. } => "engine",
            Self::UnsupportedOriginal { .. } => "unsupported_original",
        }
    }

    /// The CLI-visible message, unchanged from the pre-service text.
    pub fn message(&self) -> String {
        match self {
            Self::InvalidRequest { detail }
            | Self::MissingContent { detail }
            | Self::StaleReaction { detail }
            | Self::Storage { detail }
            | Self::Engine { detail } => detail.clone(),
            Self::NotFound { kind, query } => format!("no {kind} matches `{query}`"),
            Self::Ambiguous { query, candidates } => {
                format!("`{query}` is ambiguous; matches: {}", candidates.join(", "))
            }
            Self::StateUnavailable { path, detail } => {
                format!("failed to load state {path}: {detail}")
            }
            Self::PendingReaction { prompt } => {
                format!("encounter is waiting for a player reaction. {prompt}")
            }
            Self::NoPendingReaction => "no player reaction is pending".to_string(),
            Self::UnsupportedOriginal { command } => {
                format!("pending reaction names unsupported command `{command}`")
            }
        }
    }
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for DomainError {}

/// Classify an [`anyhow::Error`] raised by the existing engine/persistence
/// code into the closest service variant. The message text is preserved.
pub(crate) fn classify_engine(error: anyhow::Error) -> DomainError {
    let detail = format!("{error:#}");
    if detail.starts_with("no combatant matches `") || detail.starts_with("no party member `") {
        return DomainError::NotFound {
            kind: "combatant",
            query: extract_query(&detail).unwrap_or_else(|| detail.clone()),
        };
    }
    if detail.starts_with("combatant name `") && detail.contains("is ambiguous") {
        return DomainError::Engine { detail };
    }
    DomainError::Engine { detail }
}

fn extract_query(detail: &str) -> Option<String> {
    let start = detail.find('`')? + 1;
    let end = detail[start..].find('`')? + start;
    Some(detail[start..end].to_string())
}
