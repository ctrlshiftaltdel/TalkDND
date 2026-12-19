//! Rules, encounter budget, spellcasting, exhaustion, cover, and combat-action schemas.

use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
    /// Data-driven DMG optional rules (Phase H3: flanking, massive damage,
    /// morale, spell points). Off by default per encounter until enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optional_rules: Option<OptionalRulesConfig>,
    /// Edition-specific inspiration rules (2014 pre-roll advantage vs 2024 post-roll reroll).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspiration: Option<InspirationRules>,
}

/// How Inspiration / Heroic Inspiration modifies a d20 test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InspirationMode {
    /// 2014 PHB: declare before rolling to gain Advantage.
    #[default]
    PreRollAdvantage,
    /// 2024 PHB: reroll a die immediately after rolling and use the new result.
    PostRollReroll,
}

/// Data-driven Inspiration configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InspirationRules {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<InspirationMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
}

impl InspirationRules {
    pub fn effective_mode(&self) -> InspirationMode {
        self.mode.unwrap_or_default()
    }

    pub fn effective_resource(&self) -> &str {
        self.resource.as_deref().unwrap_or("inspiration")
    }

    fn merge_from(&mut self, other: Self) {
        if other.mode.is_some() {
            self.mode = other.mode;
        }
        if other.resource.is_some() {
            self.resource = other.resource;
        }
    }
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
        if let Some(other) = other.optional_rules {
            match &mut self.optional_rules {
                Some(existing) => existing.merge_from(other),
                slot @ None => *slot = Some(other),
            }
        }
        if let Some(other) = other.inspiration {
            match &mut self.inspiration {
                Some(existing) => existing.merge_from(other),
                slot @ None => *slot = Some(other),
            }
        }
    }
}

/// Data-driven DMG optional rules configuration (Phase H3).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionalRulesConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flanking: Option<FlankingRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub massive_damage: Option<MassiveDamageRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub morale: Option<MoraleRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spell_points: Option<SpellPointsRule>,
}

impl OptionalRulesConfig {
    fn merge_from(&mut self, other: Self) {
        merge_rule(&mut self.flanking, other.flanking);
        merge_rule(&mut self.massive_damage, other.massive_damage);
        merge_rule(&mut self.morale, other.morale);
        merge_rule(&mut self.spell_points, other.spell_points);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlankingMode {
    #[default]
    FlatBonus,
    Advantage,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlankingRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<FlankingMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bonus: Option<i32>,
}

impl FlankingRule {
    pub fn effective_mode(&self) -> FlankingMode {
        self.mode.unwrap_or(FlankingMode::FlatBonus)
    }

    pub fn effective_bonus(&self) -> i32 {
        self.bonus.unwrap_or(2)
    }
}

impl MergeRule for FlankingRule {
    fn merge_from(&mut self, other: Self) {
        if other.mode.is_some() {
            self.mode = other.mode;
        }
        if other.bonus.is_some() {
            self.bonus = other.bonus;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MassiveDamageEffect {
    DropToZero,
    DropToZeroStable,
    StunnedUntilEndOfNextTurn,
    NoReactionsAndDisadvantage,
    NoReactions,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MassiveDamageEntry {
    pub min: u32,
    pub max: u32,
    pub effect: MassiveDamageEffect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    pub note: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MassiveDamageRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold_ratio: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_ability: Option<AbilityName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_dc: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<Vec<MassiveDamageEntry>>,
}

impl MassiveDamageRule {
    pub fn effective_threshold_ratio(&self) -> f64 {
        self.threshold_ratio.unwrap_or(0.5)
    }

    pub fn effective_save_ability(&self) -> AbilityName {
        self.save_ability.unwrap_or(AbilityName::Con)
    }

    pub fn effective_save_dc(&self) -> i32 {
        self.save_dc.unwrap_or(15)
    }
}

impl MergeRule for MassiveDamageRule {
    fn merge_from(&mut self, other: Self) {
        if other.threshold_ratio.is_some() {
            self.threshold_ratio = other.threshold_ratio;
        }
        if other.save_ability.is_some() {
            self.save_ability = other.save_ability;
        }
        if other.save_dc.is_some() {
            self.save_dc = other.save_dc;
        }
        if other.table.is_some() {
            self.table = other.table;
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoraleRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_ability: Option<AbilityName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_dc: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broken_condition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boss_tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub immune_tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader_tags: Option<Vec<String>>,
}

impl MoraleRule {
    pub fn effective_save_ability(&self) -> AbilityName {
        self.save_ability.unwrap_or(AbilityName::Wis)
    }

    pub fn effective_save_dc(&self) -> i32 {
        self.save_dc.unwrap_or(10)
    }

    pub fn effective_broken_condition(&self) -> &str {
        self.broken_condition.as_deref().unwrap_or("morale-broken")
    }
}

impl MergeRule for MoraleRule {
    fn merge_from(&mut self, other: Self) {
        if other.save_ability.is_some() {
            self.save_ability = other.save_ability;
        }
        if other.save_dc.is_some() {
            self.save_dc = other.save_dc;
        }
        if other.broken_condition.is_some() {
            self.broken_condition = other.broken_condition;
        }
        if other.boss_tags.is_some() {
            self.boss_tags = other.boss_tags;
        }
        if other.immune_tags.is_some() {
            self.immune_tags = other.immune_tags;
        }
        if other.leader_tags.is_some() {
            self.leader_tags = other.leader_tags;
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpellPointsRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_by_level: Option<BTreeMap<u32, i32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_single_cast_per_level_6_to_9: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points_by_caster_level: Option<BTreeMap<u32, i32>>,
}

impl SpellPointsRule {
    pub fn cost_for_level(&self, level: u32) -> Option<i32> {
        self.cost_by_level
            .as_ref()
            .and_then(|map| map.get(&level).copied())
            .or(match level {
                1 => Some(2),
                2 => Some(3),
                3 => Some(5),
                4 => Some(6),
                5 => Some(7),
                6 => Some(9),
                7 => Some(10),
                8 => Some(11),
                9 => Some(13),
                _ => None,
            })
    }

    pub fn max_high_level_casts(&self) -> u32 {
        self.max_single_cast_per_level_6_to_9.unwrap_or(1)
    }

    pub fn points_for_caster_level(&self, level: u32) -> Option<i32> {
        self.points_by_caster_level
            .as_ref()
            .and_then(|map| map.get(&level).copied())
    }
}

impl MergeRule for SpellPointsRule {
    fn merge_from(&mut self, other: Self) {
        if let Some(costs) = other.cost_by_level {
            self.cost_by_level
                .get_or_insert_with(BTreeMap::new)
                .extend(costs);
        }
        if other.max_single_cast_per_level_6_to_9.is_some() {
            self.max_single_cast_per_level_6_to_9 = other.max_single_cast_per_level_6_to_9;
        }
        if let Some(points) = other.points_by_caster_level {
            self.points_by_caster_level
                .get_or_insert_with(BTreeMap::new)
                .extend(points);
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide: Option<HideRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<HelpRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<SearchRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub study: Option<StudyRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stabilize: Option<StabilizeRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub potion: Option<PotionRule>,
}

impl CombatActions {
    fn merge_from(&mut self, other: CombatActions) {
        merge_rule(&mut self.unarmed_strike, other.unarmed_strike);
        merge_rule(&mut self.grapple, other.grapple);
        merge_rule(&mut self.shove, other.shove);
        merge_rule(&mut self.two_weapon_fighting, other.two_weapon_fighting);
        merge_rule(&mut self.hide, other.hide);
        merge_rule(&mut self.help, other.help);
        merge_rule(&mut self.search, other.search);
        merge_rule(&mut self.study, other.study);
        merge_rule(&mut self.stabilize, other.stabilize);
        merge_rule(&mut self.potion, other.potion);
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

/// How the Hide action resolves (2014 Stealth vs Passive Perception vs 2024 DC 15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HideMode {
    #[default]
    Contest,
    FixedDc,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HideRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<HideMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dc: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_concealment: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

impl MergeRule for HideRule {
    fn merge_from(&mut self, other: Self) {
        if other.mode.is_some() {
            self.mode = other.mode;
        }
        if other.dc.is_some() {
            self.dc = other.dc;
        }
        if other.require_concealment.is_some() {
            self.require_concealment = other.require_concealment;
        }
        if other.condition.is_some() {
            self.condition = other.condition;
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelpRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attack_condition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_condition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attack_range_ft: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_proficiency_for_check: Option<bool>,
}

impl MergeRule for HelpRule {
    fn merge_from(&mut self, other: Self) {
        if other.attack_condition.is_some() {
            self.attack_condition = other.attack_condition;
        }
        if other.check_condition.is_some() {
            self.check_condition = other.check_condition;
        }
        if other.attack_range_ft.is_some() {
            self.attack_range_ft = other.attack_range_ft;
        }
        if other.require_proficiency_for_check.is_some() {
            self.require_proficiency_for_check = other.require_proficiency_for_check;
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<String>>,
}

impl MergeRule for SearchRule {
    fn merge_from(&mut self, other: Self) {
        if other.skills.is_some() {
            self.skills = other.skills;
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StudyRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<String>>,
}

impl MergeRule for StudyRule {
    fn merge_from(&mut self, other: Self) {
        if other.enabled.is_some() {
            self.enabled = other.enabled;
        }
        if other.skills.is_some() {
            self.skills = other.skills;
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StabilizeRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dc: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kit_resource: Option<String>,
}

impl MergeRule for StabilizeRule {
    fn merge_from(&mut self, other: Self) {
        if other.skill.is_some() {
            self.skill = other.skill;
        }
        if other.dc.is_some() {
            self.dc = other.dc;
        }
        if other.reach.is_some() {
            self.reach = other.reach;
        }
        if other.kit_resource.is_some() {
            self.kit_resource = other.kit_resource;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PotionTierRule {
    pub resource: String,
    pub dice: ExprValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PotionRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activation: Option<Activation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed_reach: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiers: Option<BTreeMap<String, PotionTierRule>>,
}

impl MergeRule for PotionRule {
    fn merge_from(&mut self, other: Self) {
        if other.activation.is_some() {
            self.activation = other.activation;
        }
        if other.feed_reach.is_some() {
            self.feed_reach = other.feed_reach;
        }
        if let Some(tiers) = other.tiers {
            self.tiers.get_or_insert_with(BTreeMap::new).extend(tiers);
        }
    }
}

// ---------------------------------------------------------------------------
// Creature
// ---------------------------------------------------------------------------
