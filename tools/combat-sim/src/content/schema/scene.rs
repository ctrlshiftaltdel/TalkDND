//! Condition, mastery, AI template, scene/grid, and encounter schemas.

use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
    /// Holder cannot take Bonus Actions (e.g. 2024 Confusion).
    NoBonusActions,
    NoOpportunityAttacks,
    NoOpportunityAttacksAgainst,
    StandUpHalfSpeed,
    Unaware,
    /// Speed is halved (for example while carrying or dragging a creature).
    SpeedHalved,
}

/// Condition immunity scoped to specific source creature types (e.g. Protection from Evil and Good).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypedConditionImmunity {
    pub conditions: Vec<String>,
    pub creature_types: Vec<String>,
}

/// Data-driven illusory duplicate interception (e.g. 2014 & 2024 Mirror Image).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MirrorDuplicatesSpec {
    /// Starting number of illusory duplicates (e.g. 3).
    pub count: u32,
    /// Interception rules (edition-agnostic).
    pub mode: MirrorDuplicatesMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MirrorDuplicatesMode {
    /// Before resolving target AC: roll 1d20; if `>= thresholds[remaining - 1]`,
    /// redirect the attack to a duplicate with AC `ac_base + defender DEX mod`.
    /// A hit destroys one duplicate; a miss leaves it intact.
    PreRollD20 { thresholds: Vec<u32>, ac_base: i32 },
    /// After an attack hits the defender: roll `remaining` d6s; if any die is
    /// `>= min_die`, redirect the hit to a duplicate and destroy it.
    OnHitD6 { min_die: u32 },
}

/// Data-driven weapon enchantment applied by a condition (e.g. Shillelagh).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeaponEnchantSpec {
    /// Use the holder's spellcasting ability modifier (plus proficiency) for
    /// matching melee weapon attacks and damage rolls.
    #[serde(default, skip_serializing_if = "is_false")]
    pub use_spellcasting_ability: bool,
    /// Base replacement damage die (e.g. `"1d8"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage_die: Option<String>,
    /// Optional character-level scaling table overriding `damage_die`
    /// (e.g. 2024 Shillelagh: `5 -> 1d10`, `11 -> 1d12`, `17 -> 2d6`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dice_by_character_level: BTreeMap<u8, String>,
    /// Optional replacement damage type (e.g. `"force"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage_type: Option<String>,
    /// Optional weapon ID/name substring filters (empty matches any melee weapon).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weapons: Vec<String>,
}

fn is_zero_i8(value: &i8) -> bool {
    *value == 0
}

/// Movement and physical-form capabilities granted or altered by a condition.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionMovement {
    /// When true, the holder's movement ignores difficult terrain costs (e.g. Freedom of Movement).
    #[serde(default, skip_serializing_if = "is_false")]
    pub ignore_difficult_terrain: bool,
    /// When true, the holder's effective speed is doubled (e.g. Haste).
    #[serde(default, skip_serializing_if = "is_false")]
    pub speed_doubled: bool,
    /// Optional minimum flying speed (in feet) granted while this condition is active (e.g. Fly).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fly_speed_ft: Option<u32>,
    /// When true, the holder can hover while flying (e.g. 2024 Fly).
    #[serde(default, skip_serializing_if = "is_false")]
    pub hover: bool,
    /// Relative size category shift while active (`+1` Enlarge, `-1` Reduce).
    #[serde(default, skip_serializing_if = "is_zero_i8")]
    pub size_delta: i8,
    /// When true, falling while holding this condition deals 0 fall damage, lands
    /// safely without Prone, and ends this condition (e.g. Feather Fall).
    #[serde(default, skip_serializing_if = "is_false")]
    pub negate_fall_damage: bool,
    /// When true, the holder gains a Climb Speed equal to its walking Speed (e.g. Spider Climb).
    #[serde(default, skip_serializing_if = "is_false")]
    pub climb_speed_equals_walk: bool,
}

/// Defensive, damage-sharing, and lifecycle follow-up capabilities of a condition.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionDefense {
    /// When true, the first time the holder would drop from >0 HP to 0 HP (or
    /// suffer an instant-death `KillEffect`), the drop/kill is prevented (HP
    /// becomes 1 on damage) and this condition instance is consumed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub prevent_drop_to_zero: bool,
    /// Optional condition ID automatically applied to the holder when this
    /// condition ends (unless the holder is dead or at 0 HP; e.g. Haste -> `haste-lethargic`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_remove_condition: Option<String>,
    /// Optional illusory duplicate pool intercepting incoming attacks (e.g. Mirror Image).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirror_duplicates: Option<MirrorDuplicatesSpec>,
    /// When true, whenever the holder takes damage, the condition's `source` creature
    /// takes an equal amount of damage, and the condition ends if `source` drops to 0 HP
    /// (e.g. Warding Bond).
    #[serde(default, skip_serializing_if = "is_false")]
    pub share_damage_with_source: bool,
    /// Optional maximum distance (in feet) between the holder and the condition's `source`
    /// before the condition automatically ends (e.g. Warding Bond: 60 ft).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_source_distance_ft: Option<i32>,
    /// When true, applying this condition ends any prior instance of the same condition
    /// involving either the new caster or the new target (e.g. Warding Bond).
    #[serde(default, skip_serializing_if = "is_false")]
    pub unique_per_source: bool,
}

/// Targeting, enclosure, and spellcasting-component restrictions of a condition.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionTargeting {
    /// When true, the holder cannot cast spells that include a verbal component (e.g. Silence).
    #[serde(default, skip_serializing_if = "is_false")]
    pub blocks_verbal_spells: bool,
    /// When true, the holder is removed from the battlefield and cannot be targeted
    /// by attacks, spells, or area effects (e.g. Banishment).
    #[serde(default, skip_serializing_if = "is_false")]
    pub untargetable: bool,
    /// When true, the holder cannot attack or target other creatures outside its
    /// own enclosure (e.g. Resilient Sphere).
    #[serde(default, skip_serializing_if = "is_false")]
    pub cannot_target_others: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ConditionDefWire", into = "ConditionDefWire")]
pub struct ConditionDef {
    pub id: String,
    pub name: Option<String>,
    pub flags: Vec<ConditionFlag>,
    pub implies: Vec<String>,
    pub immune_conditions: Vec<String>,
    pub immune_conditions_from_types: Vec<TypedConditionImmunity>,
    pub movement: ConditionMovement,
    pub defense: ConditionDefense,
    pub targeting: ConditionTargeting,
    /// Optional weapon enchantment modifying matching melee weapon attacks (e.g. Shillelagh).
    pub weapon_enchant: Option<WeaponEnchantSpec>,
    pub modifiers: Vec<Modifier>,
    pub triggers: Vec<Trigger>,
    pub duration_default: Option<Duration>,
    pub ends_on: Vec<EndsOn>,
    pub manual: Option<String>,
    pub notes: Option<String>,
    pub todo: Vec<String>,
    pub source: Option<String>,
    pub description: Option<String>,
}

/// Wire representation preserving `#[serde(deny_unknown_fields)]` while
/// accepting both legacy top-level capability fields and grouped
/// `movement` / `defense` / `targeting` sub-blocks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConditionDefWire {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub flags: Vec<ConditionFlag>,
    #[serde(default)]
    pub implies: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub immune_conditions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub immune_conditions_from_types: Vec<TypedConditionImmunity>,
    // Grouped orthogonal capability blocks (preferred for new data).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movement: Option<ConditionMovement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defense: Option<ConditionDefense>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub targeting: Option<ConditionTargeting>,
    // Legacy flat fields (100% YAML backward-compatible).
    #[serde(default, skip_serializing_if = "is_false")]
    pub prevent_drop_to_zero: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub ignore_difficult_terrain: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub speed_doubled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_remove_condition: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub blocks_verbal_spells: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fly_speed_ft: Option<u32>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hover: bool,
    #[serde(default, skip_serializing_if = "is_zero_i8")]
    pub size_delta: i8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirror_duplicates: Option<MirrorDuplicatesSpec>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub negate_fall_damage: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub climb_speed_equals_walk: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub share_damage_with_source: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_source_distance_ft: Option<i32>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub unique_per_source: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub untargetable: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub cannot_target_others: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon_enchant: Option<WeaponEnchantSpec>,
    #[serde(default)]
    pub modifiers: Vec<Modifier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<Trigger>,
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

impl TryFrom<ConditionDefWire> for ConditionDef {
    type Error = String;

    fn try_from(wire: ConditionDefWire) -> Result<Self, Self::Error> {
        let legacy_movement = ConditionMovement {
            ignore_difficult_terrain: wire.ignore_difficult_terrain,
            speed_doubled: wire.speed_doubled,
            fly_speed_ft: wire.fly_speed_ft,
            hover: wire.hover,
            size_delta: wire.size_delta,
            negate_fall_damage: wire.negate_fall_damage,
            climb_speed_equals_walk: wire.climb_speed_equals_walk,
        };
        let movement = match wire.movement {
            Some(grouped) => {
                if legacy_movement != ConditionMovement::default() {
                    return Err(format!(
                        "condition `{}` cannot mix grouped `movement` block with legacy top-level movement fields",
                        wire.id
                    ));
                }
                grouped
            }
            None => legacy_movement,
        };

        let legacy_defense = ConditionDefense {
            prevent_drop_to_zero: wire.prevent_drop_to_zero,
            on_remove_condition: wire.on_remove_condition,
            mirror_duplicates: wire.mirror_duplicates,
            share_damage_with_source: wire.share_damage_with_source,
            max_source_distance_ft: wire.max_source_distance_ft,
            unique_per_source: wire.unique_per_source,
        };
        let defense = match wire.defense {
            Some(grouped) => {
                if legacy_defense != ConditionDefense::default() {
                    return Err(format!(
                        "condition `{}` cannot mix grouped `defense` block with legacy top-level defense fields",
                        wire.id
                    ));
                }
                grouped
            }
            None => legacy_defense,
        };

        let legacy_targeting = ConditionTargeting {
            blocks_verbal_spells: wire.blocks_verbal_spells,
            untargetable: wire.untargetable,
            cannot_target_others: wire.cannot_target_others,
        };
        let targeting = match wire.targeting {
            Some(grouped) => {
                if legacy_targeting != ConditionTargeting::default() {
                    return Err(format!(
                        "condition `{}` cannot mix grouped `targeting` block with legacy top-level targeting fields",
                        wire.id
                    ));
                }
                grouped
            }
            None => legacy_targeting,
        };

        Ok(Self {
            id: wire.id,
            name: wire.name,
            flags: wire.flags,
            implies: wire.implies,
            immune_conditions: wire.immune_conditions,
            immune_conditions_from_types: wire.immune_conditions_from_types,
            movement,
            defense,
            targeting,
            weapon_enchant: wire.weapon_enchant,
            modifiers: wire.modifiers,
            triggers: wire.triggers,
            duration_default: wire.duration_default,
            ends_on: wire.ends_on,
            manual: wire.manual,
            notes: wire.notes,
            todo: wire.todo,
            source: wire.source,
            description: wire.description,
        })
    }
}

impl From<ConditionDef> for ConditionDefWire {
    fn from(def: ConditionDef) -> Self {
        Self {
            id: def.id,
            name: def.name,
            flags: def.flags,
            implies: def.implies,
            immune_conditions: def.immune_conditions,
            immune_conditions_from_types: def.immune_conditions_from_types,
            movement: None,
            defense: None,
            targeting: None,
            prevent_drop_to_zero: def.defense.prevent_drop_to_zero,
            ignore_difficult_terrain: def.movement.ignore_difficult_terrain,
            speed_doubled: def.movement.speed_doubled,
            on_remove_condition: def.defense.on_remove_condition,
            blocks_verbal_spells: def.targeting.blocks_verbal_spells,
            fly_speed_ft: def.movement.fly_speed_ft,
            hover: def.movement.hover,
            size_delta: def.movement.size_delta,
            mirror_duplicates: def.defense.mirror_duplicates,
            negate_fall_damage: def.movement.negate_fall_damage,
            climb_speed_equals_walk: def.movement.climb_speed_equals_walk,
            share_damage_with_source: def.defense.share_damage_with_source,
            max_source_distance_ft: def.defense.max_source_distance_ft,
            unique_per_source: def.defense.unique_per_source,
            untargetable: def.targeting.untargetable,
            cannot_target_others: def.targeting.cannot_target_others,
            weapon_enchant: def.weapon_enchant,
            modifiers: def.modifiers,
            triggers: def.triggers,
            duration_default: def.duration_default,
            ends_on: def.ends_on,
            manual: def.manual,
            notes: def.notes,
            todo: def.todo,
            source: def.source,
            description: def.description,
        }
    }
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
    /// When true, hitting a creature with a melee attack using this weapon
    /// allows one extra melee attack per turn against a second creature within
    /// 5 ft of the first and within reach (no positive ability modifier to damage).
    #[serde(default, skip_serializing_if = "is_false")]
    pub extra_adjacent_attack: bool,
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
    /// Optional environmental terrain tag (e.g. `"underwater"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<String>,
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

    pub fn is_underwater(&self) -> bool {
        self.terrain
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("underwater"))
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
