//! Per-save settings (`save-meta.yaml` -> `settings:`).
//!
//! `dice_display` (default on) controls whether the DM reads dice values,
//! DCs and modifiers aloud. It never changes whether the programs roll: every
//! roll is made by the programs and written to `rolls.log`, and the DM can
//! show it later with `talkdnd log rolls`.
//!
//! `automation` (schema 9) is the DM automation switch board: one save-wide
//! default per fixed category plus optional scene and encounter overrides.
//! Effective order is encounter > scene > save default. Every change is
//! validated, written to `save-meta.yaml` and audited in the current session
//! log without save contents or secrets.

use crate::migrate::{
    self, automation_category, check_id, CampaignStyle, HardnessTier, Level, MagicLevel,
    OptionalRules, Settings, TechLevel, Tone, AUTOMATION_CATEGORIES,
};
use crate::{progress, save, save::append};
use anyhow::{bail, Result};
use clap::Subcommand;
use combat_sim::state::STATE_SUFFIX;
use serde::de::IgnoredAny;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};

pub fn get(save_dir: &Path) -> Settings {
    migrate::load(save_dir)
        .ok()
        .flatten()
        .map(|m| m.settings)
        .unwrap_or_default()
}

pub fn dice_display(save_dir: &Path) -> bool {
    get(save_dir).dice_display
}

/// `talkdnd settings` (show) and after a change.
pub fn lines(save_dir: &Path) -> Result<Vec<String>> {
    let s = migrate::load(save_dir)?
        .map(|m| m.settings)
        .unwrap_or_default();
    let mut out = vec![if s.dice_display {
        "骰子显示：开（每个检定/伤害展示完整算式；见 docs/dice.md）".to_string()
    } else {
        "骰子显示：关（只叙述结果，不报骰值、DC、修正；掷骰仍由程序完成并记入 rolls.log）"
            .to_string()
    }];
    out.push(format!("自动化：{}", automation_digest(save_dir)?));
    out.push(format!("规则硬度：{}", hardness_digest(save_dir)?));
    out.push(format!("战役基调：{}", tone_digest(save_dir)?));
    out.push(format!("可选规则：{}", optional_rules_digest(save_dir)?));
    Ok(out)
}

/// Change dice display and log it. `--reason` is optional and only recorded.
pub fn set_dice(
    root: &Path,
    save_dir: &Path,
    on: bool,
    reason: Option<&str>,
) -> Result<Vec<String>> {
    // Old saves migrate first so they get a current save-meta.yaml.
    migrate::ensure(save_dir, root, false)?;
    let Some(mut meta) = migrate::load(save_dir)? else {
        bail!("{}: save-meta.yaml is missing", save_dir.display());
    };
    meta.settings.dice_display = on;
    migrate::write_meta(save_dir, &meta)?;
    let why = reason
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(|r| format!("（{r}）"))
        .unwrap_or_default();
    let line = format!("骰子显示：{}{why}", if on { "开" } else { "关" });
    if let Some(log) = save::latest_log(save_dir) {
        append(
            &log,
            &format!("- [{}] {line}", chrono::Local::now().format("%H:%M")),
        )?;
    }
    Ok(vec![line])
}

/// `talkdnd settings dice on|off`; no value shows the current setting.
pub fn parse_dice(value: Option<&str>) -> Result<Option<bool>> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some(v) if v.eq_ignore_ascii_case("on") || v == "开" => Ok(Some(true)),
        Some(v) if v.eq_ignore_ascii_case("off") || v == "关" => Ok(Some(false)),
        Some(v) => bail!("骰子显示只能是 on 或 off（收到 `{v}`）"),
    }
}

// ---------------------------------------------------------------------------
// Automation switches (schema 9)
// ---------------------------------------------------------------------------

/// `talkdnd settings automation show|set|reset`.
#[derive(Subcommand, Clone)]
pub enum AutomationCmd {
    /// Show save defaults and overrides, or the effective table for a context
    Show {
        /// Scene id for the effective table
        #[arg(long)]
        scene: Option<String>,
        /// Encounter id for the effective table
        #[arg(long)]
        encounter: Option<String>,
    },
    /// Set one category at the save/scene/encounter scope
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Set {
        /// resolution | combat | npc | player_choice | reaction | near_limit
        category: String,
        /// manual | assisted | auto
        level: String,
        /// Override this scene id (from the save or its adventure combat data)
        #[arg(long)]
        scene: Option<String>,
        /// Override this encounter id (from the save or its adventure combat data)
        #[arg(long)]
        encounter: Option<String>,
        /// Why the setting changes (required; written to the session log)
        #[arg(long)]
        reason: String,
    },
    /// Reset one category (or all) at the save/scene/encounter scope
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Reset {
        /// category name, or `all`
        category: String,
        /// Reset the scene override for this id
        #[arg(long)]
        scene: Option<String>,
        /// Reset the encounter override for this id
        #[arg(long)]
        encounter: Option<String>,
        /// Why the setting changes (required; written to the session log)
        #[arg(long)]
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    SaveDefault,
    Scene(String),
    Encounter(String),
}

impl Source {
    pub fn describe(&self) -> String {
        match self {
            Self::SaveDefault => "存档默认".to_string(),
            Self::Scene(id) => format!("场景 {id}"),
            Self::Encounter(id) => format!("遭遇 {id}"),
        }
    }

    fn short(&self) -> String {
        match self {
            Self::SaveDefault => String::new(),
            Self::Scene(id) => format!("（场景 {id}）"),
            Self::Encounter(id) => format!("（遭遇 {id}）"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub name: &'static str,
    pub zh: &'static str,
    pub level: Level,
    pub source: Source,
}

/// Effective levels for one context. `encounter_scene` is the scene the
/// encounter links to (if its content declares one); an explicit scene wins
/// only when the encounter has no link.
pub fn resolve(
    settings: &Settings,
    scene: Option<&str>,
    encounter: Option<&str>,
    encounter_scene: Option<&str>,
) -> Vec<Resolved> {
    let linked_scene = encounter_scene.or(scene);
    AUTOMATION_CATEGORIES
        .iter()
        .map(|category| {
            if let Some(id) = encounter {
                if let Some(level) = settings
                    .automation
                    .encounters
                    .get(id)
                    .and_then(|levels| levels.get(category.name))
                {
                    return Resolved {
                        name: category.name,
                        zh: category.zh,
                        level: *level,
                        source: Source::Encounter(id.to_string()),
                    };
                }
            }
            if let Some(id) = linked_scene {
                if let Some(level) = settings
                    .automation
                    .scenes
                    .get(id)
                    .and_then(|levels| levels.get(category.name))
                {
                    return Resolved {
                        name: category.name,
                        zh: category.zh,
                        level: *level,
                        source: Source::Scene(id.to_string()),
                    };
                }
            }
            Resolved {
                name: category.name,
                zh: category.zh,
                level: settings.automation.default_level(category.name),
                source: Source::SaveDefault,
            }
        })
        .collect()
}

/// One deterministic line for the `talkdnd start` digest and bare `settings`:
/// effective values at the current scene, with override counts.
pub fn automation_digest(save_dir: &Path) -> Result<String> {
    let meta = migrate::load(save_dir)?.unwrap_or_default();
    let known = known_ids(save_dir);
    let scene = progress::scene(save_dir).map(|label| known.scene_for_label(&label));
    let levels = resolve(&meta.settings, scene.as_deref(), None, None);
    let values = levels
        .iter()
        .map(|r| format!("{} {}{}", r.zh, r.level, r.source.short()))
        .collect::<Vec<_>>()
        .join("、");
    Ok(format!(
        "{}；覆盖：场景 {}、遭遇 {}（`talkdnd settings automation` 查看来源）",
        values,
        meta.settings.automation.scenes.len(),
        meta.settings.automation.encounters.len()
    ))
}

/// `settings automation show` lines. Without a context it lists the save
/// defaults plus every override; with `--scene`/`--encounter` it prints one
/// effective value per category and names its source.
pub fn automation_lines(
    save_dir: &Path,
    scene: Option<&str>,
    encounter: Option<&str>,
) -> Result<Vec<String>> {
    let Some(meta) = migrate::load(save_dir)? else {
        bail!("{}: save-meta.yaml is missing", save_dir.display());
    };
    let automation = &meta.settings.automation;
    let mut out =
        vec!["自动化开关（settings.automation v1；解析顺序：遭遇 > 场景 > 存档默认）".to_string()];
    if scene.is_some() || encounter.is_some() {
        let known = known_ids(save_dir);
        let scene = scene.map(str::trim).filter(|s| !s.is_empty());
        let encounter = encounter.map(str::trim).filter(|s| !s.is_empty());
        if let Some(id) = scene {
            check_id("场景", id)?;
            if !known.scenes.contains(id) {
                bail!("{}", unknown_scene(id, &known));
            }
        }
        if let Some(id) = encounter {
            if check_id("遭遇", id).is_err() || !known.encounters.contains_key(id) {
                bail!("{}", unknown_encounter(id, &known));
            }
        }
        let linked_scene = encounter
            .and_then(|id| known.encounters.get(id).and_then(|s| s.as_deref()))
            .or(scene);
        for resolved in resolve(&meta.settings, scene, encounter, linked_scene) {
            out.push(format!(
                "- {}（{}）：{} — 来源：{}",
                resolved.name,
                resolved.zh,
                resolved.level,
                resolved.source.describe()
            ));
        }
        return Ok(out);
    }

    for category in AUTOMATION_CATEGORIES {
        out.push(format!(
            "- {}（{}）：{} — 来源：存档默认（{}）",
            category.name,
            category.zh,
            automation.default_level(category.name),
            category.note
        ));
    }
    out.push(if automation.scenes.is_empty() {
        "场景覆盖：无".to_string()
    } else {
        let mut lines = vec!["场景覆盖：".to_string()];
        for (id, levels) in &automation.scenes {
            lines.push(format!("- {}：{}", id, format_levels(levels)));
        }
        lines.join("\n")
    });
    out.push(if automation.encounters.is_empty() {
        "遭遇覆盖：无".to_string()
    } else {
        let mut lines = vec!["遭遇覆盖：".to_string()];
        for (id, levels) in &automation.encounters {
            lines.push(format!("- {}：{}", id, format_levels(levels)));
        }
        lines.join("\n")
    });
    Ok(out)
}

fn format_levels(levels: &BTreeMap<String, Level>) -> String {
    levels
        .iter()
        .map(|(name, level)| format!("{name}={level}"))
        .collect::<Vec<_>>()
        .join("、")
}

#[derive(Debug)]
enum Scope {
    Save,
    Scene(String),
    Encounter(String),
}

impl Scope {
    fn describe(&self) -> String {
        match self {
            Self::Save => "存档默认".to_string(),
            Self::Scene(id) => format!("场景 {id}"),
            Self::Encounter(id) => format!("遭遇 {id}"),
        }
    }
}

fn scope(scene: Option<&str>, encounter: Option<&str>) -> Result<Scope> {
    let scene = match scene {
        Some(value) if value.trim().is_empty() => bail!("--scene 不能为空"),
        Some(value) => Some(value.trim()),
        None => None,
    };
    let encounter = match encounter {
        Some(value) if value.trim().is_empty() => bail!("--encounter 不能为空"),
        Some(value) => Some(value.trim()),
        None => None,
    };
    match (scene, encounter) {
        (Some(_), Some(_)) => {
            bail!("--scene 与 --encounter 不能同时使用；一次只覆盖一个层级")
        }
        (Some(id), None) => {
            check_id("场景", id)?;
            Ok(Scope::Scene(id.to_string()))
        }
        (None, Some(id)) => Ok(Scope::Encounter(id.to_string())),
        (None, None) => Ok(Scope::Save),
    }
}

fn audit_reason(reason: &str) -> Result<&str> {
    let reason = reason.trim();
    if reason.is_empty() {
        bail!("--reason 不能为空：写一句玩家为什么要求改（会记进会话日志）");
    }
    if reason.chars().count() > 200 {
        bail!("--reason 太长（最多 200 个字符）；请写一句简短原因");
    }
    if reason.chars().any(char::is_control) {
        bail!("--reason 不能包含控制字符");
    }
    Ok(reason)
}

/// Validate that a scene/encounter id exists in this save's known ids. The
/// known set comes from the current scene label, live `combat/*.state.json`
/// and the adventure `combat/` data named by the save's campaign manifest.
fn require_known(save_dir: &Path, scope: &Scope) -> Result<()> {
    let known = known_ids(save_dir);
    match scope {
        Scope::Save => Ok(()),
        Scope::Scene(id) if known.scenes.contains(id) => Ok(()),
        Scope::Scene(id) => bail!("{}", unknown_scene(id, &known)),
        Scope::Encounter(id)
            if check_id("遭遇", id).is_ok() && known.encounters.contains_key(id) =>
        {
            Ok(())
        }
        Scope::Encounter(id) => bail!("{}", unknown_encounter(id, &known)),
    }
}

fn unknown_scene(id: &str, known: &KnownIds) -> String {
    let list = if known.scenes.is_empty() {
        "（没有已知场景；先运行 `talkdnd scene` 或让冒险内容加载场景）".to_string()
    } else {
        known.scenes.iter().cloned().collect::<Vec<_>>().join("、")
    };
    format!("未知场景 id `{id}`；已知场景：{list}；存档未改动")
}

fn unknown_encounter(id: &str, known: &KnownIds) -> String {
    // Only ids a DM can actually pass (`check_id` charset) belong in the hint;
    // an encounter display name such as "Quick encounter" is not one.
    let ids: Vec<&String> = known
        .encounters
        .keys()
        .filter(|id| check_id("遭遇", id).is_ok())
        .collect();
    let list = if ids.is_empty() {
        "（没有已知遭遇；先加载冒险 combat/encounters.yaml，或用 `combat-sim --state <名字>` 开一场遭遇）".to_string()
    } else {
        ids.into_iter().cloned().collect::<Vec<_>>().join("、")
    };
    format!("未知遭遇 id `{id}`；已知遭遇：{list}；存档未改动")
}

pub fn set_automation(
    root: &Path,
    save_dir: &Path,
    category: &str,
    level: &str,
    scene: Option<&str>,
    encounter: Option<&str>,
    reason: &str,
) -> Result<Vec<String>> {
    let category = category.trim();
    let Some(category_def) = automation_category(category) else {
        bail!(
            "自动化类别只能是 {}（收到 `{category}`）；存档未改动",
            AUTOMATION_CATEGORIES
                .iter()
                .map(|c| c.name)
                .collect::<Vec<_>>()
                .join("、")
        );
    };
    let level = Level::parse(level)?;
    if category_def.player_owned && level == Level::Auto {
        bail!(
            "{} 不能设为 auto：玩家选择/反应绝不能自动代做（可用 assisted 或 manual）；存档未改动",
            category_def.name
        );
    }
    let reason = audit_reason(reason)?;
    let scope = scope(scene, encounter)?;
    require_known(save_dir, &scope)?;

    // Old saves migrate first: schema 9 writes every charter default.
    migrate::ensure(save_dir, root, false)?;
    let Some(mut meta) = migrate::load(save_dir)? else {
        bail!("{}: save-meta.yaml is missing", save_dir.display());
    };
    meta.settings.automation.fill_defaults();
    let old = match &scope {
        Scope::Save => Some(meta.settings.automation.default_level(category)),
        Scope::Scene(id) => meta
            .settings
            .automation
            .scenes
            .get(id)
            .and_then(|levels| levels.get(category))
            .copied(),
        Scope::Encounter(id) => meta
            .settings
            .automation
            .encounters
            .get(id)
            .and_then(|levels| levels.get(category))
            .copied(),
    };
    if old == Some(level) {
        return Ok(vec![format!(
            "自动化 {category}（{}）已是 {level}；未改动、未记日志",
            scope.describe()
        )]);
    }
    let old_text = old.map_or_else(|| "未覆盖".to_string(), |l| l.to_string());
    match &scope {
        Scope::Save => {
            meta.settings
                .automation
                .default
                .insert(category.to_string(), level);
        }
        Scope::Scene(id) => {
            meta.settings
                .automation
                .scenes
                .entry(id.clone())
                .or_default()
                .insert(category.to_string(), level);
        }
        Scope::Encounter(id) => {
            meta.settings
                .automation
                .encounters
                .entry(id.clone())
                .or_default()
                .insert(category.to_string(), level);
        }
    }
    meta.settings.automation.check()?;
    migrate::write_meta(save_dir, &meta)?;
    let line = format!(
        "自动化 {category}（{}）：{old_text} → {level}（{reason}）",
        scope.describe()
    );
    log_line(save_dir, &line)?;
    Ok(vec![line])
}

pub fn reset_automation(
    root: &Path,
    save_dir: &Path,
    category: &str,
    scene: Option<&str>,
    encounter: Option<&str>,
    reason: &str,
) -> Result<Vec<String>> {
    let category = category.trim();
    let reset_all = category == "all";
    if !reset_all && automation_category(category).is_none() {
        bail!(
            "自动化类别只能是 {} 或 all（收到 `{category}`）；存档未改动",
            AUTOMATION_CATEGORIES
                .iter()
                .map(|c| c.name)
                .collect::<Vec<_>>()
                .join("、")
        );
    }
    let reason = audit_reason(reason)?;
    let scope = scope(scene, encounter)?;
    require_known(save_dir, &scope)?;

    migrate::ensure(save_dir, root, false)?;
    let Some(mut meta) = migrate::load(save_dir)? else {
        bail!("{}: save-meta.yaml is missing", save_dir.display());
    };
    meta.settings.automation.fill_defaults();

    let names: Vec<&str> = if reset_all {
        AUTOMATION_CATEGORIES.iter().map(|c| c.name).collect()
    } else {
        vec![category]
    };
    let mut removed = Vec::new();
    let mut old_values = Vec::new();
    match &scope {
        Scope::Save => {
            for name in names {
                let old = meta.settings.automation.default_level(name);
                let Some(cat) = automation_category(name) else {
                    continue;
                };
                let target = cat.default;
                if old != target {
                    old_values.push(format!("{name}={old}"));
                    meta.settings
                        .automation
                        .default
                        .insert(name.to_string(), target);
                    removed.push(name.to_string());
                }
            }
        }
        Scope::Scene(id) => {
            let mut empty = false;
            if let Some(levels) = meta.settings.automation.scenes.get_mut(id) {
                for name in names {
                    if let Some(old) = levels.remove(name) {
                        old_values.push(format!("{name}={old}"));
                        removed.push(name.to_string());
                    }
                }
                empty = levels.is_empty();
            }
            if empty {
                meta.settings.automation.scenes.remove(id);
            }
        }
        Scope::Encounter(id) => {
            let mut empty = false;
            if let Some(levels) = meta.settings.automation.encounters.get_mut(id) {
                for name in names {
                    if let Some(old) = levels.remove(name) {
                        old_values.push(format!("{name}={old}"));
                        removed.push(name.to_string());
                    }
                }
                empty = levels.is_empty();
            }
            if empty {
                meta.settings.automation.encounters.remove(id);
            }
        }
    }

    if removed.is_empty() {
        return Ok(vec![if matches!(scope, Scope::Save) {
            format!(
                "自动化（{}）已经是章程默认；未改动、未记日志",
                scope.describe()
            )
        } else {
            format!(
                "自动化（{}）没有可重置的覆盖；未改动、未记日志",
                scope.describe()
            )
        }]);
    }
    meta.settings.automation.check()?;
    migrate::write_meta(save_dir, &meta)?;
    let line = if reset_all {
        format!(
            "自动化重置（{}）：{} → {}（{reason}）",
            scope.describe(),
            old_values.join("、"),
            if matches!(scope, Scope::Save) {
                "章程默认"
            } else {
                "未覆盖"
            }
        )
    } else {
        format!(
            "自动化 {category}（{}）：{} → {}（{reason}）",
            scope.describe(),
            old_values
                .first()
                .map(|v| v.split_once('=').map(|(_, v)| v).unwrap_or(v))
                .unwrap_or("未覆盖"),
            if matches!(scope, Scope::Save) {
                "章程默认"
            } else {
                "未覆盖"
            }
        )
    };
    log_line(save_dir, &line)?;
    Ok(vec![line])
}

fn log_line(save_dir: &Path, line: &str) -> Result<()> {
    if let Some(log) = save::latest_log(save_dir) {
        append(
            &log,
            &format!("- [{}] {line}", chrono::Local::now().format("%H:%M")),
        )?;
    }
    Ok(())
}

pub fn run_automation(root: &Path, save_dir: &Path, cmd: AutomationCmd) -> Result<()> {
    match cmd {
        AutomationCmd::Show { scene, encounter } => {
            for line in automation_lines(save_dir, scene.as_deref(), encounter.as_deref())? {
                println!("{line}");
            }
        }
        AutomationCmd::Set {
            category,
            level,
            scene,
            encounter,
            reason,
        } => {
            for line in set_automation(
                root,
                save_dir,
                &category,
                &level,
                scene.as_deref(),
                encounter.as_deref(),
                &reason,
            )? {
                println!("{line}");
            }
        }
        AutomationCmd::Reset {
            category,
            scene,
            encounter,
            reason,
        } => {
            for line in reset_automation(
                root,
                save_dir,
                &category,
                scene.as_deref(),
                encounter.as_deref(),
                &reason,
            )? {
                println!("{line}");
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Rule hardness switches (Phase D2: tactical | narrative)
// ---------------------------------------------------------------------------

/// `talkdnd settings hardness show|set|reset`.
#[derive(Subcommand, Clone)]
pub enum HardnessCmd {
    /// Show save default and overrides, or the effective tier for a context
    Show {
        /// Scene id for the effective tier
        #[arg(long)]
        scene: Option<String>,
        /// Encounter id for the effective tier
        #[arg(long)]
        encounter: Option<String>,
    },
    /// Set rule hardness tier at the save/scene/encounter scope
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Set {
        /// tactical | narrative
        tier: String,
        /// Override this scene id (from the save or its adventure combat data)
        #[arg(long)]
        scene: Option<String>,
        /// Override this encounter id (from the save or its adventure combat data)
        #[arg(long)]
        encounter: Option<String>,
        /// Why the setting changes (required; written to the session log)
        #[arg(long)]
        reason: String,
    },
    /// Reset rule hardness at the save/scene/encounter scope
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Reset {
        /// Reset the scene override for this id
        #[arg(long)]
        scene: Option<String>,
        /// Reset the encounter override for this id
        #[arg(long)]
        encounter: Option<String>,
        /// Why the setting changes (required; written to the session log)
        #[arg(long)]
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedHardness {
    pub tier: HardnessTier,
    pub source: Source,
}

/// Effective rule hardness tier for one context (encounter > scene > save default).
pub fn resolve_hardness(
    settings: &Settings,
    scene: Option<&str>,
    encounter: Option<&str>,
    encounter_scene: Option<&str>,
) -> ResolvedHardness {
    let linked_scene = encounter_scene.or(scene);
    if let Some(id) = encounter {
        if let Some(tier) = settings.hardness.encounters.get(id) {
            return ResolvedHardness {
                tier: *tier,
                source: Source::Encounter(id.to_string()),
            };
        }
    }
    if let Some(id) = linked_scene {
        if let Some(tier) = settings.hardness.scenes.get(id) {
            return ResolvedHardness {
                tier: *tier,
                source: Source::Scene(id.to_string()),
            };
        }
    }
    ResolvedHardness {
        tier: settings.hardness.default,
        source: Source::SaveDefault,
    }
}

/// One deterministic line for `talkdnd start` digest and bare `settings`.
pub fn hardness_digest(save_dir: &Path) -> Result<String> {
    let meta = migrate::load(save_dir)?.unwrap_or_default();
    let known = known_ids(save_dir);
    let scene = progress::scene(save_dir).map(|label| known.scene_for_label(&label));
    let resolved = resolve_hardness(&meta.settings, scene.as_deref(), None, None);
    let scenes = meta.settings.hardness.scenes.len();
    let encounters = meta.settings.hardness.encounters.len();
    if scenes == 0 && encounters == 0 {
        return Ok(format!("{}（{}）", resolved.tier, resolved.tier.zh()));
    }
    Ok(format!(
        "{}（{}）{}；覆盖：场景 {}、遭遇 {}（`talkdnd settings hardness` 查看来源）",
        resolved.tier,
        resolved.tier.zh(),
        resolved.source.short(),
        scenes,
        encounters
    ))
}

/// `settings hardness show` lines.
pub fn hardness_lines(
    save_dir: &Path,
    scene: Option<&str>,
    encounter: Option<&str>,
) -> Result<Vec<String>> {
    let Some(meta) = migrate::load(save_dir)? else {
        bail!("{}: save-meta.yaml is missing", save_dir.display());
    };
    let hardness = &meta.settings.hardness;
    let mut out =
        vec!["规则硬度（settings.hardness v1；解析顺序：遭遇 > 场景 > 存档默认）".to_string()];
    if scene.is_some() || encounter.is_some() {
        let known = known_ids(save_dir);
        let scene = scene.map(str::trim).filter(|s| !s.is_empty());
        let encounter = encounter.map(str::trim).filter(|s| !s.is_empty());
        if let Some(id) = scene {
            check_id("场景", id)?;
            if !known.scenes.contains(id) {
                bail!("{}", unknown_scene(id, &known));
            }
        }
        if let Some(id) = encounter {
            if check_id("遭遇", id).is_err() || !known.encounters.contains_key(id) {
                bail!("{}", unknown_encounter(id, &known));
            }
        }
        let linked_scene = encounter
            .and_then(|id| known.encounters.get(id).and_then(|s| s.as_deref()))
            .or(scene);
        let resolved = resolve_hardness(&meta.settings, scene, encounter, linked_scene);
        out.push(format!(
            "- 生效档位：{}（{}） — 来源：{}（{}）",
            resolved.tier,
            resolved.tier.zh(),
            resolved.source.describe(),
            resolved.tier.note()
        ));
        return Ok(out);
    }
    out.push(format!(
        "- 存档默认：{}（{}） — {}",
        hardness.default,
        hardness.default.zh(),
        hardness.default.note()
    ));
    out.push(if hardness.scenes.is_empty() {
        "场景覆盖：无".to_string()
    } else {
        let mut lines = vec!["场景覆盖：".to_string()];
        for (id, tier) in &hardness.scenes {
            lines.push(format!("- {id}：{tier}（{}）", tier.zh()));
        }
        lines.join("\n")
    });
    out.push(if hardness.encounters.is_empty() {
        "遭遇覆盖：无".to_string()
    } else {
        let mut lines = vec!["遭遇覆盖：".to_string()];
        for (id, tier) in &hardness.encounters {
            lines.push(format!("- {id}：{tier}（{}）", tier.zh()));
        }
        lines.join("\n")
    });
    Ok(out)
}

pub fn set_hardness(
    root: &Path,
    save_dir: &Path,
    tier: &str,
    scene: Option<&str>,
    encounter: Option<&str>,
    reason: &str,
) -> Result<Vec<String>> {
    let tier = HardnessTier::parse(tier)?;
    let reason = audit_reason(reason)?;
    let scope = scope(scene, encounter)?;
    require_known(save_dir, &scope)?;

    migrate::ensure(save_dir, root, false)?;
    let Some(mut meta) = migrate::load(save_dir)? else {
        bail!("{}: save-meta.yaml is missing", save_dir.display());
    };
    let old = match &scope {
        Scope::Save => Some(meta.settings.hardness.default),
        Scope::Scene(id) => meta.settings.hardness.scenes.get(id).copied(),
        Scope::Encounter(id) => meta.settings.hardness.encounters.get(id).copied(),
    };
    if old == Some(tier) {
        return Ok(vec![format!(
            "规则硬度（{}）已是 {tier}（{}）；未改动、未记日志",
            scope.describe(),
            tier.zh()
        )]);
    }
    let old_text = old.map_or_else(|| "未覆盖".to_string(), |t| t.to_string());
    match &scope {
        Scope::Save => {
            meta.settings.hardness.default = tier;
        }
        Scope::Scene(id) => {
            meta.settings.hardness.scenes.insert(id.clone(), tier);
        }
        Scope::Encounter(id) => {
            meta.settings.hardness.encounters.insert(id.clone(), tier);
        }
    }
    meta.settings.hardness.check()?;
    migrate::write_meta(save_dir, &meta)?;
    sync_combat_options(save_dir, &meta.settings)?;
    let line = format!(
        "规则硬度（{}）：{old_text} → {tier}（{}）（{reason}）",
        scope.describe(),
        tier.zh()
    );
    log_line(save_dir, &line)?;
    Ok(vec![line])
}

pub fn reset_hardness(
    root: &Path,
    save_dir: &Path,
    scene: Option<&str>,
    encounter: Option<&str>,
    reason: &str,
) -> Result<Vec<String>> {
    let reason = audit_reason(reason)?;
    let scope = scope(scene, encounter)?;
    require_known(save_dir, &scope)?;

    migrate::ensure(save_dir, root, false)?;
    let Some(mut meta) = migrate::load(save_dir)? else {
        bail!("{}: save-meta.yaml is missing", save_dir.display());
    };
    let old = match &scope {
        Scope::Save => {
            let prev = meta.settings.hardness.default;
            if prev == HardnessTier::Tactical {
                None
            } else {
                meta.settings.hardness.default = HardnessTier::Tactical;
                Some(prev)
            }
        }
        Scope::Scene(id) => meta.settings.hardness.scenes.remove(id),
        Scope::Encounter(id) => meta.settings.hardness.encounters.remove(id),
    };
    let Some(old) = old else {
        return Ok(vec![if matches!(scope, Scope::Save) {
            format!(
                "规则硬度（{}）已是默认 tactical（重战术）；未改动、未记日志",
                scope.describe()
            )
        } else {
            format!(
                "规则硬度（{}）没有可重置的覆盖；未改动、未记日志",
                scope.describe()
            )
        }]);
    };
    meta.settings.hardness.check()?;
    migrate::write_meta(save_dir, &meta)?;
    sync_combat_options(save_dir, &meta.settings)?;
    let target = if matches!(scope, Scope::Save) {
        "tactical（默认）"
    } else {
        "未覆盖"
    };
    let line = format!(
        "规则硬度（{}）：{old} → {target}（{reason}）",
        scope.describe()
    );
    log_line(save_dir, &line)?;
    Ok(vec![line])
}

pub fn run_hardness(root: &Path, save_dir: &Path, cmd: HardnessCmd) -> Result<()> {
    match cmd {
        HardnessCmd::Show { scene, encounter } => {
            for line in hardness_lines(save_dir, scene.as_deref(), encounter.as_deref())? {
                println!("{line}");
            }
        }
        HardnessCmd::Set {
            tier,
            scene,
            encounter,
            reason,
        } => {
            for line in set_hardness(
                root,
                save_dir,
                &tier,
                scene.as_deref(),
                encounter.as_deref(),
                &reason,
            )? {
                println!("{line}");
            }
        }
        HardnessCmd::Reset {
            scene,
            encounter,
            reason,
        } => {
            for line in reset_hardness(
                root,
                save_dir,
                scene.as_deref(),
                encounter.as_deref(),
                &reason,
            )? {
                println!("{line}");
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// World-tone guardrails (Phase E1: magic | tech | style | boundaries)
// ---------------------------------------------------------------------------

/// `talkdnd settings tone show|set|boundary`.
#[derive(Subcommand, Clone)]
pub enum ToneCmd {
    /// Show world-tone guardrails (magic, tech, style, boundaries)
    Show,
    /// Set a world-tone guardrail field (`magic` | `tech` | `style`)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Set {
        /// magic | tech | style
        field: String,
        /// low|standard|high (magic), medieval|renaissance|magitech|steampunk (tech), heroic|gritty|intrigue|exploration|horror|sandbox (style)
        value: String,
        /// Why the setting changes (required; written to the session log)
        #[arg(long)]
        reason: String,
    },
    /// Add or remove an explicit world-tone boundary rule
    Boundary {
        #[command(subcommand)]
        cmd: ToneBoundaryCmd,
    },
}

#[derive(Subcommand, Clone)]
pub enum ToneBoundaryCmd {
    /// Add an explicit world-tone boundary rule
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Add {
        /// Boundary rule text (e.g. "无现代热兵器与核物理")
        rule: Vec<String>,
        /// Why the boundary is added (required; written to the session log)
        #[arg(long)]
        reason: String,
    },
    /// Remove an explicit world-tone boundary rule
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Remove {
        /// Exact boundary rule text to remove
        rule: Vec<String>,
        /// Why the boundary is removed (required; written to the session log)
        #[arg(long)]
        reason: String,
    },
}

/// One deterministic line for bare `settings`.
pub fn tone_digest(save_dir: &Path) -> Result<String> {
    let meta = migrate::load(save_dir)?.unwrap_or_default();
    Ok(format!(
        "{}（`talkdnd settings tone` 查看护栏）",
        meta.settings.tone.describe()
    ))
}

/// Compact digest line for `talkdnd start` only when the save has customized
/// world-tone guardrails (keeps default `digest.md` within its byte budget).
pub fn tone_digest_if_custom(save_dir: &Path) -> Result<Option<String>> {
    let meta = migrate::load(save_dir)?.unwrap_or_default();
    if meta.settings.tone == Tone::default() {
        return Ok(None);
    }
    Ok(Some(format!(
        "{}（`talkdnd settings tone` 查看护栏）",
        meta.settings.tone.describe()
    )))
}

/// `settings tone show` lines.
pub fn tone_lines(save_dir: &Path) -> Result<Vec<String>> {
    let tone = migrate::load(save_dir)?
        .map(|m| m.settings.tone)
        .unwrap_or_default();
    let mut out = vec!["战役基调护栏（settings.tone v1）".to_string()];
    out.push(format!(
        "- magic（魔力等级）：{}（{}）",
        tone.magic,
        tone.magic.zh()
    ));
    out.push(format!(
        "- tech（科技上限）：{}（{}）",
        tone.tech,
        tone.tech.zh()
    ));
    out.push(format!(
        "- style（战役风格）：{}（{}）",
        tone.style,
        tone.style.zh()
    ));
    if tone.boundaries.is_empty() {
        out.push(
            "硬性护栏：无（`talkdnd settings tone boundary add \"<规则>\" --reason ...` 添加）"
                .to_string(),
        );
    } else {
        out.push(format!("硬性护栏（{} 条）：", tone.boundaries.len()));
        for (i, rule) in tone.boundaries.iter().enumerate() {
            out.push(format!("  {}. {rule}", i + 1));
        }
    }
    Ok(out)
}

pub fn set_tone(
    root: &Path,
    save_dir: &Path,
    field: &str,
    value: &str,
    reason: &str,
) -> Result<Vec<String>> {
    let reason = audit_reason(reason)?;
    let field = field.trim().to_ascii_lowercase();
    migrate::ensure(save_dir, root, false)?;
    let Some(mut meta) = migrate::load(save_dir)? else {
        bail!("{}: save-meta.yaml is missing", save_dir.display());
    };
    let (label, old_text, new_text, changed) = match field.as_str() {
        "magic" => {
            let parsed = MagicLevel::parse(value)?;
            let old = meta.settings.tone.magic;
            meta.settings.tone.magic = parsed;
            (
                "magic（魔力等级）",
                format!("{old}（{}）", old.zh()),
                format!("{parsed}（{}）", parsed.zh()),
                old != parsed,
            )
        }
        "tech" => {
            let parsed = TechLevel::parse(value)?;
            let old = meta.settings.tone.tech;
            meta.settings.tone.tech = parsed;
            (
                "tech（科技上限）",
                format!("{old}（{}）", old.zh()),
                format!("{parsed}（{}）", parsed.zh()),
                old != parsed,
            )
        }
        "style" => {
            let parsed = CampaignStyle::parse(value)?;
            let old = meta.settings.tone.style;
            meta.settings.tone.style = parsed;
            (
                "style（战役风格）",
                format!("{old}（{}）", old.zh()),
                format!("{parsed}（{}）", parsed.zh()),
                old != parsed,
            )
        }
        other => bail!("战役基调字段只能是 magic、tech、style（收到 `{other}`）；存档未改动"),
    };
    if !changed {
        return Ok(vec![format!(
            "战役基调 {label} 已是 {new_text}；未改动、未记日志"
        )]);
    }
    meta.settings.tone.check()?;
    migrate::write_meta(save_dir, &meta)?;
    let line = format!("战役基调 {label}：{old_text} → {new_text}（{reason}）");
    log_line(save_dir, &line)?;
    Ok(vec![line])
}

pub fn add_tone_boundary(
    root: &Path,
    save_dir: &Path,
    rule: &str,
    reason: &str,
) -> Result<Vec<String>> {
    let reason = audit_reason(reason)?;
    let rule = rule.trim();
    if rule.is_empty() {
        bail!("护栏规则不能为空；存档未改动");
    }
    migrate::ensure(save_dir, root, false)?;
    let Some(mut meta) = migrate::load(save_dir)? else {
        bail!("{}: save-meta.yaml is missing", save_dir.display());
    };
    if meta.settings.tone.boundaries.iter().any(|r| r == rule) {
        return Ok(vec![format!(
            "战役基调护栏已包含「{rule}」；未改动、未记日志"
        )]);
    }
    if meta.settings.tone.boundaries.len() >= Tone::MAX_BOUNDARIES {
        bail!("护栏最多 {} 条；请先移除旧条目再添加", Tone::MAX_BOUNDARIES);
    }
    meta.settings.tone.boundaries.push(rule.to_string());
    meta.settings.tone.check()?;
    migrate::write_meta(save_dir, &meta)?;
    let line = format!("战役基调护栏新增：「{rule}」（{reason}）");
    log_line(save_dir, &line)?;
    Ok(vec![line])
}

pub fn remove_tone_boundary(
    root: &Path,
    save_dir: &Path,
    rule: &str,
    reason: &str,
) -> Result<Vec<String>> {
    let reason = audit_reason(reason)?;
    let rule = rule.trim();
    if rule.is_empty() {
        bail!("要移除的护栏规则不能为空；存档未改动");
    }
    migrate::ensure(save_dir, root, false)?;
    let Some(mut meta) = migrate::load(save_dir)? else {
        bail!("{}: save-meta.yaml is missing", save_dir.display());
    };
    let before = meta.settings.tone.boundaries.len();
    meta.settings.tone.boundaries.retain(|r| r != rule);
    if meta.settings.tone.boundaries.len() == before {
        bail!("未找到战役基调护栏「{rule}」；存档未改动");
    }
    meta.settings.tone.check()?;
    migrate::write_meta(save_dir, &meta)?;
    let line = format!("战役基调护栏移除：「{rule}」（{reason}）");
    log_line(save_dir, &line)?;
    Ok(vec![line])
}

pub fn run_tone(root: &Path, save_dir: &Path, cmd: ToneCmd) -> Result<()> {
    let lines = match cmd {
        ToneCmd::Show => tone_lines(save_dir)?,
        ToneCmd::Set {
            field,
            value,
            reason,
        } => set_tone(root, save_dir, &field, &value, &reason)?,
        ToneCmd::Boundary { cmd } => match cmd {
            ToneBoundaryCmd::Add { rule, reason } => {
                add_tone_boundary(root, save_dir, &rule.join(" "), &reason)?
            }
            ToneBoundaryCmd::Remove { rule, reason } => {
                remove_tone_boundary(root, save_dir, &rule.join(" "), &reason)?
            }
        },
    };
    for line in lines {
        println!("{line}");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// DMG Optional Rules toggles (Phase G1: flanking, massive_damage, morale, spell_points)
// ---------------------------------------------------------------------------

/// `talkdnd settings optional-rules [--flanking on|off] [--massive-damage on|off] [--morale on|off] [--spell-points on|off] [--json]`.
#[derive(clap::Args, Clone, Debug, Default)]
pub struct OptionalRulesArgs {
    /// Flanking optional rule (`on` | `off`)
    #[arg(long)]
    pub flanking: Option<String>,
    /// Massive damage optional rule (`on` | `off`)
    #[arg(long = "massive-damage")]
    pub massive_damage: Option<String>,
    /// Morale optional rule (`on` | `off`)
    #[arg(long)]
    pub morale: Option<String>,
    /// Spell points optional rule (`on` | `off`)
    #[arg(long = "spell-points")]
    pub spell_points: Option<String>,
    /// Output machine-readable JSON
    #[arg(long)]
    pub json: bool,
}

impl OptionalRulesArgs {
    pub fn has_writes(&self) -> bool {
        self.flanking.is_some()
            || self.massive_damage.is_some()
            || self.morale.is_some()
            || self.spell_points.is_some()
    }
}

fn parse_toggle(flag: &str, value: &str) -> Result<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "开" => Ok(true),
        "off" | "false" | "关" => Ok(false),
        other => bail!("{flag} 只能是 on 或 off（收到 `{other}`）；存档未改动"),
    }
}

fn on_off(v: bool) -> &'static str {
    if v {
        "on（开）"
    } else {
        "off（关）"
    }
}

/// One deterministic line for bare `settings`.
pub fn optional_rules_digest(save_dir: &Path) -> Result<String> {
    let rules = migrate::load(save_dir)?
        .map(|m| m.settings.optional_rules)
        .unwrap_or_default();
    match rules.describe_enabled() {
        Some(list) => Ok(format!(
            "已启用 {list}（`talkdnd settings optional-rules` 查看或切换）"
        )),
        None => Ok("全部关闭（默认；`talkdnd settings optional-rules` 查看或切换）".to_string()),
    }
}

/// Compact digest line for `talkdnd start` only when at least one optional rule
/// is enabled (omitted when all are default `false` so `digest.md` stays compact).
pub fn optional_rules_digest_if_custom(save_dir: &Path) -> Result<Option<String>> {
    let rules = migrate::load(save_dir)?
        .map(|m| m.settings.optional_rules)
        .unwrap_or_default();
    Ok(rules
        .describe_enabled()
        .map(|list| format!("已启用 {list}（`talkdnd settings optional-rules` 查看或切换）")))
}

pub fn optional_rules_lines(rules: &OptionalRules) -> Vec<String> {
    vec![
        "DMG 可选规则开关（settings.optional_rules；默认全关）".to_string(),
        format!("- flanking（夹击）：{}", on_off(rules.flanking)),
        format!(
            "- massive_damage（巨额伤害）：{}",
            on_off(rules.massive_damage)
        ),
        format!("- morale（士气）：{}", on_off(rules.morale)),
        format!("- spell_points（法术点数）：{}", on_off(rules.spell_points)),
    ]
}

pub fn set_optional_rules(
    root: &Path,
    save_dir: &Path,
    args: &OptionalRulesArgs,
) -> Result<(OptionalRules, Vec<String>)> {
    // Parse all flags before touching disk so invalid inputs fail closed.
    let flanking = args
        .flanking
        .as_deref()
        .map(|v| parse_toggle("--flanking", v))
        .transpose()?;
    let massive_damage = args
        .massive_damage
        .as_deref()
        .map(|v| parse_toggle("--massive-damage", v))
        .transpose()?;
    let morale = args
        .morale
        .as_deref()
        .map(|v| parse_toggle("--morale", v))
        .transpose()?;
    let spell_points = args
        .spell_points
        .as_deref()
        .map(|v| parse_toggle("--spell-points", v))
        .transpose()?;

    migrate::ensure(save_dir, root, false)?;
    let Some(mut meta) = migrate::load(save_dir)? else {
        bail!("{}: save-meta.yaml is missing", save_dir.display());
    };
    let mut changes = Vec::new();
    let mut apply = |name: &str, slot: &mut bool, next: Option<bool>| {
        if let Some(v) = next {
            if *slot != v {
                changes.push(format!("{name}: {} → {}", on_off(*slot), on_off(v)));
                *slot = v;
            }
        }
    };
    apply(
        "flanking",
        &mut meta.settings.optional_rules.flanking,
        flanking,
    );
    apply(
        "massive_damage",
        &mut meta.settings.optional_rules.massive_damage,
        massive_damage,
    );
    apply("morale", &mut meta.settings.optional_rules.morale, morale);
    apply(
        "spell_points",
        &mut meta.settings.optional_rules.spell_points,
        spell_points,
    );

    if changes.is_empty() {
        return Ok((
            meta.settings.optional_rules,
            vec!["DMG 可选规则已是目标状态；未改动、未记日志".to_string()],
        ));
    }
    migrate::write_meta(save_dir, &meta)?;
    sync_combat_options(save_dir, &meta.settings)?;
    let line = format!("DMG 可选规则更新：{}", changes.join("；"));
    log_line(save_dir, &line)?;
    Ok((meta.settings.optional_rules, vec![line]))
}

/// Syncs `save-meta.yaml` hardness & optional rules to `<save>/combat/options.yaml`
/// so `combat-sim` can read them without depending on `talkdnd` (Phase H3 Option B).
pub fn sync_combat_options(save_dir: &Path, settings: &Settings) -> Result<()> {
    let combat_dir = save_dir.join("combat");
    let sidecar = combat_sim::state::CombatOptionsSidecar {
        hardness: Some(settings.hardness.default.to_string()),
        hardness_scenes: settings
            .hardness
            .scenes
            .iter()
            .map(|(k, v)| (k.clone(), v.to_string()))
            .collect(),
        hardness_encounters: settings
            .hardness
            .encounters
            .iter()
            .map(|(k, v)| (k.clone(), v.to_string()))
            .collect(),
        optional_rules: combat_sim::state::EncounterOptions {
            flanking: settings.optional_rules.flanking,
            massive_damage: settings.optional_rules.massive_damage,
            morale: settings.optional_rules.morale,
            spell_points: settings.optional_rules.spell_points,
        },
    };
    let path = combat_dir.join(combat_sim::state::COMBAT_OPTIONS_FILE);
    let before = combat_sim::integrity::snapshot(save_dir);
    fs::create_dir_all(&combat_dir)?;
    let yaml = serde_norway::to_string(&sidecar)?;
    combat_sim::fsutil::atomic_write(&path, yaml.as_bytes())?;
    if combat_sim::integrity::load(save_dir)?.is_some() {
        combat_sim::integrity::after_write(save_dir, &before)?;
    }
    Ok(())
}

pub fn run_optional_rules(root: &Path, save_dir: &Path, args: OptionalRulesArgs) -> Result<()> {
    if !args.has_writes() {
        let rules = migrate::load(save_dir)?
            .map(|m| m.settings.optional_rules)
            .unwrap_or_default();
        if args.json {
            println!("{}", serde_json::to_string_pretty(&rules)?);
        } else {
            for line in optional_rules_lines(&rules) {
                println!("{line}");
            }
        }
        return Ok(());
    }
    let (rules, lines) = set_optional_rules(root, save_dir, &args)?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&rules)?);
    } else {
        for line in lines {
            println!("{line}");
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Known scene/encounter ids
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct KnownIds {
    scenes: BTreeSet<String>,
    /// Scene display name -> id, for resolving the free-text `progress.scene`
    /// label to a content id.
    scene_names: BTreeMap<String, String>,
    /// Encounter id -> linked scene id, when the content declares one.
    encounters: BTreeMap<String, Option<String>>,
}

impl KnownIds {
    fn scene_for_label(&self, label: &str) -> String {
        if let Some(id) = self.scene_names.get(label) {
            return id.clone();
        }
        if self.scenes.contains(label) {
            return label.to_string();
        }
        label.to_string()
    }
}

#[derive(Debug, Default, Deserialize)]
struct CombatStateMeta {
    /// Only `scene.id` is kept; every other state field is ignored.
    #[serde(default)]
    scene: Option<StateSceneMeta>,
    #[serde(default)]
    encounter_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct StateSceneMeta {
    #[serde(default)]
    id: Option<String>,
}

/// The only fields read from adventure `combat/` files. Unknown fields
/// (descriptions, member blocks, notes, logs, ...) are consumed but never
/// retained. The `IgnoredAny` markers keep only the presence of the fields
/// needed to tell a single-item scene from a single-item encounter.
#[derive(Debug, Default, Deserialize)]
struct AdventureCombatMeta {
    #[serde(default)]
    scenes: Vec<SceneMeta>,
    #[serde(default)]
    encounters: Vec<EncounterMeta>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    scene: Option<String>,
    #[serde(default)]
    members: Option<IgnoredAny>,
    #[serde(default)]
    zones: Option<IgnoredAny>,
    #[serde(default)]
    mode: Option<IgnoredAny>,
    #[serde(default)]
    light: Option<IgnoredAny>,
}

#[derive(Debug, Default, Deserialize)]
struct SceneMeta {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct EncounterMeta {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    scene: Option<String>,
}

fn known_ids(save_dir: &Path) -> KnownIds {
    let mut known = KnownIds::default();
    if let Some(scene) = progress::scene(save_dir) {
        // The free-text scene label doubles as an id only when it is a valid
        // one; otherwise it can still be resolved through a content name.
        if check_id("场景", &scene).is_ok() {
            known.scenes.insert(scene);
        }
    }
    // Live encounter state files carry the scene id and encounter name. The
    // typed metadata structs read only those two values; the rest of the
    // state file is never materialized as a generic value tree.
    //
    // The id a DM can pass to `--encounter` is the state name used with
    // `combat-sim --state <name>` (the `<name>` in `<name>.state.json`), not
    // the display name inside it: `combat-sim ... quick` writes a display
    // name like "Quick encounter", which is not a legal id. A display name
    // that is itself a legal id stays as an alias so old saves keep working.
    if let Ok(rd) = fs::read_dir(save_dir.join("combat")) {
        let mut files: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with(STATE_SUFFIX))
            })
            .collect();
        files.sort();
        for file in files {
            let state_name = file
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(STATE_SUFFIX));
            let Ok(handle) = fs::File::open(&file) else {
                continue;
            };
            let Ok(meta) = serde_json::from_reader::<_, CombatStateMeta>(BufReader::new(handle))
            else {
                continue;
            };
            let scene_id = meta.scene.as_ref().and_then(|scene| scene.id.clone());
            if let Some(id) = &scene_id {
                known.scenes.insert(id.clone());
            }
            if let Some(id) = state_name.filter(|id| check_id("遭遇", id).is_ok()) {
                known.encounters.insert(id.to_string(), scene_id.clone());
            }
            if let Some(name) = &meta.encounter_name {
                if check_id("遭遇", name).is_ok() {
                    // Never let an alias overwrite a state name registered
                    // above; BTreeMap iteration order is stable for display.
                    known
                        .encounters
                        .entry(name.clone())
                        .or_insert_with(|| scene_id.clone());
                }
            }
        }
    }
    // Adventure combat data named by the save's campaign manifest.
    for dir in adventure_dirs(save_dir) {
        scan_dir(&dir, &mut known);
    }
    known
}

fn adventure_dirs(save_dir: &Path) -> Vec<PathBuf> {
    let combat = save_dir.join("combat");
    let Ok(text) = fs::read_to_string(combat.join("campaign.yaml")) else {
        return Vec::new();
    };
    for line in text.lines() {
        let Some(rest) = line.trim_start().strip_prefix("adventures:") else {
            continue;
        };
        let rest = rest
            .split('#')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches(['[', ']']);
        return rest
            .split(',')
            .map(|s| s.trim().trim_matches(['"', '\'']).to_string())
            .filter(|s| !s.is_empty())
            .map(|s| {
                let p = PathBuf::from(&s);
                if p.is_absolute() {
                    p
                } else {
                    combat.join(p)
                }
            })
            .collect();
    }
    Vec::new()
}

fn scan_dir(dir: &Path, known: &mut KnownIds) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            scan_dir(&path, known);
        } else if path
            .extension()
            .is_some_and(|x| matches!(x.to_str(), Some("yaml" | "yml" | "json")))
        {
            let Ok(handle) = fs::File::open(&path) else {
                continue;
            };
            let Ok(meta) =
                serde_norway::from_reader::<_, AdventureCombatMeta>(BufReader::new(handle))
            else {
                continue;
            };
            apply_adventure_meta(&meta, known);
        }
    }
}

fn apply_adventure_meta(meta: &AdventureCombatMeta, known: &mut KnownIds) {
    for scene in &meta.scenes {
        let Some(id) = &scene.id else {
            continue;
        };
        known.scenes.insert(id.clone());
        if let Some(name) = &scene.name {
            known.scene_names.insert(name.clone(), id.clone());
        }
    }
    for encounter in &meta.encounters {
        let Some(id) = &encounter.id else {
            continue;
        };
        known.encounters.insert(id.clone(), encounter.scene.clone());
    }
    // Single-item files are accepted too (the loader reads them as one item).
    let Some(id) = &meta.id else {
        return;
    };
    if meta.members.is_some() {
        known.encounters.insert(id.clone(), meta.scene.clone());
    } else if meta.zones.is_some() || meta.mode.is_some() || meta.light.is_some() {
        known.scenes.insert(id.clone());
        if let Some(name) = &meta.name {
            known.scene_names.insert(name.clone(), id.clone());
        }
    }
}

/// Used by tests: the effective map with a synthetic context.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrate::{Automation, CHAIN_SCHEMA};

    fn root(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("talkdnd-settings-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(p.join("Saves/2030-01-01-01/Sessions")).unwrap();
        std::fs::write(
            p.join("Saves/2030-01-01-01/Sessions/2030-01-01-session-00.md"),
            "# log\n",
        )
        .unwrap();
        crate::migrate::init(&p.join("Saves/2030-01-01-01")).unwrap();
        p
    }

    #[test]
    fn default_is_on_and_changes_are_logged() {
        let r = root("toggle");
        let save = r.join("Saves/2030-01-01-01");
        assert!(dice_display(&save));
        assert_eq!(migrate::load(&save).unwrap().unwrap().schema, CHAIN_SCHEMA);
        assert!(lines(&save).unwrap()[0].contains("开"));
        let out = set_dice(&r, &save, false, Some("table vote")).unwrap();
        assert!(out[0].contains("关") && out[0].contains("table vote"));
        assert!(!dice_display(&save));
        let log = std::fs::read_to_string(save.join("Sessions/2030-01-01-session-00.md")).unwrap();
        assert!(log.contains("骰子显示：关"), "{log}");
        set_dice(&r, &save, true, None).unwrap();
        assert!(dice_display(&save));
        assert!(parse_dice(Some("on")).unwrap() == Some(true));
        assert!(parse_dice(Some("off")).unwrap() == Some(false));
        assert!(parse_dice(None).unwrap().is_none());
        assert!(parse_dice(Some("maybe")).is_err());
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn precedence_and_player_owned_levels() {
        let mut automation = Automation::default();
        automation
            .scenes
            .insert("s1".into(), BTreeMap::from([("npc".into(), Level::Manual)]));
        automation
            .encounters
            .insert("e1".into(), BTreeMap::from([("npc".into(), Level::Auto)]));
        let settings = Settings {
            automation,
            ..Default::default()
        };
        let resolved = resolve(&settings, Some("s1"), Some("e1"), Some("s1"));
        let npc = resolved.iter().find(|r| r.name == "npc").unwrap();
        assert_eq!(npc.level, Level::Auto);
        assert_eq!(npc.source, Source::Encounter("e1".into()));
        let combat = resolved.iter().find(|r| r.name == "combat").unwrap();
        assert_eq!(combat.source, Source::SaveDefault);

        let mut bad = Automation::default();
        bad.default.insert("player_choice".into(), Level::Auto);
        assert!(bad.check().is_err());
        let mut bad = Automation::default();
        bad.default.insert("bogus".into(), Level::Auto);
        assert!(bad.check().is_err());
        let mut bad = Automation::default();
        bad.scenes.insert(
            "bad id".into(),
            BTreeMap::from([("npc".into(), Level::Auto)]),
        );
        assert!(bad.check().is_err());
    }

    #[test]
    fn hardness_defaults_overrides_and_logging() {
        let r = root("hardness");
        let save = r.join("Saves/2030-01-01-01");
        assert!(hardness_digest(&save).unwrap().contains("tactical"));
        assert!(lines(&save).unwrap().iter().any(|l| l.contains("规则硬度")));

        let out = set_hardness(&r, &save, "narrative", None, None, "story-first night").unwrap();
        assert!(out[0].contains("tactical → narrative"));
        assert!(hardness_digest(&save).unwrap().contains("narrative"));
        let log = std::fs::read_to_string(save.join("Sessions/2030-01-01-session-00.md")).unwrap();
        assert!(
            log.contains("规则硬度（存档默认）：tactical → narrative"),
            "{log}"
        );

        // Setting same value is a no-op.
        let noop = set_hardness(&r, &save, "narrative", None, None, "repeat").unwrap();
        assert!(noop[0].contains("未改动"));

        // Reset back to tactical.
        let reset = reset_hardness(&r, &save, None, None, "boss fight").unwrap();
        assert!(reset[0].contains("narrative → tactical"));
        assert!(hardness_digest(&save).unwrap().contains("tactical"));

        // Precedence check: encounter > scene > save default.
        let mut settings = Settings::default();
        settings.hardness.default = HardnessTier::Tactical;
        settings
            .hardness
            .scenes
            .insert("s1".into(), HardnessTier::Narrative);
        settings
            .hardness
            .encounters
            .insert("e1".into(), HardnessTier::Tactical);
        let r_scene = resolve_hardness(&settings, Some("s1"), None, None);
        assert_eq!(r_scene.tier, HardnessTier::Narrative);
        assert_eq!(r_scene.source, Source::Scene("s1".into()));
        let r_enc = resolve_hardness(&settings, Some("s1"), Some("e1"), Some("s1"));
        assert_eq!(r_enc.tier, HardnessTier::Tactical);
        assert_eq!(r_enc.source, Source::Encounter("e1".into()));

        // Invalid tier fails closed.
        assert!(set_hardness(&r, &save, "cinematic", None, None, "bad").is_err());
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn tone_guardrails_and_boundaries_roundtrip() {
        let r = root("tone");
        let save = r.join("Saves/2030-01-01-01");
        assert!(tone_digest(&save).unwrap().contains("magic=standard"));
        assert!(lines(&save).unwrap().iter().any(|l| l.contains("战役基调")));

        let out = set_tone(&r, &save, "magic", "low", "低魔边境").unwrap();
        assert!(out[0].contains("standard（标准魔力） → low（低魔）"));
        let out = set_tone(&r, &save, "style", "sandbox", "自由探索").unwrap();
        assert!(out[0].contains("heroic（英雄奇幻） → sandbox（局势沙盒）"));

        let added = add_tone_boundary(&r, &save, "无现代热兵器与核物理", "开局护栏").unwrap();
        assert!(added[0].contains("护栏新增"));
        assert!(tone_digest(&save).unwrap().contains("护栏 1 条"));

        // Duplicate boundary is a no-op.
        let dup = add_tone_boundary(&r, &save, "无现代热兵器与核物理", "重复").unwrap();
        assert!(dup[0].contains("未改动"));

        let removed = remove_tone_boundary(&r, &save, "无现代热兵器与核物理", "调整").unwrap();
        assert!(removed[0].contains("护栏移除"));
        assert!(!tone_digest(&save).unwrap().contains("护栏 1 条"));

        // Invalid field/value fails closed.
        assert!(set_tone(&r, &save, "magic", "ultra", "bad").is_err());
        assert!(set_tone(&r, &save, "unknown", "low", "bad").is_err());
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn optional_rules_defaults_toggles_and_backward_compat() {
        let r = root("optional-rules");
        let save = r.join("Saves/2030-01-01-01");

        // Default: all off, omitted from start digest.
        assert_eq!(get(&save).optional_rules, OptionalRules::default());
        assert!(!get(&save).optional_rules.flanking);
        assert!(!get(&save).optional_rules.massive_damage);
        assert!(!get(&save).optional_rules.morale);
        assert!(!get(&save).optional_rules.spell_points);
        assert!(optional_rules_digest_if_custom(&save).unwrap().is_none());
        assert!(lines(&save).unwrap().iter().any(|l| l.contains("可选规则")));

        // Toggle flanking and morale on.
        let (rules, out) = set_optional_rules(
            &r,
            &save,
            &OptionalRulesArgs {
                flanking: Some("on".into()),
                morale: Some("on".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(rules.flanking);
        assert!(!rules.massive_damage);
        assert!(rules.morale);
        assert!(!rules.spell_points);
        assert!(out[0].contains("flanking") && out[0].contains("morale"));
        let digest = optional_rules_digest_if_custom(&save).unwrap().unwrap();
        assert!(digest.contains("flanking") && digest.contains("morale"));
        let log = std::fs::read_to_string(save.join("Sessions/2030-01-01-session-00.md")).unwrap();
        assert!(log.contains("DMG 可选规则更新"), "{log}");

        // Toggle massive_damage and spell_points on, flanking off.
        let (rules, _) = set_optional_rules(
            &r,
            &save,
            &OptionalRulesArgs {
                flanking: Some("off".into()),
                massive_damage: Some("on".into()),
                spell_points: Some("on".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!rules.flanking);
        assert!(rules.massive_damage);
        assert!(rules.morale);
        assert!(rules.spell_points);

        // Invalid toggle fails closed without mutating disk.
        assert!(set_optional_rules(
            &r,
            &save,
            &OptionalRulesArgs {
                flanking: Some("maybe".into()),
                ..Default::default()
            },
        )
        .is_err());
        assert!(!get(&save).optional_rules.flanking);

        // Toggle all back off -> digest returns None.
        set_optional_rules(
            &r,
            &save,
            &OptionalRulesArgs {
                massive_damage: Some("off".into()),
                morale: Some("off".into()),
                spell_points: Some("off".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(get(&save).optional_rules, OptionalRules::default());
        assert!(optional_rules_digest_if_custom(&save).unwrap().is_none());

        // Backward-compatible deserialization of legacy settings YAML without optional_rules.
        let legacy: Settings = serde_norway::from_str("dice_display: true\n").unwrap();
        assert_eq!(legacy.optional_rules, OptionalRules::default());

        // Verify combat/options.yaml sidecar syncs hardness & optional rules cleanly.
        set_hardness(&r, &save, "narrative", None, None, "sidecar test").unwrap();
        set_optional_rules(
            &r,
            &save,
            &OptionalRulesArgs {
                flanking: Some("on".into()),
                morale: Some("on".into()),
                spell_points: Some("on".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let sidecar = combat_sim::state::CombatOptionsSidecar::load(
            &save
                .join("combat")
                .join(combat_sim::state::COMBAT_OPTIONS_FILE),
        )
        .unwrap()
        .expect("combat/options.yaml should be written");
        assert_eq!(sidecar.hardness.as_deref(), Some("narrative"));
        assert!(sidecar.optional_rules.flanking);
        assert!(!sidecar.optional_rules.massive_damage);
        assert!(sidecar.optional_rules.morale);
        assert!(sidecar.optional_rules.spell_points);

        let _ = std::fs::remove_dir_all(&r);
    }
}
