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

use anyhow::{bail, Context, Result};
use chrono::Utc;
use clap::{Subcommand, ValueEnum};
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_norway::Value as YamlValue;
use sha2::{Digest, Sha256};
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

const DEFAULT_SEARCH_LIMIT: usize = 20;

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
struct IndexDoc {
    source_kind: String,
    source_id: String,
    visibility: String,
    title: String,
    body: String,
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

fn open_rw(path: &Path) -> Result<Connection> {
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

fn open_ro(path: &Path) -> Result<Connection> {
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

fn probe_sqlite_runtime() -> Result<(String, bool)> {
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

/// Collect all existing indexed source files in deterministic sorted relative-path order.
fn collect_source_files(save_dir: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    const ROOT_FILES: [&str; 9] = [
        "canon.md",
        "clocks.yaml",
        "dm-secrets.md",
        "entities.yaml",
        "memory.yaml",
        "original.yaml",
        "relations.yaml",
        "reveals.yaml",
        "sandbox.yaml",
    ];

    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for rel in ROOT_FILES {
        let path = save_dir.join(rel);
        if path.is_file() {
            let bytes = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
            files.push((rel.to_string(), bytes));
        }
    }

    let sessions_dir = save_dir.join("Sessions");
    if sessions_dir.is_dir() {
        let mut session_paths: Vec<(String, PathBuf)> = Vec::new();
        for entry in fs::read_dir(&sessions_dir)
            .with_context(|| format!("read {}", sessions_dir.display()))?
        {
            let entry = entry?;
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("md") {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    session_paths.push((format!("Sessions/{name}"), path));
                }
            }
        }
        session_paths.sort_by(|a, b| a.0.cmp(&b.0));
        for (rel, path) in session_paths {
            let bytes = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
            files.push((rel, bytes));
        }
    }

    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

/// Compute a deterministic SHA-256 fingerprint over sorted relative paths + contents.
pub fn compute_source_fingerprint(save_dir: &Path) -> Result<String> {
    let files = collect_source_files(save_dir)?;
    Ok(fingerprint_from_files(&files))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn fingerprint_from_files(files: &[(String, Vec<u8>)]) -> String {
    let mut hasher = Sha256::new();
    for (rel, bytes) in files {
        hasher.update(rel.as_bytes());
        hasher.update([0u8]);
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
        hasher.update(b"\n");
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn yaml_i64(map: &serde_norway::Mapping, key: &str) -> Option<i64> {
    map.get(YamlValue::String(key.to_string()))
        .and_then(|v| match v {
            YamlValue::Number(n) => n
                .as_i64()
                .or_else(|| n.as_u64().and_then(|u| i64::try_from(u).ok())),
            YamlValue::String(s) => s.trim().parse::<i64>().ok(),
            _ => None,
        })
}

fn yaml_str(map: &serde_norway::Mapping, key: &str) -> Option<String> {
    map.get(YamlValue::String(key.to_string()))
        .and_then(|v| match v {
            YamlValue::String(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            }
            YamlValue::Number(n) => Some(n.to_string()),
            YamlValue::Bool(b) => Some(b.to_string()),
            _ => None,
        })
}

fn yaml_bool(map: &serde_norway::Mapping, key: &str) -> Option<bool> {
    map.get(YamlValue::String(key.to_string()))
        .and_then(|v| match v {
            YamlValue::Bool(b) => Some(*b),
            YamlValue::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "yes" | "1" => Some(true),
                "false" | "no" | "0" => Some(false),
                _ => None,
            },
            _ => None,
        })
}

fn yaml_string_list(map: &serde_norway::Mapping, key: &str) -> Vec<String> {
    match map.get(YamlValue::String(key.to_string())) {
        Some(YamlValue::Sequence(seq)) => seq
            .iter()
            .filter_map(|v| match v {
                YamlValue::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
                YamlValue::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn is_dm_only_mapping(map: &serde_norway::Mapping) -> bool {
    if yaml_bool(map, "dm_only") == Some(true) {
        return true;
    }
    if let Some(v) = map.get(YamlValue::String("hidden".to_string())) {
        match v {
            YamlValue::Bool(true) => return true,
            YamlValue::String(s)
                if !s.trim().is_empty() && !s.trim().eq_ignore_ascii_case("false") =>
            {
                return true;
            }
            _ => {}
        }
    }
    if let Some(vis) = yaml_str(map, "visibility") {
        let lower = vis.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "dm_only" | "dm-only" | "dm" | "hidden" | "private" | "secret"
        ) {
            return true;
        }
    }
    false
}

fn flatten_yaml_text(val: &YamlValue, out: &mut Vec<String>) {
    match val {
        YamlValue::Null => {}
        YamlValue::Bool(b) => out.push(b.to_string()),
        YamlValue::Number(n) => out.push(n.to_string()),
        YamlValue::String(s) => {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
        YamlValue::Sequence(seq) => {
            for item in seq {
                flatten_yaml_text(item, out);
            }
        }
        YamlValue::Mapping(map) => {
            for (k, v) in map {
                if let YamlValue::String(key) = k {
                    if matches!(key.as_str(), "dm_only" | "visibility" | "version") {
                        continue;
                    }
                    let mut parts = Vec::new();
                    flatten_yaml_text(v, &mut parts);
                    if !parts.is_empty() {
                        out.push(format!("{key}: {}", parts.join(", ")));
                    }
                } else {
                    flatten_yaml_text(v, out);
                }
            }
        }
        YamlValue::Tagged(tagged) => flatten_yaml_text(&tagged.value, out),
    }
}

fn index_entities_yaml(raw: &str, docs: &mut Vec<IndexDoc>) {
    let Ok(val) = serde_norway::from_str::<YamlValue>(raw) else {
        if !raw.trim().is_empty() {
            docs.push(IndexDoc {
                source_kind: "entity".to_string(),
                source_id: "entities.yaml".to_string(),
                visibility: "public".to_string(),
                title: "entities.yaml".to_string(),
                body: raw.trim().to_string(),
            });
        }
        return;
    };

    let items: Option<&Vec<YamlValue>> = match &val {
        YamlValue::Mapping(m) => m
            .get(YamlValue::String("entities".to_string()))
            .and_then(YamlValue::as_sequence),
        YamlValue::Sequence(seq) => Some(seq),
        _ => None,
    };

    let Some(items) = items else {
        return;
    };

    for (idx, item) in items.iter().enumerate() {
        let Some(map) = item.as_mapping() else {
            continue;
        };
        let source_id = yaml_str(map, "id")
            .or_else(|| yaml_str(map, "name"))
            .unwrap_or_else(|| format!("entity-{}", idx + 1));
        let name = yaml_str(map, "name").unwrap_or_else(|| source_id.clone());
        let visibility = if is_dm_only_mapping(map) {
            "dm_only"
        } else {
            "public"
        };
        let mut parts = Vec::new();
        flatten_yaml_text(item, &mut parts);
        docs.push(IndexDoc {
            source_kind: "entity".to_string(),
            source_id,
            visibility: visibility.to_string(),
            title: name,
            body: parts.join("\n"),
        });
    }
}

fn index_memory_yaml(raw: &str, docs: &mut Vec<IndexDoc>) {
    let Ok(val) = serde_norway::from_str::<YamlValue>(raw) else {
        if !raw.trim().is_empty() {
            docs.push(IndexDoc {
                source_kind: "memory".to_string(),
                source_id: "memory.yaml".to_string(),
                visibility: "public".to_string(),
                title: "memory.yaml".to_string(),
                body: raw.trim().to_string(),
            });
        }
        return;
    };

    let items: Option<&Vec<YamlValue>> = match &val {
        YamlValue::Mapping(m) => m
            .get(YamlValue::String("entries".to_string()))
            .or_else(|| m.get(YamlValue::String("memories".to_string())))
            .and_then(YamlValue::as_sequence),
        YamlValue::Sequence(seq) => Some(seq),
        _ => None,
    };

    let Some(items) = items else {
        return;
    };

    for (idx, item) in items.iter().enumerate() {
        let Some(map) = item.as_mapping() else {
            continue;
        };
        let source_id = yaml_str(map, "id").unwrap_or_else(|| format!("memory-{}", idx + 1));
        let source = yaml_str(map, "source").unwrap_or_default();
        let dm_by_source = !source.is_empty()
            && !matches!(
                source.to_ascii_lowercase().as_str(),
                "player-confirmed" | "public" | "player"
            );
        let visibility = if is_dm_only_mapping(map) || dm_by_source {
            "dm_only"
        } else {
            "public"
        };
        let text = yaml_str(map, "text").unwrap_or_default();
        let tags = yaml_string_list(map, "tags");
        let title = if tags.is_empty() {
            source_id.clone()
        } else {
            format!("{source_id} [{}]", tags.join(", "))
        };
        let mut body_parts = Vec::new();
        if !text.is_empty() {
            body_parts.push(text);
        }
        if !tags.is_empty() {
            body_parts.push(format!("tags: {}", tags.join(", ")));
        }
        if !source.is_empty() {
            body_parts.push(format!("source: {source}"));
        }
        if let Some(added_at) = yaml_str(map, "added_at") {
            body_parts.push(format!("added_at: {added_at}"));
        }
        if body_parts.is_empty() {
            flatten_yaml_text(item, &mut body_parts);
        }
        docs.push(IndexDoc {
            source_kind: "memory".to_string(),
            source_id,
            visibility: visibility.to_string(),
            title,
            body: body_parts.join("\n"),
        });
    }
}

fn index_sandbox_yaml(raw: &str, docs: &mut Vec<IndexDoc>) {
    let Ok(val) = serde_norway::from_str::<YamlValue>(raw) else {
        if !raw.trim().is_empty() {
            docs.push(IndexDoc {
                source_kind: "sandbox".to_string(),
                source_id: "sandbox.yaml".to_string(),
                visibility: "public".to_string(),
                title: "sandbox.yaml".to_string(),
                body: raw.trim().to_string(),
            });
        }
        return;
    };

    let Some(root) = val.as_mapping() else {
        return;
    };

    if let Some(town_val) = root.get(YamlValue::String("town".to_string())) {
        if let Some(town) = town_val.as_mapping() {
            let mut parts = Vec::new();
            flatten_yaml_text(town_val, &mut parts);
            if !parts.is_empty() {
                let title = yaml_str(town, "name").unwrap_or_else(|| "Sandbox Town".to_string());
                docs.push(IndexDoc {
                    source_kind: "sandbox".to_string(),
                    source_id: "town".to_string(),
                    visibility: "public".to_string(),
                    title,
                    body: parts.join("\n"),
                });
            }
        }
    }

    if let Some(crisis_val) = root.get(YamlValue::String("crisis".to_string())) {
        if let Some(crisis) = crisis_val.as_mapping() {
            let mut parts = Vec::new();
            flatten_yaml_text(crisis_val, &mut parts);
            if !parts.is_empty() {
                let title =
                    yaml_str(crisis, "title").unwrap_or_else(|| "Sandbox Crisis".to_string());
                docs.push(IndexDoc {
                    source_kind: "sandbox".to_string(),
                    source_id: "crisis".to_string(),
                    visibility: "public".to_string(),
                    title,
                    body: parts.join("\n"),
                });
            }
        }
    }

    if let Some(pois) = root
        .get(YamlValue::String("pois".to_string()))
        .and_then(YamlValue::as_sequence)
    {
        for (idx, poi_val) in pois.iter().enumerate() {
            let Some(poi) = poi_val.as_mapping() else {
                continue;
            };
            let source_id = yaml_str(poi, "id").unwrap_or_else(|| format!("poi-{}", idx + 1));
            let title = yaml_str(poi, "name").unwrap_or_else(|| source_id.clone());
            let mut parts = Vec::new();
            flatten_yaml_text(poi_val, &mut parts);
            docs.push(IndexDoc {
                source_kind: "sandbox".to_string(),
                source_id,
                visibility: "public".to_string(),
                title,
                body: parts.join("\n"),
            });
        }
    }

    if let Some(facts) = root
        .get(YamlValue::String("facts".to_string()))
        .and_then(YamlValue::as_sequence)
    {
        for (idx, fact_val) in facts.iter().enumerate() {
            let Some(fact) = fact_val.as_mapping() else {
                continue;
            };
            let source_id = yaml_str(fact, "id").unwrap_or_else(|| format!("fact-{}", idx + 1));
            let title = format!("Sandbox Fact {source_id}");
            let mut parts = Vec::new();
            flatten_yaml_text(fact_val, &mut parts);
            docs.push(IndexDoc {
                source_kind: "sandbox".to_string(),
                source_id,
                visibility: "public".to_string(),
                title,
                body: parts.join("\n"),
            });
        }
    }
}

fn index_clocks_yaml(raw: &str, docs: &mut Vec<IndexDoc>) {
    let Ok(val) = serde_norway::from_str::<YamlValue>(raw) else {
        if !raw.trim().is_empty() {
            docs.push(IndexDoc {
                source_kind: "clock".to_string(),
                source_id: "clocks.yaml".to_string(),
                visibility: "public".to_string(),
                title: "clocks.yaml".to_string(),
                body: raw.trim().to_string(),
            });
        }
        return;
    };

    let items: Option<&Vec<YamlValue>> = match &val {
        YamlValue::Mapping(m) => m
            .get(YamlValue::String("clocks".to_string()))
            .and_then(YamlValue::as_sequence),
        YamlValue::Sequence(seq) => Some(seq),
        _ => None,
    };

    let Some(items) = items else {
        return;
    };

    for (idx, item) in items.iter().enumerate() {
        let Some(map) = item.as_mapping() else {
            continue;
        };
        let source_id = yaml_str(map, "id").unwrap_or_else(|| format!("clock-{}", idx + 1));
        let title = yaml_str(map, "name").unwrap_or_else(|| source_id.clone());
        let visibility = if is_dm_only_mapping(map) {
            "dm_only"
        } else {
            "public"
        };
        let mut parts = Vec::new();
        flatten_yaml_text(item, &mut parts);
        docs.push(IndexDoc {
            source_kind: "clock".to_string(),
            source_id,
            visibility: visibility.to_string(),
            title,
            body: parts.join("\n"),
        });
    }
}

fn markdown_title(content: &str, fallback: &str) -> String {
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("# ") {
            let t = rest.trim();
            if !t.is_empty() {
                return t.to_string();
            }
        }
    }
    fallback.to_string()
}

fn collect_docs(files: &[(String, Vec<u8>)]) -> Vec<IndexDoc> {
    let mut docs = Vec::new();
    for (rel, bytes) in files {
        let text = String::from_utf8_lossy(bytes);
        match rel.as_str() {
            "entities.yaml" => index_entities_yaml(&text, &mut docs),
            "memory.yaml" => index_memory_yaml(&text, &mut docs),
            "sandbox.yaml" => index_sandbox_yaml(&text, &mut docs),
            "clocks.yaml" => index_clocks_yaml(&text, &mut docs),
            "canon.md" => {
                if !text.trim().is_empty() {
                    docs.push(IndexDoc {
                        source_kind: "canon".to_string(),
                        source_id: "canon.md".to_string(),
                        visibility: "public".to_string(),
                        title: markdown_title(&text, "canon.md"),
                        body: text.trim().to_string(),
                    });
                }
            }
            "dm-secrets.md" => {
                if !text.trim().is_empty() {
                    docs.push(IndexDoc {
                        source_kind: "dm_secret".to_string(),
                        source_id: "dm-secrets.md".to_string(),
                        visibility: "dm_only".to_string(),
                        title: markdown_title(&text, "dm-secrets.md"),
                        body: text.trim().to_string(),
                    });
                }
            }
            other
                if other.starts_with("Sessions/")
                    && other.ends_with(".md")
                    && !text.trim().is_empty() =>
            {
                let filename = other.strip_prefix("Sessions/").unwrap_or(other);
                docs.push(IndexDoc {
                    source_kind: "session".to_string(),
                    source_id: other.to_string(),
                    visibility: "public".to_string(),
                    title: markdown_title(&text, filename),
                    body: text.trim().to_string(),
                });
            }
            _ => {}
        }
    }
    docs
}

fn extract_entity_rows(raw: &str) -> Vec<EntityRow> {
    let Ok(val) = serde_norway::from_str::<YamlValue>(raw) else {
        return Vec::new();
    };
    let items: Option<&Vec<YamlValue>> = match &val {
        YamlValue::Mapping(m) => m
            .get(YamlValue::String("entities".to_string()))
            .and_then(YamlValue::as_sequence),
        YamlValue::Sequence(seq) => Some(seq),
        _ => None,
    };
    let Some(items) = items else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let Some(map) = item.as_mapping() else {
            continue;
        };
        let id = yaml_str(map, "id")
            .or_else(|| yaml_str(map, "name"))
            .unwrap_or_else(|| format!("entity-{}", idx + 1));
        let kind = yaml_str(map, "type")
            .or_else(|| yaml_str(map, "kind"))
            .unwrap_or_else(|| "unknown".to_string());
        let name = yaml_str(map, "name").unwrap_or_else(|| id.clone());
        let visibility = if is_dm_only_mapping(map) {
            "dm_only"
        } else {
            "public"
        }
        .to_string();
        let payload_json = serde_json::to_string(item).unwrap_or_else(|_| "{}".to_string());
        rows.push(EntityRow {
            id,
            kind,
            name,
            visibility,
            payload_json,
        });
    }
    rows
}

fn extract_clock_rows(raw: &str) -> Vec<ClockRow> {
    let Ok(val) = serde_norway::from_str::<YamlValue>(raw) else {
        return Vec::new();
    };
    let items: Option<&Vec<YamlValue>> = match &val {
        YamlValue::Mapping(m) => m
            .get(YamlValue::String("clocks".to_string()))
            .and_then(YamlValue::as_sequence),
        YamlValue::Sequence(seq) => Some(seq),
        _ => None,
    };
    let Some(items) = items else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let Some(map) = item.as_mapping() else {
            continue;
        };
        let id = yaml_str(map, "id").unwrap_or_else(|| format!("clock-{}", idx + 1));
        let title = yaml_str(map, "title")
            .or_else(|| yaml_str(map, "name"))
            .unwrap_or_else(|| id.clone());
        let kind = yaml_str(map, "kind")
            .or_else(|| yaml_str(map, "faction"))
            .unwrap_or_else(|| "clock".to_string());
        let segments = yaml_i64(map, "segments").unwrap_or(0);
        let progress = yaml_i64(map, "progress")
            .or_else(|| yaml_i64(map, "filled"))
            .unwrap_or(0);
        let state = yaml_str(map, "state")
            .or_else(|| yaml_str(map, "status"))
            .unwrap_or_else(|| "active".to_string());
        let payload_json = serde_json::to_string(item).unwrap_or_else(|_| "{}".to_string());
        rows.push(ClockRow {
            id,
            title,
            kind,
            segments,
            progress,
            state,
            payload_json,
        });
    }
    rows
}

fn extract_memory_rows(raw: &str) -> Vec<MemoryRow> {
    let Ok(val) = serde_norway::from_str::<YamlValue>(raw) else {
        return Vec::new();
    };
    let items: Option<&Vec<YamlValue>> = match &val {
        YamlValue::Mapping(m) => m
            .get(YamlValue::String("entries".to_string()))
            .or_else(|| m.get(YamlValue::String("memories".to_string())))
            .and_then(YamlValue::as_sequence),
        YamlValue::Sequence(seq) => Some(seq),
        _ => None,
    };
    let Some(items) = items else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let Some(map) = item.as_mapping() else {
            continue;
        };
        let id = yaml_str(map, "id").unwrap_or_else(|| format!("memory-{}", idx + 1));
        let kind = yaml_str(map, "kind")
            .or_else(|| yaml_str(map, "source"))
            .unwrap_or_else(|| "memory".to_string());
        let summary = yaml_str(map, "summary")
            .or_else(|| yaml_str(map, "text"))
            .unwrap_or_default();
        let payload_json = serde_json::to_string(item).unwrap_or_else(|_| "{}".to_string());
        rows.push(MemoryRow {
            id,
            kind,
            summary,
            payload_json,
        });
    }
    rows
}

fn extract_sandbox_poi_rows(raw: &str) -> Vec<SandboxPoiRow> {
    let Ok(val) = serde_norway::from_str::<YamlValue>(raw) else {
        return Vec::new();
    };
    let Some(root) = val.as_mapping() else {
        return Vec::new();
    };
    let Some(pois) = root
        .get(YamlValue::String("pois".to_string()))
        .and_then(YamlValue::as_sequence)
    else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for (idx, poi_val) in pois.iter().enumerate() {
        let Some(poi) = poi_val.as_mapping() else {
            continue;
        };
        let id = yaml_str(poi, "id").unwrap_or_else(|| format!("poi-{}", idx + 1));
        let name = yaml_str(poi, "name").unwrap_or_else(|| id.clone());
        let distance = yaml_str(poi, "distance").unwrap_or_default();
        let status = yaml_str(poi, "status").unwrap_or_else(|| "unvisited".to_string());
        let payload_json = serde_json::to_string(poi_val).unwrap_or_else(|_| "{}".to_string());
        rows.push(SandboxPoiRow {
            id,
            name,
            distance,
            status,
            payload_json,
        });
    }
    rows
}

struct LedgerSnapshot {
    ledger_name: String,
    content_yaml: String,
    content_sha256: String,
}

fn collect_ledgers(files: &[(String, Vec<u8>)]) -> Result<Vec<LedgerSnapshot>> {
    let mut out = Vec::new();
    for (rel, bytes) in files {
        if LEDGER_FILES.contains(&rel.as_str()) {
            let content_yaml = String::from_utf8(bytes.clone())
                .with_context(|| format!("ledger {rel} is not valid UTF-8"))?;
            let content_sha256 = sha256_hex(bytes);
            out.push(LedgerSnapshot {
                ledger_name: rel.clone(),
                content_yaml,
                content_sha256,
            });
        }
    }
    Ok(out)
}

/// Inspect the shadow index without modifying any files on disk.
pub fn status(save_dir: &Path) -> Result<DbStatus> {
    let path = db_path(save_dir);
    let (sqlite_version, fts5_enabled) = probe_sqlite_runtime()?;
    let current_fingerprint = compute_source_fingerprint(save_dir)?;

    if !path.is_file() {
        return Ok(DbStatus {
            path: path.display().to_string(),
            exists: false,
            freshness: Freshness::Missing,
            schema_version: None,
            sqlite_version,
            fts5_enabled,
            ledger_count: 0,
            total_docs: 0,
            counts_by_kind: BTreeMap::new(),
            built_at: None,
            source_fingerprint: None,
            current_fingerprint,
        });
    }

    let Ok(conn) = open_ro(&path) else {
        return Ok(DbStatus {
            path: path.display().to_string(),
            exists: true,
            freshness: Freshness::Stale,
            schema_version: None,
            sqlite_version,
            fts5_enabled,
            ledger_count: 0,
            total_docs: 0,
            counts_by_kind: BTreeMap::new(),
            built_at: None,
            source_fingerprint: None,
            current_fingerprint,
        });
    };

    let read_meta = |key: &str| -> Option<String> {
        conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
            row.get::<_, String>(0)
        })
        .ok()
    };

    let schema_version = read_meta("schema_version");
    let built_at = read_meta("built_at");
    let source_fingerprint = read_meta("source_fingerprint");

    let ledger_count: usize = conn
        .query_row("SELECT COUNT(*) FROM ledgers", [], |row| {
            row.get::<_, i64>(0)
        })
        .ok()
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0);

    let mut counts_by_kind = BTreeMap::new();
    let mut total_docs = 0usize;
    if let Ok(mut stmt) = conn
        .prepare("SELECT source_kind, COUNT(*) FROM docs GROUP BY source_kind ORDER BY source_kind")
    {
        if let Ok(rows) = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        }) {
            for row in rows.flatten() {
                let count = usize::try_from(row.1).unwrap_or(0);
                total_docs += count;
                counts_by_kind.insert(row.0, count);
            }
        }
    }

    let freshness = if schema_version.as_deref() == Some(SCHEMA_VERSION)
        && source_fingerprint.as_deref() == Some(current_fingerprint.as_str())
    {
        Freshness::Fresh
    } else {
        Freshness::Stale
    };

    Ok(DbStatus {
        path: path.display().to_string(),
        exists: true,
        freshness,
        schema_version,
        sqlite_version,
        fts5_enabled,
        ledger_count,
        total_docs,
        counts_by_kind,
        built_at,
        source_fingerprint,
        current_fingerprint,
    })
}

/// Idempotently create or upgrade `save.db` schema to v2 inside an active transaction.
/// Preserves existing `meta`, `docs`, and `fts_knowledge` rows when upgrading from v1.
fn ensure_schema_v2_in_tx(conn: &Connection) -> Result<()> {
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

fn checkpoint_wal(conn: &Connection) -> Result<()> {
    let _checkpoint: (i64, i64, i64) = conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .context("run PRAGMA wal_checkpoint(TRUNCATE)")?;
    Ok(())
}

/// Flush any pending SQLite WAL frames into `save.db` with `PRAGMA wal_checkpoint(TRUNCATE)`.
///
/// Returns `Ok(false)` when `save.db` does not exist (no-op for YAML-only saves),
/// or `Ok(true)` after opening `save.db` read-write and checkpointing the WAL.
pub fn checkpoint_if_present(save_dir: &Path) -> Result<bool> {
    let path = db_path(save_dir);
    if !path.is_file() {
        return Ok(false);
    }
    let conn = open_rw(&path)?;
    checkpoint_wal(&conn)?;
    Ok(true)
}

/// Verify `Saves/<slot>/save.db` SQLite integrity, schema version, FTS5 availability,
/// and per-ledger SHA-256 sync state against disk YAML files (read-only).
pub fn verify(save_dir: &Path) -> Result<VerifyReport> {
    let path = db_path(save_dir);
    let (sqlite_version, fts5_enabled) = probe_sqlite_runtime()?;

    if !path.is_file() {
        return Ok(VerifyReport {
            path: path.display().to_string(),
            exists: false,
            ok: true,
            status: "missing".to_string(),
            integrity_ok: true,
            integrity_messages: Vec::new(),
            schema_version: None,
            schema_valid: false,
            sqlite_version,
            fts5_enabled,
            ledgers: Vec::new(),
        });
    }

    let conn = match open_ro(&path) {
        Ok(c) => c,
        Err(err) => {
            return Ok(VerifyReport {
                path: path.display().to_string(),
                exists: true,
                ok: false,
                status: "corrupt".to_string(),
                integrity_ok: false,
                integrity_messages: vec![format!("{err:#}")],
                schema_version: None,
                schema_valid: false,
                sqlite_version,
                fts5_enabled,
                ledgers: Vec::new(),
            });
        }
    };

    let (integrity_ok, integrity_messages) = match conn.prepare("PRAGMA integrity_check;") {
        Ok(mut stmt) => match stmt.query_map([], |row| row.get::<_, String>(0)) {
            Ok(rows) => {
                let mut msgs = Vec::new();
                for r in rows {
                    match r {
                        Ok(s) => msgs.push(s),
                        Err(err) => msgs.push(err.to_string()),
                    }
                }
                let ok = msgs.len() == 1 && msgs[0].eq_ignore_ascii_case("ok");
                (ok, if ok { Vec::new() } else { msgs })
            }
            Err(err) => (false, vec![err.to_string()]),
        },
        Err(err) => (false, vec![err.to_string()]),
    };

    let schema_version: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_version'",
            [],
            |row| row.get(0),
        )
        .ok();
    let schema_valid = schema_version.as_deref() == Some(SCHEMA_VERSION);

    let mut db_ledgers: BTreeMap<String, String> = BTreeMap::new();
    if let Ok(mut stmt) = conn.prepare("SELECT ledger_name, content_sha256 FROM ledgers") {
        if let Ok(rows) = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        }) {
            for (name, sha) in rows.flatten() {
                db_ledgers.insert(name, sha);
            }
        }
    }

    let mut ledgers = Vec::with_capacity(LEDGER_FILES.len());
    for ledger_name in LEDGER_FILES {
        let disk_path = save_dir.join(ledger_name);
        let disk_sha256 = if disk_path.is_file() {
            let bytes =
                fs::read(&disk_path).with_context(|| format!("read {}", disk_path.display()))?;
            Some(sha256_hex(&bytes))
        } else {
            None
        };
        let db_sha256 = db_ledgers.get(ledger_name).cloned();
        let state = match (&disk_sha256, &db_sha256) {
            (Some(d), Some(b)) if d == b => LedgerSyncState::Synced,
            (Some(_), _) => LedgerSyncState::YamlAhead,
            (None, Some(_)) => LedgerSyncState::DbOnly,
            (None, None) => LedgerSyncState::MissingBoth,
        };
        ledgers.push(LedgerVerifyEntry {
            ledger: ledger_name.to_string(),
            state,
            disk_sha256,
            db_sha256,
        });
    }

    let ok = integrity_ok && schema_valid && fts5_enabled;
    let status = if !integrity_ok {
        "corrupt"
    } else if !schema_valid || !fts5_enabled {
        "invalid_schema"
    } else {
        "ok"
    }
    .to_string();

    Ok(VerifyReport {
        path: path.display().to_string(),
        exists: true,
        ok,
        status,
        integrity_ok,
        integrity_messages,
        schema_version,
        schema_valid,
        sqlite_version,
        fts5_enabled,
        ledgers,
    })
}

/// Upgrade an existing v1 `save.db` to Schema v2 idempotently in place,
/// preserving `meta`, `docs`, and `fts_knowledge`. Returns `Ok(true)` if an
/// upgrade was performed, or `Ok(false)` if already at v2.
pub fn upgrade_schema_if_needed(save_dir: &Path) -> Result<bool> {
    let path = db_path(save_dir);
    let conn = open_rw(&path)?;
    conn.execute_batch("BEGIN IMMEDIATE;")
        .context("begin immediate transaction for schema upgrade")?;

    let result = (|| -> Result<bool> {
        let current_ver: Option<String> = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'schema_version'",
                [],
                |row| row.get(0),
            )
            .ok();
        let v2_tables_present: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master \
                 WHERE type = 'table' \
                   AND name IN ('ledgers', 'entities', 'clocks', 'memory_entries', 'sandbox_pois')",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if current_ver.as_deref() == Some(SCHEMA_VERSION) && v2_tables_present == 5 {
            return Ok(false);
        }
        ensure_schema_v2_in_tx(&conn)?;
        Ok(true)
    })();

    match result {
        Ok(upgraded) => {
            conn.execute_batch("COMMIT;")
                .context("commit schema upgrade transaction")?;
            checkpoint_wal(&conn)?;
            Ok(upgraded)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK;");
            Err(err)
        }
    }
}

struct SyncOutcome {
    path: String,
    timestamp: String,
    source_fingerprint: String,
    ledgers: BTreeMap<String, String>,
    table_counts: BTreeMap<String, usize>,
    total_docs: usize,
    counts_by_kind: BTreeMap<String, usize>,
}

fn sync_save_db(save_dir: &Path) -> Result<SyncOutcome> {
    let files = collect_source_files(save_dir)?;
    let source_fingerprint = fingerprint_from_files(&files);
    let docs = collect_docs(&files);
    let ledgers = collect_ledgers(&files)?;

    let mut entity_rows = Vec::new();
    let mut clock_rows = Vec::new();
    let mut memory_rows = Vec::new();
    let mut sandbox_poi_rows = Vec::new();

    for ledger in &ledgers {
        match ledger.ledger_name.as_str() {
            "entities.yaml" => entity_rows = extract_entity_rows(&ledger.content_yaml),
            "clocks.yaml" => clock_rows = extract_clock_rows(&ledger.content_yaml),
            "memory.yaml" => memory_rows = extract_memory_rows(&ledger.content_yaml),
            "sandbox.yaml" => sandbox_poi_rows = extract_sandbox_poi_rows(&ledger.content_yaml),
            _ => {}
        }
    }

    let timestamp = Utc::now().to_rfc3339();
    let path = db_path(save_dir);

    let conn = open_rw(&path)?;
    conn.execute_batch("BEGIN IMMEDIATE;")
        .context("begin immediate transaction")?;

    let write_result = (|| -> Result<()> {
        ensure_schema_v2_in_tx(&conn)?;

        conn.execute_batch(
            "DELETE FROM ledgers;\n\
             DELETE FROM entities;\n\
             DELETE FROM clocks;\n\
             DELETE FROM memory_entries;\n\
             DELETE FROM sandbox_pois;\n\
             DELETE FROM docs;",
        )
        .context("clear existing rows before transactional sync")?;

        {
            let mut meta_stmt = conn
                .prepare("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)")
                .context("prepare meta upsert")?;
            meta_stmt.execute(params!["schema_version", SCHEMA_VERSION])?;
            meta_stmt.execute(params!["built_at", &timestamp])?;
            meta_stmt.execute(params!["source_fingerprint", &source_fingerprint])?;
        }

        {
            let mut ledger_stmt = conn
                .prepare(
                    "INSERT INTO ledgers (ledger_name, content_yaml, content_sha256, imported_at) \
                     VALUES (?1, ?2, ?3, ?4)",
                )
                .context("prepare ledgers insert")?;
            for ledger in &ledgers {
                ledger_stmt.execute(params![
                    &ledger.ledger_name,
                    &ledger.content_yaml,
                    &ledger.content_sha256,
                    &timestamp
                ])?;
            }
        }

        {
            let mut entity_stmt = conn
                .prepare(
                    "INSERT OR REPLACE INTO entities (id, kind, name, visibility, payload_json) \
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )
                .context("prepare entities insert")?;
            for row in &entity_rows {
                entity_stmt.execute(params![
                    &row.id,
                    &row.kind,
                    &row.name,
                    &row.visibility,
                    &row.payload_json
                ])?;
            }
        }

        {
            let mut clock_stmt = conn
                .prepare(
                    "INSERT OR REPLACE INTO clocks (id, title, kind, segments, progress, state, payload_json) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                )
                .context("prepare clocks insert")?;
            for row in &clock_rows {
                clock_stmt.execute(params![
                    &row.id,
                    &row.title,
                    &row.kind,
                    row.segments,
                    row.progress,
                    &row.state,
                    &row.payload_json
                ])?;
            }
        }

        {
            let mut mem_stmt = conn
                .prepare(
                    "INSERT OR REPLACE INTO memory_entries (id, kind, summary, payload_json) \
                     VALUES (?1, ?2, ?3, ?4)",
                )
                .context("prepare memory_entries insert")?;
            for row in &memory_rows {
                mem_stmt.execute(params![&row.id, &row.kind, &row.summary, &row.payload_json])?;
            }
        }

        {
            let mut poi_stmt = conn
                .prepare(
                    "INSERT OR REPLACE INTO sandbox_pois (id, name, distance, status, payload_json) \
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )
                .context("prepare sandbox_pois insert")?;
            for row in &sandbox_poi_rows {
                poi_stmt.execute(params![
                    &row.id,
                    &row.name,
                    &row.distance,
                    &row.status,
                    &row.payload_json
                ])?;
            }
        }

        {
            let mut doc_stmt = conn
                .prepare(
                    "INSERT INTO docs (source_kind, source_id, visibility, title, body) \
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )
                .context("prepare docs insert")?;
            for doc in &docs {
                doc_stmt.execute(params![
                    &doc.source_kind,
                    &doc.source_id,
                    &doc.visibility,
                    &doc.title,
                    &doc.body
                ])?;
            }
        }

        conn.execute(
            "INSERT INTO fts_knowledge(fts_knowledge) VALUES('rebuild')",
            [],
        )
        .context("sync fts_knowledge")?;
        Ok(())
    })();

    match write_result {
        Ok(()) => {
            conn.execute_batch("COMMIT;")
                .context("commit save.db transaction")?;
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK;");
            return Err(err);
        }
    }

    checkpoint_wal(&conn)?;

    let mut counts_by_kind = BTreeMap::new();
    for doc in &docs {
        *counts_by_kind.entry(doc.source_kind.clone()).or_insert(0) += 1;
    }

    let mut ledger_map = BTreeMap::new();
    for ledger in &ledgers {
        ledger_map.insert(ledger.ledger_name.clone(), ledger.content_sha256.clone());
    }

    let mut table_counts = BTreeMap::new();
    table_counts.insert("ledgers".to_string(), ledgers.len());
    table_counts.insert("entities".to_string(), entity_rows.len());
    table_counts.insert("clocks".to_string(), clock_rows.len());
    table_counts.insert("memory_entries".to_string(), memory_rows.len());
    table_counts.insert("sandbox_pois".to_string(), sandbox_poi_rows.len());
    table_counts.insert("docs".to_string(), docs.len());

    Ok(SyncOutcome {
        path: path.display().to_string(),
        timestamp,
        source_fingerprint,
        ledgers: ledger_map,
        table_counts,
        total_docs: docs.len(),
        counts_by_kind,
    })
}

/// Rebuild `Saves/<slot>/save.db` inside `BEGIN IMMEDIATE ... COMMIT` and flush WAL.
pub fn rebuild_shadow_index(save_dir: &Path) -> Result<RebuildSummary> {
    let out = sync_save_db(save_dir)?;
    Ok(RebuildSummary {
        path: out.path,
        schema_version: SCHEMA_VERSION.to_string(),
        built_at: out.timestamp,
        source_fingerprint: out.source_fingerprint,
        ledger_count: out.ledgers.len(),
        total_docs: out.total_docs,
        counts_by_kind: out.counts_by_kind,
    })
}

/// If `Saves/<slot>/save.db` already exists and is stale relative to the
/// current YAML/Markdown files, rebuild it in place; otherwise no-op.
/// Never creates `save.db` on YAML-only saves.
pub fn refresh_if_present(save_dir: &Path) -> Result<bool> {
    if !db_path(save_dir).is_file() {
        return Ok(false);
    }
    let st = status(save_dir)?;
    if st.freshness == Freshness::Fresh {
        return Ok(false);
    }
    rebuild_shadow_index(save_dir)?;
    Ok(true)
}

/// Import all present YAML ledgers + index documents into `save.db` atomically.
pub fn import_yaml_ledgers(save_dir: &Path) -> Result<ImportSummary> {
    let out = sync_save_db(save_dir)?;
    Ok(ImportSummary {
        path: out.path,
        schema_version: SCHEMA_VERSION.to_string(),
        imported_at: out.timestamp,
        source_fingerprint: out.source_fingerprint,
        ledger_count: out.ledgers.len(),
        ledgers: out.ledgers,
        table_counts: out.table_counts,
    })
}

fn validate_ledger_filename(name: &str) -> Result<()> {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name == "."
    {
        bail!("invalid ledger_name in save.db: `{name}`");
    }
    Ok(())
}

/// Export all YAML ledgers stored in `save.db` to `out_dir` (or back to `save_dir`),
/// verifying every written file's SHA-256 matches `content_sha256` stored in SQLite.
pub fn export_yaml_ledgers(save_dir: &Path, out_dir: Option<&Path>) -> Result<ExportSummary> {
    let target_dir = out_dir.unwrap_or(save_dir);
    let path = db_path(save_dir);
    if !path.is_file() {
        bail!(
            "{} does not exist (run `talkdnd db import-yaml` first)",
            path.display()
        );
    }

    let conn = open_ro(&path)?;
    let mut stmt = conn
        .prepare(
            "SELECT ledger_name, content_yaml, content_sha256 FROM ledgers ORDER BY ledger_name",
        )
        .context(
            "query ledgers table (run `talkdnd db import-yaml` to upgrade save.db to schema v2)",
        )?;

    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .context("read ledgers rows")?;

    let mut entries = Vec::new();
    for row in rows {
        entries.push(row?);
    }

    fs::create_dir_all(target_dir)
        .with_context(|| format!("create export directory {}", target_dir.display()))?;

    let mut exported = Vec::with_capacity(entries.len());
    for (ledger_name, content_yaml, expected_sha256) in entries {
        validate_ledger_filename(&ledger_name)?;
        let content_bytes = content_yaml.as_bytes();
        let mem_sha = sha256_hex(content_bytes);
        if mem_sha != expected_sha256 {
            bail!(
                "SHA-256 mismatch in save.db for {ledger_name}: stored={expected_sha256}, actual={mem_sha}"
            );
        }

        let dest = target_dir.join(&ledger_name);
        let tmp = target_dir.join(format!(".{ledger_name}.tmp.{}", std::process::id()));
        fs::write(&tmp, content_bytes)
            .with_context(|| format!("write temporary export {}", tmp.display()))?;
        fs::rename(&tmp, &dest)
            .with_context(|| format!("move {} to {}", tmp.display(), dest.display()))?;

        let written_bytes =
            fs::read(&dest).with_context(|| format!("verify exported {}", dest.display()))?;
        let written_sha = sha256_hex(&written_bytes);
        if written_sha != expected_sha256 {
            bail!(
                "SHA-256 verification failed after writing {}: expected={expected_sha256}, actual={written_sha}",
                dest.display()
            );
        }

        exported.push(ExportedLedger {
            ledger_name,
            path: dest.display().to_string(),
            sha256: written_sha,
            bytes: written_bytes.len(),
        });
    }

    Ok(ExportSummary {
        target_dir: target_dir.display().to_string(),
        ledger_count: exported.len(),
        ledgers: exported,
    })
}

/// Query structured `entities` rows directly from SQLite.
/// Hides `dm_only` entries unless `include_dm` is true.
pub fn query_entities(save_dir: &Path, include_dm: bool) -> Result<Vec<EntityRow>> {
    let conn = open_ro(&db_path(save_dir))?;
    let sql = if include_dm {
        "SELECT id, kind, name, visibility, payload_json FROM entities ORDER BY id"
    } else {
        "SELECT id, kind, name, visibility, payload_json FROM entities WHERE visibility != 'dm_only' ORDER BY id"
    };
    let mut stmt = conn.prepare(sql).context("prepare entities query")?;
    let rows = stmt
        .query_map([], |row| {
            Ok(EntityRow {
                id: row.get(0)?,
                kind: row.get(1)?,
                name: row.get(2)?,
                visibility: row.get(3)?,
                payload_json: row.get(4)?,
            })
        })
        .context("execute entities query")?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

/// Query structured `clocks` rows directly from SQLite.
pub fn query_clocks(save_dir: &Path) -> Result<Vec<ClockRow>> {
    let conn = open_ro(&db_path(save_dir))?;
    let mut stmt = conn
        .prepare("SELECT id, title, kind, segments, progress, state, payload_json FROM clocks ORDER BY id")
        .context("prepare clocks query")?;
    let rows = stmt
        .query_map([], |row| {
            Ok(ClockRow {
                id: row.get(0)?,
                title: row.get(1)?,
                kind: row.get(2)?,
                segments: row.get(3)?,
                progress: row.get(4)?,
                state: row.get(5)?,
                payload_json: row.get(6)?,
            })
        })
        .context("execute clocks query")?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

/// Query structured `memory_entries` rows directly from SQLite.
pub fn query_memory(save_dir: &Path) -> Result<Vec<MemoryRow>> {
    let conn = open_ro(&db_path(save_dir))?;
    let mut stmt = conn
        .prepare("SELECT id, kind, summary, payload_json FROM memory_entries ORDER BY id")
        .context("prepare memory_entries query")?;
    let rows = stmt
        .query_map([], |row| {
            Ok(MemoryRow {
                id: row.get(0)?,
                kind: row.get(1)?,
                summary: row.get(2)?,
                payload_json: row.get(3)?,
            })
        })
        .context("execute memory_entries query")?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

/// Query structured `sandbox_pois` rows directly from SQLite.
pub fn query_sandbox_pois(save_dir: &Path) -> Result<Vec<SandboxPoiRow>> {
    let conn = open_ro(&db_path(save_dir))?;
    let mut stmt = conn
        .prepare("SELECT id, name, distance, status, payload_json FROM sandbox_pois ORDER BY id")
        .context("prepare sandbox_pois query")?;
    let rows = stmt
        .query_map([], |row| {
            Ok(SandboxPoiRow {
                id: row.get(0)?,
                name: row.get(1)?,
                distance: row.get(2)?,
                status: row.get(3)?,
                payload_json: row.get(4)?,
            })
        })
        .context("execute sandbox_pois query")?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

/// Dispatch a structured SQLite table query.
pub fn query_table(save_dir: &Path, table: QueryTable, include_dm: bool) -> Result<QueryResult> {
    match table {
        QueryTable::Entities => Ok(QueryResult::Entities(query_entities(save_dir, include_dm)?)),
        QueryTable::Clocks => Ok(QueryResult::Clocks(query_clocks(save_dir)?)),
        QueryTable::Memory => Ok(QueryResult::Memory(query_memory(save_dir)?)),
        QueryTable::Sandbox => Ok(QueryResult::Sandbox(query_sandbox_pois(save_dir)?)),
    }
}

fn contains_cjk_or_non_ascii_script(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(
            c as u32,
            0x3000..=0x303F // CJK symbols & punctuation
            | 0x3040..=0x30FF // Hiragana / Katakana
            | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0xFF00..=0xFFEF // Fullwidth forms
        )
    })
}

fn build_fts5_query(raw: &str) -> Option<String> {
    if contains_cjk_or_non_ascii_script(raw) {
        return None;
    }
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }
    // Only use FTS5 when every token is clean Latin/alphanumeric (with optional
    // inner hyphen/underscore/apostrophe); punctuation-heavy queries fall back
    // to substring LIKE.
    let mut quoted = Vec::with_capacity(tokens.len());
    for tok in tokens {
        if !tok
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '\''))
        {
            return None;
        }
        if !tok.chars().any(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        let escaped = tok.replace('"', "\"\"");
        quoted.push(format!("\"{escaped}\""));
    }
    Some(quoted.join(" "))
}

fn escape_like_pattern(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('%');
    for ch in raw.to_lowercase().chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out.push('%');
    out
}

fn make_snippet(body: &str, query: &str) -> String {
    let clean: String = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if clean.is_empty() {
        return String::new();
    }
    let lower_body = clean.to_lowercase();
    let lower_query = query.trim().to_lowercase();
    let max_chars = 120usize;

    if let Some(byte_idx) = lower_body.find(&lower_query) {
        let match_char_idx = lower_body[..byte_idx].chars().count();
        let chars: Vec<char> = clean.chars().collect();
        let start = match_char_idx.saturating_sub(30);
        let end = (start + max_chars).min(chars.len());
        let mut snippet = String::new();
        if start > 0 {
            snippet.push_str("...");
        }
        snippet.extend(&chars[start..end]);
        if end < chars.len() {
            snippet.push_str("...");
        }
        snippet
    } else {
        let chars: Vec<char> = clean.chars().collect();
        if chars.len() <= max_chars {
            clean
        } else {
            let mut snippet: String = chars[..max_chars].iter().collect();
            snippet.push_str("...");
            snippet
        }
    }
}

/// Search `Saves/<slot>/save.db` (must already exist; callers handle auto-rebuild).
pub fn search_shadow_index(
    save_dir: &Path,
    query: &str,
    include_dm: bool,
    limit: usize,
) -> Result<Vec<SearchHit>> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let effective_limit = if limit == 0 {
        DEFAULT_SEARCH_LIMIT
    } else {
        limit
    } as i64;

    let conn = open_ro(&db_path(save_dir))?;

    if let Some(fts_query) = build_fts5_query(trimmed) {
        let fts_sql = if include_dm {
            "SELECT d.source_kind, d.source_id, d.visibility, d.title, \
                    snippet(fts_knowledge, 4, '[', ']', '...', 16) AS snip \
             FROM fts_knowledge \
             JOIN docs d ON d.doc_id = fts_knowledge.rowid \
             WHERE fts_knowledge MATCH ?1 \
             ORDER BY bm25(fts_knowledge), d.doc_id \
             LIMIT ?2"
        } else {
            "SELECT d.source_kind, d.source_id, d.visibility, d.title, \
                    snippet(fts_knowledge, 4, '[', ']', '...', 16) AS snip \
             FROM fts_knowledge \
             JOIN docs d ON d.doc_id = fts_knowledge.rowid \
             WHERE fts_knowledge MATCH ?1 AND d.visibility = 'public' \
             ORDER BY bm25(fts_knowledge), d.doc_id \
             LIMIT ?2"
        };

        if let Ok(mut stmt) = conn.prepare(fts_sql) {
            if let Ok(rows) = stmt.query_map(params![&fts_query, effective_limit], |row| {
                Ok(SearchHit {
                    source_kind: row.get(0)?,
                    source_id: row.get(1)?,
                    visibility: row.get(2)?,
                    title: row.get(3)?,
                    snippet: row.get(4)?,
                })
            }) {
                let hits: Vec<SearchHit> = rows.filter_map(Result::ok).collect();
                if !hits.is_empty() {
                    return Ok(hits);
                }
            }
        }
    }

    // Fallback: case-insensitive substring LIKE over docs (supports CJK and punctuation).
    let pattern = escape_like_pattern(trimmed);
    let like_sql = if include_dm {
        "SELECT source_kind, source_id, visibility, title, body \
         FROM docs \
         WHERE LOWER(title) LIKE ?1 ESCAPE '\\' \
            OR LOWER(body) LIKE ?1 ESCAPE '\\' \
            OR LOWER(source_id) LIKE ?1 ESCAPE '\\' \
         ORDER BY CASE WHEN LOWER(title) LIKE ?1 ESCAPE '\\' THEN 0 ELSE 1 END, doc_id \
         LIMIT ?2"
    } else {
        "SELECT source_kind, source_id, visibility, title, body \
         FROM docs \
         WHERE visibility = 'public' \
           AND (LOWER(title) LIKE ?1 ESCAPE '\\' \
                OR LOWER(body) LIKE ?1 ESCAPE '\\' \
                OR LOWER(source_id) LIKE ?1 ESCAPE '\\') \
         ORDER BY CASE WHEN LOWER(title) LIKE ?1 ESCAPE '\\' THEN 0 ELSE 1 END, doc_id \
         LIMIT ?2"
    };

    let mut stmt = conn
        .prepare(like_sql)
        .context("prepare LIKE fallback search")?;
    let rows = stmt
        .query_map(params![&pattern, effective_limit], |row| {
            let body: String = row.get(4)?;
            Ok(SearchHit {
                source_kind: row.get(0)?,
                source_id: row.get(1)?,
                visibility: row.get(2)?,
                title: row.get(3)?,
                snippet: make_snippet(&body, trimmed),
            })
        })
        .context("execute LIKE fallback search")?;

    let mut hits = Vec::new();
    for row in rows {
        hits.push(row?);
    }
    Ok(hits)
}

/// CLI entrypoint for `talkdnd db status|rebuild|import-yaml|export-yaml|query|search|verify`.
pub fn run(root: &Path, save_dir: &Path, cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Status { json } => {
            let st = status(save_dir)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&st)?);
            } else {
                println!("save.db: {}", st.path);
                println!("status: {} (exists: {})", st.freshness.as_str(), st.exists);
                println!(
                    "sqlite: {} (fts5: {})",
                    st.sqlite_version,
                    if st.fts5_enabled {
                        "enabled"
                    } else {
                        "disabled"
                    }
                );
                if let Some(sv) = &st.schema_version {
                    println!("schema_version: {sv}");
                }
                println!("ledger_count: {}", st.ledger_count);
                println!("total_docs: {}", st.total_docs);
                if !st.counts_by_kind.is_empty() {
                    let parts: Vec<String> = st
                        .counts_by_kind
                        .iter()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect();
                    println!("counts_by_kind: {}", parts.join(", "));
                }
            }
            Ok(())
        }
        Cmd::Rebuild { json } => {
            // Note: `talkdnd:db-rebuild` is `AdoptedWrite`, so `lib.rs::run`
            // already holds the SAVE lock on protocol-enabled saves.
            let summary = rebuild_shadow_index(save_dir)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&summary)?);
            } else {
                println!(
                    "rebuilt {} (schema v{}, {} ledgers, {} docs)",
                    summary.path, summary.schema_version, summary.ledger_count, summary.total_docs
                );
                if !summary.counts_by_kind.is_empty() {
                    let parts: Vec<String> = summary
                        .counts_by_kind
                        .iter()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect();
                    println!("counts_by_kind: {}", parts.join(", "));
                }
            }
            Ok(())
        }
        Cmd::ImportYaml { json } => {
            // Note: `talkdnd:db-import` is `AdoptedWrite`, so `lib.rs::run`
            // already holds the SAVE lock on protocol-enabled saves.
            let summary = import_yaml_ledgers(save_dir)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&summary)?);
            } else {
                println!(
                    "imported {} ledger(s) into {} (schema v{})",
                    summary.ledger_count, summary.path, summary.schema_version
                );
                if !summary.ledgers.is_empty() {
                    let names: Vec<String> = summary.ledgers.keys().cloned().collect();
                    println!("ledgers: {}", names.join(", "));
                }
                if !summary.table_counts.is_empty() {
                    let parts: Vec<String> = summary
                        .table_counts
                        .iter()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect();
                    println!("tables: {}", parts.join(", "));
                }
            }
            Ok(())
        }
        Cmd::ExportYaml { out, json } => {
            // Note: when `out` is None, `lib.rs::run` routes to `talkdnd:db-export`
            // (`AdoptedWrite`) and holds the SAVE lock on protocol-enabled saves.
            // When `out` is Some(dir), it exports cleanly without writing to the save slot.
            let summary = export_yaml_ledgers(save_dir, out.as_deref())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&summary)?);
            } else {
                println!(
                    "exported {} ledger(s) to {} (SHA-256 verified)",
                    summary.ledger_count, summary.target_dir
                );
                for item in &summary.ledgers {
                    println!(
                        "  {} ({} bytes, sha256={})",
                        item.ledger_name, item.bytes, item.sha256
                    );
                }
            }
            Ok(())
        }
        Cmd::Query {
            table,
            include_dm,
            json,
        } => {
            let st = status(save_dir)?;
            if st.freshness != Freshness::Fresh {
                let _lock = if ::advancement_lock::has_protocol(save_dir) {
                    Some(
                        crate::service::guards::hold_ordinary_save_lock(
                            root,
                            save_dir,
                            "talkdnd:db-import",
                        )
                        .map_err(|e| anyhow::anyhow!("{}", e.message()))?,
                    )
                } else {
                    None
                };
                import_yaml_ledgers(save_dir)?;
            }
            let result = query_table(save_dir, table, include_dm)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                match result {
                    QueryResult::Entities(rows) => {
                        if rows.is_empty() {
                            println!("no entities");
                        } else {
                            for row in rows {
                                let vis_tag = if row.visibility == "dm_only" {
                                    " [DM]"
                                } else {
                                    ""
                                };
                                println!("[{}] {} — {}{}", row.kind, row.id, row.name, vis_tag);
                            }
                        }
                    }
                    QueryResult::Clocks(rows) => {
                        if rows.is_empty() {
                            println!("no clocks");
                        } else {
                            for row in rows {
                                println!(
                                    "[{}] {} — {} ({}/{}, {})",
                                    row.kind,
                                    row.id,
                                    row.title,
                                    row.progress,
                                    row.segments,
                                    row.state
                                );
                            }
                        }
                    }
                    QueryResult::Memory(rows) => {
                        if rows.is_empty() {
                            println!("no memory entries");
                        } else {
                            for row in rows {
                                println!("[{}] {} — {}", row.kind, row.id, row.summary);
                            }
                        }
                    }
                    QueryResult::Sandbox(rows) => {
                        if rows.is_empty() {
                            println!("no sandbox POIs");
                        } else {
                            for row in rows {
                                println!(
                                    "{} — {} (distance: {}, status: {})",
                                    row.id, row.name, row.distance, row.status
                                );
                            }
                        }
                    }
                }
            }
            Ok(())
        }
        Cmd::Search {
            query,
            include_dm,
            limit,
            json,
        } => {
            let query_str = query.join(" ");
            let st = status(save_dir)?;
            if st.freshness != Freshness::Fresh {
                let _lock = if ::advancement_lock::has_protocol(save_dir) {
                    Some(
                        crate::service::guards::hold_ordinary_save_lock(
                            root,
                            save_dir,
                            "talkdnd:db-rebuild",
                        )
                        .map_err(|e| anyhow::anyhow!("{}", e.message()))?,
                    )
                } else {
                    None
                };
                rebuild_shadow_index(save_dir)?;
            }
            let hits = search_shadow_index(save_dir, &query_str, include_dm, limit)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&hits)?);
            } else if hits.is_empty() {
                println!("no hits for `{query_str}`");
            } else {
                for (idx, hit) in hits.iter().enumerate() {
                    let vis_tag = if hit.visibility == "dm_only" {
                        " [DM]"
                    } else {
                        ""
                    };
                    println!(
                        "{}. [{}] {} — {}{}",
                        idx + 1,
                        hit.source_kind,
                        hit.source_id,
                        hit.title,
                        vis_tag
                    );
                    if !hit.snippet.is_empty() {
                        println!("   {}", hit.snippet);
                    }
                }
            }
            Ok(())
        }
        Cmd::Verify { json } => {
            let report = verify(save_dir)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("save.db: {}", report.path);
                println!(
                    "status: {} (exists: {}, ok: {})",
                    report.status, report.exists, report.ok
                );
                println!(
                    "sqlite: {} (fts5: {})",
                    report.sqlite_version,
                    if report.fts5_enabled {
                        "enabled"
                    } else {
                        "disabled"
                    }
                );
                if report.exists {
                    println!(
                        "integrity_check: {}",
                        if report.integrity_ok { "ok" } else { "FAILED" }
                    );
                    for msg in &report.integrity_messages {
                        println!("  integrity_error: {msg}");
                    }
                    println!(
                        "schema_version: {} (valid: {})",
                        report.schema_version.as_deref().unwrap_or("unknown"),
                        report.schema_valid
                    );
                    println!("ledgers:");
                    for entry in &report.ledgers {
                        println!("  {}: {}", entry.ledger, entry.state.as_str());
                    }
                }
            }
            if !report.ok {
                bail!(
                    "save.db verification failed (status={}, integrity_ok={}, schema_valid={}, fts5_enabled={})",
                    report.status,
                    report.integrity_ok,
                    report.schema_valid,
                    report.fts5_enabled
                );
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_save(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "talkdnd-savedb-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Sessions")).unwrap();
        dir
    }

    fn seed_sample_save(dir: &Path) {
        fs::write(
            dir.join("entities.yaml"),
            r#"version: 1
entities:
  - id: npc-elara
    type: npc
    name: Elara Moonwhisper
    aliases: [Silver Sage]
    status: active
    dm_only: false
    attitude: friendly
  - id: npc-shadow-broker
    type: npc
    name: Shadow Broker
    status: active
    dm_only: true
  - id: loc-old-mill
    type: location
    name: 幽影磨坊
    visibility: public
  - id: item-obsidian-key
    type: item
    name: 黑曜石钥匙
    hidden: true
"#,
        )
        .unwrap();

        fs::write(
            dir.join("memory.yaml"),
            r#"version: 1
entries:
  - id: M-001
    text: The party swore an oath to protect Willowbrook.
    source: player-confirmed
    added_at: "2030-01-02 10:00"
    tags: [oath]
  - id: M-002
    text: Secret cult infiltration inside the town council.
    source: manual
    added_at: "2030-01-02 10:05"
"#,
        )
        .unwrap();

        fs::write(
            dir.join("sandbox.yaml"),
            r#"version: 1
town:
  name: 橡木镇
  summary: 边境伐木小镇，近期雾气异常浓重。
crisis:
  title: 枯萎之雾
  summary: 森林深处的古树正在枯萎。
pois:
  - id: poi-watchtower
    name: 断壁瞭望塔
    distance: 半日路程
    hook: 夜间常有蓝光闪烁
facts:
  - id: F-001
    text: 铁匠铺的学徒见过一只会说话的渡鸦。
"#,
        )
        .unwrap();

        fs::write(
            dir.join("clocks.yaml"),
            r#"version: 1
clocks:
  - id: clk-ritual
    name: Blood Moon Ritual
    faction: Crimson Order
    segments: 6
    filled: 2
    consequence: The valley falls under eternal twilight.
    dm_only: false
"#,
        )
        .unwrap();

        fs::write(
            dir.join("canon.md"),
            "# World Canon\n\nThe Sunken Spire glows whenever a dragon approaches.\n",
        )
        .unwrap();

        fs::write(
            dir.join("dm-secrets.md"),
            "# DM Secrets\n\nMayor Aldric is actually a disguised doppelganger plotting with the Crimson Order.\n黑曜石祭坛藏在钟楼地下。\n",
        )
        .unwrap();

        fs::write(
            dir.join("Sessions/2030-01-02-session-01.md"),
            "# Session 01: Arrival\n\nThe party arrived at Willowbrook and met Elara Moonwhisper at the tavern.\n他们在橡木镇打听到了枯萎之雾的传闻。\n",
        )
        .unwrap();
    }

    #[test]
    fn sqlite_and_fts5_bundled_are_available() {
        let (version, fts5) = probe_sqlite_runtime().unwrap();
        assert!(!version.is_empty(), "sqlite_version should be non-empty");
        assert!(fts5, "bundled SQLite must have FTS5 enabled");
    }

    #[test]
    fn rebuild_checkpoints_wal_and_tracks_status_transitions() {
        let dir = temp_save("status-transitions");
        seed_sample_save(&dir);

        // 1. Missing before first build.
        let st0 = status(&dir).unwrap();
        assert!(!st0.exists);
        assert_eq!(st0.freshness, Freshness::Missing);
        assert!(!db_path(&dir).exists(), "status must not create save.db");

        // 2. Rebuild -> Fresh, and WAL is truncated.
        let summary = rebuild_shadow_index(&dir).unwrap();
        assert_eq!(summary.schema_version, "2");
        assert_eq!(summary.ledger_count, 4);
        assert!(summary.total_docs >= 10);
        assert!(db_path(&dir).is_file());
        if let Ok(meta) = fs::metadata(dir.join(DB_WAL_FILE)) {
            assert_eq!(meta.len(), 0, "WAL should be truncated after rebuild");
        }

        let st1 = status(&dir).unwrap();
        assert!(st1.exists);
        assert_eq!(st1.freshness, Freshness::Fresh);
        assert_eq!(st1.schema_version.as_deref(), Some("2"));
        assert_eq!(st1.ledger_count, 4);
        assert!(st1.fts5_enabled);
        assert_eq!(st1.total_docs, summary.total_docs);

        // 3. Modify a source file -> Stale.
        fs::write(
            dir.join("canon.md"),
            "# World Canon\n\nUpdated canon entry with new lore.\n",
        )
        .unwrap();
        let st2 = status(&dir).unwrap();
        assert_eq!(st2.freshness, Freshness::Stale);

        // 4. Rebuild again -> Fresh.
        let summary2 = rebuild_shadow_index(&dir).unwrap();
        assert_ne!(summary.source_fingerprint, summary2.source_fingerprint);
        let st3 = status(&dir).unwrap();
        assert_eq!(st3.freshness, Freshness::Fresh);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn english_fts5_and_chinese_cjk_search_work_accurately() {
        let dir = temp_save("search-en-zh");
        seed_sample_save(&dir);
        rebuild_shadow_index(&dir).unwrap();

        // English FTS5 search
        let en_hits = search_shadow_index(&dir, "Moonwhisper", false, 10).unwrap();
        assert!(
            en_hits.iter().any(|h| h.source_id == "npc-elara"),
            "expected entity hit for Moonwhisper: {en_hits:?}"
        );
        assert!(
            en_hits.iter().any(|h| h.source_kind == "session"),
            "expected session hit for Moonwhisper: {en_hits:?}"
        );

        // Multi-word English FTS5 search
        let spire_hits = search_shadow_index(&dir, "Sunken Spire", false, 10).unwrap();
        assert_eq!(spire_hits.len(), 1);
        assert_eq!(spire_hits[0].source_kind, "canon");

        // Chinese (CJK) search via LIKE fallback
        let zh_hits = search_shadow_index(&dir, "枯萎之雾", false, 10).unwrap();
        assert!(
            zh_hits.iter().any(|h| h.source_kind == "sandbox"),
            "expected sandbox hit for 枯萎之雾: {zh_hits:?}"
        );
        assert!(
            zh_hits.iter().any(|h| h.source_kind == "session"),
            "expected session hit for 枯萎之雾: {zh_hits:?}"
        );

        let mill_hits = search_shadow_index(&dir, "幽影磨坊", false, 10).unwrap();
        assert_eq!(mill_hits.len(), 1);
        assert_eq!(mill_hits[0].source_id, "loc-old-mill");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn visibility_isolation_hides_dm_only_unless_included() {
        let dir = temp_save("visibility");
        seed_sample_save(&dir);
        rebuild_shadow_index(&dir).unwrap();

        // dm-secrets.md English term hidden by default
        let pub_secret = search_shadow_index(&dir, "doppelganger", false, 10).unwrap();
        assert!(
            pub_secret.is_empty(),
            "dm-secrets.md must not leak in public search: {pub_secret:?}"
        );
        let dm_secret = search_shadow_index(&dir, "doppelganger", true, 10).unwrap();
        assert_eq!(dm_secret.len(), 1);
        assert_eq!(dm_secret[0].source_kind, "dm_secret");
        assert_eq!(dm_secret[0].visibility, "dm_only");

        // dm-secrets.md Chinese term hidden by default
        let pub_zh_secret = search_shadow_index(&dir, "黑曜石祭坛", false, 10).unwrap();
        assert!(pub_zh_secret.is_empty());
        let dm_zh_secret = search_shadow_index(&dir, "黑曜石祭坛", true, 10).unwrap();
        assert_eq!(dm_zh_secret.len(), 1);
        assert_eq!(dm_zh_secret[0].source_kind, "dm_secret");

        // dm_only entity & hidden entity & manual memory hidden by default
        assert!(search_shadow_index(&dir, "Shadow Broker", false, 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            search_shadow_index(&dir, "Shadow Broker", true, 10)
                .unwrap()
                .len(),
            1
        );

        assert!(search_shadow_index(&dir, "黑曜石钥匙", false, 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            search_shadow_index(&dir, "黑曜石钥匙", true, 10)
                .unwrap()
                .len(),
            1
        );

        assert!(search_shadow_index(&dir, "infiltration", false, 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            search_shadow_index(&dir, "infiltration", true, 10)
                .unwrap()
                .len(),
            1
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn schema_v1_upgrades_idempotently_to_v2_preserving_existing_docs() {
        let dir = temp_save("v1-to-v2");
        seed_sample_save(&dir);

        // Manually create a Schema v1 save.db with meta, docs, and fts_knowledge only.
        {
            let conn = open_rw(&db_path(&dir)).unwrap();
            conn.execute_batch(
                "BEGIN IMMEDIATE;\n\
                 CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);\n\
                 CREATE TABLE docs (\n\
                     doc_id INTEGER PRIMARY KEY AUTOINCREMENT,\n\
                     source_kind TEXT NOT NULL,\n\
                     source_id TEXT NOT NULL,\n\
                     visibility TEXT NOT NULL,\n\
                     title TEXT NOT NULL,\n\
                     body TEXT NOT NULL\n\
                 );\n\
                 CREATE VIRTUAL TABLE fts_knowledge USING fts5(\n\
                     source_kind, source_id, visibility, title, body,\n\
                     content='docs', content_rowid='doc_id', tokenize='unicode61'\n\
                 );\n\
                 INSERT INTO meta (key, value) VALUES ('schema_version', '1');\n\
                 INSERT INTO meta (key, value) VALUES ('built_at', '2030-01-01T00:00:00Z');\n\
                 INSERT INTO docs (source_kind, source_id, visibility, title, body)\n\
                     VALUES ('canon', 'canon.md', 'public', 'World Canon', 'The Sunken Spire glows.');\n\
                 INSERT INTO fts_knowledge(fts_knowledge) VALUES('rebuild');\n\
                 COMMIT;",
            )
            .unwrap();
            checkpoint_wal(&conn).unwrap();
        }

        // v1 status reports schema_version = "1", ledger_count = 0, and Stale.
        let st_v1 = status(&dir).unwrap();
        assert_eq!(st_v1.schema_version.as_deref(), Some("1"));
        assert_eq!(st_v1.ledger_count, 0);
        assert_eq!(st_v1.freshness, Freshness::Stale);

        // First upgrade transitions v1 -> v2 and preserves existing docs & FTS5 search.
        assert!(upgrade_schema_if_needed(&dir).unwrap());
        let st_v2 = status(&dir).unwrap();
        assert_eq!(st_v2.schema_version.as_deref(), Some("2"));
        assert_eq!(st_v2.total_docs, 1);
        let hits = search_shadow_index(&dir, "Sunken Spire", false, 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].source_id, "canon.md");

        // Second upgrade is idempotent (no-op).
        assert!(!upgrade_schema_if_needed(&dir).unwrap());

        // Subsequent import-yaml populates v2 ledgers and marks Fresh.
        let imp = import_yaml_ledgers(&dir).unwrap();
        assert_eq!(imp.schema_version, "2");
        assert_eq!(imp.ledger_count, 4);
        assert_eq!(status(&dir).unwrap().freshness, Freshness::Fresh);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lossless_yaml_roundtrip_import_and_export_matches_bytes_and_sha256() {
        let dir = temp_save("roundtrip");
        seed_sample_save(&dir);

        let ledgers = [
            "entities.yaml",
            "clocks.yaml",
            "memory.yaml",
            "sandbox.yaml",
        ];
        let mut original_bytes = BTreeMap::new();
        let mut original_hashes = BTreeMap::new();
        for name in ledgers {
            let bytes = fs::read(dir.join(name)).unwrap();
            original_hashes.insert(name.to_string(), sha256_hex(&bytes));
            original_bytes.insert(name.to_string(), bytes);
        }

        let imp = import_yaml_ledgers(&dir).unwrap();
        assert_eq!(imp.schema_version, "2");
        assert_eq!(imp.ledger_count, 4);
        for name in ledgers {
            assert_eq!(imp.ledgers.get(name), original_hashes.get(name));
        }
        assert_eq!(imp.table_counts.get("entities"), Some(&4));
        assert_eq!(imp.table_counts.get("clocks"), Some(&1));
        assert_eq!(imp.table_counts.get("memory_entries"), Some(&2));
        assert_eq!(imp.table_counts.get("sandbox_pois"), Some(&1));

        let export_dir = temp_save("roundtrip-out");
        let exp = export_yaml_ledgers(&dir, Some(&export_dir)).unwrap();
        assert_eq!(exp.ledger_count, 4);

        for name in ledgers {
            let exported_bytes = fs::read(export_dir.join(name)).unwrap();
            assert_eq!(
                exported_bytes, original_bytes[name],
                "byte-for-byte mismatch on {name}"
            );
            assert_eq!(
                sha256_hex(&exported_bytes),
                original_hashes[name],
                "SHA-256 mismatch on {name}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&export_dir);
    }

    #[test]
    fn sql_queries_return_structured_rows_and_filter_dm_only_entities() {
        let dir = temp_save("sql-queries");
        seed_sample_save(&dir);
        import_yaml_ledgers(&dir).unwrap();

        // Entities: public view hides dm_only/hidden entities.
        let pub_entities = query_entities(&dir, false).unwrap();
        let pub_ids: Vec<&str> = pub_entities.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(pub_ids, vec!["loc-old-mill", "npc-elara"]);
        assert!(pub_entities.iter().all(|e| e.visibility == "public"));

        // Entities: --include-dm returns all 4 entities.
        let all_entities = query_entities(&dir, true).unwrap();
        assert_eq!(all_entities.len(), 4);
        assert!(all_entities
            .iter()
            .any(|e| e.id == "npc-shadow-broker" && e.visibility == "dm_only"));
        assert!(all_entities
            .iter()
            .any(|e| e.id == "item-obsidian-key" && e.visibility == "dm_only"));

        // Clocks
        let clocks = query_clocks(&dir).unwrap();
        assert_eq!(clocks.len(), 1);
        assert_eq!(clocks[0].id, "clk-ritual");
        assert_eq!(clocks[0].title, "Blood Moon Ritual");
        assert_eq!(clocks[0].kind, "Crimson Order");
        assert_eq!(clocks[0].segments, 6);
        assert_eq!(clocks[0].progress, 2);
        assert_eq!(clocks[0].state, "active");

        // Memory
        let memories = query_memory(&dir).unwrap();
        assert_eq!(memories.len(), 2);
        assert_eq!(memories[0].id, "M-001");
        assert_eq!(memories[0].kind, "player-confirmed");
        assert!(memories[0].summary.contains("Willowbrook"));

        // Sandbox POIs
        let pois = query_sandbox_pois(&dir).unwrap();
        assert_eq!(pois.len(), 1);
        assert_eq!(pois[0].id, "poi-watchtower");
        assert_eq!(pois[0].name, "断壁瞭望塔");
        assert_eq!(pois[0].distance, "半日路程");
        assert_eq!(pois[0].status, "unvisited");

        // Dispatch via query_table
        assert!(matches!(
            query_table(&dir, QueryTable::Entities, false).unwrap(),
            QueryResult::Entities(rows) if rows.len() == 2
        ));
        assert!(matches!(
            query_table(&dir, QueryTable::Clocks, false).unwrap(),
            QueryResult::Clocks(rows) if rows.len() == 1
        ));
        assert!(matches!(
            query_table(&dir, QueryTable::Memory, false).unwrap(),
            QueryResult::Memory(rows) if rows.len() == 2
        ));
        assert!(matches!(
            query_table(&dir, QueryTable::Sandbox, false).unwrap(),
            QueryResult::Sandbox(rows) if rows.len() == 1
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn checkpoint_if_present_handles_absent_and_present_db() {
        let dir = temp_save("checkpoint-wal");
        seed_sample_save(&dir);

        // Absent save.db -> Ok(false) and does not create save.db.
        assert!(!checkpoint_if_present(&dir).unwrap());
        assert!(!db_path(&dir).exists());

        // Create save.db and leave an uncheckpointed WAL write.
        import_yaml_ledgers(&dir).unwrap();
        {
            let conn = open_rw(&db_path(&dir)).unwrap();
            conn.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('wal_test', 'pending')",
                [],
            )
            .unwrap();
        }

        // checkpoint_if_present flushes and truncates the WAL and returns Ok(true).
        assert!(checkpoint_if_present(&dir).unwrap());
        if let Ok(meta) = fs::metadata(dir.join(DB_WAL_FILE)) {
            assert_eq!(
                meta.len(),
                0,
                "WAL should be truncated after checkpoint_if_present"
            );
        }

        // Verify the committed write is readable from save.db.
        let conn = open_ro(&db_path(&dir)).unwrap();
        let val: String = conn
            .query_row("SELECT value FROM meta WHERE key = 'wal_test'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(val, "pending");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn verify_reports_missing_synced_yaml_ahead_db_only_and_corrupt() {
        let dir = temp_save("verify-states");
        seed_sample_save(&dir);

        // 1. Missing save.db -> exists=false, ok=true, status="missing"
        let r0 = verify(&dir).unwrap();
        assert!(!r0.exists);
        assert!(r0.ok);
        assert_eq!(r0.status, "missing");
        assert!(!db_path(&dir).exists(), "verify must not create save.db");

        // 2. Right after import-yaml -> ok=true, present ledgers are synced, absent are missing_both.
        import_yaml_ledgers(&dir).unwrap();
        let r1 = verify(&dir).unwrap();
        assert!(r1.exists);
        assert!(r1.ok);
        assert_eq!(r1.status, "ok");
        assert!(r1.integrity_ok);
        assert!(r1.schema_valid);
        assert_eq!(r1.schema_version.as_deref(), Some("2"));
        assert!(r1.fts5_enabled);
        assert_eq!(r1.ledgers.len(), LEDGER_FILES.len());

        let state_of = |report: &VerifyReport, name: &str| -> LedgerSyncState {
            report
                .ledgers
                .iter()
                .find(|e| e.ledger == name)
                .unwrap_or_else(|| panic!("missing ledger {name} in verify report"))
                .state
        };

        assert_eq!(state_of(&r1, "entities.yaml"), LedgerSyncState::Synced);
        assert_eq!(state_of(&r1, "clocks.yaml"), LedgerSyncState::Synced);
        assert_eq!(state_of(&r1, "memory.yaml"), LedgerSyncState::Synced);
        assert_eq!(state_of(&r1, "sandbox.yaml"), LedgerSyncState::Synced);
        assert_eq!(
            state_of(&r1, "relations.yaml"),
            LedgerSyncState::MissingBoth
        );
        assert_eq!(state_of(&r1, "reveals.yaml"), LedgerSyncState::MissingBoth);
        assert_eq!(state_of(&r1, "original.yaml"), LedgerSyncState::MissingBoth);

        // 3. Modify a disk YAML file -> yaml_ahead.
        fs::write(
            dir.join("entities.yaml"),
            "version: 1\nentities:\n  - id: npc-modified\n    type: npc\n    name: Modified\n",
        )
        .unwrap();
        let r2 = verify(&dir).unwrap();
        assert!(r2.ok);
        assert!(r2.integrity_ok);
        assert_eq!(state_of(&r2, "entities.yaml"), LedgerSyncState::YamlAhead);
        assert_eq!(state_of(&r2, "clocks.yaml"), LedgerSyncState::Synced);

        // 4. Remove a disk YAML file that was imported -> db_only.
        fs::remove_file(dir.join("clocks.yaml")).unwrap();
        let r3 = verify(&dir).unwrap();
        assert!(r3.ok);
        assert!(r3.integrity_ok);
        assert_eq!(state_of(&r3, "clocks.yaml"), LedgerSyncState::DbOnly);
        assert_eq!(state_of(&r3, "entities.yaml"), LedgerSyncState::YamlAhead);
        assert_eq!(state_of(&r3, "memory.yaml"), LedgerSyncState::Synced);

        // 5. Corrupted save.db -> integrity_ok=false, ok=false, status="corrupt".
        fs::write(db_path(&dir), b"not a valid sqlite database file").unwrap();
        let r4 = verify(&dir).unwrap();
        assert!(r4.exists);
        assert!(!r4.ok);
        assert!(!r4.integrity_ok);
        assert_eq!(r4.status, "corrupt");

        let _ = fs::remove_dir_all(&dir);
    }
}
