//! DMG Chase subsystem (`Saves/<slot>/chase.yaml`, Phase L3.4).
//!
//! Tracks quarry/pursuers, distances, `3 + CON` free dashes, CON DC 10
//! exhaustion saves on extra dashes, urban/wilderness complication rolls, and
//! escape resolution. Every die is rolled via `combat_sim::dice::DiceRng` and
//! recorded in `rolls.log`.

use anyhow::{bail, Context, Result};
use clap::{Subcommand, ValueEnum};
use combat_sim::dice::{seeded_rng, step_rng, DiceRng};
use combat_sim::fsutil::atomic_write;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const FILE: &str = "chase.yaml";
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChaseEnv {
    Urban,
    Wilderness,
}

impl ChaseEnv {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Urban => "urban",
            Self::Wilderness => "wilderness",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChaseParticipant {
    pub name: String,
    pub role: String, // "quarry" | "pursuer"
    pub position_ft: i32,
    pub speed_ft: i32,
    pub con_mod: i32,
    pub free_dashes_left: u32,
    pub exhaustion: u32,
    #[serde(default)]
    pub dropped_out: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ChaseState {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<ChaseEnv>,
    #[serde(default)]
    pub round: u32,
    #[serde(default)]
    pub escape_distance_ft: i32,
    #[serde(default)]
    pub participants: Vec<ChaseParticipant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
}

#[derive(Subcommand, Clone)]
pub enum Cmd {
    /// Start a new DMG chase (`Saves/<slot>/chase.yaml`)
    Start {
        /// Environment complication table: urban | wilderness
        #[arg(long, value_enum, default_value_t = ChaseEnv::Urban)]
        env: ChaseEnv,
        /// Quarry name (starts ahead by `--distance` ft)
        #[arg(long)]
        quarry: String,
        /// Pursuer name(s) (repeatable; starts at 0 ft)
        #[arg(long = "pursuer", required = true)]
        pursuers: Vec<String>,
        /// Initial lead distance in feet (default: 30)
        #[arg(long, default_value_t = 30)]
        distance: i32,
        /// Escape distance threshold in feet (default: 120)
        #[arg(long = "escape-distance", default_value_t = 120)]
        escape_distance: i32,
        /// Default movement speed in feet (default: 30)
        #[arg(long, default_value_t = 30)]
        speed: i32,
        /// Default CON modifier for free dashes `3 + CON` (default: 1)
        #[arg(long = "con-mod", default_value_t = 1)]
        con_mod: i32,
    },
    /// Take a Dash during the chase (uses free dash or rolls CON DC 10 vs Exhaustion)
    Dash {
        /// Participant name
        who: String,
        /// Optional deterministic seed (tests/replays)
        #[arg(long)]
        seed: Option<u64>,
    },
    /// Advance one chase round, rolling urban/wilderness complications and checking escape
    Step {
        /// Optional deterministic seed (tests/replays)
        #[arg(long)]
        seed: Option<u64>,
    },
    /// Show current chase state (read-only)
    Status {
        #[arg(long)]
        json: bool,
    },
    /// End the active chase
    End {
        /// Reason / outcome note
        #[arg(long, default_value = "ended")]
        reason: String,
    },
}

pub fn path(save: &Path) -> PathBuf {
    save.join(FILE)
}

pub fn load(save: &Path) -> Result<Option<ChaseState>> {
    let p = path(save);
    if !p.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
    let state: ChaseState =
        serde_norway::from_str(&text).with_context(|| format!("invalid {}", p.display()))?;
    if state.version > VERSION {
        bail!(
            "{}: unsupported chase schema version {} (supports {VERSION})",
            p.display(),
            state.version
        );
    }
    Ok(Some(state))
}

fn store(save: &Path, state: &ChaseState) -> Result<()> {
    let mut s = state.clone();
    s.version = VERSION;
    let body = serde_norway::to_string(&s)?;
    let text = format!(
        "# TalkDND DMG chase state (`Saves/<slot>/chase.yaml`).\n# Edit via `talkdnd chase`; hand edits are flagged by `talkdnd check`.\n{body}"
    );
    let before = combat_sim::integrity::snapshot(save);
    atomic_write(path(save), text.as_bytes())?;
    if combat_sim::integrity::load(save)?.is_some() {
        combat_sim::integrity::after_write(save, &before)?;
    }
    Ok(())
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

fn urban_complication(roll: u32) -> Option<&'static str> {
    match roll {
        1 => Some("大型障碍（翻墙/跳栅栏）：DC 10 运动检定，失败损失 10 英尺移动"),
        2 => Some("拥挤人群：穿过视为困难地形，或 DC 10 体操/运动绕行"),
        3 => Some("湿滑路面/碎石：DC 10 体操检定，失败倒地"),
        4 => Some("失控马车/货摊拦路：DC 10 敏捷豁免，失败受 1d4 钝击伤害并减速 10 英尺"),
        5 => Some("窄巷死角：需 DC 10 感知/调查找侧道，否则折返损失 15 英尺"),
        6 => Some("巡逻守卫拦问：DC 12 欺瞒/威吓，否则被拖延 10 英尺"),
        7 => Some("晾衣绳/低矮招牌：DC 10 敏捷豁免，失败被绊住减速 10 英尺"),
        8 => Some("巷口野狗/惊马：DC 10 驯兽或被逼改道损失 10 英尺"),
        9 => Some("陡峭台阶：本回合移动视为困难地形"),
        10 => Some("突发大雨/浓烟：视线轻度遮蔽，隐藏检定优势"),
        _ => None,
    }
}

fn wilderness_complication(roll: u32) -> Option<&'static str> {
    match roll {
        1 => Some("荆棘丛/灌木：穿过为困难地形，且 DC 10 敏捷豁免防 1d4 穿刺伤害"),
        2 => Some("松软泥沼/沙地：DC 10 运动检定，失败移动减半"),
        3 => Some("倒木/沟壑：DC 10 运动跳跃，失败损失 10 英尺移动"),
        4 => Some("惊起蜂群/林鸟：DC 10 体质豁免，失败分心至下回合开始"),
        5 => Some("陡坡碎石：DC 10 体操检定，失败滑倒"),
        6 => Some("湍急浅溪：穿过需额外 10 英尺移动"),
        7 => Some("浓雾/低垂枝叶：视线轻度遮蔽，隐匿检定优势"),
        8 => Some("隐蔽树根/兽穴：DC 10 敏捷豁免，失败摔倒"),
        9 => Some("岔路迷雾：DC 10 生存检定辨向，否则偏航损失 15 英尺"),
        10 => Some("领地野兽骚扰：需绕行损失 10 英尺移动"),
        _ => None,
    }
}

pub fn run(root: &Path, save: &Path, cmd: Cmd) -> Result<()> {
    let _ = root;
    match cmd {
        Cmd::Start {
            env,
            quarry,
            pursuers,
            distance,
            escape_distance,
            speed,
            con_mod,
        } => {
            let quarry = quarry.trim();
            if quarry.is_empty() {
                bail!("--quarry 不能为空；存档未改动");
            }
            if distance <= 0 || escape_distance <= distance || speed <= 0 {
                bail!("--distance > 0、--escape-distance > --distance 且 --speed > 0；存档未改动");
            }
            if let Some(existing) = load(save)? {
                if existing.active {
                    bail!("当前已有进行中的追逐（先 `talkdnd chase end`）；存档未改动");
                }
            }
            let free = (3 + con_mod.max(0)) as u32;
            let mut participants = vec![ChaseParticipant {
                name: quarry.to_string(),
                role: "quarry".to_string(),
                position_ft: distance,
                speed_ft: speed,
                con_mod,
                free_dashes_left: free,
                exhaustion: 0,
                dropped_out: false,
            }];
            for p in pursuers {
                let p = p.trim();
                if p.is_empty() {
                    bail!("--pursuer 不能为空；存档未改动");
                }
                if participants.iter().any(|x| x.name.eq_ignore_ascii_case(p)) {
                    bail!("参与者 `{p}` 重复；存档未改动");
                }
                participants.push(ChaseParticipant {
                    name: p.to_string(),
                    role: "pursuer".to_string(),
                    position_ft: 0,
                    speed_ft: speed,
                    con_mod,
                    free_dashes_left: free,
                    exhaustion: 0,
                    dropped_out: false,
                });
            }
            let state = ChaseState {
                version: VERSION,
                active: true,
                env: Some(env),
                round: 1,
                escape_distance_ft: escape_distance,
                participants,
                outcome: None,
            };
            store(save, &state)?;
            let line = format!(
                "追逐开始（{}）：猎物 {quarry} 领先 {distance} ft（逃脱阈值 {escape_distance} ft），免费疾走 {free} 次",
                env.as_str()
            );
            log_session(save, &line)?;
            println!("{line}");
            Ok(())
        }
        Cmd::Dash { who, seed } => {
            let mut state = load(save)?
                .filter(|s| s.active)
                .ok_or_else(|| anyhow::anyhow!("当前没有进行中的追逐；存档未改动"))?;
            let idx = state
                .participants
                .iter()
                .position(|p| p.name.eq_ignore_ascii_case(who.trim()))
                .ok_or_else(|| anyhow::anyhow!("未找到追逐参与者 `{who}`；存档未改动"))?;
            if state.participants[idx].dropped_out {
                bail!(
                    "{} 已退出追逐（力竭或放弃）；存档未改动",
                    state.participants[idx].name
                );
            }
            let mut rng = make_rng(seed);
            let name = state.participants[idx].name.clone();
            let advance = state.participants[idx].speed_ft;
            let note;
            if state.participants[idx].free_dashes_left > 0 {
                state.participants[idx].free_dashes_left -= 1;
                state.participants[idx].position_ft += advance;
                note = format!(
                    "使用免费疾走（剩余 {} 次），前进 {advance} ft -> {} ft",
                    state.participants[idx].free_dashes_left, state.participants[idx].position_ft
                );
            } else {
                let d20 = rng.roll_die(20) as i32;
                let con_mod = state.participants[idx].con_mod;
                let total = d20 + con_mod;
                append_roll_log(
                    save,
                    &format!(
                        "chase dash CON save ({name}): 1d20({d20}){con_mod:+}={total} vs DC 10"
                    ),
                )?;
                state.participants[idx].position_ft += advance;
                if total < 10 {
                    state.participants[idx].exhaustion += 1;
                    if state.participants[idx].exhaustion >= 5 {
                        state.participants[idx].dropped_out = true;
                    }
                    note = format!(
                        "免费疾走耗尽，CON 豁免 1d20({d20}){con_mod:+}={total} vs DC 10 FAIL -> 力竭 {} 级；前进 {advance} ft -> {} ft",
                        state.participants[idx].exhaustion,
                        state.participants[idx].position_ft
                    );
                } else {
                    note = format!(
                        "免费疾走耗尽，CON 豁免 1d20({d20}){con_mod:+}={total} vs DC 10 PASS；前进 {advance} ft -> {} ft",
                        state.participants[idx].position_ft
                    );
                }
            }
            store(save, &state)?;
            let line = format!("追逐疾走：{name} — {note}");
            log_session(save, &line)?;
            println!("{line}");
            Ok(())
        }
        Cmd::Step { seed } => {
            let mut state = load(save)?
                .filter(|s| s.active)
                .ok_or_else(|| anyhow::anyhow!("当前没有进行中的追逐；存档未改动"))?;
            let env = state.env.unwrap_or(ChaseEnv::Urban);
            let mut rng = make_rng(seed);
            let comp_roll = rng.roll_die(20);
            append_roll_log(
                save,
                &format!(
                    "chase complication ({}, R{}): 1d20({comp_roll})",
                    env.as_str(),
                    state.round
                ),
            )?;
            let comp = match env {
                ChaseEnv::Urban => urban_complication(comp_roll),
                ChaseEnv::Wilderness => wilderness_complication(comp_roll),
            };
            let quarry_pos = state
                .participants
                .iter()
                .find(|p| p.role == "quarry")
                .map(|p| p.position_ft)
                .unwrap_or(0);
            let closest_pursuer = state
                .participants
                .iter()
                .filter(|p| p.role == "pursuer" && !p.dropped_out)
                .map(|p| p.position_ft)
                .max();
            let mut outcome_msg = None;
            match closest_pursuer {
                None => {
                    state.active = false;
                    state.outcome = Some("escaped (no active pursuers)".to_string());
                    outcome_msg = Some("所有追击者已脱队，猎物逃脱！".to_string());
                }
                Some(p_pos) => {
                    let gap = quarry_pos - p_pos;
                    if gap <= 0 {
                        state.active = false;
                        state.outcome = Some("caught".to_string());
                        outcome_msg =
                            Some("追击者追上猎物（距离 <= 0 ft），追逐结束！".to_string());
                    } else if gap >= state.escape_distance_ft {
                        state.active = false;
                        state.outcome = Some(format!("escaped (gap {gap} ft)"));
                        outcome_msg = Some(format!(
                            "猎物拉开 {gap} ft（>= 逃脱阈值 {} ft），成功脱身！",
                            state.escape_distance_ft
                        ));
                    }
                }
            }
            let finished_round = state.round;
            if state.active {
                state.round += 1;
            }
            store(save, &state)?;
            let comp_text = comp.unwrap_or("无突发阻碍（11–20）");
            let line = format!(
                "追逐回合 R{finished_round}（{}）：阻碍骰 1d20={comp_roll} → {comp_text}",
                env.as_str()
            );
            log_session(save, &line)?;
            println!("{line}");
            if let Some(msg) = outcome_msg {
                log_session(save, &format!("追逐结算：{msg}"))?;
                println!("{msg}");
            }
            Ok(())
        }
        Cmd::Status { json } => {
            let state = load(save)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&state)?);
                return Ok(());
            }
            let Some(s) = state else {
                println!("（当前存档没有追逐记录；`talkdnd chase start ...` 开始）");
                return Ok(());
            };
            println!(
                "追逐状态：{}（环境：{}，回合 R{}，逃脱阈值 {} ft）",
                if s.active { "进行中" } else { "已结束" },
                s.env.map(|e| e.as_str()).unwrap_or("-"),
                s.round,
                s.escape_distance_ft
            );
            if let Some(out) = &s.outcome {
                println!("- 结局：{out}");
            }
            for p in &s.participants {
                println!(
                    "- {} [{}]：{} ft，剩余免费疾走 {}，力竭 {}{}",
                    p.name,
                    p.role,
                    p.position_ft,
                    p.free_dashes_left,
                    p.exhaustion,
                    if p.dropped_out { " [脱队]" } else { "" }
                );
            }
            Ok(())
        }
        Cmd::End { reason } => {
            let mut state = load(save)?
                .filter(|s| s.active)
                .ok_or_else(|| anyhow::anyhow!("当前没有进行中的追逐；存档未改动"))?;
            state.active = false;
            state.outcome = Some(reason.trim().to_string());
            store(save, &state)?;
            let line = format!("追逐手动结束：{}", reason.trim());
            log_session(save, &line)?;
            println!("{line}");
            Ok(())
        }
    }
}
