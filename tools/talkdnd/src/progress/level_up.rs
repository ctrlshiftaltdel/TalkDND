//! Character level-up, multiclassing derived stats, and spell-point/slot rebuilding.

use super::{log, norm_reason, prof_for_level, sheet_level, Progress, XpEntry, XP_TABLE};
use crate::check::{self, Sheet};
use crate::{charsheet, classdata, data, save};
use anyhow::{anyhow, bail, Context, Result};
use combat_sim::dice::{DiceRng, RollMode};
use combat_sim::fsutil::atomic_write;
use combat_sim::roll::roll_command;
use serde_norway::{Mapping, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// What the level-up changed, for printing.
#[derive(Debug, Default)]
pub struct LevelUp {
    pub lines: Vec<String>,
}

pub(super) fn block_bounds(text: &str) -> Option<(usize, usize)> {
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
        if let Some((&die, &count)) = die_pools.iter().next() {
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
        }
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
        let tc = target_class
            .as_deref()
            .ok_or_else(|| anyhow!("missing target class for multiclass level-up"))?;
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
        let tc = target_class
            .as_deref()
            .ok_or_else(|| anyhow!("missing target class for multiclass prerequisite check"))?;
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
        let tc = target_class
            .as_deref()
            .ok_or_else(|| anyhow!("missing target class for multiclass class-level update"))?;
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
        let tc = target_class
            .as_deref()
            .ok_or_else(|| anyhow!("missing target class for multiclass subclass lookup"))?;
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
                let tc = target_class
                    .as_deref()
                    .ok_or_else(|| anyhow!("missing target class for multiclass proficiencies"))?;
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
        let tc = target_class
            .as_deref()
            .ok_or_else(|| anyhow!("missing target class for multiclass level-up note"))?;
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
        let tc = target_class
            .as_deref()
            .ok_or_else(|| anyhow!("missing target class for multiclass level-up summary"))?;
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
                let tc = target_class
                    .as_deref()
                    .ok_or_else(|| anyhow!("missing target class for multiclass subclass hint"))?;
                format!("talkdnd char {} set subclass <id> --class {tc}", s.id)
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
