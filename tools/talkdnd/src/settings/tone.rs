use super::automation::audit_reason;
use super::log_line;
use crate::migrate::{self, CampaignStyle, MagicLevel, TechLevel, Tone};
use anyhow::{bail, Result};
use clap::Subcommand;
use std::path::Path;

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
