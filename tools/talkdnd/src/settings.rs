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

mod automation;
mod hardness;
mod known_ids;
mod optional_rules;
#[cfg(test)]
mod tests;
mod tone;

pub use automation::{
    automation_digest, automation_lines, reset_automation, resolve, run_automation, set_automation,
    AutomationCmd, Resolved, Source,
};
pub use hardness::{
    hardness_digest, hardness_lines, reset_hardness, resolve_hardness, run_hardness, set_hardness,
    HardnessCmd, ResolvedHardness,
};
pub use optional_rules::{
    optional_rules_digest, optional_rules_digest_if_custom, optional_rules_lines,
    run_optional_rules, set_optional_rules, sync_combat_options, OptionalRulesArgs,
};
pub use tone::{
    add_tone_boundary, remove_tone_boundary, run_tone, set_tone, tone_digest,
    tone_digest_if_custom, tone_lines, ToneBoundaryCmd, ToneCmd,
};

use crate::migrate::{self, Settings};
use crate::{save, save::append};
use anyhow::{bail, Result};
use std::path::Path;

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

pub(super) fn log_line(save_dir: &Path, line: &str) -> Result<()> {
    if let Some(log) = save::latest_log(save_dir) {
        append(
            &log,
            &format!("- [{}] {line}", chrono::Local::now().format("%H:%M")),
        )?;
    }
    Ok(())
}
