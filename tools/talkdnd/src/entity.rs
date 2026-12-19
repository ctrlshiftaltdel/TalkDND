//! Story entities (P04; LetsPlay/docs/campaign-continuity.md §4.3/§5.3).
//!
//! `talkdnd entity ...` keeps the stable-id ledger of NPCs, locations,
//! factions, quests and items in `Saves/<slot>/entities.yaml` (version 1).
//! Name/alias clashes are refused and never auto-merged; `rename` keeps the
//! old name as an alias and logs the change; `retire` keeps the record.
//! Default outputs are the player view: `dm_only` entities never appear and
//! retired entities stay out of the default list. Candidate suggestions from
//! logs or handouts are never written automatically — `entity add` is the
//! only write path, and every name/alias clash is refused.

use anyhow::{bail, Context, Result};
use clap::Subcommand;
use combat_sim::fsutil::atomic_write;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const FILE: &str = "entities.yaml";
pub const VERSION: u32 = 1;
pub const TYPES: [&str; 5] = ["npc", "location", "faction", "quest", "item"];
pub const ATTITUDES: [&str; 3] = ["friendly", "indifferent", "hostile"];

/// Normalize a 2024 Influence NPC attitude (`friendly|indifferent|hostile`).
pub fn normalize_attitude(raw: &str) -> Result<String> {
    let s = raw.trim().to_ascii_lowercase();
    if ATTITUDES.contains(&s.as_str()) {
        Ok(s)
    } else {
        bail!(
            "--attitude 必须是 {} 之一（收到 `{}`）",
            ATTITUDES.join(" / "),
            raw.trim()
        )
    }
}

/// One entity row (contract §4.3; field names frozen).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Entity {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub first_seen: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub dm_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attitude: Option<String>,
    /// Optional roleplay voice cue (speech cadence / mannerism; public-safe).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// Optional DM-only secret agenda/motivation (NEVER shown in player views).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agenda: Option<String>,
}

/// `entities.yaml`, version 1.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Ledger {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub entities: Vec<Entity>,
}

#[derive(Subcommand, Clone)]
pub enum Cmd {
    /// Register a new entity (name/alias conflicts are rejected)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Add {
        /// npc | location | faction | quest | item
        #[arg(long = "type")]
        kind: String,
        #[arg(long)]
        name: String,
        /// Alternative name (repeatable)
        #[arg(long)]
        alias: Vec<String>,
        /// Where or when it first appeared
        #[arg(long)]
        first_seen: Option<String>,
        /// DM-only entity (never in the player view)
        #[arg(long)]
        dm_only: bool,
        /// Initial NPC attitude (2024 Influence: friendly|indifferent|hostile; npc only)
        #[arg(long)]
        attitude: Option<String>,
    },
    /// List entities (default: active only)
    List {
        /// Only this type: npc | location | faction | quest | item
        #[arg(long = "type")]
        kind: Option<String>,
        /// Include retired entities (marked)
        #[arg(long)]
        all: bool,
    },
    /// Show every field of one entity and its relation count
    Show { id: String },
    /// Rename an entity (the old name becomes an alias)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Rename {
        /// Entity id or name
        id: String,
        /// The new name
        name: String,
    },
    /// Retire an entity (the record is kept)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Retire { id: String },
    /// Set or clear an NPC's attitude (friendly|indifferent|hostile|clear)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Attitude {
        /// Entity id or name
        id: String,
        /// friendly | indifferent | hostile | clear
        value: String,
    },
    /// Set or clear an NPC's voice cue and/or DM-only agenda
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Voice {
        /// Entity id or name
        id: String,
        /// Public-safe roleplay voice/mannerism cue
        #[arg(long)]
        voice: Option<String>,
        /// DM-only secret agenda (NEVER shown in player views)
        #[arg(long)]
        agenda: Option<String>,
        /// Clear both voice and agenda
        #[arg(long)]
        clear: bool,
    },
}

/// `entity add|list|show|rename|retire|attitude` (P04, TASK-0062).
pub fn run(root: &Path, save: &Path, cmd: Cmd) -> Result<()> {
    let _ = root;
    let lines = match cmd {
        Cmd::Add {
            kind,
            name,
            alias,
            first_seen,
            dm_only,
            attitude,
        } => vec![add_with_attitude(
            save,
            &kind,
            &name,
            &alias,
            first_seen.as_deref(),
            dm_only,
            attitude.as_deref(),
        )?],
        Cmd::List { kind, all } => list(save, kind.as_deref(), all)?,
        Cmd::Show { id } => show(save, &id)?,
        Cmd::Rename { id, name } => vec![rename(save, &id, &name)?],
        Cmd::Retire { id } => vec![retire(save, &id)?],
        Cmd::Attitude { id, value } => vec![set_attitude(save, &id, &value)?],
        Cmd::Voice {
            id,
            voice,
            agenda,
            clear,
        } => vec![set_voice(
            save,
            &id,
            voice.as_deref(),
            agenda.as_deref(),
            clear,
        )?],
    };
    for l in lines {
        println!("{l}");
    }
    Ok(())
}

// ------------------------------------------------------------------- ledger

fn path(save: &Path) -> PathBuf {
    save.join(FILE)
}

/// Load `entities.yaml`; a missing file is an empty ledger, a newer schema
/// version is refused.
pub fn load(save: &Path) -> Result<Ledger> {
    let p = path(save);
    if !p.is_file() {
        return Ok(Ledger::default());
    }
    let ledger: Ledger = serde_norway::from_str(
        &fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?,
    )
    .with_context(|| format!("invalid {}", p.display()))?;
    if ledger.version > VERSION {
        bail!(
            "{}: unsupported entity schema version {} (this talkdnd supports {VERSION}); update talkdnd",
            p.display(),
            ledger.version
        );
    }
    Ok(ledger)
}

fn store(save: &Path, ledger: &Ledger) -> Result<()> {
    let mut current = ledger.clone();
    current.version = VERSION;
    let text = format!(
        "# TalkDND entity ledger: stable ids for story NPCs, locations, factions, quests, items.
# Write with `talkdnd entity ...`; hand edits are reported by `talkdnd check`.
{}",
        serde_norway::to_string(&current)?
    );
    atomic_write(path(save), text.as_bytes())
}

fn next_id(ledger: &Ledger) -> String {
    let max = ledger
        .entities
        .iter()
        .filter_map(|e| e.id.strip_prefix("E-").and_then(|n| n.parse::<u32>().ok()))
        .max()
        .unwrap_or(0);
    format!("E-{:03}", max + 1)
}

// ------------------------------------------------------------- session model

/// The current session: the newest log file name (contract §2.1).
pub fn current_session(save: &Path) -> Result<String> {
    let log = crate::save::log_path(save)?;
    Ok(log
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string())
}

/// Compare key for stored session values: drop any `#anchor`.
pub fn session_key(session: &str) -> String {
    session
        .trim()
        .split('#')
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

/// Session log file names in Sessions/, sorted (README.md excluded).
fn log_names(save: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(save.join("Sessions"))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".md") && !n.eq_ignore_ascii_case("README.md"))
        .collect();
    v.sort();
    v
}

/// Resolve user input to a canonical session identifier (contract §2.1: the
/// log file name): strip any `#anchor`, then match the rest against the
/// session logs — an exact name wins, otherwise a unique prefix or stem.
/// Unmatched input (a future session without a file yet) compares as
/// `<input>.md`.
pub fn resolve_session(save: &Path, input: &str) -> String {
    let base = input.trim().split('#').next().unwrap_or("").trim();
    if base.is_empty() || base.ends_with(".md") {
        return base.to_string();
    }
    let mut hits: Vec<String> = log_names(save)
        .into_iter()
        .filter(|n| n == base || n.starts_with(base) || n.strip_suffix(".md") == Some(base))
        .collect();
    hits.dedup();
    if hits.len() == 1 {
        hits.remove(0)
    } else {
        format!("{base}.md")
    }
}

/// Append one line to the newest session log (skipped when there is none).
pub(crate) fn dm_log_line(save: &Path, dm_only: bool, line: &str) -> Result<()> {
    let mark = if dm_only { "［DM］" } else { "" };
    log_line(save, &format!("{mark}{}", line.replace(['\r', '\n'], " ")))
}

pub(crate) fn log_line(save: &Path, line: &str) -> Result<()> {
    if let Some(log) = crate::save::latest_log(save) {
        crate::save::append(
            &log,
            &format!("- [{}] {line}", chrono::Local::now().format("%H:%M")),
        )?;
    }
    Ok(())
}

// --------------------------------------------------------------- resolution

/// Canonical entity id from loose input: `e1`, `E-1`, `e-001` → `E-001`.
fn canonical_id(input: &str) -> Option<String> {
    canonical_prefixed_id('e', input)
}

/// Shared id normalizer for the `E-`/`R-` families: `r1`, `R-1`, `r-001`
/// → `R-001`. Non-numeric input is not an id.
pub(crate) fn canonical_prefixed_id(prefix: char, input: &str) -> Option<String> {
    let s = input.trim();
    let rest = s
        .strip_prefix(prefix.to_ascii_uppercase())
        .or_else(|| s.strip_prefix(prefix.to_ascii_lowercase()))?;
    let rest = rest.strip_prefix('-').unwrap_or(rest);
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = rest.parse().ok()?;
    Some(format!("{}-{n:03}", prefix.to_ascii_uppercase()))
}

/// Resolve `key` (id, name or alias, case-insensitive) to one entity.
/// Ambiguous keys are refused with the candidates; nothing is guessed.
pub fn resolve<'a>(ledger: &'a Ledger, key: &str) -> Result<&'a Entity> {
    let key = key.trim();
    if key.is_empty() {
        bail!("需要实体 id 或名称");
    }
    if let Some(id) = canonical_id(key) {
        if let Some(e) = ledger.entities.iter().find(|e| e.id == id) {
            return Ok(e);
        }
    }
    let lower = key.to_lowercase();
    let hits: Vec<&Entity> = ledger
        .entities
        .iter()
        .filter(|e| {
            e.name.to_lowercase() == lower || e.aliases.iter().any(|a| a.to_lowercase() == lower)
        })
        .collect();
    match hits.as_slice() {
        [one] => Ok(one),
        [] => bail!("没有实体 `{key}`；`entity list` 看全部，或用实体 id"),
        many => bail!(
            "`{key}` 有歧义，请用实体 id 指定：{}",
            many.iter()
                .map(|e| format!("{}（{}）", e.id, e.name))
                .collect::<Vec<_>>()
                .join("、")
        ),
    }
}

/// Entities whose name or one of their aliases equals `name`
/// (case-insensitive), as human-readable clash lines. `exclude` skips one id
/// (the entity being renamed).
fn clash_lines(ledger: &Ledger, name: &str, exclude: Option<&str>) -> Vec<String> {
    let lower = name.trim().to_lowercase();
    let mut out = Vec::new();
    for e in &ledger.entities {
        if Some(e.id.as_str()) == exclude {
            continue;
        }
        if e.name.to_lowercase() == lower {
            out.push(format!("{}（{}）的主名", e.id, e.name));
        } else if let Some(a) = e.aliases.iter().find(|a| a.to_lowercase() == lower) {
            out.push(format!("{}（{}）的别名 `{a}`", e.id, e.name));
        }
    }
    out
}

/// `E-001（Mira）`; unknown ids (hand-edited ledgers) render with `（?）`.
pub fn display(ledger: &Ledger, id: &str) -> String {
    match ledger.entities.iter().find(|e| e.id == id) {
        Some(e) => format!("{}（{}）", e.id, e.name),
        None => format!("{id}（?）"),
    }
}

/// Read-only name/alias audit for `talkdnd check` (contract §3.4): names or
/// aliases (case-insensitive) shared by two or more entities, plus a record
/// whose own alias equals its name — the fallback for hand-edited ledgers,
/// since `add`/`rename` already refuse clashes at write time. One line per
/// finding; a pair sharing several keys is reported once per key, not per
/// direction. Never writes anything.
pub fn audit_names(ledger: &Ledger) -> Vec<String> {
    use std::collections::BTreeMap;
    let mut by_key: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut out = Vec::new();
    for e in &ledger.entities {
        let key = e.name.to_lowercase();
        by_key
            .entry(key.clone())
            .or_default()
            .push((e.id.clone(), format!("{}（{}）主名", e.id, e.name)));
        for a in &e.aliases {
            by_key
                .entry(a.to_lowercase())
                .or_default()
                .push((e.id.clone(), format!("{}（{}）别名 `{a}`", e.id, e.name)));
        }
        if e.aliases.iter().any(|a| a.to_lowercase() == key) {
            out.push(format!("实体 {}（{}）的主名与别名相同", e.id, e.name));
        }
    }
    for (key, holders) in &by_key {
        let mut ids: Vec<&str> = holders.iter().map(|(id, _)| id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.len() > 1 {
            let rendered: Vec<&str> = holders.iter().map(|(_, r)| r.as_str()).collect();
            out.push(format!("名称/别名冲突「{key}」：{}", rendered.join("、")));
        }
    }
    out
}

// ----------------------------------------------------------------- commands

/// `entity add`: register one entity. Any name/alias clash — including
/// re-adding the same kind and name — is refused with the conflicting
/// entities; nothing is auto-merged or silently deduplicated.
pub fn add(
    save: &Path,
    kind: &str,
    name: &str,
    aliases: &[String],
    first_seen: Option<&str>,
    dm_only: bool,
) -> Result<String> {
    add_with_attitude(save, kind, name, aliases, first_seen, dm_only, None)
}

pub fn add_with_attitude(
    save: &Path,
    kind: &str,
    name: &str,
    aliases: &[String],
    first_seen: Option<&str>,
    dm_only: bool,
    attitude: Option<&str>,
) -> Result<String> {
    let kind = kind.trim().to_lowercase();
    if !TYPES.contains(&kind.as_str()) {
        bail!("--type 必须是 {} 之一", TYPES.join(" / "));
    }
    let attitude = match attitude {
        Some(raw) => {
            if kind != "npc" {
                bail!("只有 npc 类型实体支持 --attitude（收到 `--type {kind}`）");
            }
            Some(normalize_attitude(raw)?)
        }
        None => None,
    };
    let name = name.trim();
    if name.is_empty() {
        bail!("--name 不能为空");
    }
    let trimmed: Vec<String> = aliases.iter().map(|a| a.trim().to_string()).collect();
    let mut aliases: Vec<String> = Vec::new();
    for a in trimmed {
        if a.is_empty() {
            bail!("--alias 不能为空");
        }
        if a.to_lowercase() == name.to_lowercase() {
            bail!("别名 `{a}` 与主名相同");
        }
        if !aliases.iter().any(|x| x.to_lowercase() == a.to_lowercase()) {
            aliases.push(a);
        }
    }
    let ledger = load(save)?;
    let mut clashes = clash_lines(&ledger, name, None);
    for a in &aliases {
        clashes.extend(clash_lines(&ledger, a, None));
    }
    if !clashes.is_empty() {
        bail!(
            "名称/别名冲突，未登记（不自动合并；请改名，或直接使用既有实体）：
- {}",
            clashes.join(
                "
- "
            )
        );
    }
    let first_seen = match first_seen.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s.to_string(),
        None => current_session(save)?,
    };
    let entity = Entity {
        id: next_id(&ledger),
        kind: kind.clone(),
        name: name.to_string(),
        aliases,
        first_seen: first_seen.clone(),
        status: "active".into(),
        dm_only,
        attitude,
        voice: None,
        agenda: None,
    };
    let line = entity_line(&entity, false);
    let id = entity.id.clone();
    let mut entities = ledger.entities;
    entities.push(entity);
    store(
        save,
        &Ledger {
            version: VERSION,
            entities,
        },
    )?;
    dm_log_line(
        save,
        dm_only,
        &format!("实体 {id} 登记：{kind}「{name}」（首见 {first_seen}）"),
    )?;
    Ok(line)
}

fn entity_line(e: &Entity, all: bool) -> String {
    let mut line = format!("{}  {}  {}", e.id, e.kind, e.name);
    if !e.aliases.is_empty() {
        line += &format!("（别名：{}）", e.aliases.join("、"));
    }
    if let Some(att) = &e.attitude {
        line += &format!("  [态度: {att}]");
    }
    if all {
        if let Some(v) = &e.voice {
            line += &format!("  [声线: {v}]");
        }
        if let Some(a) = &e.agenda {
            line += &format!("  [DM-议程: {a}]");
        }
        if e.status == "retired" {
            line += "  [retired]";
        }
        if e.dm_only {
            line += "  [DM-only]";
        }
    }
    line
}

/// `entity list`: default is the player view (active, non-dm_only);
/// `--all` is the DM view with status and dm_only markers.
pub fn list(save: &Path, kind: Option<&str>, all: bool) -> Result<Vec<String>> {
    let ledger = load(save)?;
    let kind = kind.map(|k| k.trim().to_lowercase());
    if let Some(k) = &kind {
        if !TYPES.contains(&k.as_str()) {
            bail!("--type 必须是 {} 之一", TYPES.join(" / "));
        }
    }
    let mut out = Vec::new();
    for e in &ledger.entities {
        if let Some(k) = &kind {
            if e.kind != *k {
                continue;
            }
        }
        if !all && (e.dm_only || e.status == "retired") {
            continue;
        }
        out.push(entity_line(e, all));
    }
    if out.is_empty() {
        out.push("（没有符合条件的实体；`entity add --type npc --name …` 登记）".into());
    }
    Ok(out)
}

/// `entity show`: every field of one entity plus its active relation count.
/// The key resolves among public entities only (`dm_only` rows are not
/// candidates, so a hidden entity gets the same refusal as an unknown key),
/// and the count reuses the default relation visibility: only rows in force
/// whose row and both endpoints are public, exactly like `relation context`.
pub fn show(save: &Path, key: &str) -> Result<Vec<String>> {
    let ledger = load(save)?;
    let e = crate::graph::resolve_public(&ledger, key)?;
    let session = current_session(save)?;
    let relations = crate::graph::load(save)?;
    let active = crate::graph::active_for(&relations, &ledger, &e.id, &session).len();
    let mut out = vec![entity_line(e, false)];
    out.push(format!("- 首见：{}", e.first_seen));
    out.push(format!(
        "- 状态：{}",
        if e.status == "retired" {
            "retired"
        } else {
            "active"
        }
    ));
    if let Some(att) = &e.attitude {
        out.push(format!("- 态度：{att}"));
    }
    if let Some(v) = &e.voice {
        out.push(format!("- 声线：{v}"));
    }
    // `agenda` is strictly DM-only and MUST NEVER appear in `entity show`.
    out.push(format!("- 生效关系：{active} 条"));
    Ok(out)
}

/// `entity rename`: the old name becomes an alias and the change is logged;
/// repeating the same rename is a no-op. Clashes with other entities are
/// refused; renaming to one of its own aliases promotes that alias.
pub fn rename(save: &Path, key: &str, new_name: &str) -> Result<String> {
    let new_name = new_name.trim();
    if new_name.is_empty() {
        bail!("新名称不能为空");
    }
    let mut ledger = load(save)?;
    let e = resolve(&ledger, key)?;
    let (id, old_name) = (e.id.clone(), e.name.clone());
    if old_name.to_lowercase() == new_name.to_lowercase() {
        return Ok(format!("{id} 已名「{new_name}」；未改动"));
    }
    let clashes = clash_lines(&ledger, new_name, Some(&id));
    if !clashes.is_empty() {
        bail!(
            "名称/别名冲突，未改名（不自动合并）：
- {}",
            clashes.join(
                "
- "
            )
        );
    }
    let pos = ledger
        .entities
        .iter()
        .position(|x| x.id == id)
        .context("entity vanished mid-rename")?;
    let e = &mut ledger.entities[pos];
    e.aliases
        .retain(|a| a.to_lowercase() != new_name.to_lowercase());
    if !e
        .aliases
        .iter()
        .any(|a| a.to_lowercase() == old_name.to_lowercase())
    {
        e.aliases.push(old_name.clone());
    }
    e.name = new_name.to_string();
    store(save, &ledger)?;
    dm_log_line(
        save,
        ledger.entities[pos].dm_only,
        &format!("实体 {id} 改名：{old_name} → {new_name}（旧名保留为别名）"),
    )?;
    Ok(format!(
        "{id} 改名：{old_name} → {new_name}（旧名保留为别名）"
    ))
}

/// `entity retire`: only the status changes; the record is kept. Retiring a
/// retired entity is a no-op.
pub fn retire(save: &Path, key: &str) -> Result<String> {
    let mut ledger = load(save)?;
    let e = resolve(&ledger, key)?;
    let (id, name) = (e.id.clone(), e.name.clone());
    if e.status == "retired" {
        return Ok(format!("{id}（{name}）已退役；未改动"));
    }
    let pos = ledger
        .entities
        .iter()
        .position(|x| x.id == id)
        .context("entity vanished mid-retire")?;
    ledger.entities[pos].status = "retired".into();
    store(save, &ledger)?;
    dm_log_line(
        save,
        ledger.entities[pos].dm_only,
        &format!("实体 {id}（{name}）退役；记录保留"),
    )?;
    Ok(format!("{id}（{name}）已退役；记录保留"))
}

/// `entity attitude`: set or clear an NPC entity's attitude (`friendly|indifferent|hostile|clear`).
pub fn set_attitude(save: &Path, key: &str, value: &str) -> Result<String> {
    let v = value.trim().to_ascii_lowercase();
    let new_att = if matches!(v.as_str(), "clear" | "none" | "-") {
        None
    } else {
        Some(normalize_attitude(&v)?)
    };
    let mut ledger = load(save)?;
    let e = resolve(&ledger, key)?;
    if e.kind != "npc" {
        bail!(
            "{}（{}）类型是 {}，只有 npc 实体支持态度记录",
            e.id,
            e.name,
            e.kind
        );
    }
    let (id, name) = (e.id.clone(), e.name.clone());
    if e.attitude == new_att {
        return Ok(format!(
            "{id}（{name}）态度未变化（{}）；未改动",
            new_att.as_deref().unwrap_or("未设置")
        ));
    }
    let pos = ledger
        .entities
        .iter()
        .position(|x| x.id == id)
        .context("entity vanished mid-attitude")?;
    ledger.entities[pos].attitude = new_att.clone();
    store(save, &ledger)?;
    let desc = match new_att {
        Some(att) => format!("态度设为 {att}"),
        None => "态度已清除".to_string(),
    };
    dm_log_line(
        save,
        ledger.entities[pos].dm_only,
        &format!("实体 {id}（{name}）{desc}"),
    )?;
    Ok(format!("{id}（{name}）{desc}"))
}

/// `entity voice`: set or clear an NPC's public voice cue and/or DM-only agenda.
pub fn set_voice(
    save: &Path,
    key: &str,
    voice: Option<&str>,
    agenda: Option<&str>,
    clear: bool,
) -> Result<String> {
    if !clear && voice.is_none() && agenda.is_none() {
        bail!("需要 --voice、--agenda 或 --clear；存档未改动");
    }
    let mut ledger = load(save)?;
    let e = resolve(&ledger, key)?;
    if e.kind != "npc" {
        bail!(
            "{}（{}）类型是 {}，只有 npc 实体支持声线与议程记录；存档未改动",
            e.id,
            e.name,
            e.kind
        );
    }
    let (id, name) = (e.id.clone(), e.name.clone());
    let pos = ledger
        .entities
        .iter()
        .position(|x| x.id == id)
        .context("entity vanished mid-voice")?;
    if clear {
        ledger.entities[pos].voice = None;
        ledger.entities[pos].agenda = None;
    } else {
        if let Some(v) = voice {
            let t = v.trim();
            ledger.entities[pos].voice = if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            };
        }
        if let Some(a) = agenda {
            let t = a.trim();
            ledger.entities[pos].agenda = if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            };
        }
    }
    store(save, &ledger)?;
    let desc = if clear {
        "声线与 DM 议程已清除".to_string()
    } else {
        let mut parts = Vec::new();
        if voice.is_some() {
            parts.push("声线已更新");
        }
        if agenda.is_some() {
            parts.push("DM-only 议程已更新");
        }
        parts.join("，")
    };
    // Never echo DM-only agenda text into the player-readable session log.
    dm_log_line(
        save,
        ledger.entities[pos].dm_only,
        &format!("实体 {id}（{name}）{desc}"),
    )?;
    Ok(format!("{id}（{name}）{desc}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_keys_drop_anchors_only() {
        assert_eq!(
            session_key("2026-10-24-session-01.md"),
            "2026-10-24-session-01.md"
        );
        assert_eq!(
            session_key("2026-10-24-session-01.md#宴会厅"),
            "2026-10-24-session-01.md"
        );
        assert_eq!(session_key("  x  "), "x");
    }

    #[test]
    fn loose_session_input_resolves_to_log_names() {
        let d = std::env::temp_dir().join(format!("talkdnd-session-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("Sessions")).unwrap();
        for name in [
            "2030-01-02-session-00-setup.md",
            "2030-01-02-session-01.md",
            "README.md",
        ] {
            fs::write(d.join("Sessions").join(name), "# s\n").unwrap();
        }
        assert_eq!(
            resolve_session(&d, "2030-01-02-session-00"),
            "2030-01-02-session-00-setup.md"
        );
        assert_eq!(
            resolve_session(&d, "2030-01-02-session-01#酒馆"),
            "2030-01-02-session-01.md"
        );
        assert_eq!(
            resolve_session(&d, "2030-01-02-session-01.md"),
            "2030-01-02-session-01.md"
        );
        // A future session without a file falls back to <input>.md.
        assert_eq!(
            resolve_session(&d, "2030-01-02-session-02"),
            "2030-01-02-session-02.md"
        );
        // Ambiguous prefixes stay as given (plus .md).
        assert_eq!(resolve_session(&d, "2030-01-02"), "2030-01-02.md");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn canonical_ids_accept_loose_input() {
        assert_eq!(canonical_id("e1"), Some("E-001".into()));
        assert_eq!(canonical_id("E-12"), Some("E-012".into()));
        assert_eq!(canonical_id("e-003"), Some("E-003".into()));
        assert_eq!(canonical_id("Mira"), None);
        assert_eq!(canonical_id("e"), None);
        assert_eq!(canonical_id("e-x"), None);
    }
}
