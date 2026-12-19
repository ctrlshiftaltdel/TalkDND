//! DM Pacing Director & Scene Perception Brief (Phase L3.5).
//!
//! Strictly read-only commands:
//! - `talkdnd perception-brief [--light bright|dim|dark] [--scene <name>] [--json]`
//!   Computes each party member's effective passive Perception (accounting for dim/dark
//!   light penalties and Darkvision), passive Insight, and passive Investigation so the
//!   DM can narrate accurate sensory cues without rolling prematurely.
//! - `talkdnd director brief [--dormant-sessions N] [--json]`
//!   Pure DM-only pacing dashboard summarizing:
//!   1. Dormant quests (`entities.yaml` active `quest` entries not mentioned in recent sessions)
//!   2. Near-full or triggered faction/threat clocks (`clocks.yaml`, including `dm_only`)
//!   3. Active NPCs with their public `voice` cue and DM-only `agenda`
//!   4. Party resource pressure (low HP / depleted spell slots / high exhaustion)
//!   5. Recent spotlight balance (mentions per PC across recent session logs)

use anyhow::{bail, Result};
use clap::{Subcommand, ValueEnum};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SceneLight {
    Bright,
    Dim,
    Dark,
}

impl SceneLight {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bright => "bright",
            Self::Dim => "dim",
            Self::Dark => "dark",
        }
    }
}

#[derive(clap::Args, Clone)]
pub struct PerceptionBriefArgs {
    /// Ambient scene lighting: bright | dim | dark
    #[arg(long, value_enum, default_value_t = SceneLight::Bright)]
    pub light: SceneLight,
    /// Optional scene label for the brief header
    #[arg(long)]
    pub scene: Option<String>,
    /// Comma-separated character ids or names (default: active party in Characters/)
    #[arg(long)]
    pub characters: Option<String>,
    /// Output machine-readable JSON
    #[arg(long)]
    pub json: bool,
}

#[derive(Subcommand, Clone)]
pub enum DirectorCmd {
    /// Read-only DM pacing brief (dormant quests, near-full clocks, NPC voice/agenda, resource pressure, spotlight)
    Brief {
        /// Consider a quest dormant if unmentioned in the last N session logs (default: 2)
        #[arg(long = "dormant-sessions", default_value_t = 2)]
        dormant_sessions: usize,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct MemberPerception {
    pub id: String,
    pub name: String,
    pub darkvision_ft: i32,
    pub passive_perception: i32,
    pub effective_perception: i32,
    pub light_note: String,
    pub passive_insight: i32,
    pub passive_investigation: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct PerceptionBriefReport {
    pub scene: Option<String>,
    pub light: SceneLight,
    pub highest_effective_perception: i32,
    pub members: Vec<MemberPerception>,
}

fn darkvision_ft_from_sheet(sheet: &crate::check::Sheet) -> i32 {
    if let Some(senses) = sheet.block.get("senses") {
        if let Some(dv) = senses.get("darkvision").and_then(|v| v.as_i64()) {
            return dv as i32;
        }
        if let Some(s) = senses.as_str() {
            let lower = s.to_ascii_lowercase();
            if let Some(pos) = lower.find("darkvision") {
                let digits: String = lower[pos..]
                    .chars()
                    .skip_while(|c| !c.is_ascii_digit())
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(n) = digits.parse::<i32>() {
                    return n;
                }
            }
        }
    }
    0
}

pub fn build_perception_brief(
    save: &Path,
    args: &PerceptionBriefArgs,
) -> Result<PerceptionBriefReport> {
    let selected = crate::check::party_sheets(save, args.characters.as_deref())?;
    let passive = crate::check::compute_passive(&selected)?;
    let mut members = Vec::with_capacity(selected.len());
    let mut highest = i32::MIN;

    for (sheet, row) in selected.iter().zip(passive.members.iter()) {
        let dv = darkvision_ft_from_sheet(sheet);
        let (eff, note) = match args.light {
            SceneLight::Bright => (row.perception, "明亮光照（无视觉减值）".to_string()),
            SceneLight::Dim => {
                if dv > 0 {
                    (
                        row.perception,
                        format!("黑暗视觉 {dv} ft（微光视为明亮，无减值）"),
                    )
                } else {
                    (
                        row.perception - 5,
                        "微光无黑暗视觉（视觉感知劣势 -> 被动感知 -5）".to_string(),
                    )
                }
            }
            SceneLight::Dark => {
                if dv > 0 {
                    (
                        row.perception - 5,
                        format!("黑暗视觉 {dv} ft（黑暗视为微光，视觉被动感知 -5）"),
                    )
                } else {
                    (
                        row.perception - 5,
                        "完全黑暗且无黑暗视觉（视觉目盲；仅凭听/嗅觉，视觉自动失败）".to_string(),
                    )
                }
            }
        };
        if eff > highest {
            highest = eff;
        }
        members.push(MemberPerception {
            id: sheet.id.clone(),
            name: sheet.name.clone(),
            darkvision_ft: dv,
            passive_perception: row.perception,
            effective_perception: eff,
            light_note: note,
            passive_insight: row.insight,
            passive_investigation: row.investigation,
        });
    }

    if highest == i32::MIN {
        highest = 0;
    }

    Ok(PerceptionBriefReport {
        scene: args.scene.clone(),
        light: args.light,
        highest_effective_perception: highest,
        members,
    })
}

pub fn run_perception_brief(save: &Path, args: PerceptionBriefArgs) -> Result<String> {
    let report = build_perception_brief(save, &args)?;
    if args.json {
        return Ok(serde_json::to_string_pretty(&report)?);
    }
    let mut lines = Vec::new();
    let scene_label = report
        .scene
        .as_deref()
        .map(|s| format!("（场景：{s}）"))
        .unwrap_or_default();
    lines.push(format!(
        "场景感知速查{scene_label} — 光照：{}，队伍最高有效被动感知：{}",
        report.light.as_str(),
        report.highest_effective_perception
    ));
    for m in &report.members {
        lines.push(format!(
            "- {} ({})：有效感知 {}（基础 {}）| 洞悉 {} | 调查 {} — {}",
            m.name,
            m.id,
            m.effective_perception,
            m.passive_perception,
            m.passive_insight,
            m.passive_investigation,
            m.light_note
        ));
    }
    Ok(lines.join("\n"))
}

// ------------------------------------------------------------ DM Director Brief

#[derive(Debug, Clone, Serialize)]
pub struct DirectorNpcEntry {
    pub id: String,
    pub name: String,
    pub attitude: Option<String>,
    pub voice: Option<String>,
    pub agenda: Option<String>,
    pub dm_only: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DirectorClockEntry {
    pub id: String,
    pub name: String,
    pub filled: u32,
    pub segments: u32,
    pub status: String,
    pub dm_only: bool,
    pub consequence: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DirectorBriefReport {
    pub dormant_quests: Vec<String>,
    pub urgent_clocks: Vec<DirectorClockEntry>,
    pub npc_voice_agenda: Vec<DirectorNpcEntry>,
    pub resource_pressure: Vec<String>,
    pub spotlight_mentions: BTreeMap<String, usize>,
}

fn recent_session_texts(save: &Path, limit: usize) -> Vec<String> {
    let Ok(rd) = fs::read_dir(save.join("Sessions")) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.extension().is_some_and(|x| x == "md")
                && p.file_name()
                    .is_some_and(|n| !n.to_string_lossy().eq_ignore_ascii_case("README.md"))
        })
        .collect();
    paths.sort();
    let keep = limit.max(1);
    let start = paths.len().saturating_sub(keep);
    paths[start..]
        .iter()
        .filter_map(|p| fs::read_to_string(p).ok())
        .collect()
}

pub fn build_director_brief(save: &Path, dormant_sessions: usize) -> Result<DirectorBriefReport> {
    if dormant_sessions == 0 {
        bail!("--dormant-sessions 必须 >= 1");
    }
    let recent_texts = recent_session_texts(save, dormant_sessions);
    let recent_blob = recent_texts.join("\n").to_lowercase();

    // 1. Dormant quests & NPC voice/agenda from entities.yaml (DM view: includes dm_only).
    let entities = crate::entity::load(save)?;
    let mut dormant_quests = Vec::new();
    let mut npc_voice_agenda = Vec::new();

    for e in &entities.entities {
        if e.status == "retired" {
            continue;
        }
        if e.kind == "quest" {
            let mentioned = recent_blob.contains(&e.name.to_lowercase())
                || recent_blob.contains(&e.id.to_lowercase())
                || e.aliases
                    .iter()
                    .any(|a| recent_blob.contains(&a.to_lowercase()));
            if !mentioned {
                dormant_quests.push(format!("{} {}（首见 {}）", e.id, e.name, e.first_seen));
            }
        } else if e.kind == "npc"
            && (e.voice.is_some() || e.agenda.is_some() || e.attitude.is_some())
        {
            npc_voice_agenda.push(DirectorNpcEntry {
                id: e.id.clone(),
                name: e.name.clone(),
                attitude: e.attitude.clone(),
                voice: e.voice.clone(),
                agenda: e.agenda.clone(),
                dm_only: e.dm_only,
            });
        }
    }

    // 2. Urgent / near-full clocks (filled + 1 >= segments or Triggered; includes dm_only).
    let clocks = crate::clocks::load(save)?;
    let mut urgent_clocks = Vec::new();
    for c in &clocks.clocks {
        if c.status == crate::clocks::ClockStatus::Resolved {
            continue;
        }
        if c.status == crate::clocks::ClockStatus::Triggered || c.filled + 1 >= c.segments {
            urgent_clocks.push(DirectorClockEntry {
                id: c.id.clone(),
                name: c.name.clone(),
                filled: c.filled,
                segments: c.segments,
                status: c.status.to_string(),
                dm_only: c.dm_only,
                consequence: c.consequence.clone(),
            });
        }
    }

    // 3. Party resource pressure from combat/party-state.yaml.
    let mut resource_pressure = Vec::new();
    let ps_path = save.join("combat").join(combat_sim::party::FILE_NAME);
    if let Ok(ps) = combat_sim::party::PartyState::load(&ps_path) {
        for (id, m) in &ps.members {
            let mut flags = Vec::new();
            if m.max_hp > 0 && m.hp * 2 <= m.max_hp {
                flags.push(format!("HP 偏低 ({}/{})", m.hp, m.max_hp));
            }
            let depleted_slots: Vec<_> = m
                .resources
                .iter()
                .filter(|(k, v)| k.starts_with("slot") && v.current == 0)
                .map(|(k, _)| k.as_str())
                .collect();
            if !depleted_slots.is_empty() {
                flags.push(format!("法术位耗尽: {}", depleted_slots.join(",")));
            }
            if !flags.is_empty() {
                resource_pressure.push(format!("{id}: {}", flags.join("；")));
            }
        }
    }

    // 4. Spotlight balance across recent session logs.
    let mut spotlight_mentions = BTreeMap::new();
    if let Ok(party) = crate::check::party_sheets(save, None) {
        for sheet in party {
            let name_lc = sheet.name.to_lowercase();
            let count = if name_lc.is_empty() {
                0
            } else {
                recent_blob.matches(&name_lc).count()
            };
            spotlight_mentions.insert(sheet.name, count);
        }
    }

    Ok(DirectorBriefReport {
        dormant_quests,
        urgent_clocks,
        npc_voice_agenda,
        resource_pressure,
        spotlight_mentions,
    })
}

pub fn run_director(save: &Path, cmd: DirectorCmd) -> Result<String> {
    match cmd {
        DirectorCmd::Brief {
            dormant_sessions,
            json,
        } => {
            let report = build_director_brief(save, dormant_sessions)?;
            if json {
                return Ok(serde_json::to_string_pretty(&report)?);
            }
            let mut lines = vec!["DM 节奏简报（仅 DM 可见，含 DM-only 议程与时钟）".to_string()];

            lines.push(format!(
                "\n[休眠任务（近 {dormant_sessions} 次会话未提及）]"
            ));
            if report.dormant_quests.is_empty() {
                lines.push("- 无休眠任务".to_string());
            } else {
                for q in &report.dormant_quests {
                    lines.push(format!("- {q}"));
                }
            }

            lines.push("\n[临近触发/已触发时钟]".to_string());
            if report.urgent_clocks.is_empty() {
                lines.push("- 无临近触发时钟".to_string());
            } else {
                for c in &report.urgent_clocks {
                    let dm = if c.dm_only { "[DM] " } else { "" };
                    let cons = if c.consequence.is_empty() {
                        String::new()
                    } else {
                        format!("；后果：{}", c.consequence)
                    };
                    lines.push(format!(
                        "- {dm}{}「{}」{}/{}（{}）{cons}",
                        c.id, c.name, c.filled, c.segments, c.status
                    ));
                }
            }

            lines.push("\n[在场/活跃 NPC 声线与 DM 议程]".to_string());
            if report.npc_voice_agenda.is_empty() {
                lines.push("- 无已登记声线/议程的 NPC".to_string());
            } else {
                for n in &report.npc_voice_agenda {
                    let dm = if n.dm_only { "[DM-only] " } else { "" };
                    let mut parts = Vec::new();
                    if let Some(a) = &n.attitude {
                        parts.push(format!("态度={a}"));
                    }
                    if let Some(v) = &n.voice {
                        parts.push(format!("声线={v}"));
                    }
                    if let Some(ag) = &n.agenda {
                        parts.push(format!("DM-议程={ag}"));
                    }
                    lines.push(format!("- {dm}{} {}：{}", n.id, n.name, parts.join(" | ")));
                }
            }

            lines.push("\n[队伍资源压力]".to_string());
            if report.resource_pressure.is_empty() {
                lines.push("- 队伍血量与法术位无明显告急".to_string());
            } else {
                for p in &report.resource_pressure {
                    lines.push(format!("- {p}"));
                }
            }

            lines.push("\n[近期聚光灯提及次数]".to_string());
            if report.spotlight_mentions.is_empty() {
                lines.push("- 无队伍成员记录".to_string());
            } else {
                for (name, count) in &report.spotlight_mentions {
                    lines.push(format!("- {name}：{count} 次"));
                }
            }

            Ok(lines.join("\n"))
        }
    }
}
