//! Phase F1: Embedded SQLite + FTS5 shadow read-only index (`Saves/<slot>/save.db`).
//!
//! YAML and Markdown files in `Saves/<slot>/` remain the authoritative source
//! of truth in Phase F1. `save.db` is a derived, rebuildable index that speeds
//! up full-text search across campaign entities, memories, sandbox state,
//! clocks, canon, session logs, and (when explicitly requested) DM secrets.
//!
//! Every write rebuilds inside `BEGIN IMMEDIATE ... COMMIT` and checkpoints the
//! WAL with `PRAGMA wal_checkpoint(TRUNCATE)` so `save.db` is flushed cleanly
//! to a single deterministic file.

use anyhow::{Context, Result};
use chrono::Utc;
use clap::Subcommand;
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
/// Current shadow-index schema version.
pub const SCHEMA_VERSION: &str = "1";

const DEFAULT_SEARCH_LIMIT: usize = 20;

/// Subcommands under `talkdnd db`.
#[derive(Subcommand, Clone)]
pub enum Cmd {
    /// Inspect shadow index status (existence, freshness, SQLite/FTS5 info, doc counts)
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
    pub total_docs: usize,
    pub counts_by_kind: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub source_kind: String,
    pub source_id: String,
    pub visibility: String,
    pub title: String,
    pub snippet: String,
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

fn open_ro(path: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("open SQLite database read-only {}", path.display()))?;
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
    const ROOT_FILES: [&str; 6] = [
        "canon.md",
        "clocks.yaml",
        "dm-secrets.md",
        "entities.yaml",
        "memory.yaml",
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
        total_docs,
        counts_by_kind,
        built_at,
        source_fingerprint,
        current_fingerprint,
    })
}

/// Rebuild `Saves/<slot>/save.db` inside `BEGIN IMMEDIATE ... COMMIT` and flush WAL.
pub fn rebuild_shadow_index(save_dir: &Path) -> Result<RebuildSummary> {
    let files = collect_source_files(save_dir)?;
    let source_fingerprint = fingerprint_from_files(&files);
    let docs = collect_docs(&files);
    let built_at = Utc::now().to_rfc3339();
    let path = db_path(save_dir);

    let conn = open_rw(&path)?;
    conn.execute_batch("BEGIN IMMEDIATE;")
        .context("begin immediate transaction")?;

    let write_result = (|| -> Result<()> {
        conn.execute_batch(
            "DROP TABLE IF EXISTS fts_knowledge;\n\
             DROP TABLE IF EXISTS docs;\n\
             DROP TABLE IF EXISTS meta;\n\
             CREATE TABLE meta (\n\
                 key TEXT PRIMARY KEY,\n\
                 value TEXT NOT NULL\n\
             );\n\
             CREATE TABLE docs (\n\
                 doc_id INTEGER PRIMARY KEY AUTOINCREMENT,\n\
                 source_kind TEXT NOT NULL,\n\
                 source_id TEXT NOT NULL,\n\
                 visibility TEXT NOT NULL,\n\
                 title TEXT NOT NULL,\n\
                 body TEXT NOT NULL\n\
             );\n\
             CREATE VIRTUAL TABLE fts_knowledge USING fts5(\n\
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
        .context("create shadow index schema v1")?;

        {
            let mut meta_stmt = conn
                .prepare("INSERT INTO meta (key, value) VALUES (?1, ?2)")
                .context("prepare meta insert")?;
            meta_stmt.execute(params!["schema_version", SCHEMA_VERSION])?;
            meta_stmt.execute(params!["built_at", &built_at])?;
            meta_stmt.execute(params!["source_fingerprint", &source_fingerprint])?;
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
                .context("commit shadow index transaction")?;
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK;");
            return Err(err);
        }
    }

    // Flush WAL cleanly into the main database file.
    let _checkpoint: (i64, i64, i64) = conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .context("run PRAGMA wal_checkpoint(TRUNCATE)")?;

    let mut counts_by_kind = BTreeMap::new();
    for doc in &docs {
        *counts_by_kind.entry(doc.source_kind.clone()).or_insert(0) += 1;
    }

    Ok(RebuildSummary {
        path: path.display().to_string(),
        schema_version: SCHEMA_VERSION.to_string(),
        built_at,
        source_fingerprint,
        total_docs: docs.len(),
        counts_by_kind,
    })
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

/// CLI entrypoint for `talkdnd db status|rebuild|search`.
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
                    "rebuilt {} (schema v{}, {} docs)",
                    summary.path, summary.schema_version, summary.total_docs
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
        assert_eq!(summary.schema_version, "1");
        assert!(summary.total_docs >= 10);
        assert!(db_path(&dir).is_file());
        if let Ok(meta) = fs::metadata(dir.join(DB_WAL_FILE)) {
            assert_eq!(meta.len(), 0, "WAL should be truncated after rebuild");
        }

        let st1 = status(&dir).unwrap();
        assert!(st1.exists);
        assert_eq!(st1.freshness, Freshness::Fresh);
        assert_eq!(st1.schema_version.as_deref(), Some("1"));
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
}
