//! Character creation state, rolls and rule validation.

use crate::data::{self, ABILITIES};
use anyhow::{bail, Context, Result};
use combat_sim::content::loader::Ruleset;
use combat_sim::dice::DiceRng;
use combat_sim::dice::RollMode;
use combat_sim::fsutil::atomic_write;
use combat_sim::roll::roll_command;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Steps in the order the DM must walk the player through.
pub const STEPS: &[(&str, &str)] = &[
    (
        "ruleset",
        "规则集 5.5e FULL / 5e FULL / 5.5e SRD / 5e SRD",
    ),
    ("adventure", "冒险"),
    ("species", "种族/物种"),
    ("class", "职业"),
    ("level", "起始等级（按冒险建议范围）"),
    ("subclass", "子职（达到子职等级时）"),
    (
        "fighting-style",
        "战斗风格（2014 战士 1 级、圣武士/游侠 2 级；2024 为战斗风格专长）",
    ),
    ("background", "背景"),
    (
        "method",
        "属性生成方式：roll（4d6 去最低）/ array（标准数组）/ pointbuy（购点）",
    ),
    ("scores", "玩家把数值分配到六项属性"),
    ("asi", "属性加值（2014 种族 / 2024 背景）"),
    ("skills", "技能"),
    (
        "proficiencies",
        "语言与工具（背景/种族给的自选项：`set languages` / `set tools`）",
    ),
    (
        "equipment",
        "起始装备：`set class-equipment`（2014 每组选 a/b/c 或 gold；2024 选 A/B/C）+ 背景装备（2024 `set background-equipment A|B`）",
    ),
    ("spells", "法术（非施法职业写 none）"),
    ("name", "名字"),
    (
        "traits",
        "性格特点、理想、牵绊、缺点（`set traits/ideals/bonds/flaws`）与阵营",
    ),
    ("confirm", "确认角色卡"),
];

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct Creation {
    pub ruleset: Option<String>,
    pub adventure: Option<String>,
    /// Set when the table explicitly plays without an adventure book
    /// (`chargen set adventure none`): no folder, no digest book section, but
    /// the creation step counts as answered.
    #[serde(default, skip_serializing_if = "is_false")]
    pub adventure_none: bool,
    pub species: Option<String>,
    pub class: Option<String>,
    /// Subclass id (SRD or local data); needed once the class level reaches it.
    #[serde(default)]
    pub subclass: Option<String>,
    /// 2024 Weapon Mastery choices (weapon ids).
    #[serde(default)]
    pub masteries: Vec<String>,
    pub background: Option<String>,
    pub method: Option<String>,
    /// Numbers available to assign (rolled or the array).
    #[serde(default)]
    pub pool: Vec<i32>,
    /// Base scores chosen by the player, before increases.
    #[serde(default)]
    pub scores: BTreeMap<String, i32>,
    /// Player-chosen increases (2024 background; 2014 half-elf free picks).
    #[serde(default)]
    pub asi: BTreeMap<String, i32>,
    #[serde(default)]
    pub asi_done: bool,
    #[serde(default)]
    pub skills: Vec<String>,
    /// Skills from a non-SRD background, given by the player.
    #[serde(default)]
    pub background_skills: Vec<String>,
    pub armor: Option<String>,
    #[serde(default)]
    pub shield: bool,
    #[serde(default)]
    pub equipment: Vec<String>,
    #[serde(default)]
    pub spells: Vec<String>,
    /// Structured spell lists (v1.6 T2; [`crate::charsheet::SpellLists`]).
    /// Filled by the T3 `set spells`/`spells adopt` paths from the free
    /// text; when present, validation counts these instead of the free text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spell_lists: Option<crate::charsheet::SpellLists>,
    #[serde(default)]
    pub spells_done: bool,
    pub name: Option<String>,
    /// Personality traits.
    pub personality: Option<String>,
    #[serde(default)]
    pub ideals: Option<String>,
    #[serde(default)]
    pub bonds: Option<String>,
    #[serde(default)]
    pub flaws: Option<String>,
    #[serde(default)]
    pub alignment: Option<String>,
    /// Fighting Style id (2014 class feature / 2024 feat).
    #[serde(default)]
    pub fighting_style: Option<String>,
    #[serde(default)]
    pub feats: Vec<String>,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub proficiencies_done: bool,
    /// Class starting-equipment choice (2014 `a,b,a` or `gold`; 2024 `A`).
    #[serde(default)]
    pub class_equipment: Option<String>,
    /// Items from that choice (resolved when chosen).
    #[serde(default)]
    pub class_items: Vec<String>,
    /// Gold from the class choice (gp), e.g. a 2014 starting-gold roll.
    #[serde(default)]
    pub class_gold: i64,
    /// 2024 background equipment option (A/B).
    #[serde(default)]
    pub background_equipment: Option<String>,
    /// Starting gold already put into the purse (`chargen confirm`).
    ///
    /// A save has one draft, so this legacy boolean only says "the draft's
    /// first confirmation paid out". Once [`Self::gold_granted_for`] is
    /// written, this field is kept for old readers and is no longer the gate.
    #[serde(default)]
    pub gold_granted: bool,
    /// Character id (slug) whose starting gold is already in that purse.
    ///
    /// Added for [#465] so a second PC in the same save is paid too (the
    /// draft-level flag above was reused and swallowed its gold). Old saves
    /// have no such field; [`load`] fills it in memory and never rewrites
    /// their `chargen.json` until the next `chargen` write.
    ///
    /// [#465]: https://github.com/ctrlshiftaltdel/TalkDND/issues/465
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gold_granted_for: Option<String>,
    #[serde(default = "one")]
    pub level: i32,
    /// Whether the player has explicitly chosen the starting level.
    #[serde(default)]
    pub level_done: bool,
    /// Whether the draft was confirmed (draft-level, superseded by
    /// [`Self::confirmed_for`]; kept for old saves).
    #[serde(default)]
    pub confirmed: bool,
    /// Character id (slug) this draft was confirmed for.
    ///
    /// `None` on saves written before [#465]; [`load`] falls back to
    /// `confirmed` + the draft's name there. A different character reusing
    /// the same single draft therefore counts as *not* confirmed.
    ///
    /// [#465]: https://github.com/ctrlshiftaltdel/TalkDND/issues/465
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed_for: Option<String>,
}

fn one() -> i32 {
    1
}

fn is_false(v: &bool) -> bool {
    !*v
}

pub fn state_path(save: &Path) -> PathBuf {
    save.join("chargen.json")
}

pub fn load(save: &Path) -> Result<Creation> {
    let p = state_path(save);
    if !p.is_file() {
        bail!(
            "no character creation in progress here ({}); run `talkdnd new` first",
            p.display()
        );
    }
    let mut c: Creation =
        serde_json::from_str(&fs::read_to_string(&p)?).context("chargen.json is not valid")?;
    // Old creation files may still hold `2014` / `2024`; show the canonical
    // ruleset value from now on. The next store writes it back.
    if let Some(value) = &c.ruleset {
        if let Ok(ruleset) = Ruleset::parse(value) {
            c.ruleset = Some(ruleset.value().to_string());
        }
    }
    // Saves written before #465 only have the draft-level flags: read them as
    // "granted / confirmed for the character the draft currently names".
    // Nothing is rewritten here; the next `chargen` write stores both fields.
    let draft_id = c.draft_id();
    if c.confirmed_for.is_none() && c.confirmed {
        c.confirmed_for = draft_id.clone();
    }
    if c.gold_granted_for.is_none() && c.gold_granted {
        c.gold_granted_for = draft_id;
    }
    Ok(c)
}

pub fn store(save: &Path, c: &Creation) -> Result<()> {
    atomic_write(
        state_path(save),
        (serde_json::to_string_pretty(c)? + "\n").as_bytes(),
    )?;
    Ok(())
}

impl Creation {
    /// Engine edition for rules data. Accepts both the canonical ruleset
    /// values and the old `2014` / `2024` values.
    pub fn rs(&self) -> &str {
        match self.ruleset.as_deref().map(str::trim) {
            Some(value)
                if value.eq_ignore_ascii_case("5e-srd")
                    || value.eq_ignore_ascii_case("5e-full")
                    || value.eq_ignore_ascii_case("2014") =>
            {
                "2014"
            }
            _ => "2024",
        }
    }

    pub fn done(&self, step: &str) -> bool {
        match step {
            "ruleset" => self.ruleset.is_some(),
            "adventure" => self.adventure.is_some() || self.adventure_none,
            "species" => self.species.is_some(),
            "class" => self.class.is_some(),
            "level" => self.level_done,
            "subclass" => self.subclass.is_some() || !self.subclass_needed(),
            "fighting-style" => self.fighting_style.is_some() || self.style_level().is_none(),
            "proficiencies" => self.proficiencies_done,
            "traits" => {
                self.personality.is_some()
                    && self.ideals.is_some()
                    && self.bonds.is_some()
                    && self.flaws.is_some()
            }
            "background" => self.background.is_some(),
            "method" => {
                self.method.is_some()
                    && (self.method.as_deref() == Some("pointbuy") || !self.pool.is_empty())
            }
            "scores" => self.scores.len() == 6,
            "asi" => self.asi_done,
            "skills" => !self.skills.is_empty(),
            "equipment" => {
                (self.class_equipment.is_some()
                    || self.armor.is_some()
                    || !self.equipment.is_empty())
                    && (self.background_equipment.is_some()
                        || self
                            .background_def(None)
                            .is_none_or(|b| b.options.is_empty()))
            }
            "spells" => self.spells_done,
            "name" => self.name.is_some(),
            // #465: bound to the character, not to the (shared) draft, so a
            // second PC or an interrupted draft reports as unfinished.
            "confirm" => self.confirmed_for_current(),
            _ => false,
        }
    }

    /// Id the current draft would be written under (slug of its name).
    pub fn draft_id(&self) -> Option<String> {
        self.name.as_deref().map(slug).filter(|id| !id.is_empty())
    }

    /// Whether this draft's confirmation belongs to the name it holds now.
    pub fn confirmed_for_current(&self) -> bool {
        match (self.confirmed_for.as_deref(), self.draft_id()) {
            (Some(id), Some(draft)) => id == draft,
            _ => false,
        }
    }

    /// Whether starting gold was already paid to the current draft's id.
    pub fn gold_granted_for_current(&self) -> bool {
        match (self.gold_granted_for.as_deref(), self.draft_id()) {
            (Some(id), Some(draft)) => id == draft,
            _ => false,
        }
    }

    /// Mark the draft confirmed and remember which character it was for.
    pub fn mark_confirmed(&mut self) {
        self.confirmed = true;
        self.confirmed_for = self.draft_id();
    }

    /// Remember that starting gold went to the current draft's id.
    pub fn mark_gold_granted(&mut self) {
        self.gold_granted = true;
        self.gold_granted_for = self.draft_id();
    }

    /// Next unfinished step and its prompt. The level step shows the chosen
    /// adventure's suggested start range.
    pub fn next_step(&self) -> Option<(&'static str, String)> {
        let (step, label) = STEPS.iter().copied().find(|(s, _)| !self.done(s))?;
        let label = if step == "level" {
            self.level_prompt()
        } else {
            (*label).to_string()
        };
        Some((step, label))
    }

    /// Level at which the class gains a Fighting Style, if it is needed now.
    pub fn style_level(&self) -> Option<i32> {
        let (l, _) = crate::options::style_for_class(self.rs(), self.class.as_deref()?)?;
        (self.level >= l).then_some(l)
    }

    /// Background data: SRD, else the local book import.
    pub fn background_def(
        &self,
        book: Option<&crate::classdata::Book>,
    ) -> Option<crate::options::BackgroundDef> {
        let b = self.background.as_deref()?;
        crate::options::srd_background(self.rs(), b)
            .cloned()
            .or_else(|| book.and_then(|bk| bk.backgrounds.get(b).cloned()))
    }

    /// Background equipment and gold (empty when the background has no data).
    pub fn background_pack(
        &self,
        book: Option<&crate::classdata::Book>,
    ) -> crate::options::Resolved {
        self.background_def(book)
            .and_then(|b| {
                crate::options::background_equipment(&b, self.background_equipment.as_deref()).ok()
            })
            .unwrap_or_default()
    }

    /// Every starting item: class choice, background, then items the player named.
    pub fn all_items(&self, book: Option<&crate::classdata::Book>) -> Vec<String> {
        let mut v = self.class_items.clone();
        v.extend(self.background_pack(book).items);
        v.extend(self.equipment.iter().cloned());
        v
    }

    /// Body armor worn: the `armor` choice, else the first armor item.
    pub fn worn_armor(&self) -> Option<String> {
        match self.armor.as_deref() {
            Some(a) if a != "none" => Some(a.to_string()),
            Some(_) => None,
            None => self
                .all_items(None)
                .iter()
                .find_map(|i| crate::charsheet::armor_of(i).map(|a| a.0.to_string())),
        }
    }

    pub fn has_shield(&self) -> bool {
        self.shield
            || self
                .all_items(None)
                .iter()
                .any(|i| crate::charsheet::is_shield(i))
    }

    /// Slug of the chosen adventure (used for the start-level data lookup).
    pub fn adventure_slug(&self) -> Option<String> {
        if self.adventure_none {
            return None;
        }
        self.adventure
            .as_deref()
            .map(slug)
            .filter(|s| !s.is_empty() && s != "none")
    }

    /// Level at which the chosen class grants its subclass (from class data).
    pub fn subclass_level(&self) -> Option<i32> {
        let cid = self.class.as_deref()?;
        let book = crate::classdata::Book::srd(self.rs());
        book.class(cid).map(|c| c.subclass_level.unwrap_or(3))
    }

    /// True when the chosen class needs a subclass at the current level.
    pub fn subclass_needed(&self) -> bool {
        self.subclass_level().is_some_and(|sl| self.level >= sl)
    }

    /// Prompt for the level step, including the adventure's suggested range.
    pub fn level_prompt(&self) -> String {
        match self
            .adventure_slug()
            .as_deref()
            .and_then(crate::classdata::adventure)
        {
            Some(a) => format!(
                "起始等级 {}-{}{}",
                a.start_level_min,
                a.start_level_max,
                a.note
                    .as_deref()
                    .map(|n| format!("（{n}）"))
                    .unwrap_or_default()
            ),
            None => "起始等级 1..20".to_string(),
        }
    }

    /// Armor and shield proficiencies from the class plus the chosen subclass.
    pub fn armor_proficiency(&self) -> Vec<String> {
        let book = crate::classdata::Book::srd(self.rs());
        let mut v: Vec<String> = self
            .class
            .as_deref()
            .map(data::armor)
            .unwrap_or(&[])
            .iter()
            .map(|s| s.to_string())
            .collect();
        if let (Some(cid), Some(sid)) = (self.class.as_deref(), self.subclass.as_deref()) {
            if let Some(sub) = book.class(cid).and_then(|c| c.subclasses.get(&slug(sid))) {
                v.extend(sub.armor_proficiency.iter().cloned());
            }
        }
        v
    }

    /// Increases that apply automatically (2014 species).
    pub fn fixed_asi(&self) -> BTreeMap<String, i32> {
        let mut m = BTreeMap::new();
        if self.rs() == "2014" {
            if let Some(sp) = self
                .species
                .as_deref()
                .and_then(|s| data::species("2014", s))
            {
                for (a, v) in sp.asi {
                    *m.entry(a.to_string()).or_insert(0) += v;
                }
            }
        }
        m
    }

    pub fn final_scores(&self) -> BTreeMap<String, i32> {
        let fixed = self.fixed_asi();
        ABILITIES
            .iter()
            .map(|a| {
                let base = self.scores.get(*a).copied().unwrap_or(10);
                let bonus =
                    fixed.get(*a).copied().unwrap_or(0) + self.asi.get(*a).copied().unwrap_or(0);
                (a.to_string(), base + bonus)
            })
            .collect()
    }

    pub fn mods(&self) -> BTreeMap<String, i32> {
        self.final_scores()
            .into_iter()
            .map(|(k, v)| (k, data::modifier(v)))
            .collect()
    }

    pub fn hp(&self) -> Option<i32> {
        let cls = data::class(self.class.as_deref()?)?;
        let con = self.mods()["con"];
        let sp_bonus = self
            .species
            .as_deref()
            .and_then(|s| data::species(self.rs(), s))
            .map(|s| s.hp_per_level)
            .unwrap_or(0);
        let avg = cls.hit_die / 2 + 1;
        let lvl = self.level.max(1);
        Some((cls.hit_die + con + sp_bonus) + (lvl - 1) * (avg + con + sp_bonus))
    }

    pub fn ac(&self) -> i32 {
        let defense =
            self.fighting_style.as_deref() == Some("defense") && self.worn_armor().is_some();
        self.ac_unstyled() + i32::from(defense)
    }

    /// AC without a worn-armor-free override; `ac_unarmored` is the no-armor value.
    pub fn ac_unarmored(&self) -> i32 {
        let mut c = self.clone();
        c.armor = Some("none".into());
        c.shield = false;
        c.class_items.clear();
        c.equipment.clear();
        c.background = None;
        c.ac_unstyled()
    }

    fn ac_unstyled(&self) -> i32 {
        let m = self.mods();
        let dex = m["dex"];
        let shield = if self.has_shield() { 2 } else { 0 };
        let worn = self.worn_armor();
        match worn.as_deref() {
            Some(a) => match data::ARMOR.iter().find(|(id, _, _)| *id == a) {
                Some((_, base, cap)) => base + cap.map_or(dex, |c| dex.min(c)) + shield,
                None => 10 + dex + shield,
            },
            None => match self.class.as_deref() {
                Some("barbarian") => 10 + dex + m["con"] + shield,
                Some("monk") if !self.has_shield() => 10 + dex + m["wis"],
                _ => 10 + dex + shield,
            },
        }
    }

    /// Skills granted without choice (background, species).
    pub fn granted_skills(&self) -> Vec<String> {
        let mut v = Vec::new();
        if let Some(b) = self.background.as_deref() {
            match data::background(self.rs(), b) {
                Some(bg) => v.extend(bg.skills.iter().map(|s| s.to_string())),
                None => v.extend(self.background_skills.iter().cloned()),
            }
        }
        if let Some(sp) = self
            .species
            .as_deref()
            .and_then(|s| data::species(self.rs(), s))
        {
            v.extend(sp.skills.iter().map(|s| s.to_string()));
        }
        v
    }
}

mod sheet;
mod validate;

pub use sheet::{
    map_spell_text, map_spell_texts, markdown_spells, parse_abilities, roll_pool, sheet,
    sheet_with, slug, spell_lists_from_text, valid_id,
};
pub use validate::{resolve_placeholder, validate, validate_with, Report};

#[cfg(test)]
mod tests;
