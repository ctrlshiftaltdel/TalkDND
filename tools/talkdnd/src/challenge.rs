//! Skill Challenge & Complex Trap subsystem (`Saves/<slot>/challenges.yaml`, Phase L3.4).
//!
//! Reuses `clocks.yaml` progress semantics (target successes vs target failures)
//! with optional `--no-repeat-skill` enforcement and initiative-20 complex trap
//! cadence tracking. Every roll uses `combat_sim::dice::DiceRng` -> `rolls.log`.

use anyhow::{bail, Context, Result};
use clap::Subcommand;
use combat_sim::dice::{seeded_rng, step_rng, DiceRng};
use combat_sim::fsutil::atomic_write;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const FILE: &str = "challenges.yaml";
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChallengeCheckRecord {
    pub actor: String,
    pub skill: String,
    pub dc: i32,
    pub roll: i32,
    pub passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Challenge {
    pub id: String,
    pub title: String,
    pub target_successes: u32,
    pub target_failures: u32,
    pub successes: u32,
    pub failures: u32,
    #[serde(default)]
    pub no_repeat_skill: bool,
    /// Optional complex trap initiative count (e.g. 20).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trap_initiative: Option<i32>,
    #[serde(default)]
    pub trap_ticks: u32,
    /// `active` | `succeeded` | `failed` | `ended`
    pub status: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<ChallengeCheckRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ChallengeLedger {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub challenges: Vec<Challenge>,
}

#[derive(Subcommand, Clone)]
pub enum Cmd {
    /// Start a new skill challenge or complex trap (`Saves/<slot>/challenges.yaml`)
    Start {
        /// Challenge title
        #[arg(long)]
        title: String,
        /// Successes needed to win (default: 6)
        #[arg(long, default_value_t = 6)]
        successes: u32,
        /// Failures that lose the challenge (default: 3)
        #[arg(long, default_value_t = 3)]
        failures: u32,
        /// Forbid repeating the same skill by the same actor
        #[arg(long = "no-repeat-skill")]
        no_repeat_skill: bool,
        /// Optional complex trap initiative node (e.g. 20)
        #[arg(long = "trap-init")]
        trap_init: Option<i32>,
    },
    /// Roll a skill check toward an active challenge
    Check {
        /// Challenge id (e.g. CH-001)
        id: String,
        /// Actor name
        #[arg(long)]
        actor: String,
        /// Skill name (e.g. athletics, arcana, sleight-of-hand)
        #[arg(long)]
        skill: String,
        /// Check DC
        #[arg(long)]
        dc: i32,
        /// Actor's skill bonus (default: 0)
        #[arg(long, default_value_t = 0)]
        bonus: i32,
        /// Optional deterministic seed
        #[arg(long)]
        seed: Option<u64>,
    },
    /// Advance a complex trap trigger tick (e.g. at initiative 20)
    Tick {
        /// Challenge id
        id: String,
        /// Optional note for the trap tick
        #[arg(long)]
        note: Option<String>,
    },
    /// Show skill challenges (read-only)
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Manually end an active challenge
    End {
        /// Challenge id
        id: String,
        #[arg(long, default_value = "ended")]
        reason: String,
    },
}

pub fn path(save: &Path) -> PathBuf {
    save.join(FILE)
}

pub fn load(save: &Path) -> Result<ChallengeLedger> {
    let p = path(save);
    if !p.is_file() {
        return Ok(ChallengeLedger::default());
    }
    let text = fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
    let ledger: ChallengeLedger =
        serde_norway::from_str(&text).with_context(|| format!("invalid {}", p.display()))?;
    if ledger.version > VERSION {
        bail!(
            "{}: unsupported challenge schema version {} (supports {VERSION})",
            p.display(),
            ledger.version
        );
    }
    Ok(ledger)
}

fn store(save: &Path, ledger: &ChallengeLedger) -> Result<()> {
    let mut l = ledger.clone();
    l.version = VERSION;
    let body = serde_norway::to_string(&l)?;
    let text = format!(
        "# TalkDND skill challenge & complex trap ledger (`Saves/<slot>/challenges.yaml`).\n# Edit via `talkdnd challenge`; hand edits are flagged by `talkdnd check`.\n{body}"
    );
    let before = combat_sim::integrity::snapshot(save);
    atomic_write(path(save), text.as_bytes())?;
    if combat_sim::integrity::load(save)?.is_some() {
        combat_sim::integrity::after_write(save, &before)?;
    }
    Ok(())
}

fn next_id(ledger: &ChallengeLedger) -> String {
    let max = ledger
        .challenges
        .iter()
        .filter_map(|c| c.id.strip_prefix("CH-").and_then(|n| n.parse::<u32>().ok()))
        .max()
        .unwrap_or(0);
    format!("CH-{:03}", max + 1)
}

fn make_rng(seed: Option<u64>) -> Box<dyn DiceRng> {
    match seed {
        Some(s) => Box::new(seeded_rng(s)),
        None => Box::new(step_rng()),
    }
}

fn append_roll_log(save: &Path, line: &str) -> Result<()> {
    let p = save.join("rolls.log");
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    let entry = format!("[{ts}] {line}\n");
    let mut existing = fs::read_to_string(&p).unwrap_or_default();
    existing.push_str(&entry);
    atomic_write(&p, existing.as_bytes())
}

fn log_session(save: &Path, line: &str) -> Result<()> {
    if let Some(log) = crate::save::latest_log(save) {
        crate::save::append(
            &log,
            &format!("- [{}] {line}", chrono::Local::now().format("%H:%M")),
        )?;
    }
    Ok(())
}

pub fn run(root: &Path, save: &Path, cmd: Cmd) -> Result<()> {
    let _ = root;
    match cmd {
        Cmd::Start {
            title,
            successes,
            failures,
            no_repeat_skill,
            trap_init,
        } => {
            let title = title.trim();
            if title.is_empty() {
                bail!("--title 不能为空；存档未改动");
            }
            if successes == 0 || failures == 0 {
                bail!("--successes 与 --failures 必须大于 0；存档未改动");
            }
            let mut ledger = load(save)?;
            let id = next_id(&ledger);
            ledger.challenges.push(Challenge {
                id: id.clone(),
                title: title.to_string(),
                target_successes: successes,
                target_failures: failures,
                successes: 0,
                failures: 0,
                no_repeat_skill,
                trap_initiative: trap_init,
                trap_ticks: 0,
                status: "active".to_string(),
                history: Vec::new(),
            });
            store(save, &ledger)?;
            let trap_note = trap_init
                .map(|i| format!("，复杂陷阱先攻 {i}"))
                .unwrap_or_default();
            let line = format!(
                "技能挑战开始 {id}「{title}」：目标 {successes} 成功 / {failures} 失败{}{trap_note}",
                if no_repeat_skill { "（禁止重复技能）" } else { "" }
            );
            log_session(save, &line)?;
            println!("{line}");
            Ok(())
        }
        Cmd::Check {
            id,
            actor,
            skill,
            dc,
            bonus,
            seed,
        } => {
            let actor = actor.trim();
            let skill = skill.trim().to_ascii_lowercase();
            if actor.is_empty() || skill.is_empty() {
                bail!("--actor 与 --skill 不能为空；存档未改动");
            }
            let mut ledger = load(save)?;
            let pos = ledger
                .challenges
                .iter()
                .position(|c| c.id.eq_ignore_ascii_case(id.trim()))
                .ok_or_else(|| anyhow::anyhow!("未找到技能挑战 `{id}`；存档未改动"))?;
            if ledger.challenges[pos].status != "active" {
                bail!(
                    "技能挑战 {} 已结束（{}）；存档未改动",
                    ledger.challenges[pos].id,
                    ledger.challenges[pos].status
                );
            }
            if ledger.challenges[pos].no_repeat_skill
                && ledger.challenges[pos].history.iter().any(|h| {
                    h.actor.eq_ignore_ascii_case(actor) && h.skill.eq_ignore_ascii_case(&skill)
                })
            {
                bail!(
                    "{actor} 已在本挑战中使用过 `{skill}`（已启用 --no-repeat-skill）；请换用其他技能，存档未改动"
                );
            }
            let mut rng = make_rng(seed);
            let d20 = rng.roll_die(20) as i32;
            let total = d20 + bonus;
            let passed = total >= dc;
            let cid = ledger.challenges[pos].id.clone();
            append_roll_log(
                save,
                &format!(
                    "challenge {cid} ({actor} {skill}): 1d20({d20}){bonus:+}={total} vs DC {dc} {}",
                    if passed { "PASS" } else { "FAIL" }
                ),
            )?;
            let ch = &mut ledger.challenges[pos];
            if passed {
                ch.successes += 1;
            } else {
                ch.failures += 1;
            }
            ch.history.push(ChallengeCheckRecord {
                actor: actor.to_string(),
                skill: skill.clone(),
                dc,
                roll: total,
                passed,
            });
            if ch.successes >= ch.target_successes {
                ch.status = "succeeded".to_string();
            } else if ch.failures >= ch.target_failures {
                ch.status = "failed".to_string();
            }
            let status = ch.status.clone();
            let s = ch.successes;
            let ts = ch.target_successes;
            let f = ch.failures;
            let tf = ch.target_failures;
            store(save, &ledger)?;
            let line = format!(
                "技能挑战 {cid}：{actor} {skill} 1d20({d20}){bonus:+}={total} vs DC {dc} {}（进度 {s}/{ts} 成功，{f}/{tf} 失败；状态：{status}）",
                if passed { "PASS" } else { "FAIL" }
            );
            log_session(save, &line)?;
            println!("{line}");
            Ok(())
        }
        Cmd::Tick { id, note } => {
            let mut ledger = load(save)?;
            let pos = ledger
                .challenges
                .iter()
                .position(|c| c.id.eq_ignore_ascii_case(id.trim()))
                .ok_or_else(|| anyhow::anyhow!("未找到技能挑战 `{id}`；存档未改动"))?;
            if ledger.challenges[pos].status != "active" {
                bail!("技能挑战 {} 已结束；存档未改动", ledger.challenges[pos].id);
            }
            let ch = &mut ledger.challenges[pos];
            ch.trap_ticks += 1;
            let cid = ch.id.clone();
            let ticks = ch.trap_ticks;
            let init = ch.trap_initiative.unwrap_or(20);
            store(save, &ledger)?;
            let extra = note
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| format!("：{s}"))
                .unwrap_or_default();
            let line = format!("复杂陷阱触发 {cid}（先攻 {init}，第 {ticks} 次）{extra}");
            log_session(save, &line)?;
            println!("{line}");
            Ok(())
        }
        Cmd::Status { json } => {
            let ledger = load(save)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&ledger)?);
                return Ok(());
            }
            if ledger.challenges.is_empty() {
                println!(
                    "（当前存档没有技能挑战/复杂陷阱记录；`talkdnd challenge start ...` 开始）"
                );
                return Ok(());
            }
            for c in &ledger.challenges {
                let trap = c
                    .trap_initiative
                    .map(|i| format!(" [陷阱先攻 {i} / 触发 {} 次]", c.trap_ticks))
                    .unwrap_or_default();
                println!(
                    "- {}「{}」：{} 成功/{}，{} 失败/{} [{}]{trap}",
                    c.id,
                    c.title,
                    c.successes,
                    c.target_successes,
                    c.failures,
                    c.target_failures,
                    c.status
                );
            }
            Ok(())
        }
        Cmd::End { id, reason } => {
            let mut ledger = load(save)?;
            let pos = ledger
                .challenges
                .iter()
                .position(|c| c.id.eq_ignore_ascii_case(id.trim()))
                .ok_or_else(|| anyhow::anyhow!("未找到技能挑战 `{id}`；存档未改动"))?;
            if ledger.challenges[pos].status != "active" {
                bail!("技能挑战 {} 已结束；存档未改动", ledger.challenges[pos].id);
            }
            let cid = ledger.challenges[pos].id.clone();
            ledger.challenges[pos].status = "ended".to_string();
            store(save, &ledger)?;
            let line = format!("技能挑战手动结束 {cid}：{}", reason.trim());
            log_session(save, &line)?;
            println!("{line}");
            Ok(())
        }
    }
}
