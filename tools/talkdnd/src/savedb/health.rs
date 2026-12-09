//! Database health inspection, WAL checkpointing, integrity verification, and v1->v2 upgrade.

use super::extract::{compute_source_fingerprint, sha256_hex};
use super::{
    checkpoint_wal, db_path, ensure_schema_v2_in_tx, open_ro, open_rw, probe_sqlite_runtime,
    DbStatus, Freshness, LedgerSyncState, LedgerVerifyEntry, VerifyReport, LEDGER_FILES,
    SCHEMA_VERSION,
};
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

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
