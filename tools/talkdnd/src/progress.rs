//! XP, level-up and loot/gold bookkeeping for a save.
//!
//! The ledger is `Saves/<slot>/progress.yaml` (XP per character, coins and
//! items per character plus a shared `party` pool). Level-up edits the
//! character sheet's `combat yaml` block (level, HP, proficiency, hit dice and
//! proficiency-based bonuses) and lists the class features gained; choices
//! (ASI, subclass, spells) stay with the player and the DM.

use crate::check::{self, Sheet};
use crate::save;
use anyhow::{anyhow, bail, Context, Result};
use combat_sim::fsutil::atomic_write;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const FILE: &str = "progress.yaml";
pub const PARTY: &str = "party";

/// XP needed for each level (index 0 = level 1); same in 2014 and 2024.
pub const XP_TABLE: [i64; 20] = [
    0, 300, 900, 2700, 6500, 14000, 23000, 34000, 48000, 64000, 85000, 100000, 120000, 140000,
    165000, 195000, 225000, 265000, 305000, 355000,
];

pub fn level_for_xp(xp: i64) -> i32 {
    XP_TABLE.iter().rposition(|t| xp >= *t).unwrap_or(0) as i32 + 1
}

pub fn prof_for_level(level: i32) -> i32 {
    2 + (level.clamp(1, 20) - 1) / 4
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Purse {
    /// Total value in copper pieces (coins are kept as one value; `show`
    /// prints it as gp/sp/cp).
    #[serde(default)]
    pub cp: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Progress {
    /// On-disk schema; 0 and 1 are compatible, newer versions are refused.
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub xp: BTreeMap<String, i64>,
    #[serde(default)]
    pub purses: BTreeMap<String, Purse>,
    /// Every XP award and milestone level, oldest first (added in 0.1.7;
    /// older ledgers simply start with an empty log).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xp_log: Vec<XpEntry>,
    /// Optional custom adventure track (`[{name, level}]`); overrides the
    /// built-in one for the save's adventure.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub track: Vec<TrackStep>,
    /// Current scene/location label, recorded by `talkdnd scene` and shown by
    /// `talkdnd known` / `talkdnd start`. Additive; older ledgers lack it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct XpEntry {
    pub date: String,
    pub category: String,
    pub reason: String,
    /// XP each recipient actually received (after the cap).
    pub each: i64,
    pub to: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<String>,
    /// Milestone level reached (category `milestone-major`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<i32>,
    /// XP withheld by the hybrid cap, per recipient.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub capped: BTreeMap<String, i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TrackStep {
    pub name: String,
    pub level: i32,
}

/// Award categories. Levels for major story beats come from
/// `level-up --milestone`, never from `xp add`.
pub const CATEGORIES: [&str; 6] = [
    "combat",
    "noncombat",
    "quest",
    "discovery",
    "roleplay",
    "milestone-minor",
];

/// 2014 DMG p.82: XP thresholds per character (easy, medium, hard, deadly).
pub const THRESHOLDS_2014: [[i64; 4]; 20] = [
    [25, 50, 75, 100],
    [50, 100, 150, 200],
    [75, 150, 225, 400],
    [125, 250, 375, 500],
    [250, 500, 750, 1100],
    [300, 600, 900, 1400],
    [350, 750, 1100, 1700],
    [450, 900, 1400, 2100],
    [550, 1100, 1600, 2400],
    [600, 1200, 1900, 2800],
    [800, 1600, 2400, 3600],
    [1000, 2000, 3000, 4500],
    [1100, 2200, 3400, 5100],
    [1250, 2500, 3800, 5700],
    [1400, 2800, 4300, 6400],
    [1600, 3200, 4800, 7200],
    [2000, 3900, 5900, 8800],
    [2100, 4200, 6300, 9500],
    [2400, 4900, 7300, 10900],
    [2800, 5700, 8500, 12700],
];

/// 2024 DMG ch.4: XP budget per character (low, moderate, high).
pub const BUDGET_2024: [[i64; 3]; 20] = [
    [50, 75, 100],
    [100, 150, 200],
    [150, 225, 400],
    [250, 375, 500],
    [500, 750, 1100],
    [600, 1000, 1400],
    [750, 1300, 1700],
    [1000, 1700, 2100],
    [1300, 2000, 2600],
    [1600, 2300, 3100],
    [1900, 2900, 4100],
    [2200, 3700, 4700],
    [2600, 4200, 5400],
    [2900, 4900, 6200],
    [3300, 5400, 7800],
    [3800, 6100, 9800],
    [4500, 7200, 11700],
    [5000, 8700, 14200],
    [5500, 10700, 17200],
    [6400, 13200, 22000],
];

/// Per-character XP for a difficulty at a level, from the save's ruleset
/// table. 2014 names easy/medium/hard/deadly, 2024 low/moderate/high; the
/// other edition's names are mapped to the nearest step.
pub fn difficulty_xp(ruleset: &str, difficulty: &str, level: i32) -> Result<i64> {
    let i = (level.clamp(1, 20) - 1) as usize;
    let d = difficulty.to_lowercase();
    if ruleset == "2014" {
        let k = match d.as_str() {
            "easy" | "low" => 0,
            "medium" | "moderate" => 1,
            "hard" | "high" => 2,
            "deadly" => 3,
            _ => bail!("2014 difficulty is easy, medium, hard or deadly"),
        };
        Ok(THRESHOLDS_2014[i][k])
    } else {
        let k = match d.as_str() {
            "low" | "easy" => 0,
            "moderate" | "medium" => 1,
            "high" | "hard" | "deadly" => 2,
            _ => bail!("2024 difficulty is low, moderate or high"),
        };
        Ok(BUDGET_2024[i][k])
    }
}

/// Built-in adventure tracks (expected party level per chapter).
pub fn builtin_track(adventure: &str) -> Vec<TrackStep> {
    let a = adventure.to_lowercase();
    if a.contains("golden-vault") || a.contains("golden vault") {
        // Keys from the Golden Vault p.5, Heist Adventures table.
        [
            ("The Murkmire Malevolence", 1),
            ("The Stygian Gambit", 2),
            ("Reach for the Stars", 3),
            ("Prisoner 13", 4),
            ("Tockworth's Clockworks", 5),
            ("Masterpiece Imbroglio", 5),
            ("Axe from the Grave", 6),
            ("Vidorant's Vault", 7),
            ("Shard of the Accursed", 8),
            ("Heart of Ashes", 8),
            ("Affair on the Concordant Express", 9),
            ("Party at Paliset Hall", 10),
            ("Fire and Darkness", 11),
        ]
        .iter()
        .map(|(n, l)| TrackStep {
            name: n.to_string(),
            level: *l,
        })
        .collect()
    } else {
        Vec::new()
    }
}

/// The adventure named by the save (`campaign.yaml` adventures / name).
pub fn save_adventure(save_dir: &Path) -> String {
    let mut s = fs::read_to_string(save_dir.join("combat/campaign.yaml")).unwrap_or_default();
    s += &fs::read_to_string(save_dir.join("chargen.json")).unwrap_or_default();
    s
}

pub fn track(save_dir: &Path, p: &Progress) -> Vec<TrackStep> {
    if !p.track.is_empty() {
        return p.track.clone();
    }
    builtin_track(&save_adventure(save_dir))
}

fn norm_reason(r: &str) -> String {
    r.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// An award with the same reason for one of the same characters already exists.
fn duplicate<'a>(p: &'a Progress, reason: &str, ids: &[String]) -> Option<&'a XpEntry> {
    let r = norm_reason(reason);
    p.xp_log
        .iter()
        .find(|e| norm_reason(&e.reason) == r && e.to.iter().any(|t| ids.contains(t)))
}

/// What `xp add` should give.
pub struct Award<'a> {
    pub amount: Option<i64>,
    pub difficulty: Option<&'a str>,
    pub category: &'a str,
    pub to: &'a str,
    pub reason: &'a str,
    /// Allow a second award with the same reason (a repeatable event).
    pub again: bool,
}

impl Progress {
    pub fn path(save: &Path) -> PathBuf {
        save.join(FILE)
    }
    pub fn load(save: &Path) -> Result<Self> {
        let p = Self::path(save);
        if !p.is_file() {
            return Ok(Self::default());
        }
        let progress: Self = serde_norway::from_str(&fs::read_to_string(&p)?)
            .with_context(|| format!("{} is not valid", p.display()))?;
        if progress.version > 1 {
            bail!(
                "{}: unsupported progress schema version {} (this talkdnd supports 1); update talkdnd",
                p.display(),
                progress.version
            );
        }
        Ok(progress)
    }
    pub fn store(&self, save: &Path) -> Result<()> {
        let head = "# TalkDND progress ledger: XP per character (hybrid advancement, see xp_log), coins (as cp) and items per character and the shared `party` pool.\n# Edit with `talkdnd xp` / `talkdnd loot`; hand edits are flagged by `talkdnd check` (accept with `talkdnd integrity accept --reason`).\n";
        let mut current = self.clone();
        current.version = 1;
        let text = head.to_string() + &serde_norway::to_string(&current)?;
        atomic_write(Self::path(save), text.as_bytes())?;
        Ok(())
    }
}

/// `12gp 5sp 3cp` style.
pub fn coins(cp: i64) -> String {
    let sign = if cp < 0 { "-" } else { "" };
    let cp = cp.abs();
    let (gp, sp, c) = (cp / 100, (cp % 100) / 10, cp % 10);
    let mut parts = Vec::new();
    if gp > 0 {
        parts.push(format!("{gp} gp"));
    }
    if sp > 0 {
        parts.push(format!("{sp} sp"));
    }
    if c > 0 || parts.is_empty() {
        parts.push(format!("{c} cp"));
    }
    format!("{sign}{}", parts.join(" "))
}

/// Coin flags to copper: pp 1000, gp 100, ep 50, sp 10, cp 1.
pub fn to_cp(pp: i64, gp: i64, ep: i64, sp: i64, cp: i64) -> i64 {
    pp * 1000 + gp * 100 + ep * 50 + sp * 10 + cp
}

fn log(save_dir: &Path, line: &str) -> Result<()> {
    if let Some(l) = save::latest_log(save_dir) {
        save::append(
            &l,
            &format!("- [{}] {line}", chrono::Local::now().format("%H:%M")),
        )?;
    }
    Ok(())
}

/// Recipients: `all`/`party` = campaign party list, else comma-separated
/// names or ids resolved against the sheets.
fn recipients(save_dir: &Path, to: &str, sheets: &[Sheet]) -> Result<Vec<String>> {
    if to == "all" || to == PARTY {
        let ids = crate::start::party_ids(save_dir);
        if ids.is_empty() {
            bail!("the campaign has no party list; name the characters (--to a,b)");
        }
        return Ok(ids);
    }
    to.split(',')
        .map(|w| check::find(sheets, w.trim()).map(|s| s.id.clone()))
        .collect()
}

fn sheet_level(s: &Sheet) -> i32 {
    s.block.get("level").and_then(|v| v.as_i64()).unwrap_or(1) as i32
}

/// Hybrid advancement: XP for small quests and events, levels for big story
/// beats from `level-up --milestone`. XP can carry a character at most one
/// level past their sheet level; the rest is withheld (logged as `capped`).
pub fn xp_add(save_dir: &Path, aw: &Award) -> Result<Vec<String>> {
    if !CATEGORIES.contains(&aw.category) {
        bail!(
            "unknown category `{}`; use one of {} (major story beats: `level-up --milestone`)",
            aw.category,
            CATEGORIES.join(", ")
        );
    }
    if aw.reason.trim().is_empty() {
        bail!("--reason is required (it also prevents double awards)");
    }
    let sheets = check::sheets(save_dir);
    let ids = recipients(save_dir, aw.to, &sheets)?;
    let mut p = Progress::load(save_dir)?;
    if !aw.again {
        if let Some(e) = duplicate(&p, aw.reason, &ids) {
            bail!(
                "already awarded on {} for \"{}\" ({} XP each to {}); pass --again if this really happened twice",
                e.date,
                e.reason,
                e.each,
                e.to.join(", ")
            );
        }
    }
    let rs = save::edition(save_dir)?;
    let level_of = |id: &str| {
        sheets
            .iter()
            .find(|s| s.id == id)
            .map(sheet_level)
            .unwrap_or(1)
    };
    let total = match (aw.amount, aw.difficulty) {
        (Some(a), None) => a,
        (None, Some(d)) => ids
            .iter()
            .map(|id| difficulty_xp(&rs, d, level_of(id)))
            .sum::<Result<i64>>()?,
        (Some(_), Some(_)) => bail!("give an amount or --difficulty, not both"),
        (None, None) => bail!("give an amount or --difficulty"),
    };
    if total <= 0 {
        bail!("XP amount must be positive");
    }
    let each = total / ids.len() as i64;
    let mut out = Vec::new();
    let mut capped = BTreeMap::new();
    let mut given = Vec::new();
    for id in &ids {
        let lv = level_of(id);
        if !(1..=20).contains(&lv) {
            bail!("`{id}` has sheet level {lv}; fix the sheet (level must be 1..20) first");
        }
        let cur = p.xp.get(id).copied().unwrap_or(0);
        // Cap: never more than one level ahead of the sheet.
        let cap = XP_TABLE
            .get(lv as usize + 1)
            .map(|t| t - 1)
            .unwrap_or(i64::MAX);
        let new = (cur.max(0) + each).min(cap.max(cur));
        if new - cur < each {
            capped.insert(id.clone(), each - (new - cur));
        }
        given.push(new - cur);
        p.xp.insert(id.clone(), new);
        let mut line = format!("{id}: +{} → {new} XP (level {lv})", new - cur);
        if let Some(c) = capped.get(id) {
            line += &format!(" — {c} XP withheld: one level ahead is the most XP can carry; grant the next level with `level-up --milestone`");
        }
        if level_for_xp(new) > lv && level_for_xp(cur) <= lv {
            line += &format!(
                " — crossed the level {} threshold: level up at the next long rest or end of session (`talkdnd level-up {id}`), or hold it for the coming milestone",
                lv + 1
            );
        }
        out.push(line);
    }
    if total % ids.len() as i64 != 0 {
        out.push(format!(
            "{} XP left over after the even split",
            total % ids.len() as i64
        ));
    }
    p.xp_log.push(XpEntry {
        date: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        category: aw.category.to_string(),
        reason: aw.reason.trim().to_string(),
        each,
        to: ids.clone(),
        difficulty: aw.difficulty.map(str::to_string),
        level: None,
        capped,
    });
    p.store(save_dir)?;
    let diff = aw
        .difficulty
        .map(|d| format!("，{d} 难度"))
        .unwrap_or_default();
    log(
        save_dir,
        &format!(
            "经验（{}：{}{diff}）：{total} XP，{} 人各 {each}",
            aw.category,
            aw.reason.trim(),
            ids.len()
        ),
    )?;
    Ok(out)
}

pub fn xp_show(save_dir: &Path) -> Result<Vec<String>> {
    let sheets = check::sheets(save_dir);
    let p = Progress::load(save_dir)?;
    let mut out = vec!["advancement: hybrid — XP for small quests and events; levels for major story beats (`level-up --milestone --reason`)".to_string()];
    let mut party_lv = i32::MAX;
    for s in &sheets {
        let xp = p.xp.get(&s.id).copied().unwrap_or(0);
        let lv = sheet_level(s);
        party_lv = party_lv.min(lv);
        let next = XP_TABLE
            .get(lv as usize)
            .map_or("max".to_string(), |t| t.to_string());
        let ready = if level_for_xp(xp) > lv {
            "  ← level-up ready (long rest / end of session)"
        } else {
            ""
        };
        out.push(format!(
            "{} ({}): level {lv}, {xp} XP, next {next}{ready}",
            s.name, s.id
        ));
    }
    let t = track(save_dir, &p);
    if !t.is_empty() && party_lv != i32::MAX {
        out.push("adventure track (expected party level):".into());
        for st in &t {
            let mark = if st.level == party_lv {
                "  ← party level"
            } else {
                ""
            };
            out.push(format!("  L{:<2} {}{mark}", st.level, st.name));
        }
        if let Some(n) = t.iter().find(|st| st.level > party_lv) {
            out.push(format!(
                "next level-up by milestone: finishing the current level-{party_lv} chapter, before \"{}\" (level {})",
                n.name, n.level
            ));
        }
    }
    if let Some(e) = p.xp_log.last() {
        out.push(format!(
            "last award: {} {} \"{}\" ({} each)",
            e.date, e.category, e.reason, e.each
        ));
    }
    Ok(out)
}

mod level_up;
#[cfg(test)]
use level_up::block_bounds;
pub use level_up::{level_up, level_up_with_opts, LevelUp};
pub(crate) use level_up::{rebuild_class_derived, rebuild_classes_derived, spell_ability};

/// `talkdnd scene <name>`: record the current scene/location in the save and
/// log it. Also printed by `talkdnd known` and `talkdnd start`.
pub fn set_scene(save_dir: &Path, scene: &str) -> Result<String> {
    let scene = scene.trim();
    if scene.is_empty() {
        bail!("scene name is empty");
    }
    let mut p = Progress::load(save_dir)?;
    p.scene = Some(scene.to_string());
    p.store(save_dir)?;
    let line = format!("场景：{scene}");
    log(save_dir, &line)?;
    Ok(line)
}

pub fn scene(save_dir: &Path) -> Option<String> {
    Progress::load(save_dir).ok().and_then(|p| p.scene)
}

pub enum LootOp<'a> {
    Add {
        to: &'a str,
        cp: i64,
        items: &'a [String],
    },
    Spend {
        from: &'a str,
        cp: i64,
        items: &'a [String],
    },
    Give {
        from: &'a str,
        to: &'a str,
        cp: i64,
        items: &'a [String],
    },
    Split,
}

fn purse_key(save_dir: &Path, who: &str, sheets: &[Sheet]) -> Result<String> {
    if who == PARTY || who == "all" {
        return Ok(PARTY.into());
    }
    let _ = save_dir;
    Ok(check::find(sheets, who)?.id.clone())
}

fn take(p: &mut Purse, who: &str, cp: i64, items: &[String]) -> Result<()> {
    if cp > p.cp {
        bail!("{who} has only {}", coins(p.cp));
    }
    for it in items {
        let i = p
            .items
            .iter()
            .position(|x| x.eq_ignore_ascii_case(it))
            .ok_or_else(|| anyhow!("{who} has no `{it}`"))?;
        p.items.remove(i);
    }
    p.cp -= cp;
    Ok(())
}

pub fn loot(save_dir: &Path, op: LootOp, reason: Option<&str>) -> Result<Vec<String>> {
    let sheets = check::sheets(save_dir);
    let mut p = Progress::load(save_dir)?;
    let why = reason.map(|r| format!("（{r}）")).unwrap_or_default();
    let what = |cp: i64, items: &[String]| {
        let mut v = Vec::new();
        if cp != 0 {
            v.push(coins(cp));
        }
        v.extend(items.iter().cloned());
        v.join("、")
    };
    let line = match op {
        LootOp::Add { to, cp, items } => {
            let k = purse_key(save_dir, to, &sheets)?;
            let e = p.purses.entry(k.clone()).or_default();
            e.cp += cp;
            e.items.extend(items.iter().cloned());
            format!("战利品{why}：{k} 获得 {}", what(cp, items))
        }
        LootOp::Spend { from, cp, items } => {
            let k = purse_key(save_dir, from, &sheets)?;
            take(p.purses.entry(k.clone()).or_default(), &k, cp, items)?;
            format!("花费{why}：{k} 支出 {}", what(cp, items))
        }
        LootOp::Give {
            from,
            to,
            cp,
            items,
        } => {
            let a = purse_key(save_dir, from, &sheets)?;
            let b = purse_key(save_dir, to, &sheets)?;
            take(p.purses.entry(a.clone()).or_default(), &a, cp, items)?;
            let e = p.purses.entry(b.clone()).or_default();
            e.cp += cp;
            e.items.extend(items.iter().cloned());
            format!("转交{why}：{a} → {b} {}", what(cp, items))
        }
        LootOp::Split => {
            let ids = crate::start::party_ids(save_dir);
            if ids.is_empty() {
                bail!("the campaign has no party list");
            }
            let pool = p.purses.entry(PARTY.into()).or_default();
            let each = pool.cp / ids.len() as i64;
            pool.cp -= each * ids.len() as i64;
            for id in &ids {
                p.purses.entry(id.clone()).or_default().cp += each;
            }
            format!(
                "分钱{why}：公共钱袋每人 {}，余 {}",
                coins(each),
                coins(p.purses[PARTY].cp)
            )
        }
    };
    p.store(save_dir)?;
    log(save_dir, &line)?;
    let mut out = vec![line];
    out.extend(loot_show_with(&p));
    Ok(out)
}

fn loot_show_with(p: &Progress) -> Vec<String> {
    p.purses
        .iter()
        .map(|(k, v)| {
            let items = if v.items.is_empty() {
                String::new()
            } else {
                format!("; {}", v.items.join(", "))
            };
            format!("  {k}: {}{items}", coins(v.cp))
        })
        .collect()
}

pub fn loot_show(save_dir: &Path) -> Result<Vec<String>> {
    Ok(loot_show_with(&Progress::load(save_dir)?))
}

#[cfg(test)]
mod tests;
