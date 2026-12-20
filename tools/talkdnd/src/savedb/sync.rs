//! Transactional SQLite sync, shadow-index rebuild/refresh, and lossless YAML import/export.

use super::extract::{
    collect_docs, collect_ledgers, collect_source_files, extract_clock_rows, extract_entity_rows,
    extract_memory_rows, extract_sandbox_poi_rows, fingerprint_from_files, sha256_hex,
};
use super::health::status;
use super::{
    checkpoint_wal, db_path, ensure_schema_v2_in_tx, open_ro, open_rw, ExportSummary,
    ExportedLedger, Freshness, ImportSummary, RebuildSummary, SCHEMA_VERSION,
};
use anyhow::{bail, Context, Result};
use chrono::Utc;
use rusqlite::params;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

struct SyncOutcome {
    path: String,
    timestamp: String,
    source_fingerprint: String,
    ledgers: BTreeMap<String, String>,
    table_counts: BTreeMap<String, usize>,
    total_docs: usize,
    counts_by_kind: BTreeMap<String, usize>,
}

struct PreparedSync {
    timestamp: String,
    source_fingerprint: String,
    docs: Vec<super::IndexDoc>,
    ledgers: Vec<super::extract::LedgerSnapshot>,
    entity_rows: Vec<super::EntityRow>,
    clock_rows: Vec<super::ClockRow>,
    memory_rows: Vec<super::MemoryRow>,
    sandbox_poi_rows: Vec<super::SandboxPoiRow>,
}

fn is_sqlite_corruption(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        let Some(rusqlite::Error::SqliteFailure(sqlite_err, _)) =
            cause.downcast_ref::<rusqlite::Error>()
        else {
            return false;
        };
        matches!(
            sqlite_err.code,
            rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt
        )
    })
}

fn remove_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("remove {}", path.display())),
    }
}

fn cleanup_temp_db(tmp: &Path) {
    let _ = fs::remove_file(tmp);
    let mut wal = tmp.as_os_str().to_os_string();
    wal.push("-wal");
    let _ = fs::remove_file(wal);
    let mut shm = tmp.as_os_str().to_os_string();
    shm.push("-shm");
    let _ = fs::remove_file(shm);
}

fn replace_db_file(tmp: &Path, dest: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        remove_if_exists(dest)?;
    }
    fs::rename(tmp, dest)
        .with_context(|| format!("replace {} with {}", dest.display(), tmp.display()))
}

fn verify_temp_db(path: &Path) -> Result<()> {
    let conn = open_ro(path)?;
    let mut stmt = conn
        .prepare("PRAGMA integrity_check;")
        .context("prepare PRAGMA integrity_check on rebuilt temp save.db")?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .context("run PRAGMA integrity_check on rebuilt temp save.db")?;
    let mut msgs = Vec::new();
    for row in rows {
        msgs.push(row.context("read PRAGMA integrity_check row")?);
    }
    if msgs.len() != 1 || !msgs[0].eq_ignore_ascii_case("ok") {
        bail!(
            "rebuilt temporary save.db failed integrity_check: {}",
            msgs.join("; ")
        );
    }
    Ok(())
}

fn write_sync_to_db(path: &Path, data: &PreparedSync) -> Result<()> {
    let conn = open_rw(path)?;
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
            meta_stmt.execute(params!["built_at", &data.timestamp])?;
            meta_stmt.execute(params!["source_fingerprint", &data.source_fingerprint])?;
            meta_stmt.execute(params!["projection", super::extract::PROJECTION])?;
        }

        {
            let mut ledger_stmt = conn
                .prepare(
                    "INSERT INTO ledgers (ledger_name, content_yaml, content_sha256, imported_at) \
                     VALUES (?1, ?2, ?3, ?4)",
                )
                .context("prepare ledgers insert")?;
            for ledger in &data.ledgers {
                ledger_stmt.execute(params![
                    &ledger.ledger_name,
                    &ledger.content_yaml,
                    &ledger.content_sha256,
                    &data.timestamp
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
            for row in &data.entity_rows {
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
            for row in &data.clock_rows {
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
            for row in &data.memory_rows {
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
            for row in &data.sandbox_poi_rows {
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
            for doc in &data.docs {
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
    Ok(())
}

fn recover_corrupt_db(save_dir: &Path, path: &Path, data: &PreparedSync) -> Result<()> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = save_dir.join(format!(
        ".{}.rebuild.{}.{nanos}.tmp",
        super::DB_FILE,
        std::process::id()
    ));

    let res = (|| -> Result<()> {
        write_sync_to_db(&tmp, data)?;
        verify_temp_db(&tmp)?;
        let mut tmp_wal = tmp.as_os_str().to_os_string();
        tmp_wal.push("-wal");
        let _ = fs::remove_file(tmp_wal);
        let mut tmp_shm = tmp.as_os_str().to_os_string();
        tmp_shm.push("-shm");
        let _ = fs::remove_file(tmp_shm);

        remove_if_exists(&save_dir.join(super::DB_WAL_FILE))?;
        remove_if_exists(&save_dir.join(super::DB_SHM_FILE))?;
        replace_db_file(&tmp, path)?;
        Ok(())
    })();

    if res.is_err() {
        cleanup_temp_db(&tmp);
    }
    res
}

fn sync_save_db(save_dir: &Path, allow_replace_corrupt: bool) -> Result<SyncOutcome> {
    let files = collect_source_files(save_dir)?;
    let source_fingerprint = fingerprint_from_files(&files);
    let docs = collect_docs(&files)?;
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

    let prepared = PreparedSync {
        timestamp: Utc::now().to_rfc3339(),
        source_fingerprint,
        docs,
        ledgers,
        entity_rows,
        clock_rows,
        memory_rows,
        sandbox_poi_rows,
    };
    let path = db_path(save_dir);

    if let Err(err) = write_sync_to_db(&path, &prepared) {
        if allow_replace_corrupt && path.is_file() && is_sqlite_corruption(&err) {
            recover_corrupt_db(save_dir, &path, &prepared)?;
        } else {
            return Err(err);
        }
    }

    let mut counts_by_kind = BTreeMap::new();
    for doc in &prepared.docs {
        *counts_by_kind.entry(doc.source_kind.clone()).or_insert(0) += 1;
    }

    let mut ledger_map = BTreeMap::new();
    for ledger in &prepared.ledgers {
        ledger_map.insert(ledger.ledger_name.clone(), ledger.content_sha256.clone());
    }

    let mut table_counts = BTreeMap::new();
    table_counts.insert("ledgers".to_string(), prepared.ledgers.len());
    table_counts.insert("entities".to_string(), prepared.entity_rows.len());
    table_counts.insert("clocks".to_string(), prepared.clock_rows.len());
    table_counts.insert("memory_entries".to_string(), prepared.memory_rows.len());
    table_counts.insert("sandbox_pois".to_string(), prepared.sandbox_poi_rows.len());
    table_counts.insert("docs".to_string(), prepared.docs.len());

    Ok(SyncOutcome {
        path: path.display().to_string(),
        timestamp: prepared.timestamp,
        source_fingerprint: prepared.source_fingerprint,
        ledgers: ledger_map,
        table_counts,
        total_docs: prepared.docs.len(),
        counts_by_kind,
    })
}

/// Rebuild `Saves/<slot>/save.db` inside `BEGIN IMMEDIATE ... COMMIT` and flush WAL.
pub fn rebuild_shadow_index(save_dir: &Path) -> Result<RebuildSummary> {
    let out = sync_save_db(save_dir, true)?;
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
    sync_save_db(save_dir, false)?;
    Ok(true)
}

/// Import all present YAML ledgers + index documents into `save.db` atomically.
pub fn import_yaml_ledgers(save_dir: &Path) -> Result<ImportSummary> {
    let out = sync_save_db(save_dir, false)?;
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
