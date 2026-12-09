//! CLI entrypoint for `talkdnd db status|rebuild|import-yaml|export-yaml|query|search|verify`.

use super::{
    export_yaml_ledgers, import_yaml_ledgers, query_table, rebuild_shadow_index,
    search_shadow_index, status, verify, Cmd, Freshness, QueryResult,
};
use anyhow::{bail, Result};
use std::path::Path;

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
