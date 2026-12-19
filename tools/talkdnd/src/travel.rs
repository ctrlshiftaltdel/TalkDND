//! Travel pace planning and time commitment (2014 SRD 5.1 p.84-85 / 2024 SRD 5.2.1 p.12, p.192).
//!
//! `talkdnd travel plan` is strictly read-only.
//! `talkdnd travel commit` advances the v2 exact campaign clock once and appends
//! one structured `旅行步速：...` line to the newest session log.
//! Narrative `settings style pace` is never read or modified here.

use anyhow::{bail, Result};
use clap::{Subcommand, ValueEnum};
use combat_sim::campaign_time::SECONDS_PER_DAY;
use combat_sim::dice::{seeded_rng, step_rng, DiceRng};
use combat_sim::fsutil::atomic_write;
use std::path::Path;

const MAX_LEG_SECONDS: u64 = 7 * SECONDS_PER_DAY;
const EIGHT_HOURS_SECONDS: u64 = 8 * 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum Pace {
    Slow,
    Normal,
    Fast,
}

impl Pace {
    fn as_str(self) -> &'static str {
        match self {
            Pace::Slow => "slow",
            Pace::Normal => "normal",
            Pace::Fast => "fast",
        }
    }

    fn hourly_mph(self) -> f64 {
        match self {
            Pace::Fast => 4.0,
            Pace::Normal => 3.0,
            Pace::Slow => 2.0,
        }
    }

    fn daily_mpd(self) -> f64 {
        match self {
            Pace::Fast => 30.0,
            Pace::Normal => 24.0,
            Pace::Slow => 18.0,
        }
    }

    fn boost(self) -> Self {
        match self {
            Pace::Slow => Pace::Normal,
            Pace::Normal | Pace::Fast => Pace::Fast,
        }
    }
}

#[derive(clap::Args, Clone)]
pub struct PlanArgs {
    /// Travel pace: fast | normal | slow
    #[arg(long, value_enum)]
    pub pace: Pace,
    /// Distance in miles (uses hourly pace column 4/3/2 mi/h)
    #[arg(long, allow_hyphen_values = true)]
    pub miles: Option<String>,
    /// Whole travel days (uses daily pace column 30/24/18 mi/day)
    #[arg(long, allow_hyphen_values = true)]
    pub days: Option<String>,
    /// Terrain (2014: normal|open|difficult; 2024: arctic|coastal|desert|forest|grassland|hill|mountain|swamp|underdark|urban|waterborne)
    #[arg(long)]
    pub terrain: Option<String>,
    /// Good road (+1 max pace tier in 2024; rejected in 2014)
    #[arg(long)]
    pub good_road: bool,
}

#[derive(clap::Args, Clone)]
pub struct CommitArgs {
    /// Travel pace: fast | normal | slow
    #[arg(long, value_enum)]
    pub pace: Pace,
    /// Distance in miles (uses hourly pace column 4/3/2 mi/h)
    #[arg(long, allow_hyphen_values = true)]
    pub miles: Option<String>,
    /// Whole travel days (uses daily pace column 30/24/18 mi/day)
    #[arg(long, allow_hyphen_values = true)]
    pub days: Option<String>,
    /// Terrain (2014: normal|open|difficult; 2024: arctic|coastal|desert|forest|grassland|hill|mountain|swamp|underdark|urban|waterborne)
    #[arg(long)]
    pub terrain: Option<String>,
    /// Good road (+1 max pace tier in 2024; rejected in 2014)
    #[arg(long)]
    pub good_road: bool,
    /// Origin label (for the session log)
    #[arg(long)]
    pub from: Option<String>,
    /// Destination label (for the session log)
    #[arg(long)]
    pub to: Option<String>,
    /// Optional note (for the session log)
    #[arg(long)]
    pub note: Option<String>,
    /// Roll DMG foraging check (Survival vs DC 10/15/20; yields 1d6 + WIS lb food/water)
    #[arg(long)]
    pub forage: bool,
    /// Roll DMG navigation check (Survival vs DC 10/15; failure loses 1d6 hours)
    #[arg(long)]
    pub navigate: bool,
    /// Roll DMG weather table (temperature, wind, precipitation)
    #[arg(long)]
    pub weather: bool,
    /// Roll random encounter check (1d20 >= 18 triggers an encounter)
    #[arg(long)]
    pub encounter_check: bool,
    /// Roll forced-march CON save (DC 10 + extra hours beyond 8h)
    #[arg(long)]
    pub forced_march: bool,
    /// Ability/skill modifier used for exploration rolls (default: 0)
    #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
    pub check_mod: i32,
    /// Optional deterministic seed for exploration rolls (tests/replays)
    #[arg(long)]
    pub seed: Option<u64>,
}

#[derive(Subcommand, Clone)]
pub enum Cmd {
    /// Preview travel duration, effective pace, edition effects and reminders (read-only)
    Plan(Box<PlanArgs>),
    /// Advance the exact campaign clock once and log one travel line
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Commit(Box<CommitArgs>),
}

#[derive(Debug, Clone)]
struct TravelPlan {
    edition: String,
    chosen: Pace,
    effective: Pace,
    terrain_label: String,
    good_road: bool,
    rule_source: String,
    effect_text: &'static str,
    by_days: bool,
    distance_miles: f64,
    seconds: u64,
    reminders: Vec<String>,
}

pub fn run(root: &Path, save: &Path, cmd: Cmd) -> Result<()> {
    let _ = root;
    match cmd {
        Cmd::Plan(args) => {
            let plan = compute_plan(
                save,
                args.pace,
                args.miles.as_deref(),
                args.days.as_deref(),
                args.terrain.as_deref(),
                args.good_road,
            )?;
            for line in render_plan(&plan) {
                println!("{line}");
            }
            Ok(())
        }
        Cmd::Commit(args) => {
            let plan = compute_plan(
                save,
                args.pace,
                args.miles.as_deref(),
                args.days.as_deref(),
                args.terrain.as_deref(),
                args.good_road,
            )?;
            let mut wt = crate::worldtime::load(save)?;
            if !wt.enabled {
                bail!(
                    "世界时间未启用：先 `talkdnd time enable`（未启用时写命令被拒绝，存档未改动）"
                );
            }
            let Exploration {
                lines: exploration,
                rolls,
                delay_seconds,
            } = run_exploration_rolls(&plan, &args);
            let committed = plan
                .seconds
                .checked_add(delay_seconds)
                .ok_or_else(|| anyhow::anyhow!("旅行时间溢出"))?;
            wt.advance_seconds(committed)?;
            let total_seconds = wt
                .clock
                .as_ref()
                .expect("exact clock enabled by advance_seconds")
                .elapsed_seconds;
            wt.store(save)?;

            append_roll_log(save, &rolls)?;
            let mut log_entry = format_log_entry(
                &plan,
                committed,
                total_seconds,
                args.from.as_deref(),
                args.to.as_deref(),
                args.note.as_deref(),
            );
            if !exploration.is_empty() {
                log_entry.push_str(&format!("；探索检定：{}", exploration.join(" / ")));
            }
            if let Some(log) = crate::save::latest_log(save) {
                crate::save::append(
                    &log,
                    &format!("- [{}] {log_entry}", chrono::Local::now().format("%H:%M")),
                )?;
            }

            for line in render_plan(&plan) {
                println!("{line}");
            }
            if !plan.by_days
                && plan.seconds <= EIGHT_HOURS_SECONDS
                && committed > EIGHT_HOURS_SECONDS
            {
                let extra_hours = (committed - EIGHT_HOURS_SECONDS).div_ceil(3600);
                let max_dc = 10 + extra_hours;
                println!(
                    "- 提示：含迷航延迟后行程超过 8 小时（超出 {extra_hours} 小时），每多 1 小时须做体质豁免（DC = 10 + 超出小时数，最高 DC {max_dc}），失败获得 1 级力竭（由 DM 裁定，程序不自动掷骰/加力竭）"
                );
            }
            if !plan.by_days && plan.seconds < SECONDS_PER_DAY && committed >= SECONDS_PER_DAY {
                println!(
                    "- 提示：如跨日请用 `talkdnd time set --date <新日期>` 更新日期标签（程序不做历法算术）"
                );
            }
            for line in &exploration {
                println!("- 探索：{line}");
            }
            println!(
                "已提交旅行：+{} 秒（{}），提交后总秒数 {}",
                committed,
                fmt_hms(committed),
                total_seconds
            );
            Ok(())
        }
    }
}

fn parse_positive_float(flag: &str, raw: &str) -> Result<f64> {
    let s = raw.trim();
    let v: f64 = match s.parse::<f64>() {
        Ok(v) if v.is_finite() => v,
        _ => {
            eprintln!("error: --{flag} 需要一个有效数字（收到 `{s}`）");
            std::process::exit(2);
        }
    };
    if v <= 0.0 {
        bail!("--{flag} 必须大于 0（收到 `{s}`）；存档未改动");
    }
    Ok(v)
}

fn terrain_max_pace_2024(t: &str) -> Option<Pace> {
    match t {
        "arctic" | "grassland" => Some(Pace::Fast),
        "coastal" | "desert" | "forest" | "hill" | "underdark" | "urban" => Some(Pace::Normal),
        "mountain" | "swamp" => Some(Pace::Slow),
        _ => None,
    }
}

fn fmt_num(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub(crate) fn fmt_hms(seconds: u64) -> String {
    let h = seconds / 3600;
    let m = (seconds % 3600) / 60;
    let s = seconds % 60;
    if s == 0 {
        format!("{h}h {m}m")
    } else {
        format!("{h}h {m}m {s}s")
    }
}

fn compute_plan(
    save: &Path,
    chosen: Pace,
    miles_raw: Option<&str>,
    days_raw: Option<&str>,
    terrain_raw: Option<&str>,
    good_road: bool,
) -> Result<TravelPlan> {
    let by_days = match (miles_raw, days_raw) {
        (Some(_), Some(_)) => {
            eprintln!("error: --miles 和 --days 不能同时使用（短段用 --miles，整日用 --days）");
            std::process::exit(2);
        }
        (None, None) => {
            bail!("需要 --miles <英里> 或 --days <天数>；存档未改动");
        }
        (Some(_), None) => false,
        (None, Some(_)) => true,
    };

    let amount = if by_days {
        parse_positive_float("days", days_raw.expect("checked"))?
    } else {
        parse_positive_float("miles", miles_raw.expect("checked"))?
    };

    let edition = crate::save::edition(save)?;
    let (effective, speed_factor, terrain_label, rule_source, effect_text) = if edition == "2014" {
        if good_road {
            eprintln!("error: 2014 规则不支持 --good-road（仅 2024 SRD 5.2.1 p.192）");
            std::process::exit(2);
        }
        let terrain = terrain_raw
            .map(|t| t.trim().to_ascii_lowercase())
            .unwrap_or_else(|| "normal".to_string());
        let (factor, source) = match terrain.as_str() {
            "normal" | "open" => (1.0, "SRD 5.1 p.84".to_string()),
            "difficult" => (0.5, "SRD 5.1 p.84-85（困难地形距离减半）".to_string()),
            other => {
                eprintln!(
                    "error: 2014 规则的 --terrain 只接受 normal | open | difficult（收到 `{other}`）"
                );
                std::process::exit(2);
            }
        };
        let effect = match chosen {
            Pace::Fast => "被动感知（Wisdom）−5",
            Pace::Normal => "无",
            Pace::Slow => "可以潜行",
        };
        (chosen, factor, terrain, source, effect)
    } else {
        let terrain_opt = terrain_raw.map(|t| t.trim().to_ascii_lowercase());
        let (effective, terrain_label, source) = match terrain_opt.as_deref() {
            None => (
                chosen,
                if good_road {
                    "standard（良好道路）".to_string()
                } else {
                    "standard".to_string()
                },
                "SRD 5.2.1 p.12".to_string(),
            ),
            Some("waterborne") => {
                bail!("waterborne 水上航行按船速结算，不适用陆上旅行步速表，请由 DM 裁定并用 `talkdnd time advance`");
            }
            Some(t) => {
                let Some(base_max) = terrain_max_pace_2024(t) else {
                    eprintln!(
                        "error: 2024 规则的 --terrain 必须是 arctic|coastal|desert|forest|grassland|hill|mountain|swamp|underdark|urban|waterborne 之一（收到 `{t}`）"
                    );
                    std::process::exit(2);
                };
                let max_pace = if good_road {
                    base_max.boost()
                } else {
                    base_max
                };
                let eff = chosen.min(max_pace);
                let road_note = if good_road { " + 良好道路" } else { "" };
                (
                    eff,
                    format!("{t}{road_note}"),
                    format!(
                        "SRD 5.2.1 p.12, p.192（{t}{road_note} 最高 {}）",
                        max_pace.as_str()
                    ),
                )
            }
        };
        let effect = match effective {
            Pace::Fast => "Wis（感知/生存）与 Dex（隐匿）检定劣势",
            Pace::Normal => "Dex（隐匿）检定劣势",
            Pace::Slow => "Wis（感知/生存）检定优势",
        };
        (effective, 1.0, terrain_label, source, effect)
    };

    let (distance_miles, seconds_f) = if by_days {
        let mpd = effective.daily_mpd() * speed_factor;
        (amount * mpd, amount * SECONDS_PER_DAY as f64)
    } else {
        let mph = effective.hourly_mph() * speed_factor;
        (amount, (amount / mph) * 3600.0)
    };

    if !seconds_f.is_finite() || seconds_f < 1.0 || seconds_f > MAX_LEG_SECONDS as f64 {
        bail!(
            "本次旅行耗时超出单段范围（须在 1 秒～7 天 / {MAX_LEG_SECONDS} 秒之间），请拆段后重试；存档未改动"
        );
    }
    let seconds = seconds_f.round() as u64;
    if !(1..=MAX_LEG_SECONDS).contains(&seconds) {
        bail!(
            "本次旅行耗时 {seconds} 秒超出单段范围（1 秒～{MAX_LEG_SECONDS} 秒），请拆段后重试；存档未改动"
        );
    }

    let mut reminders = Vec::new();
    if !by_days && seconds > EIGHT_HOURS_SECONDS {
        let extra_hours = (seconds - EIGHT_HOURS_SECONDS).div_ceil(3600);
        let max_dc = 10 + extra_hours;
        reminders.push(format!(
            "提示：行程超过 8 小时（超出 {extra_hours} 小时），每多 1 小时须做体质豁免（DC = 10 + 超出小时数，最高 DC {max_dc}），失败获得 1 级力竭（由 DM 裁定，程序不自动掷骰/加力竭）"
        ));
    }
    if by_days || seconds >= SECONDS_PER_DAY {
        reminders.push(
            "提示：如跨日请用 `talkdnd time set --date <新日期>` 更新日期标签（程序不做历法算术）"
                .to_string(),
        );
    }

    Ok(TravelPlan {
        edition,
        chosen,
        effective,
        terrain_label,
        good_road,
        rule_source,
        effect_text,
        by_days,
        distance_miles,
        seconds,
        reminders,
    })
}

fn render_plan(plan: &TravelPlan) -> Vec<String> {
    let mut lines = Vec::new();
    let pace_line = if plan.chosen != plan.effective {
        format!(
            "玩家选择 {} → 实际步速 {}（{}）",
            plan.chosen.as_str(),
            plan.effective.as_str(),
            plan.rule_source
        )
    } else {
        format!(
            "旅行步速：{}（{}）",
            plan.effective.as_str(),
            plan.rule_source
        )
    };
    lines.push(format!("旅行计划（{} 规则）", plan.edition));
    lines.push(format!("- {pace_line}"));
    lines.push(format!(
        "- 地形：{}{}",
        plan.terrain_label,
        if plan.good_road && !plan.terrain_label.contains("良好道路") {
            "（良好道路）"
        } else {
            ""
        }
    ));
    lines.push(format!(
        "- 行程：{} 英里（{}）",
        fmt_num(plan.distance_miles),
        if plan.by_days {
            "按日列 30/24/18"
        } else {
            "按小时列 4/3/2"
        }
    ));
    lines.push(format!(
        "- 耗时：{} 秒（{}）",
        plan.seconds,
        fmt_hms(plan.seconds)
    ));
    lines.push(format!("- 步速效果：{}", plan.effect_text));
    for r in &plan.reminders {
        lines.push(format!("- {r}"));
    }
    lines
}

fn format_log_entry(
    plan: &TravelPlan,
    committed: u64,
    total_seconds: u64,
    from: Option<&str>,
    to: Option<&str>,
    note: Option<&str>,
) -> String {
    let route = match (
        from.map(str::trim).filter(|s| !s.is_empty()),
        to.map(str::trim).filter(|s| !s.is_empty()),
    ) {
        (Some(f), Some(t)) => format!("{f} → {t}，"),
        (Some(f), None) => format!("从 {f} 出发，"),
        (None, Some(t)) => format!("前往 {t}，"),
        (None, None) => String::new(),
    };
    let pace_text = if plan.chosen != plan.effective {
        format!(
            "玩家选择 {} → 实际步速 {}（{}）",
            plan.chosen.as_str(),
            plan.effective.as_str(),
            plan.terrain_label
        )
    } else {
        format!("{}（{}）", plan.effective.as_str(), plan.terrain_label)
    };
    let note_suffix = note
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|n| format!("；{n}"))
        .unwrap_or_default();
    format!(
        "旅行步速：{route}{} 英里，{pace_text}，+{} 秒（{}），总秒数 {total_seconds}{note_suffix}",
        fmt_num(plan.distance_miles),
        committed,
        fmt_hms(committed)
    )
}

fn append_roll_log(save: &Path, lines: &[String]) -> Result<()> {
    if lines.is_empty() {
        return Ok(());
    }
    let p = save.join("rolls.log");
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    let mut existing = match std::fs::read_to_string(&p) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err.into()),
    };
    for line in lines {
        existing.push_str(&format!("[{ts}] {line}\n"));
    }
    atomic_write(&p, existing.as_bytes())
}

#[derive(Default)]
struct Exploration {
    lines: Vec<String>,
    rolls: Vec<String>,
    delay_seconds: u64,
}

fn run_exploration_rolls(plan: &TravelPlan, args: &CommitArgs) -> Exploration {
    let mut result = Exploration::default();
    if !(args.forage || args.navigate || args.weather || args.encounter_check || args.forced_march)
    {
        return result;
    }
    let mut rng: Box<dyn DiceRng> = match args.seed {
        Some(s) => Box::new(seeded_rng(s)),
        None => Box::new(step_rng()),
    };
    let out = &mut result.lines;
    let m = args.check_mod;
    if args.forage {
        let dc = match plan.terrain_label.as_str() {
            t if t.contains("desert") || t.contains("arctic") || t.contains("underdark") => 20,
            t if t.contains("forest") || t.contains("coastal") || t.contains("grassland") => 10,
            _ => 15,
        };
        let d20 = rng.roll_die(20) as i32;
        let total = d20 + m;
        if total >= dc {
            let yield_die = rng.roll_die(6) as i32;
            let lb = (yield_die + m).max(1);
            result.rolls.push(format!("travel forage: 1d20({d20}){m:+}={total} vs DC {dc} PASS -> 1d6({yield_die}){m:+}={lb} lb"));
            out.push(format!(
                "觅食 PASS（{total} vs DC {dc}，获得 {lb} 磅口粮/淡水）"
            ));
        } else {
            result.rolls.push(format!(
                "travel forage: 1d20({d20}){m:+}={total} vs DC {dc} FAIL"
            ));
            out.push(format!("觅食 FAIL（{total} vs DC {dc}，无收获）"));
        }
    }
    if args.navigate {
        let dc = match plan.terrain_label.as_str() {
            t if t.contains("forest") || t.contains("swamp") || t.contains("underdark") => 15,
            _ => 10,
        };
        let d20 = rng.roll_die(20) as i32;
        let total = d20 + m;
        if total >= dc {
            result.rolls.push(format!(
                "travel navigate: 1d20({d20}){m:+}={total} vs DC {dc} PASS"
            ));
            out.push(format!("导航 PASS（{total} vs DC {dc}，路线准确）"));
        } else {
            let lost_h = rng.roll_die(6);
            result.delay_seconds = u64::from(lost_h) * 3600;
            result.rolls.push(format!(
                "travel navigate: 1d20({d20}){m:+}={total} vs DC {dc} FAIL -> lost 1d6({lost_h})h"
            ));
            out.push(format!(
                "导航 FAIL（{total} vs DC {dc}，迷航损失 {lost_h} 小时）"
            ));
        }
    }
    if args.weather {
        let t_roll = rng.roll_die(20);
        let w_roll = rng.roll_die(20);
        let p_roll = rng.roll_die(20);
        let temp = match t_roll {
            1..=14 => "正常气温",
            15..=17 => "严寒（-1d4×10°F）",
            _ => "酷热（+1d4×10°F）",
        };
        let wind = match w_roll {
            1..=12 => "无风",
            13..=17 => "轻风",
            _ => "强风（远程劣势，吹散雾气）",
        };
        let precip = match p_roll {
            1..=12 => "无降水",
            13..=17 => "小雨/小雪",
            _ => "暴雨/暴雪（轻度遮蔽，感知劣势）",
        };
        result.rolls.push(format!(
            "travel weather: temp=1d20({t_roll}), wind=1d20({w_roll}), precip=1d20({p_roll})"
        ));
        out.push(format!("天气：{temp} / {wind} / {precip}"));
    }
    if args.encounter_check {
        let d20 = rng.roll_die(20);
        let triggered = d20 >= 18;
        result.rolls.push(format!(
            "travel encounter-check: 1d20({d20}) -> {}",
            if triggered { "ENCOUNTER" } else { "clear" }
        ));
        out.push(format!(
            "随机遭遇检定：1d20={d20}（{}）",
            if triggered {
                "触发遭遇！"
            } else {
                "沿途平静"
            }
        ));
    }
    if args.forced_march {
        let total_seconds = plan.seconds.saturating_add(result.delay_seconds);
        let extra_hours = total_seconds
            .saturating_sub(EIGHT_HOURS_SECONDS)
            .div_ceil(3600)
            .max(1);
        let dc = 10 + extra_hours as i32;
        let d20 = rng.roll_die(20) as i32;
        let total = d20 + m;
        let pass = total >= dc;
        result.rolls.push(format!(
            "travel forced-march CON save: 1d20({d20}){m:+}={total} vs DC {dc} {}",
            if pass { "PASS" } else { "FAIL (+1 exhaustion)" }
        ));
        out.push(format!(
            "强行军 CON 豁免：{total} vs DC {dc}（{}）",
            if pass {
                "PASS"
            } else {
                "FAIL，获得 1 级力竭"
            }
        ));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn temp_save(tag: &str, ruleset: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("talkdnd-travel-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(p.join("combat")).unwrap();
        fs::create_dir_all(p.join("Sessions")).unwrap();
        fs::write(
            p.join("combat/campaign.yaml"),
            format!("ruleset: {ruleset}\n"),
        )
        .unwrap();
        fs::write(p.join("Sessions/2030-01-01-session-01.md"), "# s1\n").unwrap();
        p
    }

    #[test]
    fn travel_2014_difficult_terrain_halves_speed_and_isolates_2024_flags() {
        let save = temp_save("2014", "5e-srd");
        let normal = compute_plan(&save, Pace::Normal, Some("6"), None, None, false).unwrap();
        assert_eq!(normal.seconds, 7200);
        assert_eq!(normal.effective, Pace::Normal);

        let difficult = compute_plan(
            &save,
            Pace::Normal,
            Some("6"),
            None,
            Some("difficult"),
            false,
        )
        .unwrap();
        assert_eq!(difficult.seconds, 14400);
        assert_eq!(difficult.effective, Pace::Normal);
        assert!(difficult.rule_source.contains("SRD 5.1"));

        let day =
            compute_plan(&save, Pace::Fast, None, Some("1"), Some("difficult"), false).unwrap();
        assert_eq!(day.distance_miles, 15.0);
        assert_eq!(day.seconds, 86400);
        let _ = fs::remove_dir_all(&save);
    }

    #[test]
    fn travel_2024_clamps_terrain_and_applies_good_road_and_daily_table() {
        let save = temp_save("2024", "5.5e-srd");
        let clamped =
            compute_plan(&save, Pace::Fast, Some("6"), None, Some("mountain"), false).unwrap();
        assert_eq!(clamped.chosen, Pace::Fast);
        assert_eq!(clamped.effective, Pace::Slow);
        assert_eq!(clamped.seconds, 10800);
        let rendered = render_plan(&clamped).join("\n");
        assert!(rendered.contains("玩家选择 fast → 实际步速 slow"));

        let boosted =
            compute_plan(&save, Pace::Fast, Some("6"), None, Some("mountain"), true).unwrap();
        assert_eq!(boosted.effective, Pace::Normal);
        assert_eq!(boosted.seconds, 7200);

        let daily = compute_plan(&save, Pace::Fast, None, Some("1"), None, false).unwrap();
        assert_eq!(daily.distance_miles, 30.0);
        assert_eq!(daily.seconds, 86400);

        let water = compute_plan(
            &save,
            Pace::Normal,
            Some("6"),
            None,
            Some("waterborne"),
            false,
        );
        assert!(water.is_err());

        let forced = compute_plan(&save, Pace::Fast, Some("40"), None, None, false).unwrap();
        assert!(forced
            .reminders
            .iter()
            .any(|r| r.contains("DC = 10 + 超出小时数")));
        let _ = fs::remove_dir_all(&save);
    }

    #[test]
    fn travel_commit_requires_enabled_clock_and_writes_v2_and_log() {
        let save = temp_save("commit", "5.5e-srd");
        let err = run(
            &save,
            &save,
            Cmd::Commit(Box::new(CommitArgs {
                pace: Pace::Normal,
                miles: Some("3".into()),
                days: None,
                terrain: None,
                good_road: false,
                from: Some("营地".into()),
                to: Some("渡口".into()),
                note: None,
                forage: false,
                navigate: false,
                weather: false,
                encounter_check: false,
                forced_march: false,
                check_mod: 0,
                seed: None,
            })),
        )
        .unwrap_err();
        assert!(err.to_string().contains("世界时间未启用"));
        assert!(!save.join("world-time.yaml").exists());

        let wt = crate::worldtime::WorldTime {
            enabled: true,
            ..Default::default()
        };
        wt.store(&save).unwrap();

        run(
            &save,
            &save,
            Cmd::Commit(Box::new(CommitArgs {
                pace: Pace::Fast,
                miles: Some("6".into()),
                days: None,
                terrain: Some("mountain".into()),
                good_road: false,
                from: Some("山脚".into()),
                to: Some("山口".into()),
                note: Some("风雪".into()),
                forage: false,
                navigate: false,
                weather: false,
                encounter_check: false,
                forced_march: false,
                check_mod: 0,
                seed: None,
            })),
        )
        .unwrap();

        let after = crate::worldtime::load(&save).unwrap();
        assert_eq!(after.version, 2);
        assert_eq!(after.clock.as_ref().unwrap().elapsed_seconds, 10800);
        let log = fs::read_to_string(save.join("Sessions/2030-01-01-session-01.md")).unwrap();
        assert!(log.contains("旅行步速：山脚 → 山口，6 英里，玩家选择 fast → 实际步速 slow（mountain），+10800 秒（3h 0m），总秒数 10800；风雪"));
        let _ = fs::remove_dir_all(&save);
    }
}
