//! `talkdnd check`: ability checks, skill checks, tool checks and saving
//! throws outside combat, with the modifier read from the character sheet's
//! combat block.

use crate::data::{self, ABILITIES};
use crate::save;
use anyhow::{anyhow, bail, Result};
use combat_sim::dice::{DiceRng, RollMode};
use combat_sim::roll::roll_command;
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Sheet {
    pub id: String,
    pub name: String,
    pub file: PathBuf,
    pub block: serde_norway::Value,
}

fn sheets_in(save: &Path, dir: &str) -> Vec<Sheet> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(save.join(dir)) else {
        return out;
    };
    let mut files: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    files.sort();
    for f in files {
        let Ok(text) = fs::read_to_string(&f) else {
            continue;
        };
        let Some(block) = crate::start::combat_block(&text) else {
            continue;
        };
        let s = |k: &str| {
            block
                .get(k)
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string()
        };
        out.push(Sheet {
            id: s("id"),
            name: s("name"),
            file: f,
            block,
        });
    }
    out
}

pub fn sheets(save: &Path) -> Vec<Sheet> {
    let mut out = sheets_in(save, "Characters");
    out.extend(sheets_in(save, "NPCs"));
    out
}

/// Resolve party members for group checks and passive summaries.
///
/// When `characters` is specified (comma-separated ids/names), resolves each
/// from `Characters/` and `NPCs/` while preserving order and deduplicating.
/// Otherwise resolves active party members from `Characters/` (filtered by
/// `combat/campaign.yaml`'s `party:` list when present and non-empty).
pub fn party_sheets(save_dir: &Path, characters: Option<&str>) -> Result<Vec<Sheet>> {
    if let Some(raw) = characters {
        let tokens: Vec<&str> = raw
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .collect();
        if tokens.is_empty() {
            bail!("--characters 不能为空");
        }
        let all = sheets(save_dir);
        let mut selected = Vec::with_capacity(tokens.len());
        let mut seen = HashSet::new();
        for token in tokens {
            let s = find(&all, token)?;
            if seen.insert(s.id.to_ascii_lowercase()) {
                selected.push(s.clone());
            }
        }
        return Ok(selected);
    }

    let chars = sheets_in(save_dir, "Characters");
    let pids = crate::start::party_ids(save_dir);
    let selected = if !pids.is_empty() {
        let mut by_party = Vec::new();
        for pid in &pids {
            if let Some(s) = chars.iter().find(|s| s.id.eq_ignore_ascii_case(pid)) {
                by_party.push(s.clone());
            }
        }
        if by_party.is_empty() {
            chars
        } else {
            by_party
        }
    } else {
        chars
    };
    if selected.is_empty() {
        bail!("存档中没有可用的队伍角色（Characters/ 为空）");
    }
    Ok(selected)
}

pub fn find<'a>(sheets: &'a [Sheet], who: &str) -> Result<&'a Sheet> {
    let w = who.to_lowercase();
    sheets
        .iter()
        .find(|s| s.id.to_lowercase() == w || s.name.to_lowercase() == w)
        .or_else(|| {
            let hits: Vec<&Sheet> = sheets
                .iter()
                .filter(|s| s.name.to_lowercase().starts_with(&w))
                .collect();
            (hits.len() == 1).then(|| hits[0])
        })
        .ok_or_else(|| {
            anyhow!(
                "no character `{who}`; known: {}",
                sheets
                    .iter()
                    .map(|s| format!("{} ({})", s.name, s.id))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
}

fn ability_id(s: &str) -> Option<&'static str> {
    let s = s.to_lowercase();
    let full = [
        ("strength", "str"),
        ("dexterity", "dex"),
        ("constitution", "con"),
        ("intelligence", "int"),
        ("wisdom", "wis"),
        ("charisma", "cha"),
    ];
    ABILITIES
        .iter()
        .find(|a| **a == s)
        .copied()
        .or_else(|| full.iter().find(|(f, _)| *f == s).map(|(_, a)| *a))
}

fn int_at(v: &serde_norway::Value, map: &str, key: &str) -> Option<i32> {
    v.get(map)?.get(key)?.as_i64().map(|x| x as i32)
}

fn ability_mod(b: &serde_norway::Value, a: &str) -> i32 {
    let score = int_at(b, "abilities", a).unwrap_or(10);
    (score - 10).div_euclid(2)
}

/// Proficiency bonus from the combat block: `prof` when present, else derived
/// from `level` (2 + (level-1)/4, level 1 → +2).
fn prof_bonus_of(b: &serde_norway::Value) -> i32 {
    if let Some(p) = b.get("prof").and_then(|v| v.as_i64()) {
        return p as i32;
    }
    let level = b.get("level").and_then(|v| v.as_i64()).unwrap_or(1) as i32;
    2 + (level.clamp(1, 20) - 1) / 4
}

/// Tools the character is proficient in, read from the structured sheet file
/// (`sheets/<id>.yaml`, `tools` list). A missing or unparsable file means no
/// tool proficiencies; the Markdown prose is never consulted.
fn structured_tools(save_dir: &Path, sheet: &Sheet) -> Vec<String> {
    let Ok(text) = fs::read_to_string(crate::charsheet::path(save_dir, &sheet.id)) else {
        return Vec::new();
    };
    let Ok(v) = serde_norway::from_str::<serde_norway::Value>(&text) else {
        return Vec::new();
    };
    v.get("tools")
        .and_then(|t| t.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Tool-name matching key: case-, whitespace- and punctuation-insensitive
/// (`Thieves' Tools`, `thieves tools` and `THIEVES-TOOLS` all match).
fn norm_tool(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().to_lowercase().chars() {
        match c {
            '\'' | '’' | '‘' | '"' | '“' | '”' => {}
            '-' | '_' => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            c if c.is_whitespace() => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

/// Well-known alternate spellings of the canonical (SRD) tool names.
fn tool_alias(n: &str) -> String {
    match n {
        "thiefs tools" | "thief tools" => "thieves tools",
        "tinker tools" => "tinkers tools",
        "alchemist supplies" => "alchemists supplies",
        "smith tools" => "smiths tools",
        "mason tools" => "masons tools",
        "jeweler tools" => "jewelers tools",
        "navigator tools" | "navigators kit" => "navigators tools",
        "disguise kits" => "disguise kit",
        "forgery kits" => "forgery kit",
        "herbalism kits" => "herbalism kit",
        "poisoners kits" => "poisoners kit",
        "dice sets" => "dice set",
        "gaming sets" => "gaming set",
        "musical instruments" => "musical instrument",
        _ => n,
    }
    .to_string()
}

/// Modifier and label for `tool:<name>` with the explicitly chosen ability.
/// Proficiency comes only from the structured sheet's `tools` list: a
/// proficient tool adds the combat block's proficiency bonus on top of the
/// ability modifier; anything else rolls the bare ability modifier and says so.
fn tool_modifier(
    sheet: &Sheet,
    save_dir: &Path,
    tool: &str,
    ability: Option<&str>,
) -> Result<(i32, String)> {
    let tool = tool.trim();
    if tool.is_empty() {
        bail!("empty tool name: use `tool:<name> --ability <str|dex|con|int|wis|cha>`");
    }
    let raw = ability
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| anyhow!("tool check `{tool}` needs --ability <str|dex|con|int|wis|cha>"))?;
    let a = ability_id(raw)
        .ok_or_else(|| anyhow!("unknown ability `{raw}`: use str, dex, con, int, wis or cha"))?;
    let b = &sheet.block;
    let ab = ability_mod(b, a);
    let canon = tool_alias(&norm_tool(tool));
    let proficient = structured_tools(save_dir, sheet)
        .iter()
        .any(|t| tool_alias(&norm_tool(t)) == canon);
    let m = if proficient {
        ab + prof_bonus_of(b)
    } else {
        ab
    };
    let label = if proficient {
        format!("{tool} ({a}, proficient) check")
    } else {
        format!("{tool} ({a}) check, not proficient (no proficiency bonus added)")
    };
    Ok((m, label))
}

/// Modifier and label for `what`: a skill id, an ability (`str`, `wisdom`),
/// `save:<ability>` / `<ability>-save`, or `init`. Tool checks go through
/// [`tool_modifier`] (see [`run`]).
pub fn modifier(sheet: &Sheet, what: &str) -> Result<(i32, String)> {
    let b = &sheet.block;
    let w = what.to_lowercase().replace([' ', '_'], "-");
    let ab_mod = |a: &str| ability_mod(b, a);
    let save_of = w
        .strip_prefix("save:")
        .or_else(|| w.strip_suffix("-save"))
        .or_else(|| w.strip_prefix("save-"));
    if let Some(a) = save_of {
        let a = ability_id(a).ok_or_else(|| anyhow!("unknown ability `{a}`"))?;
        let m = int_at(b, "saves", a).unwrap_or_else(|| ab_mod(a));
        return Ok((m, format!("{a} saving throw")));
    }
    if w == "init" || w == "initiative" {
        let m = b
            .get("init_bonus")
            .and_then(|v| v.as_i64())
            .map(|x| x as i32)
            .unwrap_or_else(|| ab_mod("dex"));
        return Ok((m, "initiative".into()));
    }
    if let Some(a) = ability_id(&w) {
        return Ok((ab_mod(a), format!("{a} check")));
    }
    if let Some(a) = data::skill_ability(&w) {
        let m = int_at(b, "skills", &w).unwrap_or_else(|| ab_mod(a));
        return Ok((m, format!("{w} ({a}) check")));
    }
    bail!(
        "unknown check `{what}`: use a skill ({}), an ability (str..cha), save:<ability>, init or tool:<name> --ability <ability>",
        data::SKILLS
            .iter()
            .map(|s| s.0)
            .collect::<Vec<_>>()
            .join(", ")
    )
}

pub const INFLUENCE_SKILLS: [&str; 5] = [
    "persuasion",
    "deception",
    "intimidation",
    "performance",
    "animal-handling",
];

fn resolve_influence(
    save_dir: &Path,
    what: &str,
    attitude: Option<&str>,
    npc: Option<&str>,
) -> Result<(bool, bool, Option<String>)> {
    if attitude.is_none() && npc.is_none() {
        return Ok((false, false, None));
    }
    if attitude.is_some() && npc.is_some() {
        bail!("--attitude 和 --npc 不能同时使用");
    }
    let edition = save::edition(save_dir)?;
    if edition != "2024" {
        bail!("--attitude/--npc 仅适用于 2024（5.5e）规则的 Influence 动作；2014 规则请由 DM 裁定并按需使用 --adv/--dis");
    }
    let norm_what = what.trim().to_ascii_lowercase().replace([' ', '_'], "-");
    if !INFLUENCE_SKILLS.contains(&norm_what.as_str()) {
        bail!(
            "--attitude/--npc 仅适用于 2024 Influence 社交技能（{}），不能用于 `{what}`",
            INFLUENCE_SKILLS.join(" / ")
        );
    }
    let (att, source_prefix) = match (attitude, npc) {
        (Some(raw), None) => (
            crate::entity::normalize_attitude(raw)?,
            "2024 态度".to_string(),
        ),
        (None, Some(key)) => {
            let ledger = crate::entity::load(save_dir)?;
            let e = crate::graph::resolve_public(&ledger, key).map_err(|_| {
                anyhow!(
                    "没有公开 NPC 实体 `{key}`（dm_only 实体不会在玩家检定中展开，请改用 `--attitude <friendly|indifferent|hostile>`）"
                )
            })?;
            if e.kind != "npc" {
                bail!("{}（{}）不是 npc 类型实体，不能用于 --npc", e.id, e.name);
            }
            let att = e.attitude.clone().ok_or_else(|| {
                anyhow!(
                    "NPC {}（{}）尚未记录态度；请先 `talkdnd entity attitude {} <friendly|indifferent|hostile>` 或改用 `--attitude`",
                    e.id,
                    e.name,
                    e.id
                )
            })?;
            (att, format!("2024 NPC {}（{}）态度", e.id, e.name))
        }
        _ => unreachable!(),
    };
    let (eff_adv, eff_dis, effect_note) = match att.as_str() {
        "friendly" => (true, false, format!("{source_prefix}: {att} → 优势")),
        "hostile" => (false, true, format!("{source_prefix}: {att} → 劣势")),
        _ => (false, false, format!("{source_prefix}: {att}")),
    };
    Ok((eff_adv, eff_dis, Some(effect_note)))
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    save_dir: &Path,
    who: &str,
    what: &str,
    ability: Option<&str>,
    dc: Option<i32>,
    adv: bool,
    dis: bool,
    extra: Option<&str>,
    attitude: Option<&str>,
    npc: Option<&str>,
    rng: &mut dyn DiceRng,
    seeded: bool,
) -> Result<String> {
    let all = sheets(save_dir);
    let sheet = find(&all, who)?;
    let (eff_adv, eff_dis, influence_note) = resolve_influence(save_dir, what, attitude, npc)?;
    let (m, mut label) = if what.to_lowercase().starts_with("tool:") {
        tool_modifier(sheet, save_dir, &what[5..], ability)?
    } else {
        if ability.is_some() {
            bail!("--ability only applies to tool:<name> checks, not `{what}`");
        }
        modifier(sheet, what)?
    };
    if let Some(note) = influence_note {
        label = format!("{label} [{note}]");
    }
    let mut expr = if m >= 0 {
        format!("1d20+{m}")
    } else {
        format!("1d20{m}")
    };
    let mode = RollMode::from_flags(adv || eff_adv, dis || eff_dis);
    let extra = extra.map(str::trim).filter(|x| !x.is_empty());
    let text = match extra {
        Some(x) if x.contains(['d', 'D']) => {
            // Extra dice (guidance, bless): roll the d20 test and the extra
            // dice separately so advantage still applies to the d20.
            let base = roll_command(&expr, mode, None, false, rng)?;
            let x = x.trim_start_matches('+');
            let more = roll_command(x, RollMode::Normal, None, false, rng)?;
            let total = base.total + more.total;
            let verdict = dc.map_or(String::new(), |dc| {
                format!(" vs DC {dc} {}", if total >= dc { "PASS" } else { "FAIL" })
            });
            format!(
                "{} ; extra {} → total {total}{verdict}",
                base.text, more.text
            )
        }
        Some(x) => {
            if x.starts_with('+') || x.starts_with('-') {
                expr += x;
            } else {
                expr = format!("{expr}+{x}");
            }
            roll_command(&expr, mode, dc, false, rng)?.text
        }
        None => roll_command(&expr, mode, dc, false, rng)?.text,
    };
    let line = format!("{} {label}: {text}", sheet.name);
    if let Some(log) = save::latest_log(save_dir) {
        let tag = if seeded { " (seeded test roll)" } else { "" };
        save::append(
            &log,
            &format!(
                "- [{}] 检定{tag}：{line}",
                chrono::Local::now().format("%H:%M")
            ),
        )?;
    }
    crate::rolls::append(save_dir, &sheet.name, &label, &text, seeded)?;
    Ok(line)
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupMemberRoll {
    pub id: String,
    pub name: String,
    pub modifier: i32,
    pub total: i32,
    pub passed: bool,
    pub roll_text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupCheckReport {
    pub skill: String,
    pub label: String,
    pub dc: i32,
    pub mode: String,
    pub total_members: usize,
    pub successes: usize,
    pub required: usize,
    pub passed: bool,
    pub members: Vec<GroupMemberRoll>,
}

/// Standard D&D 5e/5.5e group check rule: succeeds when at least half of the
/// group succeeds (`successes >= ceil(total / 2)`).
pub fn group_check_succeeded(successes: usize, total: usize) -> bool {
    total > 0 && successes >= total.div_ceil(2)
}

pub fn evaluate_group_check(
    selected: &[Sheet],
    what: &str,
    dc: i32,
    adv: bool,
    dis: bool,
    rng: &mut dyn DiceRng,
) -> Result<GroupCheckReport> {
    if selected.is_empty() {
        bail!("团队检定至少需要 1 名角色");
    }
    let mode = RollMode::from_flags(adv, dis);
    let mode_name = match mode {
        RollMode::Normal => "normal",
        RollMode::Advantage => "advantage",
        RollMode::Disadvantage => "disadvantage",
    };
    let mut members = Vec::with_capacity(selected.len());
    let mut label = String::new();
    let mut successes = 0usize;
    for sheet in selected {
        let (m, lbl) = modifier(sheet, what)?;
        if label.is_empty() {
            label = lbl;
        }
        let expr = if m >= 0 {
            format!("1d20+{m}")
        } else {
            format!("1d20{m}")
        };
        let rolled = roll_command(&expr, mode, Some(dc), false, rng)?;
        let passed = rolled.total >= dc;
        if passed {
            successes += 1;
        }
        members.push(GroupMemberRoll {
            id: sheet.id.clone(),
            name: sheet.name.clone(),
            modifier: m,
            total: rolled.total,
            passed,
            roll_text: rolled.text,
        });
    }
    let total_members = members.len();
    let required = total_members.div_ceil(2);
    let passed = group_check_succeeded(successes, total_members);
    Ok(GroupCheckReport {
        skill: what.trim().to_ascii_lowercase().replace([' ', '_'], "-"),
        label,
        dc,
        mode: mode_name.to_string(),
        total_members,
        successes,
        required,
        passed,
        members,
    })
}

pub fn format_group_report(report: &GroupCheckReport) -> String {
    let verdict = if report.passed { "PASS" } else { "FAIL" };
    let mut lines = vec![format!(
        "团队检定 {} vs DC {}：{}（{}/{} 成功，需至少 {}）",
        report.label, report.dc, verdict, report.successes, report.total_members, report.required
    )];
    for m in &report.members {
        lines.push(format!("- {} ({:+}): {}", m.name, m.modifier, m.roll_text));
    }
    lines.join("\n")
}

#[allow(clippy::too_many_arguments)]
pub fn run_group(
    save_dir: &Path,
    what: &str,
    dc: i32,
    characters: Option<&str>,
    adv: bool,
    dis: bool,
    json: bool,
    rng: &mut dyn DiceRng,
    seeded: bool,
) -> Result<String> {
    let selected = party_sheets(save_dir, characters)?;
    let report = evaluate_group_check(&selected, what, dc, adv, dis, rng)?;
    let verdict = if report.passed { "PASS" } else { "FAIL" };
    let detail = report
        .members
        .iter()
        .map(|m| {
            format!(
                "{} {}({})",
                m.name,
                m.total,
                if m.passed { "PASS" } else { "FAIL" }
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let summary = format!(
        "DC {} {} ({}/{}, need {}) [{}]",
        report.dc, verdict, report.successes, report.total_members, report.required, detail
    );
    if let Some(log) = save::latest_log(save_dir) {
        let tag = if seeded { " (seeded test roll)" } else { "" };
        save::append(
            &log,
            &format!(
                "- [{}] 团队检定{tag}：{} — {summary}",
                chrono::Local::now().format("%H:%M"),
                report.label
            ),
        )?;
    }
    crate::rolls::append(save_dir, "group", &report.label, &summary, seeded)?;
    if json {
        Ok(serde_json::to_string_pretty(&report)?)
    } else {
        Ok(format_group_report(&report))
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PassiveScores {
    pub id: String,
    pub name: String,
    pub perception: i32,
    pub insight: i32,
    pub investigation: i32,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct PassiveRange {
    pub max: i32,
    pub min: i32,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PassiveSummary {
    pub perception: PassiveRange,
    pub insight: PassiveRange,
    pub investigation: PassiveRange,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PassiveReport {
    pub members: Vec<PassiveScores>,
    pub summary: PassiveSummary,
}

pub fn compute_passive(selected: &[Sheet]) -> Result<PassiveReport> {
    if selected.is_empty() {
        bail!("被动检定汇总至少需要 1 名角色");
    }
    let mut members = Vec::with_capacity(selected.len());
    for sheet in selected {
        let perception = 10 + modifier(sheet, "perception")?.0;
        let insight = 10 + modifier(sheet, "insight")?.0;
        let investigation = 10 + modifier(sheet, "investigation")?.0;
        members.push(PassiveScores {
            id: sheet.id.clone(),
            name: sheet.name.clone(),
            perception,
            insight,
            investigation,
        });
    }
    let range = |f: fn(&PassiveScores) -> i32| PassiveRange {
        max: members.iter().map(f).max().unwrap_or(10),
        min: members.iter().map(f).min().unwrap_or(10),
    };
    let summary = PassiveSummary {
        perception: range(|m| m.perception),
        insight: range(|m| m.insight),
        investigation: range(|m| m.investigation),
    };
    Ok(PassiveReport { members, summary })
}

pub fn format_passive_report(report: &PassiveReport) -> String {
    let mut lines = vec![format!(
        "队伍被动察觉 / 洞悉 / 调查（共 {} 人）：",
        report.members.len()
    )];
    for m in &report.members {
        lines.push(format!(
            "- {} (`{}`): 被动察觉 {} | 被动洞悉 {} | 被动调查 {}",
            m.name, m.id, m.perception, m.insight, m.investigation
        ));
    }
    lines.push(format!(
        "队伍极值：被动察觉 最高 {} / 最低 {}；被动洞悉 最高 {} / 最低 {}；被动调查 最高 {} / 最低 {}",
        report.summary.perception.max,
        report.summary.perception.min,
        report.summary.insight.max,
        report.summary.insight.min,
        report.summary.investigation.max,
        report.summary.investigation.min,
    ));
    lines.join("\n")
}

pub fn run_passive(save_dir: &Path, characters: Option<&str>, json: bool) -> Result<String> {
    let selected = party_sheets(save_dir, characters)?;
    let report = compute_passive(&selected)?;
    if json {
        Ok(serde_json::to_string_pretty(&report)?)
    } else {
        Ok(format_passive_report(&report))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct HazardCheckReport {
    pub hazard: String,
    pub ability: String,
    pub label: String,
    pub dc: i32,
    pub mode: String,
    pub total_members: usize,
    pub passed_count: usize,
    pub failed_count: usize,
    pub members: Vec<GroupMemberRoll>,
}

pub fn evaluate_hazard_check(
    selected: &[Sheet],
    hazard_name: &str,
    ability: &str,
    dc: i32,
    adv: bool,
    dis: bool,
    rng: &mut dyn DiceRng,
) -> Result<HazardCheckReport> {
    let hazard = hazard_name.trim();
    if hazard.is_empty() {
        bail!("环境危险名称不能为空");
    }
    let ab = ability_id(ability.trim())
        .ok_or_else(|| anyhow!("未知属性 `{ability}`：请使用 str、dex、con、int、wis 或 cha"))?;
    if selected.is_empty() {
        bail!("环境危险豁免至少需要 1 名角色");
    }
    let save_key = format!("save:{ab}");
    let mode = RollMode::from_flags(adv, dis);
    let mode_name = match mode {
        RollMode::Normal => "normal",
        RollMode::Advantage => "advantage",
        RollMode::Disadvantage => "disadvantage",
    };
    let mut members = Vec::with_capacity(selected.len());
    let mut passed_count = 0usize;
    for sheet in selected {
        let (m, _) = modifier(sheet, &save_key)?;
        let expr = if m >= 0 {
            format!("1d20+{m}")
        } else {
            format!("1d20{m}")
        };
        let rolled = roll_command(&expr, mode, Some(dc), false, rng)?;
        let passed = rolled.total >= dc;
        if passed {
            passed_count += 1;
        }
        members.push(GroupMemberRoll {
            id: sheet.id.clone(),
            name: sheet.name.clone(),
            modifier: m,
            total: rolled.total,
            passed,
            roll_text: rolled.text,
        });
    }
    let total_members = members.len();
    let failed_count = total_members.saturating_sub(passed_count);
    Ok(HazardCheckReport {
        hazard: hazard.to_string(),
        ability: ab.to_string(),
        label: format!("{hazard} ({ab} saving throw)"),
        dc,
        mode: mode_name.to_string(),
        total_members,
        passed_count,
        failed_count,
        members,
    })
}

pub fn format_hazard_report(report: &HazardCheckReport) -> String {
    let mut lines = vec![format!(
        "环境危险豁免 {} vs DC {}（{}/{} 通过，{} 失败）：",
        report.label, report.dc, report.passed_count, report.total_members, report.failed_count
    )];
    for m in &report.members {
        lines.push(format!("- {} ({:+}): {}", m.name, m.modifier, m.roll_text));
    }
    lines.join("\n")
}

#[allow(clippy::too_many_arguments)]
pub fn run_hazard(
    save_dir: &Path,
    hazard_name: &str,
    ability: &str,
    dc: i32,
    characters: Option<&str>,
    adv: bool,
    dis: bool,
    json: bool,
    rng: &mut dyn DiceRng,
    seeded: bool,
) -> Result<String> {
    let selected = party_sheets(save_dir, characters)?;
    let report = evaluate_hazard_check(&selected, hazard_name, ability, dc, adv, dis, rng)?;
    let detail = report
        .members
        .iter()
        .map(|m| {
            format!(
                "{} {}({})",
                m.name,
                m.total,
                if m.passed { "PASS" } else { "FAIL" }
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let summary = format!(
        "DC {} ({}/{} passed, {} failed) [{}]",
        report.dc, report.passed_count, report.total_members, report.failed_count, detail
    );
    if let Some(log) = save::latest_log(save_dir) {
        let tag = if seeded { " (seeded test roll)" } else { "" };
        save::append(
            &log,
            &format!(
                "- [{}] 环境危险豁免{tag}：{} — {summary}",
                chrono::Local::now().format("%H:%M"),
                report.label
            ),
        )?;
    }
    crate::rolls::append(save_dir, "hazard", &report.label, &summary, seeded)?;
    if json {
        Ok(serde_json::to_string_pretty(&report)?)
    } else {
        Ok(format_hazard_report(&report))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet() -> Sheet {
        let block: serde_norway::Value = serde_norway::from_str(
            "id: bruni\nname: Bruni\ninit_bonus: 0\nabilities: {str: 14, dex: 10, con: 16, int: 8, wis: 17, cha: 9}\nsaves: {wis: 5, cha: 1}\nskills: {insight: 5, medicine: 5}\n",
        )
        .unwrap();
        Sheet {
            id: "bruni".into(),
            name: "Bruni".into(),
            file: PathBuf::new(),
            block,
        }
    }

    #[test]
    fn modifiers_come_from_the_sheet() {
        let s = sheet();
        assert_eq!(modifier(&s, "insight").unwrap().0, 5);
        assert_eq!(
            modifier(&s, "perception").unwrap().0,
            3,
            "untrained = wis mod"
        );
        assert_eq!(modifier(&s, "athletics").unwrap().0, 2);
        assert_eq!(modifier(&s, "Wisdom").unwrap().0, 3);
        assert_eq!(modifier(&s, "save:wis").unwrap().0, 5);
        assert_eq!(modifier(&s, "con-save").unwrap().0, 3);
        assert_eq!(modifier(&s, "int").unwrap().0, -1);
        assert_eq!(modifier(&s, "init").unwrap().0, 0);
        assert!(modifier(&s, "juggling").is_err());
    }

    #[test]
    fn find_by_id_name_or_unique_prefix() {
        let all = vec![sheet()];
        assert_eq!(find(&all, "BRUNI").unwrap().id, "bruni");
        assert_eq!(find(&all, "bru").unwrap().id, "bruni");
        assert!(find(&all, "ilsa").is_err());
    }

    #[test]
    fn tool_names_normalize_case_space_and_punctuation() {
        assert_eq!(norm_tool("  Thieves'  Tools "), "thieves tools");
        assert_eq!(norm_tool("THIEVES-TOOLS"), "thieves tools");
        assert_eq!(norm_tool("dice_set"), "dice set");
        assert_eq!(norm_tool("\u{201c}Dice\u{201d} Set"), "dice set");
        assert_eq!(tool_alias(&norm_tool("Thief's Tools")), "thieves tools");
        assert_eq!(tool_alias(&norm_tool("tinker tools")), "tinkers tools");
        assert_eq!(tool_alias(&norm_tool("Disguise Kits")), "disguise kit");
        assert_eq!(tool_alias(&norm_tool("herbalism kit")), "herbalism kit");
    }

    #[test]
    fn tool_modifier_reads_structured_tools_and_pb() {
        let dir = std::env::temp_dir().join(format!("talkdnd-tool-mod-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sheets")).unwrap();
        fs::write(
            dir.join("sheets/bruni.yaml"),
            "version: 1\ntools: [\"thieves' tools\", dice set]\n",
        )
        .unwrap();
        let block: serde_norway::Value = serde_norway::from_str(
            "id: bruni\nname: Bruni\nlevel: 5\nprof: 3\nabilities: {dex: 14, wis: 17}\n",
        )
        .unwrap();
        let s = Sheet {
            id: "bruni".into(),
            name: "Bruni".into(),
            file: PathBuf::new(),
            block,
        };
        // Proficient: dex +2 plus prof +3.
        let (m, label) = tool_modifier(&s, &dir, "thieves' tools", Some("dex")).unwrap();
        assert_eq!(m, 5);
        assert_eq!(label, "thieves' tools (dex, proficient) check");
        // Case and spaces do not change the outcome; full ability names work.
        let (m, _) = tool_modifier(&s, &dir, "  DICE  SET ", Some("Dexterity")).unwrap();
        assert_eq!(m, 5, "normalized to a listed tool");
        // Not in the structured list: bare ability modifier, explicit note.
        let (m, label) = tool_modifier(&s, &dir, "smith tools", Some("wis")).unwrap();
        assert_eq!(m, 3, "no proficiency bonus");
        assert_eq!(
            label,
            "smith tools (wis) check, not proficient (no proficiency bonus added)"
        );
        // Errors: missing ability, unknown ability, empty tool name.
        assert!(tool_modifier(&s, &dir, "x", None).is_err());
        assert!(tool_modifier(&s, &dir, "x", Some("ego")).is_err());
        assert!(tool_modifier(&s, &dir, "  ", Some("dex")).is_err());
        // No structured file at all: nothing is proficient.
        let empty = std::env::temp_dir().join(format!("talkdnd-tool-empty-{}", std::process::id()));
        let _ = fs::remove_dir_all(&empty);
        fs::create_dir_all(&empty).unwrap();
        let (m, label) = tool_modifier(&s, &empty, "thieves' tools", Some("dex")).unwrap();
        assert_eq!(m, 2);
        assert!(label.contains("not proficient"));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&empty);
    }

    #[test]
    fn prof_bonus_comes_from_prof_or_level() {
        let v: serde_norway::Value = serde_norway::from_str("prof: 3\n").unwrap();
        assert_eq!(prof_bonus_of(&v), 3);
        let v: serde_norway::Value = serde_norway::from_str("level: 5\n").unwrap();
        assert_eq!(prof_bonus_of(&v), 3);
        let v: serde_norway::Value = serde_norway::from_str("{}\n").unwrap();
        assert_eq!(prof_bonus_of(&v), 2, "default level 1");
    }

    struct FixedRng {
        rolls: std::collections::VecDeque<u32>,
    }

    impl FixedRng {
        fn new(values: &[u32]) -> Self {
            Self {
                rolls: values.iter().copied().collect(),
            }
        }
    }

    impl DiceRng for FixedRng {
        fn roll_die(&mut self, sides: u32) -> u32 {
            self.rolls.pop_front().unwrap_or(1).clamp(1, sides)
        }
    }

    fn make_sheet(id: &str, name: &str, yaml: &str) -> Sheet {
        let block: serde_norway::Value = serde_norway::from_str(yaml).unwrap();
        Sheet {
            id: id.into(),
            name: name.into(),
            file: PathBuf::new(),
            block,
        }
    }

    #[test]
    fn group_check_majority_edge_cases_odd_and_even() {
        assert!(!group_check_succeeded(0, 0));
        // Size 1: need 1
        assert!(!group_check_succeeded(0, 1));
        assert!(group_check_succeeded(1, 1));
        // Size 2 (even): need 1 (ceil(2/2) = 1)
        assert!(!group_check_succeeded(0, 2));
        assert!(group_check_succeeded(1, 2));
        assert!(group_check_succeeded(2, 2));
        // Size 3 (odd): need 2 (ceil(3/2) = 2)
        assert!(!group_check_succeeded(1, 3));
        assert!(group_check_succeeded(2, 3));
        // Size 4 (even): need 2 (ceil(4/2) = 2)
        assert!(!group_check_succeeded(1, 4));
        assert!(group_check_succeeded(2, 4));
        assert!(group_check_succeeded(3, 4));
        // Size 5 (odd): need 3 (ceil(5/2) = 3)
        assert!(!group_check_succeeded(2, 5));
        assert!(group_check_succeeded(3, 5));

        let party3 = vec![
            make_sheet(
                "a",
                "Aria",
                "id: a\nname: Aria\nabilities: {dex: 16}\nskills: {stealth: 5}\n",
            ),
            make_sheet("b", "Bruni", "id: b\nname: Bruni\nabilities: {dex: 10}\n"),
            make_sheet(
                "c",
                "Cora",
                "id: c\nname: Cora\nabilities: {dex: 14}\nskills: {stealth: 4}\n",
            ),
        ];
        // 3 members vs DC 12: rolls 8+5=13 (PASS), 5+0=5 (FAIL), 8+4=12 (PASS) -> 2/3 PASS
        let mut rng = FixedRng::new(&[8, 5, 8]);
        let r = evaluate_group_check(&party3, "stealth", 12, false, false, &mut rng).unwrap();
        assert_eq!(r.total_members, 3);
        assert_eq!(r.required, 2);
        assert_eq!(r.successes, 2);
        assert!(r.passed);

        // 3 members vs DC 12: 1/3 FAIL
        let mut rng = FixedRng::new(&[10, 5, 7]);
        let r = evaluate_group_check(&party3, "stealth", 12, false, false, &mut rng).unwrap();
        assert_eq!(r.successes, 1);
        assert!(!r.passed);

        // 4 members (even) vs DC 12: 2/4 PASS (exact half succeeds)
        let mut party4 = party3;
        party4.push(make_sheet(
            "d",
            "Dain",
            "id: d\nname: Dain\nabilities: {dex: 8}\n",
        ));
        let mut rng = FixedRng::new(&[8, 5, 8, 5]);
        let r = evaluate_group_check(&party4, "stealth", 12, false, false, &mut rng).unwrap();
        assert_eq!(r.total_members, 4);
        assert_eq!(r.required, 2);
        assert_eq!(r.successes, 2);
        assert!(r.passed);

        // Advantage takes higher of two d20 rolls per member.
        let mut rng = FixedRng::new(&[2, 15, 3, 14, 1, 10, 4, 15]);
        let r = evaluate_group_check(&party4, "stealth", 14, true, false, &mut rng).unwrap();
        assert_eq!(r.mode, "advantage");
        assert_eq!(r.successes, 4);
        assert!(r.passed);
    }

    #[test]
    fn passive_perception_insight_investigation_summary() {
        let party = vec![
            // Bruni: wis 17 (+3), int 8 (-1), insight +5 -> passive perc 13, ins 15, inv 9
            sheet(),
            // Lyra: wis 12 (+1), int 16 (+3), perception +5, investigation +7 -> passive perc 15, ins 11, inv 17
            make_sheet(
                "lyra",
                "Lyra",
                "id: lyra\nname: Lyra\nabilities: {wis: 12, int: 16}\nskills: {perception: 5, investigation: 7}\n",
            ),
        ];
        let report = compute_passive(&party).unwrap();
        assert_eq!(report.members.len(), 2);
        assert_eq!(report.members[0].perception, 13);
        assert_eq!(report.members[0].insight, 15);
        assert_eq!(report.members[0].investigation, 9);
        assert_eq!(report.members[1].perception, 15);
        assert_eq!(report.members[1].insight, 11);
        assert_eq!(report.members[1].investigation, 17);

        assert_eq!(report.summary.perception, PassiveRange { max: 15, min: 13 });
        assert_eq!(report.summary.insight, PassiveRange { max: 15, min: 11 });
        assert_eq!(
            report.summary.investigation,
            PassiveRange { max: 17, min: 9 }
        );

        let text = format_passive_report(&report);
        assert!(text.contains("被动察觉 最高 15 / 最低 13"), "{text}");
        assert!(text.contains("被动洞悉 最高 15 / 最低 11"), "{text}");
        assert!(text.contains("被动调查 最高 17 / 最低 9"), "{text}");
    }

    #[test]
    fn hazard_check_evaluates_party_saving_throws() {
        let party = vec![
            // Bruni: con 16 (+3), no con save proficiency -> +3
            sheet(),
            // Aria: con 14 (+2), proficient con save (+4)
            make_sheet(
                "aria",
                "Aria",
                "id: aria\nname: Aria\nabilities: {con: 14}\nsaves: {con: 4}\n",
            ),
        ];
        // DC 12: Bruni rolls 10+3=13 (PASS), Aria rolls 7+4=11 (FAIL)
        let mut rng = FixedRng::new(&[10, 7]);
        let report =
            evaluate_hazard_check(&party, "extreme-cold", "con", 12, false, false, &mut rng)
                .unwrap();
        assert_eq!(report.hazard, "extreme-cold");
        assert_eq!(report.ability, "con");
        assert_eq!(report.dc, 12);
        assert_eq!(report.total_members, 2);
        assert_eq!(report.passed_count, 1);
        assert_eq!(report.failed_count, 1);
        assert!(report.members[0].passed);
        assert!(!report.members[1].passed);

        let text = format_hazard_report(&report);
        assert!(text.contains("extreme-cold (con saving throw)"), "{text}");
        assert!(text.contains("1/2 通过，1 失败"), "{text}");

        // Invalid ability fails cleanly.
        let mut rng = FixedRng::new(&[10]);
        assert!(evaluate_hazard_check(&party, "trap", "luck", 10, false, false, &mut rng).is_err());
    }
}
