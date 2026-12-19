//! Structured character data: `Saves/<slot>/sheets/<id>.yaml` is the source of
//! truth for build options, inventory, inspiration, exhaustion and notes; live
//! combat values (HP, temp HP, resources, conditions, death saves) live in
//! `combat/party-state.yaml`, shared with combat-sim. The Markdown sheet
//! (`Characters/<Name>.md`) is rendered from both and never edited by hand.

use crate::classdata::{self, Book};
use crate::{check, data, options, save};
use anyhow::{anyhow, bail, Context, Result};
use combat_sim::content::schema::ResourceDef;
use combat_sim::dice::DiceRng;
use combat_sim::fsutil::atomic_write;
use combat_sim::party::{Member, PartyState};
use combat_sim::state::ResourceState;
use serde::{Deserialize, Serialize};
use serde_norway::{Mapping, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const BEGIN: &str =
    "<!-- talkdnd:char 以下由 `talkdnd char` 生成，不要手改；改动一律用 `talkdnd char <名字> …` -->";
pub const END: &str = "<!-- /talkdnd:char -->";

fn one() -> i32 {
    1
}

/// Charge tracking for charged magic items (`sheets/<id>.yaml`, Phase L3.2).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ItemCharges {
    pub current: i32,
    pub max: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recharge_dice: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub break_on_zero: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Item {
    pub name: String,
    #[serde(default = "one")]
    pub qty: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub equipped: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub attuned: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ammo: bool,
    /// Magic bonus to attack and damage (weapons).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub bonus: i32,
    /// Extra AC while equipped (shields, rings, magic armor).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ac_bonus: i32,
    /// Original-content id (`O-001`) when this is a registered original item.
    /// DM-only: never rendered onto the player-facing sheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
    /// Optional charge ledger for charged magic items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charges: Option<ItemCharges>,
    /// True when a charged magic item failed its zero-charge d20=1 break check.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub broken: bool,
}

fn is_zero(v: &i32) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct CharFile {
    pub version: u32,
    pub id: String,
    pub name: String,
    /// Markdown sheet path relative to the save (e.g. `Characters/Yier.md`).
    pub file: String,
    /// Who runs this party member: `player` (a player's character) or `dm`
    /// (a companion the DM plays). Both live in `Characters/`; the folder no
    /// longer tells them apart. Missing on older files: see [`infer_controller`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller: Option<String>,
    pub ruleset: String,
    /// Free sheet fields: class, species, background, alignment, traits,
    /// ideals, bonds, flaws, appearance, backstory, allies, player.
    #[serde(default)]
    pub info: BTreeMap<String, String>,
    #[serde(default)]
    pub fighting_style: Option<String>,
    #[serde(default)]
    pub feats: Vec<String>,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub tools: Vec<String>,
    /// Extra features & traits lines (background feature, feats, ...).
    #[serde(default)]
    pub features: Vec<String>,
    /// Weapon proficiencies: simple, martial or weapon ids.
    #[serde(default)]
    pub weapon_prof: Vec<String>,
    #[serde(default)]
    pub masteries: Vec<String>,
    #[serde(default)]
    pub inventory: Vec<Item>,
    /// AC without armor items (unarmored formula or a migrated sheet's AC).
    #[serde(default)]
    pub ac_base: i32,
    /// The migrated AC already includes worn armor (Defense applies).
    #[serde(default)]
    pub ac_base_armored: bool,
    /// The migrated AC already includes any fighting-style bonus (Defense
    /// is not added again on top of `ac_base`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ac_base_has_style: bool,
    #[serde(default)]
    pub inspiration: bool,
    #[serde(default)]
    pub exhaustion: i32,
    #[serde(default)]
    pub notes: Vec<String>,
    /// Freeform DM notes for what the programs cannot model.
    #[serde(default)]
    pub dm_notes: String,
    /// Prose part of the sheet (identity, scores, skills, features).
    #[serde(default)]
    pub body_md: String,
    /// Text after the generated part (level-up records).
    #[serde(default)]
    pub tail_md: String,
    /// The combat-sim block (single copy; rendered into the sheet).
    #[serde(default)]
    pub combat: Value,
    /// Structured spell lists (schema 10; docs/SPELLCASTING.md §3.5). The
    /// sheet's `spells` block is the only source of the character's lists;
    /// the Markdown `## 法术` section is a rendering, never the source.
    /// `None` on sheets written before schema 10 or on multiclass sheets
    /// (which store per-class lists in `spells_by_class`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spells: Option<SpellLists>,
    /// Multiclass entries (empty on single-class v1 sheets; >= 2 entries on
    /// multiclass v2 sheets). Single-class sheets stay `version = 1`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<ClassEntry>,
    /// Per-class structured spell lists for multiclass characters (keyed by
    /// class id). Empty on single-class sheets (which use `spells`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub spells_by_class: BTreeMap<String, SpellLists>,
}

/// One class entry on a multiclass character sheet (`CharFile.version = 2`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ClassEntry {
    pub id: String,
    pub level: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subclass: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub primary: bool,
}

/// The `spells` block of a character sheet: mode, ability and the id lists
/// (schema 10). `version` is the block format (currently 1); ids match the
/// combat content ids. `CharFile.version` stays 1 — old binaries refuse the
/// whole save at `save-meta` (schema 10) before they could drop this block.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SpellLists {
    /// Block format version (currently 1).
    #[serde(default)]
    pub version: u32,
    /// How the class casts: `known`, `prepared` or `spellbook`.
    #[serde(default)]
    pub mode: String,
    /// Spellcasting ability (`wis`, ...). Audit copy of the class data;
    /// commands fail closed when it disagrees with `classes-<edition>.yaml`.
    #[serde(default)]
    pub ability: String,
    #[serde(default)]
    pub cantrips: Vec<String>,
    /// Prepared spells (prepared/spellbook modes).
    #[serde(default)]
    pub prepared: Vec<String>,
    /// Known spells (known mode).
    #[serde(default)]
    pub known: Vec<String>,
    /// Spellbook contents (spellbook mode; prepare from this).
    #[serde(default)]
    pub book: Vec<String>,
    /// Subclass grants: always prepared, not counted, not unpreparable.
    #[serde(default)]
    pub always_prepared: Vec<String>,
    /// Mystic Arcanum (warlock): one spell per unlocked ring 6..=9.
    #[serde(default)]
    pub arcanum: Vec<String>,
    /// 2014/2024 Land: the chosen terrain for the subclass's terrain-grouped
    /// always-prepared grants (serde default; additive within schema 10).
    /// Set with `spells terrain <地形>`; seeding gates on it (§3.9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<String>,
    /// Old free-text entries that could not be mapped to ids (kept verbatim;
    /// the DM maps them with `spells adopt --map`, T3).
    #[serde(default)]
    pub legacy: Vec<String>,
}

impl SpellLists {
    /// The list that `mode` reads from: `known` for known mode, `book` for
    /// spellbook mode, else `prepared`.
    pub fn mode_list(&self) -> &Vec<String> {
        match self.mode.as_str() {
            "known" => &self.known,
            "spellbook" => &self.book,
            _ => &self.prepared,
        }
    }

    /// Fill the format version and keep every list present. Used by the
    /// schema-10 migration for sheets that already carry a block: the
    /// player's lists are never touched, only missing defaults are added.
    pub fn fill_defaults(&mut self) {
        if self.version == 0 {
            self.version = 1;
        }
    }
}

/// `controller` value for a player's character.
pub const PLAYER: &str = "player";
/// `controller` value for a companion run by the DM.
pub const DM: &str = "dm";

/// Controller of a party member whose structured file has no `controller`
/// yet: a sheet still under `NPCs/` or with `kind: npc` in its combat block
/// is a DM-run companion, everything else is a player's character.
pub fn infer_controller(file: &str, combat: &Value) -> &'static str {
    let file = file.replace('\\', "/");
    if file.starts_with("NPCs/") || combat.get("kind").and_then(|v| v.as_str()) == Some("npc") {
        DM
    } else {
        PLAYER
    }
}

/// Short Chinese label for a controller, used on sheets and in summaries.
pub fn controller_label(c: &str) -> &'static str {
    if c == DM {
        "DM 操控的同伴（companion）"
    } else {
        "玩家角色（player）"
    }
}

/// Controller of a sheet found on disk: `sheets/<id>.yaml` `controller`
/// when present, else inferred from its path and combat block.
pub fn controller_for(save_dir: &Path, s: &check::Sheet) -> &'static str {
    let from_file = fs::read_to_string(path(save_dir, &s.id))
        .ok()
        .and_then(|t| serde_norway::from_str::<Value>(&t).ok())
        .and_then(|v| {
            v.get("controller")
                .and_then(|c| c.as_str())
                .map(str::to_string)
        });
    match from_file.as_deref() {
        Some(DM) => DM,
        Some(PLAYER) => PLAYER,
        _ => {
            let rel = s
                .file
                .strip_prefix(save_dir)
                .unwrap_or(&s.file)
                .to_string_lossy()
                .replace('\\', "/");
            infer_controller(&rel, &s.block)
        }
    }
}

pub fn path(save: &Path, id: &str) -> PathBuf {
    save.join("sheets").join(format!("{id}.yaml"))
}

fn party_path(save: &Path) -> PathBuf {
    save.join("combat").join(combat_sim::party::FILE_NAME)
}

fn get_i(v: &Value, k: &str) -> Option<i64> {
    v.get(k).and_then(|x| x.as_i64())
}

impl CharFile {
    pub fn score(&self, a: &str) -> i32 {
        self.combat
            .get("abilities")
            .and_then(|x| x.get(a))
            .and_then(|v| v.as_i64())
            .unwrap_or(10) as i32
    }
    pub fn m(&self, a: &str) -> i32 {
        data::modifier(self.score(a))
    }
    pub fn prof(&self) -> i32 {
        get_i(&self.combat, "prof").unwrap_or(2) as i32
    }
    pub fn level(&self) -> i32 {
        get_i(&self.combat, "level").unwrap_or(1) as i32
    }
    pub fn max_hp(&self) -> i32 {
        get_i(&self.combat, "hp").unwrap_or(1) as i32
    }
    fn set(&mut self, k: &str, v: Value) {
        if let Value::Mapping(m) = &mut self.combat {
            m.insert(Value::String(k.into()), v);
        }
    }
    /// `player` or `dm`; see [`infer_controller`] for files without the field.
    pub fn controller(&self) -> &'static str {
        match self.controller.as_deref() {
            Some(DM) => DM,
            Some(PLAYER) => PLAYER,
            _ => infer_controller(&self.file, &self.combat),
        }
    }
    pub fn class(&self) -> Option<String> {
        if let Some(primary) = self.classes.iter().find(|c| c.primary) {
            return Some(primary.id.clone());
        }
        if let Some(first) = self.classes.first() {
            return Some(first.id.clone());
        }
        self.info.get("class").cloned()
    }
    pub fn is_multiclass(&self) -> bool {
        self.classes.len() > 1
    }
    pub fn effective_classes(&self) -> Vec<ClassEntry> {
        if !self.classes.is_empty() {
            return self.classes.clone();
        }
        if let Some(cid) = self.info.get("class").filter(|s| !s.trim().is_empty()) {
            let cid = crate::chargen::slug(cid);
            if !cid.is_empty() {
                return vec![ClassEntry {
                    id: cid,
                    level: self.level().clamp(1, 20),
                    subclass: self
                        .info
                        .get("subclass")
                        .map(|s| crate::chargen::slug(s))
                        .filter(|s| !s.is_empty()),
                    primary: true,
                }];
            }
        }
        Vec::new()
    }
    pub fn class_summary(&self) -> String {
        let entries = self.effective_classes();
        if entries.is_empty() {
            return String::new();
        }
        entries
            .iter()
            .map(|c| match &c.subclass {
                Some(sub) if !sub.is_empty() => format!("{} {} ({sub})", c.id, c.level),
                _ => format!("{} {}", c.id, c.level),
            })
            .collect::<Vec<_>>()
            .join(" / ")
    }
    pub fn class_level(&self, class_id: &str) -> Option<i32> {
        self.effective_classes()
            .into_iter()
            .find(|c| c.id == class_id)
            .map(|c| c.level)
    }
    fn find_item(&self, name: &str) -> Result<usize> {
        let n = name.trim().to_lowercase();
        if let Some(i) = self
            .inventory
            .iter()
            .position(|it| it.name.to_lowercase() == n)
        {
            return Ok(i);
        }
        let hits: Vec<usize> = (0..self.inventory.len())
            .filter(|i| self.inventory[*i].name.to_lowercase().contains(&n))
            .collect();
        match hits.as_slice() {
            [i] => Ok(*i),
            [] => bail!("{} has no item `{name}`", self.name),
            _ => bail!(
                "`{name}` matches several items: {}",
                hits.iter()
                    .map(|i| self.inventory[*i].name.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

// Domain submodules. Public items are re-exported so the paths that existed on
// the single-file module (`crate::charsheet::CharFile`, `...::Op`, ...) keep
// working; `#[cfg(test)] mod tests` below stays a child of this module.
mod derive;
mod ops;
mod parse;
mod render;
mod spells;
mod storage;

pub use derive::*;
pub use ops::*;
pub use parse::*;
pub use render::*;
pub use spells::*;
pub use storage::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn cf(rs: &str) -> CharFile {
        let combat: Value = serde_norway::from_str(
            "id: tess\nname: Tess\nkind: pc\nside: party\nlevel: 1\nac: 10\nhp: 12\nprof: 2\nabilities: {str: 16, dex: 12, con: 14, int: 10, wis: 10, cha: 8}\nsaves: {str: 5, con: 4}\nattacks:\n  - {id: unarmed, name: Unarmed Strike, kind: melee, ability: str, to_hit: 5, damage: [{dice: \"4\", type: bludgeoning}], reach: 5}\n",
        )
        .unwrap();
        CharFile {
            version: 1,
            id: "tess".into(),
            name: "Tess".into(),
            file: "Characters/Tess.md".into(),
            ruleset: rs.into(),
            ac_base: 11,
            weapon_prof: vec!["simple".into(), "martial".into()],
            combat,
            ..Default::default()
        }
    }

    fn atk<'a>(c: &'a CharFile, id: &str) -> &'a Value {
        match c.combat.get("attacks") {
            Some(Value::Sequence(v)) => v
                .iter()
                .find(|a| a.get("id").and_then(|x| x.as_str()) == Some(id))
                .unwrap_or_else(|| panic!("no attack {id}")),
            _ => panic!(),
        }
    }

    fn dice(a: &Value) -> String {
        a["damage"][0]["dice"].as_str().unwrap().to_string()
    }

    #[test]
    fn gwf_2014_and_2024() {
        let book = Book::srd("2014");
        let mut c = cf("2014");
        c.fighting_style = Some("great-weapon-fighting".into());
        c.inventory.push(Item {
            name: "greatsword".into(),
            qty: 1,
            equipped: true,
            ..Default::default()
        });
        c.inventory.push(Item {
            name: "longsword".into(),
            qty: 1,
            equipped: true,
            ..Default::default()
        });
        recompute(&mut c, &book);
        assert_eq!(
            atk(&c, "greatsword")["reroll_damage_below"].as_i64(),
            Some(2)
        );
        assert!(atk(&c, "longsword").get("reroll_damage_below").is_none());
        assert_eq!(
            atk(&c, "longsword-2h")["reroll_damage_below"].as_i64(),
            Some(2)
        );
        assert_eq!(dice(atk(&c, "longsword-2h")), "1d10+3");
        assert!(atk(&c, "unarmed").is_mapping());
        let mut d = cf("2024");
        d.fighting_style = Some("great-weapon-fighting".into());
        d.inventory.push(Item {
            name: "greatsword".into(),
            qty: 1,
            equipped: true,
            ..Default::default()
        });
        recompute(&mut d, &Book::srd("2024"));
        assert_eq!(atk(&d, "greatsword")["damage_die_min"].as_i64(), Some(3));
    }

    #[test]
    fn migrated_ac_not_stacked_with_defense() {
        let book = Book::srd("2014");
        // Armor and shield named on the old sheet become equipped items.
        let mut c = cf("2014");
        c.ac_base = 19;
        let body = "- 战斗风格：防御（Defense）\n- 装备：链甲（chain mail）、盾牌\n- 护甲熟练：所有护甲、盾牌\n";
        migrate_armor(&mut c, body);
        assert!(c
            .inventory
            .iter()
            .any(|i| i.name == "chain mail" && i.equipped));
        assert!(c.inventory.iter().any(|i| i.name == "shield" && i.equipped));
        assert_eq!(c.fighting_style.as_deref(), Some("defense"));
        c.fighting_style = Some("defense".into());
        recompute(&mut c, &book);
        assert_eq!(c.combat["ac"].as_i64(), Some(19));
        // Items do not explain the AC: keep it, style already included.
        let mut d = cf("2014");
        d.ac_base = 19;
        d.ac_base_armored = true;
        migrate_armor(&mut d, "- 护甲：链甲（chain mail）\n");
        assert!(d.inventory.is_empty() && d.ac_base_has_style);
        d.fighting_style = Some("defense".into());
        recompute(&mut d, &book);
        assert_eq!(d.combat["ac"].as_i64(), Some(19), "no second +1");
    }

    #[test]
    fn defense_dueling_archery() {
        let book = Book::srd("2014");
        let mut c = cf("2014");
        c.fighting_style = Some("defense".into());
        recompute(&mut c, &book);
        assert_eq!(c.combat["ac"].as_i64(), Some(11), "no armor, no Defense");
        c.inventory.push(Item {
            name: "chain mail".into(),
            qty: 1,
            equipped: true,
            ..Default::default()
        });
        c.inventory.push(Item {
            name: "shield".into(),
            qty: 1,
            equipped: true,
            ..Default::default()
        });
        recompute(&mut c, &book);
        assert_eq!(c.combat["ac"].as_i64(), Some(16 + 2 + 1));
        c.fighting_style = Some("dueling".into());
        c.inventory.push(Item {
            name: "longsword".into(),
            qty: 1,
            equipped: true,
            ..Default::default()
        });
        recompute(&mut c, &book);
        assert_eq!(c.combat["ac"].as_i64(), Some(18));
        assert_eq!(dice(atk(&c, "longsword")), "1d8+5");
        assert_eq!(dice(atk(&c, "longsword-2h")), "1d10+3");
        c.fighting_style = Some("archery".into());
        c.inventory.push(Item {
            name: "longbow".into(),
            qty: 1,
            equipped: true,
            ..Default::default()
        });
        recompute(&mut c, &book);
        assert_eq!(atk(&c, "longbow")["to_hit"].as_i64(), Some(1 + 2 + 2));
        assert_eq!(dice(atk(&c, "longsword")), "1d8+3");
        // Unequip removes the attack.
        c.inventory.retain(|i| i.name != "longbow");
        recompute(&mut c, &book);
        assert!(
            matches!(c.combat.get("attacks"), Some(Value::Sequence(v)) if !v.iter().any(|a| a["id"].as_str() == Some("longbow")))
        );
    }

    #[test]
    fn emitted_block_round_trips_and_keeps_flow_lines() {
        let mut c = cf("2014");
        c.inventory.push(Item {
            name: "greatsword".into(),
            qty: 1,
            equipped: true,
            ..Default::default()
        });
        recompute(&mut c, &Book::srd("2014"));
        let y = emit_block(&c.combat);
        assert!(y.contains("saves: {str: 5, con: 4}"), "{y}");
        assert!(y.contains("  - {id: greatsword"), "{y}");
        let back: Value = serde_norway::from_str(&y).unwrap();
        assert_eq!(back, c.combat);
        let _: combat_sim::content::schema::Creature = serde_norway::from_value(back).unwrap();
    }

    #[test]
    fn hp_transitions_add_and_remove_dying_conditions() {
        struct FixedRng(u32);
        impl DiceRng for FixedRng {
            fn roll_die(&mut self, sides: u32) -> u32 {
                assert_eq!(sides, 20);
                self.0
            }
        }

        let root = std::env::temp_dir().join(format!("talkdnd-dying-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let d = root.join("Saves/2030-01-01-01");
        fs::create_dir_all(&d).unwrap();
        fs::create_dir_all(root.join("Rules/combat/common")).unwrap();
        fs::write(
            root.join("Rules/combat/common/rules.yaml"),
            "rules:\n  dying_conditions: [unconscious]\n",
        )
        .unwrap();
        let book = Book::srd("2014");
        let mut cf = cf("2014");
        let mut ps = PartyState::default();
        ps.members.insert(
            "tess".into(),
            Member {
                name: "Tess".into(),
                hp: 12,
                max_hp: 12,
                ..Default::default()
            },
        );
        let mut out = Vec::new();
        let mut rng = FixedRng(1);

        apply(
            &d,
            &mut cf,
            &mut ps,
            &book,
            Op::Damage { amount: 12 },
            &mut rng,
            &mut out,
        )
        .unwrap();
        assert_eq!(ps.members["tess"].hp, 0);
        assert!(ps.members["tess"]
            .conditions
            .iter()
            .any(|c| c.condition == "unconscious"));

        apply(
            &d,
            &mut cf,
            &mut ps,
            &book,
            Op::Heal { amount: 5 },
            &mut rng,
            &mut out,
        )
        .unwrap();
        assert_eq!(ps.members["tess"].hp, 5);
        assert!(ps.members["tess"].conditions.is_empty());

        apply(
            &d,
            &mut cf,
            &mut ps,
            &book,
            Op::Damage { amount: 5 },
            &mut rng,
            &mut out,
        )
        .unwrap();
        apply(
            &d,
            &mut cf,
            &mut ps,
            &book,
            Op::DeathSave {
                result: "roll".into(),
            },
            &mut FixedRng(20),
            &mut out,
        )
        .unwrap();
        assert_eq!(ps.members["tess"].hp, 1);
        assert!(ps.members["tess"].conditions.is_empty());

        apply(
            &d,
            &mut cf,
            &mut ps,
            &book,
            Op::Damage { amount: 5 },
            &mut rng,
            &mut out,
        )
        .unwrap();
        assert!(ps.members["tess"]
            .conditions
            .iter()
            .any(|c| c.condition == "unconscious"));
        apply(
            &d,
            &mut cf,
            &mut ps,
            &book,
            Op::Rest {
                kind: "long".into(),
                hd: 0,
                die: None,
                food_and_water: false,
                consume_supplies: false,
            },
            &mut rng,
            &mut out,
        )
        .unwrap();
        assert_eq!(ps.members["tess"].hp, 12);
        assert!(ps.members["tess"].conditions.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn character_long_rest_checks_nutrition_and_regains_hit_dice_by_edition() {
        let dir = std::env::temp_dir();
        for (edition, food_and_water, expected_level, expected_dice) in [
            ("2014", false, 3, 2),
            ("2014", true, 2, 2),
            ("2024", false, 2, 5),
        ] {
            let book = Book::srd(edition);
            let mut character = cf(edition);
            character.exhaustion = 3;
            let mut party = PartyState::default();
            let mut member = Member {
                name: "Tess".into(),
                hp: 1,
                max_hp: 12,
                ..Default::default()
            };
            member.resources.insert(
                "hit-dice".into(),
                ResourceState {
                    current: 0,
                    max: 5,
                    recharge: combat_sim::content::schema::Recharge::Long,
                    short_rest_regain: None,
                },
            );
            party.members.insert(character.id.clone(), member);
            apply(
                &dir,
                &mut character,
                &mut party,
                &book,
                Op::Rest {
                    kind: "long".into(),
                    hd: 0,
                    die: None,
                    food_and_water,
                    consume_supplies: false,
                },
                &mut combat_sim::dice::seeded_rng(0),
                &mut Vec::new(),
            )
            .unwrap();
            let member = &party.members[&character.id];
            assert_eq!(character.exhaustion, expected_level);
            assert_eq!(member.resources["hit-dice"].current, expected_dice);
            assert_eq!(member.hp, 12);
        }
    }

    #[test]
    fn split_old_sheet_keeps_body_and_tail() {
        let md = "# A\n\nbody\n\n## 战斗数据块（combat-sim）\n\n> x\n\n```combat yaml\nid: a\nhp: 3\n```\n\n## 升级记录\n\n- up\n";
        let (b, blk, t) = split_md(md);
        assert_eq!(b, "# A\n\nbody");
        assert_eq!(blk.unwrap()["hp"].as_i64(), Some(3));
        assert_eq!(t, "## 升级记录\n\n- up");
    }

    #[test]
    fn rerunning_chargen_sheet_keeps_play_data() {
        let d = std::env::temp_dir().join(format!("talkdnd-fromchargen-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("Characters")).unwrap();
        fs::create_dir_all(d.join("combat")).unwrap();
        let book = Book::srd("2014");
        let mut c = crate::chargen::Creation {
            ruleset: Some("2014".into()),
            species: Some("human".into()),
            class: Some("fighter".into()),
            background: Some("acolyte".into()),
            method: Some("array".into()),
            pool: data::STANDARD_ARRAY.to_vec(),
            level: 1,
            level_done: true,
            asi_done: true,
            spells_done: true,
            name: Some("Aria".into()),
            armor: Some("chain-mail".into()),
            shield: true,
            ..Default::default()
        };
        for (a, v) in ["str", "dex", "con", "int", "wis", "cha"]
            .iter()
            .zip(data::STANDARD_ARRAY)
        {
            c.scores.insert(a.to_string(), v);
        }
        let (id, md) = crate::chargen::sheet_with(&c, "p", &book, Some(&d)).unwrap();
        assert_eq!(id, "aria");
        let sheet = d.join("Characters/aria.md");
        fs::write(&sheet, &md).unwrap();
        let mut saved = from_chargen(&d, &c, &book, &sheet).unwrap();
        saved.inventory.push(Item {
            name: "potion of healing".into(),
            qty: 2,
            ..Default::default()
        });
        saved.notes.push("met the baron".into());
        saved.dm_notes = "secret".into();
        saved.feats.push("Alert".into());
        saved.languages.push("Elvish".into());
        saved.tools.push("thieves' tools".into());
        saved.fighting_style = Some("defense".into());
        store(&d, &saved).unwrap();

        // Re-running the creation sheet must not wipe play data.
        let again = from_chargen(&d, &c, &book, &sheet).unwrap();
        assert!(again
            .inventory
            .iter()
            .any(|i| i.name == "potion of healing" && i.qty == 2));
        assert!(again.notes.iter().any(|n| n == "met the baron"));
        assert_eq!(again.dm_notes, "secret");
        assert!(again.feats.iter().any(|f| f == "Alert"));
        assert!(again.languages.iter().any(|l| l == "Elvish"));
        assert!(again.tools.iter().any(|t| t == "thieves' tools"));
        assert_eq!(again.fighting_style.as_deref(), Some("defense"));
        let rendered = fs::read_to_string(&sheet).unwrap();
        assert!(rendered.contains("potion of healing"), "{rendered}");
        assert!(rendered.contains("met the baron"), "{rendered}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn store_rejects_path_traversal_ids() {
        let d = std::env::temp_dir().join(format!("talkdnd-badid-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let mut c = cf("2014");
        c.id = "../../evil".into();
        assert!(store(&d, &c).is_err());
        assert!(!d.join("sheets").join("..").exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn commit_rejects_sheet_paths_outside_the_save() {
        let base = std::env::temp_dir().join(format!("talkdnd-badfile-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let d = base.join("save");
        fs::create_dir_all(&d).unwrap();
        let mut c = cf("2014");
        c.file = "../evil.md".into();
        assert!(commit(&d, &c, &PartyState::default()).is_err());
        assert!(!base.join("evil.md").exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn items_and_armor() {
        let i = parse_item("20 arrows");
        assert_eq!((i.qty, i.name.as_str(), i.ammo), (20, "arrows", true));
        assert_eq!(
            armor_of("studded leather armor").unwrap().0,
            "studded-leather"
        );
        assert_eq!(armor_of("皮甲").unwrap().0, "leather");
        assert!(armor_of("half plate").unwrap().0 == "half-plate");
        assert!(armor_of("rope").is_none());
        assert_eq!(add_flat("1d8+3", 2), "1d8+5");
    }

    #[test]
    fn unidentified_original_item_uses_appearance_in_the_player_sheet() {
        let d = std::env::temp_dir().join(format!("talkdnd-itemmask-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for sub in ["Characters", "combat"] {
            fs::create_dir_all(d.join(sub)).unwrap();
        }
        fs::write(
            d.join("identified.yaml"),
            "version: 1\nentries:\n  - {name: Moonblade, identified: false, appearance: 一把没有光泽的弯刀}\n",
        )
        .unwrap();
        let mut c = cf("2014");
        c.inventory.push(Item {
            name: "Moonblade".into(),
            original: Some("O-001".into()),
            ..Default::default()
        });
        c.inventory.push(Item {
            name: "Silver Key".into(),
            original: Some("O-002".into()),
            ..Default::default()
        });
        let ps = PartyState::default();
        commit(&d, &c, &ps).unwrap();
        let md = fs::read_to_string(d.join("Characters/Tess.md")).unwrap();
        assert!(md.contains("一把没有光泽的弯刀"), "{md}");
        assert!(!md.contains("Moonblade"), "{md}");
        assert!(md.contains("一件未鉴定的物品"), "{md}");
        assert!(!md.contains("Silver Key"), "{md}");
        let stored = fs::read_to_string(d.join("sheets/tess.yaml")).unwrap();
        assert!(stored.contains("name: Moonblade"), "{stored}");
        assert!(stored.contains("name: Silver Key"), "{stored}");

        crate::identify::identify(&d, "Moonblade", "check", None).unwrap();
        commit(&d, &c, &ps).unwrap();
        let md = fs::read_to_string(d.join("Characters/Tess.md")).unwrap();
        assert!(md.contains("Moonblade"), "{md}");
        assert!(!md.contains("一把没有光泽的弯刀"), "{md}");
        assert!(md.contains("一件未鉴定的物品"), "{md}");
        assert!(!md.contains("Silver Key"), "{md}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn item_add_requires_canon_or_a_registered_original() {
        let d = std::env::temp_dir().join(format!("talkdnd-origitem-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for sub in ["Characters", "Sessions", "combat"] {
            fs::create_dir_all(d.join(sub)).unwrap();
        }
        fs::write(d.join("Sessions/s1.md"), "# log\n").unwrap();
        crate::migrate::init_with_deviation(
            &d,
            &crate::migrate::Deviation::new(Some(1), Some(25)).unwrap(),
        )
        .unwrap();
        fs::write(
            d.join("original.yaml"),
            "version: 1\nentries:\n  - {id: O-001, type: item, name: Moonblade, rarity: uncommon, chapter: 未分章, logged: \"2026-10-22 10:00\"}\n",
        )
        .unwrap();
        let book = Book::srd("2014");
        let mut c = cf("2014");
        let mut ps = PartyState::default();
        ps.members.insert(
            "tess".into(),
            Member {
                name: "Tess".into(),
                hp: 12,
                max_hp: 12,
                ..Default::default()
            },
        );
        let mut out = Vec::new();
        let mut rng = combat_sim::dice::seeded_rng(1);
        let item = |action: &str, name: &str, canon: bool, original: Option<&str>| Op::Item {
            action: action.into(),
            name: vec![name.into()],
            qty: None,
            equip: false,
            bonus: None,
            ac_bonus: None,
            ammo: false,
            charges_max: None,
            recharge_dice: None,
            break_on_zero: false,
            canon,
            original: original.map(str::to_string),
        };
        apply(
            &d,
            &mut c,
            &mut ps,
            &book,
            item("add", "longsword", false, None),
            &mut rng,
            &mut out,
        )
        .unwrap();
        assert!(c.inventory.iter().any(|i| i.name == "longsword"));
        // Not in the data and not registered: refused with both hints.
        let e = apply(
            &d,
            &mut c,
            &mut ps,
            &book,
            item("add", "vorpal sword", false, None),
            &mut rng,
            &mut out,
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("--canon") && e.contains("--original"), "{e}");
        assert!(!c.inventory.iter().any(|i| i.name == "vorpal sword"));
        // The DM checked the book: --canon accepts it.
        apply(
            &d,
            &mut c,
            &mut ps,
            &book,
            item("add", "vorpal sword", true, None),
            &mut rng,
            &mut out,
        )
        .unwrap();
        // A registered item original is accepted and keeps its DM-only marker.
        apply(
            &d,
            &mut c,
            &mut ps,
            &book,
            item("add", "Moonblade", false, Some("O-001")),
            &mut rng,
            &mut out,
        )
        .unwrap();
        let moon = c.inventory.iter().find(|i| i.name == "Moonblade").unwrap();
        assert_eq!(moon.original.as_deref(), Some("O-001"));
        let md = render(&c, None);
        assert!(!md.contains("O-001") && !md.contains("original"), "{md}");
        // Bogus ids are refused.
        for id in ["O-999", "O-002"] {
            let e = apply(
                &d,
                &mut c,
                &mut ps,
                &book,
                item("add", "Moonblade", false, Some(id)),
                &mut rng,
                &mut out,
            )
            .unwrap_err()
            .to_string();
            assert!(e.contains(id), "{e}");
        }
        // Common gear keeps working without flags.
        for name in ["rope", "torch", "20 arrows", "potion of healing"] {
            apply(
                &d,
                &mut c,
                &mut ps,
                &book,
                item("add", name, false, None),
                &mut rng,
                &mut out,
            )
            .unwrap();
        }
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_newer_character_schema_is_refused_with_the_file_name() {
        let d = std::env::temp_dir().join(format!("talkdnd-schema-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("Characters")).unwrap();
        fs::create_dir_all(d.join("sheets")).unwrap();
        fs::write(
            d.join("Characters/tess.md"),
            "# Tess\n\n```combat yaml\nid: tess\nname: Tess\nkind: pc\n```\n",
        )
        .unwrap();
        fs::write(
            d.join("sheets/tess.yaml"),
            "version: 99\nid: tess\nname: Tess\nfile: Characters/tess.md\nruleset: \"2024\"\n",
        )
        .unwrap();
        let err = load(&d, "tess", &Book::srd("2024"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("tess.yaml") && err.contains("99"), "{err}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn short_rest_and_death_save_rolls_are_appended_to_rolls_log() {
        let d = std::env::temp_dir().join(format!("talkdnd-rollslog-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for sub in ["Characters", "Sessions", "combat", "sheets"] {
            fs::create_dir_all(d.join(sub)).unwrap();
        }
        fs::write(d.join("save-meta.yaml"), "schema: 10\nruleset: 5e-srd\n").unwrap();
        fs::write(d.join("Sessions/s1.md"), "# log\n").unwrap();
        let mut c = cf("2014");
        c.id = "tess".into();
        c.name = "Tess".into();
        c.file = "Characters/Tess.md".into();
        let mut ps = PartyState::default();
        let mut member = Member {
            name: "Tess".into(),
            hp: 4,
            max_hp: 12,
            hit_die: Some(10),
            con_mod: 2,
            ..Default::default()
        };
        member.resources.insert(
            "hit-dice".into(),
            ResourceState {
                current: 2,
                max: 2,
                recharge: combat_sim::content::schema::Recharge::Long,
                short_rest_regain: None,
            },
        );
        ps.members.insert("tess".into(), member);
        commit(&d, &c, &ps).unwrap();

        let mut rng = combat_sim::dice::seeded_rng(7);
        run_with_seed(
            &d,
            "tess",
            Op::Rest {
                kind: "short".into(),
                hd: 1,
                die: None,
                food_and_water: false,
                consume_supplies: false,
            },
            &mut rng,
            true,
        )
        .unwrap();
        run_with_seed(&d, "tess", Op::Damage { amount: 20 }, &mut rng, true).unwrap();
        run_with_seed(
            &d,
            "tess",
            Op::DeathSave {
                result: "roll".into(),
            },
            &mut rng,
            true,
        )
        .unwrap();

        let rolls = crate::rolls::last(&d, None);
        assert!(
            rolls
                .iter()
                .any(|l| l.contains("短休生命骰") && l.contains("spends a Hit Die:")),
            "{rolls:?}"
        );
        assert!(
            rolls
                .iter()
                .any(|l| l.contains("死亡豁免") && l.contains("d20=")),
            "{rolls:?}"
        );
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn charged_magic_item_spend_fail_closed_recharge_and_break() {
        struct SeqRng(Vec<u32>);
        impl DiceRng for SeqRng {
            fn roll_die(&mut self, _sides: u32) -> u32 {
                if self.0.is_empty() {
                    1
                } else {
                    self.0.remove(0)
                }
            }
        }

        let d = std::env::temp_dir().join(format!("talkdnd-charges-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for sub in ["Characters", "Sessions", "combat", "sheets"] {
            fs::create_dir_all(d.join(sub)).unwrap();
        }
        fs::write(d.join("save-meta.yaml"), "schema: 10\nruleset: 5.5e-srd\n").unwrap();
        fs::write(d.join("Sessions/s1.md"), "# log\n").unwrap();

        let book = Book::srd("2024");
        let mut c = cf("2024");
        let mut ps = PartyState::default();
        ps.members.insert(
            "tess".into(),
            Member {
                name: "Tess".into(),
                hp: 12,
                max_hp: 12,
                ..Default::default()
            },
        );
        let mut out = Vec::new();
        let mut rng = SeqRng(vec![2, 15, 1]);

        apply(
            &d,
            &mut c,
            &mut ps,
            &book,
            Op::Item {
                action: "add".into(),
                name: vec!["Wand of Fireballs".into()],
                qty: None,
                equip: false,
                bonus: None,
                ac_bonus: None,
                ammo: false,
                charges_max: Some(3),
                recharge_dice: Some("1d3".into()),
                break_on_zero: true,
                canon: true,
                original: None,
            },
            &mut rng,
            &mut out,
        )
        .unwrap();

        let wand = c
            .inventory
            .iter()
            .find(|i| i.name == "Wand of Fireballs")
            .unwrap();
        assert_eq!(wand.charges.as_ref().unwrap().current, 3);
        assert_eq!(wand.charges.as_ref().unwrap().max, 3);
        assert!(render(&c, None).contains("充能 3/3"));

        let before = c.inventory.clone();
        let err = apply(
            &d,
            &mut c,
            &mut ps,
            &book,
            Op::Item {
                action: "charge".into(),
                name: vec!["Wand of Fireballs".into()],
                qty: Some(4),
                equip: false,
                bonus: None,
                ac_bonus: None,
                ammo: false,
                charges_max: None,
                recharge_dice: None,
                break_on_zero: false,
                canon: false,
                original: None,
            },
            &mut rng,
            &mut out,
        )
        .unwrap_err();
        assert!(err.to_string().contains("不足"), "{err}");
        assert_eq!(c.inventory, before);

        apply(
            &d,
            &mut c,
            &mut ps,
            &book,
            Op::Item {
                action: "charge".into(),
                name: vec!["Wand of Fireballs".into()],
                qty: Some(2),
                equip: false,
                bonus: None,
                ac_bonus: None,
                ammo: false,
                charges_max: None,
                recharge_dice: None,
                break_on_zero: false,
                canon: false,
                original: None,
            },
            &mut rng,
            &mut out,
        )
        .unwrap();
        assert_eq!(c.inventory[0].charges.as_ref().unwrap().current, 1);

        apply(
            &d,
            &mut c,
            &mut ps,
            &book,
            Op::Item {
                action: "recharge".into(),
                name: vec!["Wand of Fireballs".into()],
                qty: None,
                equip: false,
                bonus: None,
                ac_bonus: None,
                ammo: false,
                charges_max: None,
                recharge_dice: None,
                break_on_zero: false,
                canon: false,
                original: None,
            },
            &mut rng,
            &mut out,
        )
        .unwrap();
        assert_eq!(c.inventory[0].charges.as_ref().unwrap().current, 3);

        apply(
            &d,
            &mut c,
            &mut ps,
            &book,
            Op::Item {
                action: "charge".into(),
                name: vec!["Wand of Fireballs".into()],
                qty: Some(3),
                equip: false,
                bonus: None,
                ac_bonus: None,
                ammo: false,
                charges_max: None,
                recharge_dice: None,
                break_on_zero: false,
                canon: false,
                original: None,
            },
            &mut rng,
            &mut out,
        )
        .unwrap();
        assert_eq!(c.inventory[0].charges.as_ref().unwrap().current, 0);
        assert!(!c.inventory[0].broken);

        apply(
            &d,
            &mut c,
            &mut ps,
            &book,
            Op::Item {
                action: "recharge".into(),
                name: vec!["Wand of Fireballs".into()],
                qty: Some(1),
                equip: false,
                bonus: None,
                ac_bonus: None,
                ammo: false,
                charges_max: None,
                recharge_dice: None,
                break_on_zero: false,
                canon: false,
                original: None,
            },
            &mut rng,
            &mut out,
        )
        .unwrap();
        apply(
            &d,
            &mut c,
            &mut ps,
            &book,
            Op::Item {
                action: "charge".into(),
                name: vec!["Wand of Fireballs".into()],
                qty: Some(1),
                equip: false,
                bonus: None,
                ac_bonus: None,
                ammo: false,
                charges_max: None,
                recharge_dice: None,
                break_on_zero: false,
                canon: false,
                original: None,
            },
            &mut rng,
            &mut out,
        )
        .unwrap();
        assert!(c.inventory[0].broken);
        assert!(render(&c, None).contains("已损坏"));

        assert!(apply(
            &d,
            &mut c,
            &mut ps,
            &book,
            Op::Item {
                action: "recharge".into(),
                name: vec!["Wand of Fireballs".into()],
                qty: Some(1),
                equip: false,
                bonus: None,
                ac_bonus: None,
                ammo: false,
                charges_max: None,
                recharge_dice: None,
                break_on_zero: false,
                canon: false,
                original: None,
            },
            &mut rng,
            &mut out,
        )
        .is_err());

        let _ = fs::remove_dir_all(&d);
    }
}
