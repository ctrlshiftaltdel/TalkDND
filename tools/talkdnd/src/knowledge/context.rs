//! Context summary builders and entity relation graph traversal.

use super::*;

// ---------------------------------------------------------------- context

pub(super) fn party_lines(root: &Path, save: &Path) -> Vec<String> {
    let sheets = check::sheets(save);
    let party_ids = start::party_ids(save);
    let chars_dir = save.join("Characters");
    let mut members: Vec<&check::Sheet> = sheets
        .iter()
        .filter(|s| s.file.starts_with(&chars_dir) || party_ids.contains(&s.id))
        .collect();
    members.sort_by_key(|s| {
        (
            charsheet::controller_for(save, s) == charsheet::DM,
            s.id.clone(),
        )
    });
    let mut out = Vec::new();
    for s in members.into_iter().take(CONTEXT_PARTY_CAP) {
        let level = s.block.get("level").and_then(|v| v.as_i64()).unwrap_or(1);
        let hp = s
            .block
            .get("hp")
            .and_then(|v| v.as_i64())
            .map(|v| v.to_string())
            .unwrap_or_else(|| "?".into());
        let ac = s
            .block
            .get("ac")
            .and_then(|v| v.as_i64())
            .map(|v| v.to_string())
            .unwrap_or_else(|| "?".into());
        let class = class_of(save, s);
        let role = if charsheet::controller_for(save, s) == charsheet::DM {
            "同伴"
        } else {
            "玩家角色"
        };
        out.push(format!(
            "- {}（{}，{role}）：{class} {level} 级，HP {hp}，AC {ac}（来源：{}）",
            s.name,
            s.id,
            rel(root, &s.file)
        ));
    }
    out
}

fn class_of(save: &Path, s: &check::Sheet) -> String {
    std::fs::read_to_string(save.join("sheets").join(format!("{}.yaml", s.id)))
        .ok()
        .and_then(|t| serde_norway::from_str::<serde_norway::Value>(&t).ok())
        .and_then(|v| {
            v.get("info")
                .and_then(|i| i.get("class"))
                .and_then(|c| c.as_str())
                .map(str::to_string)
        })
        .or_else(|| {
            s.block
                .get("class")
                .and_then(|v| v.as_str())
                .map(str::to_string)
        })
        .or_else(|| {
            s.block
                .get("notes")
                .and_then(|v| v.as_str())
                .map(|n| n.split_whitespace().next().unwrap_or("").to_string())
        })
        .filter(|c| !c.trim().is_empty())
        .unwrap_or_else(|| "?".into())
}

pub(super) fn known_lines(root: &Path, save: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let reveals = load_reveals(root, save)?;
    for f in reveals.facts.iter().rev().take(CONTEXT_KNOWN_CAP) {
        out.push(format!(
            "- [reveal #{}] {}（来源：{}）",
            f.n,
            f.fact,
            save_rel(root, save, reveal::FILE)
        ));
    }
    let memories = load_memory(root, save)?;
    for m in memories
        .entries
        .iter()
        .filter(|m| m.source == "player-confirmed")
        .take(CONTEXT_KNOWN_CAP.saturating_sub(out.len()))
    {
        out.push(format!(
            "- [memory {}] {}（来源：{}）",
            m.id,
            m.text,
            save_rel(root, save, memory::FILE)
        ));
    }
    let originals = load_original(root, save)?;
    for e in originals
        .entries
        .iter()
        .take(CONTEXT_KNOWN_CAP.saturating_sub(out.len()))
    {
        let hidden = e.hidden.as_deref().map(str::trim).filter(|h| !h.is_empty());
        let revealed = hidden.is_none() || original_revealed(&reveals, &e.id);
        if !revealed {
            continue;
        }
        out.push(format!(
            "- [original {}] {}（来源：{}）",
            e.id,
            e.name,
            save_rel(root, save, original::FILE)
        ));
    }
    let identified = load_identify(root, save)?;
    for e in identified
        .entries
        .iter()
        .filter(|e| e.identified)
        .take(CONTEXT_KNOWN_CAP.saturating_sub(out.len()))
    {
        out.push(format!(
            "- [identified] {}（来源：{}）",
            e.name,
            save_rel(root, save, identify::FILE)
        ));
    }
    for (id, caption) in shown_handouts(root, save)?
        .into_iter()
        .take(CONTEXT_KNOWN_CAP.saturating_sub(out.len()))
    {
        out.push(format!(
            "- [handout {}] {}（来源：{}）",
            id,
            caption,
            save_rel(root, save, "handouts.yaml")
        ));
    }
    out.truncate(CONTEXT_KNOWN_CAP);
    Ok(out)
}

pub(super) fn shown_handouts(root: &Path, save: &Path) -> Result<Vec<(String, String)>> {
    let path = save.join("handouts.yaml");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(&path)
        .map_err(|e| anyhow!("无法读取 {}：{e}", save_rel(root, save, "handouts.yaml")))?;
    let value: serde_norway::Value = serde_norway::from_str(&text)
        .map_err(|e| anyhow!("{} 损坏：{e}", save_rel(root, save, "handouts.yaml")))?;
    let mut out = Vec::new();
    for item in value
        .get("shown")
        .and_then(|s| s.as_sequence())
        .into_iter()
        .flatten()
    {
        let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let caption = item.get("caption").and_then(|v| v.as_str()).unwrap_or("");
        if !id.is_empty() && !caption.is_empty() {
            out.push((id.to_string(), caption.to_string()));
        }
    }
    Ok(out)
}

pub(super) fn original_revealed(reveals: &reveal::Ledger, id: &str) -> bool {
    let wanted = format!("original:{}", id.to_ascii_lowercase());
    reveals
        .facts
        .iter()
        .any(|f| f.tags.iter().any(|t| t.eq_ignore_ascii_case(&wanted)))
}

pub(super) fn relation_lines(
    root: &Path,
    save: &Path,
    focus: Option<&entity::Entity>,
) -> Result<Vec<String>> {
    let entities = load_entities(root, save)?;
    let ledger = load_relations(root, save)?;
    let session = entity::current_session(save).unwrap_or_default();
    let mut out = Vec::new();
    for r in &ledger.relations {
        if r.dm_only || relation_has_dm_endpoint(&entities, r) || !graph::active_at(r, &session) {
            continue;
        }
        if let Some(f) = focus {
            if r.from != f.id && r.to != f.id {
                continue;
            }
        }
        out.push(format!(
            "- {} {} {} → {}（来源：{}）",
            r.id,
            r.kind,
            graph::display_endpoint(save, &entities, &r.from),
            graph::display_endpoint(save, &entities, &r.to),
            save_rel(root, save, graph::FILE)
        ));
        if out.len() >= CONTEXT_RELATION_CAP {
            break;
        }
    }
    Ok(out)
}

pub(super) fn rule_lines(
    root: &Path,
    index: &Index,
    edition: &str,
    key: &str,
    focus_name: &str,
) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let hay = adventure::normalize_for_search(&format!("{key} {focus_name}"));
    if hay.chars().count() >= 3 {
        tokens.push(hay);
    }
    for word in format!("{key} {focus_name}").split(|c: char| !c.is_alphanumeric()) {
        let w = word.to_lowercase();
        if w.chars().count() >= 3 && !tokens.contains(&w) {
            tokens.push(w);
        }
    }
    let mut out = Vec::new();
    for r in index
        .entries
        .iter()
        .filter(|r| r.entry.authority == "ruling" && !r.blocked && r.entry.visibility == "player")
    {
        let title = adventure::normalize_for_search(&r.entry.title);
        if tokens.iter().any(|t| title.contains(t)) {
            out.push(format!(
                "- {} {}（来源：{}）",
                r.entry.id, r.entry.title, r.entry.citation
            ));
            if out.len() >= CONTEXT_RULE_CAP {
                break;
            }
        }
    }
    if out.is_empty() {
        let paths = [
            root.join("Rules/rulings.md"),
            root.join(format!("Rules/rulings-{edition}.md")),
        ];
        for p in paths {
            if p.is_file() {
                out.push(format!("- {}（来源：规则文件）", rel(root, &p)));
            }
        }
    }
    out
}

// ----------------------------------------------------------------- related

pub(super) fn neighbors(
    index: &Index,
    entities: &entity::Ledger,
    relations: &graph::Relations,
    session: &str,
    node_id: &str,
) -> Vec<(String, String)> {
    let Some(node) = index.by_id(node_id) else {
        return Vec::new();
    };
    let mut out: Vec<(String, String)> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut group = String::new();

    if let Some(id) = node_id.strip_prefix("save:entity:") {
        if let Some(e) = entities.entities.iter().find(|e| e.id == id) {
            names.push(e.name.clone());
            names.extend(e.aliases.iter().cloned());
        }
        for r in &relations.relations {
            if r.dm_only || relation_has_dm_endpoint(entities, r) || !graph::active_at(r, session) {
                continue;
            }
            if r.from != id && r.to != id {
                continue;
            }
            let via = format!("relation {} ({})", r.id, r.kind);
            out.push((format!("save:relation:{}", r.id), via.clone()));
            let peer = if r.from == id { &r.to } else { &r.from };
            out.push((format!("save:entity:{peer}"), via));
        }
        let tag = format!("npc:{}", id.to_ascii_lowercase());
        let entity_tag = format!("entity:{}", id.to_ascii_lowercase());
        for r in index.entries.iter().filter(|r| {
            r.entry.id.starts_with("save:reveal:") || r.entry.id.starts_with("save:memory:")
        }) {
            let body = r.body.to_lowercase();
            if body.contains(&tag) || body.contains(&entity_tag) {
                out.push((r.entry.id.clone(), "shared reference".to_string()));
            }
        }
    } else if let Some(id) = node_id.strip_prefix("original:") {
        names.push(node.entry.title.clone());
        let tag = format!("original:{}", id.to_ascii_lowercase());
        for r in index
            .entries
            .iter()
            .filter(|r| r.entry.id.starts_with("save:reveal:"))
        {
            if r.body.to_lowercase().contains(&tag) {
                out.push((r.entry.id.clone(), "shared reference".to_string()));
            }
        }
    } else if node.entry.authority == "adventure" {
        group = node.group.clone();
        names.push(node.entry.title.clone());
    } else if let Some(id) = node_id.strip_prefix("save:relation:") {
        if let Some(r) = relations.relations.iter().find(|r| r.id == id) {
            if !relation_has_dm_endpoint(entities, r) {
                out.push((format!("save:entity:{}", r.from), format!("relation {id}")));
                out.push((format!("save:entity:{}", r.to), format!("relation {id}")));
            }
        }
    } else if node_id.starts_with("save:memory:") || node_id.starts_with("save:reveal:") {
        for (kind, id) in reference_tags(&node.body) {
            let target = match kind {
                "npc" | "entity" => format!("save:entity:{id}"),
                "original" => format!("original:{id}"),
                _ => continue,
            };
            out.push((target, "shared reference".to_string()));
        }
    }

    if names.is_empty() {
        return out;
    }
    let mentioned = |hay: &str| names.iter().any(|n| contains_name(hay, n));
    for r in &index.entries {
        if r.blocked || r.entry.visibility != "player" || r.entry.id == node_id {
            continue;
        }
        if !group.is_empty() && !r.group.is_empty() && r.group == group {
            out.push((
                r.entry.id.clone(),
                format!("same page {}", node.entry.title),
            ));
            continue;
        }
        let authority = r.entry.authority.as_str();
        if !matches!(authority, "save" | "original" | "adventure") {
            continue;
        }
        let hay = format!("{} {}", r.entry.title, r.body);
        if mentioned(&hay) {
            out.push((r.entry.id.clone(), "shared reference".to_string()));
        }
    }
    out
}
