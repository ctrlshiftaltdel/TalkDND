//! Primitive effects, triggers, predicates, and modifier schemas.

use super::*;
use serde::{de, Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

/// One primitive effect. Exactly one map key selects the effect.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Attack(AttackEffect),
    Save(SaveEffect),
    Damage(DamageEffect),
    Heal(HealEffect),
    TempHp(TempHpEffect),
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
    If(IfEffect),
    Kill(KillEffect),
    Teleport(TeleportEffect),
    Stabilize(StabilizeEffect),
    GrantAction(GrantActionEffect),
    ReduceDamage(ReduceDamageEffect),
    GrantBonusDie(GrantBonusDieEffect),
}

const EFFECT_KEYS: &[&str] = &[
    "attack",
    "save",
    "damage",
    "heal",
    "temp_hp",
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
    "if",
    "kill",
    "teleport",
    "stabilize",
    "grant_action",
    "reduce_damage",
    "grant_bonus_die",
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
                    "temp_hp" => Effect::TempHp(map.next_value()?),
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
                    "if" => Effect::If(map.next_value()?),
                    "kill" => Effect::Kill(map.next_value()?),
                    "teleport" => Effect::Teleport(map.next_value()?),
                    "stabilize" => Effect::Stabilize(map.next_value()?),
                    "grant_action" => Effect::GrantAction(map.next_value()?),
                    "reduce_damage" => Effect::ReduceDamage(map.next_value()?),
                    "grant_bonus_die" => Effect::GrantBonusDie(map.next_value()?),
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
    #[serde(default, skip_serializing_if = "is_false")]
    pub half_on_miss: bool,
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
    /// Optional minimum HP floor this damage cannot reduce the target below (e.g. 2014 Harm: `min_hp: 1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_hp: Option<i32>,
    /// When true, reduces the target's HP maximum by the damage dealt (minimum 1). Ignored on half-damage saves.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reduce_max_hp: bool,
    /// When true, inherits the triggering weapon attack's damage type instead of `damage_type` (e.g. 2014 Hunter's Mark).
    #[serde(default, skip_serializing_if = "is_false")]
    pub inherit_attack_type: bool,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TempHpEffect {
    pub dice: ExprValue,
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

/// Conditional effect branch evaluated against the current effect context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IfEffect {
    pub when: Predicate,
    pub then: Vec<Effect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub otherwise: Vec<Effect>,
}

/// Kills the target creature immediately without rolling damage or death saves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KillEffect {
    #[serde(default, skip_serializing_if = "is_default_target")]
    pub to: TargetRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Teleports the target creature up to `range` feet to an unoccupied destination without provoking OAs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TeleportEffect {
    pub range: i32,
    #[serde(default, skip_serializing_if = "is_default_target")]
    pub to: TargetRef,
    /// Whether the destination must be visible to the caster (default `true`,
    /// e.g. Misty Step; set `false` for blind teleports like Dimension Door).
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub require_sight: bool,
    /// Optional mishap damage dealt to the teleporting creature if the chosen
    /// destination is occupied or blocked, aborting the teleport without error
    /// (e.g. Dimension Door's 4d6 Force damage).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mishap_damage: Option<Box<DamageEffect>>,
}

/// Stabilizes a living creature at 0 HP (e.g. Spare the Dying).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StabilizeEffect {
    #[serde(default, skip_serializing_if = "is_default_target")]
    pub to: TargetRef,
    /// Optional creature types unaffected by this stabilization (e.g. `[undead, construct]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_creature_types: Vec<String>,
}

/// Resource type granted by [`GrantActionEffect`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrantActionResource {
    Action,
    BonusAction,
    UnarmedStrike,
}

/// Grants extra actions, bonus actions, or unarmed strikes for the current turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantActionEffect {
    pub resource: GrantActionResource,
    #[serde(default = "default_repeat")]
    pub count: u32,
    /// Optional character-level thresholds overriding `count` (highest key <= level wins).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub count_at_level: BTreeMap<u8, u32>,
    /// Optional ability tags forbidden when spending the granted action (e.g. 2024 `["magic", "spell"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_tags: Vec<String>,
    /// When true, the actor must have already taken the Attack action this turn.
    #[serde(default, skip_serializing_if = "is_false")]
    pub require_attack_action: bool,
}

/// Reduces incoming damage inside an `on_damage_taken` trigger before HP subtraction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReduceDamageEffect {
    /// Halve the incoming damage (floor division).
    #[serde(default, skip_serializing_if = "is_false")]
    pub half: bool,
    /// Optional dice/expression subtracted from incoming damage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dice: Option<ExprValue>,
    /// Optional damage type filter; empty means any damage type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub damage_types: Vec<DamageType>,
    /// Restrict reduction to ranged attacks only.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ranged_only: bool,
    /// Restrict reduction to attacks (default `true`).
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub attack_only: bool,
}

/// Grants a consumable bonus die (e.g. Bardic Inspiration) to a combatant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantBonusDieEffect {
    pub id: String,
    pub die: String,
    /// Optional character-level scaling table (highest key <= actor level wins).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub die_by_level: BTreeMap<u8, String>,
    #[serde(default, skip_serializing_if = "is_default_target")]
    pub to: TargetRef,
    #[serde(default = "default_bonus_die_minutes")]
    pub duration_minutes: u32,
}

fn default_bonus_die_minutes() -> u32 {
    10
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

pub(super) fn default_true() -> bool {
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
    /// True when the target's current HP is at or below this threshold.
    TargetHpAtMost(i32),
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
    CastLevelAtLeast(u8),
    DamageDealt(Flag),
    WouldMissWithAcBonus(i32),
    TargetSizeMax(Size),
    SourceHasAnyComponent(Flag),
    DamageType(Vec<DamageType>),
    /// True when the attacker has Blindsight or Truesight reaching the target.
    AttackerHasBlindsightOrTruesight(Flag),
    /// True when the attacker's creature_type matches one of the listed types.
    AttackerCreatureType(Vec<String>),
    /// True when the target's creature_type matches one of the listed types.
    TargetCreatureType(Vec<String>),
    /// True when the defender can see the attacker.
    CanSeeAttacker(Flag),
    /// True when the actor has already taken the Attack action this turn.
    AttackActionTaken(Flag),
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
    "target_hp_at_most",
    "bloodied",
    "target_bloodied",
    "source_in_line_of_sight",
    "exhaustion_level_min",
    "is_spell",
    "source_has_tag",
    "slot_level_min",
    "cast_level_at_least",
    "damage_dealt",
    "would_miss_with_ac_bonus",
    "target_size_max",
    "source_has_any_component",
    "damage_type",
    "attacker_has_blindsight_or_truesight",
    "attacker_creature_type",
    "target_creature_type",
    "can_see_attacker",
    "attack_action_taken",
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
                    "target_hp_at_most" => Predicate::TargetHpAtMost(map.next_value()?),
                    "bloodied" => Predicate::Bloodied(map.next_value()?),
                    "target_bloodied" => Predicate::TargetBloodied(map.next_value()?),
                    "source_in_line_of_sight" => Predicate::SourceInLineOfSight(map.next_value()?),
                    "exhaustion_level_min" => Predicate::ExhaustionLevelMin(map.next_value()?),
                    "is_spell" => Predicate::IsSpell(map.next_value()?),
                    "source_has_tag" => Predicate::SourceHasTag(map.next_value()?),
                    "slot_level_min" => Predicate::SlotLevelMin(map.next_value()?),
                    "cast_level_at_least" => Predicate::CastLevelAtLeast(map.next_value()?),
                    "damage_dealt" => Predicate::DamageDealt(map.next_value()?),
                    "would_miss_with_ac_bonus" => {
                        Predicate::WouldMissWithAcBonus(map.next_value()?)
                    }
                    "target_size_max" => Predicate::TargetSizeMax(map.next_value()?),
                    "source_has_any_component" => {
                        Predicate::SourceHasAnyComponent(map.next_value()?)
                    }
                    "damage_type" => Predicate::DamageType(map.next_value()?),
                    "attacker_has_blindsight_or_truesight" => {
                        Predicate::AttackerHasBlindsightOrTruesight(map.next_value()?)
                    }
                    "attacker_creature_type" => Predicate::AttackerCreatureType(map.next_value()?),
                    "target_creature_type" => Predicate::TargetCreatureType(map.next_value()?),
                    "can_see_attacker" => Predicate::CanSeeAttacker(map.next_value()?),
                    "attack_action_taken" => Predicate::AttackActionTaken(map.next_value()?),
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
    /// Optional minimum floor applied to the evaluated modifier bonus (e.g. `min_value: 1` for CHA aura).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_value: Option<i32>,
    /// Optional lower bound on the modified roll total (e.g. `min_total: 1` for Reduce's `-1d4` damage).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_total: Option<i32>,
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
    DeathSave,
    Check,
    Ac,
    DamageRoll,
    DamageTaken,
    Speed,
    HealingDone,
    HealingReceived,
    Initiative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModifierEffect {
    Advantage,
    Disadvantage,
    Bonus,
    Penalty,
    AutoFail,
    AutoCrit,
    Resistance,
    Immunity,
    Vulnerability,
    Minimum,
    Maximize,
    Half,
    IgnoreCover,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModifierFilter {
    #[serde(default)]
    pub ability: Option<Vec<AbilityName>>,
    #[serde(default)]
    pub skill: Option<Vec<String>>,
    #[serde(default)]
    pub damage_type: Option<Vec<DamageType>>,
    #[serde(default)]
    pub attack_kind: Option<Vec<AttackKind>>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}
