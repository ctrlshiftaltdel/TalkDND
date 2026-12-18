use super::known_ids::{known_ids, KnownIds};
use super::log_line;
use crate::migrate::{self, automation_category, check_id, Level, Settings, AUTOMATION_CATEGORIES};
use crate::progress;
use anyhow::{bail, Result};
use clap::Subcommand;
use std::collections::BTreeMap;
use std::path::Path;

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

    pub(super) fn short(&self) -> String {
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
pub(super) enum Scope {
    Save,
    Scene(String),
    Encounter(String),
}

impl Scope {
    pub(super) fn describe(&self) -> String {
        match self {
            Self::Save => "存档默认".to_string(),
            Self::Scene(id) => format!("场景 {id}"),
            Self::Encounter(id) => format!("遭遇 {id}"),
        }
    }
}

pub(super) fn scope(scene: Option<&str>, encounter: Option<&str>) -> Result<Scope> {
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

pub(super) fn audit_reason(reason: &str) -> Result<&str> {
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
pub(super) fn require_known(save_dir: &Path, scope: &Scope) -> Result<()> {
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

pub(super) fn unknown_scene(id: &str, known: &KnownIds) -> String {
    let list = if known.scenes.is_empty() {
        "（没有已知场景；先运行 `talkdnd scene` 或让冒险内容加载场景）".to_string()
    } else {
        known.scenes.iter().cloned().collect::<Vec<_>>().join("、")
    };
    format!("未知场景 id `{id}`；已知场景：{list}；存档未改动")
}

pub(super) fn unknown_encounter(id: &str, known: &KnownIds) -> String {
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
