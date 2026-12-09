//! Content data model for campaign-driven combat data.
//!
//! Everything here is pure data: no campaign, monster, spell, condition or
//! mastery names are baked into code. Fixed structs reject unknown fields so a
//! typo in a content file is reported instead of silently ignored; free-form
//! maps (`abilities`, `saves`, resources, ability params, ...) stay open.
//!
//! [`Effect`] and [`Predicate`] use hand-written deserializers because
//! `serde_norway` (like `serde_yaml`) refuses plain-map externally tagged
//! enums: the content writes `{damage: {...}}`, not `!Damage {...}`.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::space::{AreaShape, SpatialProfile, TerrainVolume};

// ---------------------------------------------------------------------------
// Shared value types
// ---------------------------------------------------------------------------

/// A side in combat. Open on purpose: campaigns may use `party`, `enemy`,
/// `rampage`, `neutral`, ... and every side is hostile to every other side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Side(pub String);

impl Side {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for Side {
    fn default() -> Self {
        Self::new("enemy")
    }
}

/// Player character or monster. Unknown kinds are tolerated for forward
/// compatibility; the engine treats them like monsters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CreatureKind {
    Pc,
    /// Companion NPC built like a character: makes death saves on the party side.
    Npc,
    #[default]
    Monster,
    #[serde(other)]
    Unknown,
}

/// 5e creature size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Tiny,
    Small,
    #[default]
    Medium,
    Large,
    Huge,
    Gargantuan,
    #[serde(other)]
    Unknown,
}

/// The six ability scores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbilityName {
    Str,
    Dex,
    Con,
    Int,
    Wis,
    Cha,
}

impl AbilityName {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Str => "str",
            Self::Dex => "dex",
            Self::Con => "con",
            Self::Int => "int",
            Self::Wis => "wis",
            Self::Cha => "cha",
        }
    }
}

/// A damage type. Open-ended: `weapon` is a special placeholder replaced by
/// the triggering attack's damage type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DamageType(pub String);

impl DamageType {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// How an attack resolves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttackKind {
    #[default]
    Melee,
    Ranged,
    MeleeOrRanged,
}

/// A 2024 weapon property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttackProperty {
    Finesse,
    Light,
    Thrown,
    Ranged,
    Versatile,
    Heavy,
    #[serde(rename = "two-handed")]
    TwoHanded,
    Reach,
    Loading,
    Ammunition,
    Special,
    #[serde(other)]
    Unknown,
}

/// When an ability can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activation {
    #[default]
    Action,
    Bonus,
    Reaction,
    Passive,
    Free,
    Legendary,
    Lair,
}

/// Whether a limited-use resource resets.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Recharge {
    Turn,
    Round,
    Short,
    #[default]
    Long,
    Never,
    /// `recharge N`
    Single(u32),
    /// `recharge N-M`
    Range {
        min: u32,
        max: u32,
    },
}

impl fmt::Display for Recharge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Turn => f.write_str("turn"),
            Self::Round => f.write_str("round"),
            Self::Short => f.write_str("short"),
            Self::Long => f.write_str("long"),
            Self::Never => f.write_str("never"),
            Self::Single(value) => write!(f, "recharge {value}"),
            Self::Range { min, max } => write!(f, "recharge {min}-{max}"),
        }
    }
}

impl Serialize for Recharge {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Recharge {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct RechargeVisitor;

        impl Visitor<'_> for RechargeVisitor {
            type Value = Recharge;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(
                    "`turn`, `round`, `short`, `long`, `never`, `recharge N` or `recharge N-M`",
                )
            }

            fn visit_str<E>(self, value: &str) -> Result<Recharge, E>
            where
                E: de::Error,
            {
                let text = value.trim().to_ascii_lowercase();
                match text.as_str() {
                    "turn" => return Ok(Recharge::Turn),
                    "round" => return Ok(Recharge::Round),
                    "short" => return Ok(Recharge::Short),
                    "long" => return Ok(Recharge::Long),
                    "never" => return Ok(Recharge::Never),
                    _ => {}
                }
                let Some(rest) = text.strip_prefix("recharge") else {
                    return Err(E::custom(format!(
                        "invalid recharge value `{value}`; expected turn, round, short, long, never, `recharge N` or `recharge N-M`"
                    )));
                };
                let rest = rest.trim();
                if rest.is_empty() {
                    return Err(E::custom(
                        "recharge value is missing a number after `recharge`",
                    ));
                }
                if let Some((min, max)) = rest.split_once('-') {
                    let min = parse_recharge_number::<E>(min.trim())?;
                    let max = parse_recharge_number::<E>(max.trim())?;
                    if min > max {
                        return Err(E::custom(format!(
                            "recharge range `{value}` starts above its maximum"
                        )));
                    }
                    return Ok(Recharge::Range { min, max });
                }
                Ok(Recharge::Single(parse_recharge_number::<E>(rest)?))
            }
        }

        deserializer.deserialize_str(RechargeVisitor)
    }
}

fn parse_recharge_number<E: de::Error>(text: &str) -> Result<u32, E> {
    text.parse::<u32>()
        .map_err(|_| E::custom(format!("invalid recharge number `{text}`")))
}

/// A boolean predicate leaf. YAML writers often leave `{flag:}` empty as a
/// shorthand for true, so `true`, `false` and null (=> true) are all accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Flag(pub bool);

impl Default for Flag {
    fn default() -> Self {
        Self(true)
    }
}

impl Flag {
    pub fn get(self) -> bool {
        self.0
    }
}

impl<'de> Deserialize<'de> for Flag {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct FlagVisitor;

        impl<'de> Visitor<'de> for FlagVisitor {
            type Value = Flag;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a boolean, or null for true")
            }

            fn visit_bool<E>(self, value: bool) -> Result<Flag, E> {
                Ok(Flag(value))
            }

            fn visit_unit<E>(self) -> Result<Flag, E> {
                Ok(Flag(true))
            }

            fn visit_none<E>(self) -> Result<Flag, E> {
                Ok(Flag(true))
            }

            fn visit_some<D>(self, deserializer: D) -> Result<Flag, D::Error>
            where
                D: Deserializer<'de>,
            {
                bool::deserialize(deserializer).map(Flag)
            }
        }

        deserializer.deserialize_option(FlagVisitor)
    }
}

/// A number or a dice/expression string. Expressions are resolved lazily with
/// [`crate::content::expr`] once a context is known.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ExprValue {
    Number(i64),
    Text(String),
}

impl ExprValue {
    pub fn as_text(&self) -> String {
        match self {
            Self::Number(value) => value.to_string(),
            Self::Text(value) => value.clone(),
        }
    }
}

impl From<i64> for ExprValue {
    fn from(value: i64) -> Self {
        Self::Number(value)
    }
}

impl From<&str> for ExprValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_string())
    }
}

impl From<String> for ExprValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

// ---------------------------------------------------------------------------
// Content file / manifest
// ---------------------------------------------------------------------------

/// A general domain entity (item, class, species, background, feat, rule
/// section or table). Combat-specific entities keep their typed structs; this
/// one is for non-combat content that feeds the Agent/search layer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainEntity {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub page: Option<i32>,
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub refs: Vec<String>,
    /// Open structured payload for future rule/engine use.
    #[serde(default)]
    pub data: Option<serde_json::Value>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
}

/// A content document: a container map or (handled by the loader) a single
/// item. Every list is optional so a file may contain only one kind.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContentFile {
    #[serde(default)]
    pub conditions: Option<Vec<ConditionDef>>,
    #[serde(default)]
    pub masteries: Option<Vec<MasteryDef>>,
    #[serde(default)]
    pub abilities: Option<Vec<Ability>>,
    #[serde(default)]
    pub creatures: Option<Vec<Creature>>,
    #[serde(default)]
    pub ai_templates: Option<Vec<AiTemplate>>,
    #[serde(default)]
    pub scenes: Option<Vec<Scene>>,
    #[serde(default)]
    pub encounters: Option<Vec<Encounter>>,
    #[serde(default)]
    pub items: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub classes: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub subclasses: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub species: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub backgrounds: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub feats: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub rule_sections: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub tables: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub rules: Option<Rules>,
}

/// Campaign manifest (`--campaign`). Paths are resolved relative to the
/// manifest file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CampaignManifest {
    pub name: String,
    #[serde(default)]
    pub library: Vec<PathBuf>,
    #[serde(default)]
    pub adventures: Vec<PathBuf>,
    #[serde(default)]
    pub characters: Vec<PathBuf>,
    #[serde(default)]
    pub state_dir: Option<PathBuf>,
    /// Default party creature ids for `new` / `simulate` when `--party` is omitted.
    #[serde(default)]
    pub party: Vec<String>,
    /// Rules edition: `2014` (5e) or `2024` (5.5e). Default `2024`. Selects the
    /// `<lib>/<ruleset>/` layer next to `<lib>/common/` in layered libraries.
    #[serde(default)]
    pub ruleset: Option<String>,
}

/// Core-rule wiring supplied by data. No condition ids are hard-coded in code.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    #[serde(default)]
    pub dying_conditions: Option<Vec<String>>,
    #[serde(default)]
    pub dead_monster_condition: Option<String>,
    #[serde(default)]
    pub basic_actions: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub cover: Option<CoverRules>,
    #[serde(default)]
    pub concentration_condition: Option<String>,
    /// How `init --surprised` works (edition-dependent).
    #[serde(default)]
    pub surprise: Option<SurpriseRule>,
    /// Optional spatial profile override for this ruleset. When absent, the
    /// ruleset default from [`SpatialProfile::for_ruleset`] applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spatial_profile: Option<SpatialProfile>,
    /// Edition-specific parameters for the shared combat actions (grapple,
    /// shove, unarmed strike, two-weapon fighting).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combat_actions: Option<CombatActions>,
    /// Edition-specific exhaustion levels and their effects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exhaustion: Option<ExhaustionRules>,
    /// Optional per-condition engine behaviour (source restrictions, hidden,
    /// source-death cleanup). Kept out of `ConditionDef` so old code and test
    /// literals that build conditions directly keep compiling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition_behaviors: Option<BTreeMap<String, ConditionBehavior>>,
    /// Optional Ready-action shape. Both editions share it today; keeping it in
    /// `rules` means a later edition difference is data, not an engine branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<ReadyRule>,
    /// Spellcasting data rules (v1.6 T2). Only the data shape lives here:
    /// `ritual` is `prepared` (edition rule: prepared + ritual tag) for 2024
    /// or `per-class` (lookup `classes.<id>.ritual` in the class pack) for
    /// 2014. The engine never reads this; `talkdnd` does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spellcasting: Option<SpellcastingRules>,
    /// Data-driven encounter budget & difficulty assessment tables (DEC-C5).
    /// Each edition (`2014` / `2024`) supplies its own tables; never falls back
    /// across editions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encounter_budget: Option<EncounterBudgetRules>,
}

/// Encounter difficulty evaluation semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EncounterBudgetMode {
    /// Lower-bound thresholds (2014 DMG: Trivial / Easy / Medium / Hard / Deadly).
    Thresholds,
    /// Upper-bound XP budgets (2024 DMG: Below Low / Low / Moderate / High / Above High).
    Budgets,
}

/// One named difficulty tier in [`EncounterBudgetRules`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EncounterBudgetTier {
    pub id: String,
    pub label: String,
}

/// One monster-count bracket referencing a step index in [`EncounterMultiplierRules::steps`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EncounterMultiplierBracket {
    pub min_monsters: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_monsters: Option<u32>,
    pub step: usize,
}

/// Monster-count multiplier ladder and party-size shift rules (2014 DMG p.82).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EncounterMultiplierRules {
    /// Ordered multiplier ladder (e.g. `[0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0]`).
    pub steps: Vec<f64>,
    /// Monster-count brackets mapping counts to indices in `steps`.
    pub brackets: Vec<EncounterMultiplierBracket>,
    /// Parties with `<= small_party_max` PCs shift up one step (capped at last step).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub small_party_max: Option<usize>,
    /// Parties with `>= large_party_min` PCs shift down one step (clamped to step 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_party_min: Option<usize>,
}

/// Data-driven encounter budget & difficulty assessment tables (DEC-C5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EncounterBudgetRules {
    /// Optional human/machine edition label (e.g. `"2014"` or `"2024"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<String>,
    /// Thresholds (2014) vs Budgets (2024).
    pub mode: EncounterBudgetMode,
    /// Ordered difficulty tiers from lowest to highest.
    pub tiers: Vec<EncounterBudgetTier>,
    /// Rating label when XP falls below the first tier (e.g. `"Trivial"` or `"Below Low"`).
    pub below_first_label: String,
    /// Rating label when XP exceeds the highest tier (required for `budgets` mode, e.g. `"Above High"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub above_last_label: Option<String>,
    /// Per-character XP thresholds/budgets keyed by PC level (`1`..=`20`) and tier id.
    pub per_character_xp: BTreeMap<u32, BTreeMap<String, u32>>,
    /// Optional monster-count multiplier rules (present in 2014, omitted in 2024).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multipliers: Option<EncounterMultiplierRules>,
    /// Challenge Rating (`"0"`, `"1/8"`, `"1/4"`, `"1/2"`, `"1"`..=`"30"`) to XP lookup.
    pub cr_xp: BTreeMap<String, u32>,
}

/// Spellcasting rules supplied by data. Deliberately minimal (v1.6 T2): the
/// engine does not resolve rituals; this only tells `talkdnd` how ritual
/// eligibility is decided for this edition.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpellcastingRules {
    /// `prepared` (edition rule: prepared + ritual tag, 2024) or
    /// `per-class` (2014: looked up per class in the class pack).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ritual: Option<String>,
}

impl SpellcastingRules {
    fn merge_from(&mut self, other: Self) {
        if other.ritual.is_some() {
            self.ritual = other.ritual;
        }
    }
}

/// Surprise handling. 2024: initiative with disadvantage. 2014: normal
/// initiative, plus a condition that lasts until the end of the creature's first turn.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurpriseRule {
    #[serde(default)]
    pub initiative_disadvantage: Option<bool>,
    #[serde(default)]
    pub condition: Option<String>,
}

impl Rules {
    /// Merges `other` into `self`, field-wise. Maps merge entry by entry;
    /// later values win.
    pub fn merge_from(&mut self, other: Rules) {
        if other.dying_conditions.is_some() {
            self.dying_conditions = other.dying_conditions;
        }
        if other.dead_monster_condition.is_some() {
            self.dead_monster_condition = other.dead_monster_condition;
        }
        if let Some(actions) = other.basic_actions {
            self.basic_actions
                .get_or_insert_with(BTreeMap::new)
                .extend(actions);
        }
        if let Some(cover) = other.cover {
            match &mut self.cover {
                Some(existing) => existing.merge_from(cover),
                slot @ None => *slot = Some(cover),
            }
        }
        if other.concentration_condition.is_some() {
            self.concentration_condition = other.concentration_condition;
        }
        if other.surprise.is_some() {
            self.surprise = other.surprise;
        }
        if other.spatial_profile.is_some() {
            self.spatial_profile = other.spatial_profile;
        }
        if let Some(other) = other.combat_actions {
            match &mut self.combat_actions {
                Some(existing) => existing.merge_from(other),
                slot @ None => *slot = Some(other),
            }
        }
        if let Some(other) = other.exhaustion {
            match &mut self.exhaustion {
                Some(existing) => existing.merge_from(other),
                slot @ None => *slot = Some(other),
            }
        }
        if let Some(behaviors) = other.condition_behaviors {
            self.condition_behaviors
                .get_or_insert_with(BTreeMap::new)
                .extend(behaviors);
        }
        if let Some(ready) = other.ready {
            match &mut self.ready {
                Some(existing) => existing.merge_from(ready),
                slot @ None => *slot = Some(ready),
            }
        }
        if let Some(other) = other.spellcasting {
            match &mut self.spellcasting {
                Some(existing) => existing.merge_from(other),
                slot @ None => *slot = Some(other),
            }
        }
        if other.encounter_budget.is_some() {
            self.encounter_budget = other.encounter_budget;
        }
    }
}

/// Engine behaviour attached to a condition id through `rules`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionBehavior {
    #[serde(default, skip_serializing_if = "is_false")]
    pub cannot_target_source: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub cannot_move_closer_to_source: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub ends_when_source_dies: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

impl ConditionBehavior {
    pub fn is_empty(&self) -> bool {
        !self.cannot_target_source
            && !self.cannot_move_closer_to_source
            && !self.ends_when_source_dies
            && !self.hidden
    }
}

/// Exhaustion parameters. The common layer holds the shape; the edition file
/// supplies either the 2014 thresholds or the 2024 per-level penalties.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExhaustionRules {
    /// Condition id used for the level marker. Defaults to `exhaustion`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_level: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub death_level: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub long_rest_reduction: Option<u32>,
    /// 2014: ability-check disadvantage starts at this level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_disadvantage_from: Option<u32>,
    /// 2014: Speed is halved from this level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_halved_from: Option<u32>,
    /// 2014: attack and save disadvantage starts at this level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attack_save_disadvantage_from: Option<u32>,
    /// 2014: HP maximum is halved from this level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hp_max_halved_from: Option<u32>,
    /// 2014: Speed becomes 0 from this level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_zero_from: Option<u32>,
    /// 2024: flat penalty per level on d20 Tests (stored as a positive count).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub d20_penalty_per_level: Option<i32>,
    /// 2024: Speed penalty per level in feet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_penalty_per_level: Option<i32>,
}

impl ExhaustionRules {
    fn merge_from(&mut self, other: ExhaustionRules) {
        if other.condition.is_some() {
            self.condition = other.condition;
        }
        if other.max_level.is_some() {
            self.max_level = other.max_level;
        }
        if other.death_level.is_some() {
            self.death_level = other.death_level;
        }
        if other.long_rest_reduction.is_some() {
            self.long_rest_reduction = other.long_rest_reduction;
        }
        if other.check_disadvantage_from.is_some() {
            self.check_disadvantage_from = other.check_disadvantage_from;
        }
        if other.speed_halved_from.is_some() {
            self.speed_halved_from = other.speed_halved_from;
        }
        if other.attack_save_disadvantage_from.is_some() {
            self.attack_save_disadvantage_from = other.attack_save_disadvantage_from;
        }
        if other.hp_max_halved_from.is_some() {
            self.hp_max_halved_from = other.hp_max_halved_from;
        }
        if other.speed_zero_from.is_some() {
            self.speed_zero_from = other.speed_zero_from;
        }
        if other.d20_penalty_per_level.is_some() {
            self.d20_penalty_per_level = other.d20_penalty_per_level;
        }
        if other.speed_penalty_per_level.is_some() {
            self.speed_penalty_per_level = other.speed_penalty_per_level;
        }
    }

    pub fn condition_id(&self) -> &str {
        self.condition.as_deref().unwrap_or("exhaustion")
    }

    pub fn max_level(&self) -> u32 {
        self.max_level.unwrap_or(6)
    }

    pub fn death_level(&self) -> u32 {
        self.death_level.unwrap_or(6)
    }

    pub fn long_rest_reduction(&self) -> u32 {
        self.long_rest_reduction.unwrap_or(1)
    }
}

/// Ready-action shape. The engine supports exactly one prepared response per
/// combatant and expiry at the holder's next turn start; the data seam keeps
/// both values out of edition branches.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadyRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_responses: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<ReadyExpiry>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadyExpiry {
    #[default]
    StartOfNextTurn,
}

impl ReadyRule {
    pub fn max_responses(&self) -> u32 {
        self.max_responses.unwrap_or(1)
    }

    pub fn expires_at_start_of_next_turn(&self) -> bool {
        matches!(
            self.expires.unwrap_or_default(),
            ReadyExpiry::StartOfNextTurn
        )
    }

    fn merge_from(&mut self, other: ReadyRule) {
        if other.max_responses.is_some() {
            self.max_responses = other.max_responses;
        }
        if other.expires.is_some() {
            self.expires = other.expires;
        }
    }
}

/// Cover bonuses for the two cover levels that modify AC/Dex saves.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoverRules {
    #[serde(default)]
    pub half: Option<i32>,
    #[serde(default)]
    pub three_quarters: Option<i32>,
}

impl CoverRules {
    fn merge_from(&mut self, other: CoverRules) {
        if other.half.is_some() {
            self.half = other.half;
        }
        if other.three_quarters.is_some() {
            self.three_quarters = other.three_quarters;
        }
    }
}

// ---------------------------------------------------------------------------
// Core combat actions
// ---------------------------------------------------------------------------

/// Parameters for the actions every creature can attempt. The common layer
/// supplies the shared shape; each edition overrides the resolution rules.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CombatActions {
    #[serde(default)]
    pub unarmed_strike: Option<UnarmedStrikeRule>,
    #[serde(default)]
    pub grapple: Option<GrappleRule>,
    #[serde(default)]
    pub shove: Option<ShoveRule>,
    #[serde(default)]
    pub two_weapon_fighting: Option<TwoWeaponRule>,
}

impl CombatActions {
    fn merge_from(&mut self, other: CombatActions) {
        merge_rule(&mut self.unarmed_strike, other.unarmed_strike);
        merge_rule(&mut self.grapple, other.grapple);
        merge_rule(&mut self.shove, other.shove);
        merge_rule(&mut self.two_weapon_fighting, other.two_weapon_fighting);
    }
}

fn merge_rule<T: MergeRule>(slot: &mut Option<T>, other: Option<T>) {
    if let Some(other) = other {
        match slot {
            Some(existing) => existing.merge_from(other),
            empty @ None => *empty = Some(other),
        }
    }
}

trait MergeRule {
    fn merge_from(&mut self, other: Self);
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnarmedStrikeRule {
    #[serde(default)]
    pub ability: Option<AbilityName>,
    /// Unarmed strikes use the creature's proficiency bonus unless this is
    /// explicitly false.
    #[serde(default)]
    pub proficient: Option<bool>,
    #[serde(default)]
    pub damage: Option<ExprValue>,
    #[serde(rename = "type", default)]
    pub damage_type: Option<DamageType>,
    #[serde(default)]
    pub reach: Option<i32>,
}

impl MergeRule for UnarmedStrikeRule {
    fn merge_from(&mut self, other: Self) {
        if other.ability.is_some() {
            self.ability = other.ability;
        }
        if other.proficient.is_some() {
            self.proficient = other.proficient;
        }
        if other.damage.is_some() {
            self.damage = other.damage;
        }
        if other.damage_type.is_some() {
            self.damage_type = other.damage_type;
        }
        if other.reach.is_some() {
            self.reach = other.reach;
        }
    }
}

/// How a grapple or shove is opposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionResolution {
    /// 2014: a contested Strength (Athletics) check.
    #[default]
    Contest,
    /// 2024: a Strength or Dexterity saving throw against the unarmed DC.
    Save,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrappleRule {
    #[serde(default)]
    pub resolution: Option<ActionResolution>,
    #[serde(default)]
    pub attacker_skill: Option<String>,
    #[serde(default)]
    pub defender_skills: Option<Vec<String>>,
    #[serde(default)]
    pub save_abilities: Option<Vec<AbilityName>>,
    #[serde(default)]
    pub dc: Option<ExprValue>,
    #[serde(default)]
    pub max_size_difference: Option<i32>,
    #[serde(default)]
    pub condition: Option<String>,
}

impl MergeRule for GrappleRule {
    fn merge_from(&mut self, other: Self) {
        if other.resolution.is_some() {
            self.resolution = other.resolution;
        }
        if other.attacker_skill.is_some() {
            self.attacker_skill = other.attacker_skill;
        }
        if other.defender_skills.is_some() {
            self.defender_skills = other.defender_skills;
        }
        if other.save_abilities.is_some() {
            self.save_abilities = other.save_abilities;
        }
        if other.dc.is_some() {
            self.dc = other.dc;
        }
        if other.max_size_difference.is_some() {
            self.max_size_difference = other.max_size_difference;
        }
        if other.condition.is_some() {
            self.condition = other.condition;
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShoveRule {
    #[serde(default)]
    pub resolution: Option<ActionResolution>,
    #[serde(default)]
    pub attacker_skill: Option<String>,
    #[serde(default)]
    pub defender_skills: Option<Vec<String>>,
    #[serde(default)]
    pub save_abilities: Option<Vec<AbilityName>>,
    #[serde(default)]
    pub dc: Option<ExprValue>,
    #[serde(default)]
    pub max_size_difference: Option<i32>,
    #[serde(default)]
    pub distance: Option<i32>,
    #[serde(default)]
    pub prone_condition: Option<String>,
}

impl MergeRule for ShoveRule {
    fn merge_from(&mut self, other: Self) {
        if other.resolution.is_some() {
            self.resolution = other.resolution;
        }
        if other.attacker_skill.is_some() {
            self.attacker_skill = other.attacker_skill;
        }
        if other.defender_skills.is_some() {
            self.defender_skills = other.defender_skills;
        }
        if other.save_abilities.is_some() {
            self.save_abilities = other.save_abilities;
        }
        if other.dc.is_some() {
            self.dc = other.dc;
        }
        if other.max_size_difference.is_some() {
            self.max_size_difference = other.max_size_difference;
        }
        if other.distance.is_some() {
            self.distance = other.distance;
        }
        if other.prone_condition.is_some() {
            self.prone_condition = other.prone_condition;
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TwoWeaponRule {
    /// Only Light melee weapons qualify for the off-hand attack.
    #[serde(default)]
    pub require_light: Option<bool>,
    /// 2014 and 2024 both omit a positive ability modifier from off-hand
    /// damage. Set true only for an explicit feature such as a Fighting Style.
    #[serde(default)]
    pub add_positive_ability_modifier: Option<bool>,
}

impl MergeRule for TwoWeaponRule {
    fn merge_from(&mut self, other: Self) {
        if other.require_light.is_some() {
            self.require_light = other.require_light;
        }
        if other.add_positive_ability_modifier.is_some() {
            self.add_positive_ability_modifier = other.add_positive_ability_modifier;
        }
    }
}

// ---------------------------------------------------------------------------
// Creature
// ---------------------------------------------------------------------------

/// A creature. Fields are optional where `base:` inheritance can fill them in;
/// use the accessor defaults (`ac()`, `max_hp()`, `speed()`, ...) after
/// [`crate::content::ContentRegistry::resolve_creature`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Creature {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default)]
    pub kind: Option<CreatureKind>,
    #[serde(default)]
    pub side: Option<Side>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub size: Option<Size>,
    #[serde(default)]
    pub creature_type: Option<String>,
    #[serde(default)]
    pub level: Option<i32>,
    /// Challenge Rating metadata (`"0"`, `"1/8"`, `"1/4"`, `"1/2"`, or `"1"`..=`"30"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cr: Option<String>,
    /// Experience Points metadata (used by encounter budget tools).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xp: Option<u32>,
    #[serde(default)]
    pub ac: Option<i32>,
    /// Maximum hit points.
    #[serde(default)]
    pub hp: Option<i32>,
    #[serde(default)]
    pub hp_current: Option<i32>,
    #[serde(default)]
    pub speed: Option<Speed>,
    #[serde(default)]
    pub init_bonus: Option<i32>,
    #[serde(default)]
    pub prof: Option<i32>,
    #[serde(default)]
    pub abilities: Option<BTreeMap<String, i32>>,
    #[serde(default)]
    pub saves: Option<BTreeMap<String, i32>>,
    #[serde(default)]
    pub skills: Option<BTreeMap<String, i32>>,
    #[serde(default)]
    pub spellcasting: Option<Spellcasting>,
    #[serde(default)]
    pub resistances: Option<Vec<String>>,
    #[serde(default)]
    pub immunities: Option<Vec<String>>,
    #[serde(default)]
    pub vulnerabilities: Option<Vec<String>>,
    #[serde(default)]
    pub condition_immunities: Option<Vec<String>>,
    #[serde(default)]
    pub senses: Option<String>,
    #[serde(default)]
    pub resources: Option<BTreeMap<String, ResourceDef>>,
    /// Legendary Resistance specification (optional; data-driven across editions).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legendary_resistance: Option<LegendaryResistanceSpec>,
    /// Legendary Actions pool specification (optional; data-driven across editions).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legendary_actions: Option<LegendaryActionsSpec>,
    #[serde(default)]
    pub attacks: Option<Vec<Attack>>,
    #[serde(default)]
    pub actions: Option<Vec<AbilityEntry>>,
    #[serde(default)]
    pub features: Option<Vec<AbilityEntry>>,
    #[serde(default)]
    pub multiattack: Option<Vec<String>>,
    /// Additional attacks granted when taking the Attack action (Extra Attack).
    /// Zero/absent keeps the legacy one-attack behavior.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_attacks: Option<u32>,
    /// Initial condition ids.
    #[serde(default)]
    pub conditions: Option<Vec<String>>,
    #[serde(default)]
    pub dormant: Option<bool>,
    #[serde(default)]
    pub ai: Option<AiAssignment>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    /// Optional so a base child that omits `todo` inherits the parent's list.
    #[serde(default)]
    pub todo: Option<Vec<String>>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Player-facing description used until the party identifies the creature
    /// (`talkdnd identify --appearance` can override it in the save).
    #[serde(default)]
    pub appearance: Option<String>,
}

impl Creature {
    pub(crate) fn merge_from(&mut self, child: Creature) {
        macro_rules! replace {
            ($field:ident) => {
                if child.$field.is_some() {
                    self.$field = child.$field;
                }
            };
        }
        replace!(name);
        replace!(kind);
        replace!(side);
        replace!(tags);
        replace!(size);
        replace!(creature_type);
        replace!(level);
        replace!(cr);
        replace!(xp);
        replace!(ac);
        replace!(hp);
        replace!(hp_current);
        replace!(speed);
        replace!(init_bonus);
        replace!(prof);
        merge_map(&mut self.abilities, child.abilities);
        merge_map(&mut self.saves, child.saves);
        merge_map(&mut self.skills, child.skills);
        replace!(spellcasting);
        replace!(resistances);
        replace!(immunities);
        replace!(vulnerabilities);
        replace!(condition_immunities);
        replace!(senses);
        merge_map(&mut self.resources, child.resources);
        replace!(legendary_resistance);
        replace!(legendary_actions);
        replace!(attacks);
        replace!(actions);
        replace!(features);
        replace!(multiattack);
        replace!(extra_attacks);
        replace!(conditions);
        replace!(dormant);
        replace!(ai);
        replace!(manual);
        replace!(notes);
        replace!(todo);
        replace!(source);
        replace!(description);
        replace!(appearance);
        self.id = child.id;
        self.base = child.base;
    }

    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }

    pub fn kind(&self) -> CreatureKind {
        self.kind.unwrap_or_default()
    }

    pub fn side(&self) -> Side {
        self.side.clone().unwrap_or_default()
    }

    pub fn size(&self) -> Size {
        self.size.unwrap_or_default()
    }

    pub fn ac(&self) -> i32 {
        self.ac.unwrap_or(10)
    }

    pub fn max_hp(&self) -> i32 {
        self.hp.unwrap_or(1)
    }

    pub fn current_hp(&self) -> i32 {
        self.hp_current.unwrap_or_else(|| self.max_hp())
    }

    pub fn speed(&self) -> Speed {
        self.speed.clone().unwrap_or_default()
    }

    pub fn init_bonus(&self) -> i32 {
        self.init_bonus.unwrap_or(0)
    }

    pub fn proficiency_bonus(&self) -> i32 {
        self.prof.unwrap_or(2)
    }

    pub fn level(&self) -> i32 {
        self.level.unwrap_or(1)
    }

    /// Returns whether `cr` is a valid D&D 5e Challenge Rating string:
    /// `"0"`, `"1/8"`, `"1/4"`, `"1/2"`, or an integer `"1"`..=`"30"`.
    pub fn is_valid_cr(cr: &str) -> bool {
        if matches!(cr, "0" | "1/8" | "1/4" | "1/2") {
            return true;
        }
        if cr.starts_with('0') || !cr.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        cr.parse::<u32>().is_ok_and(|n| (1..=30).contains(&n))
    }

    /// Ability modifier for a score; defaults to 10 (modifier 0) when absent.
    pub fn ability_modifier(&self, ability: AbilityName) -> i32 {
        let score = self
            .abilities
            .as_ref()
            .and_then(|abilities| abilities.get(ability.as_str()))
            .copied()
            .unwrap_or(10);
        (score - 10).div_euclid(2)
    }
}

/// Merges a free-form child map over a base map (child entries win).
fn merge_map<V>(base: &mut Option<BTreeMap<String, V>>, child: Option<BTreeMap<String, V>>) {
    if let Some(child) = child {
        base.get_or_insert_with(BTreeMap::new).extend(child);
    }
}

/// Walking, climbing, flying and swimming speeds in feet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Speed {
    #[serde(default = "default_walk_speed")]
    pub walk: i32,
    #[serde(default)]
    pub climb: i32,
    #[serde(default)]
    pub fly: i32,
    #[serde(default)]
    pub swim: i32,
    /// Whether this creature can hover (keeps altitude without spending speed).
    #[serde(default, skip_serializing_if = "is_false")]
    pub hover: bool,
    /// Burrow speed in feet; 0 means no burrow speed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub burrow: i32,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

/// Trigger policy for Legendary Resistance on a failed saving throw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegendaryResistancePolicy {
    /// Automatically spend Legendary Resistance when failing a save unless
    /// suppressed with `--no-legendary-resist`.
    #[default]
    AutoOnFail,
    /// Only spend Legendary Resistance when explicitly requested via
    /// `--use-legendary-resist`.
    Manual,
}

impl LegendaryResistancePolicy {
    fn is_default(&self) -> bool {
        matches!(self, Self::AutoOnFail)
    }
}

/// Legendary Resistance specification on a [`Creature`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegendaryResistanceSpec {
    /// Base daily uses (for example, `3`).
    pub max: u32,
    /// Additional uses while fighting in the creature's lair (for example,
    /// `1` in 2024; defaults to `0`).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub lair_bonus: u32,
    /// Trigger policy: automatic on failure or explicit manual use.
    #[serde(default, skip_serializing_if = "LegendaryResistancePolicy::is_default")]
    pub auto_use: LegendaryResistancePolicy,
}

/// Legendary Actions pool specification on a [`Creature`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegendaryActionsSpec {
    /// Base legendary action points/uses per round (for example, `3`).
    pub max: u32,
    /// Additional points/uses while fighting in the creature's lair (for
    /// example, `1` in 2024; defaults to `0`).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub lair_bonus: u32,
}

fn default_lair_initiative() -> i32 {
    20
}

fn is_default_lair_initiative(value: &i32) -> bool {
    *value == default_lair_initiative()
}

fn is_true(value: &bool) -> bool {
    *value
}

/// Lair Actions specification on a [`Scene`] or [`Encounter`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LairActionsSpec {
    /// Initiative count on which the lair acts (losing ties; defaults to `20`).
    #[serde(
        default = "default_lair_initiative",
        skip_serializing_if = "is_default_lair_initiative"
    )]
    pub initiative_count: i32,
    /// Optional owning Boss instance name or creature id; if set and the owner
    /// is dead or incapacitated, the lair action does not trigger.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// Disallow selecting the same lair action two rounds in a row (defaults to `true`).
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub no_consecutive_repeat: bool,
    /// Lair action abilities (references or inline abilities).
    #[serde(default)]
    pub actions: Vec<AbilityEntry>,
}

fn default_walk_speed() -> i32 {
    30
}

impl Default for Speed {
    fn default() -> Self {
        Self {
            walk: default_walk_speed(),
            climb: 0,
            fly: 0,
            swim: 0,
            hover: false,
            burrow: 0,
        }
    }
}

/// Spellcasting numbers for `{spell_*}` expressions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spellcasting {
    pub ability: AbilityName,
    #[serde(default)]
    pub attack: Option<i32>,
    #[serde(default)]
    pub dc: Option<i32>,
}

/// A named resource pool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceDef {
    pub max: i32,
    pub recharge: Recharge,
    #[serde(default)]
    pub short_rest_regain: Option<i32>,
    #[serde(default)]
    pub notes: Option<String>,
    /// Die size for a `hit-dice` pool (d6..d12); spent on short rests.
    #[serde(default)]
    pub die: Option<u32>,
}

/// A weapon or natural attack on a creature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attack {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    pub kind: AttackKind,
    #[serde(default)]
    pub ability: Option<AbilityName>,
    #[serde(default)]
    pub to_hit: Option<ExprValue>,
    #[serde(default)]
    pub damage: Vec<DamagePart>,
    #[serde(default)]
    pub reach: Option<i32>,
    /// Normal and long range in feet.
    #[serde(default)]
    pub range: Option<[i32; 2]>,
    #[serde(default)]
    pub properties: Vec<AttackProperty>,
    #[serde(default)]
    pub mastery: Option<String>,
    /// Reroll damage dice showing this value or lower once, keeping the new
    /// roll (Great Weapon Fighting: 2).
    #[serde(default)]
    pub reroll_damage_below: Option<u32>,
    /// Treat damage dice below this value as this value (2024 Great Weapon
    /// Fighting: 3).
    #[serde(default)]
    pub damage_die_min: Option<u32>,
    #[serde(default)]
    pub on_hit: Vec<Effect>,
    #[serde(default)]
    pub cost: Option<AbilityCost>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

impl Attack {
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }
}

/// One damage component.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DamagePart {
    pub dice: ExprValue,
    #[serde(rename = "type")]
    pub damage_type: DamageType,
}

/// Ranges and targets for an ability.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetSpec {
    #[serde(rename = "type")]
    pub target_type: TargetType,
    #[serde(default)]
    pub side: Option<TargetSide>,
    #[serde(default)]
    pub count: Option<u32>,
    /// Each listed creature receives one repeat of the single damage effect.
    /// A lone target receives all repeats.
    #[serde(default, skip_serializing_if = "is_false")]
    pub split_repeated_damage: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetType {
    Creature,
    #[default]
    #[serde(rename = "self")]
    SelfTarget,
    Zone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetSide {
    Enemy,
    Ally,
    Any,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaSpec {
    pub radius: i32,
    /// Optional shape. `None` keeps the legacy radius/sphere meaning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<AreaShape>,
    /// Optional line/width dimension in feet for shapes that need one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_ft: Option<i32>,
}

/// A limited-use cost such as one spell slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbilityCost {
    pub resource: String,
    #[serde(default = "default_amount")]
    pub amount: u32,
}

fn default_amount() -> u32 {
    1
}

// ---------------------------------------------------------------------------
// Spell metadata
// ---------------------------------------------------------------------------

/// The eight schools of magic. Data-only: a spell's school never changes how
/// it resolves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpellSchool {
    Abjuration,
    Conjuration,
    Divination,
    Enchantment,
    Evocation,
    Illusion,
    Necromancy,
    Transmutation,
}

impl SpellSchool {
    /// The legacy tag this school is written as, used by `content check` to
    /// compare the metadata against the old school tag.
    pub fn as_tag(self) -> &'static str {
        match self {
            Self::Abjuration => "abjuration",
            Self::Conjuration => "conjuration",
            Self::Divination => "divination",
            Self::Enchantment => "enchantment",
            Self::Evocation => "evocation",
            Self::Illusion => "illusion",
            Self::Necromancy => "necromancy",
            Self::Transmutation => "transmutation",
        }
    }
}

/// How long casting takes, separate from [`Activation`] (the engine's action
/// economy). Minute/hour casts stay `activation: action` as a catalogue value;
/// they are not combat actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CastingUnit {
    #[default]
    Action,
    BonusAction,
    Reaction,
    Minute,
    Hour,
    Special,
}

/// Structured casting time: an amount plus a unit, such as `1 bonus action`
/// or `10 minutes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CastingTime {
    /// Numeric part of the casting time; `None` for unit `special`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<u32>,
    #[serde(default)]
    pub unit: CastingUnit,
}

/// A material component: what it is, its price gate and whether casting
/// consumes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialComponent {
    #[serde(default)]
    pub text: String,
    /// Price gate in gp, if the material has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_gp: Option<u32>,
    /// Whether casting consumes the material.
    #[serde(default)]
    pub consumed: bool,
}

/// Verbal / somatic / material components of a spell.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpellComponents {
    #[serde(default)]
    pub verbal: bool,
    #[serde(default)]
    pub somatic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialComponent>,
}

/// Higher-level casting: display text plus a slot-level to dice table for the
/// main damage/heal roll. Keys are slot levels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpcastSpec {
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dice_by_level: BTreeMap<u8, String>,
    /// True when higher-slot casting changes non-dice behavior (such as
    /// `dispel_magic` auto-dispel threshold) without altering damage or heal dice.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dice_unchanged: bool,
}

/// Cantrip growth: display text plus a character-level to dice table for the
/// main damage roll. Keys are character levels (5/11/17 in the SRD).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CantripScaling {
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dice_by_character_level: BTreeMap<u8, String>,
}

/// Structured spell metadata attached to an [`Ability`] that is a spell.
/// Purely descriptive: nothing here changes how the ability resolves, and
/// abilities without this block behave exactly as before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpellMeta {
    /// 0 = cantrip, 1-9 = slot level.
    #[serde(default)]
    pub level: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub school: Option<SpellSchool>,
    #[serde(default)]
    pub casting_time: CastingTime,
    #[serde(default)]
    pub components: SpellComponents,
    #[serde(default)]
    pub ritual: bool,
    /// Display text for the range (`Touch`, `Self (60-foot cone)`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range_text: Option<String>,
    /// Display text for the duration (`Instantaneous`, `Up to 1 minute`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upcast: Option<UpcastSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cantrip_scaling: Option<CantripScaling>,
    /// Class ids that list this spell; empty = not catalogued per class.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<String>,
}

// ---------------------------------------------------------------------------
// Ability
// ---------------------------------------------------------------------------

/// Persistent zone tags (`docs/SPELLCASTING.md` §11.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneTag {
    DifficultTerrain,
    SpeedHalved,
    LightlyObscured,
    HeavilyObscured,
    Opaque,
    /// Impassable barrier that blocks creature movement through its cells
    /// (e.g. Wall of Force, Wall of Stone, Antilife Shell).
    BlocksMovement,
}

/// Selected side for a wall-shaped persistent zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneSide {
    Near,
    Far,
}

/// Movement-distance trigger on a persistent zone (e.g. per 5 ft).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneMoveDamage {
    pub per_feet: i32,
    #[serde(default)]
    pub effects: Vec<Effect>,
}

/// Cost and range limit for moving an existing persistent zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneMove {
    pub activation: Activation,
    pub max_ft: i32,
}

/// Event trigger lists for a persistent zone (`docs/SPELLCASTING.md` §11.2).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneTriggers {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_appear: Vec<Effect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_enter: Vec<Effect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_leave: Vec<Effect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_move: Option<ZoneMoveDamage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_turn_start: Vec<Effect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_turn_end: Vec<Effect>,
    /// Settled at end of turn when the creature is inside the wall or within
    /// `within_ft` of its selected side (DEC-B2-25).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_turn_end_side: Option<ZoneSideTrigger>,
}

/// End-of-turn damage on a wall's selected side (`docs/SPELLCASTING.md`
/// §11.2, DEC-B2-25).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneSideTrigger {
    /// Band width in feet on the selected side; `content check` requires a
    /// positive multiple of 5.
    pub within_ft: i32,
    #[serde(default)]
    pub effects: Vec<Effect>,
}

/// Data-driven escape check for a persistent zone (`docs/SPELLCASTING.md`
/// §11.3, DEC-B2-16). Exactly one of `skill` / `ability` is required by
/// `content check`; `alt_ability` allows choosing the higher of two ability
/// checks (e.g. 2014 Black Tentacles STR or DEX, DEC-B3-6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneEscape {
    /// Condition the escaping creature must already carry.
    pub condition: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ability: Option<AbilityName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt_ability: Option<AbilityName>,
    #[serde(default)]
    pub activation: Activation,
}

/// Persistent zone specification attached to an [`Ability`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneSpec {
    pub area: AreaSpec,
    #[serde(default)]
    pub ring: bool,
    /// Diameter of the ring wall when `--ring` / `ring: true` is used
    /// (`docs/SPELLCASTING.md` §11.3, DEC-B2-24). Only valid on `line` zones;
    /// absent keeps the historical `length_ft` diameter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ring_diameter_ft: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_ft: Option<i32>,
    #[serde(default)]
    pub follow_caster: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<ZoneTag>,
    #[serde(default)]
    pub triggers: ZoneTriggers,
    #[serde(rename = "move", default, skip_serializing_if = "Option::is_none")]
    pub movement: Option<ZoneMove>,
    /// Automatic drift away from the caster at the start of each of the
    /// caster's subsequent turns, in feet (e.g. Cloudkill 10 ft, DEC-B3-9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_move_away_ft: Option<i32>,
    /// When true, only creatures on a different side from the caster are
    /// affected by this zone (e.g. Guardian of Faith, DEC-B3-13).
    #[serde(default, skip_serializing_if = "is_false")]
    pub hostile_only: bool,
    /// Maximum cumulative damage the zone can deal before vanishing
    /// (e.g. Guardian of Faith 60).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage_pool: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<ZoneSide>,
    /// Whether moving the zone origin onto a creature counts as that creature
    /// entering the zone (DEC-B2-22). Defaults to `false`: sweeping the origin
    /// over a creature then only settles `on_leave` for creatures left behind.
    #[serde(default, skip_serializing_if = "is_false")]
    pub enter_on_moved_into: bool,
    /// How a creature inside the zone escapes `condition` (DEC-B2-16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escape: Option<ZoneEscape>,
}

/// A spell, feature, item action or trap effect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ability {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub activation: Activation,
    #[serde(default)]
    pub cost: Option<AbilityCost>,
    #[serde(default)]
    pub slot_level: Option<i32>,
    #[serde(default)]
    pub range: Option<i32>,
    #[serde(default)]
    pub target: Option<TargetSpec>,
    #[serde(default)]
    pub area: Option<AreaSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<ZoneSpec>,
    #[serde(default)]
    pub concentration: bool,
    #[serde(default)]
    pub duration: Option<Duration>,
    #[serde(default)]
    pub effects: Vec<Effect>,
    #[serde(default)]
    pub triggers: Vec<Trigger>,
    /// Extra attacks granted by a passive feature while taking the Attack
    /// action. The engine takes the highest value, never a sum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_attacks: Option<u32>,
    #[serde(default)]
    pub modifiers: Vec<Modifier>,
    #[serde(default)]
    pub ai: Option<AbilityAi>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Structured spell metadata. `None` for non-spells and for content that
    /// predates the field; presence never changes how the ability resolves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spell: Option<SpellMeta>,
    /// Optional, read-only catalog metadata for a spell whose resolution stays
    /// manual. Like `spell` it is purely descriptive, but unlike `spell` the
    /// engine never reads this field: it neither plans a cast nor spends a
    /// slot from it. `content check` validates it with the same rules as
    /// `spell`; when both blocks are present they must be equal. New readers
    /// accept packs without this field, and old binaries fail closed on a pack
    /// that carries it because the schema denies unknown fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spell_catalog: Option<SpellMeta>,
}

impl Ability {
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }

    pub(crate) fn split_damage(&self) -> Result<Option<&DamageEffect>, String> {
        let Some(target) = &self.target else {
            return Ok(None);
        };
        if !target.split_repeated_damage {
            return Ok(None);
        }
        if let [Effect::Damage(damage)] = self.effects.as_slice() {
            if target.target_type == TargetType::Creature
                && damage.repeat > 1
                && target.count == Some(damage.repeat)
            {
                return Ok(Some(damage));
            }
        }
        Err(format!(
            "ability `{}` split_repeated_damage requires a creature target count equal to the repeat count of its only damage effect, with at least two repeats",
            self.id
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbilityAi {
    pub role: AiRole,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiRole {
    Damage,
    Heal,
    SelfHeal,
    Buff,
    Control,
    Defense,
    #[default]
    None,
}

/// A reference to a shared ability or a complete inline ability.
#[derive(Debug, Clone, PartialEq)]
pub enum AbilityEntry {
    Ref(AbilityRef),
    Inline(Box<Ability>),
}

/// `{ref: id, params, cost, name}` — references are resolved from the registry
/// with optional per-creature overrides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbilityRef {
    #[serde(rename = "ref")]
    pub reference: String,
    #[serde(default)]
    pub params: BTreeMap<String, ExprValue>,
    #[serde(default)]
    pub cost: Option<AbilityCost>,
    #[serde(default)]
    pub name: Option<String>,
}

impl AbilityEntry {
    pub fn id(&self) -> &str {
        match self {
            Self::Ref(reference) => &reference.reference,
            Self::Inline(ability) => &ability.id,
        }
    }

    pub fn cost(&self) -> Option<&AbilityCost> {
        match self {
            Self::Ref(reference) => reference.cost.as_ref(),
            Self::Inline(ability) => ability.cost.as_ref(),
        }
    }
}

impl Serialize for AbilityEntry {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::Ref(reference) => reference.serialize(serializer),
            Self::Inline(ability) => ability.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for AbilityEntry {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        let object = value.as_object().ok_or_else(|| {
            de::Error::custom("ability entry must be a map with `ref` or an inline ability")
        })?;
        if object.contains_key("ref") {
            serde_json::from_value::<AbilityRef>(value)
                .map(AbilityEntry::Ref)
                .map_err(de::Error::custom)
        } else if object.contains_key("id") {
            serde_json::from_value::<Ability>(value)
                .map(Box::new)
                .map(AbilityEntry::Inline)
                .map_err(de::Error::custom)
        } else {
            Err(de::Error::custom(
                "ability entry must contain `ref` or an inline ability with `id`",
            ))
        }
    }
}

// ---------------------------------------------------------------------------
// Duration, effects and triggers
// ---------------------------------------------------------------------------

/// How long an applied effect lasts. Exactly one of `rounds`, `until`,
/// `minutes` or `permanent` must be supplied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Duration {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rounds: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<DurationUntil>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permanent: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ends_on: Vec<EndsOn>,
}

impl Duration {
    fn kind_count(&self) -> usize {
        usize::from(self.rounds.is_some())
            + usize::from(self.until.is_some())
            + usize::from(self.minutes.is_some())
            + usize::from(self.permanent.is_some())
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.kind_count() != 1 {
            return Err(
                "duration must specify exactly one of `rounds`, `until`, `minutes` or `permanent`"
                    .to_string(),
            );
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DurationRaw {
    #[serde(default)]
    rounds: Option<u32>,
    #[serde(default)]
    until: Option<DurationUntil>,
    #[serde(default)]
    minutes: Option<u32>,
    #[serde(default)]
    permanent: Option<bool>,
    #[serde(default)]
    ends_on: Vec<EndsOn>,
}

impl<'de> Deserialize<'de> for Duration {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = DurationRaw::deserialize(deserializer)?;
        let duration = Self {
            rounds: raw.rounds,
            until: raw.until,
            minutes: raw.minutes,
            permanent: raw.permanent,
            ends_on: raw.ends_on,
        };
        duration.validate().map_err(de::Error::custom)?;
        Ok(duration)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DurationUntil {
    EndOfSourceNextTurn,
    StartOfSourceNextTurn,
    EndOfTargetNextTurn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndsOn {
    DamageTaken,
    OwnAttack,
    OwnSpell,
    DealsDamage,
}

/// One primitive effect. Exactly one map key selects the effect.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Attack(AttackEffect),
    Save(SaveEffect),
    Damage(DamageEffect),
    Heal(HealEffect),
    ApplyCondition(ApplyConditionEffect),
    RemoveCondition(RemoveConditionEffect),
    ForcedMove(ForcedMoveEffect),
    Use(String),
    Activate(ActivateEffect),
    Check(CheckEffect),
    BasicAction(BasicAction),
    Choice(Vec<Vec<Effect>>),
    Note(String),
    ToggleTrigger(ToggleTriggerEffect),
    InterruptSpell(InterruptSpellEffect),
    DispelMagic(DispelMagicEffect),
    AdjustExhaustion(AdjustExhaustionEffect),
}

const EFFECT_KEYS: &[&str] = &[
    "attack",
    "save",
    "damage",
    "heal",
    "apply_condition",
    "remove_condition",
    "forced_move",
    "use",
    "activate",
    "check",
    "basic_action",
    "choice",
    "note",
    "toggle_trigger",
    "interrupt_spell",
    "dispel_magic",
    "adjust_exhaustion",
];

impl<'de> Deserialize<'de> for Effect {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct EffectVisitor;

        impl<'de> Visitor<'de> for EffectVisitor {
            type Value = Effect;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a map with exactly one effect key")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Effect, A::Error>
            where
                A: MapAccess<'de>,
            {
                let key: String = match map.next_key()? {
                    Some(key) => key,
                    None => {
                        return Err(de::Error::custom(
                            "effect map is empty; expected a single effect key",
                        ))
                    }
                };
                let effect = match key.as_str() {
                    "attack" => Effect::Attack(map.next_value()?),
                    "save" => Effect::Save(map.next_value()?),
                    "damage" => Effect::Damage(map.next_value()?),
                    "heal" => Effect::Heal(map.next_value()?),
                    "apply_condition" => Effect::ApplyCondition(map.next_value()?),
                    "remove_condition" => Effect::RemoveCondition(map.next_value()?),
                    "forced_move" => Effect::ForcedMove(map.next_value()?),
                    "use" => Effect::Use(map.next_value()?),
                    "activate" => Effect::Activate(map.next_value()?),
                    "check" => Effect::Check(map.next_value()?),
                    "basic_action" => Effect::BasicAction(map.next_value()?),
                    "choice" => Effect::Choice(map.next_value()?),
                    "note" => Effect::Note(map.next_value()?),
                    "toggle_trigger" => Effect::ToggleTrigger(map.next_value()?),
                    "interrupt_spell" => Effect::InterruptSpell(map.next_value()?),
                    "dispel_magic" => Effect::DispelMagic(map.next_value()?),
                    "adjust_exhaustion" => Effect::AdjustExhaustion(map.next_value()?),
                    _ => return Err(de::Error::unknown_variant(&key, EFFECT_KEYS)),
                };
                if let Some(extra) = map.next_key::<String>()? {
                    return Err(de::Error::custom(format!(
                        "effect map must contain exactly one key; found extra key `{extra}`"
                    )));
                }
                Ok(effect)
            }
        }

        deserializer.deserialize_map(EffectVisitor)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttackEffect {
    pub to_hit: ExprValue,
    pub kind: AttackKind,
    #[serde(default)]
    pub damage: Vec<DamagePart>,
    #[serde(default)]
    pub on_hit: Vec<Effect>,
    #[serde(default)]
    pub on_miss: Vec<Effect>,
    #[serde(default)]
    pub properties: Vec<AttackProperty>,
    #[serde(default)]
    pub mastery: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveEffect {
    pub ability: AbilityName,
    pub dc: ExprValue,
    #[serde(default)]
    pub half: bool,
    #[serde(default)]
    pub ignore_cover: bool,
    #[serde(default)]
    pub on_fail: Vec<Effect>,
    #[serde(default)]
    pub on_success: Vec<Effect>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DamageEffect {
    pub dice: ExprValue,
    #[serde(rename = "type")]
    pub damage_type: DamageType,
    #[serde(default = "default_repeat")]
    pub repeat: u32,
    #[serde(default)]
    pub crit: CritMode,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterruptSpellEffect {
    #[serde(default)]
    pub auto_max_level: Option<u8>,
    #[serde(default)]
    pub scale_with_slot: bool,
    #[serde(default)]
    pub check: Option<InterruptSpellCheck>,
    #[serde(default)]
    pub save: Option<InterruptSpellSave>,
    pub cancel: InterruptSpellCancel,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterruptSpellCheck {
    pub ability: String,
    #[serde(default)]
    pub dc_base: Option<i32>,
    #[serde(default)]
    pub plus_source_level: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterruptSpellSave {
    pub ability: AbilityName,
    pub dc: ExprValue,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterruptSpellCancel {
    #[serde(default)]
    pub refund_slot: bool,
    #[serde(default = "default_true")]
    pub waste_action: bool,
    #[serde(default)]
    pub clear_turn_marker: bool,
}

/// Dispels every ongoing spell condition on one creature (`dispel_magic`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DispelMagicEffect {
    /// Base automatic-ending ceiling; when `scale_with_slot` is true the
    /// effective ceiling is `max(this, the slot used)`.
    #[serde(default = "default_dispel_auto_max")]
    pub auto_max_level: u8,
    #[serde(default = "default_true")]
    pub scale_with_slot: bool,
    pub check: DispelMagicCheck,
}

/// The ability check rolled for spells above the automatic ceiling.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DispelMagicCheck {
    /// `spellcasting` resolves to the dispeller's own spellcasting ability;
    /// the six ability names are also accepted.
    pub ability: String,
    /// Base DC; the effective DC is `dc_base + target spell level` when
    /// `plus_spell_level` is true.
    pub dc_base: i32,
    #[serde(default)]
    pub plus_spell_level: bool,
}

fn default_dispel_auto_max() -> u8 {
    3
}

fn default_repeat() -> u32 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CritMode {
    #[default]
    Inherit,
    Never,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HealEffect {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dice: Option<ExprValue>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub half_damage_dealt: bool,
    #[serde(default, skip_serializing_if = "is_default_target")]
    pub to: TargetRef,
}

/// Adjusts a creature's exhaustion level by `delta` (clamped to `0..=max`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdjustExhaustionEffect {
    pub delta: i32,
    #[serde(default, skip_serializing_if = "is_default_target")]
    pub to: TargetRef,
}

fn is_default_target(target: &TargetRef) -> bool {
    *target == TargetRef::Target
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyConditionEffect {
    pub condition: String,
    #[serde(default)]
    pub to: TargetRef,
    #[serde(default)]
    pub duration: Option<Duration>,
    #[serde(default)]
    pub link: bool,
    #[serde(default)]
    pub ends_on: Vec<EndsOn>,
    #[serde(default)]
    pub save_ends: Option<SaveEnds>,
}

/// A repeated save that can end an applied condition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveEnds {
    pub ability: AbilityName,
    pub dc: ExprValue,
    pub at: SaveEndsAt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveEndsAt {
    EndOfTurn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetRef {
    #[default]
    Target,
    #[serde(rename = "self")]
    SelfTarget,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoveConditionEffect {
    pub condition: String,
    #[serde(default)]
    pub from: TargetRef,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForcedMoveEffect {
    pub distance: i32,
    pub direction: Direction,
    #[serde(default)]
    pub max_size: Option<Size>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Away,
    Toward,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivateEffect {
    pub creature: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckEffect {
    #[serde(default)]
    pub skill: Option<String>,
    #[serde(default)]
    pub ability: Option<AbilityName>,
    pub dc: ExprValue,
    #[serde(default)]
    pub who: CheckWho,
    #[serde(default)]
    pub on_success: Vec<Effect>,
    #[serde(default)]
    pub on_fail: Vec<Effect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckWho {
    #[default]
    Actor,
    Target,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BasicAction {
    Dash,
    Disengage,
    Dodge,
    Hide,
    Help,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToggleTriggerEffect {
    pub trigger: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

/// A condition/feature trigger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trigger {
    pub on: TriggerWhen,
    #[serde(default)]
    pub when: Option<Predicate>,
    #[serde(default)]
    pub once_per: Option<OncePer>,
    #[serde(default)]
    pub reaction: bool,
    #[serde(default)]
    pub cost: Option<AbilityCost>,
    #[serde(default)]
    pub effects: Vec<Effect>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerWhen {
    OnHit,
    OnMiss,
    OnHitTaken,
    OnTargetedSpell,
    OnDamageTaken,
    StartOfTurn,
    EndOfTurn,
    OnEnterArea,
    OnInteract,
    OnHealCast,
    OnSpellCast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OncePer {
    Turn,
    Round,
}

// ---------------------------------------------------------------------------
// Predicates and modifiers
// ---------------------------------------------------------------------------

/// A condition-style predicate. Exactly one map key selects the leaf or
/// combinator.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Predicate {
    All(Vec<Predicate>),
    Any(Vec<Predicate>),
    Not(Box<Predicate>),
    HasAdvantage(Flag),
    HasDisadvantage(Flag),
    #[serde(rename = "ally_within_5_of_target")]
    AllyWithin5OfTarget(Flag),
    TargetHasCondition(String),
    SelfHasCondition(String),
    AttackerWithin(i32),
    AttackerBeyond(i32),
    LinkedIsAttacker(Flag),
    LinkedIsTarget(Flag),
    AttackHasProperty(Vec<AttackProperty>),
    AttackKind(AttackKind),
    SelfHpBelowPct(i32),
    TargetHpBelowPct(i32),
    /// HP at or below half of the effective maximum.
    Bloodied(Flag),
    TargetBloodied(Flag),
    /// The recorded source of this condition instance is alive, visible and
    /// has line of sight to the holder. No source means "not restricted".
    SourceInLineOfSight(Flag),
    /// The holder's exhaustion level is at least this value.
    ExhaustionLevelMin(u32),
    IsSpell(Flag),
    SourceHasTag(String),
    SlotLevelMin(i32),
    DamageDealt(Flag),
    WouldMissWithAcBonus(i32),
    TargetSizeMax(Size),
    SourceHasAnyComponent(Flag),
    DamageType(Vec<DamageType>),
}

const PREDICATE_KEYS: &[&str] = &[
    "all",
    "any",
    "not",
    "has_advantage",
    "has_disadvantage",
    "ally_within_5_of_target",
    "target_has_condition",
    "self_has_condition",
    "attacker_within",
    "attacker_beyond",
    "linked_is_attacker",
    "linked_is_target",
    "attack_has_property",
    "attack_kind",
    "self_hp_below_pct",
    "target_hp_below_pct",
    "bloodied",
    "target_bloodied",
    "source_in_line_of_sight",
    "exhaustion_level_min",
    "is_spell",
    "source_has_tag",
    "slot_level_min",
    "damage_dealt",
    "would_miss_with_ac_bonus",
    "target_size_max",
    "source_has_any_component",
    "damage_type",
];

impl<'de> Deserialize<'de> for Predicate {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct PredicateVisitor;

        impl<'de> Visitor<'de> for PredicateVisitor {
            type Value = Predicate;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a map with exactly one predicate key")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Predicate, A::Error>
            where
                A: MapAccess<'de>,
            {
                let key: String = match map.next_key()? {
                    Some(key) => key,
                    None => {
                        return Err(de::Error::custom(
                            "predicate map is empty; expected a single predicate key",
                        ))
                    }
                };
                let predicate = match key.as_str() {
                    "all" => Predicate::All(map.next_value()?),
                    "any" => Predicate::Any(map.next_value()?),
                    "not" => Predicate::Not(map.next_value()?),
                    "has_advantage" => Predicate::HasAdvantage(map.next_value()?),
                    "has_disadvantage" => Predicate::HasDisadvantage(map.next_value()?),
                    "ally_within_5_of_target" => Predicate::AllyWithin5OfTarget(map.next_value()?),
                    "target_has_condition" => Predicate::TargetHasCondition(map.next_value()?),
                    "self_has_condition" => Predicate::SelfHasCondition(map.next_value()?),
                    "attacker_within" => Predicate::AttackerWithin(map.next_value()?),
                    "attacker_beyond" => Predicate::AttackerBeyond(map.next_value()?),
                    "linked_is_attacker" => Predicate::LinkedIsAttacker(map.next_value()?),
                    "linked_is_target" => Predicate::LinkedIsTarget(map.next_value()?),
                    "attack_has_property" => Predicate::AttackHasProperty(map.next_value()?),
                    "attack_kind" => Predicate::AttackKind(map.next_value()?),
                    "self_hp_below_pct" => Predicate::SelfHpBelowPct(map.next_value()?),
                    "target_hp_below_pct" => Predicate::TargetHpBelowPct(map.next_value()?),
                    "bloodied" => Predicate::Bloodied(map.next_value()?),
                    "target_bloodied" => Predicate::TargetBloodied(map.next_value()?),
                    "source_in_line_of_sight" => Predicate::SourceInLineOfSight(map.next_value()?),
                    "exhaustion_level_min" => Predicate::ExhaustionLevelMin(map.next_value()?),
                    "is_spell" => Predicate::IsSpell(map.next_value()?),
                    "source_has_tag" => Predicate::SourceHasTag(map.next_value()?),
                    "slot_level_min" => Predicate::SlotLevelMin(map.next_value()?),
                    "damage_dealt" => Predicate::DamageDealt(map.next_value()?),
                    "would_miss_with_ac_bonus" => {
                        Predicate::WouldMissWithAcBonus(map.next_value()?)
                    }
                    "target_size_max" => Predicate::TargetSizeMax(map.next_value()?),
                    "source_has_any_component" => {
                        Predicate::SourceHasAnyComponent(map.next_value()?)
                    }
                    "damage_type" => Predicate::DamageType(map.next_value()?),
                    _ => return Err(de::Error::unknown_variant(&key, PREDICATE_KEYS)),
                };
                if let Some(extra) = map.next_key::<String>()? {
                    return Err(de::Error::custom(format!(
                        "predicate map must contain exactly one key; found extra key `{extra}`"
                    )));
                }
                Ok(predicate)
            }
        }

        deserializer.deserialize_map(PredicateVisitor)
    }
}

/// A conditional modifier attached to a condition or ability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Modifier {
    pub applies: ModifierApplies,
    pub effect: ModifierEffect,
    #[serde(default)]
    pub value: Option<ExprValue>,
    #[serde(default)]
    pub filter: Option<ModifierFilter>,
    #[serde(default)]
    pub when: Option<Predicate>,
    #[serde(default)]
    pub once_per: Option<OncePer>,
    #[serde(default)]
    pub consume: bool,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModifierApplies {
    AttackRoll,
    IncomingAttack,
    Save,
    Check,
    Ac,
    DamageRoll,
    DamageTaken,
    Speed,
    HealingDone,
    HealingReceived,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModifierEffect {
    Advantage,
    Disadvantage,
    Bonus,
    AutoFail,
    AutoCrit,
    Resistance,
    Immunity,
    Vulnerability,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModifierFilter {
    #[serde(default)]
    pub ability: Option<Vec<AbilityName>>,
    #[serde(default)]
    pub damage_type: Option<Vec<DamageType>>,
    #[serde(default)]
    pub attack_kind: Option<Vec<AttackKind>>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

// ---------------------------------------------------------------------------
// Conditions and masteries
// ---------------------------------------------------------------------------

/// Generic flags the engine understands. Everything else is a modifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConditionFlag {
    Incapacitated,
    SpeedZero,
    NoReactions,
    NoOpportunityAttacks,
    NoOpportunityAttacksAgainst,
    StandUpHalfSpeed,
    Unaware,
    /// Speed is halved (for example while carrying or dragging a creature).
    SpeedHalved,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionDef {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub flags: Vec<ConditionFlag>,
    #[serde(default)]
    pub implies: Vec<String>,
    #[serde(default)]
    pub modifiers: Vec<Modifier>,
    #[serde(default)]
    pub duration_default: Option<Duration>,
    #[serde(default)]
    pub ends_on: Vec<EndsOn>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

impl ConditionDef {
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }
}

impl MasteryDef {
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MasteryDef {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub triggers: Vec<Trigger>,
    #[serde(default)]
    pub modifiers: Vec<Modifier>,
    /// When true, the extra Light-weapon off-hand attack may be made as part of
    /// the Attack action instead of spending a Bonus Action (once per turn).
    #[serde(default, skip_serializing_if = "is_false")]
    pub offhand_in_attack_action: bool,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

// ---------------------------------------------------------------------------
// AI templates
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiTemplate {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub params: AiParams,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

/// Every AI parameter is optional so assignments can override a subset.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiParams {
    #[serde(default)]
    pub targeting: Option<AiTargeting>,
    #[serde(default)]
    pub range_pref: Option<RangePreference>,
    #[serde(default)]
    pub keep_distance: Option<i32>,
    #[serde(default)]
    pub self_heal_below_pct: Option<i32>,
    #[serde(default)]
    pub heal_ally_below_pct: Option<i32>,
    #[serde(default)]
    pub heal_downed: Option<bool>,
    #[serde(default)]
    pub resource_threshold: Option<f64>,
    #[serde(default)]
    pub flee_below_pct: Option<i32>,
    /// Zone to retreat to when fleeing (optional).
    #[serde(default)]
    pub flee_zone: Option<String>,
    #[serde(default)]
    pub guard_zone: Option<String>,
    #[serde(default)]
    pub leash: Option<i32>,
    #[serde(default)]
    pub attack_downed: Option<bool>,
    #[serde(default)]
    pub opening: Option<Vec<String>>,
    #[serde(default)]
    pub avoid_targets_with: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiTargeting {
    Nearest,
    LowestHp,
    HighestDamage,
    Random,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RangePreference {
    Melee,
    Ranged,
    Any,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiAssignment {
    pub template: String,
    #[serde(default)]
    pub params: Option<AiParams>,
}

// ---------------------------------------------------------------------------
// Scenes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub mode: SceneMode,
    #[serde(default)]
    pub light: Option<Light>,
    /// Scene-wide obscurement. Grid scenes use this value for every cell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obscured: Option<Obscurement>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub zones: Vec<Zone>,
    #[serde(default)]
    pub edges: Vec<Edge>,
    #[serde(default)]
    pub objects: Vec<SceneObject>,
    #[serde(default)]
    pub triggers: Vec<SceneTrigger>,
    #[serde(default)]
    pub grid: Option<Grid>,
    /// Default ceiling/terrain height for grid cells, in feet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_height_ft: Option<i32>,
    /// Solid terrain blocks anchored on the grid.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub terrain_volumes: Vec<TerrainVolume>,
    /// Scene-level spatial rules override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spatial_profile: Option<SpatialProfile>,
    /// Optional lair actions active in this scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lair_actions: Option<LairActionsSpec>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
}

impl Scene {
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneMode {
    #[default]
    Zones,
    Grid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Light {
    Bright,
    Dim,
    Dark,
}

/// How much the area itself blocks sight, independent of light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Obscurement {
    #[default]
    None,
    Light,
    Heavy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cover {
    #[default]
    None,
    Half,
    ThreeQuarters,
    Total,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub cover: Cover,
    #[serde(default)]
    pub elevation: Option<i32>,
    #[serde(default)]
    pub light: Option<Light>,
    /// Zone-level obscurement. Zone scenes use this before the scene value;
    /// grid scenes ignore it in favour of [`Scene::obscured`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obscured: Option<Obscurement>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub a: String,
    pub b: String,
    pub distance: i32,
    #[serde(default)]
    pub climb: Option<ClimbSpec>,
    #[serde(default)]
    pub door: Option<DoorSpec>,
    #[serde(default)]
    pub difficult: bool,
    #[serde(default)]
    pub one_way: bool,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClimbSpec {
    pub skill: String,
    pub dc: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoorSpec {
    #[serde(default)]
    pub locked: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneObject {
    pub id: String,
    pub zone: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub interact: Option<Interact>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

/// Interaction behaviour for a scene object. Supply either the direct
/// `effects` / `check` form or an `options` list.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interact {
    #[serde(default)]
    pub options: Option<Vec<InteractOption>>,
    #[serde(default)]
    pub check: Option<CheckSpec>,
    #[serde(default)]
    pub effects: Option<Vec<Effect>>,
    #[serde(default)]
    pub on_success: Option<Vec<Effect>>,
    #[serde(default)]
    pub on_fail: Option<Vec<Effect>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InteractOption {
    pub name: String,
    #[serde(default)]
    pub check: Option<CheckSpec>,
    #[serde(default)]
    pub effects: Option<Vec<Effect>>,
    #[serde(default)]
    pub on_success: Option<Vec<Effect>>,
    #[serde(default)]
    pub on_fail: Option<Vec<Effect>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckSpec {
    #[serde(default)]
    pub skill: Option<String>,
    #[serde(default)]
    pub ability: Option<AbilityName>,
    pub dc: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneTrigger {
    #[serde(default)]
    pub id: Option<String>,
    pub on: TriggerWhen,
    #[serde(default)]
    pub zone: Option<String>,
    #[serde(default)]
    pub zones: Vec<String>,
    #[serde(default)]
    pub side: Option<Side>,
    #[serde(default)]
    pub affects: Option<TriggerAffects>,
    #[serde(default)]
    pub once: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub when: Option<Predicate>,
    #[serde(default)]
    pub effects: Vec<Effect>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerAffects {
    #[default]
    Entering,
    ZoneOccupants,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grid {
    #[serde(default)]
    pub cell: Option<i32>,
    #[serde(default)]
    pub legend: BTreeMap<String, GridCell>,
    #[serde(default)]
    pub rows: Vec<String>,
    /// Zone id -> the legend character representing that zone.
    #[serde(default)]
    pub zones: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GridCell {
    #[serde(default)]
    pub wall: bool,
    #[serde(default)]
    pub difficult: bool,
    #[serde(default)]
    pub cover: Cover,
    #[serde(default)]
    pub elevation: Option<i32>,
    #[serde(default)]
    pub zone: Option<String>,
    /// Height of the obstacle in this cell, in feet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_ft: Option<i32>,
}

// ---------------------------------------------------------------------------
// Encounters
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Encounter {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    pub scene: String,
    #[serde(default)]
    pub party_zone: Option<String>,
    pub members: Vec<EncounterMember>,
    /// Optional lair actions override for this encounter (overrides `Scene::lair_actions`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lair_actions: Option<LairActionsSpec>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EncounterMember {
    pub creature: String,
    #[serde(default)]
    pub count: Option<u32>,
    #[serde(default)]
    pub zone: Option<String>,
    #[serde(default)]
    pub pos: Option<[i32; 2]>,
    #[serde(default)]
    pub side: Option<Side>,
    #[serde(default)]
    pub ai: Option<AiAssignment>,
    #[serde(default)]
    pub dormant: Option<bool>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
}

impl EncounterMember {
    pub fn count(&self) -> u32 {
        self.count.unwrap_or(1)
    }
}
