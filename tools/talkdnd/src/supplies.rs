//! Supplies, consumables, magic item attunement (3-slot limit), and lightweight
//! downtime/crafting ledger (`Saves/<slot>/supplies.yaml`, Phase G2).
//!
//! All data is stored per-save in `Saves/<slot>/supplies.yaml` (version 1).
//! Read-only commands (`supplies show`, `downtime list`) never create the file.

use anyhow::{bail, Context, Result};
use clap::Subcommand;
use combat_sim::fsutil::atomic_write;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub const FILE: &str = "supplies.yaml";
pub const VERSION: u32 = 1;
/// Standard D&D 5e / 5.5e maximum magic item attunement slots per character.
pub const MAX_ATTUNEMENT_SLOTS: usize = 3;

fn default_version() -> u32 {
    VERSION
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartySupplies {
    #[serde(default)]
    pub rations: u32,
    #[serde(default)]
    pub water_days: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ammunition: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub consumables: BTreeMap<String, u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttunedItem {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub attuned_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DowntimeStatus {
    #[default]
    InProgress,
    Completed,
}

impl DowntimeStatus {
    pub fn zh(self) -> &'static str {
        match self {
            Self::InProgress => "进行中",
            Self::Completed => "已完成",
        }
    }
}

impl fmt::Display for DowntimeStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DowntimeEntry {
    pub id: String,
    pub character: String,
    pub activity: String,
    pub target: String,
    pub days_spent: u32,
    pub days_required: u32,
    #[serde(default)]
    pub gold_spent: u32,
    #[serde(default)]
    pub status: DowntimeStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuppliesLedger {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub party_supplies: PartySupplies,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attunements: BTreeMap<String, Vec<AttunedItem>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub downtime: Vec<DowntimeEntry>,
}

impl Default for SuppliesLedger {
    fn default() -> Self {
        Self {
            version: VERSION,
            party_supplies: PartySupplies::default(),
            attunements: BTreeMap::new(),
            downtime: Vec::new(),
        }
    }
}

#[derive(Subcommand, Clone)]
pub enum SuppliesCmd {
    /// Show party supplies, consumables, ammunition, and magic item attunements (read-only)
    Show {
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Set party supply quantities (`--rations N`, `--water N`, `--ammo kind=N`, `--consumable name=N`)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Set {
        /// Set rations count
        #[arg(long)]
        rations: Option<u32>,
        /// Set water supply in days
        #[arg(long)]
        water: Option<u32>,
        /// Set ammunition quantity as `kind=N` (repeatable, e.g. `--ammo arrows=20`)
        #[arg(long)]
        ammo: Vec<String>,
        /// Set consumable quantity as `name=N` (repeatable, e.g. `--consumable healing_potion=2`)
        #[arg(long)]
        consumable: Vec<String>,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Deduct supplies, ammunition, or consumables safely (fails if insufficient)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Use {
        /// Deduct rations count
        #[arg(long)]
        rations: Option<u32>,
        /// Deduct water supply in days
        #[arg(long)]
        water: Option<u32>,
        /// Deduct ammunition as `kind=N` (repeatable)
        #[arg(long)]
        ammo: Vec<String>,
        /// Deduct consumable as `name=N` (repeatable)
        #[arg(long)]
        consumable: Vec<String>,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Attune a character to a magic item (strictly enforces the 3-slot D&D 5e limit)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Attune {
        /// Character name or id
        character: String,
        /// Magic item name
        item: String,
        /// Optional notes (e.g. charges, source, requirements)
        #[arg(long)]
        notes: Option<String>,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// End a character's attunement to a magic item (frees an attunement slot)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Unattune {
        /// Character name or id
        character: String,
        /// Magic item name
        item: String,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand, Clone)]
pub enum DowntimeCmd {
    /// List downtime and crafting projects (read-only)
    List {
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Log or advance a downtime/crafting project (auto-completes when days_spent >= days_required)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Log {
        /// Character name or id
        character: String,
        /// Activity type (e.g. crafting, training, research)
        activity: String,
        /// Project target (e.g. "Potion of Healing", "Elvish", "Arcane Lore")
        target: String,
        /// Days spent in this log entry
        #[arg(long)]
        days: u32,
        /// Total days required to complete the project (defaults to `--days` on creation)
        #[arg(long)]
        required: Option<u32>,
        /// Gold pieces spent in this log entry
        #[arg(long, default_value_t = 0)]
        gold: u32,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
}

pub fn path(save: &Path) -> PathBuf {
    save.join(FILE)
}

pub fn load(save: &Path) -> Result<SuppliesLedger> {
    let p = path(save);
    if !p.is_file() {
        return Ok(SuppliesLedger::default());
    }
    let text = fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
    let data: SuppliesLedger =
        serde_norway::from_str(&text).with_context(|| format!("parse {}", p.display()))?;
    if data.version > VERSION {
        bail!(
            "{} 版本 {} 高于当前 talkdnd 支持的 v{}；请升级 talkdnd",
            p.display(),
            data.version,
            VERSION
        );
    }
    Ok(data)
}

pub fn store(save: &Path, data: &SuppliesLedger) -> Result<()> {
    let mut out = data.clone();
    out.version = VERSION;
    let text = serde_norway::to_string(&out)?;
    atomic_write(path(save), text.as_bytes())?;
    Ok(())
}

fn log_line(save: &Path, line: &str) -> Result<()> {
    if let Some(log) = crate::save::latest_log(save) {
        crate::save::append(
            &log,
            &format!("- [{}] {line}", chrono::Local::now().format("%H:%M")),
        )?;
    }
    Ok(())
}

fn parse_kv(raw: &str, flag: &str) -> Result<(String, u32)> {
    let Some((k, v)) = raw.split_once('=') else {
        bail!("--{flag} 参数格式应为 `name=N`，收到 `{raw}`");
    };
    let key = k.trim();
    if key.is_empty() {
        bail!("--{flag} 名称不能为空：`{raw}`");
    }
    let val: u32 = v
        .trim()
        .parse()
        .with_context(|| format!("--{flag} 数量必须为非负整数：`{raw}`"))?;
    Ok((key.to_string(), val))
}

fn find_attunement_key(
    attunements: &BTreeMap<String, Vec<AttunedItem>>,
    character: &str,
) -> Option<String> {
    let needle = character.trim();
    attunements
        .keys()
        .find(|k| k.eq_ignore_ascii_case(needle))
        .cloned()
}

fn next_downtime_id(entries: &[DowntimeEntry]) -> String {
    let max = entries
        .iter()
        .filter_map(|e| e.id.strip_prefix("DT-").and_then(|n| n.parse::<u32>().ok()))
        .max()
        .unwrap_or(0);
    format!("DT-{:03}", max + 1)
}

pub fn format_supplies(ledger: &SuppliesLedger) -> String {
    let s = &ledger.party_supplies;
    let mut lines = vec![
        "队伍补给与同调台账：".to_string(),
        format!("- 口粮（rations）：{}", s.rations),
        format!("- 饮水（water_days）：{} 天", s.water_days),
    ];
    if s.ammunition.is_empty() {
        lines.push("- 弹药（ammunition）：（无）".to_string());
    } else {
        let items = s
            .ammunition
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("- 弹药（ammunition）：{items}"));
    }
    if s.consumables.is_empty() {
        lines.push("- 消耗品（consumables）：（无）".to_string());
    } else {
        let items = s
            .consumables
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("- 消耗品（consumables）：{items}"));
    }
    if ledger.attunements.is_empty() {
        lines.push("- 魔法物品同调（attunements）：（无）".to_string());
    } else {
        lines.push("- 魔法物品同调（attunements）：".to_string());
        for (ch, items) in &ledger.attunements {
            let names = items
                .iter()
                .map(|i| match &i.notes {
                    Some(n) if !n.is_empty() => format!("{} ({n})", i.name),
                    _ => i.name.clone(),
                })
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!(
                "  - {ch} ({}/{MAX_ATTUNEMENT_SLOTS}): {names}",
                items.len()
            ));
        }
    }
    lines.join("\n")
}

pub fn format_downtime(entries: &[DowntimeEntry]) -> String {
    if entries.is_empty() {
        return "休整/制作台账：（暂无记录）".to_string();
    }
    let mut lines = vec![format!("休整/制作台账（共 {} 项）：", entries.len())];
    for e in entries {
        let gold = if e.gold_spent > 0 {
            format!("，花费 {} gp", e.gold_spent)
        } else {
            String::new()
        };
        lines.push(format!(
            "- {} | {} | {} → {} | {}/{} 天{} | [{}]",
            e.id,
            e.character,
            e.activity,
            e.target,
            e.days_spent,
            e.days_required,
            gold,
            e.status.zh()
        ));
    }
    lines.join("\n")
}

pub fn run_supplies(save: &Path, cmd: SuppliesCmd) -> Result<String> {
    match cmd {
        SuppliesCmd::Show { json } => {
            let ledger = load(save)?;
            if json {
                Ok(serde_json::to_string_pretty(&ledger)?)
            } else {
                Ok(format_supplies(&ledger))
            }
        }
        SuppliesCmd::Set {
            rations,
            water,
            ammo,
            consumable,
            json,
        } => {
            if rations.is_none() && water.is_none() && ammo.is_empty() && consumable.is_empty() {
                bail!("请至少指定一项要设置的补给（--rations / --water / --ammo / --consumable）");
            }
            let ammo_pairs: Vec<(String, u32)> = ammo
                .iter()
                .map(|s| parse_kv(s, "ammo"))
                .collect::<Result<_>>()?;
            let cons_pairs: Vec<(String, u32)> = consumable
                .iter()
                .map(|s| parse_kv(s, "consumable"))
                .collect::<Result<_>>()?;

            let mut ledger = load(save)?;
            let mut changes = Vec::new();
            if let Some(n) = rations {
                ledger.party_supplies.rations = n;
                changes.push(format!("口粮={n}"));
            }
            if let Some(n) = water {
                ledger.party_supplies.water_days = n;
                changes.push(format!("饮水={n}天"));
            }
            for (k, n) in ammo_pairs {
                ledger.party_supplies.ammunition.insert(k.clone(), n);
                changes.push(format!("弹药:{k}={n}"));
            }
            for (k, n) in cons_pairs {
                ledger.party_supplies.consumables.insert(k.clone(), n);
                changes.push(format!("消耗品:{k}={n}"));
            }
            store(save, &ledger)?;
            log_line(save, &format!("补给设置：{}", changes.join("，")))?;
            if json {
                Ok(serde_json::to_string_pretty(&ledger)?)
            } else {
                Ok(format!(
                    "已更新补给（{}）。\n{}",
                    changes.join("，"),
                    format_supplies(&ledger)
                ))
            }
        }
        SuppliesCmd::Use {
            rations,
            water,
            ammo,
            consumable,
            json,
        } => {
            if rations.is_none() && water.is_none() && ammo.is_empty() && consumable.is_empty() {
                bail!("请至少指定一项要消耗的补给（--rations / --water / --ammo / --consumable）");
            }
            let ammo_pairs: Vec<(String, u32)> = ammo
                .iter()
                .map(|s| parse_kv(s, "ammo"))
                .collect::<Result<_>>()?;
            let cons_pairs: Vec<(String, u32)> = consumable
                .iter()
                .map(|s| parse_kv(s, "consumable"))
                .collect::<Result<_>>()?;

            let mut ledger = load(save)?;

            // Validate all requested deductions before mutating anything.
            if let Some(n) = rations {
                if ledger.party_supplies.rations < n {
                    bail!(
                        "口粮不足：需要 {n}，当前仅有 {}",
                        ledger.party_supplies.rations
                    );
                }
            }
            if let Some(n) = water {
                if ledger.party_supplies.water_days < n {
                    bail!(
                        "饮水不足：需要 {n} 天，当前仅有 {} 天",
                        ledger.party_supplies.water_days
                    );
                }
            }
            // Aggregate repeated keys for validation.
            let mut ammo_need: BTreeMap<String, u32> = BTreeMap::new();
            for (k, n) in &ammo_pairs {
                let entry = ammo_need.entry(k.clone()).or_insert(0);
                *entry = entry.saturating_add(*n);
            }
            for (k, need) in &ammo_need {
                let have = ledger
                    .party_supplies
                    .ammunition
                    .get(k)
                    .copied()
                    .unwrap_or(0);
                if have < *need {
                    bail!("弹药 `{k}` 不足：需要 {need}，当前仅有 {have}");
                }
            }
            let mut cons_need: BTreeMap<String, u32> = BTreeMap::new();
            for (k, n) in &cons_pairs {
                let entry = cons_need.entry(k.clone()).or_insert(0);
                *entry = entry.saturating_add(*n);
            }
            for (k, need) in &cons_need {
                let have = ledger
                    .party_supplies
                    .consumables
                    .get(k)
                    .copied()
                    .unwrap_or(0);
                if have < *need {
                    bail!("消耗品 `{k}` 不足：需要 {need}，当前仅有 {have}");
                }
            }

            // Apply deductions.
            let mut changes = Vec::new();
            if let Some(n) = rations {
                ledger.party_supplies.rations -= n;
                changes.push(format!("口粮 -{n}（余 {}）", ledger.party_supplies.rations));
            }
            if let Some(n) = water {
                ledger.party_supplies.water_days -= n;
                changes.push(format!(
                    "饮水 -{n} 天（余 {} 天）",
                    ledger.party_supplies.water_days
                ));
            }
            for (k, need) in ammo_need {
                let rem = ledger
                    .party_supplies
                    .ammunition
                    .get(&k)
                    .copied()
                    .unwrap_or(0)
                    - need;
                ledger.party_supplies.ammunition.insert(k.clone(), rem);
                changes.push(format!("弹药:{k} -{need}（余 {rem}）"));
            }
            for (k, need) in cons_need {
                let rem = ledger
                    .party_supplies
                    .consumables
                    .get(&k)
                    .copied()
                    .unwrap_or(0)
                    - need;
                ledger.party_supplies.consumables.insert(k.clone(), rem);
                changes.push(format!("消耗品:{k} -{need}（余 {rem}）"));
            }
            store(save, &ledger)?;
            log_line(save, &format!("补给消耗：{}", changes.join("，")))?;
            if json {
                Ok(serde_json::to_string_pretty(&ledger)?)
            } else {
                Ok(format!(
                    "已消耗补给（{}）。\n{}",
                    changes.join("，"),
                    format_supplies(&ledger)
                ))
            }
        }
        SuppliesCmd::Attune {
            character,
            item,
            notes,
            json,
        } => {
            let ch = character.trim();
            let item_name = item.trim();
            if ch.is_empty() {
                bail!("角色名不能为空");
            }
            if item_name.is_empty() {
                bail!("魔法物品名称不能为空");
            }
            let mut ledger = load(save)?;
            let key =
                find_attunement_key(&ledger.attunements, ch).unwrap_or_else(|| ch.to_string());
            let slots = ledger.attunements.entry(key.clone()).or_default();
            if slots
                .iter()
                .any(|existing| existing.name.eq_ignore_ascii_case(item_name))
            {
                bail!("{key} 已经同调了 `{item_name}`，无需重复同调");
            }
            if slots.len() >= MAX_ATTUNEMENT_SLOTS {
                let current = slots
                    .iter()
                    .map(|i| i.name.as_str())
                    .collect::<Vec<_>>()
                    .join("、");
                bail!(
                    "{key} 的魔法物品同调槽位已满（{MAX_ATTUNEMENT_SLOTS}/{MAX_ATTUNEMENT_SLOTS}：{current}）。\
                     D&D 5e 规则每人最多同时同调 {MAX_ATTUNEMENT_SLOTS} 件物品；请先执行 `talkdnd supplies unattune {key} <物品名>` 解除一件后再同调 `{item_name}`。"
                );
            }
            let clean_notes = notes
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty());
            let entry = AttunedItem {
                name: item_name.to_string(),
                notes: clean_notes,
                attuned_at: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
            };
            slots.push(entry);
            let count = slots.len();
            store(save, &ledger)?;
            log_line(
                save,
                &format!("同调：{key} 同调了 `{item_name}`（{count}/{MAX_ATTUNEMENT_SLOTS}）"),
            )?;
            if json {
                Ok(serde_json::to_string_pretty(&ledger)?)
            } else {
                Ok(format!(
                    "{key} 已同调 `{item_name}`（当前 {count}/{MAX_ATTUNEMENT_SLOTS} 槽位）。"
                ))
            }
        }
        SuppliesCmd::Unattune {
            character,
            item,
            json,
        } => {
            let ch = character.trim();
            let item_name = item.trim();
            if ch.is_empty() || item_name.is_empty() {
                bail!("角色名与物品名称均不能为空");
            }
            let mut ledger = load(save)?;
            let Some(key) = find_attunement_key(&ledger.attunements, ch) else {
                bail!("{ch} 当前没有任何已同调的魔法物品");
            };
            let slots = ledger.attunements.get_mut(&key).expect("key exists");
            let Some(pos) = slots
                .iter()
                .position(|i| i.name.eq_ignore_ascii_case(item_name))
            else {
                bail!("{key} 未同调 `{item_name}`");
            };
            let removed = slots.remove(pos);
            let remaining = slots.len();
            if slots.is_empty() {
                ledger.attunements.remove(&key);
            }
            store(save, &ledger)?;
            log_line(
                save,
                &format!(
                    "解除同调：{key} 解除了 `{}`（剩余 {remaining}/{MAX_ATTUNEMENT_SLOTS}）",
                    removed.name
                ),
            )?;
            if json {
                Ok(serde_json::to_string_pretty(&ledger)?)
            } else {
                Ok(format!(
                    "{key} 已解除 `{}` 的同调（当前 {remaining}/{MAX_ATTUNEMENT_SLOTS} 槽位）。",
                    removed.name
                ))
            }
        }
    }
}

pub fn run_downtime(save: &Path, cmd: DowntimeCmd) -> Result<String> {
    match cmd {
        DowntimeCmd::List { json } => {
            let ledger = load(save)?;
            if json {
                Ok(serde_json::to_string_pretty(&ledger.downtime)?)
            } else {
                Ok(format_downtime(&ledger.downtime))
            }
        }
        DowntimeCmd::Log {
            character,
            activity,
            target,
            days,
            required,
            gold,
            json,
        } => {
            let ch = character.trim();
            let act = activity.trim();
            let tgt = target.trim();
            if ch.is_empty() || act.is_empty() || tgt.is_empty() {
                bail!("character、activity、target 均不能为空");
            }
            if days == 0 && gold == 0 {
                bail!("--days 或 --gold 至少需有一项大于 0");
            }
            if let Some(req) = required {
                if req == 0 {
                    bail!("--required 必须大于 0");
                }
            }

            let mut ledger = load(save)?;
            let entry_idx = ledger.downtime.iter().position(|e| {
                e.status == DowntimeStatus::InProgress
                    && e.character.eq_ignore_ascii_case(ch)
                    && e.activity.eq_ignore_ascii_case(act)
                    && e.target.eq_ignore_ascii_case(tgt)
            });

            let (entry, created) = if let Some(idx) = entry_idx {
                let e = &mut ledger.downtime[idx];
                e.days_spent = e.days_spent.saturating_add(days);
                if let Some(req) = required {
                    e.days_required = req;
                }
                e.gold_spent = e.gold_spent.saturating_add(gold);
                if e.days_spent >= e.days_required {
                    e.status = DowntimeStatus::Completed;
                }
                (e.clone(), false)
            } else {
                let days_required = required.unwrap_or(days.max(1));
                let status = if days >= days_required {
                    DowntimeStatus::Completed
                } else {
                    DowntimeStatus::InProgress
                };
                let e = DowntimeEntry {
                    id: next_downtime_id(&ledger.downtime),
                    character: ch.to_string(),
                    activity: act.to_string(),
                    target: tgt.to_string(),
                    days_spent: days,
                    days_required,
                    gold_spent: gold,
                    status,
                };
                ledger.downtime.push(e.clone());
                (e, true)
            };

            store(save, &ledger)?;
            let verb = if created { "新增" } else { "推进" };
            log_line(
                save,
                &format!(
                    "休整{verb} {}：{} {}「{}」进度 {}/{} 天（花费 {} gp，{}）",
                    entry.id,
                    entry.character,
                    entry.activity,
                    entry.target,
                    entry.days_spent,
                    entry.days_required,
                    entry.gold_spent,
                    entry.status.zh()
                ),
            )?;
            if json {
                Ok(serde_json::to_string_pretty(&entry)?)
            } else {
                Ok(format!(
                    "已{verb}休整项目 {}：{} | {} → {} | {}/{} 天（累计 {} gp）[{}]",
                    entry.id,
                    entry.character,
                    entry.activity,
                    entry.target,
                    entry.days_spent,
                    entry.days_required,
                    entry.gold_spent,
                    entry.status.zh()
                ))
            }
        }
    }
}

/// Optional long-rest linkage: when `supplies.yaml` exists and the user passes
/// `--consume-supplies`, deduct 1 ration + 1 water_day per resting party member
/// (or return a warning string if stock is insufficient, without failing rest).
pub fn consume_for_long_rest(save: &Path, party_count: u32) -> Result<Option<String>> {
    if party_count == 0 || !path(save).is_file() {
        return Ok(None);
    }
    let mut ledger = load(save)?;
    if ledger.party_supplies.rations < party_count || ledger.party_supplies.water_days < party_count
    {
        return Ok(Some(format!(
            "警告：补给不足（长休需消耗口粮 {party_count} / 饮水 {party_count} 天，当前口粮 {} / 饮水 {} 天），未自动扣减",
            ledger.party_supplies.rations, ledger.party_supplies.water_days
        )));
    }
    ledger.party_supplies.rations -= party_count;
    ledger.party_supplies.water_days -= party_count;
    store(save, &ledger)?;
    log_line(
        save,
        &format!(
            "长休补给消耗：口粮 -{party_count}（余 {}），饮水 -{party_count} 天（余 {} 天）",
            ledger.party_supplies.rations, ledger.party_supplies.water_days
        ),
    )?;
    Ok(Some(format!(
        "补给消耗：口粮 -{party_count}（余 {}），饮水 -{party_count} 天（余 {} 天）",
        ledger.party_supplies.rations, ledger.party_supplies.water_days
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_save(tag: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("talkdnd-supplies-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn set_and_use_supplies_and_reject_insufficient_stock() {
        let dir = temp_save("set-use");
        // Show on missing file stays read-only and does not create supplies.yaml.
        let shown = run_supplies(&dir, SuppliesCmd::Show { json: false }).unwrap();
        assert!(shown.contains("口粮（rations）：0"));
        assert!(!path(&dir).exists());

        run_supplies(
            &dir,
            SuppliesCmd::Set {
                rations: Some(10),
                water: Some(8),
                ammo: vec!["arrows=20".into(), "bolts=12".into()],
                consumable: vec!["healing_potion=2".into(), "torches=6".into()],
                json: false,
            },
        )
        .unwrap();

        let ledger = load(&dir).unwrap();
        assert_eq!(ledger.party_supplies.rations, 10);
        assert_eq!(ledger.party_supplies.water_days, 8);
        assert_eq!(ledger.party_supplies.ammunition["arrows"], 20);
        assert_eq!(ledger.party_supplies.ammunition["bolts"], 12);
        assert_eq!(ledger.party_supplies.consumables["healing_potion"], 2);
        assert_eq!(ledger.party_supplies.consumables["torches"], 6);

        run_supplies(
            &dir,
            SuppliesCmd::Use {
                rations: Some(3),
                water: Some(2),
                ammo: vec!["arrows=5".into()],
                consumable: vec!["healing_potion=1".into()],
                json: false,
            },
        )
        .unwrap();

        let after = load(&dir).unwrap();
        assert_eq!(after.party_supplies.rations, 7);
        assert_eq!(after.party_supplies.water_days, 6);
        assert_eq!(after.party_supplies.ammunition["arrows"], 15);
        assert_eq!(after.party_supplies.consumables["healing_potion"], 1);

        // Insufficient stock errors cleanly and leaves ledger unchanged (no partial mutation).
        let err = run_supplies(
            &dir,
            SuppliesCmd::Use {
                rations: Some(2),
                water: None,
                ammo: vec!["arrows=99".into()],
                consumable: vec![],
                json: false,
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("不足"), "{err}");

        let unchanged = load(&dir).unwrap();
        assert_eq!(unchanged.party_supplies.rations, 7);
        assert_eq!(unchanged.party_supplies.ammunition["arrows"], 15);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn attunement_enforces_three_slot_limit_and_unattune_frees_slot() {
        let dir = temp_save("attune");

        for (item, note) in [
            ("Cloak of Protection", Some("AC +1, saves +1")),
            ("Bag of Holding", None),
            ("Ring of Spell Storing", Some("3/5 levels")),
        ] {
            run_supplies(
                &dir,
                SuppliesCmd::Attune {
                    character: "Aria".into(),
                    item: item.into(),
                    notes: note.map(str::to_string),
                    json: false,
                },
            )
            .unwrap();
        }

        let ledger = load(&dir).unwrap();
        assert_eq!(ledger.attunements["Aria"].len(), 3);

        // 4th item must be rejected cleanly (even with different case on character name).
        let err = run_supplies(
            &dir,
            SuppliesCmd::Attune {
                character: "aria".into(),
                item: "Amulet of Health".into(),
                notes: None,
                json: false,
            },
        )
        .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("3/3") && msg.contains("unattune"), "{msg}");

        // Unattuning frees a slot, allowing the 4th item to attune.
        run_supplies(
            &dir,
            SuppliesCmd::Unattune {
                character: "aria".into(),
                item: "bag of holding".into(),
                json: false,
            },
        )
        .unwrap();
        assert_eq!(load(&dir).unwrap().attunements["Aria"].len(), 2);

        run_supplies(
            &dir,
            SuppliesCmd::Attune {
                character: "Aria".into(),
                item: "Amulet of Health".into(),
                notes: Some("CON 19".into()),
                json: false,
            },
        )
        .unwrap();
        let final_slots = &load(&dir).unwrap().attunements["Aria"];
        assert_eq!(final_slots.len(), 3);
        assert!(final_slots.iter().any(|i| i.name == "Amulet of Health"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn downtime_logging_and_completion_threshold() {
        let dir = temp_save("downtime");

        // Start a 5-day crafting project with 2 days spent.
        run_downtime(
            &dir,
            DowntimeCmd::Log {
                character: "Aria".into(),
                activity: "crafting".into(),
                target: "Potion of Healing".into(),
                days: 2,
                required: Some(5),
                gold: 10,
                json: false,
            },
        )
        .unwrap();
        let ledger = load(&dir).unwrap();
        assert_eq!(ledger.downtime.len(), 1);
        assert_eq!(ledger.downtime[0].id, "DT-001");
        assert_eq!(ledger.downtime[0].days_spent, 2);
        assert_eq!(ledger.downtime[0].days_required, 5);
        assert_eq!(ledger.downtime[0].gold_spent, 10);
        assert_eq!(ledger.downtime[0].status, DowntimeStatus::InProgress);

        // Advance by 3 more days -> 5 >= 5 -> auto-completed.
        run_downtime(
            &dir,
            DowntimeCmd::Log {
                character: "aria".into(),
                activity: "CRAFTING".into(),
                target: "potion of healing".into(),
                days: 3,
                required: None,
                gold: 15,
                json: false,
            },
        )
        .unwrap();
        let ledger = load(&dir).unwrap();
        assert_eq!(ledger.downtime.len(), 1);
        assert_eq!(ledger.downtime[0].days_spent, 5);
        assert_eq!(ledger.downtime[0].gold_spent, 25);
        assert_eq!(ledger.downtime[0].status, DowntimeStatus::Completed);

        // Listing as JSON returns the serialized array.
        let json_out = run_downtime(&dir, DowntimeCmd::List { json: true }).unwrap();
        let parsed: Vec<DowntimeEntry> = serde_json::from_str(&json_out).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].status, DowntimeStatus::Completed);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn long_rest_supply_consumption_deducts_or_warns() {
        let dir = temp_save("long-rest");
        // Missing supplies.yaml -> no-op.
        assert_eq!(consume_for_long_rest(&dir, 2).unwrap(), None);

        run_supplies(
            &dir,
            SuppliesCmd::Set {
                rations: Some(3),
                water: Some(3),
                ammo: vec![],
                consumable: vec![],
                json: false,
            },
        )
        .unwrap();

        // Party of 2 consumes 2 rations + 2 water_days.
        let msg = consume_for_long_rest(&dir, 2).unwrap().unwrap();
        assert!(msg.contains("口粮 -2") && msg.contains("饮水 -2"), "{msg}");
        let ledger = load(&dir).unwrap();
        assert_eq!(ledger.party_supplies.rations, 1);
        assert_eq!(ledger.party_supplies.water_days, 1);

        // Next long rest for party of 2 warns without going negative.
        let warn = consume_for_long_rest(&dir, 2).unwrap().unwrap();
        assert!(warn.contains("警告：补给不足"), "{warn}");
        let ledger = load(&dir).unwrap();
        assert_eq!(ledger.party_supplies.rations, 1);
        assert_eq!(ledger.party_supplies.water_days, 1);

        let _ = fs::remove_dir_all(&dir);
    }
}
