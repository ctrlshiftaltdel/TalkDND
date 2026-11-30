//! Print-free in-process service layer for the `talkdnd` play helper.
//!
//! The CLI keeps argument parsing, the transition gate / SAVE-lock preflight
//! and text/JSON rendering. This module owns the three read-side play entries
//! the Web P1 loop needs:
//!
//! - [`start`] — the opening digest (`talkdnd start`).
//! - [`known`] — the current party knowledge view (`talkdnd known`).
//! - [`knowledge`] — the stable-id knowledge API (`talkdnd knowledge ...`).
//!
//! Every entry point returns structured data; none prints to stdout/stderr,
//! reads argv or calls `std::process::exit`. Failures are [`DomainError`]
//! values whose `message()` is the exact text the CLI printed before the
//! split. Callers that write a save (only `start`, through the pdf2md index
//! refresh) must provide the same SAVE-lock preflight as the CLI adapter.

use std::fmt;
use std::path::Path;

use serde::Serialize;

use crate::{knowledge, known, start};

pub(crate) mod guards;

/// A structured service-layer rejection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainError {
    /// The request is malformed (empty id, invalid limit).
    InvalidRequest { detail: String },
    /// The requested knowledge id does not exist.
    NotFound { id: String, detail: String },
    /// The entry is DM-only, or contains an unrevealed secret term.
    Hidden { id: String, detail: String },
    /// A save or book index could not be read.
    Unavailable { detail: String },
    /// Any other domain refusal, message preserved.
    Refused { detail: String },
    /// The shared transition gate refused the writer. Nothing was written.
    GateRefused { detail: String },
    /// A protocol-enabled save could not be protected with the SAVE lock
    /// (missing / active / in_doubt state, a held lock, or an unusable one).
    /// Nothing was written.
    SaveLockUnavailable { detail: String, lock_timeout: bool },
}

impl DomainError {
    /// Stable machine-readable label.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::InvalidRequest { .. } => "invalid_request",
            Self::NotFound { .. } => "not_found",
            Self::Hidden { .. } => "hidden",
            Self::Unavailable { .. } => "unavailable",
            Self::Refused { .. } => "refused",
            Self::GateRefused { .. } => "gate_refused",
            Self::SaveLockUnavailable { .. } => "save_lock_unavailable",
        }
    }

    /// The CLI-visible message, unchanged from the pre-service text.
    pub fn message(&self) -> String {
        match self {
            Self::InvalidRequest { detail }
            | Self::Unavailable { detail }
            | Self::Refused { detail }
            | Self::NotFound { detail, .. }
            | Self::Hidden { detail, .. } => detail.clone(),
            Self::GateRefused { detail } | Self::SaveLockUnavailable { detail, .. } => {
                detail.clone()
            }
        }
    }

    /// Add the CLI's "a later stage may have written" context to a failure
    /// that happened while the SAVE lock was held.
    pub(crate) fn with_write_context(self) -> Self {
        const CONTEXT: &str =
            "SAVE 锁已取得后命令失败，目标文件可能已被写入（本命令的多步写入不是事务）";
        let add = |detail: String| format!("{CONTEXT}: {detail}");
        match self {
            Self::Unavailable { detail } => Self::Unavailable {
                detail: add(detail),
            },
            Self::Refused { detail } => Self::Refused {
                detail: add(detail),
            },
            Self::GateRefused { detail } => Self::GateRefused {
                detail: add(detail),
            },
            Self::SaveLockUnavailable {
                detail,
                lock_timeout,
            } => Self::SaveLockUnavailable {
                detail: add(detail),
                lock_timeout,
            },
            other => other,
        }
    }
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for DomainError {}

/// Classify one knowledge-layer error into a typed variant.
fn classify(id: Option<&str>, error: anyhow::Error) -> DomainError {
    let detail = format!("{error:#}");
    if detail.starts_with("未知的知识 id")
        || detail.starts_with("未知或不可输出的知识 id")
        || detail.starts_with("未知的知识 id `")
    {
        return DomainError::NotFound {
            id: id.unwrap_or_default().to_string(),
            detail,
        };
    }
    if detail.contains("是 DM 内容")
        || detail.contains("未揭示的秘密词")
        || detail.contains("DM-only")
        || detail.contains("只引用玩家可见")
    {
        return DomainError::Hidden {
            id: id.unwrap_or_default().to_string(),
            detail,
        };
    }
    if detail.contains("id 不能为空") {
        return DomainError::InvalidRequest { detail };
    }
    DomainError::Refused { detail }
}

/// `talkdnd start` request.
#[derive(Debug, Clone, Copy, Default)]
pub struct StartRequest {
    /// Run the pdf2md index refresh (`false` is `--no-pdf2md`).
    pub pdf2md: bool,
}

/// Opening digest text, exactly as printed.
#[derive(Debug, Clone, Serialize)]
pub struct StartResponse {
    pub digest: String,
}

/// `talkdnd known` request.
#[derive(Debug, Clone, Copy, Default)]
pub struct KnownRequest {
    /// Compact variant used by `start`.
    pub compact: bool,
}

/// Current knowledge view lines.
#[derive(Debug, Clone, Serialize)]
pub struct KnownResponse {
    pub lines: Vec<String>,
}

/// Knowledge source scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KnowledgeScope {
    Srd,
    Book,
    Adventure,
    Save,
    Original,
    #[default]
    All,
}

impl From<knowledge::Scope> for KnowledgeScope {
    fn from(scope: knowledge::Scope) -> Self {
        match scope {
            knowledge::Scope::Srd => Self::Srd,
            knowledge::Scope::Book => Self::Book,
            knowledge::Scope::Adventure => Self::Adventure,
            knowledge::Scope::Save => Self::Save,
            knowledge::Scope::Original => Self::Original,
            knowledge::Scope::All => Self::All,
        }
    }
}

impl From<KnowledgeScope> for knowledge::Scope {
    fn from(scope: KnowledgeScope) -> Self {
        match scope {
            KnowledgeScope::Srd => Self::Srd,
            KnowledgeScope::Book => Self::Book,
            KnowledgeScope::Adventure => Self::Adventure,
            KnowledgeScope::Save => Self::Save,
            KnowledgeScope::Original => Self::Original,
            KnowledgeScope::All => Self::All,
        }
    }
}

/// One `knowledge` query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KnowledgeQuery {
    Search {
        query: String,
        scope: KnowledgeScope,
        limit: usize,
        include_hidden: bool,
    },
    Get {
        id: String,
        include_hidden: bool,
    },
    Cite {
        id: String,
    },
    Context {
        key: String,
    },
    Related {
        id: String,
        depth: u8,
    },
}

/// One `talkdnd knowledge` request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnowledgeRequest {
    pub query: KnowledgeQuery,
}

/// One knowledge entry with an explicit field list (the serialized shape).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KnowledgeEntry {
    pub id: String,
    pub authority: String,
    pub title: String,
    pub citation: String,
    pub excerpt: String,
    pub known: bool,
    pub visibility: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub via: String,
}

impl From<knowledge::Entry> for KnowledgeEntry {
    fn from(entry: knowledge::Entry) -> Self {
        Self {
            id: entry.id,
            authority: entry.authority,
            title: entry.title,
            citation: entry.citation,
            excerpt: entry.excerpt,
            known: entry.known,
            visibility: entry.visibility,
            via: entry.via,
        }
    }
}

impl KnowledgeEntry {
    /// The exact text block `knowledge` prints for this entry.
    fn lines(&self) -> Vec<String> {
        let mut lines = vec![
            format!("id: {}", self.id),
            format!("authority: {}", self.authority),
            format!("title: {}", one_line(&self.title)),
            format!("citation: {}", self.citation),
            format!("excerpt: {}", one_line(&self.excerpt)),
            format!("known: {}", self.known),
            format!("visibility: {}", self.visibility),
        ];
        if !self.via.is_empty() {
            lines.push(format!("via: {}", self.via));
        }
        lines
    }
}

/// Rendered knowledge answer.
#[derive(Debug, Clone, Serialize)]
pub struct KnowledgeResponse {
    /// Lines to print, in order (already includes the blank separator lines).
    pub lines: Vec<String>,
    /// Structured entries for `search` / `get` / `related`; empty otherwise.
    pub entries: Vec<KnowledgeEntry>,
}

/// Opening digest with the quiet library defaults (no stdout/stderr, no
/// subprocess, even when `TALKDND_TIMING` is set and external tools exist) and
/// the same SAVE protection as the CLI: a protocol-enabled save must yield the
/// SAVE lock, or [`DomainError::SaveLockUnavailable`] is returned before any
/// target is written.
pub fn start(
    root: &Path,
    save: &Path,
    request: StartRequest,
) -> Result<StartResponse, DomainError> {
    start_with_effects(root, save, request, &mut start::SilentEffects)
}

/// Opening digest while delegating timing output and external process starts
/// to `effects`. This is the CLI adapter's entry point: the CLI supplies the
/// original `TALKDND_TIMING` / `combat-sim content check` / pdf2md behaviour,
/// while library callers use [`start`].
///
/// The SAVE protection is acquired here, before the digest touches anything;
/// the CLI routes `start` here before its own preflight so no lock is taken
/// twice.
pub fn start_with_effects(
    root: &Path,
    save: &Path,
    request: StartRequest,
    effects: &mut dyn start::DigestEffects,
) -> Result<StartResponse, DomainError> {
    let guards = guards::acquire_start(root, save)?;
    let result = start::digest_with(
        root,
        save,
        &start::Options {
            pdf2md: request.pdf2md,
        },
        effects,
    );
    match result {
        Ok(digest) => Ok(StartResponse { digest }),
        Err(error) => {
            let error = DomainError::Unavailable {
                detail: format!("{error:#}"),
            };
            Err(if guards.holds_save_lock() {
                error.with_write_context()
            } else {
                error
            })
        }
    }
}

/// Current party knowledge view.
pub fn known(save: &Path, request: KnownRequest) -> KnownResponse {
    KnownResponse {
        lines: known::lines(save, request.compact),
    }
}

/// One knowledge query.
pub fn knowledge(
    root: &Path,
    save: &Path,
    request: KnowledgeRequest,
) -> Result<KnowledgeResponse, DomainError> {
    match request.query {
        KnowledgeQuery::Search {
            query,
            scope,
            limit,
            include_hidden,
        } => {
            let entries =
                knowledge::search(root, save, &query, scope.into(), limit, include_hidden)
                    .map_err(|error| classify(None, error))?;
            if entries.is_empty() {
                return Ok(KnowledgeResponse {
                    lines: vec![
                        "没有找到知识条目；试试更短的词、--scope all，或先构建书籍索引（talkdnd adventure index build）"
                            .to_string(),
                    ],
                    entries: Vec::new(),
                });
            }
            let entries: Vec<KnowledgeEntry> = entries.into_iter().map(Into::into).collect();
            let mut lines = Vec::new();
            for entry in &entries {
                lines.extend(entry.lines());
                lines.push(String::new());
            }
            Ok(KnowledgeResponse { lines, entries })
        }
        KnowledgeQuery::Get { id, include_hidden } => {
            let entry = knowledge::get(root, save, &id, include_hidden)
                .map_err(|error| classify(Some(&id), error))?;
            let entry = KnowledgeEntry::from(entry);
            let lines = entry.lines();
            Ok(KnowledgeResponse {
                lines,
                entries: vec![entry],
            })
        }
        KnowledgeQuery::Cite { id } => {
            let citation =
                knowledge::cite(root, save, &id).map_err(|error| classify(Some(&id), error))?;
            Ok(KnowledgeResponse {
                lines: vec![citation],
                entries: Vec::new(),
            })
        }
        KnowledgeQuery::Context { key } => {
            let lines =
                knowledge::context(root, save, &key).map_err(|error| classify(None, error))?;
            Ok(KnowledgeResponse {
                lines,
                entries: Vec::new(),
            })
        }
        KnowledgeQuery::Related { id, depth } => {
            let entries = knowledge::related(root, save, &id, depth)
                .map_err(|error| classify(Some(&id), error))?;
            if entries.is_empty() {
                return Ok(KnowledgeResponse {
                    lines: vec!["无相关条目".to_string()],
                    entries: Vec::new(),
                });
            }
            let entries: Vec<KnowledgeEntry> = entries.into_iter().map(Into::into).collect();
            let mut lines = Vec::new();
            for entry in &entries {
                lines.extend(entry.lines());
                lines.push(String::new());
            }
            Ok(KnowledgeResponse { lines, entries })
        }
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
