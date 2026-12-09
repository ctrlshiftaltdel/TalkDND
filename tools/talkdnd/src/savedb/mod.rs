//! Phase F1/F2: Embedded SQLite + FTS5 shadow index and structured ledger store (`Saves/<slot>/save.db`).
//!
//! YAML and Markdown files in `Saves/<slot>/` remain the authoritative source
//! of truth. Schema v2 extends `save.db` with transactional canonical YAML
//! ledger snapshots (`ledgers`), structured SQL query projections (`entities`,
//! `clocks`, `memory_entries`, `sandbox_pois`), lossless SHA-256-verified YAML
//! export, and idempotent v1 -> v2 schema upgrades.
//!
//! Every write runs inside `BEGIN IMMEDIATE ... COMMIT` and checkpoints the
//! WAL with `PRAGMA wal_checkpoint(TRUNCATE)` so `save.db` is flushed cleanly
//! to a single deterministic file.

use anyhow::{Context, Result};
use clap::{Subcommand, ValueEnum};
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Database filename inside a save slot directory.
pub const DB_FILE: &str = "save.db";
/// SQLite WAL sidecar filename (excluded from copy-tree backups).
pub const DB_WAL_FILE: &str = "save.db-wal";
/// SQLite shared-memory sidecar filename (excluded from copy-tree backups).
pub const DB_SHM_FILE: &str = "save.db-shm";
/// Current SQLite ledger & shadow-index schema version.
pub const SCHEMA_VERSION: &str = "2";

/// Structured YAML ledgers snapshotted in the `ledgers` table.
pub const LEDGER_FILES: [&str; 7] = [
    "clocks.yaml",
    "entities.yaml",
    "memory.yaml",
    "original.yaml",
    "relations.yaml",
    "reveals.yaml",
    "sandbox.yaml",
];

pub(super) const DEFAULT_SEARCH_LIMIT: usize = 20;

/// Queryable structured tables for `talkdnd db query`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueryTable {
    Entities,
    Clocks,
    Memory,
    Sandbox,
}

/// Subcommands under `talkdnd db`.
#[derive(Subcommand, Clone)]
pub enum Cmd {
    /// Inspect shadow index status (existence, freshness, SQLite/FTS5 info, doc & ledger counts)
    Status {
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Rebuild `Saves/<slot>/save.db` from existing YAML and Markdown files
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Rebuild {
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Import all present YAML ledgers into `save.db` in a single atomic transaction
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    ImportYaml {
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Export YAML ledgers stored in `save.db` with SHA-256 lossless round-trip verification
    ///
    /// 存档启用成长协议后，写回存档目录时在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件；指定 `--out <dir>` 导出到外部目录时只读不取锁。没有协议文件的存档保持既有行为，不自动初始化。
    ExportYaml {
        /// Export into a target directory instead of overwriting the save slot
        #[arg(long)]
        out: Option<PathBuf>,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Query structured ledger rows directly from SQLite (auto-imports if missing or stale)
    ///
    /// 存档启用成长协议后，若索引缺失或过期，本命令在导入前取得 SAVE 锁；索引新鲜时只读不取锁。没有协议文件的存档保持既有行为，不自动初始化。
    Query {
        /// Structured table to query: entities | clocks | memory | sandbox
        #[arg(value_enum)]
        table: QueryTable,
        /// Include DM-only entries (for `entities`, hides `dm_only` unless set)
        #[arg(long)]
        include_dm: bool,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Search indexed campaign knowledge (auto-rebuilds if missing or stale)
    ///
    /// 存档启用成长协议后，若索引缺失或过期，本命令在重建前取得 SAVE 锁；索引新鲜时只读不取锁。没有协议文件的存档保持既有行为，不自动初始化。
    Search {
        /// Search query (English/Latin uses FTS5; CJK/punctuation falls back to LIKE)
        #[arg(required = true)]
        query: Vec<String>,
        /// Include DM-only documents (e.g. `dm-secrets.md`, `dm_only` entities)
        #[arg(long)]
        include_dm: bool,
        /// Maximum number of hits to return
        #[arg(long, default_value_t = DEFAULT_SEARCH_LIMIT)]
        limit: usize,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Verify `save.db` SQLite integrity, schema version, FTS5 availability, and ledger sync state
    Verify {
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Freshness {
    Missing,
    Fresh,
    Stale,
}

impl Freshness {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Fresh => "fresh",
            Self::Stale => "stale",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbStatus {
    pub path: String,
    pub exists: bool,
    pub freshness: Freshness,
    pub schema_version: Option<String>,
    pub sqlite_version: String,
    pub fts5_enabled: bool,
    pub ledger_count: usize,
    pub total_docs: usize,
    pub counts_by_kind: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub built_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_fingerprint: Option<String>,
    pub current_fingerprint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RebuildSummary {
    pub path: String,
    pub schema_version: String,
    pub built_at: String,
    pub source_fingerprint: String,
    pub ledger_count: usize,
    pub total_docs: usize,
    pub counts_by_kind: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportSummary {
    pub path: String,
    pub schema_version: String,
    pub imported_at: String,
    pub source_fingerprint: String,
    pub ledger_count: usize,
    pub ledgers: BTreeMap<String, String>,
    pub table_counts: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedLedger {
    pub ledger_name: String,
    pub path: String,
    pub sha256: String,
    pub bytes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportSummary {
    pub target_dir: String,
    pub ledger_count: usize,
    pub ledgers: Vec<ExportedLedger>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityRow {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub visibility: String,
    pub payload_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockRow {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub segments: i64,
    pub progress: i64,
    pub state: String,
    pub payload_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryRow {
    pub id: String,
    pub kind: String,
    pub summary: String,
    pub payload_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxPoiRow {
    pub id: String,
    pub name: String,
    pub distance: String,
    pub status: String,
    pub payload_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "table", content = "rows", rename_all = "lowercase")]
pub enum QueryResult {
    Entities(Vec<EntityRow>),
    Clocks(Vec<ClockRow>),
    Memory(Vec<MemoryRow>),
    Sandbox(Vec<SandboxPoiRow>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub source_kind: String,
    pub source_id: String,
    pub visibility: String,
    pub title: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerSyncState {
    Synced,
    YamlAhead,
    DbOnly,
    MissingBoth,
}

impl LedgerSyncState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Synced => "synced",
            Self::YamlAhead => "yaml_ahead",
            Self::DbOnly => "db_only",
            Self::MissingBoth => "missing_both",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerVerifyEntry {
    pub ledger: String,
    pub state: LedgerSyncState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub db_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyReport {
    pub path: String,
    pub exists: bool,
    pub ok: bool,
    pub status: String,
    pub integrity_ok: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub integrity_messages: Vec<String>,
    pub schema_version: Option<String>,
    pub schema_valid: bool,
    pub sqlite_version: String,
    pub fts5_enabled: bool,
    pub ledgers: Vec<LedgerVerifyEntry>,
}

#[derive(Debug, Clone)]
pub(super) struct IndexDoc {
    pub(super) source_kind: String,
    pub(super) source_id: String,
    pub(super) visibility: String,
    pub(super) title: String,
    pub(super) body: String,
}

/// Path to `Saves/<slot>/save.db`.
pub fn db_path(save_dir: &Path) -> PathBuf {
    save_dir.join(DB_FILE)
}

/// Configure every read-write SQLite connection with the required pragmas.
fn configure_connection(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;\n\
         PRAGMA foreign_keys = ON;\n\
         PRAGMA busy_timeout = 5000;",
    )
    .context("configure SQLite connection pragmas")?;
    Ok(())
}

/// Configure a read-only SQLite connection without mutating database files.
fn configure_readonly_connection(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;\n\
         PRAGMA busy_timeout = 5000;",
    )
    .context("configure read-only SQLite connection pragmas")?;
    Ok(())
}

pub(super) fn open_rw(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)
        .with_context(|| format!("open SQLite database {}", path.display()))?;
    configure_connection(&conn)?;
    Ok(conn)
}

fn sqlite_immutable_ro_uri(path: &Path) -> Option<String> {
    let raw = path.to_str()?;
    let normalized = raw.replace('\\', "/");
    let mut encoded = String::with_capacity(normalized.len() + 24);
    encoded.push_str("file:");
    if normalized.len() >= 2 && normalized.as_bytes()[1] == b':' {
        encoded.push('/');
    }
    for ch in normalized.chars() {
        match ch {
            '%' => encoded.push_str("%25"),
            '?' => encoded.push_str("%3F"),
            '#' => encoded.push_str("%23"),
            _ => encoded.push(ch),
        }
    }
    encoded.push_str("?mode=ro&immutable=1");
    Some(encoded)
}

pub(super) fn open_ro(path: &Path) -> Result<Connection> {
    let wal_has_data = path
        .parent()
        .map(|dir| dir.join(DB_WAL_FILE))
        .and_then(|wal| fs::metadata(wal).ok())
        .is_some_and(|m| m.len() > 0);
    let conn = if !wal_has_data {
        if let Some(uri) = sqlite_immutable_ro_uri(path) {
            Connection::open_with_flags(
                uri,
                OpenFlags::SQLITE_OPEN_READ_ONLY
                    | OpenFlags::SQLITE_OPEN_URI
                    | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .with_context(|| {
                format!(
                    "open SQLite database immutable read-only {}",
                    path.display()
                )
            })?
        } else {
            Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .with_context(|| format!("open SQLite database read-only {}", path.display()))?
        }
    } else {
        Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("open SQLite database read-only {}", path.display()))?
    };
    configure_readonly_connection(&conn)?;
    Ok(conn)
}

pub(super) fn probe_sqlite_runtime() -> Result<(String, bool)> {
    let conn = Connection::open_in_memory().context("open in-memory SQLite connection")?;
    configure_connection(&conn)?;
    let sqlite_version: String = conn
        .query_row("SELECT sqlite_version()", [], |row| row.get(0))
        .context("query sqlite_version()")?;
    let fts5_enabled = conn
        .execute_batch("CREATE VIRTUAL TABLE _fts5_probe USING fts5(x); DROP TABLE _fts5_probe;")
        .is_ok();
    Ok((sqlite_version, fts5_enabled))
}

/// Idempotently create or upgrade `save.db` schema to v2 inside an active transaction.
/// Preserves existing `meta`, `docs`, and `fts_knowledge` rows when upgrading from v1.
pub(super) fn ensure_schema_v2_in_tx(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta (\n\
             key TEXT PRIMARY KEY,\n\
             value TEXT NOT NULL\n\
         );\n\
         CREATE TABLE IF NOT EXISTS docs (\n\
             doc_id INTEGER PRIMARY KEY AUTOINCREMENT,\n\
             source_kind TEXT NOT NULL,\n\
             source_id TEXT NOT NULL,\n\
             visibility TEXT NOT NULL,\n\
             title TEXT NOT NULL,\n\
             body TEXT NOT NULL\n\
         );\n\
         CREATE TABLE IF NOT EXISTS ledgers (\n\
             ledger_name TEXT PRIMARY KEY,\n\
             content_yaml TEXT NOT NULL,\n\
             content_sha256 TEXT NOT NULL,\n\
             imported_at TEXT NOT NULL\n\
         );\n\
         CREATE TABLE IF NOT EXISTS entities (\n\
             id TEXT PRIMARY KEY,\n\
             kind TEXT NOT NULL,\n\
             name TEXT NOT NULL,\n\
             visibility TEXT NOT NULL,\n\
             payload_json TEXT NOT NULL\n\
         );\n\
         CREATE TABLE IF NOT EXISTS clocks (\n\
             id TEXT PRIMARY KEY,\n\
             title TEXT NOT NULL,\n\
             kind TEXT NOT NULL,\n\
             segments INTEGER NOT NULL,\n\
             progress INTEGER NOT NULL,\n\
             state TEXT NOT NULL,\n\
             payload_json TEXT NOT NULL\n\
         );\n\
         CREATE TABLE IF NOT EXISTS memory_entries (\n\
             id TEXT PRIMARY KEY,\n\
             kind TEXT NOT NULL,\n\
             summary TEXT NOT NULL,\n\
             payload_json TEXT NOT NULL\n\
         );\n\
         CREATE TABLE IF NOT EXISTS sandbox_pois (\n\
             id TEXT PRIMARY KEY,\n\
             name TEXT NOT NULL,\n\
             distance TEXT NOT NULL,\n\
             status TEXT NOT NULL,\n\
             payload_json TEXT NOT NULL\n\
         );",
    )
    .context("ensure schema v2 relational tables")?;

    let fts_exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'fts_knowledge'",
            [],
            |row| row.get(0),
        )
        .context("check fts_knowledge table existence")?;
    if fts_exists == 0 {
        conn.execute_batch(
            "CREATE VIRTUAL TABLE fts_knowledge USING fts5(\n\
                 source_kind,\n\
                 source_id,\n\
                 visibility,\n\
                 title,\n\
                 body,\n\
                 content='docs',\n\
                 content_rowid='doc_id',\n\
                 tokenize='unicode61'\n\
             );",
        )
        .context("create fts_knowledge virtual table")?;
    }

    conn.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES ('schema_version', ?1)",
        params![SCHEMA_VERSION],
    )
    .context("set schema_version = 2")?;
    Ok(())
}

pub(super) fn checkpoint_wal(conn: &Connection) -> Result<()> {
    let _checkpoint: (i64, i64, i64) = conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .context("run PRAGMA wal_checkpoint(TRUNCATE)")?;
    Ok(())
}

mod cli;
mod extract;
mod health;
mod query;
mod sync;

#[cfg(test)]
mod tests;

pub use cli::run;
pub use extract::compute_source_fingerprint;
pub use health::{checkpoint_if_present, status, upgrade_schema_if_needed, verify};
pub use query::{
    query_clocks, query_entities, query_memory, query_sandbox_pois, query_table,
    search_shadow_index,
};
pub use sync::{
    export_yaml_ledgers, import_yaml_ledgers, rebuild_shadow_index, refresh_if_present,
};
