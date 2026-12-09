//! XP, level-up and loot/gold bookkeeping for a save.
//!
//! The ledger is `Saves/<slot>/progress.yaml` (XP per character, coins and
//! items per character plus a shared `party` pool). Level-up edits the
//! character sheet's `combat yaml` block (level, HP, proficiency, hit dice and
//! proficiency-based bonuses) and lists the class features gained; choices
//! (ASI, subclass, spells) stay with the player and the DM.

use crate::check::{self, Sheet};
use crate::{charsheet, classdata, data, save};
use anyhow::{anyhow, bail, Context, Result};
use combat_sim::dice::{DiceRng, RollMode};
use combat_sim::fsutil::atomic_write;
use combat_sim::roll::roll_command;
use serde::{Deserialize, Serialize};
use serde_norway::{Mapping, Value};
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

/// What the level-up changed, for printing.
#[derive(Debug, Default)]
pub struct LevelUp {
    pub lines: Vec<String>,
}

fn block_bounds(text: &str) -> Option<(usize, usize)> {
    let start = text.find("```combat yaml")?;
    let body = start + text[start..].find('\n')? + 1;
    let end = body + text[body..].find("\n```")?;
    Some((body, end))
}

pub(crate) fn class_of(s: &Sheet, text: &str, book: &classdata::Book) -> Option<String> {
    let notes = s
        .block
        .get("notes")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    // The `等级`/`Level` line of generated sheets, else the top of a hand-made one.
    let header = text
        .lines()
        .find(|l| l.contains("**等级**") || l.to_lowercase().contains("**level**"))
        .map(str::to_string)
        .unwrap_or_else(|| text.lines().take(8).collect::<Vec<_>>().join(" "))
        .to_lowercase();
    const ZH: &[(&str, &str)] = &[
        ("野蛮人", "barbarian"),
        ("吟游诗人", "bard"),
        ("牧师", "cleric"),
        ("德鲁伊", "druid"),
        ("战士", "fighter"),
        ("武僧", "monk"),
        ("圣武士", "paladin"),
        ("游侠", "ranger"),
        ("游荡者", "rogue"),
        ("术士", "sorcerer"),
        ("邪术师", "warlock"),
        ("魔契师", "warlock"),
        ("法师", "wizard"),
    ];
    book.classes
        .keys()
        .find(|c| {
            notes.split_whitespace().next() == Some(c.as_str()) || header.contains(c.as_str())
        })
        .cloned()
        .or_else(|| {
            // Longest match first ("术士" is inside other words less often than "士").
            let mut zh: Vec<_> = ZH.iter().filter(|(z, _)| header.contains(z)).collect();
            zh.sort_by_key(|(z, _)| std::cmp::Reverse(z.chars().count()));
            zh.first().map(|(_, c)| c.to_string())
        })
}

pub(crate) fn hit_die(s: &Sheet, class: Option<&str>, book: &classdata::Book) -> Option<i32> {
    s.block
        .get("resources")
        .and_then(|r| r.get("hit-dice"))
        .and_then(|h| h.get("die"))
        .and_then(|d| d.as_i64())
        .map(|d| d as i32)
        .filter(|d| *d >= 2)
        .or_else(|| {
            class
                .and_then(|c| book.classes.get(c))
                .and_then(|c| c.hit_die)
        })
        .or_else(|| class.and_then(data::class).map(|x| x.hit_die))
}

/// Rewrites `key: N` at the start of a block line.
fn set_scalar(lines: &mut [String], key: &str, val: i64) -> bool {
    for l in lines.iter_mut() {
        if l.starts_with(&format!("{key}:")) {
            let comment = l.find(" #").map(|i| l[i..].to_string()).unwrap_or_default();
            *l = format!("{key}: {val}{comment}");
            return true;
        }
    }
    false
}

/// `saves: {dex: 6, int: 1}` with each value passed through `f`.
fn map_flow(lines: &mut [String], key: &str, f: &dyn Fn(&str, i64) -> i64) {
    for l in lines.iter_mut() {
        let Some(rest) = l.strip_prefix(&format!("{key}:")) else {
            continue;
        };
        let inner = rest.trim().trim_start_matches('{').trim_end_matches('}');
        let parts: Vec<String> = inner
            .split(',')
            .filter_map(|kv| {
                let (k, v) = kv.split_once(':')?;
                let (k, v) = (k.trim(), v.trim());
                Some(match v.parse::<i64>() {
                    Ok(n) => format!("{k}: {}", f(k, n)),
                    Err(_) => format!("{k}: {v}"),
                })
            })
            .collect();
        *l = format!("{key}: {{{}}}", parts.join(", "));
    }
}

pub(crate) fn spell_ability(book: &classdata::Book, class: &str) -> Option<String> {
    book.class(class)
        .and_then(|c| c.spell_ability.clone())
        .or_else(|| {
            data::class(class)
                .and_then(|c| c.spell_ability)
                .map(str::to_string)
        })
}

fn subclass_of(
    text: &str,
    cf: Option<&charsheet::CharFile>,
    class: &str,
    book: &classdata::Book,
) -> Option<String> {
    if let Some(saved) = cf.and_then(|cf| cf.info.get("subclass")) {
        let slug = crate::chargen::slug(saved);
        if !slug.is_empty() {
            return Some(slug);
        }
    }
    let class_data = book.class(class)?;
    let header = text
        .lines()
        .find(|line| line.contains("**等级**") || line.to_lowercase().contains("**level**"))?;
    let lower = header.to_lowercase();
    class_data
        .subclasses
        .keys()
        .find(|id| {
            let id = id.to_lowercase();
            lower.contains(&format!("({id})")) || lower.contains(&format!("（{id}）"))
        })
        .cloned()
}

fn resource_entry(max: i32, recharge: &str) -> Mapping {
    let mut entry = Mapping::new();
    entry.insert(Value::String("max".into()), Value::from(i64::from(max)));
    entry.insert(
        Value::String("recharge".into()),
        Value::String(recharge.to_string()),
    );
    entry
}

fn is_spell_slot_or_points(key: &Value) -> bool {
    key.as_str().is_some_and(|key| {
        key.starts_with("spell-slot-")
            || key == "pact-slot"
            || key == "spell-points"
            || key.starts_with("spell-points-high-")
    })
}

fn is_hit_dice_key(key: &Value) -> bool {
    key.as_str()
        .is_some_and(|k| k == "hit-dice" || k.starts_with("hit-dice-d"))
}

fn class_hit_die(class: &str, book: &classdata::Book) -> Option<i32> {
    book.classes
        .get(class)
        .and_then(|c| c.hit_die)
        .or_else(|| data::class(class).map(|x| x.hit_die))
}

/// Computes DMG spell points and 6th–9th level high-slot gates from a class's
/// standard slot progression (Pact Magic is excluded and kept separate).
pub(crate) fn spell_points_from_slots(slots: &[i32]) -> (i32, Vec<usize>) {
    let rule = combat_sim::content::schema::SpellPointsRule::default();
    let mut total = 0i32;
    let mut high_levels = Vec::new();
    for (index, &count) in slots.iter().enumerate() {
        if count <= 0 {
            continue;
        }
        let level = index + 1;
        if let Some(cost) = rule.cost_for_level(level as u32) {
            total += count * cost;
        }
        if level >= 6 {
            high_levels.push(level);
        }
    }
    (total, high_levels)
}

/// Rebuild the class-derived parts of a combat block after a level-up or
/// subclass selection for a single class.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rebuild_class_derived(
    block: &mut Value,
    book: &classdata::Book,
    root: Option<&Path>,
    rs: &str,
    class: &str,
    subclass: Option<&str>,
    level: i32,
    spell_points: bool,
) {
    let entries = [charsheet::ClassEntry {
        id: class.to_string(),
        level,
        subclass: subclass.map(str::to_string),
        primary: true,
    }];
    rebuild_classes_derived(block, book, root, rs, &entries, spell_points);
}

/// Rebuild the class-derived parts of a combat block across one or more
/// classes: mixed or single Hit Dice pools, per-class resources (at each
/// class's own level), combined standard spell slots via edition-specific
/// ECL (or DMG spell points when enabled), separate Pact Magic (`pact-slot`
/// when combined with standard spellcasting), and spellcasting attack/DC.
/// Current resource values are preserved (clamped to new maxima); unknown
/// custom resources are never removed.
pub(crate) fn rebuild_classes_derived(
    block: &mut Value,
    book: &classdata::Book,
    root: Option<&Path>,
    rs: &str,
    classes: &[charsheet::ClassEntry],
    spell_points: bool,
) {
    if classes.is_empty() || !classes.iter().any(|c| book.class(&c.id).is_some()) {
        return;
    }
    let total_level: i32 = classes.iter().map(|c| c.level).sum::<i32>().max(1);
    let mut scores = BTreeMap::new();
    if let Some(abilities) = block.get("abilities") {
        for ability in data::ABILITIES {
            let score = abilities.get(ability).and_then(Value::as_i64).unwrap_or(10);
            scores.insert((*ability).to_string(), score as i32);
        }
    }
    let Value::Mapping(map) = block else {
        return;
    };
    let resources_key = Value::String("resources".into());
    let old_resources = match map.get(&resources_key) {
        Some(Value::Mapping(resources)) => resources.clone(),
        _ => Mapping::new(),
    };
    let mut resources = Mapping::new();
    for (key, value) in &old_resources {
        if !is_spell_slot_or_points(key) && !is_hit_dice_key(key) {
            resources.insert(key.clone(), value.clone());
        }
    }

    // 1. Hit dice pools (single die size -> `hit-dice`, mixed -> `hit-dice-dN`).
    let mut die_pools: BTreeMap<i32, i32> = BTreeMap::new();
    for entry in classes {
        let die = class_hit_die(&entry.id, book).unwrap_or(8);
        *die_pools.entry(die).or_insert(0) += entry.level;
    }
    if die_pools.len() == 1 {
        let (&die, &count) = die_pools.iter().next().unwrap();
        let key = Value::String("hit-dice".into());
        let mut entry = resource_entry(count, "long");
        entry.insert(Value::String("die".into()), Value::from(i64::from(die)));
        if let Some(current) = old_resources
            .get(&key)
            .and_then(|v| v.get("current"))
            .and_then(Value::as_i64)
        {
            entry.insert(
                Value::String("current".into()),
                Value::from(current.min(i64::from(count))),
            );
        }
        resources.insert(key, Value::Mapping(entry));
    } else {
        let old_single_hd = old_resources.get(Value::String("hit-dice".into()));
        let old_single_die = old_single_hd
            .and_then(|v| v.get("die"))
            .and_then(Value::as_i64)
            .map(|d| d as i32);
        let old_single_cur = old_single_hd
            .and_then(|v| v.get("current"))
            .and_then(Value::as_i64);
        for (&die, &count) in &die_pools {
            let key = Value::String(format!("hit-dice-d{die}"));
            let mut entry = resource_entry(count, "long");
            entry.insert(Value::String("die".into()), Value::from(i64::from(die)));
            let current = old_resources
                .get(&key)
                .and_then(|v| v.get("current"))
                .and_then(Value::as_i64)
                .or_else(|| {
                    if old_single_die == Some(die) {
                        old_single_cur
                    } else {
                        None
                    }
                });
            if let Some(current) = current {
                entry.insert(
                    Value::String("current".into()),
                    Value::from(current.min(i64::from(count))),
                );
            }
            resources.insert(key, Value::Mapping(entry));
        }
    }

    // 2. Per-class resources (evaluated at each class's own level).
    let mut seen_res_max: BTreeMap<String, i32> = BTreeMap::new();
    let mut pact_info: Option<(i32, i32)> = None;
    for cls in classes {
        if book.class(&cls.id).is_none() {
            continue;
        }
        let creation = crate::chargen::Creation {
            ruleset: Some(rs.to_string()),
            class: Some(cls.id.clone()),
            subclass: cls.subclass.clone(),
            level: cls.level,
            scores: scores.clone(),
            ..Default::default()
        };
        let generated = classdata::generate(&creation, book, root);
        if let Some(p) = generated.pact {
            pact_info = Some(p);
        }
        for resource in &generated.resources {
            if resource.id == "hit-dice" {
                continue;
            }
            let prev_max = seen_res_max.get(&resource.id).copied().unwrap_or(0);
            let effective_max = prev_max.max(resource.max);
            seen_res_max.insert(resource.id.clone(), effective_max);
            let key = Value::String(resource.id.clone());
            let current = old_resources
                .get(&key)
                .and_then(|value| value.get("current"))
                .and_then(Value::as_i64);
            let mut entry = resource_entry(effective_max, &resource.recharge);
            if let Some(regain) = resource.short_regain {
                entry.insert(
                    Value::String("short_rest_regain".into()),
                    Value::from(i64::from(regain)),
                );
            }
            if let Some(notes) = &resource.notes {
                entry.insert(Value::String("notes".into()), Value::String(notes.clone()));
            }
            if let Some(current) = current {
                entry.insert(
                    Value::String("current".into()),
                    Value::from(current.min(i64::from(effective_max))),
                );
            }
            resources.insert(key, Value::Mapping(entry));
        }
    }

    // 3. Combined standard Spellcasting slots (edition-specific ECL).
    let class_levels: Vec<(String, i32)> =
        classes.iter().map(|c| (c.id.clone(), c.level)).collect();
    let (_ecl, std_slots) = classdata::multiclass_slots(&class_levels, book, rs);
    let has_std_slots = std_slots.iter().any(|&c| c > 0);
    if spell_points {
        let (total_points, high_levels) = spell_points_from_slots(&std_slots);
        if total_points > 0 {
            let key = Value::String("spell-points".into());
            let mut entry = resource_entry(total_points, "long");
            if let Some(current) = old_resources
                .get(&key)
                .and_then(|value| value.get("current"))
                .and_then(Value::as_i64)
            {
                entry.insert(
                    Value::String("current".into()),
                    Value::from(current.min(i64::from(total_points))),
                );
            }
            resources.insert(key, Value::Mapping(entry));
            for high_level in high_levels {
                let hkey = Value::String(format!("spell-points-high-{high_level}"));
                let mut hentry = resource_entry(1, "long");
                if let Some(current) = old_resources
                    .get(&hkey)
                    .and_then(|value| value.get("current"))
                    .and_then(Value::as_i64)
                {
                    hentry.insert(Value::String("current".into()), Value::from(current.min(1)));
                }
                resources.insert(hkey, Value::Mapping(hentry));
            }
        }
    } else {
        for (index, count) in std_slots.iter().enumerate() {
            if *count <= 0 {
                continue;
            }
            let key = Value::String(format!("spell-slot-{}", index + 1));
            let mut entry = resource_entry(*count, "long");
            if let Some(current) = old_resources
                .get(&key)
                .and_then(|value| value.get("current"))
                .and_then(Value::as_i64)
            {
                entry.insert(
                    Value::String("current".into()),
                    Value::from(current.min(i64::from(*count))),
                );
            }
            resources.insert(key, Value::Mapping(entry));
        }
    }

    // 4. Pact Magic (Warlock): kept separate in `pact-slot` when combined with
    // standard spellcasting, or `spell-slot-L` when Warlock is the only caster.
    if let Some((count, slot_level)) = pact_info {
        if has_std_slots {
            let key = Value::String("pact-slot".into());
            let mut entry = resource_entry(count, "short");
            entry.insert(
                Value::String("notes".into()),
                Value::String(format!("pact magic (level {slot_level})")),
            );
            if let Some(current) = old_resources
                .get(&key)
                .and_then(|value| value.get("current"))
                .and_then(Value::as_i64)
            {
                entry.insert(
                    Value::String("current".into()),
                    Value::from(current.min(i64::from(count))),
                );
            }
            resources.insert(key, Value::Mapping(entry));
        } else {
            let key = Value::String(format!("spell-slot-{slot_level}"));
            let mut entry = resource_entry(count, "short");
            entry.insert(
                Value::String("notes".into()),
                Value::String("pact magic".into()),
            );
            if let Some(current) = old_resources
                .get(&key)
                .and_then(|value| value.get("current"))
                .and_then(Value::as_i64)
            {
                entry.insert(
                    Value::String("current".into()),
                    Value::from(current.min(i64::from(count))),
                );
            }
            resources.insert(key, Value::Mapping(entry));
        }
    }

    map.insert(resources_key, Value::Mapping(resources));

    // 5. Primary spellcasting attack/DC (uses total character proficiency bonus).
    if let Some(ability) = classes.iter().find_map(|c| spell_ability(book, &c.id)) {
        let modifier = data::modifier(scores.get(&ability).copied().unwrap_or(10));
        let prof = prof_for_level(total_level);
        let mut spellcasting = Mapping::new();
        spellcasting.insert(Value::String("ability".into()), Value::String(ability));
        spellcasting.insert(
            Value::String("attack".into()),
            Value::from(i64::from(modifier + prof)),
        );
        spellcasting.insert(
            Value::String("dc".into()),
            Value::from(i64::from(8 + modifier + prof)),
        );
        map.insert(
            Value::String("spellcasting".into()),
            Value::Mapping(spellcasting),
        );
    }
}

fn append_level_record(tail: &str, note: &str) -> String {
    let mut text = tail.trim_end().to_string();
    if text.is_empty() {
        return format!("## 升级记录\n\n{note}\n");
    }
    if text.contains("## 升级记录") {
        text.push('\n');
        text.push_str(note);
        text.push('\n');
    } else {
        text.push_str("\n\n## 升级记录\n\n");
        text.push_str(note);
        text.push('\n');
    }
    text
}

#[allow(clippy::too_many_arguments)]
pub fn level_up(
    save_dir: &Path,
    root: &Path,
    who: &str,
    hp_mode: &str,
    class_arg: Option<&str>,
    milestone: Option<&str>,
    rng: &mut dyn DiceRng,
    seeded: bool,
) -> Result<LevelUp> {
    level_up_with_opts(
        save_dir, root, who, hp_mode, class_arg, milestone, None, rng, seeded,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn level_up_with_opts(
    save_dir: &Path,
    root: &Path,
    who: &str,
    hp_mode: &str,
    class_arg: Option<&str>,
    milestone: Option<&str>,
    prereq_override: Option<&str>,
    rng: &mut dyn DiceRng,
    seeded: bool,
) -> Result<LevelUp> {
    let sheets = check::sheets(save_dir);
    if let Some(r) = milestone {
        if r.trim().is_empty() {
            bail!("--milestone needs --reason \"<story event>\"");
        }
    }
    if let Some(r) = prereq_override {
        if r.trim().is_empty() {
            bail!("--ignore-prereq requires a non-empty --dm-confirm \"<reason>\"");
        }
    }
    let s = check::find(&sheets, who)?;
    let text = fs::read_to_string(&s.file)?;
    let (b0, b1) = block_bounds(&text)
        .ok_or_else(|| anyhow!("{} has no combat yaml block", s.file.display()))?;
    let old = sheet_level(s);
    if old >= 20 {
        bail!("{} is already level 20", s.name);
    }
    if old < 1 {
        bail!(
            "{} has sheet level {old}; fix the sheet (level must be 1..20) before levelling up",
            s.name
        );
    }
    let new = old + 1;
    let mut p = Progress::load(save_dir)?;
    let xp = p.xp.get(&s.id).copied().unwrap_or(0);
    if let Some(r) = milestone {
        let rn = norm_reason(r);
        if let Some(e) = p
            .xp_log
            .iter()
            .find(|e| e.level.is_some() && norm_reason(&e.reason) == rn && e.to.contains(&s.id))
        {
            bail!(
                "{} already levelled for \"{}\" on {}",
                s.name,
                e.reason,
                e.date
            );
        }
    }
    if milestone.is_none() && xp < XP_TABLE[old as usize] {
        bail!(
            "{} has {xp} XP; level {new} needs {} (a major story beat: --milestone --reason \"…\")",
            s.name,
            XP_TABLE[old as usize]
        );
    }
    let rs = save::edition(save_dir)?;
    let book = classdata::Book::load(&rs, Some(root))?;
    let mut structured_cf = if charsheet::path(save_dir, &s.id).is_file() {
        Some(charsheet::load(save_dir, who, &book)?.0)
    } else {
        None
    };

    // Determine existing class breakdown and target class for this level-up.
    let existing_classes: Vec<charsheet::ClassEntry> = match &structured_cf {
        Some(cf) if !cf.classes.is_empty() => cf.classes.clone(),
        _ => {
            let single = structured_cf
                .as_ref()
                .and_then(|cf| cf.class())
                .or_else(|| class_of(s, &text, &book));
            match single {
                Some(cid) => {
                    let sub = subclass_of(&text, structured_cf.as_ref(), &cid, &book);
                    vec![charsheet::ClassEntry {
                        id: cid,
                        level: old,
                        subclass: sub,
                        primary: true,
                    }]
                }
                None => Vec::new(),
            }
        }
    };
    let already_multiclass = existing_classes.len() > 1;
    let target_class: Option<String> = if already_multiclass {
        let Some(arg) = class_arg else {
            let summary = existing_classes
                .iter()
                .map(|c| format!("{} {}", c.id, c.level))
                .collect::<Vec<_>>()
                .join(" / ");
            bail!(
                "{} 已是兼职角色（{summary}），升级时必须用 --class <id> 指定本次升级的职业",
                s.name
            );
        };
        Some(arg.trim().to_lowercase())
    } else {
        class_arg
            .map(|c| c.trim().to_lowercase())
            .or_else(|| existing_classes.first().map(|c| c.id.clone()))
    };
    let is_new_class = target_class.as_deref().is_some_and(|tc| {
        !existing_classes.is_empty()
            && !existing_classes
                .iter()
                .any(|c| c.id.eq_ignore_ascii_case(tc))
    });
    let will_be_multiclass = already_multiclass || is_new_class;

    if will_be_multiclass {
        let tc = target_class.as_deref().unwrap();
        if book.class(tc).is_none() {
            bail!("未知职业 `{tc}`（当前规则集 {rs} 中未找到该职业数据）");
        }
        // Multiclass sheets always persist as structured CharFile (version = 2).
        if structured_cf.is_none() {
            structured_cf = Some(charsheet::load(save_dir, who, &book)?.0);
        }
    }

    // RAW multiclass ability prerequisite check when entering a new class.
    let raw_abilities: BTreeMap<String, i32> = data::ABILITIES
        .iter()
        .map(|a| {
            let v = s
                .block
                .get("abilities")
                .and_then(|x| x.get(*a))
                .and_then(|v| v.as_i64())
                .unwrap_or(10) as i32;
            ((*a).to_string(), v)
        })
        .collect();
    let mut prereq_audit: Option<String> = None;
    if is_new_class {
        let tc = target_class.as_deref().unwrap();
        let mut unmet = Vec::new();
        for cls in &existing_classes {
            if let Some(prereq) = book
                .class(&cls.id)
                .and_then(|cd| cd.multiclass_prereq.as_ref())
            {
                if let Err(msg) = prereq.check(&raw_abilities) {
                    unmet.push(format!("现有职业 {}：{msg}", cls.id));
                }
            }
        }
        if let Some(prereq) = book.class(tc).and_then(|cd| cd.multiclass_prereq.as_ref()) {
            if let Err(msg) = prereq.check(&raw_abilities) {
                unmet.push(format!("目标职业 {tc}：{msg}"));
            }
        }
        if !unmet.is_empty() {
            if let Some(dm_reason) = prereq_override {
                prereq_audit = Some(format!(
                    "DM 桌规豁免兼职属性前置（{}）：{}",
                    unmet.join(" | "),
                    dm_reason.trim()
                ));
            } else {
                bail!(
                    "{} 不满足兼职属性前置条件（{}规则）：{}\n如需 DM 桌规豁免，请附加 --ignore-prereq --dm-confirm \"<理由>\"",
                    s.name,
                    rs,
                    unmet.join(" | ")
                );
            }
        }
    }

    // Build updated class list & compute target class's new class level.
    let mut updated_classes = existing_classes.clone();
    let new_class_level: i32 = if will_be_multiclass {
        let tc = target_class.as_deref().unwrap();
        if let Some(entry) = updated_classes
            .iter_mut()
            .find(|c| c.id.eq_ignore_ascii_case(tc))
        {
            entry.level += 1;
            entry.level
        } else {
            updated_classes.push(charsheet::ClassEntry {
                id: tc.to_string(),
                level: 1,
                subclass: None,
                primary: false,
            });
            1
        }
    } else {
        new
    };
    let target_subclass = if will_be_multiclass {
        let tc = target_class.as_deref().unwrap();
        updated_classes
            .iter()
            .find(|c| c.id.eq_ignore_ascii_case(tc))
            .and_then(|c| c.subclass.clone())
    } else {
        target_class
            .as_deref()
            .and_then(|class| subclass_of(&text, structured_cf.as_ref(), class, &book))
    };

    // Hit die comes from the class being levelled up (important when multiclassing!).
    let die = if will_be_multiclass {
        target_class
            .as_deref()
            .and_then(|tc| class_hit_die(tc, &book))
    } else {
        hit_die(s, target_class.as_deref(), &book)
    }
    .ok_or_else(|| {
        anyhow!(
            "cannot tell {}'s class or hit die; pass --class <id>",
            s.name
        )
    })?;
    let con = s
        .block
        .get("abilities")
        .and_then(|a| a.get("con"))
        .and_then(|v| v.as_i64())
        .unwrap_or(10);
    let con_mod = (con - 10).div_euclid(2);
    let (gain_die, how) = match hp_mode {
        "avg" | "average" => (i64::from(die / 2 + 1), format!("average {}", die / 2 + 1)),
        "roll" => {
            let r = roll_command(&format!("1d{die}"), RollMode::Normal, None, false, rng)?;
            crate::rolls::append(save_dir, &s.name, "升级生命骰", &r.text, seeded)?;
            (r.total as i64, r.text)
        }
        n => {
            let v: i64 = n
                .parse()
                .map_err(|_| anyhow!("--hp is avg, roll or a number"))?;
            if v < 1 || v > i64::from(die) {
                bail!("--hp {v} is outside 1..={die}");
            }
            (v, format!("chosen {v}"))
        }
    };
    let gain = (gain_die + con_mod).max(1);
    let old_prof = prof_for_level(old) as i64;
    let new_prof = prof_for_level(new) as i64;
    let d = new_prof - old_prof;
    let abilities: BTreeMap<String, i64> = ["str", "dex", "con", "int", "wis", "cha"]
        .iter()
        .map(|a| {
            let v = s
                .block
                .get("abilities")
                .and_then(|x| x.get(*a))
                .and_then(|v| v.as_i64())
                .unwrap_or(10);
            (a.to_string(), (v - 10).div_euclid(2))
        })
        .collect();
    let mut lines: Vec<String> = text[b0..b1].lines().map(str::to_string).collect();
    let hp = s.block.get("hp").and_then(|v| v.as_i64()).unwrap_or(0);
    set_scalar(&mut lines, "level", new as i64);
    set_scalar(&mut lines, "hp", hp + gain);
    set_scalar(&mut lines, "prof", new_prof);
    if d != 0 {
        // Saves listed in the block are proficient ones.
        map_flow(&mut lines, "saves", &|_, v| v + d);
        // Skills: proficient (mod + prof) gain d, expertise (mod + 2 prof) 2d.
        map_flow(&mut lines, "skills", &|k, v| {
            let m = data::skill_ability(k)
                .and_then(|a| abilities.get(a))
                .copied()
                .unwrap_or(0);
            match v - m {
                x if x == 2 * old_prof => v + 2 * d,
                x if x == old_prof => v + d,
                _ => v,
            }
        });
        // Weapon/spell attacks with a to_hit number.
        for l in lines.iter_mut() {
            if let Some(i) = l.find("to_hit: ") {
                let tail = &l[i + 8..];
                let n: String = tail
                    .chars()
                    .take_while(|c| *c == '-' || c.is_ascii_digit())
                    .collect();
                if let Ok(v) = n.parse::<i64>() {
                    *l = format!("{}to_hit: {}{}", &l[..i], v + d, &tail[n.len()..]);
                }
            }
        }
    }
    // Hit dice pool (for single-class text fallback).
    if !will_be_multiclass {
        for l in lines.iter_mut() {
            if l.trim_start().starts_with("hit-dice:") {
                if let Some(i) = l.find("max: ") {
                    let tail = &l[i + 5..];
                    let n: String = tail.chars().take_while(char::is_ascii_digit).collect();
                    *l = format!("{}max: {new}{}", &l[..i], &tail[n.len()..]);
                }
            }
        }
        // Notes "fighter 1" -> "fighter 2".
        if let Some(c) = &target_class {
            for l in lines.iter_mut() {
                if l.starts_with("notes:") {
                    *l = l.replacen(&format!("{c} {old}"), &format!("{c} {new}"), 1);
                }
            }
        }
    }
    let mut block: Value = serde_norway::from_str(&lines.join("\n"))
        .with_context(|| format!("{} combat block is not valid YAML", s.file.display()))?;
    let use_spell_points = crate::settings::get(save_dir).optional_rules.spell_points;
    if will_be_multiclass {
        rebuild_classes_derived(
            &mut block,
            &book,
            Some(root),
            &rs,
            &updated_classes,
            use_spell_points,
        );
        let summary = updated_classes
            .iter()
            .map(|c| format!("{} {}", c.id, c.level))
            .collect::<Vec<_>>()
            .join(" / ");
        if let Value::Mapping(ref mut m) = block {
            m.insert(Value::String("notes".into()), Value::String(summary));
        }
    } else if let Some(class) = target_class.as_deref() {
        rebuild_class_derived(
            &mut block,
            &book,
            Some(root),
            &rs,
            class,
            target_subclass.as_deref(),
            new,
            use_spell_points,
        );
    }

    // Add the class-granted combat refs (add-only; heals sheets created before
    // v1.15 on their next level-up).
    let sync_classes: Vec<charsheet::ClassEntry> = if will_be_multiclass {
        updated_classes.clone()
    } else if let Some(class) = target_class.as_deref() {
        vec![charsheet::ClassEntry {
            id: class.to_string(),
            level: new,
            subclass: target_subclass.clone(),
            primary: true,
        }]
    } else {
        Vec::new()
    };
    let combat_lines = classdata::sync_combat_feature_refs(&mut block, &book, &rs, &sync_classes)?;

    // Multiclass proficiencies & spells_by_class migration.
    let mut prof_lines: Vec<String> = Vec::new();
    if let Some(cf) = structured_cf.as_mut() {
        if will_be_multiclass {
            cf.classes = updated_classes.clone();
            let summary = cf.class_summary();
            cf.info.insert("class".into(), summary);
            // Migrate legacy single-class `cf.spells` into `cf.spells_by_class`.
            if let Some(old_spells) = cf.spells.take() {
                if let Some(primary) = cf.classes.iter().find(|c| c.primary) {
                    cf.spells_by_class
                        .entry(primary.id.clone())
                        .or_insert(old_spells);
                }
            }
            if is_new_class {
                let tc = target_class.as_deref().unwrap();
                if let Some(cd) = book.class(tc) {
                    if let Some(mode) = classdata::spell_mode(cd) {
                        cf.spells_by_class.entry(tc.to_string()).or_insert_with(|| {
                            charsheet::SpellLists {
                                mode,
                                ..Default::default()
                            }
                        });
                    }
                    if let Some(mp) = &cd.multiclass_proficiencies {
                        let mut gained = Vec::new();
                        for w in &mp.weapons {
                            if !cf.weapon_prof.iter().any(|x| x.eq_ignore_ascii_case(w)) {
                                cf.weapon_prof.push(w.clone());
                            }
                        }
                        if !mp.weapons.is_empty() {
                            gained.push(format!("武器: {}", mp.weapons.join(", ")));
                        }
                        for t in &mp.tools {
                            if !cf.tools.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                                cf.tools.push(t.clone());
                            }
                        }
                        if !mp.tools.is_empty() {
                            gained.push(format!("工具: {}", mp.tools.join(", ")));
                        }
                        if !mp.armor.is_empty() {
                            gained.push(format!("护甲: {}", mp.armor.join(", ")));
                            let feat = format!("兼职熟练（{tc}）：护甲 {}", mp.armor.join(", "));
                            if !cf.features.iter().any(|f| f == &feat) {
                                cf.features.push(feat);
                            }
                        }
                        if mp.skills_choose > 0 {
                            gained.push(format!(
                                "自选 {} 项技能（用 `talkdnd char {} set skills ...` 补录）",
                                mp.skills_choose, s.id
                            ));
                        }
                        if !gained.is_empty() {
                            prof_lines.push(format!(
                                "multiclass proficiencies ({tc}): {}",
                                gained.join("；")
                            ));
                        }
                    }
                }
            }
        }
    }

    // Spell hints (for the class that just levelled up).
    let mut spell_hints: Vec<String> = Vec::new();
    let active_lists = target_class.as_deref().and_then(|tc| {
        structured_cf.as_ref().and_then(|cf| {
            if will_be_multiclass {
                cf.spells_by_class.get(tc)
            } else {
                cf.spells.as_ref()
            }
        })
    });
    if let (Some(class), Some(lists)) = (target_class.as_deref(), active_lists) {
        let creation = crate::chargen::Creation {
            ruleset: Some(rs.clone()),
            class: Some(class.to_string()),
            subclass: target_subclass.clone(),
            level: new_class_level,
            scores: raw_abilities.clone(),
            ..Default::default()
        };
        let g = classdata::generate(&creation, &book, Some(root));
        let (label, count) = match lists.mode.as_str() {
            "known" => ("已知法术", lists.known.len()),
            _ => ("可准备法术", lists.prepared.len()),
        };
        let class_prefix = if will_be_multiclass {
            format!(" ({class})")
        } else {
            String::new()
        };
        let class_flag = if will_be_multiclass {
            format!(" --class {class}")
        } else {
            String::new()
        };
        if let Some(cap) = g.spells.map(|(_, n)| n as usize) {
            if count < cap {
                spell_hints.push(format!(
                    "spells{class_prefix}: {label} {count}/{cap} — pick with `talkdnd char {} {} <spell>{class_flag}` then `spells sync`",
                    s.id,
                    if lists.mode == "known" { "learn" } else { "prepare" }
                ));
            }
        }
        if let Some(ct) = g.cantrips {
            if (lists.cantrips.len() as i32) < ct {
                spell_hints.push(format!(
                    "spells{class_prefix}: cantrips {}/{ct} — chosen at creation (`chargen set spells`); a 2024 swap is the DM's call",
                    lists.cantrips.len()
                ));
            }
        }
        if let Some(cd) = book.class(class) {
            if cd.arcanum {
                for (ring, unlock) in [(6, 11), (7, 13), (8, 15), (9, 17)] {
                    if new_class_level == unlock {
                        spell_hints.push(format!(
                            "spells{class_prefix}: Mystic Arcanum ({ring} 环) unlocked — pick one with `talkdnd char {} learn <spell>{class_flag}` (one per ring)",
                            s.id
                        ));
                    }
                }
            }
        }
    }

    let stamp = chrono::Local::now().format("%Y-%m-%d");
    let override_suffix = prereq_audit
        .as_deref()
        .map(|a| format!("；{a}"))
        .unwrap_or_default();
    let note = if will_be_multiclass {
        let tc = target_class.as_deref().unwrap();
        let summary = updated_classes
            .iter()
            .map(|c| format!("{} {}", c.id, c.level))
            .collect::<Vec<_>>()
            .join(" / ");
        format!(
            "- {stamp}：升到 {new} 级（{tc} {new_class_level}，职业：{summary}）；HP +{gain}（d{die} {how}，体质 {con_mod:+}）→ {}；熟练 +{new_prof}{override_suffix}",
            hp + gain
        )
    } else {
        format!(
            "- {stamp}：升到 {new} 级；HP +{gain}（d{die} {how}，体质 {con_mod:+}）→ {}；熟练 +{new_prof}",
            hp + gain
        )
    };
    if let Some(mut cf) = structured_cf {
        cf.combat = block;
        cf.tail_md = append_level_record(&cf.tail_md, &note);
        let ps = charsheet::party(save_dir, &cf)?;
        charsheet::commit(save_dir, &cf, &ps)?;
    } else {
        let mut out =
            text[..b0].to_string() + charsheet::emit_block(&block).trim_end() + &text[b1..];
        if out.contains("\n## 升级记录\n") {
            out = out.trim_end().to_string() + "\n" + &note + "\n";
        } else {
            out = out.trim_end().to_string() + "\n\n## 升级记录\n\n" + &note + "\n";
        }
        atomic_write(&s.file, out.as_bytes())?;
    }
    let mut r = LevelUp::default();
    if let Some(reason) = milestone {
        let floor = XP_TABLE[(new - 1) as usize];
        let after = xp.max(floor);
        p.xp.insert(s.id.clone(), after);
        p.xp_log.push(XpEntry {
            date: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
            category: "milestone-major".into(),
            reason: reason.trim().to_string(),
            each: after - xp,
            to: vec![s.id.clone()],
            difficulty: None,
            level: Some(new),
            capped: BTreeMap::new(),
        });
        p.store(save_dir)?;
        r.lines.push(format!(
            "milestone \"{}\": XP {xp} → {after} (level {new} threshold)",
            reason.trim()
        ));
    }
    if let Some(audit) = &prereq_audit {
        r.lines.push(audit.clone());
    }
    let class_tag = if will_be_multiclass {
        let tc = target_class.as_deref().unwrap();
        let summary = updated_classes
            .iter()
            .map(|c| format!("{} {}", c.id, c.level))
            .collect::<Vec<_>>()
            .join(" / ");
        format!(" ({tc} {new_class_level}; {summary})")
    } else {
        String::new()
    };
    r.lines.push(format!(
        "{} → level {new}{class_tag}: HP {hp} → {} (+{gain}: d{die} {how}, CON {con_mod:+}); proficiency +{new_prof}{}",
        s.name,
        hp + gain,
        if d != 0 { " (saves, proficient skills and to-hit adjusted)" } else { "" }
    ));
    r.lines.extend(prof_lines);
    r.lines.extend(combat_lines);
    if let Some(c) = target_class.as_deref().and_then(|c| book.classes.get(c)) {
        for f in c.features.iter().filter(|f| f.0 == new_class_level) {
            r.lines.push(format!("new feature: {} — {}", f.1, f.2));
        }
        if c.subclass_level == Some(new_class_level) && target_subclass.is_none() {
            let sub_cmd = if will_be_multiclass {
                format!(
                    "talkdnd char {} set subclass <id> --class {}",
                    s.id,
                    target_class.as_deref().unwrap()
                )
            } else {
                format!("talkdnd char {} set subclass <id>", s.id)
            };
            r.lines.push(format!(
                "subclass level reached (class level {new_class_level}): decide the subclass with the player, then run `{sub_cmd}`"
            ));
        }
        if c.asi.as_ref().is_some_and(|a| a.contains(&new_class_level)) {
            r.lines.push(
                "Ability Score Improvement (or a feat): the player chooses; edit the sheet".into(),
            );
        }
    }
    // Non-stacking multiclass feature warnings (Extra Attack / Unarmored Defense).
    if will_be_multiclass {
        let count_feature = |name: &str| -> usize {
            updated_classes
                .iter()
                .filter(|cls| {
                    book.class(&cls.id).is_some_and(|cd| {
                        cd.features
                            .iter()
                            .any(|f| f.0 <= cls.level && f.1.eq_ignore_ascii_case(name))
                    })
                })
                .count()
        };
        if count_feature("Extra Attack") > 1 {
            r.lines.push(
                "note: multiple classes grant Extra Attack — RAW they do not stack (use the highest count)"
                    .into(),
            );
        }
        if count_feature("Unarmored Defense") > 1 {
            r.lines.push(
                "note: multiple classes grant Unarmored Defense — RAW you cannot gain it a second time (keep the first class's formula)"
                    .into(),
            );
        }
    }
    r.lines.extend(spell_hints);
    r.lines.push(if rs == "2024" {
        "timing (2024 DMG ch.2): level up at a long rest or the end of a session; if it happens outside a long rest, current and max HP both rise but spent slots and resources are not restored".into()
    } else {
        "timing: level up at a long rest or the end of a session; outside a long rest raise current and max HP, but do not restore spent slots or resources".into()
    });
    r.lines.push("the sheet prose (header, features, spells) is not rewritten: update it with the player; then `combat-sim party sync` to refresh party HP".into());
    let tag = if seeded { "（测试种子）" } else { "" };
    log(
        save_dir,
        &format!(
            "升级{tag}：{} {old}→{new}{class_tag}，HP +{gain}（{how}）{override_suffix}",
            s.name
        ),
    )?;
    Ok(r)
}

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
mod tests {
    use super::*;

    fn save_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("talkdnd-prog-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("Characters")).unwrap();
        fs::create_dir_all(d.join("combat")).unwrap();
        fs::write(
            d.join("combat/campaign.yaml"),
            "party: [tess, quill]\nruleset: \"2014\"\n",
        )
        .unwrap();
        let sheet = |id: &str, name: &str, lvl: i32, extra: &str| {
            format!("# {name}\n\n- **等级**：fighter {lvl}\n\n```combat yaml\nid: {id}\nname: {name}\nkind: pc\nlevel: {lvl}\nhp: 30\nprof: 2\nabilities: {{str: 16, dex: 14, con: 14, int: 10, wis: 12, cha: 8}}\nsaves: {{str: 5, con: 4}}\nskills: {{athletics: 5, stealth: 6, insight: 1}}\nresources:\n  hit-dice: {{max: {lvl}, recharge: long, die: 10}}\nattacks:\n  - {{id: blade, name: Blade, kind: melee, ability: str, to_hit: 5, damage: [{{dice: \"1d8+3\", type: slashing}}], reach: 5}}\nnotes: \"fighter {lvl}. synthetic\"\n{extra}```\n")
        };
        fs::write(d.join("Characters/Tess.md"), sheet("tess", "Tess", 4, "")).unwrap();
        fs::write(
            d.join("Characters/Quill.md"),
            sheet("quill", "Quill", 1, ""),
        )
        .unwrap();
        d
    }

    #[test]
    fn xp_table_and_coins() {
        assert_eq!(level_for_xp(0), 1);
        assert_eq!(level_for_xp(299), 1);
        assert_eq!(level_for_xp(300), 2);
        assert_eq!(level_for_xp(400000), 20);
        assert_eq!(prof_for_level(4), 2);
        assert_eq!(prof_for_level(5), 3);
        assert_eq!(prof_for_level(17), 6);
        assert_eq!(coins(12345), "123 gp 4 sp 5 cp");
        assert_eq!(coins(0), "0 cp");
        assert_eq!(to_cp(1, 2, 1, 3, 4), 1000 + 200 + 50 + 30 + 4);
    }

    #[test]
    fn xp_split_and_level_up_with_proficiency_bump() {
        let d = save_dir("lv");
        let aw = |amount, reason| Award {
            amount: Some(amount),
            difficulty: None,
            category: "quest",
            to: "all",
            reason,
            again: false,
        };
        let lines = xp_add(&d, &aw(13001, "test")).unwrap();
        assert!(lines[0].starts_with("tess: +6500 → 6500 XP"), "{lines:?}");
        assert!(lines[0].contains("crossed the level 5 threshold"));
        // Quill (level 1) is capped one level ahead: level 2 at most (899).
        assert!(lines[1].starts_with("quill: +899 → 899"), "{lines:?}");
        assert!(lines[1].contains("5601 XP withheld"));
        assert!(lines.iter().any(|l| l.contains("1 XP left over")));
        assert!(xp_add(&d, &aw(10, " TEST ")).is_err(), "double award");
        let mut rng = combat_sim::dice::seeded_rng(1);
        let r = level_up(&d, &d, "Tess", "avg", None, None, &mut rng, true).unwrap();
        assert!(r.lines[0].contains("HP 30 → 38"), "{:?}", r.lines);
        let t = fs::read_to_string(d.join("Characters/Tess.md")).unwrap();
        for want in [
            "level: 5",
            "hp: 38",
            "prof: 3",
            "saves: {str: 6, con: 5}",
            "skills: {athletics: 6, stealth: 8, insight: 1}",
            "to_hit: 6",
            "max: 5,",
            "fighter 5.",
            "## 升级记录",
        ] {
            assert!(t.contains(want), "missing {want}:\n{t}");
        }
        // XP gate: Quill has 6500 too, Tess now needs 14000 for level 6.
        assert!(level_up(&d, &d, "tess", "avg", None, None, &mut rng, true).is_err());
        assert!(level_up(&d, &d, "tess", "11", None, Some("x"), &mut rng, true).is_err());
        // Milestone: level 6, XP raised to the 14000 threshold, logged once.
        let r = level_up(
            &d,
            &d,
            "tess",
            "avg",
            None,
            Some("Vault opened"),
            &mut rng,
            true,
        )
        .unwrap();
        assert!(
            r.lines.iter().any(|l| l.contains("XP 6500 → 14000")),
            "{:?}",
            r.lines
        );
        assert!(r.lines.iter().any(|l| l.contains("long rest")));
        let p = Progress::load(&d).unwrap();
        assert_eq!(p.xp["tess"], 14000);
        assert_eq!(p.xp_log.last().unwrap().level, Some(6));
        assert!(level_up(
            &d,
            &d,
            "tess",
            "avg",
            None,
            Some("vault  opened"),
            &mut rng,
            true
        )
        .is_err());
        assert!(level_up(&d, &d, "tess", "avg", None, Some(" "), &mut rng, true).is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn difficulty_tables_track_and_old_ledger() {
        assert_eq!(difficulty_xp("2014", "hard", 3).unwrap(), 225);
        assert_eq!(difficulty_xp("2014", "deadly", 20).unwrap(), 12700);
        assert_eq!(difficulty_xp("2014", "moderate", 1).unwrap(), 50);
        assert_eq!(difficulty_xp("2024", "moderate", 3).unwrap(), 225);
        assert_eq!(difficulty_xp("2024", "high", 20).unwrap(), 22000);
        assert_eq!(difficulty_xp("2024", "deadly", 1).unwrap(), 100);
        assert!(difficulty_xp("2024", "brutal", 1).is_err());
        let t = builtin_track("../Adventures/keys-from-the-golden-vault/combat");
        assert_eq!(t.len(), 13);
        assert_eq!((t[1].name.as_str(), t[1].level), ("The Stygian Gambit", 2));
        // 0.1.6 ledger (no xp_log) still loads.
        let d = save_dir("old");
        fs::write(d.join(FILE), "xp: {tess: 100}\npurses: {}\n").unwrap();
        let p = Progress::load(&d).unwrap();
        assert_eq!(p.xp["tess"], 100);
        assert!(p.xp_log.is_empty());
        // --difficulty: 2014 save, Tess L4 hard 375 + Quill L1 hard 75 = 450, 225 each.
        let lines = xp_add(
            &d,
            &Award {
                amount: None,
                difficulty: Some("hard"),
                category: "noncombat",
                to: "all",
                reason: "baron negotiation",
                again: false,
            },
        )
        .unwrap();
        assert!(lines[0].starts_with("tess: +225 → 325"), "{lines:?}");
        assert!(xp_add(
            &d,
            &Award {
                amount: Some(5),
                difficulty: None,
                category: "milestone-major",
                to: "all",
                reason: "x",
                again: false,
            },
        )
        .is_err());
        fs::write(
            d.join("combat/campaign.yaml"),
            "party: [tess, quill]\nruleset: \"2014\"\nadventures: [../../../Adventures/keys-from-the-golden-vault/combat]\n",
        )
        .unwrap();
        let show = xp_show(&d).unwrap().join("\n");
        assert!(show.contains("L2  The Stygian Gambit"), "{show}");
        assert!(show.contains("L1  The Murkmire Malevolence  ← party level"));
        assert!(show.contains("before \"The Stygian Gambit\""));
        let p = Progress::load(&d).unwrap();
        assert_eq!(p.xp_log[0].difficulty.as_deref(), Some("hard"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn loot_add_give_split_spend() {
        let d = save_dir("loot");
        loot(
            &d,
            LootOp::Add {
                to: "party",
                cp: to_cp(0, 21, 0, 0, 1),
                items: &["rope".into()],
            },
            None,
        )
        .unwrap();
        loot(
            &d,
            LootOp::Give {
                from: "party",
                to: "quill",
                cp: 100,
                items: &["rope".into()],
            },
            None,
        )
        .unwrap();
        loot(&d, LootOp::Split, None).unwrap();
        let p = Progress::load(&d).unwrap();
        assert_eq!(p.purses["party"].cp, 1);
        assert_eq!(p.purses["tess"].cp, 1000);
        assert_eq!(p.purses["quill"].cp, 1100);
        assert_eq!(p.purses["quill"].items, vec!["rope".to_string()]);
        assert!(loot(
            &d,
            LootOp::Spend {
                from: "tess",
                cp: 1001,
                items: &[]
            },
            None
        )
        .is_err());
        assert!(loot(
            &d,
            LootOp::Spend {
                from: "tess",
                cp: 0,
                items: &["rope".into()]
            },
            None
        )
        .is_err());
        loot(
            &d,
            LootOp::Spend {
                from: "quill",
                cp: 100,
                items: &["rope".into()],
            },
            None,
        )
        .unwrap();
        assert!(Progress::load(&d).unwrap().purses["quill"].items.is_empty());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn level_up_regenerates_class_resources_and_spellcasting() {
        for structured in [false, true] {
            let d = std::env::temp_dir().join(format!(
                "talkdnd-lvres-{}-{}",
                u8::from(structured),
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(d.join("Characters")).unwrap();
            fs::create_dir_all(d.join("combat")).unwrap();
            fs::write(
                d.join("combat/campaign.yaml"),
                "party: [wiz]\nruleset: \"2014\"\n",
            )
            .unwrap();
            let block = "id: wiz\nname: Wiz\nkind: pc\nside: party\nlevel: 4\nhp: 20\nprof: 2\nabilities: {str: 8, dex: 14, con: 12, int: 16, wis: 12, cha: 10}\nresources:\n  hit-dice: {max: 4, recharge: long, die: 6}\n  spell-slot-1: {max: 4, recharge: long}\n  spell-slot-2: {max: 3, recharge: long}\nnotes: \"wizard 4. synthetic\"\n";
            let body = "# Wiz\n\n- **等级**：wizard 4\n";
            let md = format!("{body}\n```combat yaml\n{block}```\n");
            fs::write(d.join("Characters/Wiz.md"), &md).unwrap();
            if structured {
                fs::create_dir_all(d.join("sheets")).unwrap();
                let cf = charsheet::CharFile {
                    version: 1,
                    id: "wiz".into(),
                    name: "Wiz".into(),
                    file: "Characters/Wiz.md".into(),
                    ruleset: "2014".into(),
                    body_md: body.trim_end().to_string(),
                    tail_md: "## 升级记录\n\n- old record".into(),
                    notes: vec!["keep this note".into()],
                    inventory: vec![charsheet::Item {
                        name: "spellbook".into(),
                        qty: 1,
                        ..Default::default()
                    }],
                    combat: serde_norway::from_str(block).unwrap(),
                    ..Default::default()
                };
                charsheet::store(&d, &cf).unwrap();
                fs::write(
                    d.join("combat/party-state.yaml"),
                    "members:\n  wiz:\n    name: Wiz\n    hp: 20\n    max_hp: 20\n    resources:\n      spell-slot-1: {current: 1, max: 4, recharge: long}\n",
                )
                .unwrap();
            }
            let mut rng = combat_sim::dice::seeded_rng(1);
            level_up(
                &d,
                &d,
                "Wiz",
                "avg",
                None,
                Some("wizard test"),
                &mut rng,
                true,
            )
            .unwrap();

            let block: Value = if structured {
                let cf: charsheet::CharFile =
                    serde_norway::from_str(&fs::read_to_string(d.join("sheets/wiz.yaml")).unwrap())
                        .unwrap();
                assert_eq!(cf.notes, vec!["keep this note"]);
                assert!(cf.inventory.iter().any(|item| item.name == "spellbook"));
                assert!(cf.tail_md.contains("old record"));
                assert!(cf.tail_md.contains("升到 5 级"));
                let ps = combat_sim::party::PartyState::load(&d.join("combat/party-state.yaml"))
                    .unwrap();
                assert_eq!(ps.members["wiz"].resources["spell-slot-1"].current, 1);
                assert_eq!(ps.members["wiz"].resources["spell-slot-3"].max, 2);
                cf.combat
            } else {
                let text = fs::read_to_string(d.join("Characters/Wiz.md")).unwrap();
                let (b0, b1) = block_bounds(&text).unwrap();
                serde_norway::from_str(&text[b0..b1]).unwrap()
            };
            for (slot, max) in [
                ("spell-slot-1", 4),
                ("spell-slot-2", 3),
                ("spell-slot-3", 2),
            ] {
                assert_eq!(
                    block["resources"][slot]["max"].as_i64(),
                    Some(max),
                    "{slot} for structured={structured}"
                );
            }
            assert_eq!(
                block["spellcasting"]["attack"].as_i64(),
                Some(6),
                "int +3 and prof +3"
            );
            assert_eq!(block["spellcasting"]["dc"].as_i64(), Some(14));
            let _ = fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn bad_sheet_levels_error_instead_of_panicking() {
        for bad in ["-1", "0", "25"] {
            let d = save_dir(&format!("badlevel{bad}"));
            let sheet = d.join("Characters/Tess.md");
            let text = fs::read_to_string(&sheet)
                .unwrap()
                .replace("level: 4", &format!("level: {bad}"));
            fs::write(&sheet, text).unwrap();
            let mut rng = combat_sim::dice::seeded_rng(1);
            assert!(
                level_up(&d, &d, "Tess", "avg", None, None, &mut rng, true).is_err(),
                "level {bad}"
            );
            let aw = Award {
                amount: Some(10),
                difficulty: None,
                category: "quest",
                to: "tess",
                reason: "bad level",
                again: false,
            };
            assert!(xp_add(&d, &aw).is_err(), "level {bad}");
            let _ = fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn newer_progress_schema_is_refused_and_store_writes_version_one() {
        let d = save_dir("schema");
        let p = Progress::path(&d);
        fs::write(&p, "version: 99\nxp: {tess: 0}\n").unwrap();
        let err = Progress::load(&d).unwrap_err().to_string();
        assert!(err.contains("progress.yaml") && err.contains("99"), "{err}");
        let mut progress = Progress::default();
        progress.xp.insert("tess".into(), 50);
        progress.store(&d).unwrap();
        let text = fs::read_to_string(&p).unwrap();
        assert!(text.contains("version: 1"), "{text}");
        assert_eq!(Progress::load(&d).unwrap().xp["tess"], 50);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn level_up_subclass_hint_points_to_char_set_subclass() {
        let d = std::env::temp_dir().join(format!("talkdnd-lvsub-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("Characters")).unwrap();
        fs::create_dir_all(d.join("combat")).unwrap();
        fs::write(
            d.join("combat/campaign.yaml"),
            "party: [wiz]\nruleset: \"2014\"\n",
        )
        .unwrap();
        let block = "id: wiz\nname: Wiz\nkind: pc\nlevel: 1\nhp: 6\nprof: 2\nabilities: {str: 8, dex: 14, con: 12, int: 16, wis: 12, cha: 10}\nresources:\n  hit-dice: {max: 1, recharge: long, die: 6}\nnotes: \"wizard 1. synthetic\"\n";
        let md = format!("# Wiz\n\n- **等级**：wizard 1\n\n```combat yaml\n{block}```\n");
        fs::write(d.join("Characters/Wiz.md"), md).unwrap();
        let mut rng = combat_sim::dice::seeded_rng(1);
        let r = level_up(
            &d,
            &d,
            "Wiz",
            "avg",
            None,
            Some("subclass test"),
            &mut rng,
            true,
        )
        .unwrap();
        assert!(
            r.lines
                .iter()
                .any(|l| l.contains("talkdnd char wiz set subclass <id>")),
            "{:?}",
            r.lines
        );
        assert!(
            !r.lines.iter().any(|l| l.contains("talkdnd options")),
            "{:?}",
            r.lines
        );
        let set_out = charsheet::run(
            &d,
            "wiz",
            charsheet::Op::Set {
                field: "subclass".into(),
                value: vec!["evocation".into()],
                class: None,
                option: None,
                no_gold: false,
                no_items: false,
            },
            &mut rng,
        )
        .unwrap();
        assert!(
            set_out.iter().any(|l| l.contains("子职 evocation")),
            "{set_out:?}"
        );
        let rendered = fs::read_to_string(d.join("Characters/Wiz.md")).unwrap();
        assert!(rendered.contains("- **子职**：evocation"), "{rendered}");
        let _ = fs::remove_dir_all(&d);
    }
}
