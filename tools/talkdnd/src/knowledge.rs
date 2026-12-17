//! Read-only agent knowledge API (`talkdnd knowledge`).
//!
//! Five commands — `search`, `get`, `cite`, `context`, `related` — expose the
//! DM's local knowledge sources through stable ids and a fixed result shape.
//! The module never writes a save, never builds a persistent index, never
//! touches the network and never reads `dm-secrets.md` into an output entry.
//!
//! Sources and authority labels:
//!
//! | authority | source |
//! |---|---|
//! | `ruling` | the save's `Rules/rulings*.md` (or shipped defaults when absent) |
//! | `save` | `entities.yaml`, `relations.yaml`, `memory.yaml`, `reveals.yaml`, `sandbox.yaml`, `clocks.yaml` (plus fresh `save.db` FTS5 hits from `canon.md` / `Sessions/*.md`) |
//! | `book` | converted player books under `Rules/<edition>/<slug>/index/` |
//! | `srd` | tracked SRD content packs under `Rules/combat/<edition>/srd/` |
//! | `adventure` | the save's converted adventure index and player-safe handouts |
//! | `original` | `original.yaml` (hidden faces are DM-only until revealed) |
//!
//! The authority labels are source categories, not a global precedence order.
//! The table authority for adjudication is the save's `Rules/rulings*.md`;
//! rulebooks and the SRD supply rules text; the adventure supplies story facts;
//! original content is the DM's creation.

use crate::{
    adventure, charsheet, check, clocks, entity, graph, handout, identify, library, memory,
    original, progress, reveal, sandbox, save, savedb, secret, start,
};
use anyhow::{anyhow, bail, Result};
use clap::{Subcommand, ValueEnum};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

mod context;
mod helpers;
mod index;
mod sources;

use context::*;
use helpers::*;
use index::*;
use sources::*;

const SEARCH_DEFAULT_LIMIT: usize = 20;
const SEARCH_HARD_CAP: usize = 500;
const EXCERPT_CAP: usize = 400;
const GET_CAP: usize = 4000;
const CONTEXT_PARTY_CAP: usize = 20;
const CONTEXT_KNOWN_CAP: usize = 20;
const CONTEXT_RELATION_CAP: usize = 20;
const CONTEXT_RULE_CAP: usize = 5;
const RELATED_HARD_CAP: usize = 100;
const RELATED_FRONTIER_CAP: usize = 50;

/// One knowledge result. `search`, `get` and `related` all use this shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub authority: String,
    pub title: String,
    pub citation: String,
    pub excerpt: String,
    /// Is the entry visible to players? Hidden entries are `false`.
    pub known: bool,
    /// `player` or `dm`.
    pub visibility: String,
    /// Why `related` returned this entry. Empty for `search` and `get`.
    pub via: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Scope {
    Srd,
    Book,
    Adventure,
    Save,
    Original,
    All,
}

impl Scope {
    fn authority(self) -> Option<&'static str> {
        match self {
            Scope::Srd => Some("srd"),
            Scope::Book => Some("book"),
            Scope::Adventure => Some("adventure"),
            Scope::Save => Some("save"),
            Scope::Original => Some("original"),
            Scope::All => None,
        }
    }
}

#[derive(Subcommand, Clone)]
pub enum Cmd {
    /// Search all knowledge sources (default: player-known entries only)
    Search {
        /// Words or phrase to find
        query: Vec<String>,
        /// srd | book | adventure | save | original | all
        #[arg(long, value_enum, default_value = "all")]
        scope: Scope,
        /// Maximum results (default 20; 0 means the hard cap of 500)
        #[arg(long, default_value_t = SEARCH_DEFAULT_LIMIT)]
        limit: usize,
        /// Also return DM-only save/adventure/original entries (never dm-secrets)
        #[arg(long)]
        include_hidden: bool,
    },
    /// Return one entry by id, with its citation
    Get {
        id: String,
        /// Allow a DM-only entry (never a dm-secrets entry)
        #[arg(long)]
        include_hidden: bool,
    },
    /// Print only the citation for one player-visible id
    Cite { id: String },
    /// Current scene, party, known facts, active relations and rules pointers
    Context { key: String },
    /// Graph relations and shared references for one id
    Related {
        id: String,
        /// 1 (default) or 2
        #[arg(long, default_value_t = 1)]
        depth: u8,
    },
}

pub fn run(root: &Path, save: &Path, cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Search {
            query,
            scope,
            limit,
            include_hidden,
        } => {
            let q = query.join(" ");
            let entries = search(root, save, &q, scope, limit, include_hidden)?;
            if entries.is_empty() {
                // Do not echo the query: it may be a term the party has not
                // learned yet, and this line can end up in a session log.
                println!(
                    "没有找到知识条目；试试更短的词、--scope all，或先构建书籍索引（talkdnd adventure index build）"
                );
            } else {
                for e in &entries {
                    print_entry(e);
                    println!();
                }
            }
        }
        Cmd::Get { id, include_hidden } => print_entry(&get(root, save, &id, include_hidden)?),
        Cmd::Cite { id } => println!("{}", cite(root, save, &id)?),
        Cmd::Context { key } => {
            for line in context(root, save, &key)? {
                println!("{line}");
            }
        }
        Cmd::Related { id, depth } => {
            let entries = related(root, save, &id, depth)?;
            if entries.is_empty() {
                println!("无相关条目");
            } else {
                for e in &entries {
                    print_entry(e);
                    println!();
                }
            }
        }
    }
    Ok(())
}

fn print_entry(e: &Entry) {
    println!("id: {}", e.id);
    println!("authority: {}", e.authority);
    println!("title: {}", one_line(&e.title));
    println!("citation: {}", e.citation);
    println!("excerpt: {}", one_line(&e.excerpt));
    println!("known: {}", e.known);
    println!("visibility: {}", e.visibility);
    if !e.via.is_empty() {
        println!("via: {}", e.via);
    }
}

// --------------------------------------------------------------- public API

/// Search the selected sources. The query is matched case-insensitively
/// against the id, title and a bounded excerpt. Results are grouped by fixed
/// authority order (ruling, save, book, srd, adventure, original), then by
/// relevance inside the group, then by id.
pub fn search(
    root: &Path,
    save: &Path,
    query: &str,
    scope: Scope,
    limit: usize,
    include_hidden: bool,
) -> Result<Vec<Entry>> {
    if limit > SEARCH_HARD_CAP {
        bail!("--limit 最大 {SEARCH_HARD_CAP}（收到 {limit}）；0 表示使用这个上限");
    }
    let q = adventure::normalize_for_search(query);
    if q.is_empty() {
        bail!("搜索词去掉标点后为空；写一个词或短语");
    }
    let index = Index::build_scoped(root, save, scope)?;
    let mut hits: Vec<(u8, Entry)> = Vec::new();
    let mut seen_ids: BTreeSet<String> = BTreeSet::new();
    for r in &index.entries {
        if r.blocked {
            continue;
        }
        if !include_hidden && r.entry.visibility != "player" {
            continue;
        }
        if let Some(authority) = scope.authority() {
            if r.entry.authority != authority {
                continue;
            }
        }
        if !r.search_text.contains(&q) {
            continue;
        }
        let title = adventure::normalize_for_search(&r.entry.title);
        let score = if title == q {
            0
        } else if title.contains(&q) {
            1
        } else {
            2
        };
        seen_ids.insert(r.entry.id.clone());
        hits.push((score, public_entry(r, false)));
    }
    // When a fresh `save.db` shadow index already exists, merge its read-only
    // FTS5/LIKE hits for save-scoped queries (enables multi-token FTS5 recall
    // and `canon.md` / `Sessions/*.md` matches without writing anything).
    if matches!(scope, Scope::All | Scope::Save) {
        merge_fresh_savedb_hits(
            root,
            save,
            query,
            include_hidden,
            &index,
            &mut seen_ids,
            &mut hits,
        );
    }
    // Group by source type first, then relevance inside the group, then id.
    // The group order is a stable presentation order, not a precedence claim.
    hits.sort_by(|a, b| {
        (authority_rank(&a.1.authority), a.0, a.1.id.as_str()).cmp(&(
            authority_rank(&b.1.authority),
            b.0,
            b.1.id.as_str(),
        ))
    });
    let take = if limit == 0 { SEARCH_HARD_CAP } else { limit };
    Ok(hits.into_iter().take(take).map(|(_, e)| e).collect())
}

/// Return one entry, with a longer excerpt than `search`.
pub fn get(root: &Path, save: &Path, id: &str, include_hidden: bool) -> Result<Entry> {
    let id = id.trim();
    if id.is_empty() {
        bail!("id 不能为空；先用 `talkdnd knowledge search` 找到条目");
    }
    let index = Index::build(root, save)?;
    let r = index
        .by_id(id)
        .ok_or_else(|| unknown_id_error(&index, id))?;
    if r.blocked {
        bail!(
            "该条目含未揭示的秘密词，不能输出；先用 `talkdnd reveal add` 记录揭示，再检查 `talkdnd secret list`"
        );
    }
    if r.entry.visibility != "player" && !include_hidden {
        bail!("`{id}` 是 DM 内容；加 --include-hidden 查看（dm-secrets 永不输出）");
    }
    Ok(public_entry(r, true))
}

/// Print only the citation for a player-visible id. Never returns a body.
pub fn cite(root: &Path, save: &Path, id: &str) -> Result<String> {
    let id = id.trim();
    if id.is_empty() {
        bail!("id 不能为空；先用 `talkdnd knowledge search` 找到条目");
    }
    let index = Index::build(root, save)?;
    let r = index
        .by_id(id)
        .ok_or_else(|| unknown_id_error(&index, id))?;
    if r.blocked || r.entry.visibility != "player" {
        bail!("该条目是 DM 内容或含未揭示秘密词；cite 只引用玩家可见条目");
    }
    Ok(r.entry.citation.clone())
}

/// The fixed `context <key>` view: scene → party → known → relations → rules.
/// Missing parts print `无`. Every item names its source.
pub fn context(root: &Path, save: &Path, key: &str) -> Result<Vec<String>> {
    let key = key.trim();
    let index = Index::build(root, save)?;
    let edition = edition(root, save)?;
    let terms = secret_terms(root, save)?;
    if hits_secret(key, &terms) {
        // Do not repeat the key: it may itself be an unrevealed secret term.
        bail!("该 key 含未揭示的秘密词；context 不输出");
    }
    let scene = progress::scene(save);
    let entities = load_entities(root, save)?;
    let focus = match entity::resolve(&entities, key) {
        Ok(e) if e.dm_only => bail!("{} 是 DM-only 实体；不在玩家视图输出", e.id),
        Ok(e) => Some(e),
        Err(_) => None,
    };
    let focus_name = focus
        .map(|e| e.name.clone())
        .unwrap_or_else(|| key.to_string());
    let mut out = Vec::new();

    // 1. Current scene.
    match &scene {
        Some(s) if !hits_secret(s, &terms) => out.push(format!(
            "当前场景：{s}（来源：{}）",
            save_rel(root, save, progress::FILE)
        )),
        Some(_) => out.push("当前场景：无".into()),
        None => out.push("当前场景：无".into()),
    }
    if let Some(e) = focus {
        if !hits_secret(&e.name, &terms) {
            out.push(format!(
                "焦点：{}（{}，来源：{}）",
                e.name,
                e.id,
                save_rel(root, save, entity::FILE)
            ));
        }
    } else if !key.is_empty() && !hits_secret(key, &terms) {
        out.push(format!("焦点：{key}（来源：输入）"));
    }

    // 2. Party.
    let mut party = party_lines(root, save);
    party.retain(|l| !hits_secret(l, &terms));
    if party.is_empty() {
        out.push("队伍：无".into());
    } else {
        out.push("队伍：".into());
        out.extend(party);
    }

    // 3. Known facts, memories, original content and identified names.
    let mut known = known_lines(root, save)?;
    known.retain(|l| !hits_secret(l, &terms));
    if known.is_empty() {
        out.push("已知：无".into());
    } else {
        out.push("已知：".into());
        out.extend(known);
    }

    // 4. Active relations (all for a scene key, the focus entity's for an entity).
    let mut relations = relation_lines(root, save, focus)?;
    relations.retain(|l| !hits_secret(l, &terms));
    if relations.is_empty() {
        out.push("关系：无".into());
    } else {
        out.push("关系：".into());
        out.extend(relations);
    }

    // 5. Rules pointers.
    let mut rules = rule_lines(root, &index, &edition, key, &focus_name);
    rules.retain(|l| !hits_secret(l, &terms));
    if rules.is_empty() {
        out.push("规则：无".into());
    } else {
        out.push("规则：".into());
        out.extend(rules);
    }
    Ok(out)
}

/// Graph relations plus shared references (entity / scene / original /
/// adventure). `depth` is 1 or 2; results are deduplicated and sorted.
pub fn related(root: &Path, save: &Path, id: &str, depth: u8) -> Result<Vec<Entry>> {
    if !(1..=2).contains(&depth) {
        bail!("--depth 只能是 1 或 2（收到 {depth}）");
    }
    let id = id.trim();
    if id.is_empty() {
        bail!("id 不能为空；先用 `talkdnd knowledge search` 找到条目");
    }
    let index = Index::build(root, save)?;
    let seed = index
        .by_id(id)
        .ok_or_else(|| unknown_id_error(&index, id))?;
    if seed.blocked || seed.entry.visibility != "player" {
        bail!("该条目是 DM 内容或含未揭示秘密词；related 只展开玩家可见条目");
    }
    let session = entity::current_session(save).unwrap_or_default();
    let entities = load_entities(root, save)?;
    let relations = load_relations(root, save)?;

    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    let mut visited: BTreeSet<String> = BTreeSet::new();
    visited.insert(seed.entry.id.clone());
    let mut frontier: Vec<String> = vec![seed.entry.id.clone()];
    for _ in 0..depth {
        let mut next: BTreeSet<String> = BTreeSet::new();
        for node in &frontier {
            for (neighbor, via) in neighbors(&index, &entities, &relations, &session, node) {
                if neighbor == seed.entry.id || visited.contains(&neighbor) {
                    continue;
                }
                let Some(entry) = index.by_id(&neighbor) else {
                    continue;
                };
                if entry.blocked || entry.entry.visibility != "player" {
                    continue;
                }
                seen.entry(neighbor.clone())
                    .and_modify(|old| {
                        if via < *old {
                            *old = via.clone();
                        }
                    })
                    .or_insert(via);
                next.insert(neighbor);
            }
        }
        visited.extend(next.iter().cloned());
        frontier = next.into_iter().take(RELATED_FRONTIER_CAP).collect();
    }

    let mut out: Vec<Entry> = seen
        .into_iter()
        .filter_map(|(id, via)| {
            index.by_id(&id).map(|r| {
                let mut e = public_entry(r, false);
                e.via = via;
                e
            })
        })
        .collect();
    out.sort_by(|a, b| {
        (authority_rank(&a.authority), a.id.as_str())
            .cmp(&(authority_rank(&b.authority), b.id.as_str()))
    });
    out.truncate(RELATED_HARD_CAP);
    Ok(out)
}
