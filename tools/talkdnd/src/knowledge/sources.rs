//! Save ledger loaders, savedb search merge, and structured book readers.

use super::*;

// --------------------------------------------------------------- source IO

pub(super) fn is_dm_entity(entities: &entity::Ledger, id: &str) -> bool {
    entities.entities.iter().any(|e| e.id == id && e.dm_only)
}

/// A relation is hidden when either endpoint entity is DM-only, even if the
/// relation row itself lacks `dm_only: true`.
pub(super) fn relation_has_dm_endpoint(entities: &entity::Ledger, r: &graph::Relation) -> bool {
    is_dm_entity(entities, &r.from) || is_dm_entity(entities, &r.to)
}

pub(super) fn load_entities(root: &Path, save: &Path) -> Result<entity::Ledger> {
    entity::load(save).map_err(|e| {
        anyhow!(
            "无法读取 {}：{}",
            save_rel(root, save, entity::FILE),
            sanitize(root, save, &e.to_string())
        )
    })
}

pub(super) fn load_relations(root: &Path, save: &Path) -> Result<graph::Relations> {
    graph::load(save).map_err(|e| {
        anyhow!(
            "无法读取 {}：{}",
            save_rel(root, save, graph::FILE),
            sanitize(root, save, &e.to_string())
        )
    })
}

pub(super) fn load_memory(root: &Path, save: &Path) -> Result<memory::Memory> {
    memory::load(save).map_err(|e| {
        anyhow!(
            "无法读取 {}：{}",
            save_rel(root, save, memory::FILE),
            sanitize(root, save, &e.to_string())
        )
    })
}

pub(super) fn load_reveals(root: &Path, save: &Path) -> Result<reveal::Ledger> {
    reveal::load(save).map_err(|e| {
        anyhow!(
            "无法读取 {}：{}",
            save_rel(root, save, reveal::FILE),
            sanitize(root, save, &e.to_string())
        )
    })
}

pub(super) fn load_original(root: &Path, save: &Path) -> Result<original::Ledger> {
    original::load(save).map_err(|e| {
        anyhow!(
            "无法读取 {}：{}",
            save_rel(root, save, original::FILE),
            sanitize(root, save, &e.to_string())
        )
    })
}

pub(super) fn load_identify(root: &Path, save: &Path) -> Result<identify::Ledger> {
    identify::load(save).map_err(|e| {
        anyhow!(
            "无法读取 {}：{}",
            save_rel(root, save, identify::FILE),
            sanitize(root, save, &e.to_string())
        )
    })
}

pub(super) fn load_sandbox(root: &Path, save: &Path) -> Result<Option<sandbox::Sandbox>> {
    sandbox::load(save).map_err(|e| {
        anyhow!(
            "无法读取 {}：{}",
            save_rel(root, save, sandbox::FILE),
            sanitize(root, save, &e.to_string())
        )
    })
}

pub(super) fn load_clocks(root: &Path, save: &Path) -> Result<clocks::ClocksFile> {
    clocks::load(save).map_err(|e| {
        anyhow!(
            "无法读取 {}：{}",
            save_rel(root, save, clocks::FILE),
            sanitize(root, save, &e.to_string())
        )
    })
}

/// Merge read-only FTS5/LIKE hits from a fresh `save.db` into `knowledge::search`.
/// Never writes to disk, never returns `dm_secret`, and always applies the
/// same secret-term boundary as the YAML index.
pub(super) fn merge_fresh_savedb_hits(
    root: &Path,
    save: &Path,
    query: &str,
    include_hidden: bool,
    index: &Index,
    seen_ids: &mut BTreeSet<String>,
    hits: &mut Vec<(u8, Entry)>,
) {
    if !savedb::db_path(save).is_file() {
        return;
    }
    let Ok(st) = savedb::status(save) else {
        return;
    };
    if st.freshness != savedb::Freshness::Fresh {
        return;
    }
    let Ok(db_hits) = savedb::search_shadow_index(save, query, include_hidden, SEARCH_HARD_CAP)
    else {
        return;
    };
    for hit in db_hits {
        // `dm-secrets.md` is NEVER returned by `knowledge`, even with --include-hidden.
        if hit.source_kind == "dm_secret"
            || (hit.source_kind == "session" && hit.visibility != "public")
        {
            continue;
        }
        let mapped_id = match hit.source_kind.as_str() {
            "entity" => Some(format!("save:entity:{}", hit.source_id)),
            "memory" => Some(format!("save:memory:{}", hit.source_id)),
            "clock" => Some(format!("save:clock:{}", hit.source_id)),
            "sandbox" => match hit.source_id.as_str() {
                "town" => Some("save:sandbox:town".to_string()),
                "crisis" => Some("save:sandbox:crisis".to_string()),
                other
                    if other.starts_with("FACT-")
                        || other.starts_with("fact-")
                        || other.starts_with("F-") =>
                {
                    Some(format!("save:sandbox:fact:{other}"))
                }
                other => Some(format!("save:sandbox:poi:{other}")),
            },
            _ => None,
        };
        if let Some(id) = mapped_id {
            if seen_ids.contains(&id) {
                continue;
            }
            if let Some(r) = index.by_id(&id) {
                if r.blocked || (!include_hidden && r.entry.visibility != "player") {
                    continue;
                }
                seen_ids.insert(id);
                hits.push((2, public_entry(r, false)));
            }
            continue;
        }
        if matches!(hit.source_kind.as_str(), "canon" | "session") {
            let id = format!("save:{}:{}", hit.source_kind, hit.source_id);
            if seen_ids.contains(&id) {
                continue;
            }
            let check_text = format!("{} {} {}", hit.title, hit.source_id, hit.snippet);
            if index.is_secret(&check_text) {
                continue;
            }
            let title = sanitize_text(root, save, &hit.title);
            let excerpt = clip(&sanitize_text(root, save, &hit.snippet), EXCERPT_CAP);
            let citation = save_rel(root, save, &hit.source_id);
            seen_ids.insert(id.clone());
            hits.push((
                2,
                Entry {
                    id,
                    authority: "save".to_string(),
                    title: title.clone(),
                    citation,
                    excerpt: if excerpt.is_empty() { title } else { excerpt },
                    known: true,
                    visibility: "player".to_string(),
                    via: String::new(),
                },
            ));
        }
    }
}

pub(super) fn edition(root: &Path, save: &Path) -> Result<String> {
    save::edition(save).map_err(|e| {
        anyhow!(
            "无法确定规则版本（{}）：{}",
            save_rel(root, save, "combat/campaign.yaml"),
            sanitize(root, save, &e.to_string())
        )
    })
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct StructuredIndex {
    #[serde(default)]
    pub(super) version: u32,
    #[serde(default)]
    pub(super) book: String,
    #[serde(default)]
    pub(super) source: StructuredSource,
    #[serde(default)]
    pub(super) headings: Vec<StructuredEntry>,
    #[serde(default)]
    pub(super) chapters: Vec<StructuredEntry>,
    #[serde(default)]
    pub(super) maps: Vec<StructuredEntry>,
    #[serde(default)]
    pub(super) figures: Vec<StructuredEntry>,
    #[serde(default)]
    pub(super) statblocks: Vec<StructuredEntry>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct StructuredSource {
    #[serde(default)]
    pub(super) path: String,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct StructuredEntry {
    #[serde(default)]
    pub(super) title: String,
    #[serde(default)]
    pub(super) page: u32,
    #[serde(default)]
    pub(super) anchor: String,
}

pub(super) fn read_structured(root: &Path, dir: &Path) -> Result<Option<StructuredIndex>> {
    let path = dir.join("structured.json");
    if !path.is_file() {
        return Ok(None);
    }
    let text =
        fs::read_to_string(&path).map_err(|e| anyhow!("无法读取 {}：{e}", rel(root, &path)))?;
    let idx: StructuredIndex =
        serde_json::from_str(&text).map_err(|e| anyhow!("{} 损坏：{e}", rel(root, &path)))?;
    if idx.version > 1 {
        bail!(
            "{} 的版本是 {}，本程序只支持 1；请升级 talkdnd",
            rel(root, &path),
            idx.version
        );
    }
    Ok(Some(idx))
}

pub(super) fn structured_groups(
    idx: &StructuredIndex,
) -> [(&'static str, &Vec<StructuredEntry>); 5] {
    [
        ("heading", &idx.headings),
        ("chapter", &idx.chapters),
        ("map", &idx.maps),
        ("figure", &idx.figures),
        ("statblock", &idx.statblocks),
    ]
}

pub(super) fn read_pages(dir: &Path) -> Option<(PathBuf, String, Vec<adventure::Section>)> {
    let path = library::paged_markdown(dir)?;
    let raw = fs::read_to_string(&path).ok()?;
    let text = library::strip_page_markers(&raw);
    let sections = adventure::sections(&text);
    Some((path, text, sections))
}

pub(super) fn book_title(idx: &StructuredIndex, dir: &Path, slug: &str) -> String {
    let from_source = Path::new(&idx.source.path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if !from_source.is_empty() {
        return from_source;
    }
    let stem = library::index_stem(dir);
    if stem.is_empty() || stem == library::INDEX_DIR || stem == library::LEGACY_INDEX_DIR {
        if idx.book.is_empty() {
            slug.to_string()
        } else {
            idx.book.clone()
        }
    } else {
        stem
    }
}

pub(super) fn find_section<'a>(
    sections: &'a [adventure::Section],
    title: &str,
) -> Option<&'a adventure::Section> {
    let q = adventure::normalize_for_search(title);
    sections
        .iter()
        .find(|s| adventure::normalize_for_search(&s.heading) == q)
}

/// Without any progress track there is no "current chapter" anchor. Be
/// conservative: numbered chapters/parts after the first are future content.
pub(super) fn future_without_track(has_track: bool, section: &adventure::Section) -> bool {
    if has_track {
        return false;
    }
    let number = chapter_number(&section.heading)
        .or_else(|| section.path.iter().find_map(|h| chapter_number(h)));
    number.is_some_and(|n| n > 1)
}

pub(super) fn chapter_number(heading: &str) -> Option<usize> {
    let lower = heading.to_lowercase();
    let rest = lower
        .strip_prefix("chapter")
        .or_else(|| lower.strip_prefix("part"))
        .map(str::trim_start);
    if let Some(rest) = rest {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse::<usize>() {
            return Some(n);
        }
    }
    if let Some(i) = heading.find('第') {
        let rest = heading[i + '第'.len_utf8()..].trim_start();
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse::<usize>() {
            return Some(n);
        }
    }
    let digits: String = heading.chars().take_while(char::is_ascii_digit).collect();
    if !digits.is_empty() && heading[digits.len()..].starts_with(['.', '、', ' ']) {
        if let Ok(n) = digits.parse::<usize>() {
            return Some(n);
        }
    }
    None
}

pub(super) fn body_for(
    text: Option<&str>,
    sections: Option<&[adventure::Section]>,
    title: &str,
    fallback: &str,
) -> String {
    match (text, sections) {
        (Some(text), Some(sections)) => find_section(sections, title)
            .map(|s| strip_heading(s.text(text)))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| fallback.to_string()),
        _ => fallback.to_string(),
    }
}

pub(super) fn unique_anchor(base: &str, used: &mut BTreeSet<String>) -> String {
    let base = {
        let t = base.trim();
        if t.is_empty() {
            "entry"
        } else {
            t
        }
    };
    if used.insert(base.to_string()) {
        return base.to_string();
    }
    for n in 2usize.. {
        let candidate = format!("{base}-{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!("unbounded suffix loop")
}

pub(super) fn is_ruling_anchor(token: &str) -> bool {
    let Some((prefix, digits)) = token.split_once('-') else {
        return false;
    };
    !prefix.is_empty()
        && prefix.len() <= 3
        && prefix.chars().all(|c| c.is_ascii_uppercase())
        && !digits.is_empty()
        && digits.chars().all(|c| c.is_ascii_digit())
}

pub(super) fn srd_label(edition: &str) -> &'static str {
    match edition {
        "2014" => "SRD 5.1",
        "2024" => "SRD 5.2.1",
        _ => "SRD",
    }
}

pub(super) const SRD_KINDS: [(&str, &str); 12] = [
    ("rule_sections", "rule-section"),
    ("abilities", "ability"),
    ("creatures", "creature"),
    ("items", "item"),
    ("classes", "class"),
    ("subclasses", "subclass"),
    ("species", "species"),
    ("backgrounds", "background"),
    ("feats", "feat"),
    ("tables", "table"),
    ("masteries", "mastery"),
    ("conditions", "condition"),
];
