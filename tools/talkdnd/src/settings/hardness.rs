use super::automation::{
    audit_reason, require_known, scope, unknown_encounter, unknown_scene, Scope, Source,
};
use super::known_ids::known_ids;
use super::log_line;
use super::optional_rules::sync_combat_options;
use crate::migrate::{self, check_id, HardnessTier, Settings};
use crate::progress;
use anyhow::{bail, Result};
use clap::Subcommand;
use std::path::Path;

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
