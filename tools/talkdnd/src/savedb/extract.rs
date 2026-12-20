//! Source file scanning, SHA-256 fingerprinting, YAML/Markdown indexing, and row extraction.

use super::{ClockRow, EntityRow, IndexDoc, MemoryRow, SandboxPoiRow, LEDGER_FILES};
use anyhow::{Context, Result};
use serde_norway::Value as YamlValue;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) const PROJECTION: &str = "talkdnd-public-projection-v8";

/// Collect all existing indexed source files in deterministic sorted relative-path order.
pub(super) fn collect_source_files(save_dir: &Path) -> Result<Vec<(String, Vec<u8>)>> {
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

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

pub(super) fn fingerprint_from_files(files: &[(String, Vec<u8>)]) -> String {
    let mut hasher = Sha256::new();
    // Rebuild old shadow indexes even when no source files changed.
    hasher.update(PROJECTION.as_bytes());
    hasher.update([0]);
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

// New entity fields must opt in to the player view.
pub(super) fn public_entity_field(key: &str) -> bool {
    matches!(
        key,
        "id" | "type"
            | "kind"
            | "name"
            | "aliases"
            | "first_seen"
            | "status"
            | "dm_only"
            | "attitude"
            | "voice"
            | "visibility"
    )
}

pub(super) fn player_row(map: &serde_norway::Mapping, memory: bool) -> bool {
    !is_dm_only_mapping(map)
        && (!memory || yaml_str(map, "source").as_deref() == Some("player-confirmed"))
}

fn index_entities_yaml(val: &YamlValue, docs: &mut Vec<IndexDoc>) {
    let items: Option<&Vec<YamlValue>> = match val {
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
        if visibility == "public" {
            let mut public = map.clone();
            public.retain(|k, _| k.as_str().is_some_and(public_entity_field));
            flatten_yaml_text(&YamlValue::Mapping(public), &mut parts);
            if let Some(agenda) = yaml_str(map, "agenda") {
                docs.push(IndexDoc {
                    source_kind: "entity".to_string(),
                    source_id: source_id.clone(),
                    visibility: "dm_only".to_string(),
                    title: name.clone(),
                    body: agenda,
                });
            }
        } else {
            flatten_yaml_text(item, &mut parts);
        }
        docs.push(IndexDoc {
            source_kind: "entity".to_string(),
            source_id,
            visibility: visibility.to_string(),
            title: name,
            body: parts.join("\n"),
        });
    }
}

fn index_memory_yaml(val: &YamlValue, docs: &mut Vec<IndexDoc>) {
    let items: Option<&Vec<YamlValue>> = match val {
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
        let visibility = if !player_row(map, true) {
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

fn index_sandbox_yaml(val: &YamlValue, docs: &mut Vec<IndexDoc>) {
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

fn index_clocks_yaml(val: &YamlValue, docs: &mut Vec<IndexDoc>) {
    let items: Option<&Vec<YamlValue>> = match val {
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

fn is_new_session_entry_or_heading(trimmed: &str) -> bool {
    trimmed.starts_with("# ")
        || trimmed.starts_with("## ")
        || trimmed.starts_with("### ")
        || trimmed.starts_with("- [")
}

struct OriginalMeta {
    name: String,
    rarity: String,
    chapter: String,
    player_hook: bool,
}

fn parse_original_ledger(files: &[(String, Vec<u8>)]) -> HashMap<String, OriginalMeta> {
    let mut map = HashMap::new();
    let Some((_, bytes)) = files.iter().find(|(rel, _)| rel == "original.yaml") else {
        return map;
    };
    let Ok(val) = serde_norway::from_slice::<YamlValue>(bytes) else {
        return map;
    };
    let Some(entries) = val
        .as_mapping()
        .and_then(|m| m.get(YamlValue::String("entries".to_string())))
        .and_then(YamlValue::as_sequence)
    else {
        return map;
    };
    for item in entries {
        let Some(m) = item.as_mapping() else {
            continue;
        };
        let Some(id) = yaml_str(m, "id") else {
            continue;
        };
        let Some(name) = m
            .get(YamlValue::String("name".to_string()))
            .and_then(YamlValue::as_str)
            .map(str::to_string)
        else {
            continue;
        };
        let rarity = yaml_str(m, "rarity").unwrap_or_default();
        let chapter = yaml_str(m, "chapter").unwrap_or_default();
        let player_hook = yaml_bool(m, "player_hook").unwrap_or(false);
        map.insert(
            id,
            OriginalMeta {
                name,
                rarity,
                chapter,
                player_hook,
            },
        );
    }
    map
}

fn parse_original_reg_id(line: &str) -> Option<&str> {
    let rest = line.split_once("原创登记 ")?.1;
    let id = rest.split(['：', ':', ' ', '\t']).next()?;
    if id.starts_with("O-") && id.len() > 2 && id[2..].bytes().all(|b| b.is_ascii_digit()) {
        Some(id)
    } else {
        None
    }
}

fn has_original_registration_tail(line: &str) -> bool {
    let trimmed = line.trim_end();
    if !trimmed.ends_with('）') {
        return false;
    }
    const RARITY_TAILS: [&str; 5] = [
        "」（common，",
        "」（uncommon，",
        "」（rare，",
        "」（very-rare，",
        "」（legendary，",
    ];
    RARITY_TAILS.iter().any(|marker| trimmed.contains(marker))
}

fn match_original_from_ledger(
    lines: &[&str],
    start_idx: usize,
    originals: &HashMap<String, OriginalMeta>,
) -> Option<usize> {
    let line = lines[start_idx];
    let id = parse_original_reg_id(line)?;
    let meta = originals.get(id)?;
    let after_reg = line.split_once("原创登记 ")?.1;
    let after_open = after_reg.split_once('「')?.1;
    let hook = if meta.player_hook {
        "，玩家钩子"
    } else {
        ""
    };
    let expected_tail = format!("」（{}，{}{hook}）", meta.rarity, meta.chapter);

    let normalized = meta.name.replace("\r\n", "\n").replace('\r', "\n");
    let name_lines: Vec<&str> = normalized.split('\n').collect();
    if name_lines.len() == 1 {
        if let Some(rest) = after_open.strip_prefix(name_lines[0]) {
            if rest.trim_end() == expected_tail || rest.starts_with("」（") {
                return Some(start_idx);
            }
        }
        return None;
    }

    // Multi-line name sanitized to one line by newer CLI versions.
    let sanitized = meta.name.replace(['\r', '\n'], " ");
    if let Some(rest) = after_open.strip_prefix(&sanitized) {
        if rest.trim_end() == expected_tail || rest.starts_with("」（") {
            return Some(start_idx);
        }
    }

    // Multi-line legacy registration spanning `name_lines.len()` lines.
    let end_idx = start_idx + name_lines.len() - 1;
    if end_idx >= lines.len() || after_open != name_lines[0] {
        return None;
    }
    for (offset, expected) in name_lines
        .iter()
        .enumerate()
        .skip(1)
        .take(name_lines.len() - 2)
    {
        if lines[start_idx + offset] != *expected {
            return None;
        }
    }
    let last_expected = name_lines[name_lines.len() - 1];
    if let Some(rest) = lines[end_idx].strip_prefix(last_expected) {
        if rest.trim_end() == expected_tail || rest.starts_with("」（") {
            return Some(end_idx);
        }
    }
    None
}

fn find_original_tail_line(lines: &[&str], start_idx: usize) -> Option<usize> {
    for (idx, line) in lines.iter().enumerate().skip(start_idx + 1) {
        if line.contains("原创登记 O-") {
            return None;
        }
        if has_original_registration_tail(line) {
            return Some(idx);
        }
    }
    None
}

fn find_original_closing_line(
    lines: &[&str],
    start_idx: usize,
    mut unclosed: usize,
) -> Option<usize> {
    for (idx, line) in lines.iter().enumerate().skip(start_idx + 1) {
        if line.contains("原创登记 O-") {
            return None;
        }
        unclosed = unclosed
            .saturating_add(line.matches('「').count())
            .saturating_sub(line.matches('」').count());
        if unclosed == 0 {
            return Some(idx);
        }
    }
    None
}

// Pre-1.26.1 session writers did not mark private relations. Resolve their
// IDs against the same immutable ledger bytes used for the index fingerprint.
// Require positive evidence of visibility for historical free-text records.
#[derive(Default)]
struct SessionVisibility {
    entities: HashMap<String, bool>,
    relations: HashMap<String, bool>,
}

fn visibility_by_id(
    value: &YamlValue,
    key: &str,
    visible: impl Fn(&serde_norway::Mapping) -> bool,
) -> HashMap<String, bool> {
    let mut result = HashMap::new();
    let rows = value.get(key).unwrap_or(value).as_sequence();
    for row in rows.into_iter().flatten().filter_map(YamlValue::as_mapping) {
        if let Some(id) = yaml_str(row, "id") {
            let public = !is_dm_only_mapping(row)
                && (!row.contains_key("dm_only") || yaml_bool(row, "dm_only") == Some(false))
                && visible(row);
            // Ambiguous IDs never establish visibility.
            result
                .entry(id)
                .and_modify(|v| *v = false)
                .or_insert(public);
        }
    }
    result
}

impl SessionVisibility {
    fn private_record(&self, text: &str) -> bool {
        for (prefix, id_prefix, ids) in [
            ("关系 ", "R-", &self.relations),
            ("实体 ", "E-", &self.entities),
        ] {
            if let Some(id) = text
                .strip_prefix(prefix)
                .and_then(|s| s.split([' ', '（']).next())
            {
                if id.starts_with(id_prefix) {
                    return ids.get(id) != Some(&true);
                }
            }
        }
        false
    }
}

fn is_hh_mm(stamp: &str) -> bool {
    let bytes = stamp.as_bytes();
    bytes.len() == 5
        && bytes[0].is_ascii_digit()
        && bytes[1].is_ascii_digit()
        && bytes[2] == b':'
        && bytes[3].is_ascii_digit()
        && bytes[4].is_ascii_digit()
}

fn index_session(
    text: &str,
    rel: &str,
    originals: &HashMap<String, OriginalMeta>,
    visibility: &SessionVisibility,
    docs: &mut Vec<IndexDoc>,
) {
    // Split before tokenization: even a public hit must not quote a DM
    // line in its surrounding snippet. Keep those lines for --include-dm.
    let lines: Vec<&str> = text.lines().collect();
    let mut public = String::new();
    let mut private = String::new();
    let mut in_dm_entry = false;
    let mut original_private_until: Option<usize> = None;
    let mut unclosed_fallback_quotes: usize = 0;
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let entry = trimmed
            .strip_prefix("- [")
            .and_then(|s| s.split_once("] "))
            .filter(|(stamp, _)| is_hh_mm(stamp));
        let body = entry
            .map(|(_, body)| body)
            .or_else(|| line.strip_prefix("- "))
            .or_else(|| line.strip_prefix("* "))
            .or_else(|| line.strip_prefix("+ "))
            .unwrap_or(trimmed);
        let starts_dm = line.contains("［DM］")
            || line.contains("[DM]")
            || line.contains("原创登记 O-")
            || visibility.private_record(body.trim_start());
        let is_private = if let Some(end_idx) = original_private_until {
            if idx >= end_idx {
                original_private_until = None;
                in_dm_entry = false;
            }
            true
        } else if starts_dm {
            if line.contains("原创登记 O-") {
                let end_idx = match_original_from_ledger(&lines, idx, originals).or_else(|| {
                    if has_original_registration_tail(line) {
                        Some(idx)
                    } else {
                        find_original_tail_line(&lines, idx)
                    }
                });
                if let Some(end_idx) = end_idx {
                    if end_idx > idx {
                        original_private_until = Some(end_idx);
                    }
                    unclosed_fallback_quotes = 0;
                    in_dm_entry = false;
                } else {
                    let unclosed = line
                        .matches('「')
                        .count()
                        .saturating_sub(line.matches('」').count());
                    if unclosed > 0 {
                        if let Some(close_idx) = find_original_closing_line(&lines, idx, unclosed) {
                            original_private_until = Some(close_idx);
                            unclosed_fallback_quotes = 0;
                            in_dm_entry = false;
                        } else {
                            unclosed_fallback_quotes = unclosed;
                            in_dm_entry = true;
                        }
                    } else {
                        unclosed_fallback_quotes = 0;
                        in_dm_entry = false;
                    }
                }
            } else {
                unclosed_fallback_quotes = 0;
                in_dm_entry = !trimmed.starts_with('#');
            }
            true
        } else if unclosed_fallback_quotes > 0 {
            if is_new_session_entry_or_heading(trimmed) {
                unclosed_fallback_quotes = 0;
                in_dm_entry = false;
                false
            } else {
                true
            }
        } else if in_dm_entry {
            if trimmed.is_empty()
                || trimmed.starts_with('#')
                || entry.is_some()
                || line.starts_with("- ")
                || line.starts_with("* ")
                || line.starts_with("+ ")
            {
                in_dm_entry = false;
                false
            } else {
                true
            }
        } else {
            false
        };
        let dest = if is_private {
            &mut private
        } else {
            &mut public
        };
        dest.push_str(line);
        dest.push('\n');
    }
    for (visibility, body) in [("public", public), ("dm_only", private)] {
        if !body.trim().is_empty() {
            docs.push(IndexDoc {
                source_kind: "session".to_string(),
                source_id: rel.to_string(),
                visibility: visibility.to_string(),
                title: markdown_title(&body, rel.trim_start_matches("Sessions/")),
                body: body.trim().to_string(),
            });
        }
    }
}

pub(super) fn collect_docs(files: &[(String, Vec<u8>)]) -> Result<Vec<IndexDoc>> {
    let originals = parse_original_ledger(files);
    let mut docs = Vec::new();
    let mut visibility = SessionVisibility::default();
    let mut relations = None;
    let mut sessions = Vec::new();
    for (rel, bytes) in files {
        let text = String::from_utf8_lossy(bytes);
        // An unparseable ledger has unknown visibility. Never index its raw text.
        let parse = || {
            serde_norway::from_slice::<YamlValue>(bytes)
                .map_err(|_| anyhow::anyhow!("无法解析 {rel}，索引未更新"))
        };
        match rel.as_str() {
            "entities.yaml" => {
                let ledger = parse()?;
                visibility.entities = visibility_by_id(&ledger, "entities", |_| true);
                index_entities_yaml(&ledger, &mut docs);
            }
            "relations.yaml" => relations = Some(parse()?),
            "memory.yaml" => index_memory_yaml(&parse()?, &mut docs),
            "sandbox.yaml" => index_sandbox_yaml(&parse()?, &mut docs),
            "clocks.yaml" => index_clocks_yaml(&parse()?, &mut docs),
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
                sessions.push((other, text));
            }
            _ => {}
        }
    }
    if let Some(ledger) = relations {
        visibility.relations = visibility_by_id(&ledger, "relations", |row| {
            ["from", "to"].iter().all(|key| {
                yaml_str(row, key).is_some_and(|id| {
                    // graph::ResolvedEndpoint uses char:<id> for public sheet
                    // references. They do not have rows in entities.yaml.
                    visibility.entities.get(&id).copied().unwrap_or_else(|| {
                        id.strip_prefix("char:")
                            .is_some_and(|cid| !cid.trim().is_empty())
                    })
                })
            })
        });
    }
    for (rel, text) in sessions {
        index_session(&text, rel, &originals, &visibility, &mut docs);
    }
    Ok(docs)
}

pub(super) fn extract_entity_rows(raw: &str) -> Vec<EntityRow> {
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

pub(super) fn extract_clock_rows(raw: &str) -> Vec<ClockRow> {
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

pub(super) fn extract_memory_rows(raw: &str) -> Vec<MemoryRow> {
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

pub(super) fn extract_sandbox_poi_rows(raw: &str) -> Vec<SandboxPoiRow> {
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

pub(super) struct LedgerSnapshot {
    pub(super) ledger_name: String,
    pub(super) content_yaml: String,
    pub(super) content_sha256: String,
}

pub(super) fn collect_ledgers(files: &[(String, Vec<u8>)]) -> Result<Vec<LedgerSnapshot>> {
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
