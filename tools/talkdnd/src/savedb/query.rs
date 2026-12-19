//! Read-only SQLite table queries and FTS5/LIKE shadow-index search.

use super::{
    db_path, open_ro, ClockRow, EntityRow, MemoryRow, QueryResult, QueryTable, SandboxPoiRow,
    SearchHit, DEFAULT_SEARCH_LIMIT,
};
use anyhow::{Context, Result};
use rusqlite::params;
use std::path::Path;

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
        let mut entity = r?;
        if !include_dm {
            let mut payload: serde_json::Value = serde_json::from_str(&entity.payload_json)?;
            payload
                .as_object_mut()
                .context("invalid entity payload")?
                .retain(|key, _| super::extract::public_entity_field(key));
            entity.payload_json = serde_json::to_string(&payload)?;
        }
        out.push(entity);
    }
    Ok(out)
}

/// Query structured `clocks` rows directly from SQLite.
/// Hides `dm_only` entries unless `include_dm` is true.
pub fn query_clocks(save_dir: &Path, include_dm: bool) -> Result<Vec<ClockRow>> {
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
        let row = r?;
        if include_dm || player_row(&row.payload_json, false) {
            out.push(row);
        }
    }
    Ok(out)
}

/// Query structured `memory_entries` rows directly from SQLite.
/// Hides non-`player-confirmed` / `dm_only` entries unless `include_dm` is true.
pub fn query_memory(save_dir: &Path, include_dm: bool) -> Result<Vec<MemoryRow>> {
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
        let row = r?;
        if include_dm || player_row(&row.payload_json, true) {
            out.push(row);
        }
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

fn player_row(payload: &str, memory: bool) -> bool {
    serde_json::from_str::<serde_norway::Value>(payload)
        .ok()
        .and_then(|value| {
            value
                .as_mapping()
                .map(|map| super::extract::player_row(map, memory))
        })
        .unwrap_or(false)
}

/// Dispatch a structured SQLite table query.
pub fn query_table(save_dir: &Path, table: QueryTable, include_dm: bool) -> Result<QueryResult> {
    match table {
        QueryTable::Entities => Ok(QueryResult::Entities(query_entities(save_dir, include_dm)?)),
        QueryTable::Clocks => Ok(QueryResult::Clocks(query_clocks(save_dir, include_dm)?)),
        QueryTable::Memory => Ok(QueryResult::Memory(query_memory(save_dir, include_dm)?)),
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
