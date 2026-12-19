//! 2024 DMG Bastion management (`Saves/<slot>/bastion.yaml`, Phase L3.1).
//!
//! - Sidecar file `Saves/<slot>/bastion.yaml` (version 1), covered by
//!   `integrity.yaml` and `checkpoint snapshot/restore`.
//! - Uninitialized saves stay read-only (`show` / `facility list` never write).
//! - 2014 (`5e-*`) saves refuse by default unless `house-rules.md` explicitly
//!   authorizes Bastions or the caller passes `--allow-house-rule`.
//! - Owner must be level 5+; special facility slot caps follow 2024 DMG
//!   (L5: 2, L9: 4, L13: 5, L17: 6). Basic facilities do not consume special slots.
//! - `bastion turn` links to `world-time.yaml` 7-day cadence and rolls d100
//!   Bastion Events via `combat_sim::dice::DiceRng` (logged to `rolls.log`).

use anyhow::{anyhow, bail, Context, Result};
use clap::{Subcommand, ValueEnum};
use combat_sim::campaign_time::WorldTime;
use combat_sim::dice::DiceRng;
use combat_sim::fsutil::atomic_write;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub const FILE: &str = "bastion.yaml";
pub const VERSION: u32 = 1;
pub const BASTION_CADENCE_DAYS: f64 = 7.0;

fn default_version() -> u32 {
    VERSION
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FacilitySize {
    Cramped,
    Roomy,
    Vast,
}

impl FacilitySize {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cramped => "cramped",
            Self::Roomy => "roomy",
            Self::Vast => "vast",
        }
    }

    pub fn zh(self) -> &'static str {
        match self {
            Self::Cramped => "紧凑",
            Self::Roomy => "宽敞",
            Self::Vast => "宏伟",
        }
    }
}

impl fmt::Display for FacilitySize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BastionOrder {
    Craft,
    Empower,
    Harvest,
    Maintain,
    Recruit,
    Research,
    Trade,
}

impl BastionOrder {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Craft => "craft",
            Self::Empower => "empower",
            Self::Harvest => "harvest",
            Self::Maintain => "maintain",
            Self::Recruit => "recruit",
            Self::Research => "research",
            Self::Trade => "trade",
        }
    }

    pub fn zh(self) -> &'static str {
        match self {
            Self::Craft => "制造（Craft）",
            Self::Empower => "赋能（Empower）",
            Self::Harvest => "收获（Harvest）",
            Self::Maintain => "维护（Maintain）",
            Self::Recruit => "招募（Recruit）",
            Self::Research => "研究（Research）",
            Self::Trade => "贸易（Trade）",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BasicFacility {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub size: FacilitySize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecialFacility {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub min_level: i32,
    pub size: FacilitySize,
    pub hirelings: u32,
    #[serde(default)]
    pub defenders: u32,
    pub order: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BastionTurnRecord {
    pub turn: u32,
    pub order: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world_day: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_roll: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_name: Option<String>,
    pub logged_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BastionLedger {
    #[serde(default = "default_version")]
    pub version: u32,
    pub name: String,
    pub owner: String,
    pub owner_level: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_turn_day: Option<f64>,
    #[serde(default)]
    pub turn_count: u32,
    #[serde(default)]
    pub defenders: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub basic_facilities: Vec<BasicFacility>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub special_facilities: Vec<SpecialFacility>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<BastionTurnRecord>,
}

/// 2024 DMG special facility slot ceiling by character level.
pub fn special_facility_limit(level: i32) -> usize {
    match level {
        ..=4 => 0,
        5..=8 => 2,
        9..=12 => 4,
        13..=16 => 5,
        _ => 6,
    }
}

struct SpecialFacilitySpec {
    kind: &'static str,
    label: &'static str,
    min_level: i32,
    default_size: FacilitySize,
    hirelings: u32,
    defenders: u32,
    order: &'static str,
}

const SPECIAL_CATALOG: &[SpecialFacilitySpec] = &[
    SpecialFacilitySpec {
        kind: "arcane-study",
        label: "Arcane Study",
        min_level: 5,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "craft",
    },
    SpecialFacilitySpec {
        kind: "armory",
        label: "Armory",
        min_level: 5,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "trade",
    },
    SpecialFacilitySpec {
        kind: "barrack",
        label: "Barrack",
        min_level: 5,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 4,
        order: "recruit",
    },
    SpecialFacilitySpec {
        kind: "garden",
        label: "Garden",
        min_level: 5,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "harvest",
    },
    SpecialFacilitySpec {
        kind: "library",
        label: "Library",
        min_level: 5,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "research",
    },
    SpecialFacilitySpec {
        kind: "sanctuary",
        label: "Sanctuary",
        min_level: 5,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "craft",
    },
    SpecialFacilitySpec {
        kind: "smithy",
        label: "Smithy",
        min_level: 5,
        default_size: FacilitySize::Roomy,
        hirelings: 2,
        defenders: 0,
        order: "craft",
    },
    SpecialFacilitySpec {
        kind: "storehouse",
        label: "Storehouse",
        min_level: 5,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "trade",
    },
    SpecialFacilitySpec {
        kind: "workshop",
        label: "Workshop",
        min_level: 5,
        default_size: FacilitySize::Roomy,
        hirelings: 3,
        defenders: 0,
        order: "craft",
    },
    SpecialFacilitySpec {
        kind: "gaming-hall",
        label: "Gaming Hall",
        min_level: 9,
        default_size: FacilitySize::Vast,
        hirelings: 4,
        defenders: 0,
        order: "trade",
    },
    SpecialFacilitySpec {
        kind: "greenhouse",
        label: "Greenhouse",
        min_level: 9,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "harvest",
    },
    SpecialFacilitySpec {
        kind: "laboratory",
        label: "Laboratory",
        min_level: 9,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "craft",
    },
    SpecialFacilitySpec {
        kind: "sacristy",
        label: "Sacristy",
        min_level: 9,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "craft",
    },
    SpecialFacilitySpec {
        kind: "scriptorium",
        label: "Scriptorium",
        min_level: 9,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "craft",
    },
    SpecialFacilitySpec {
        kind: "stable",
        label: "Stable",
        min_level: 9,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "trade",
    },
    SpecialFacilitySpec {
        kind: "teleportation-circle",
        label: "Teleportation Circle",
        min_level: 9,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "recruit",
    },
    SpecialFacilitySpec {
        kind: "theater",
        label: "Theater",
        min_level: 9,
        default_size: FacilitySize::Vast,
        hirelings: 4,
        defenders: 0,
        order: "empower",
    },
    SpecialFacilitySpec {
        kind: "training-area",
        label: "Training Area",
        min_level: 9,
        default_size: FacilitySize::Vast,
        hirelings: 4,
        defenders: 0,
        order: "empower",
    },
    SpecialFacilitySpec {
        kind: "trophy-room",
        label: "Trophy Room",
        min_level: 9,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "research",
    },
    SpecialFacilitySpec {
        kind: "archive",
        label: "Archive",
        min_level: 13,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "research",
    },
    SpecialFacilitySpec {
        kind: "meditation-chamber",
        label: "Meditation Chamber",
        min_level: 13,
        default_size: FacilitySize::Cramped,
        hirelings: 1,
        defenders: 0,
        order: "empower",
    },
    SpecialFacilitySpec {
        kind: "menagerie",
        label: "Menagerie",
        min_level: 13,
        default_size: FacilitySize::Vast,
        hirelings: 2,
        defenders: 0,
        order: "recruit",
    },
    SpecialFacilitySpec {
        kind: "observatory",
        label: "Observatory",
        min_level: 13,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "empower",
    },
    SpecialFacilitySpec {
        kind: "pub",
        label: "Pub",
        min_level: 13,
        default_size: FacilitySize::Roomy,
        hirelings: 1,
        defenders: 0,
        order: "research",
    },
    SpecialFacilitySpec {
        kind: "reliquary",
        label: "Reliquary",
        min_level: 13,
        default_size: FacilitySize::Cramped,
        hirelings: 1,
        defenders: 0,
        order: "harvest",
    },
    SpecialFacilitySpec {
        kind: "demiplane",
        label: "Demiplane",
        min_level: 17,
        default_size: FacilitySize::Vast,
        hirelings: 1,
        defenders: 0,
        order: "empower",
    },
    SpecialFacilitySpec {
        kind: "guildhall",
        label: "Guildhall",
        min_level: 17,
        default_size: FacilitySize::Vast,
        hirelings: 1,
        defenders: 0,
        order: "recruit",
    },
    SpecialFacilitySpec {
        kind: "sanctum",
        label: "Sanctum",
        min_level: 17,
        default_size: FacilitySize::Roomy,
        hirelings: 4,
        defenders: 0,
        order: "empower",
    },
    SpecialFacilitySpec {
        kind: "war-room",
        label: "War Room",
        min_level: 17,
        default_size: FacilitySize::Vast,
        hirelings: 2,
        defenders: 0,
        order: "recruit",
    },
];

fn lookup_special(kind: &str) -> Option<&'static SpecialFacilitySpec> {
    let needle = crate::chargen::slug(kind);
    SPECIAL_CATALOG
        .iter()
        .find(|s| s.kind == needle || s.label.eq_ignore_ascii_case(kind.trim()))
}

/// 2024 DMG Bastion Event table (d100).
pub fn bastion_event_for_roll(roll: u32) -> &'static str {
    match roll {
        1..=50 => "All Is Well（风平浪静）",
        51..=55 => "Attack（遭遇袭击，需检定守卫损失）",
        56..=58 => "Criminal Hireling（雇工涉案，可支付保释或辞退）",
        59..=63 => "Extraordinary Opportunity（特别商机/委托）",
        64..=72 => "Friendly Visitors（友好访客带来营收或情报）",
        73..=76 => "Guest（重要宾客暂住）",
        77..=79 => "Lost Hirelings（雇工失踪，设施暂停一回合）",
        80..=83 => "Magical Discovery（意外魔法发现）",
        84..=91 => "Refugees（难民求庇，带来临时人手或开销）",
        92..=98 => "Request for Aid（外部求援，可派遣守卫）",
        _ => "Treasure（意外之财/遗物）",
    }
}

#[derive(Subcommand, Clone)]
pub enum Cmd {
    /// Show Bastion status, facility slots, hirelings, and recent turns (read-only)
    Show {
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Initialize a Bastion for a level 5+ character (`Saves/<slot>/bastion.yaml`)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Init {
        /// Bastion display name
        #[arg(long)]
        name: String,
        /// Owner character name or id (must be level 5+)
        #[arg(long)]
        owner: String,
        /// Allow initializing a 2024 Bastion in a 2014 (`5e-*`) save as a house rule
        #[arg(long)]
        allow_house_rule: bool,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Manage Bastion facilities (add, upgrade, list)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；`facility list` 只读仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Facility {
        #[command(subcommand)]
        cmd: FacilityCmd,
    },
    /// Execute one Bastion turn (7-day cadence with world-time.yaml; Maintain rolls d100 event)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Turn {
        /// Bastion order (defaults to Maintain)
        #[arg(long, value_enum, default_value_t = BastionOrder::Maintain)]
        order: BastionOrder,
        /// Force rolling a d100 Bastion Event (always rolled for Maintain)
        #[arg(long)]
        event_roll: bool,
        /// Bypass the 7-day world-time cadence check (DM override)
        #[arg(long)]
        force: bool,
        /// Allow Bastion turn in a 2014 (`5e-*`) save as a house rule
        #[arg(long)]
        allow_house_rule: bool,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand, Clone)]
pub enum FacilityCmd {
    /// List basic and special facilities (read-only)
    List {
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Add a basic or special facility to the Bastion
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Add {
        /// Facility kind (e.g. armory, sanctuary, arcane-study, pub, garden, or basic kind like bedroom)
        kind: String,
        /// Custom facility display name
        #[arg(long)]
        name: Option<String>,
        /// Add as a basic facility (does not consume a special facility slot)
        #[arg(long)]
        basic: bool,
        /// Override facility space size (cramped|roomy|vast)
        #[arg(long, value_enum)]
        size: Option<FacilitySize>,
        /// Override hireling count (special facilities only)
        #[arg(long)]
        hirelings: Option<u32>,
        /// Override defender count (special facilities only)
        #[arg(long)]
        defenders: Option<u32>,
        /// Allow in a 2014 (`5e-*`) save as a house rule
        #[arg(long)]
        allow_house_rule: bool,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Upgrade an existing facility's size, hirelings, or defenders
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Upgrade {
        /// Facility id (e.g. SF-001, BF-001) or name/kind
        target: String,
        /// New facility space size (cramped|roomy|vast)
        #[arg(long, value_enum)]
        size: Option<FacilitySize>,
        /// New hireling count (special facilities only)
        #[arg(long)]
        hirelings: Option<u32>,
        /// New defender count (special facilities only)
        #[arg(long)]
        defenders: Option<u32>,
        /// Allow in a 2014 (`5e-*`) save as a house rule
        #[arg(long)]
        allow_house_rule: bool,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
}

pub fn path(save: &Path) -> PathBuf {
    save.join(FILE)
}

pub fn load(save: &Path) -> Result<Option<BastionLedger>> {
    let p = path(save);
    if !p.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
    let data: BastionLedger =
        serde_norway::from_str(&text).with_context(|| format!("parse {}", p.display()))?;
    if data.version > VERSION {
        bail!(
            "{} 版本 {} 高于当前 talkdnd 支持的 v{}；请升级 talkdnd",
            p.display(),
            data.version,
            VERSION
        );
    }
    Ok(Some(data))
}

pub fn store(save: &Path, data: &BastionLedger) -> Result<()> {
    let mut out = data.clone();
    out.version = VERSION;
    let header = "# TalkDND 2024 Bastion ledger (`Saves/<slot>/bastion.yaml`).\n# Edit via `talkdnd bastion`; hand edits are flagged by `talkdnd check`.\n";
    let text = format!("{header}{}", serde_norway::to_string(&out)?);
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

fn house_rules_authorizes_bastion(save: &Path) -> bool {
    let Ok(text) = fs::read_to_string(save.join("house-rules.md")) else {
        return false;
    };
    text.lines().any(|line| {
        let line = line.trim();
        let directive = line.strip_prefix("- ").unwrap_or(line).trim();
        directive.eq_ignore_ascii_case("bastion: enabled") || directive == "堡垒：启用"
    })
}

fn check_edition_gate(save: &Path, allow_house_rule: bool) -> Result<()> {
    let edition = crate::save::edition(save)?;
    if edition == "2014" && !allow_house_rule && !house_rules_authorizes_bastion(save) {
        bail!(
            "当前存档为 2014 规则集（5e），堡垒（Bastion）属于 2024 DMG 规则；\
             如需作为房规启用，请在 `house-rules.md` 单独写一行 `bastion: enabled`（或 `堡垒：启用`），或传入 `--allow-house-rule`（未写入任何文件）"
        );
    }
    Ok(())
}

fn resolve_owner_level(save: &Path, owner_query: &str) -> Result<(String, i32)> {
    let sheets = crate::check::sheets(save);
    if sheets.is_empty() {
        bail!("当前存档没有角色卡，无法校验堡垒所有者等级（未写入任何文件）");
    }
    let sheet = crate::check::find(&sheets, owner_query)
        .map_err(|e| anyhow!("找不到堡垒所有者 `{owner_query}`：{e}"))?;
    let level = sheet
        .block
        .get("level")
        .and_then(|v| v.as_i64())
        .unwrap_or(1) as i32;
    Ok((sheet.id.clone(), level))
}

fn refresh_owner_level(save: &Path, ledger: &mut BastionLedger) {
    if let Ok((_, level)) = resolve_owner_level(save, &ledger.owner) {
        ledger.owner_level = level;
    }
}

fn next_id(prefix: &str, existing: impl Iterator<Item = String>) -> String {
    let max = existing
        .filter_map(|id| id.strip_prefix(prefix).and_then(|n| n.parse::<u32>().ok()))
        .max()
        .unwrap_or(0);
    format!("{prefix}{:03}", max + 1)
}

pub fn format_bastion(ledger: &BastionLedger) -> String {
    let limit = special_facility_limit(ledger.owner_level);
    let total_hirelings: u32 = ledger.special_facilities.iter().map(|f| f.hirelings).sum();
    let total_defenders: u32 = ledger.defenders
        + ledger
            .special_facilities
            .iter()
            .map(|f| f.defenders)
            .sum::<u32>();
    let mut lines = vec![
        format!(
            "堡垒：{}（所有者：{}，Lv {}）",
            ledger.name, ledger.owner, ledger.owner_level
        ),
        format!(
            "- 特殊设施槽位：{}/{} | 基础设施：{} | 雇工：{} | 守卫：{}",
            ledger.special_facilities.len(),
            limit,
            ledger.basic_facilities.len(),
            total_hirelings,
            total_defenders
        ),
        format!(
            "- 已执行堡垒回合：{}{}",
            ledger.turn_count,
            ledger
                .last_turn_day
                .map(|d| format!("（上次世界日：第 {d:.1} 天）"))
                .unwrap_or_default()
        ),
    ];
    if !ledger.special_facilities.is_empty() {
        lines.push("- 特殊设施：".to_string());
        for f in &ledger.special_facilities {
            lines.push(format!(
                "  - {} | {} ({}) | Lv{}+ | {} | 雇工 {} / 守卫 {} | 指令: {}",
                f.id,
                f.name,
                f.kind,
                f.min_level,
                f.size.zh(),
                f.hirelings,
                f.defenders,
                f.order
            ));
        }
    }
    if !ledger.basic_facilities.is_empty() {
        lines.push("- 基础设施：".to_string());
        for f in &ledger.basic_facilities {
            lines.push(format!(
                "  - {} | {} ({}) | {}",
                f.id,
                f.name,
                f.kind,
                f.size.zh()
            ));
        }
    }
    if let Some(last) = ledger.history.last() {
        let ev = match (last.event_roll, last.event_name.as_deref()) {
            (Some(r), Some(n)) => format!(" | 事件 d100={r}：{n}"),
            _ => String::new(),
        };
        lines.push(format!(
            "- 最近回合：#{} 指令 {}{}",
            last.turn, last.order, ev
        ));
    }
    lines.join("\n")
}

pub fn run(save: &Path, cmd: Cmd, rng: &mut dyn DiceRng, seeded: bool) -> Result<String> {
    match cmd {
        Cmd::Show { json } => {
            let Some(mut ledger) = load(save)? else {
                if json {
                    return Ok(serde_json::json!({ "initialized": false }).to_string());
                }
                return Ok(
                    "（当前存档尚未建立堡垒；角色达到 5 级后可用 `talkdnd bastion init --name \"<据点>\" --owner <角色>` 初始化）"
                        .to_string(),
                );
            };
            refresh_owner_level(save, &mut ledger);
            if json {
                Ok(serde_json::to_string_pretty(&ledger)?)
            } else {
                Ok(format_bastion(&ledger))
            }
        }
        Cmd::Init {
            name,
            owner,
            allow_house_rule,
            json,
        } => {
            check_edition_gate(save, allow_house_rule)?;
            let name = name.trim();
            if name.is_empty() {
                bail!("堡垒名称不能为空（未写入任何文件）");
            }
            if load(save)?.is_some() {
                bail!("当前存档已经初始化了堡垒（`bastion.yaml` 已存在）");
            }
            let (owner_id, level) = resolve_owner_level(save, &owner)?;
            if level < 5 {
                bail!(
                    "角色 `{owner_id}` 当前为 {level} 级，未达到 2024 DMG 堡垒解锁等级（5 级）；未写入任何文件"
                );
            }
            let world = WorldTime::load(save)?;
            let initial_day = world.enabled.then_some(world.elapsed_days);
            let ledger = BastionLedger {
                version: VERSION,
                name: name.to_string(),
                owner: owner_id.clone(),
                owner_level: level,
                last_turn_day: initial_day,
                turn_count: 0,
                defenders: 0,
                basic_facilities: vec![
                    BasicFacility {
                        id: "BF-001".to_string(),
                        name: "Bedroom".to_string(),
                        kind: "bedroom".to_string(),
                        size: FacilitySize::Cramped,
                    },
                    BasicFacility {
                        id: "BF-002".to_string(),
                        name: "Dining Room".to_string(),
                        kind: "dining-room".to_string(),
                        size: FacilitySize::Roomy,
                    },
                ],
                special_facilities: Vec::new(),
                history: Vec::new(),
            };
            store(save, &ledger)?;
            log_line(
                save,
                &format!(
                    "堡垒初始化：「{}」（所有者 {} Lv{}，特殊设施上限 {}）",
                    ledger.name,
                    ledger.owner,
                    ledger.owner_level,
                    special_facility_limit(ledger.owner_level)
                ),
            )?;
            if json {
                Ok(serde_json::to_string_pretty(&ledger)?)
            } else {
                Ok(format!("堡垒已初始化。\n{}", format_bastion(&ledger)))
            }
        }
        Cmd::Facility { cmd } => run_facility(save, cmd),
        Cmd::Turn {
            order,
            event_roll,
            force,
            allow_house_rule,
            json,
        } => {
            check_edition_gate(save, allow_house_rule)?;
            let Some(mut ledger) = load(save)? else {
                bail!("当前存档尚未初始化堡垒；请先执行 `talkdnd bastion init`");
            };
            refresh_owner_level(save, &mut ledger);
            let world = WorldTime::load(save)?;
            let world_day = if world.enabled {
                if let Some(last_day) = ledger.last_turn_day {
                    let delta = world.elapsed_days - last_day;
                    if delta + 1e-6 < BASTION_CADENCE_DAYS && !force {
                        let remain = (BASTION_CADENCE_DAYS - delta).max(0.0);
                        bail!(
                            "距上次堡垒回合仅过了 {delta:.1} 天（需满 7 天节拍，还差 {remain:.1} 天）；请先用 `talkdnd time advance` 推进世界时间，或由 DM 加 `--force` 强制结算（未写入任何文件）"
                        );
                    }
                }
                Some(world.elapsed_days)
            } else {
                None
            };

            let should_roll_event = event_roll || order == BastionOrder::Maintain;
            let (roll_val, ev_name) = if should_roll_event {
                let d100 = rng.roll_die(100);
                let name = bastion_event_for_roll(d100);
                crate::rolls::append(
                    save,
                    &ledger.name,
                    "堡垒事件",
                    &format!("1d100={d100} → {name}"),
                    seeded,
                )?;
                (Some(d100), Some(name.to_string()))
            } else {
                (None, None)
            };

            ledger.turn_count += 1;
            if let Some(day) = world_day {
                ledger.last_turn_day = Some(day);
            }
            let record = BastionTurnRecord {
                turn: ledger.turn_count,
                order: order.as_str().to_string(),
                world_day,
                event_roll: roll_val,
                event_name: ev_name.clone(),
                logged_at: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
            };
            ledger.history.push(record.clone());
            store(save, &ledger)?;

            let ev_msg = match (roll_val, ev_name.as_deref()) {
                (Some(r), Some(n)) => format!("，事件 d100={r}：{n}"),
                _ => String::new(),
            };
            log_line(
                save,
                &format!(
                    "堡垒回合 #{}（{}）：指令 {}{}",
                    record.turn,
                    ledger.name,
                    order.zh(),
                    ev_msg
                ),
            )?;
            if json {
                Ok(serde_json::to_string_pretty(&record)?)
            } else {
                Ok(format!(
                    "堡垒「{}」完成第 {} 回合：指令 {}{}",
                    ledger.name,
                    record.turn,
                    order.zh(),
                    ev_msg
                ))
            }
        }
    }
}

fn run_facility(save: &Path, cmd: FacilityCmd) -> Result<String> {
    match cmd {
        FacilityCmd::List { json } => {
            let Some(mut ledger) = load(save)? else {
                if json {
                    return Ok(serde_json::json!({
                        "initialized": false,
                        "basic_facilities": [],
                        "special_facilities": []
                    })
                    .to_string());
                }
                return Ok("（当前存档尚未初始化堡垒）".to_string());
            };
            refresh_owner_level(save, &mut ledger);
            if json {
                Ok(serde_json::to_string_pretty(&serde_json::json!({
                    "name": ledger.name,
                    "owner": ledger.owner,
                    "owner_level": ledger.owner_level,
                    "special_limit": special_facility_limit(ledger.owner_level),
                    "basic_facilities": ledger.basic_facilities,
                    "special_facilities": ledger.special_facilities,
                }))?)
            } else {
                Ok(format_bastion(&ledger))
            }
        }
        FacilityCmd::Add {
            kind,
            name,
            basic,
            size,
            hirelings,
            defenders,
            allow_house_rule,
            json,
        } => {
            check_edition_gate(save, allow_house_rule)?;
            let Some(mut ledger) = load(save)? else {
                bail!("当前存档尚未初始化堡垒；请先执行 `talkdnd bastion init`");
            };
            refresh_owner_level(save, &mut ledger);
            let kind_slug = crate::chargen::slug(&kind);
            if kind_slug.is_empty() {
                bail!("设施类型不能为空");
            }
            if basic {
                let id = next_id("BF-", ledger.basic_facilities.iter().map(|f| f.id.clone()));
                let display = name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| kind.trim())
                    .to_string();
                let entry = BasicFacility {
                    id: id.clone(),
                    name: display.clone(),
                    kind: kind_slug,
                    size: size.unwrap_or(FacilitySize::Roomy),
                };
                ledger.basic_facilities.push(entry.clone());
                store(save, &ledger)?;
                log_line(
                    save,
                    &format!(
                        "堡垒新增基础设施 {}：{}（{}）",
                        id,
                        display,
                        entry.size.zh()
                    ),
                )?;
                return if json {
                    Ok(serde_json::to_string_pretty(&entry)?)
                } else {
                    Ok(format!(
                        "已添加基础设施 {}：{}（{}，不占用特殊设施槽位）。",
                        id,
                        display,
                        entry.size.zh()
                    ))
                };
            }

            let limit = special_facility_limit(ledger.owner_level);
            if ledger.special_facilities.len() >= limit {
                bail!(
                    "特殊设施槽位已满（{}/{}，所有者 {} Lv{}）；无法添加 `{kind}`（未写入任何文件）",
                    ledger.special_facilities.len(),
                    limit,
                    ledger.owner,
                    ledger.owner_level
                );
            }
            let spec = lookup_special(&kind).ok_or_else(|| {
                let known: Vec<&str> = SPECIAL_CATALOG.iter().map(|s| s.kind).collect();
                anyhow!(
                    "未知的 2024 特殊设施 `{kind}`（如为基础设施请加 `--basic`；可选特殊设施：{}）",
                    known.join(", ")
                )
            })?;
            if ledger.owner_level < spec.min_level {
                bail!(
                    "特殊设施 `{}` 需要角色达到 {} 级（当前所有者 {} 为 {} 级）；未写入任何文件",
                    spec.label,
                    spec.min_level,
                    ledger.owner,
                    ledger.owner_level
                );
            }
            let id = next_id(
                "SF-",
                ledger.special_facilities.iter().map(|f| f.id.clone()),
            );
            let display = name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(spec.label)
                .to_string();
            let entry = SpecialFacility {
                id: id.clone(),
                kind: spec.kind.to_string(),
                name: display.clone(),
                min_level: spec.min_level,
                size: size.unwrap_or(spec.default_size),
                hirelings: hirelings.unwrap_or(spec.hirelings),
                defenders: defenders.unwrap_or(spec.defenders),
                order: spec.order.to_string(),
            };
            ledger.special_facilities.push(entry.clone());
            store(save, &ledger)?;
            log_line(
                save,
                &format!(
                    "堡垒新增特殊设施 {}：{}（{}，雇工 {} / 守卫 {}，槽位 {}/{}）",
                    id,
                    display,
                    entry.size.zh(),
                    entry.hirelings,
                    entry.defenders,
                    ledger.special_facilities.len(),
                    limit
                ),
            )?;
            if json {
                Ok(serde_json::to_string_pretty(&entry)?)
            } else {
                Ok(format!(
                    "已添加特殊设施 {}：{}（{}，雇工 {} / 守卫 {}，槽位 {}/{}）。",
                    id,
                    display,
                    entry.size.zh(),
                    entry.hirelings,
                    entry.defenders,
                    ledger.special_facilities.len(),
                    limit
                ))
            }
        }
        FacilityCmd::Upgrade {
            target,
            size,
            hirelings,
            defenders,
            allow_house_rule,
            json,
        } => {
            check_edition_gate(save, allow_house_rule)?;
            if size.is_none() && hirelings.is_none() && defenders.is_none() {
                bail!("请至少指定一项升级参数（--size / --hirelings / --defenders）");
            }
            let Some(mut ledger) = load(save)? else {
                bail!("当前存档尚未初始化堡垒；请先执行 `talkdnd bastion init`");
            };
            let needle = target.trim();
            if let Some(sf) = ledger.special_facilities.iter_mut().find(|f| {
                f.id.eq_ignore_ascii_case(needle)
                    || f.kind.eq_ignore_ascii_case(needle)
                    || f.name.eq_ignore_ascii_case(needle)
            }) {
                if let Some(s) = size {
                    sf.size = s;
                }
                if let Some(h) = hirelings {
                    sf.hirelings = h;
                }
                if let Some(d) = defenders {
                    sf.defenders = d;
                }
                let updated = sf.clone();
                store(save, &ledger)?;
                log_line(
                    save,
                    &format!(
                        "堡垒升级特殊设施 {}：{}（{}，雇工 {} / 守卫 {}）",
                        updated.id,
                        updated.name,
                        updated.size.zh(),
                        updated.hirelings,
                        updated.defenders
                    ),
                )?;
                return if json {
                    Ok(serde_json::to_string_pretty(&updated)?)
                } else {
                    Ok(format!(
                        "已升级特殊设施 {}：{}（{}，雇工 {} / 守卫 {}）。",
                        updated.id,
                        updated.name,
                        updated.size.zh(),
                        updated.hirelings,
                        updated.defenders
                    ))
                };
            }
            if let Some(bf) = ledger.basic_facilities.iter_mut().find(|f| {
                f.id.eq_ignore_ascii_case(needle)
                    || f.kind.eq_ignore_ascii_case(needle)
                    || f.name.eq_ignore_ascii_case(needle)
            }) {
                if hirelings.is_some() || defenders.is_some() {
                    bail!("基础设施不支持 --hirelings / --defenders（仅支持 --size）");
                }
                if let Some(s) = size {
                    bf.size = s;
                }
                let updated = bf.clone();
                store(save, &ledger)?;
                log_line(
                    save,
                    &format!(
                        "堡垒升级基础设施 {}：{}（{}）",
                        updated.id,
                        updated.name,
                        updated.size.zh()
                    ),
                )?;
                return if json {
                    Ok(serde_json::to_string_pretty(&updated)?)
                } else {
                    Ok(format!(
                        "已升级基础设施 {}：{}（{}）。",
                        updated.id,
                        updated.name,
                        updated.size.zh()
                    ))
                };
            }
            bail!("堡垒中找不到设施 `{target}`");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn make_save(tag: &str, ruleset: &str, level: i32) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("talkdnd-bastion-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Characters")).unwrap();
        fs::create_dir_all(dir.join("Sessions")).unwrap();
        fs::create_dir_all(dir.join("combat")).unwrap();
        fs::write(dir.join("Sessions/s1.md"), "# log\n").unwrap();
        fs::write(
            dir.join("combat/campaign.yaml"),
            format!("ruleset: \"{ruleset}\"\n"),
        )
        .unwrap();
        fs::write(
            dir.join("Characters/Aria.md"),
            format!(
                "# Aria\n\n```combat yaml\nid: aria\nname: Aria\nkind: pc\nside: party\nlevel: {level}\nac: 15\nhp: 35\nprof: 3\nabilities: {{str: 14, dex: 14, con: 14, int: 12, wis: 12, cha: 10}}\n```\n"
            ),
        )
        .unwrap();
        dir
    }

    #[test]
    fn uninitialized_show_is_read_only_and_level_under_5_refuses() {
        let dir = make_save("under5", "5.5e-srd", 4);
        let mut rng = combat_sim::dice::seeded_rng(1);
        let shown = run(&dir, Cmd::Show { json: false }, &mut rng, true).unwrap();
        assert!(shown.contains("尚未建立堡垒"));
        assert!(!path(&dir).exists());

        let err = run(
            &dir,
            Cmd::Init {
                name: "Watchtower".into(),
                owner: "aria".into(),
                allow_house_rule: false,
                json: false,
            },
            &mut rng,
            true,
        )
        .unwrap_err();
        assert!(err.to_string().contains("5 级"), "{err}");
        assert!(!path(&dir).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn edition_2014_refuses_unless_house_rule_authorized() {
        let dir = make_save("e2014", "5e-srd", 5);
        let mut rng = combat_sim::dice::seeded_rng(2);
        let err = run(
            &dir,
            Cmd::Init {
                name: "Old Keep".into(),
                owner: "aria".into(),
                allow_house_rule: false,
                json: false,
            },
            &mut rng,
            true,
        )
        .unwrap_err();
        assert!(err.to_string().contains("2014"), "{err}");
        assert!(!path(&dir).exists());

        let rules = dir.join("house-rules.md");
        for text in [
            "本桌禁止使用堡垒规则。",
            "No Bastion allowed",
            "bastion: disabled",
            "do not set bastion: enabled",
        ] {
            fs::write(&rules, text).unwrap();
            assert!(check_edition_gate(&dir, false).is_err(), "{text}");
        }
        for text in ["# Rules\n- Bastion: enabled", "堡垒：启用"] {
            fs::write(&rules, text).unwrap();
            check_edition_gate(&dir, false).unwrap();
        }
        fs::write(&rules, "").unwrap();
        // Authorized via --allow-house-rule succeeds.
        run(
            &dir,
            Cmd::Init {
                name: "Old Keep".into(),
                owner: "aria".into(),
                allow_house_rule: true,
                json: false,
            },
            &mut rng,
            true,
        )
        .unwrap();
        assert!(path(&dir).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn facility_limits_basic_exemption_and_seven_day_turn_cadence() {
        let dir = make_save("flow", "5.5e-srd", 5);
        let mut rng = combat_sim::dice::seeded_rng(42);
        // Enable world-time at day 10.
        let mut wt = WorldTime {
            version: 1,
            enabled: true,
            elapsed_days: 10.0,
            ..Default::default()
        };
        wt.store(&dir).unwrap();

        run(
            &dir,
            Cmd::Init {
                name: "Silver Keep".into(),
                owner: "aria".into(),
                allow_house_rule: false,
                json: false,
            },
            &mut rng,
            true,
        )
        .unwrap();

        // Add 2 special facilities (L5 limit = 2).
        for kind in ["armory", "garden"] {
            run(
                &dir,
                Cmd::Facility {
                    cmd: FacilityCmd::Add {
                        kind: kind.into(),
                        name: None,
                        basic: false,
                        size: None,
                        hirelings: None,
                        defenders: None,
                        allow_house_rule: false,
                        json: false,
                    },
                },
                &mut rng,
                true,
            )
            .unwrap();
        }
        // 3rd special facility fails closed.
        let err = run(
            &dir,
            Cmd::Facility {
                cmd: FacilityCmd::Add {
                    kind: "library".into(),
                    name: None,
                    basic: false,
                    size: None,
                    hirelings: None,
                    defenders: None,
                    allow_house_rule: false,
                    json: false,
                },
            },
            &mut rng,
            true,
        )
        .unwrap_err();
        assert!(err.to_string().contains("2/2"), "{err}");

        // Basic facility does not consume special slots.
        run(
            &dir,
            Cmd::Facility {
                cmd: FacilityCmd::Add {
                    kind: "kitchen".into(),
                    name: Some("Warm Kitchen".into()),
                    basic: true,
                    size: Some(FacilitySize::Roomy),
                    hirelings: None,
                    defenders: None,
                    allow_house_rule: false,
                    json: false,
                },
            },
            &mut rng,
            true,
        )
        .unwrap();

        // Turn before 7 days elapse fails closed.
        let err = run(
            &dir,
            Cmd::Turn {
                order: BastionOrder::Maintain,
                event_roll: false,
                force: false,
                allow_house_rule: false,
                json: false,
            },
            &mut rng,
            true,
        )
        .unwrap_err();
        assert!(err.to_string().contains("7 天"), "{err}");

        // Advance world time by 7 days -> Maintain rolls d100 and logs to rolls.log.
        wt.elapsed_days = 17.0;
        wt.store(&dir).unwrap();
        let out = run(
            &dir,
            Cmd::Turn {
                order: BastionOrder::Maintain,
                event_roll: false,
                force: false,
                allow_house_rule: false,
                json: false,
            },
            &mut rng,
            true,
        )
        .unwrap();
        assert!(out.contains("d100="), "{out}");
        let rolls = crate::rolls::last(&dir, None);
        assert!(rolls
            .iter()
            .any(|l| l.contains("堡垒事件") && l.contains("1d100=")));

        let _ = fs::remove_dir_all(&dir);
    }
}
