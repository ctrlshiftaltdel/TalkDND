//! Faction & threat clocks (Phase E2; `LetsPlay/docs/sandbox.md`).
//!
//! `talkdnd clock ...` stores situation-sandbox clocks in
//! `Saves/<slot>/clocks.yaml` (version 1). Clocks model faction agendas and
//! villain timelines that advance without player intervention — either via
//! manual `talkdnd clock tick` or automatically when `talkdnd time advance`
//! crosses a clock's `cadence_days`.
//!
//! Visibility follows the same contract as `worldtime.rs`: `clock list`
//! defaults to the player view (`dm_only` hidden); `--all` shows the DM view
//! with `[DM]`, and `start::digest_section` never leaks `dm_only` clocks.

use anyhow::{bail, Context, Result};
use clap::Subcommand;
use combat_sim::fsutil::atomic_write;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub const FILE: &str = "clocks.yaml";
pub const VERSION: u32 = 1;
pub const MIN_SEGMENTS: u32 = 2;
pub const MAX_SEGMENTS: u32 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ClockStatus {
    #[default]
    Active,
    Triggered,
    Resolved,
}

impl ClockStatus {
    pub fn zh(self) -> &'static str {
        match self {
            Self::Active => "进行中",
            Self::Triggered => "已触发",
            Self::Resolved => "已解决",
        }
    }
}

impl fmt::Display for ClockStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Active => "active",
            Self::Triggered => "triggered",
            Self::Resolved => "resolved",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clock {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub faction: String,
    pub segments: u32,
    #[serde(default)]
    pub filled: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cadence_days: Option<u32>,
    #[serde(default)]
    pub last_elapsed_days: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub consequence: String,
    #[serde(default)]
    pub status: ClockStatus,
    #[serde(default)]
    pub dm_only: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

impl Clock {
    pub fn bar(&self) -> String {
        let filled = self.filled.min(self.segments) as usize;
        let empty = (self.segments as usize).saturating_sub(filled);
        format!(
            "[{}{}] {}/{}",
            "●".repeat(filled),
            "○".repeat(empty),
            self.filled,
            self.segments
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClocksFile {
    pub version: u32,
    #[serde(default)]
    pub clocks: Vec<Clock>,
}

impl Default for ClocksFile {
    fn default() -> Self {
        Self {
            version: VERSION,
            clocks: Vec::new(),
        }
    }
}

#[derive(Subcommand, Clone)]
pub enum Cmd {
    /// List faction/threat clocks (default: player view; --all is the DM view with [DM])
    List {
        /// Include dm_only clocks (DM view)
        #[arg(long)]
        all: bool,
    },
    /// Show full details of one clock (e.g. CLK-001)
    Show {
        /// Clock id (e.g. CLK-001)
        id: String,
    },
    /// Add a new faction or threat clock
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Add {
        /// Clock title (e.g. "红手盗贼团渗透城门")
        name: String,
        /// Owning faction or villain name
        #[arg(long)]
        faction: Option<String>,
        /// Total segments (2..=20, default 6)
        #[arg(long, default_value_t = 6)]
        segments: u32,
        /// Auto-tick 1 segment every N world-time days when `talkdnd time advance` runs
        #[arg(long)]
        cadence_days: Option<u32>,
        /// Consequence when the clock fills and triggers
        #[arg(long)]
        consequence: Option<String>,
        /// DM-only clock (hidden from default `clock list` and `start` digest)
        #[arg(long)]
        dm_only: bool,
        /// Optional notes
        #[arg(long)]
        note: Option<String>,
    },
    /// Advance (+N) or push back (-N) a clock's filled segments
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Tick {
        /// Clock id (e.g. CLK-001)
        id: String,
        /// Segments to add (positive) or remove (negative); default +1
        #[arg(long, default_value_t = 1, allow_hyphen_values = true)]
        steps: i32,
        /// Reason for the change (logged)
        #[arg(long)]
        reason: Option<String>,
    },
    /// Mark a clock resolved (stopped, deflected, or aftermath settled)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Resolve {
        /// Clock id (e.g. CLK-001)
        id: String,
        /// Outcome summary (logged and appended to notes)
        #[arg(long)]
        outcome: String,
    },
}

pub fn path(save: &Path) -> PathBuf {
    save.join(FILE)
}

pub fn load(save: &Path) -> Result<ClocksFile> {
    let p = path(save);
    if !p.is_file() {
        return Ok(ClocksFile::default());
    }
    let text = fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
    let data: ClocksFile =
        serde_norway::from_str(&text).with_context(|| format!("parse {}", p.display()))?;
    if data.version > VERSION {
        bail!(
            "{} 版本 {} 高于当前 talkdnd 支持的 v{}；请升级 talkdnd",
            p.display(),
            data.version,
            VERSION
        );
    }
    Ok(data)
}

pub fn store(save: &Path, data: &ClocksFile) -> Result<()> {
    let mut out = data.clone();
    out.version = VERSION;
    let text = serde_norway::to_string(&out)?;
    atomic_write(path(save), text.as_bytes())?;
    Ok(())
}

fn log_line(save: &Path, line: &str) -> Result<()> {
    // Preserve the visibility marker on the entire session record.
    let line = line.replace(['\r', '\n'], " ");
    if let Some(log) = crate::save::latest_log(save) {
        crate::save::append(
            &log,
            &format!("- [{}] {line}", chrono::Local::now().format("%H:%M")),
        )?;
    }
    Ok(())
}

fn round9(v: f64) -> f64 {
    (v * 1e9).round() / 1e9
}

fn current_world_days(save: &Path) -> f64 {
    let Ok(wt) = crate::worldtime::load(save) else {
        return 0.0;
    };
    if let Some(clock) = &wt.clock {
        combat_sim::campaign_time::as_days(clock.elapsed_seconds)
    } else {
        wt.elapsed_days
    }
}

/// `CLK-1`, `clk001` → `CLK-001`.
pub fn canonical_id(input: &str) -> Option<String> {
    let s = input.trim();
    let rest = s
        .strip_prefix("CLK")
        .or_else(|| s.strip_prefix("clk"))
        .or_else(|| s.strip_prefix("Clk"))?;
    let rest = rest.strip_prefix('-').unwrap_or(rest);
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = rest.parse().ok()?;
    if n == 0 {
        return None;
    }
    Some(format!("CLK-{n:03}"))
}

fn next_id(clocks: &[Clock]) -> String {
    let max = clocks
        .iter()
        .filter_map(|c| {
            c.id.strip_prefix("CLK-")
                .and_then(|n| n.parse::<u32>().ok())
        })
        .max()
        .unwrap_or(0);
    format!("CLK-{:03}", max + 1)
}

/// Planned clock updates for a world-time advance, validated before writing
/// `world-time.yaml` so an incompatible or broken `clocks.yaml` aborts cleanly
/// without leaving world time partially updated.
pub struct WorldTimeAdvancePlan {
    data: ClocksFile,
    lines: Vec<String>,
    changed: bool,
}

/// Validates `clocks.yaml` (if present) and computes the updates that will
/// occur when world time reaches `elapsed_days`, without writing anything.
pub fn plan_advance_on_world_time(save: &Path, elapsed_days: f64) -> Result<WorldTimeAdvancePlan> {
    if !path(save).is_file() {
        return Ok(WorldTimeAdvancePlan {
            data: ClocksFile::default(),
            lines: Vec::new(),
            changed: false,
        });
    }
    let mut data = load(save)?;
    let mut lines = Vec::new();
    let mut changed = false;

    for clock in &mut data.clocks {
        if clock.status != ClockStatus::Active {
            continue;
        }
        let Some(cadence) = clock.cadence_days.filter(|&d| d > 0) else {
            continue;
        };
        let delta = elapsed_days - clock.last_elapsed_days;
        if delta + 1e-9 < cadence as f64 {
            continue;
        }
        let steps = ((delta + 1e-9) / cadence as f64).floor() as u32;
        if steps == 0 {
            continue;
        }
        clock.last_elapsed_days = round9(clock.last_elapsed_days + steps as f64 * cadence as f64);
        let old = clock.filled;
        clock.filled = clock.filled.saturating_add(steps).min(clock.segments);
        changed = true;
        let mark = if clock.dm_only { "［DM］" } else { "" };
        if clock.filled >= clock.segments {
            clock.status = ClockStatus::Triggered;
            let effect = if clock.consequence.is_empty() {
                String::new()
            } else {
                format!("；后果：{}", clock.consequence)
            };
            lines.push(format!(
                "势力时钟 {}{mark}「{}」随时间推进：{old}/{} → {}/{} —— 已触发！{effect}",
                clock.id, clock.name, clock.segments, clock.filled, clock.segments
            ));
        } else {
            lines.push(format!(
                "势力时钟 {}{mark}「{}」随时间推进：{old}/{} → {}/{}（每 {cadence} 天 +1）",
                clock.id, clock.name, clock.segments, clock.filled, clock.segments
            ));
        }
    }

    Ok(WorldTimeAdvancePlan {
        data,
        lines,
        changed,
    })
}

/// Applies a validated [`WorldTimeAdvancePlan`] to `clocks.yaml` and the
/// session log.
pub fn apply_advance_plan(save: &Path, plan: WorldTimeAdvancePlan) -> Result<Vec<String>> {
    if plan.changed {
        store(save, &plan.data)?;
        for line in &plan.lines {
            log_line(save, line)?;
        }
    }
    Ok(plan.lines)
}

/// Called by `worldtime::run` (`Cmd::Advance`) after world time moves forward.
/// Never creates `clocks.yaml` if none exists.
pub fn advance_on_world_time(save: &Path, elapsed_days: f64) -> Result<Vec<String>> {
    let plan = plan_advance_on_world_time(save, elapsed_days)?;
    apply_advance_plan(save, plan)
}

pub fn run(save: &Path, cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::List { all } => {
            let data = load(save)?;
            let shown: Vec<&Clock> = data.clocks.iter().filter(|c| all || !c.dm_only).collect();
            if all {
                println!(
                    "势力/威胁时钟（{} 条；DM 视图，[DM] 开头 = 仅 DM 可见）：",
                    shown.len()
                );
            } else {
                println!(
                    "势力/威胁时钟（{} 条；玩家可见，`--all` 查看 DM 视图）：",
                    shown.len()
                );
            }
            if shown.is_empty() {
                println!(
                    "- （还没有时钟；`talkdnd clock add \"<标题>\" --faction \"<势力>\" --segments 6 --cadence-days 3 --consequence \"<后果>\"` 添加）"
                );
                return Ok(());
            }
            for c in shown {
                let dm = if all && c.dm_only { "[DM] " } else { "" };
                let fac = if c.faction.is_empty() {
                    String::new()
                } else {
                    format!("（{}）", c.faction)
                };
                let cadence = c
                    .cadence_days
                    .map(|d| format!("；每 {d} 天自动 +1"))
                    .unwrap_or_default();
                println!(
                    "- {dm}{} {} {}{} — {}{cadence}",
                    c.id,
                    c.bar(),
                    c.name,
                    fac,
                    c.status.zh()
                );
            }
        }
        Cmd::Show { id } => {
            let Some(cid) = canonical_id(&id) else {
                bail!("时钟 id 形如 CLK-001（收到 `{id}`）");
            };
            let data = load(save)?;
            let Some(c) = data.clocks.iter().find(|c| c.id == cid) else {
                bail!("时钟 {cid} 不存在（`talkdnd clock list --all` 查看全部）");
            };
            let dm = if c.dm_only {
                "［仅 DM 可见］"
            } else {
                "［玩家可见］"
            };
            println!("{}：{} {dm}", c.id, c.name);
            if !c.faction.is_empty() {
                println!("- 所属势力：{}", c.faction);
            }
            println!("- 进度：{}（状态：{}）", c.bar(), c.status.zh());
            if let Some(d) = c.cadence_days {
                println!(
                    "- 自动节奏：每 {d} 天 +1（上次计日：{}）",
                    c.last_elapsed_days
                );
            }
            if !c.consequence.is_empty() {
                println!("- 触发后果：{}", c.consequence);
            }
            if !c.notes.is_empty() {
                println!("- 备注：{}", c.notes);
            }
        }
        Cmd::Add {
            name,
            faction,
            segments,
            cadence_days,
            consequence,
            dm_only,
            note,
        } => {
            let name = name.trim();
            if name.is_empty() {
                bail!("时钟名称不能为空；存档未改动");
            }
            if !(MIN_SEGMENTS..=MAX_SEGMENTS).contains(&segments) {
                bail!(
                    "--segments 必须在 {MIN_SEGMENTS}..={MAX_SEGMENTS} 之间（收到 {segments}）；存档未改动"
                );
            }
            if cadence_days == Some(0) {
                bail!("--cadence-days 必须大于 0；存档未改动");
            }
            let mut data = load(save)?;
            let id = next_id(&data.clocks);
            let clock = Clock {
                id: id.clone(),
                name: name.to_string(),
                faction: faction.as_deref().map(str::trim).unwrap_or("").to_string(),
                segments,
                filled: 0,
                cadence_days,
                last_elapsed_days: current_world_days(save),
                consequence: consequence
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string(),
                status: ClockStatus::Active,
                dm_only,
                notes: note.as_deref().map(str::trim).unwrap_or("").to_string(),
            };
            let bar = clock.bar();
            data.clocks.push(clock);
            store(save, &data)?;
            let mark = if dm_only { "［DM］" } else { "" };
            let line = format!("势力时钟：新增 {id}{mark}「{name}」{bar}");
            log_line(save, &line)?;
            println!("已添加时钟 {id}{mark}：{name} {bar}");
        }
        Cmd::Tick { id, steps, reason } => {
            if steps == 0 {
                bail!("--steps 不能为 0；存档未改动");
            }
            let Some(cid) = canonical_id(&id) else {
                bail!("时钟 id 形如 CLK-001（收到 `{id}`）；存档未改动");
            };
            let mut data = load(save)?;
            let Some(c) = data.clocks.iter_mut().find(|c| c.id == cid) else {
                bail!("时钟 {cid} 不存在（`talkdnd clock list --all` 查看全部）；存档未改动");
            };
            if c.status == ClockStatus::Resolved {
                bail!("时钟 {cid} 已解决，不能再推进；存档未改动");
            }
            let old = c.filled;
            let new_val = (c.filled as i64 + steps as i64).clamp(0, c.segments as i64) as u32;
            c.filled = new_val;
            if c.filled >= c.segments {
                c.status = ClockStatus::Triggered;
            } else if c.status == ClockStatus::Triggered && c.filled < c.segments {
                c.status = ClockStatus::Active;
            }
            let mark = if c.dm_only { "［DM］" } else { "" };
            let why = reason
                .as_deref()
                .map(str::trim)
                .filter(|r| !r.is_empty())
                .map(|r| format!("（{r}）"))
                .unwrap_or_default();
            let suffix = if c.status == ClockStatus::Triggered {
                if c.consequence.is_empty() {
                    " —— 已触发！".to_string()
                } else {
                    format!(" —— 已触发！后果：{}", c.consequence)
                }
            } else {
                String::new()
            };
            let line = format!(
                "势力时钟 {cid}{mark}「{}」：{old}/{} → {}/{}{why}{suffix}",
                c.name, c.segments, c.filled, c.segments
            );
            let bar = c.bar();
            store(save, &data)?;
            log_line(save, &line)?;
            println!("{line} {bar}");
        }
        Cmd::Resolve { id, outcome } => {
            let outcome = outcome.trim();
            if outcome.is_empty() {
                bail!("--outcome 不能为空；存档未改动");
            }
            let Some(cid) = canonical_id(&id) else {
                bail!("时钟 id 形如 CLK-001（收到 `{id}`）；存档未改动");
            };
            let mut data = load(save)?;
            let Some(c) = data.clocks.iter_mut().find(|c| c.id == cid) else {
                bail!("时钟 {cid} 不存在（`talkdnd clock list --all` 查看全部）；存档未改动");
            };
            if c.status == ClockStatus::Resolved {
                bail!("时钟 {cid} 已是已解决状态；存档未改动");
            }
            c.status = ClockStatus::Resolved;
            if c.notes.is_empty() {
                c.notes = format!("结局：{outcome}");
            } else {
                c.notes.push_str(&format!("；结局：{outcome}"));
            }
            let mark = if c.dm_only { "［DM］" } else { "" };
            let line = format!("势力时钟 {cid}{mark}「{}」已解决：{outcome}", c.name);
            store(save, &data)?;
            log_line(save, &line)?;
            println!("{line}");
        }
    }
    Ok(())
}

/// Compact player-visible section for `talkdnd start` digest.
/// Returns `None` when `clocks.yaml` is missing or has no player-visible
/// active/triggered clocks (never leaks `dm_only` clocks).
pub fn digest_section(save: &Path) -> Option<String> {
    if !path(save).is_file() {
        return None;
    }
    let data = load(save).ok()?;
    let visible: Vec<&Clock> = data
        .clocks
        .iter()
        .filter(|c| !c.dm_only && c.status != ClockStatus::Resolved)
        .collect();
    if visible.is_empty() {
        return None;
    }
    let mut s = String::from("\n## 局势时钟（玩家可见；`talkdnd clock list`）\n\n");
    for c in visible {
        let fac = if c.faction.is_empty() {
            String::new()
        } else {
            format!("（{}）", c.faction)
        };
        let state = if c.status == ClockStatus::Triggered {
            "［已触发］"
        } else {
            ""
        };
        s += &format!("- {} {} {}{}{state}\n", c.id, c.bar(), c.name, fac);
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_save(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("talkdnd-clocks-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(p.join("Sessions")).unwrap();
        fs::write(p.join("Sessions/s.md"), "# log\n").unwrap();
        p
    }

    #[test]
    fn canonical_id_parsing() {
        assert_eq!(canonical_id("clk-1").as_deref(), Some("CLK-001"));
        assert_eq!(canonical_id("CLK007").as_deref(), Some("CLK-007"));
        assert_eq!(canonical_id("CLK-0"), None);
        assert_eq!(canonical_id("EV-001"), None);
    }

    #[test]
    fn clock_add_tick_trigger_and_resolve() {
        let save = temp_save("roundtrip");
        run(
            &save,
            Cmd::Add {
                name: "红手渗透城门".into(),
                faction: Some("红手盗贼团".into()),
                segments: 4,
                cadence_days: Some(2),
                consequence: Some("夜半内应开门".into()),
                dm_only: false,
                note: None,
            },
        )
        .unwrap();
        run(
            &save,
            Cmd::Add {
                name: "巫妖暗中聚魂".into(),
                faction: Some("灰塔密教".into()),
                segments: 6,
                cadence_days: Some(3),
                consequence: Some("墓园亡灵苏醒".into()),
                dm_only: true,
                note: None,
            },
        )
        .unwrap();

        let data = load(&save).unwrap();
        assert_eq!(data.clocks.len(), 2);
        assert_eq!(data.clocks[0].id, "CLK-001");
        assert_eq!(data.clocks[1].id, "CLK-002");

        // Digest hides dm_only clock.
        let sec = digest_section(&save).unwrap();
        assert!(sec.contains("CLK-001"), "{sec}");
        assert!(!sec.contains("CLK-002"), "{sec}");
        assert!(!sec.contains("巫妖"), "{sec}");

        // Tick +2, then -1, then +3 -> triggers at 4/4.
        run(
            &save,
            Cmd::Tick {
                id: "clk-1".into(),
                steps: 2,
                reason: Some("守卫被收买".into()),
            },
        )
        .unwrap();
        assert_eq!(load(&save).unwrap().clocks[0].filled, 2);

        run(
            &save,
            Cmd::Tick {
                id: "CLK-001".into(),
                steps: -1,
                reason: Some("玩家截获密信".into()),
            },
        )
        .unwrap();
        assert_eq!(load(&save).unwrap().clocks[0].filled, 1);

        run(
            &save,
            Cmd::Tick {
                id: "CLK-001".into(),
                steps: 3,
                reason: Some("忽视警告".into()),
            },
        )
        .unwrap();
        let c0 = &load(&save).unwrap().clocks[0];
        assert_eq!(c0.filled, 4);
        assert_eq!(c0.status, ClockStatus::Triggered);

        // Resolve removes it from digest.
        run(
            &save,
            Cmd::Resolve {
                id: "CLK-001".into(),
                outcome: "城门混战后击退盗贼团".into(),
            },
        )
        .unwrap();
        assert_eq!(load(&save).unwrap().clocks[0].status, ClockStatus::Resolved);
        assert!(digest_section(&save).is_none());

        let _ = fs::remove_dir_all(&save);
    }

    #[test]
    fn world_time_advance_ticks_cadence_clocks() {
        let save = temp_save("cadence");
        // No clocks.yaml -> no-op and file not created.
        assert!(advance_on_world_time(&save, 5.0).unwrap().is_empty());
        assert!(!path(&save).exists());

        run(
            &save,
            Cmd::Add {
                name: "商队围困".into(),
                faction: Some("山贼".into()),
                segments: 3,
                cadence_days: Some(2),
                consequence: Some("商队粮尽投降".into()),
                dm_only: false,
                note: None,
            },
        )
        .unwrap();

        // Advance 1 day (< cadence 2): no tick.
        assert!(advance_on_world_time(&save, 1.0).unwrap().is_empty());
        assert_eq!(load(&save).unwrap().clocks[0].filled, 0);

        // Advance to day 2.5 -> 1 tick (last_elapsed_days becomes 2.0).
        let lines = advance_on_world_time(&save, 2.5).unwrap();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("0/3 → 1/3"), "{lines:?}");
        assert_eq!(load(&save).unwrap().clocks[0].filled, 1);

        // Advance to day 6.0 -> 2 more ticks -> 3/3 Triggered!
        let lines = advance_on_world_time(&save, 6.0).unwrap();
        assert_eq!(lines.len(), 1);
        assert!(
            lines[0].contains("已触发") && lines[0].contains("商队粮尽投降"),
            "{lines:?}"
        );
        assert_eq!(
            load(&save).unwrap().clocks[0].status,
            ClockStatus::Triggered
        );

        let _ = fs::remove_dir_all(&save);
    }
}
