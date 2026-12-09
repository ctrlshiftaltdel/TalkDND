//! Local-growth sandbox starter (`Saves/<slot>/sandbox.yaml`) for original
//! campaigns (`adventure none`) and player co-authored world facts.
//!
//! Follows the 2024 DMG Chapter 5 "Start Local" pattern: one starting town,
//! 2-3 nearby points of interest (POIs), and one active local crisis. The world
//! grows organically as the party explores (`sandbox poi add|status`) and
//! co-authors setting details (`sandbox fact add`), which are persisted into
//! `sandbox.yaml`, `canon.md`, and the active session log.

use crate::save::{self, append};
use anyhow::{bail, Context, Result};
use clap::Subcommand;
use combat_sim::fsutil::atomic_write;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const FILE: &str = "sandbox.yaml";

fn version_one() -> u32 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PoiStatus {
    #[default]
    Unvisited,
    Visited,
    Resolved,
}

impl PoiStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unvisited => "unvisited",
            Self::Visited => "visited",
            Self::Resolved => "resolved",
        }
    }

    pub fn zh(self) -> &'static str {
        match self {
            Self::Unvisited => "未探索",
            Self::Visited => "已探访",
            Self::Resolved => "已解决",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "unvisited" | "未探索" => Ok(Self::Unvisited),
            "visited" | "已探访" => Ok(Self::Visited),
            "resolved" | "已解决" => Ok(Self::Resolved),
            other => bail!("兴趣点状态只能是 unvisited、visited、resolved（收到 `{other}`）"),
        }
    }
}

impl<'de> Deserialize<'de> for PoiStatus {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        PoiStatus::parse(&value).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Town {
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vibe: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Poi {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub distance: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hook: String,
    #[serde(default)]
    pub status: PoiStatus,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Crisis {
    #[serde(default)]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stakes: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub urgency: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CoAuthoredFact {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub scene: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub recorded: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Sandbox {
    #[serde(default = "version_one")]
    pub version: u32,
    #[serde(default)]
    pub town: Town,
    #[serde(default)]
    pub pois: Vec<Poi>,
    #[serde(default)]
    pub crisis: Crisis,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<CoAuthoredFact>,
}

impl Default for Sandbox {
    fn default() -> Self {
        Self {
            version: 1,
            town: Town::default(),
            pois: Vec::new(),
            crisis: Crisis::default(),
            facts: Vec::new(),
        }
    }
}

pub fn path(save: &Path) -> PathBuf {
    save.join(FILE)
}

pub fn load(save: &Path) -> Result<Option<Sandbox>> {
    let p = path(save);
    if !p.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
    let sb: Sandbox =
        serde_norway::from_str(&text).with_context(|| format!("invalid {}", p.display()))?;
    if sb.version != 1 {
        bail!(
            "{}: 不支持的 sandbox.yaml 版本 {}（本程序支持 1）",
            p.display(),
            sb.version
        );
    }
    Ok(Some(sb))
}

pub fn store(save: &Path, sb: &Sandbox) -> Result<()> {
    let body = format!(
        "# TalkDND local-growth sandbox starter (written by talkdnd; do not edit).\n{}",
        serde_norway::to_string(sb)?
    );
    atomic_write(path(save), body.as_bytes())
}

fn next_id(prefix: &str, existing: impl Iterator<Item = String>) -> String {
    let max = existing
        .filter_map(|id| id.strip_prefix(prefix).and_then(|n| n.parse::<u32>().ok()))
        .max()
        .unwrap_or(0);
    format!("{prefix}{:03}", max + 1)
}

fn parse_poi_spec(spec: &str) -> Result<(String, String, String)> {
    let parts: Vec<&str> = spec.split('|').map(str::trim).collect();
    let name = parts.first().copied().unwrap_or_default();
    if name.is_empty() {
        bail!("--poi 名称不能为空（格式：\"名称 | 距离 | 钩子\" 或 \"名称\"）");
    }
    let distance = parts
        .get(1)
        .copied()
        .filter(|s| !s.is_empty())
        .unwrap_or("近郊")
        .to_string();
    let hook = parts.get(2).copied().unwrap_or_default().to_string();
    Ok((name.to_string(), distance, hook))
}

fn log_line(save: &Path, line: &str) -> Result<()> {
    if let Some(log) = save::latest_log(save) {
        append(
            &log,
            &format!("- [{}] {line}", chrono::Local::now().format("%H:%M")),
        )?;
    }
    Ok(())
}

fn append_canon(save: &Path, entry: &str) -> Result<()> {
    let p = save.join("canon.md");
    if !p.is_file() {
        atomic_write(&p, b"# \xe5\x8d\xb3\xe5\x85\xb4\xe5\xae\x9a\xe8\xae\xba\xef\xbc\x88\xe5\x85\xac\xe5\xbc\x80\xef\xbc\x89\n\n")?;
    }
    append(&p, entry)
}

/// CLI subcommands for `talkdnd sandbox`.
#[derive(Subcommand, Clone)]
pub enum Cmd {
    /// Show the current starting town, nearby POIs, active crisis, and co-authored facts
    Show,
    /// Initialize a local starting environment (1 town + 2-3 nearby POIs + 1 active crisis)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Init {
        /// Starting town or hub name
        #[arg(long)]
        town: String,
        /// One-sentence summary of the starting town
        #[arg(long, default_value = "")]
        summary: String,
        /// Sensory / atmosphere vibe of the town
        #[arg(long, default_value = "")]
        vibe: String,
        /// Active local crisis title
        #[arg(long)]
        crisis: String,
        /// What is happening right now
        #[arg(long, default_value = "")]
        crisis_summary: String,
        /// What goes wrong if the party does nothing
        #[arg(long, default_value = "")]
        stakes: String,
        /// Immediacy / timeframe of the crisis
        #[arg(long, default_value = "")]
        urgency: String,
        /// Nearby point of interest, repeatable: "名称 | 距离 | 钩子" (recommended: 2-3)
        #[arg(long = "poi")]
        pois: Vec<String>,
        /// Overwrite an existing sandbox.yaml
        #[arg(long)]
        force: bool,
    },
    /// Manage nearby points of interest (add as the world grows, or update status)
    Poi {
        #[command(subcommand)]
        cmd: PoiCmd,
    },
    /// Persist player co-authored world facts into sandbox.yaml, canon.md, and the session log
    Fact {
        #[command(subcommand)]
        cmd: FactCmd,
    },
}

#[derive(Subcommand, Clone)]
pub enum PoiCmd {
    /// Add a new nearby point of interest as the party explores
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Add {
        /// Point of interest name
        name: String,
        /// Relative travel distance (e.g. "半日路程", "城北两里")
        #[arg(long, default_value = "近郊")]
        distance: String,
        /// Rumor, hook, or notable landmark
        #[arg(long, default_value = "")]
        hook: String,
    },
    /// Update a POI status (`unvisited` | `visited` | `resolved`)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Status {
        /// POI id (e.g. POI-001)
        id: String,
        /// unvisited | visited | resolved
        status: String,
    },
}

#[derive(Subcommand, Clone)]
pub enum FactCmd {
    /// Persist a player co-authored setting detail into sandbox.yaml, canon.md, and the session log
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Add {
        /// The co-authored fact (e.g. "酒馆老板老莫是我多年前的旧识")
        text: Vec<String>,
        /// Who introduced this detail (default: player)
        #[arg(long, default_value = "player")]
        by: String,
    },
    /// List persisted co-authored facts
    List,
}

#[allow(clippy::too_many_arguments)]
pub fn init(
    save: &Path,
    town: &str,
    summary: &str,
    vibe: &str,
    crisis: &str,
    crisis_summary: &str,
    stakes: &str,
    urgency: &str,
    poi_specs: &[String],
    force: bool,
) -> Result<Vec<String>> {
    if path(save).is_file() && !force {
        bail!("sandbox.yaml 已存在；如需覆盖重建请加 --force，或用 `talkdnd sandbox poi add` 增量扩写");
    }
    let town = town.trim();
    if town.is_empty() {
        bail!("--town 不能为空");
    }
    let crisis = crisis.trim();
    if crisis.is_empty() {
        bail!("--crisis 不能为空");
    }
    let mut pois = Vec::new();
    for (idx, spec) in poi_specs.iter().enumerate() {
        let (name, distance, hook) = parse_poi_spec(spec)?;
        pois.push(Poi {
            id: format!("POI-{:03}", idx + 1),
            name,
            distance,
            hook,
            status: PoiStatus::Unvisited,
        });
    }
    let sb = Sandbox {
        version: 1,
        town: Town {
            name: town.to_string(),
            summary: summary.trim().to_string(),
            vibe: vibe.trim().to_string(),
        },
        pois,
        crisis: Crisis {
            title: crisis.to_string(),
            summary: crisis_summary.trim().to_string(),
            stakes: stakes.trim().to_string(),
            urgency: urgency.trim().to_string(),
        },
        facts: Vec::new(),
    };
    store(save, &sb)?;
    let line = format!(
        "沙盒起点已初始化：起始城镇「{}」，周边兴趣点 {} 处，当前危机「{}」",
        sb.town.name,
        sb.pois.len(),
        sb.crisis.title
    );
    log_line(save, &line)?;
    let mut out = vec![line];
    if sb.pois.len() < 2 {
        out.push(
            "提示：按局部生长原则，建议开局准备 2–3 个周边兴趣点（可用 `talkdnd sandbox poi add` 随时补充）"
                .to_string(),
        );
    }
    Ok(out)
}

pub fn add_poi(save: &Path, name: &str, distance: &str, hook: &str) -> Result<Vec<String>> {
    let name = name.trim();
    if name.is_empty() {
        bail!("兴趣点名称不能为空");
    }
    let mut sb = load(save)?.unwrap_or_default();
    let id = next_id("POI-", sb.pois.iter().map(|p| p.id.clone()));
    let poi = Poi {
        id: id.clone(),
        name: name.to_string(),
        distance: distance.trim().to_string(),
        hook: hook.trim().to_string(),
        status: PoiStatus::Unvisited,
    };
    sb.pois.push(poi);
    store(save, &sb)?;
    let line = format!("沙盒兴趣点新增 {id}：{name}（{}）", distance.trim());
    log_line(save, &line)?;
    Ok(vec![line])
}

pub fn set_poi_status(save: &Path, id: &str, status: &str) -> Result<Vec<String>> {
    let status = PoiStatus::parse(status)?;
    let Some(mut sb) = load(save)? else {
        bail!("sandbox.yaml 尚未初始化；先运行 `talkdnd sandbox init`");
    };
    let needle = id.trim();
    let Some(poi) = sb
        .pois
        .iter_mut()
        .find(|p| p.id.eq_ignore_ascii_case(needle))
    else {
        bail!("未找到兴趣点 `{needle}`");
    };
    let old = poi.status;
    let poi_id = poi.id.clone();
    let poi_name = poi.name.clone();
    if old == status {
        return Ok(vec![format!(
            "兴趣点 {poi_id}（{poi_name}）已是 {}（{}）；未改动",
            status.as_str(),
            status.zh()
        )]);
    }
    poi.status = status;
    store(save, &sb)?;
    let line = format!(
        "沙盒兴趣点 {poi_id}（{poi_name}）：{} → {}（{}）",
        old.as_str(),
        status.as_str(),
        status.zh()
    );
    log_line(save, &line)?;
    Ok(vec![line])
}

pub fn add_fact(save: &Path, text: &str, by: &str) -> Result<Vec<String>> {
    let text = text.trim();
    if text.is_empty() {
        bail!("共创事实内容不能为空");
    }
    if text.chars().any(char::is_control) {
        bail!("共创事实不能包含控制字符");
    }
    let by = by.trim();
    let by = if by.is_empty() { "player" } else { by };
    let mut sb = load(save)?.unwrap_or_default();
    let id = next_id("FACT-", sb.facts.iter().map(|f| f.id.clone()));
    let scene = crate::progress::scene(save).unwrap_or_default();
    let recorded = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    sb.facts.push(CoAuthoredFact {
        id: id.clone(),
        text: text.to_string(),
        by: by.to_string(),
        scene: scene.clone(),
        recorded: recorded.clone(),
    });
    store(save, &sb)?;
    let scene_tag = if scene.is_empty() {
        String::new()
    } else {
        format!("｜场景：{scene}")
    };
    append_canon(save, &format!("- [{id}] {text}（共创：{by}{scene_tag}）"))?;
    let line = format!("共创设定已持久化 {id}（{by}）：{text}");
    log_line(save, &line)?;
    Ok(vec![line])
}

pub fn show_lines(save: &Path) -> Result<Vec<String>> {
    let Some(sb) = load(save)? else {
        return Ok(vec![
            "尚未初始化沙盒起点（sandbox.yaml 不存在）。".to_string(),
            "原创团冷启动：`talkdnd sandbox init --town \"<城镇名>\" --crisis \"<当前危机>\" --poi \"<地点1> | <距离> | <钩子>\" --poi \"<地点2> | <距离> | <钩子>\"`".to_string(),
        ]);
    };
    let mut out = vec!["沙盒局部世界（sandbox.yaml v1）".to_string()];
    if !sb.town.name.is_empty() {
        let mut town_line = format!("- 起始城镇：{}", sb.town.name);
        if !sb.town.summary.is_empty() {
            town_line.push_str(&format!(" — {}", sb.town.summary));
        }
        if !sb.town.vibe.is_empty() {
            town_line.push_str(&format!("（氛围：{}）", sb.town.vibe));
        }
        out.push(town_line);
    }
    if !sb.crisis.title.is_empty() {
        let mut crisis_line = format!("- 当前危机：{}", sb.crisis.title);
        if !sb.crisis.summary.is_empty() {
            crisis_line.push_str(&format!(" — {}", sb.crisis.summary));
        }
        if !sb.crisis.stakes.is_empty() {
            crisis_line.push_str(&format!("；后果：{}", sb.crisis.stakes));
        }
        if !sb.crisis.urgency.is_empty() {
            crisis_line.push_str(&format!("；紧迫度：{}", sb.crisis.urgency));
        }
        out.push(crisis_line);
    }
    if sb.pois.is_empty() {
        out.push("- 周边兴趣点：无（`talkdnd sandbox poi add` 按需扩写）".to_string());
    } else {
        out.push(format!("- 周边兴趣点（{} 处）：", sb.pois.len()));
        for poi in &sb.pois {
            let mut line = format!(
                "  - {} {}［{}｜{}］",
                poi.id,
                poi.name,
                poi.status.zh(),
                if poi.distance.is_empty() {
                    "近郊"
                } else {
                    poi.distance.as_str()
                }
            );
            if !poi.hook.is_empty() {
                line.push_str(&format!(" — {}", poi.hook));
            }
            out.push(line);
        }
    }
    if sb.facts.is_empty() {
        out.push("- 玩家共创设定：无（`talkdnd sandbox fact add \"<设定>\"` 持久化）".to_string());
    } else {
        out.push(format!("- 玩家共创设定（{} 条）：", sb.facts.len()));
        for f in &sb.facts {
            out.push(format!("  - {}（{}）：{}", f.id, f.by, f.text));
        }
    }
    Ok(out)
}

pub fn fact_list_lines(save: &Path) -> Result<Vec<String>> {
    let Some(sb) = load(save)? else {
        return Ok(vec!["还没有持久化任何玩家共创设定。".to_string()]);
    };
    if sb.facts.is_empty() {
        return Ok(vec!["还没有持久化任何玩家共创设定。".to_string()]);
    }
    Ok(sb
        .facts
        .iter()
        .map(|f| format!("- {}（{}）：{}", f.id, f.by, f.text))
        .collect())
}

/// Optional digest section for `talkdnd start`. Read-only; returns `None` when
/// `sandbox.yaml` does not exist.
pub fn digest_section(save: &Path) -> Option<String> {
    let sb = load(save).ok().flatten()?;
    let mut out = String::from("\n## 沙盒起点（局部世界；`talkdnd sandbox show`）\n\n");
    if !sb.town.name.is_empty() {
        out += &format!("- 起始城镇：{}", sb.town.name);
        if !sb.town.summary.is_empty() {
            out += &format!(" — {}", sb.town.summary);
        }
        out.push('\n');
    }
    if !sb.crisis.title.is_empty() {
        out += &format!("- 当前危机：{}", sb.crisis.title);
        if !sb.crisis.stakes.is_empty() {
            out += &format!("（后果：{}）", sb.crisis.stakes);
        }
        out.push('\n');
    }
    if !sb.pois.is_empty() {
        let items: Vec<String> = sb
            .pois
            .iter()
            .map(|p| format!("{} {}［{}］", p.id, p.name, p.status.zh()))
            .collect();
        out += &format!("- 周边兴趣点：{}\n", items.join("；"));
    }
    if !sb.facts.is_empty() {
        out += &format!(
            "- 玩家共创设定：{} 条（已同步至 `canon.md`）\n",
            sb.facts.len()
        );
    }
    Some(out)
}

pub fn run(save: &Path, cmd: Cmd) -> Result<()> {
    let lines = match cmd {
        Cmd::Show => show_lines(save)?,
        Cmd::Init {
            town,
            summary,
            vibe,
            crisis,
            crisis_summary,
            stakes,
            urgency,
            pois,
            force,
        } => init(
            save,
            &town,
            &summary,
            &vibe,
            &crisis,
            &crisis_summary,
            &stakes,
            &urgency,
            &pois,
            force,
        )?,
        Cmd::Poi { cmd } => match cmd {
            PoiCmd::Add {
                name,
                distance,
                hook,
            } => add_poi(save, &name, &distance, &hook)?,
            PoiCmd::Status { id, status } => set_poi_status(save, &id, &status)?,
        },
        Cmd::Fact { cmd } => match cmd {
            FactCmd::Add { text, by } => add_fact(save, &text.join(" "), &by)?,
            FactCmd::List => fact_list_lines(save)?,
        },
    };
    for line in lines {
        println!("{line}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_save(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("talkdnd-sandbox-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Sessions")).unwrap();
        fs::write(dir.join("Sessions/2030-01-01-session-00.md"), "# log\n").unwrap();
        dir
    }

    #[test]
    fn sandbox_init_poi_and_fact_roundtrip() {
        let save = temp_save("roundtrip");
        assert!(digest_section(&save).is_none());

        let out = init(
            &save,
            "灰溪镇",
            "河谷口的伐木与商队中转镇",
            "潮湿木香与雾气",
            "北矿井失联",
            "近三天进山的矿工无一返回",
            "镇上的铁匠与商队将在一周内断料",
            "紧迫（3 天内）",
            &[
                "旧磨坊 | 城外半小时 | 夜间传出金属敲击声".into(),
                "北麓矿道 | 半日路程 | 入口立着新的警告木牌".into(),
            ],
            false,
        )
        .unwrap();
        assert!(out[0].contains("灰溪镇") && out[0].contains("2 处"));
        // Refuses overwrite without --force.
        assert!(init(&save, "灰溪镇", "", "", "危机", "", "", "", &[], false).is_err());

        // Add third POI and update status.
        let added = add_poi(&save, "雾林古塔", "一日路程", "据说藏着旧纪元路标").unwrap();
        assert!(added[0].contains("POI-003"));
        let st = set_poi_status(&save, "POI-001", "visited").unwrap();
        assert!(st[0].contains("unvisited → visited"));

        // Persist player co-authored fact.
        let fact = add_fact(&save, "酒馆老板老莫是我多年前在边防军里的旧识", "player").unwrap();
        assert!(fact[0].contains("FACT-001"));
        let canon = fs::read_to_string(save.join("canon.md")).unwrap();
        assert!(
            canon.contains("FACT-001") && canon.contains("酒馆老板老莫"),
            "{canon}"
        );

        // Digest section reflects everything.
        let sec = digest_section(&save).unwrap();
        assert!(sec.contains("## 沙盒起点"));
        assert!(sec.contains("灰溪镇"));
        assert!(sec.contains("北矿井失联"));
        assert!(sec.contains("POI-001 旧磨坊［已探访］"));
        assert!(sec.contains("玩家共创设定：1 条"));

        let log = fs::read_to_string(save.join("Sessions/2030-01-01-session-00.md")).unwrap();
        assert!(log.contains("沙盒起点已初始化"));
        assert!(log.contains("共创设定已持久化 FACT-001"));
        let _ = fs::remove_dir_all(&save);
    }
}
