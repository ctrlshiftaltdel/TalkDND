//! Ability, target/area, spell metadata, persistent zone, and duration schemas.

use super::*;
use serde::{de, Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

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
    /// Each listed creature receives one attack roll of the single attack effect.
    /// A lone target receives all attacks.
    #[serde(default, skip_serializing_if = "is_false")]
    pub split_repeated_attack: bool,
    /// Forbids repeating the same combatant in the target list.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unique_targets: bool,
    /// When set, `targets[0]` is range-checked from the actor against
    /// `ability.range`, and `targets[1..]` are range-checked from `targets[0]`
    /// against this distance in feet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary_range_ft: Option<i32>,
    /// When set on a multi-creature ability, every pair of chosen targets must
    /// be within this distance in feet of each other (while still checking each
    /// target against the actor's own range and cover).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_target_spread_ft: Option<i32>,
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
    /// When true, callers may pass `--amount N` to spend a variable amount from this pool.
    #[serde(default, skip_serializing_if = "is_false")]
    pub variable: bool,
    /// Minimum allowed `--amount` when `variable` is true (defaults to 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_amount: Option<u32>,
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
    /// Additional creature targets granted per slot level above the spell's base level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_targets_per_level: Option<u32>,
    /// Additional area radius (in feet) granted per slot level above the spell's base level
    /// (e.g. Confusion: +5 ft per slot level above 4th).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_radius_ft_per_level: Option<i32>,
}

/// Cantrip growth: display text plus a character-level to dice or attack-count
/// table. Keys are character levels (5/11/17 in the SRD).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CantripScaling {
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dice_by_character_level: BTreeMap<u8, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attacks_by_character_level: BTreeMap<u8, u32>,
    /// Optional cantrip range overrides (in feet) by character level (e.g. 2024 Spare the Dying: 5->30, 11->60, 17->120).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub range_by_character_level: BTreeMap<u8, i32>,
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
    /// Magical darkness: heavily obscures the area and blocks ordinary
    /// darkvision, while blindsight and truesight within range see through it.
    MagicalDarkness,
    /// Silenced area: creatures inside cannot cast spells with a verbal
    /// component (and pair with a `silenced` aura condition for deafened +
    /// thunder immunity).
    Silenced,
    /// Bright light area (e.g. Daylight): dispels overlapping magical darkness
    /// created by spells of 3rd level or lower when placed.
    BrightLight,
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
    /// Fired on current zone members when the zone ends (concentration broken,
    /// duration expired, or `zone remove`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_end: Vec<Effect>,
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
    /// When true, only creatures on the same side as the caster are affected
    /// by this zone (e.g. Pass without Trace aura).
    #[serde(default, skip_serializing_if = "is_false")]
    pub ally_only: bool,
    /// When true, the caster is excluded from zone triggers (e.g. 2024 Entangle).
    #[serde(default, skip_serializing_if = "is_false")]
    pub exclude_caster: bool,
    /// Optional maximum base spell level blocked by this barrier when cast from
    /// outside the zone (e.g. Globe of Invulnerability: 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocks_spells_up_to_level: Option<u8>,
    /// When true, `blocks_spells_up_to_level` increases by +1 per slot level
    /// above the zone spell's base level (e.g. Globe of Invulnerability upcast).
    #[serde(default, skip_serializing_if = "is_false")]
    pub blocks_spells_scale_with_slot: bool,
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
    /// Dice expression added to `on_end`'s main damage dice each time the
    /// caster's turn ends while the zone remains active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charge_dice_per_turn: Option<String>,
}

/// Subsequent-turn reactivation of an ongoing concentration ability via `--sustain`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SustainedActionSpec {
    pub activation: Activation,
    #[serde(default, skip_serializing_if = "is_false")]
    pub immune_on_save_success: bool,
}

/// Passive emanation aura attached to a feature (e.g. save bonus / condition immunity aura).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PassiveAura {
    pub radius_ft: i32,
    #[serde(default = "default_true")]
    pub include_self: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<TargetSide>,
    #[serde(default = "default_true")]
    pub active_while_conscious: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<Modifier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub condition_immunities: Vec<String>,
}

/// Spellcasting metamagic option declared on a feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetamagicKind {
    Quickened,
    Subtle,
    Empowered,
}

/// Passive saving throw that prevents dropping to 0 HP (clamps to 1 HP on success).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DropToZeroSaveSpec {
    pub ability: AbilityName,
    pub dc_base: i32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub add_damage_to_dc: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub exclude_crit: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_damage_types: Vec<String>,
}

/// Slot-level scaling for non-spell slot-spending features.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotScaleSpec {
    /// Extra dice added per slot level above base `slot_level` (e.g. `1d8`).
    pub per_level_dice: String,
    /// Optional maximum slot level that contributes extra dice (e.g. 4 for 2014 5d8 cap).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_slot_level: Option<u8>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_scale: Option<SlotScaleSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_to_zero_save: Option<DropToZeroSaveSpec>,
    #[serde(default)]
    pub range: Option<i32>,
    #[serde(default)]
    pub target: Option<TargetSpec>,
    #[serde(default)]
    pub area: Option<AreaSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<ZoneSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aura: Option<PassiveAura>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metamagic: Option<MetamagicKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sustained_action: Option<SustainedActionSpec>,
    #[serde(default)]
    pub concentration: bool,
    /// Optional slot level at or above which this ability no longer requires
    /// concentration (e.g. Bestow Curse at slot 5+).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_concentration_at_slot: Option<u8>,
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

    pub(crate) fn split_attack(&self) -> Result<Option<&AttackEffect>, String> {
        let Some(target) = &self.target else {
            return Ok(None);
        };
        if !target.split_repeated_attack {
            return Ok(None);
        }
        if target.split_repeated_damage {
            return Err(format!(
                "ability `{}` cannot set both split_repeated_attack and split_repeated_damage",
                self.id
            ));
        }
        if let [Effect::Attack(attack)] = self.effects.as_slice() {
            if target.target_type == TargetType::Creature
                && target.count.is_some_and(|count| count >= 1)
            {
                return Ok(Some(attack));
            }
        }
        Err(format!(
            "ability `{}` split_repeated_attack requires target.type = creature, target.count >= 1, and a single attack effect",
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
    StartOfTargetNextTurn,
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
