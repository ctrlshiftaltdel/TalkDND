use super::log_line;
use crate::migrate::{self, OptionalRules, Settings};
use anyhow::{bail, Result};
use std::fs;
use std::path::Path;

// DMG Optional Rules toggles (Phase G1: flanking, massive_damage, morale, spell_points)
// ---------------------------------------------------------------------------

/// `talkdnd settings optional-rules [--flanking on|off] [--massive-damage on|off] [--morale on|off] [--spell-points on|off] [--encumbrance on|off] [--json]`.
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
    /// Encumbrance optional rule (`on` | `off`; off by default)
    #[arg(long)]
    pub encumbrance: Option<String>,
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
            || self.encumbrance.is_some()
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
        format!("- encumbrance（负重）：{}", on_off(rules.encumbrance)),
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
    let encumbrance = args
        .encumbrance
        .as_deref()
        .map(|v| parse_toggle("--encumbrance", v))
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
    apply(
        "encumbrance",
        &mut meta.settings.optional_rules.encumbrance,
        encumbrance,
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
            encumbrance: settings.optional_rules.encumbrance,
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
