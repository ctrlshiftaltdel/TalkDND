//! Runtime encounter state and its persisted JSON form.
//!
//! A state file is self-contained: it embeds the loaded content registry, the
//! scene it uses and every combatant's resolved creature. Step commands only
//! need `--state`, never a campaign manifest.

#![allow(clippy::too_many_arguments)]

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::content::schema::{
    AbilityName, AiAssignment, ConditionDef, Creature, CreatureKind, Duration, DurationUntil,
    EndsOn, LairActionsSpec, LegendaryResistancePolicy, Recharge, ResourceDef, Rules, SaveEndsAt,
    Scene, SceneMode, SceneTrigger, Side, Speed, ZoneSide, ZoneTag,
};
use crate::content::{ContentRegistry, ResolvedAbility};
use crate::dice::{D20Roll, DiceRng, RollMode};
use crate::space::{
    AreaShape, Facing, Footprint, GridMap, GridSpace, Position, SpaceCache, SpaceView, SpatialPose,
    SpatialProfile, TerrainVolume, VerticalState, ZoneGraph, MAX_VOLUME_HEIGHT_FT,
};

/// State file used when no `--state` is supplied.
pub const DEFAULT_STATE_FILE: &str = "combat-state.json";

/// Current persisted state schema. P1 is additive, so files written before the
/// spatial fields existed (no `schema_version`) also load as version 1.
pub const STATE_SCHEMA_VERSION: u32 = 1;

fn default_state_schema_version() -> u32 {
    STATE_SCHEMA_VERSION
}

/// Suffix appended to bare state names.
pub const STATE_SUFFIX: &str = ".state.json";

/// Reserved resource pool key for Legendary Resistance uses.
pub const LEGENDARY_RESISTANCE_RESOURCE: &str = "legendary_resistance";

/// Reserved resource pool key for Legendary Actions points/uses.
pub const LEGENDARY_ACTIONS_RESOURCE: &str = "legendary_actions";

/// A persisted encounter.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct EncounterState {
    /// Persisted state schema version. Missing in pre-P1 files.
    #[serde(default = "default_state_schema_version")]
    pub schema_version: u32,
    /// Self-contained content snapshot used by every later command.
    #[serde(default)]
    pub content: Arc<ContentRegistry>,
    /// The chosen scene, including any trigger `enabled` flags toggled at runtime.
    #[serde(default)]
    pub scene: Option<Arc<Scene>>,
    #[serde(default)]
    pub encounter_name: Option<String>,
    #[serde(default)]
    pub party_zone: Option<String>,
    #[serde(default)]
    pub combatants: Vec<CombatantState>,
    /// Indices into `combatants`, in initiative order.
    #[serde(default)]
    pub initiative: Vec<usize>,
    /// Index into `initiative` for the active combatant.
    #[serde(default)]
    pub turn: usize,
    /// Current round number, starting at 0 before initiative is rolled.
    #[serde(default)]
    pub round: u32,
    #[serde(default)]
    pub log: Vec<String>,
    /// Concentration per combatant instance name.
    #[serde(default)]
    pub concentration: BTreeMap<String, ConcentrationState>,
    /// Scene-trigger runtime (`once`, `enabled`), keyed by trigger id.
    #[serde(default)]
    pub triggers: BTreeMap<String, SceneTriggerRuntime>,
    /// Once a side has won or the fight is a draw, the recorded outcome.
    #[serde(default)]
    pub outcome: Option<CombatOutcome>,
    /// Save's `party-state.yaml`; party values are written back after each command.
    #[serde(default)]
    pub party_state: Option<std::path::PathBuf>,
    /// State-level spatial overrides and terrain. Absent in legacy saves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spatial: Option<SpatialState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) pending_command: Option<crate::reactions::PendingCommand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub casting: Option<crate::long_cast::EncounterCasting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registration: Option<crate::encounter_lifecycle::Registration>,
    /// Active persistent zones in the encounter (`docs/SPELLCASTING.md` §11.2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<ActiveZone>,
    /// Whether this encounter takes place in a boss creature's lair (`--in-lair`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub in_lair: bool,
    /// Monotonic counter incremented each time a combatant's turn ends. Used to
    /// enforce at most one Legendary Action per boss after each ended turn.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub turn_token: u64,
    /// Runtime state for Lair Actions (initiative-20 trigger & repeat tracking).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lair: Option<LairRuntimeState>,
    /// Optional-rule switches frozen at encounter creation (`new` / `quick`).
    /// Additive: omitted when all false so legacy saves remain byte-compatible.
    #[serde(default, skip_serializing_if = "EncounterOptions::is_default")]
    pub encounter_options: EncounterOptions,
    /// Per-encounter morale trigger tracking (additive; omitted when empty).
    #[serde(default, skip_serializing_if = "MoraleRuntimeState::is_empty")]
    pub morale: MoraleRuntimeState,
    #[serde(skip)]
    pub(crate) reaction_replay: Option<crate::reactions::ReactionReplay>,
    /// Unknown top-level fields from compatible extensions, preserved on save
    /// so a round-trip never silently drops data.
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, serde_json::Value>,
    /// Spatial indices derived from `scene`. Shared by every clone of the
    /// state; rebuilt after loading a state file.
    #[serde(skip)]
    space_cache: Arc<SpaceCache>,
    /// Transient: the damage being applied comes from a non-lethal melee attack.
    #[serde(skip)]
    pub nonlethal_active: bool,
    /// Transient: the current `use`/`cast` command asked for non-lethal attacks.
    #[serde(skip)]
    pub nonlethal_request: bool,
    /// Transient: the current `use`/`cast` command suppressed automatic Legendary Resistance.
    #[serde(skip)]
    pub no_legendary_resist_request: bool,
    /// Transient: the current `use`/`cast` command requested spending Legendary Resistance.
    #[serde(skip)]
    pub use_legendary_resist_request: bool,
    /// Transient: a readied response is resolving, so it cannot recursively
    /// trigger another ready action.
    #[serde(skip)]
    pub ready_in_progress: bool,
    /// Lowercased combatant names for fast `find_index` lookups. Rebuilt
    /// whenever the combatant list or its names change.
    #[serde(skip)]
    name_index: Arc<NameIndex>,
    /// Whether each combatant owns passive abilities with modifiers. Static
    /// per creature; conditions are checked separately.
    #[serde(skip)]
    static_modifier_sources: Arc<Vec<bool>>,
}

impl PartialEq for EncounterState {
    fn eq(&self, other: &Self) -> bool {
        self.content == other.content
            && self.scene == other.scene
            && self.encounter_name == other.encounter_name
            && self.party_zone == other.party_zone
            && self.combatants == other.combatants
            && self.initiative == other.initiative
            && self.turn == other.turn
            && self.round == other.round
            && self.log == other.log
            && self.concentration == other.concentration
            && self.triggers == other.triggers
            && self.outcome == other.outcome
            && self.party_state == other.party_state
            && self.schema_version == other.schema_version
            && self.spatial == other.spatial
            && self.pending_command == other.pending_command
            && self.casting == other.casting
            && self.registration == other.registration
            && self.zones == other.zones
            && self.in_lair == other.in_lair
            && self.turn_token == other.turn_token
            && self.lair == other.lair
            && self.encounter_options == other.encounter_options
            && self.morale == other.morale
            && self.extra == other.extra
    }
}

/// Optional-rule switches frozen onto an encounter when created via `new` or `quick`.
/// Additive field: omitted when all false so legacy saves stay byte-compatible
/// and `STATE_SCHEMA_VERSION` stays 1.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EncounterOptions {
    #[serde(default, skip_serializing_if = "is_false")]
    pub flanking: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub massive_damage: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub morale: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub spell_points: bool,
}

impl EncounterOptions {
    pub fn is_default(&self) -> bool {
        !self.flanking && !self.massive_damage && !self.morale && !self.spell_points
    }

    pub fn describe_enabled(&self) -> Option<String> {
        let mut names = Vec::new();
        if self.flanking {
            names.push("flanking");
        }
        if self.massive_damage {
            names.push("massive_damage");
        }
        if self.morale {
            names.push("morale");
        }
        if self.spell_points {
            names.push("spell_points");
        }
        if names.is_empty() {
            None
        } else {
            Some(names.join(", "))
        }
    }
}

/// Runtime morale bookkeeping per encounter so each trigger fires once per
/// qualifying event (additive, omitted when empty).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MoraleRuntimeState {
    /// Combatant names that already triggered `first_bloodied`.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub bloodied_checked: BTreeSet<String>,
    /// Side names that already triggered `half_side_down`.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub half_down_checked: BTreeSet<String>,
    /// Leader combatant names whose fall already triggered `leader_down`.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub leader_down_checked: BTreeSet<String>,
}

impl MoraleRuntimeState {
    pub fn is_empty(&self) -> bool {
        self.bloodied_checked.is_empty()
            && self.half_down_checked.is_empty()
            && self.leader_down_checked.is_empty()
    }
}

/// Filename of the lightweight sidecar synced by `talkdnd settings` into `<save>/combat/`.
pub const COMBAT_OPTIONS_FILE: &str = "options.yaml";

/// Sidecar `combat/options.yaml` shared between `talkdnd` and `combat-sim`
/// (Option B: keeps `combat-sim` completely decoupled from `talkdnd`).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CombatOptionsSidecar {
    /// Save-level rule hardness (`tactical` or `narrative`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardness: Option<String>,
    /// Per-scene hardness overrides (`scene_id -> tactical|narrative`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hardness_scenes: BTreeMap<String, String>,
    /// Per-encounter hardness overrides (`encounter_id -> tactical|narrative`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hardness_encounters: BTreeMap<String, String>,
    /// Save-level DMG optional rules.
    #[serde(default)]
    pub optional_rules: EncounterOptions,
}

impl CombatOptionsSidecar {
    /// Loads `options.yaml` from `path`. Missing file returns `Ok(None)`.
    pub fn load(path: &Path) -> Result<Option<Self>> {
        if !path.is_file() {
            return Ok(None);
        }
        let text = fs::read_to_string(path)
            .with_context(|| format!("failed to read combat options {}", path.display()))?;
        let parsed: Self = serde_norway::from_str(&text)
            .with_context(|| format!("failed to parse combat options {}", path.display()))?;
        Ok(Some(parsed))
    }

    /// Effective hardness tier (`encounter > scene > save default`), defaulting
    /// to `"tactical"`.
    pub fn effective_hardness(&self, scene: Option<&str>, encounter: Option<&str>) -> &str {
        if let Some(enc) = encounter {
            if let Some(tier) = self.hardness_encounters.get(enc) {
                return tier.as_str();
            }
        }
        if let Some(sc) = scene {
            if let Some(tier) = self.hardness_scenes.get(sc) {
                return tier.as_str();
            }
        }
        self.hardness.as_deref().unwrap_or("tactical")
    }

    pub fn is_default(&self) -> bool {
        self.hardness.as_deref().unwrap_or("tactical") == "tactical"
            && self.hardness_scenes.is_empty()
            && self.hardness_encounters.is_empty()
            && self.optional_rules.is_default()
    }
}

/// Persistent zone geometry (`docs/SPELLCASTING.md` §11.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ZoneGeometry {
    Area {
        shape: AreaShape,
        size_ft: i32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width_ft: Option<i32>,
    },
    Wall {
        length_ft: i32,
        height_ft: i32,
        #[serde(default)]
        ring: bool,
    },
}

/// Persistent zone origin: fixed map coordinate/zone or following a caster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ZoneOrigin {
    Fixed {
        position: Position,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        facing: Option<Facing>,
    },
    Caster {
        name: String,
    },
}

/// One active persistent zone in an encounter (`docs/SPELLCASTING.md` §11.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveZone {
    pub id: String,
    pub ability: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cast_level: Option<u32>,
    pub geometry: ZoneGeometry,
    pub origin: ZoneOrigin,
    #[serde(default)]
    pub follow_caster: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<ZoneTag>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dc: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_rounds: Option<u32>,
    #[serde(default)]
    pub concentration: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fired: BTreeMap<String, (u32, usize)>,
    #[serde(default)]
    pub created_round: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<ZoneSide>,
    #[serde(default)]
    pub anchored: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub immune: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual: Option<String>,
    /// Remaining cumulative damage before the zone vanishes (e.g. Guardian of Faith).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage_pool_remaining: Option<i32>,
    /// Accumulated end-of-turn charge stacks for `charge_dice_per_turn` zones.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub charge_stacks: u32,
}

/// Cached lowercase combatant names, parallel to `combatants`.
#[derive(Debug, Default)]
struct NameIndex {
    names: Vec<String>,
}

fn static_modifier_sources(content: &ContentRegistry, combatants: &[CombatantState]) -> Vec<bool> {
    combatants
        .iter()
        .map(|combatant| combatant.has_static_modifier_sources(content))
        .collect()
}

impl NameIndex {
    fn build(combatants: &[CombatantState]) -> Self {
        Self {
            names: combatants
                .iter()
                .map(|combatant| combatant.name.to_lowercase())
                .collect(),
        }
    }
}

/// State-level spatial overrides. All fields are optional so old saves keep
/// their current behaviour; scene-level values provide the fallback.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SpatialState {
    /// Default ceiling/terrain height for grid cells, in feet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_height_ft: Option<i32>,
    /// Solid terrain blocks used by the grid.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub terrain_volumes: Vec<TerrainVolume>,
    /// Encounter-level spatial rules override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spatial_profile: Option<SpatialProfile>,
}

impl SpatialState {
    pub fn validate(&self) -> Result<()> {
        if let Some(height) = self.cell_height_ft {
            validate_height("encounter spatial cell", height)?;
        }
        for terrain in &self.terrain_volumes {
            terrain
                .validate()
                .with_context(|| format!("terrain volume `{}`", terrain.id))?;
        }
        Ok(())
    }
}

fn validate_height(label: &str, height_ft: i32) -> Result<()> {
    if height_ft <= 0 || height_ft > MAX_VOLUME_HEIGHT_FT {
        bail!("{label} height {height_ft} ft is outside 1..={MAX_VOLUME_HEIGHT_FT} ft");
    }
    Ok(())
}

impl EncounterState {
    /// Effective spatial profile: encounter override, then scene override, then
    /// rules data, then the ruleset default. A missing/unknown ruleset uses the
    /// project default (2024).
    pub fn effective_spatial_profile(&self) -> SpatialProfile {
        if let Some(profile) = self
            .spatial
            .as_ref()
            .and_then(|spatial| spatial.spatial_profile.as_ref())
        {
            return *profile;
        }
        if let Some(profile) = self
            .scene
            .as_deref()
            .and_then(|scene| scene.spatial_profile.as_ref())
        {
            return *profile;
        }
        if let Some(profile) = self.rules().spatial_profile.as_ref() {
            return *profile;
        }
        SpatialProfile::for_ruleset(Some(&self.content.ruleset))
    }

    /// Validates every P1 spatial field in the state file.
    pub fn validate_spatial(&self) -> Result<()> {
        if let Some(scene) = self.scene.as_deref() {
            if let Some(height) = scene.cell_height_ft {
                validate_height(&format!("scene `{}` cell", scene.id), height)?;
            }
            for terrain in &scene.terrain_volumes {
                terrain.validate().with_context(|| {
                    format!("scene `{}` terrain volume `{}`", scene.id, terrain.id)
                })?;
            }
            if let Some(grid) = scene.grid.as_ref() {
                for (symbol, cell) in &grid.legend {
                    if let Some(height) = cell.height_ft {
                        validate_height(
                            &format!("scene `{}` grid cell `{symbol}`", scene.id),
                            height,
                        )?;
                    }
                }
            }
        }
        if let Some(spatial) = self.spatial.as_ref() {
            spatial.validate().context("encounter spatial state")?;
        }
        for combatant in &self.combatants {
            if let Some(pose) = combatant.pose.as_ref() {
                pose.validate()
                    .with_context(|| format!("combatant `{}` pose", combatant.name))?;
            }
            if let Some(vertical) = combatant.vertical.as_ref() {
                vertical
                    .validate()
                    .with_context(|| format!("combatant `{}` vertical state", combatant.name))?;
            }
            if let Some(footprint) = combatant.footprint.as_ref() {
                footprint
                    .validate()
                    .with_context(|| format!("combatant `{}` footprint", combatant.name))?;
            }
        }
        Ok(())
    }
}

/// Runtime state for encounter/scene Lair Actions.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LairRuntimeState {
    /// Effective lair actions spec (encounter override, or copied from scene).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<LairActionsSpec>,
    /// Most recently executed lair action ability id (for `no_consecutive_repeat`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_action_id: Option<String>,
    /// Round number in which a lair action was already executed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triggered_round: Option<u32>,
    /// Round number for which a lair action window was opened by initiative crossing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_round: Option<u32>,
    /// Round number in which the lair action readiness notice was already emitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noticed_round: Option<u32>,
}

/// Concentration bookkeeping for one caster.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ConcentrationState {
    #[serde(default)]
    pub ability: Option<String>,
    #[serde(default)]
    pub round: u32,
    /// Effective spell slot level paid when concentration began. Additive:
    /// absent for legacy states and for non-spell ability use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cast_level: Option<u32>,
    /// Combatant names that succeeded on a saving throw against this casting
    /// when `sustained_action.immune_on_save_success` is enabled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub immune_targets: Vec<String>,
}

/// Runtime state for a scene trigger.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SceneTriggerRuntime {
    #[serde(default)]
    pub fired: bool,
    #[serde(default)]
    pub enabled: bool,
}

/// Combat result once at most one side remains active.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CombatOutcome {
    Winner(String),
    Draw,
}

impl fmt::Display for CombatOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Winner(side) => write!(f, "{side} wins"),
            Self::Draw => f.write_str("draw"),
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero_i32(value: &i32) -> bool {
    *value == 0
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

fn is_zero_u64(value: &u64) -> bool {
    *value == 0
}

/// The structured circumstance a Ready action watches. The free-text
/// description is for the audit log; this kind lets automatic triggers match
/// deterministically without parsing prose.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReadyTrigger {
    /// Only the explicit `trigger` command fires it.
    #[default]
    Manual,
    /// An enemy moves from outside to inside the response's reach/range.
    EnterReach,
    /// An enemy attacks.
    Attacked,
    /// An enemy uses an ability or spell.
    Ability,
    /// An enemy starts its turn.
    TurnStart,
}

impl ReadyTrigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::EnterReach => "enter_reach",
            Self::Attacked => "attacked",
            Self::Ability => "ability",
            Self::TurnStart => "turn_start",
        }
    }
}

/// The response a Ready action executes when it triggers. Every variant is
/// resolved through the normal engine action paths; none teleports or bypasses
/// target/range validation.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReadyResponse {
    Attack {
        attack: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
    },
    Unarmed {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
    },
    Ability {
        ability: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
    },
    Move {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cell: Option<[i32; 2]>,
    },
}

/// One prepared response. Additive state: old combat states omit it and load
/// with no ready action, and `STATE_SCHEMA_VERSION` stays 1.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReadyState {
    pub trigger: ReadyTrigger,
    pub description: String,
    pub response: ReadyResponse,
    #[serde(default)]
    pub set_round: u32,
    /// Round in which the holder's next turn starts. `start_turn` is the
    /// authoritative expiry; this field lets an out-of-band turn change fail
    /// closed instead of letting a stale ready fire.
    #[serde(default)]
    pub expires_round: u32,
}

/// A combatant: the resolved creature plus mutable runtime state.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CombatantState {
    /// Resolved creature data, embedded so the state file is self-contained.
    pub creature: Arc<Creature>,
    /// Instance name, unique within the encounter.
    pub name: String,
    pub side: Side,
    pub max_hp: i32,
    /// Cumulative reduction to HP maximum (e.g. Harm). Additive: omitted when 0.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub max_hp_reduction: i32,
    pub hp: i32,
    #[serde(default)]
    pub temp_hp: i32,
    pub zone: String,
    /// Exact position. `None` in older state files means the display zone alone.
    #[serde(default)]
    pub pos: Option<Position>,
    /// Explicit 3D pose. `None` means the legacy `pos` representation applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pose: Option<SpatialPose>,
    /// Flight/altitude state. `None` means grounded at 0 ft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical: Option<VerticalState>,
    /// Footprint override for legacy positions. `None` derives from size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footprint: Option<Footprint>,
    #[serde(default)]
    pub conditions: Vec<ActiveCondition>,
    /// Exhaustion level 1-6. Zero means none. Additive: old states omit it
    /// and load with no exhaustion.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub exhaustion_level: u32,
    #[serde(default)]
    pub resources: BTreeMap<String, ResourceState>,
    #[serde(default)]
    pub death_saves: DeathSaves,
    #[serde(default)]
    pub action_used: bool,
    #[serde(default)]
    pub bonus_action_used: bool,
    /// Round in which the reaction was spent. Cleared at the start of this
    /// combatant's next turn, regardless of the current round number.
    #[serde(default)]
    pub reaction_round: Option<u32>,
    #[serde(default)]
    pub speed_left: i32,
    /// Once-per-turn/round keys mapped to the round in which they were used.
    #[serde(default)]
    pub once_used: BTreeMap<String, u32>,
    #[serde(default)]
    pub ai: Option<AiAssignment>,
    #[serde(default)]
    pub initiative_total: Option<i32>,
    #[serde(default)]
    pub dormant: bool,
    /// Whether an AI opening ability has already been considered on turn one.
    #[serde(default)]
    pub opening_used: bool,
    /// Dead flag used for creatures without a configured dead condition.
    #[serde(default)]
    pub dead: bool,
    /// Knocked out by a non-lethal melee blow (2024 "Knocking Out a Creature"):
    /// Unconscious and stable instead of dying/dead.
    #[serde(default)]
    pub knocked_out: bool,
    /// Structured Ready action. Additive: old states omit it and load with no
    /// ready, and the field is skipped when empty so old files stay stable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<ReadyState>,
    /// Turn token of the most recent turn after which this combatant used a
    /// Legendary Action. Additive: omitted in legacy states.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legendary_after_turn_token: Option<u64>,
}

impl CombatantState {
    pub fn display_name(&self) -> &str {
        &self.name
    }

    /// Exact position, falling back to the display zone for older state files.
    pub fn position(&self) -> Position {
        self.pos.clone().unwrap_or_else(|| Position::Zone {
            zone: self.zone.clone(),
        })
    }

    /// Borrowed position for hot spatial lookups. Only legacy state files
    /// without `pos` need to build a temporary zone position.
    pub fn position_ref(&self) -> Cow<'_, Position> {
        match &self.pos {
            Some(position) => Cow::Borrowed(position),
            None => Cow::Owned(Position::Zone {
                zone: self.zone.clone(),
            }),
        }
    }

    pub fn cell(&self) -> Option<[i32; 2]> {
        match &self.pos {
            Some(Position::Cell { x, y }) => Some([*x, *y]),
            _ => None,
        }
    }

    /// Explicit pose when present; otherwise derives a ground pose from a
    /// legacy 2D cell. Old zones return `None` and keep using zone queries.
    pub fn spatial_pose(&self) -> Option<SpatialPose> {
        if let Some(pose) = self.pose {
            return Some(pose);
        }
        let mut pose = SpatialPose::from_position(&self.position(), self.creature.size())?;
        if let Some(vertical) = self.vertical {
            pose.cell.z = vertical.altitude_ft;
        }
        if let Some(footprint) = self.footprint {
            pose.footprint = footprint;
        }
        Some(pose)
    }

    /// Stored vertical state, defaulting to grounded at 0 ft.
    pub fn vertical_state(&self) -> VerticalState {
        self.vertical.unwrap_or_default()
    }

    /// Explicit or size-derived footprint.
    pub fn spatial_footprint(&self) -> Footprint {
        self.pose
            .map(|pose| pose.footprint)
            .or(self.footprint)
            .unwrap_or_else(|| Footprint::for_size(self.creature.size()))
    }

    pub fn set_cell(&mut self, x: i32, y: i32, zone: impl Into<String>) {
        self.pos = Some(Position::Cell { x, y });
        self.zone = zone.into();
    }

    pub fn set_zone(&mut self, zone: impl Into<String>) {
        let zone = zone.into();
        self.pos = Some(Position::Zone { zone: zone.clone() });
        self.zone = zone;
    }

    pub fn creature_id(&self) -> &str {
        &self.creature.id
    }

    pub fn tags(&self) -> &[String] {
        self.creature.tags.as_deref().unwrap_or(&[])
    }

    pub fn kind(&self) -> CreatureKind {
        self.creature.kind()
    }

    pub fn is_pc(&self) -> bool {
        self.kind() == CreatureKind::Pc
    }

    /// PCs and party-side companion NPCs fall unconscious and make death saves.
    pub fn makes_death_saves(&self) -> bool {
        self.is_pc() || (self.kind() == CreatureKind::Npc && self.side.as_str() == "party")
    }

    pub fn is_dead(&self) -> bool {
        self.dead || self.death_saves.dead
    }

    /// Configured Legendary Resistance trigger policy for this combatant.
    pub fn legendary_resistance_policy(&self) -> LegendaryResistancePolicy {
        self.creature
            .legendary_resistance
            .as_ref()
            .map(|spec| spec.auto_use)
            .unwrap_or_default()
    }

    /// A member counts as active when it is awake, alive and not dormant.
    pub fn is_active(&self) -> bool {
        !self.dormant && self.hp > 0 && !self.is_dead()
    }

    pub fn is_dying(&self) -> bool {
        self.makes_death_saves() && self.hp <= 0 && !self.is_dead() && !self.death_saves.stable
    }

    pub fn has_condition(&self, content: &ContentRegistry, condition: &str) -> bool {
        // Exhaustion is stored as an additive level field so old states load
        // without a schema bump; the level is the source of truth even if the
        // display marker was lost.
        if self.exhaustion_level > 0 {
            let exhaustion = content.rules.exhaustion.as_ref();
            let id = exhaustion
                .map(|rules| rules.condition_id())
                .unwrap_or("exhaustion");
            if id.eq_ignore_ascii_case(condition) {
                return true;
            }
        }
        if self.conditions.is_empty() {
            return false;
        }
        let mut stack: Vec<&str> = self
            .conditions
            .iter()
            .map(|active| active.condition.as_str())
            .collect();
        let mut seen: Vec<&str> = Vec::with_capacity(stack.len());
        while let Some(id) = stack.pop() {
            if seen.iter().any(|known| known.eq_ignore_ascii_case(id)) {
                continue;
            }
            if id.eq_ignore_ascii_case(condition) {
                return true;
            }
            seen.push(id);
            if let Some(def) = content.conditions.get(id) {
                stack.extend(def.implies.iter().map(String::as_str));
            }
        }
        false
    }

    /// Whether a passive ability on the creature declares modifiers.
    pub fn has_static_modifier_sources(&self, content: &ContentRegistry) -> bool {
        use crate::content::schema::AbilityEntry;
        let actions = self.creature.actions.as_deref().unwrap_or(&[]);
        let features = self.creature.features.as_deref().unwrap_or(&[]);
        for entry in actions.iter().chain(features.iter()) {
            let ability = match entry {
                AbilityEntry::Inline(ability) => ability,
                AbilityEntry::Ref(reference) => {
                    let Some(ability) = content.abilities.get(&reference.reference) else {
                        continue;
                    };
                    ability
                }
            };
            if ability.activation == crate::content::schema::Activation::Passive
                && !ability.modifiers.is_empty()
            {
                return true;
            }
        }
        false
    }

    pub fn is_immune_to_condition(&self, condition: &str) -> bool {
        self.creature
            .condition_immunities
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|immune| immune.eq_ignore_ascii_case(condition))
    }

    pub fn ability_modifier(&self, ability: AbilityName) -> i32 {
        self.creature.ability_modifier(ability)
    }

    /// Saving throw bonus: explicit save value when present, otherwise the
    /// ability modifier.
    pub fn save_bonus(&self, ability: AbilityName) -> i32 {
        self.creature
            .saves
            .as_ref()
            .and_then(|saves| saves.get(ability.as_str()))
            .copied()
            .unwrap_or_else(|| self.creature.ability_modifier(ability))
    }

    /// Skill bonus: explicit skill value when present, otherwise the plain
    /// ability modifier for an ability name.
    pub fn skill_bonus(&self, skill: &str) -> i32 {
        self.creature
            .skills
            .as_ref()
            .and_then(|skills| {
                skills
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(skill))
                    .map(|(_, bonus)| *bonus)
            })
            .unwrap_or_else(|| {
                ability_from_text(skill)
                    .or_else(|| skill_ability(skill))
                    .map(|ability| self.creature.ability_modifier(ability))
                    .unwrap_or(0)
            })
    }

    /// Base walking speed before condition modifiers.
    pub fn base_speed(&self) -> i32 {
        let Speed { walk, .. } = self.creature.speed();
        walk.max(0)
    }

    /// The round argument is retained for existing callers. Availability
    /// follows this combatant's turns rather than the global round.
    pub fn has_reaction(&self, _round: u32) -> bool {
        !self.is_dead() && self.reaction_round.is_none()
    }

    pub fn resource(&self, id: &str) -> Option<&ResourceState> {
        self.resources.get(id)
    }

    pub fn resource_mut(&mut self, id: &str) -> Option<&mut ResourceState> {
        self.resources.get_mut(id)
    }

    /// Resolves an owned ability reference (`actions` then `features`).
    pub fn find_owned_ability(
        &self,
        content: &ContentRegistry,
        query: &str,
    ) -> Result<ResolvedAbility> {
        find_creature_ability(&self.creature, content, query)
    }

    /// All owned abilities, resolved with their entry params.
    pub fn owned_abilities(&self, content: &ContentRegistry) -> Result<Vec<ResolvedAbility>> {
        let mut entries = Vec::new();
        if let Some(actions) = &self.creature.actions {
            entries.extend(actions.iter());
        }
        if let Some(features) = &self.creature.features {
            entries.extend(features.iter());
        }
        entries
            .into_iter()
            .map(|entry| content.resolve_ability(entry))
            .collect()
    }

    pub fn find_attack(&self, query: &str) -> Result<&crate::content::schema::Attack> {
        let needle = query.trim().to_ascii_lowercase();
        let attacks = self.creature.attacks.as_deref().unwrap_or(&[]);
        if let Some(attack) = attacks.iter().find(|attack| {
            attack.id.eq_ignore_ascii_case(&needle)
                || attack.display_name().eq_ignore_ascii_case(&needle)
        }) {
            return Ok(attack);
        }
        let matches: Vec<&crate::content::schema::Attack> = attacks
            .iter()
            .filter(|attack| {
                attack.id.to_ascii_lowercase().starts_with(&needle)
                    || attack
                        .display_name()
                        .to_ascii_lowercase()
                        .starts_with(&needle)
            })
            .collect();
        match matches.as_slice() {
            [attack] => Ok(attack),
            [] => bail!("creature `{}` has no attack matching `{query}`", self.name),
            _ => bail!(
                "attack `{query}` is ambiguous on `{}`; matches: {}",
                self.name,
                matches
                    .iter()
                    .map(|attack| attack.id.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

fn name_matches(lower_name: &str, needle: &str, prefix: bool) -> bool {
    if needle.is_ascii() {
        if prefix {
            lower_name
                .as_bytes()
                .get(..needle.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(needle.as_bytes()))
        } else {
            lower_name.len() == needle.len() && lower_name.eq_ignore_ascii_case(needle)
        }
    } else {
        let needle = needle.to_lowercase();
        if prefix {
            lower_name.starts_with(&needle)
        } else {
            lower_name == needle
        }
    }
}

pub fn find_creature_ability(
    creature: &Creature,
    content: &ContentRegistry,
    query: &str,
) -> Result<ResolvedAbility> {
    let entries = creature
        .actions
        .iter()
        .flatten()
        .chain(creature.features.iter().flatten());
    let mut matches = Vec::new();
    for entry in entries {
        let resolved = content.resolve_ability(entry)?;
        if ability_matches(&resolved, query) {
            matches.push(resolved);
        }
    }
    match matches.len() {
        1 => Ok(matches.remove(0)),
        0 => bail!(
            "creature `{}` has no ability matching `{query}`",
            creature.display_name()
        ),
        _ => bail!(
            "ability `{query}` is ambiguous on `{}`; matches: {}",
            creature.display_name(),
            matches
                .iter()
                .map(|resolved| resolved.ability.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn ability_matches(resolved: &ResolvedAbility, query: &str) -> bool {
    let needle = query.trim().to_ascii_lowercase();
    let id = &resolved.ability.id;
    let name = resolved.ability.display_name();
    id.eq_ignore_ascii_case(&needle)
        || name.eq_ignore_ascii_case(&needle)
        || id.to_ascii_lowercase().starts_with(&needle)
        || name.to_ascii_lowercase().starts_with(&needle)
}

pub fn ability_from_text(text: &str) -> Option<AbilityName> {
    match text.trim().to_ascii_lowercase().as_str() {
        "str" | "strength" => Some(AbilityName::Str),
        "dex" | "dexterity" => Some(AbilityName::Dex),
        "con" | "constitution" => Some(AbilityName::Con),
        "int" | "intelligence" => Some(AbilityName::Int),
        "wis" | "wisdom" => Some(AbilityName::Wis),
        "cha" | "charisma" => Some(AbilityName::Cha),
        _ => None,
    }
}

/// A named resource pool.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ResourceState {
    pub current: i32,
    pub max: i32,
    pub recharge: crate::content::schema::Recharge,
    #[serde(default)]
    pub short_rest_regain: Option<i32>,
}

impl ResourceState {
    pub fn from_def(def: &ResourceDef) -> Self {
        Self {
            current: def.max,
            max: def.max,
            recharge: def.recharge.clone(),
            short_rest_regain: def.short_rest_regain,
        }
    }

    pub fn is_full(&self) -> bool {
        self.current >= self.max
    }

    pub fn restore(&mut self, amount: i32) {
        self.current = (self.current + amount.max(0)).min(self.max);
    }

    pub(crate) fn restore_after_long_rest(&mut self, id: &str, edition: &str) {
        if id == "hit-dice" && edition != "2024" {
            self.restore((self.max / 2).max(1));
        } else {
            self.current = self.max;
        }
    }
}

/// Why a condition is currently active.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ActiveCondition {
    pub condition: String,
    #[serde(default)]
    pub source: Option<String>,
    /// Creature this instance is linked to (for `linked_*` predicates).
    #[serde(default)]
    pub linked: Option<String>,
    #[serde(default)]
    pub duration: Option<ActiveDuration>,
    #[serde(default)]
    pub save_ends: Option<ActiveSaveEnds>,
    #[serde(default)]
    pub ends_on: Vec<EndsOn>,
    /// Ability/attack id that created this instance.
    #[serde(default)]
    pub created_by: Option<String>,
    /// Effective spell slot level paid for this instance. Additive: absent for
    /// legacy states, cantrips, and non-spell abilities.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cast_level: Option<u32>,
    #[serde(default)]
    pub concentration: bool,
    #[serde(default)]
    pub applied_round: u32,
    #[serde(default)]
    pub notes: Option<String>,
}

/// Runtime form of a content duration.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActiveDuration {
    /// Ends after `remaining` end-of-turn events of the affected creature.
    Rounds {
        remaining: u32,
    },
    /// Same as rounds, but measured in 10-round minutes.
    Minutes {
        remaining: u32,
    },
    Permanent,
    /// Ends at the named phase of `subject`'s next turn.
    Until {
        until: DurationUntil,
        subject: String,
        end_round: u32,
    },
}

impl ActiveDuration {
    pub fn describe(&self) -> String {
        match self {
            Self::Rounds { remaining } => format!("{remaining}r"),
            Self::Minutes { remaining } => format!("{}m", remaining.div_ceil(10)),
            Self::Permanent => "permanent".to_string(),
            Self::Until { until, subject, .. } => match until {
                DurationUntil::StartOfSourceNextTurn => {
                    format!("until {subject} starts next turn")
                }
                DurationUntil::EndOfSourceNextTurn => {
                    format!("until {subject} ends next turn")
                }
                DurationUntil::EndOfTargetNextTurn => {
                    format!("until {subject} ends next turn")
                }
            },
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ActiveSaveEnds {
    pub ability: AbilityName,
    pub dc: i32,
    pub at: SaveEndsAt,
}

/// Death-saving-throw progress.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DeathSaves {
    #[serde(default)]
    pub successes: u8,
    #[serde(default)]
    pub failures: u8,
    #[serde(default)]
    pub stable: bool,
    #[serde(default)]
    pub dead: bool,
}

/// Description of an `--add` member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddSpec {
    pub creature: String,
    pub count: u32,
    pub zone: Option<String>,
}

impl AddSpec {
    /// Parses `id`, `id:count`, `id@zone` or `id:count@zone`.
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        if text.is_empty() {
            bail!("empty --add value");
        }
        let (head, zone) = match text.rsplit_once('@') {
            Some((head, zone)) => {
                if head.is_empty() {
                    bail!("`{text}` has no creature id before `@`");
                }
                if zone.trim().is_empty() {
                    bail!("`{text}` has an empty zone after `@`");
                }
                (head, Some(zone.trim().to_string()))
            }
            None => (text, None),
        };
        let (creature, count) = match head.rsplit_once(':') {
            Some((creature, suffix))
                if !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit()) =>
            {
                let count: u32 = suffix
                    .parse()
                    .with_context(|| format!("invalid count `{suffix}` in `{text}`"))?;
                if count == 0 {
                    bail!("count must be at least 1 in `{text}`");
                }
                (creature, count)
            }
            _ => (head, 1),
        };
        if creature.is_empty() {
            bail!("`{text}` has no creature id");
        }
        Ok(Self {
            creature: creature.to_string(),
            count,
            zone,
        })
    }
}

/// Failure to resolve a combatant name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupError {
    NotFound {
        query: String,
    },
    Ambiguous {
        query: String,
        candidates: Vec<String>,
    },
}

impl fmt::Display for LookupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound { query } => write!(f, "no combatant matches `{query}`"),
            Self::Ambiguous { query, candidates } => write!(
                f,
                "combatant name `{query}` is ambiguous; matches: {}",
                candidates.join(", ")
            ),
        }
    }
}

impl std::error::Error for LookupError {}

/// Options for `new --encounter`.
#[derive(Debug, Clone, Default)]
pub struct NewEncounter {
    pub encounter: String,
    pub party: Vec<String>,
    pub party_zone: Option<String>,
    pub adds: Vec<AddSpec>,
    pub in_lair: bool,
}

impl EncounterState {
    /// Builds a state from an encounter id in `content`.
    pub fn from_encounter(content: ContentRegistry, options: &NewEncounter) -> Result<Self> {
        Self::from_encounter_shared(Arc::new(content), options)
    }

    /// Builds a state from an encounter using content shared with a simulation
    /// template. Clones of the state then only clone the `Arc`.
    pub fn from_encounter_shared(
        content: Arc<ContentRegistry>,
        options: &NewEncounter,
    ) -> Result<Self> {
        let encounter = content
            .encounters
            .get(&options.encounter)
            .cloned()
            .ok_or_else(|| anyhow!("unknown encounter `{}`", options.encounter))?;
        let scene = content
            .scenes
            .get(&encounter.scene)
            .cloned()
            .ok_or_else(|| {
                anyhow!(
                    "encounter `{}` references unknown scene `{}`",
                    encounter.id,
                    encounter.scene
                )
            })?;
        let grid = if scene.mode == SceneMode::Grid {
            Some(
                GridMap::parse(&scene)
                    .ok_or_else(|| anyhow!("scene `{}` has no usable grid", scene.id))?,
            )
        } else {
            None
        };
        let mut placement = Placement {
            mode: scene.mode,
            grid,
            occupied: BTreeSet::new(),
        };
        let party_zone = options
            .party_zone
            .clone()
            .or_else(|| encounter.party_zone.clone())
            .or_else(|| scene.zones.first().map(|zone| zone.id.clone()))
            .or_else(|| {
                placement
                    .grid
                    .as_ref()
                    .and_then(|grid| grid.zone_ids().into_iter().next())
            })
            .unwrap_or_default();
        if !placement.known_zone(&scene, &party_zone) {
            bail!(
                "unknown party zone `{party_zone}` (known zones: {})",
                zone_list(&scene, placement.grid.as_ref())
            );
        }

        let mut placement_log = Vec::new();
        let mut combatants = Vec::new();
        for member in &encounter.members {
            if member.count() == 0 {
                bail!("encounter member `{}` has count 0", member.creature);
            }
            let creature = content
                .resolve_creature(&member.creature)
                .with_context(|| format!("encounter member `{}`", member.creature))?;
            let request = member_request(scene.mode, member.pos, member.zone.clone(), &party_zone);
            if !placement.request_known(&scene, &request) {
                bail!(
                    "encounter member `{}` uses unknown zone `{}` (known zones: {})",
                    creature.display_name(),
                    request.describe(),
                    zone_list(&scene, placement.grid.as_ref())
                );
            }
            let side = member.side.clone().unwrap_or_else(|| creature.side());
            let dormant = member
                .dormant
                .unwrap_or_else(|| creature.dormant.unwrap_or(false));
            let ai = member.ai.clone().or_else(|| creature.ai.clone());
            let base_name = member
                .name
                .clone()
                .unwrap_or_else(|| creature.display_name().to_string());
            append_instances(
                &mut combatants,
                &mut placement,
                &scene,
                creature,
                &base_name,
                member.count(),
                &request,
                side,
                dormant,
                ai,
                options.in_lair,
                &mut placement_log,
                "encounter member",
            )?;
        }

        let mut party_creatures = Vec::new();
        for id in &options.party {
            let creature = content
                .resolve_creature(id)
                .with_context(|| format!("party member `{id}`"))?;
            party_creatures.push(creature);
        }
        let party_request = PlaceRequest::Zone(party_zone.clone());
        for creature in party_creatures {
            let base_name = creature.display_name().to_string();
            let ai = creature.ai.clone();
            append_instances(
                &mut combatants,
                &mut placement,
                &scene,
                creature,
                &base_name,
                1,
                &party_request,
                Side::new("party"),
                false,
                ai,
                options.in_lair,
                &mut placement_log,
                "party member",
            )?;
        }

        for add in &options.adds {
            let creature = content
                .resolve_creature(&add.creature)
                .with_context(|| format!("--add `{}`", add.creature))?;
            let zone = add.zone.clone().unwrap_or_else(|| party_zone.clone());
            let request = PlaceRequest::Zone(zone);
            if !placement.request_known(&scene, &request) {
                bail!(
                    "--add `{}` uses unknown zone `{}` (known zones: {})",
                    add.creature,
                    request.describe(),
                    zone_list(&scene, placement.grid.as_ref())
                );
            }
            let base_name = creature.display_name().to_string();
            let side = creature.side();
            let dormant = creature.dormant.unwrap_or(false);
            let ai = creature.ai.clone();
            append_instances(
                &mut combatants,
                &mut placement,
                &scene,
                creature,
                &base_name,
                add.count,
                &request,
                side,
                dormant,
                ai,
                options.in_lair,
                &mut placement_log,
                "--add",
            )?;
        }

        if combatants.is_empty() {
            bail!("encounter `{}` has no combatants", encounter.id);
        }
        uniquify_names(&mut combatants);

        let space_cache = Arc::new(SpaceCache::build(Some(&scene)));
        let name_index = Arc::new(NameIndex::build(&combatants));
        let static_modifier_sources = Arc::new(static_modifier_sources(&content, &combatants));
        let scene = Arc::new(scene);
        let lair_spec = encounter
            .lair_actions
            .clone()
            .or_else(|| scene.lair_actions.clone());
        let lair = lair_spec.map(|spec| LairRuntimeState {
            spec: Some(spec),
            last_action_id: None,
            triggered_round: None,
            pending_round: None,
            noticed_round: None,
        });
        let mut state = Self {
            schema_version: STATE_SCHEMA_VERSION,
            content,
            scene: Some(scene.clone()),
            encounter_name: Some(
                encounter
                    .name
                    .clone()
                    .unwrap_or_else(|| encounter.id.clone()),
            ),
            party_zone: Some(party_zone),
            combatants,
            initiative: Vec::new(),
            turn: 0,
            round: 0,
            log: placement_log,
            concentration: BTreeMap::new(),
            triggers: scene_trigger_runtime(&scene),
            outcome: None,
            party_state: None,
            spatial: None,
            extra: BTreeMap::new(),
            space_cache,
            name_index,
            static_modifier_sources,
            nonlethal_active: false,
            nonlethal_request: false,
            no_legendary_resist_request: false,
            use_legendary_resist_request: false,
            ready_in_progress: false,
            pending_command: None,
            casting: None,
            registration: None,
            zones: Vec::new(),
            in_lair: options.in_lair,
            turn_token: 0,
            lair,
            encounter_options: EncounterOptions::default(),
            morale: MoraleRuntimeState::default(),
            reaction_replay: None,
        };
        state.refresh_initial_conditions()?;
        state.log.push(format!(
            "Created {} with {} combatants",
            state.encounter_name.as_deref().unwrap_or("encounter"),
            state.combatants.len()
        ));
        Ok(state)
    }

    /// Applies each creature's initial condition ids (after content is known).
    fn refresh_initial_conditions(&mut self) -> Result<()> {
        for index in 0..self.combatants.len() {
            self.apply_initial_conditions(index)?;
        }
        Ok(())
    }

    /// Applies one combatant's creature-defined initial conditions. Used when
    /// building an encounter and when adding a combatant to a live fight.
    fn apply_initial_conditions(&mut self, index: usize) -> Result<()> {
        let ids = self.combatants[index]
            .creature
            .conditions
            .clone()
            .unwrap_or_default();
        for id in ids {
            if self.combatants[index].is_immune_to_condition(&id) {
                continue;
            }
            let duration = self
                .content
                .conditions
                .get(&id)
                .and_then(|condition| condition.duration_default.clone());
            let name = self.combatants[index].name.clone();
            let round = self.round;
            self.combatants[index].conditions.push(ActiveCondition {
                condition: id,
                source: None,
                linked: None,
                duration: duration.map(|duration| active_duration(&duration, &name, round)),
                save_ends: None,
                ends_on: Vec::new(),
                created_by: None,
                cast_level: None,
                concentration: false,
                applied_round: round,
                notes: None,
            });
        }
        Ok(())
    }

    /// Adds new combatants to an encounter that already exists (`add`).
    ///
    /// Existing combatants are never touched: their HP, resources, conditions,
    /// action counters, positions, initiative and the log lines so far stay
    /// exactly as they are. New combatants join awake and, once initiative has
    /// been rolled, enter the order by total (rolled per combatant, or the
    /// explicit `initiative` value). A combatant inserted at or before the
    /// current turn position does not act in the running round; it first acts
    /// when the order wraps around. With no initiative order yet the
    /// combatants are only added; `init` rolls for everyone later. Adding to
    /// an ended encounter (`outcome` set) is refused.
    ///
    /// Returns the indices of the new combatants.
    pub fn add_combatants(
        &mut self,
        adds: &[AddSpec],
        side: Option<&str>,
        initiative: Option<i32>,
        rng: &mut dyn DiceRng,
        log: &mut Vec<String>,
    ) -> Result<Vec<usize>> {
        if initiative.is_some() && self.initiative.is_empty() {
            bail!(
                "--initiative needs an initiative order; run `init` first (it rolls for every combatant, added ones included)"
            );
        }
        if let Some(outcome) = &self.outcome {
            bail!("the encounter has ended ({outcome}); adding combatants needs a new encounter");
        }
        let scene = self
            .scene
            .as_ref()
            .ok_or_else(|| anyhow!("state has no scene; cannot place new combatants"))?
            .clone();
        let mut placement = Placement {
            mode: scene.mode,
            grid: if scene.mode == SceneMode::Grid {
                Some(
                    GridMap::parse(&scene)
                        .ok_or_else(|| anyhow!("scene `{}` has no usable grid", scene.id))?,
                )
            } else {
                None
            },
            occupied: self
                .combatants
                .iter()
                .filter_map(|combatant| combatant.cell().map(|[x, y]| (x, y)))
                .collect(),
        };
        let side = match side {
            Some(text) => {
                let text = text.trim().to_ascii_lowercase();
                if text.is_empty()
                    || !text.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_'
                    })
                {
                    bail!("invalid side `{text}`: use one word like `party` or `enemy`");
                }
                Some(Side::new(text))
            }
            None => None,
        };

        let running = !self.initiative.is_empty();
        let mut new_indices = Vec::new();
        for add in adds {
            let creature = self
                .content
                .resolve_creature(&add.creature)
                .with_context(|| format!("add `{}`", add.creature))?;
            let creature_id = creature.id.clone();
            let zone = add
                .zone
                .clone()
                .unwrap_or_else(|| self.party_zone.clone().unwrap_or_default());
            let request = PlaceRequest::Zone(zone);
            if !placement.request_known(&scene, &request) {
                bail!(
                    "add `{}` uses unknown zone `{}` (known zones: {})",
                    add.creature,
                    request.describe(),
                    zone_list(&scene, placement.grid.as_ref())
                );
            }
            let base_name = creature.display_name().to_string();
            let side = side.clone().unwrap_or_else(|| creature.side());
            let ai = creature.ai.clone();
            let before = self.combatants.len();
            append_instances(
                &mut self.combatants,
                &mut placement,
                &scene,
                creature,
                &base_name,
                add.count,
                &request,
                side,
                false,
                ai,
                self.in_lair,
                log,
                "add",
            )?;
            for index in before..self.combatants.len() {
                self.apply_initial_conditions(index)?;
                log.push(format!(
                    "Added {} ({} {}) at {}",
                    self.combatants[index].name,
                    self.combatants[index].side.as_str(),
                    creature_id,
                    self.combatants[index].zone
                ));
                new_indices.push(index);
            }
        }

        if running {
            for &index in &new_indices {
                let (total, line) = match initiative {
                    Some(total) => (
                        total,
                        format!("Initiative {}: {total} (set)", self.combatants[index].name),
                    ),
                    None => {
                        let roll = D20Roll::roll(
                            self.combatants[index].creature.init_bonus(),
                            RollMode::Normal,
                            rng,
                        );
                        (
                            roll.total,
                            format!(
                                "Initiative {}: {} (rolled)",
                                self.combatants[index].name,
                                roll.text()
                            ),
                        )
                    }
                };
                self.combatants[index].initiative_total = Some(total);
                log.push(line);
                if self.insert_into_initiative(index) {
                    log.push(format!(
                        "{} joins before the current turn: no action in round {}",
                        self.combatants[index].name, self.round
                    ));
                }
            }
        }
        self.rebuild_caches();
        Ok(new_indices)
    }

    /// Inserts a combatant into the live initiative order, mirroring the
    /// engine's `activate` semantics: higher totals first, ties after the
    /// combatants already in the order. Returns whether the combatant was
    /// inserted at or before the current turn position and therefore waits
    /// until the order wraps around before its first turn.
    fn insert_into_initiative(&mut self, index: usize) -> bool {
        if self.initiative.is_empty() {
            self.initiative.push(index);
            return false;
        }
        let total = self.combatants[index].initiative_total.unwrap_or(0);
        let position = self
            .initiative
            .iter()
            .position(|candidate| {
                let other = self.combatants[*candidate].initiative_total.unwrap_or(0);
                total > other
            })
            .unwrap_or(self.initiative.len());
        self.initiative.insert(position, index);
        let waits = position <= self.turn;
        if waits {
            self.turn = self.turn.saturating_add(1);
        }
        if self.turn >= self.initiative.len() {
            self.turn = self.initiative.len().saturating_sub(1);
        }
        waits
    }

    pub fn space(&self) -> Option<SpaceView<'_>> {
        let scene = self.scene.as_ref()?;
        if let Some(view) = self.space_cache.view(scene) {
            return Some(view);
        }
        // A state deserialized outside `load` has no cache; build a temporary
        // one so correctness never depends on the cache being present.
        match scene.mode {
            SceneMode::Zones => Some(SpaceView::Zones(ZoneGraph::new(scene))),
            SceneMode::Grid => GridSpace::new(scene).map(SpaceView::Grid),
        }
    }

    /// Rebuilds the derived spatial and name indices from the current state.
    pub fn rebuild_caches(&mut self) {
        self.space_cache = Arc::new(SpaceCache::build(self.scene.as_deref()));
        self.name_index = Arc::new(NameIndex::build(&self.combatants));
        self.static_modifier_sources =
            Arc::new(static_modifier_sources(&self.content, &self.combatants));
    }

    /// Whether a combatant has passive modifiers that can affect any check.
    /// Conditions are dynamic and checked by the caller.
    pub fn has_static_modifier_sources(&self, index: usize) -> bool {
        self.static_modifier_sources
            .get(index)
            .copied()
            .unwrap_or_else(|| self.combatants[index].has_static_modifier_sources(&self.content))
    }

    /// Refreshes only the name index (combatants added or renamed).
    pub fn refresh_name_index(&mut self) {
        self.name_index = Arc::new(NameIndex::build(&self.combatants));
    }

    pub fn rules(&self) -> &Rules {
        &self.content.rules
    }

    /// Effective Lair Actions spec for this encounter (encounter override if
    /// present in `self.lair`, otherwise falling back to `Scene::lair_actions`).
    pub fn effective_lair_actions(&self) -> Option<&LairActionsSpec> {
        self.lair
            .as_ref()
            .and_then(|lair| lair.spec.as_ref())
            .or_else(|| {
                self.scene
                    .as_deref()
                    .and_then(|scene| scene.lair_actions.as_ref())
            })
    }

    pub fn condition_def(&self, id: &str) -> Option<&ConditionDef> {
        self.content.conditions.get(id)
    }

    pub fn find_index(&self, query: &str) -> Result<usize, LookupError> {
        let needle = query.trim();
        if needle.is_empty() {
            return Err(LookupError::NotFound {
                query: query.to_string(),
            });
        }
        let indexed = self.name_index.names.len() == self.combatants.len();
        let matches = |prefix: bool| -> Vec<usize> {
            if indexed {
                (0..self.combatants.len())
                    .filter(|index| name_matches(&self.name_index.names[*index], needle, prefix))
                    .collect()
            } else {
                self.combatants
                    .iter()
                    .enumerate()
                    .filter(|(_, combatant)| {
                        name_matches(&combatant.name.to_lowercase(), needle, prefix)
                    })
                    .map(|(index, _)| index)
                    .collect()
            }
        };
        let exact = matches(false);
        match exact.as_slice() {
            [index] => return Ok(*index),
            [] => {}
            _ => return Err(self.ambiguous(query, &exact)),
        }

        let prefix = matches(true);
        match prefix.as_slice() {
            [index] => Ok(*index),
            [] => Err(LookupError::NotFound {
                query: query.to_string(),
            }),
            _ => Err(self.ambiguous(query, &prefix)),
        }
    }

    pub fn get(&self, query: &str) -> Result<&CombatantState, LookupError> {
        let index = self.find_index(query)?;
        Ok(&self.combatants[index])
    }

    pub fn get_mut(&mut self, query: &str) -> Result<&mut CombatantState, LookupError> {
        let index = self.find_index(query)?;
        Ok(&mut self.combatants[index])
    }

    /// All instances matching an instance name, creature id, or tag. Used by
    /// `activate`.
    pub fn find_activatable(&self, query: &str) -> Vec<usize> {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        self.combatants
            .iter()
            .enumerate()
            .filter(|(_, combatant)| {
                combatant.name.eq_ignore_ascii_case(&needle)
                    || combatant.name.to_ascii_lowercase().starts_with(&needle)
                    || combatant.creature.id.eq_ignore_ascii_case(&needle)
                    || combatant
                        .creature
                        .id
                        .to_ascii_lowercase()
                        .starts_with(&needle)
                    || combatant.tags().iter().any(|tag| {
                        tag.eq_ignore_ascii_case(&needle)
                            || tag.to_ascii_lowercase().starts_with(&needle)
                    })
            })
            .map(|(index, _)| index)
            .collect()
    }

    fn ambiguous(&self, query: &str, indices: &[usize]) -> LookupError {
        let mut candidates: Vec<String> = indices
            .iter()
            .map(|&index| self.combatants[index].name.clone())
            .collect();
        candidates.dedup();
        LookupError::Ambiguous {
            query: query.to_string(),
            candidates,
        }
    }

    pub fn current_index(&self) -> Option<usize> {
        self.initiative.get(self.turn).copied()
    }

    pub fn current(&self) -> Option<&CombatantState> {
        self.current_index()
            .and_then(|index| self.combatants.get(index))
    }

    pub fn current_mut(&mut self) -> Option<&mut CombatantState> {
        let index = self.current_index()?;
        self.combatants.get_mut(index)
    }

    /// Resolves the scene trigger key used in [`Self::triggers`].
    pub fn trigger_key(index: usize, trigger: &SceneTrigger) -> String {
        trigger
            .id
            .clone()
            .unwrap_or_else(|| format!("trigger-{index}"))
    }

    pub fn trigger_enabled(&self, key: &str) -> bool {
        self.triggers
            .get(key)
            .map(|state| state.enabled)
            .unwrap_or(true)
    }

    pub fn set_trigger_enabled(&mut self, key: &str, enabled: bool) {
        if let Some(scene) = &mut self.scene {
            let scene = Arc::make_mut(scene);
            for (index, trigger) in scene.triggers.iter_mut().enumerate() {
                if Self::trigger_key(index, trigger) == key {
                    trigger.enabled = enabled;
                }
            }
        }
        let entry = self
            .triggers
            .entry(key.to_string())
            .or_insert(SceneTriggerRuntime {
                fired: false,
                enabled: true,
            });
        entry.enabled = enabled;
    }

    pub fn set_trigger_fired(&mut self, key: &str) {
        let entry = self
            .triggers
            .entry(key.to_string())
            .or_insert(SceneTriggerRuntime {
                fired: false,
                enabled: true,
            });
        entry.fired = true;
    }

    /// Paths in state files are not implicitly relative to the campaign.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let text = fs::read_to_string(path)
            .with_context(|| format!("failed to read state file {}", path.display()))?;
        let mut state: Self = serde_json::from_str(&text)
            .with_context(|| format!("failed to parse state file {}", path.display()))?;
        let expected_schema = state.expected_schema_version();
        if state.schema_version != expected_schema {
            bail!(
                "state file {} uses schema version {}. This combat-sim supports version {} for this encounter status",
                path.display(),
                state.schema_version,
                expected_schema
            );
        }
        state
            .validate_spatial()
            .with_context(|| format!("invalid spatial data in state file {}", path.display()))?;
        if let Some(registration) = &state.registration {
            registration.validate()?;
            if registration.is_closed() && state.awaiting_reaction() {
                bail!("a closed encounter still contains a pending reaction");
            }
        }
        state.rebuild_caches();
        Ok(state)
    }

    fn expected_schema_version(&self) -> u32 {
        let content = match (self.casting.is_some(), self.pending_command.is_some()) {
            (false, false) => STATE_SCHEMA_VERSION,
            (false, true) => crate::reactions::PENDING_SCHEMA_VERSION,
            (true, false) => 3,
            (true, true) => 4,
        };
        content + 4 * u32::from(self.registration.is_some())
    }

    pub(crate) fn refresh_schema_version(&mut self) {
        self.schema_version = self.expected_schema_version();
    }

    pub fn awaiting_reaction(&self) -> bool {
        self.pending_command.is_some()
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).with_context(|| {
                    format!("failed to create state directory {}", parent.display())
                })?;
            }
        }
        let json =
            serde_json::to_string_pretty(self).context("failed to serialize encounter state")?;
        // A save-owned state file (Saves/<slot>/combat/*.state.json) is part
        // of the integrity manifest: refresh the baseline after a successful
        // write so the tool's own writes are never reported as hand edits.
        // Scratch states outside a save are not tracked, and a failed write
        // must not advance the baseline.
        // The integrity lock only serializes that manifest update. It is not
        // content protection: encounter bytes are written first. On a
        // protocol-enabled save, content writes are constrained by the SAVE
        // lock held by the calling CLI, not by this lock.
        let save = crate::integrity::save_of_combat_file(path);
        let before = save.as_deref().map(crate::integrity::snapshot);
        crate::fsutil::atomic_write(path, json.as_bytes())
            .with_context(|| format!("failed to write state file {}", path.display()))?;
        if let (Some(save), Some(before)) = (save, before) {
            crate::integrity::after_write(&save, &before)?;
        }
        Ok(())
    }
}

/// Turns a content [`Duration`] into runtime form.
pub fn active_duration(duration: &Duration, subject: &str, round: u32) -> ActiveDuration {
    if let Some(rounds) = duration.rounds {
        ActiveDuration::Rounds { remaining: rounds }
    } else if let Some(minutes) = duration.minutes {
        ActiveDuration::Minutes {
            remaining: minutes.saturating_mul(10),
        }
    } else if let Some(until) = duration.until {
        ActiveDuration::Until {
            until,
            subject: subject.to_string(),
            end_round: next_named_turn_round_for_duration(round, until),
        }
    } else {
        ActiveDuration::Permanent
    }
}

fn next_named_turn_round_for_duration(round: u32, _until: DurationUntil) -> u32 {
    round.saturating_add(1)
}

/// Where an encounter member should be placed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PlaceRequest {
    Zone(String),
    Cell(i32, i32),
}

impl PlaceRequest {
    fn describe(&self) -> String {
        match self {
            Self::Zone(zone) => zone.clone(),
            Self::Cell(x, y) => format!("({x},{y})"),
        }
    }
}

fn member_request(
    mode: SceneMode,
    pos: Option<[i32; 2]>,
    zone: Option<String>,
    party_zone: &str,
) -> PlaceRequest {
    match (mode, pos) {
        (SceneMode::Grid, Some([x, y])) => PlaceRequest::Cell(x, y),
        _ => PlaceRequest::Zone(zone.unwrap_or_else(|| party_zone.to_string())),
    }
}

struct Placement {
    mode: SceneMode,
    grid: Option<GridMap>,
    occupied: BTreeSet<(i32, i32)>,
}

impl Placement {
    fn known_zone(&self, scene: &Scene, zone: &str) -> bool {
        scene.zones.iter().any(|known| known.id == zone)
            || self
                .grid
                .as_ref()
                .is_some_and(|grid| grid.zone_ids().iter().any(|known| known == zone))
    }

    fn request_known(&self, scene: &Scene, request: &PlaceRequest) -> bool {
        match request {
            PlaceRequest::Zone(zone) => self.known_zone(scene, zone),
            PlaceRequest::Cell(x, y) => self
                .grid
                .as_ref()
                .is_some_and(|grid| grid.in_bounds(*x, *y) && !grid.is_wall(*x, *y)),
        }
    }

    fn place(
        &mut self,
        scene: &Scene,
        request: &PlaceRequest,
        log: &mut Vec<String>,
        label: &str,
    ) -> Result<(String, Position)> {
        match self.mode {
            SceneMode::Zones => {
                let PlaceRequest::Zone(zone) = request else {
                    bail!(
                        "scene `{}` uses zones, so grid positions are not valid",
                        scene.id
                    );
                };
                Ok((zone.clone(), Position::Zone { zone: zone.clone() }))
            }
            SceneMode::Grid => {
                let grid = self
                    .grid
                    .as_ref()
                    .ok_or_else(|| anyhow!("scene `{}` has no grid", scene.id))?;
                let requested = match request {
                    PlaceRequest::Cell(x, y) => {
                        if grid.is_wall(*x, *y) {
                            bail!("cell ({x},{y}) is a wall or outside the grid");
                        }
                        Some((*x, *y))
                    }
                    PlaceRequest::Zone(_) => None,
                };
                let anchor = match request {
                    PlaceRequest::Zone(zone) => grid.cells_in_zone(zone).first().copied(),
                    PlaceRequest::Cell(x, y) => Some((*x, *y)),
                };
                let cell = match requested {
                    Some(cell) if !self.occupied.contains(&cell) => cell,
                    Some(cell) => {
                        let fallback = self.nearest_free(grid, cell)?;
                        log.push(format!(
                            "{label} requested ({},{}) but the cell is occupied; placed at ({},{})",
                            cell.0, cell.1, fallback.0, fallback.1
                        ));
                        fallback
                    }
                    None => match anchor {
                        Some(anchor) => {
                            let in_zone: Vec<(i32, i32)> = match request {
                                PlaceRequest::Zone(zone) => grid.cells_in_zone(zone),
                                PlaceRequest::Cell(..) => Vec::new(),
                            };
                            match in_zone
                                .into_iter()
                                .find(|cell| !self.occupied.contains(cell))
                            {
                                Some(cell) => cell,
                                None => {
                                    let fallback = self.nearest_free(grid, anchor)?;
                                    log.push(format!(
                                        "{label} zone `{}` has no free cell; placed at ({},{})",
                                        request.describe(),
                                        fallback.0,
                                        fallback.1
                                    ));
                                    fallback
                                }
                            }
                        }
                        None => {
                            let fallback =
                                self.nearest_free(grid, (grid.width / 2, grid.height / 2))?;
                            log.push(format!(
                                "{label} zone `{}` has no cell; placed at ({},{})",
                                request.describe(),
                                fallback.0,
                                fallback.1
                            ));
                            fallback
                        }
                    },
                };
                self.occupied.insert(cell);
                Ok((
                    grid.display_zone(cell.0, cell.1),
                    Position::Cell {
                        x: cell.0,
                        y: cell.1,
                    },
                ))
            }
        }
    }

    fn nearest_free(&self, grid: &GridMap, anchor: (i32, i32)) -> Result<(i32, i32)> {
        let mut free: Vec<(i32, (i32, i32))> = grid
            .open_cells()
            .into_iter()
            .filter(|cell| !self.occupied.contains(cell))
            .map(|cell| {
                (
                    (cell.0 - anchor.0).abs().max((cell.1 - anchor.1).abs()),
                    cell,
                )
            })
            .collect();
        free.sort_unstable();
        free.first()
            .map(|(_, cell)| *cell)
            .ok_or_else(|| anyhow!("the grid has no free cell"))
    }
}

#[allow(clippy::too_many_arguments)]
fn append_instances(
    combatants: &mut Vec<CombatantState>,
    placement: &mut Placement,
    scene: &Scene,
    creature: Creature,
    base_name: &str,
    count: u32,
    request: &PlaceRequest,
    side: Side,
    dormant: bool,
    ai: Option<AiAssignment>,
    in_lair: bool,
    log: &mut Vec<String>,
    label: &str,
) -> Result<()> {
    let count = count.max(1);
    let existing: BTreeSet<String> = combatants
        .iter()
        .map(|combatant| combatant.name.to_ascii_lowercase())
        .collect();
    for index in 1..=count {
        let name = if count > 1 {
            format!("{base_name} {index}")
        } else {
            unique_name(base_name, &existing)
        };
        let (zone, pos) = placement.place(scene, request, log, label)?;
        let mut runtime =
            combatant_from_creature(&creature, name, side.clone(), &zone, pos, dormant, in_lair);
        runtime.ai = ai.clone();
        combatants.push(runtime);
    }
    Ok(())
}

fn uniquify_names(combatants: &mut [CombatantState]) {
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, combatant) in combatants.iter().enumerate() {
        groups
            .entry(name_stem(&combatant.name))
            .or_default()
            .push(index);
    }
    for indices in groups.into_values().filter(|indices| indices.len() > 1) {
        let base = name_stem(&combatants[indices[0]].name);
        let display = base
            .split_whitespace()
            .map(|word| {
                let mut chars = word.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        for (offset, index) in indices.into_iter().enumerate() {
            combatants[index].name = format!("{display} {}", offset + 1);
        }
    }
}

fn name_stem(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    if let Some((prefix, suffix)) = lower.rsplit_once(' ') {
        if !prefix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit()) {
            return prefix.to_string();
        }
    }
    lower
}

fn unique_name(base: &str, existing: &BTreeSet<String>) -> String {
    if !existing.contains(&base.to_ascii_lowercase()) {
        return base.to_string();
    }
    let mut index = 2;
    loop {
        let candidate = format!("{base} {index}");
        if !existing.contains(&candidate.to_ascii_lowercase()) {
            return candidate;
        }
        index += 1;
    }
}

fn combatant_from_creature(
    creature: &Creature,
    name: String,
    side: Side,
    zone: &str,
    pos: Position,
    dormant: bool,
    in_lair: bool,
) -> CombatantState {
    let max_hp = creature.max_hp().max(1);
    let hp = creature.current_hp().clamp(0, max_hp);
    let mut resources: BTreeMap<String, ResourceState> = creature
        .resources
        .as_ref()
        .map(|resources| {
            resources
                .iter()
                .map(|(id, def)| (id.clone(), ResourceState::from_def(def)))
                .collect()
        })
        .unwrap_or_default();
    if let Some(spec) = &creature.legendary_resistance {
        let total = spec
            .max
            .saturating_add(if in_lair { spec.lair_bonus } else { 0 });
        let max = i32::try_from(total).unwrap_or(i32::MAX);
        resources.insert(
            LEGENDARY_RESISTANCE_RESOURCE.to_string(),
            ResourceState {
                current: max,
                max,
                recharge: Recharge::Long,
                short_rest_regain: None,
            },
        );
    }
    if let Some(spec) = &creature.legendary_actions {
        let total = spec
            .max
            .saturating_add(if in_lair { spec.lair_bonus } else { 0 });
        let max = i32::try_from(total).unwrap_or(i32::MAX);
        resources.insert(
            LEGENDARY_ACTIONS_RESOURCE.to_string(),
            ResourceState {
                current: max,
                max,
                recharge: Recharge::Turn,
                short_rest_regain: None,
            },
        );
    }
    CombatantState {
        creature: Arc::new(creature.clone()),
        name,
        side,
        max_hp,
        max_hp_reduction: 0,
        hp,
        temp_hp: 0,
        zone: zone.to_string(),
        pos: Some(pos),
        pose: None,
        vertical: None,
        footprint: None,
        conditions: Vec::new(),
        exhaustion_level: 0,
        resources,
        death_saves: DeathSaves::default(),
        action_used: false,
        bonus_action_used: false,
        reaction_round: None,
        speed_left: creature.speed().walk.max(0),
        once_used: BTreeMap::new(),
        ai: creature.ai.clone(),
        initiative_total: None,
        dormant,
        opening_used: false,
        dead: false,
        knocked_out: false,
        ready: None,
        legendary_after_turn_token: None,
    }
}

fn scene_trigger_runtime(scene: &Scene) -> BTreeMap<String, SceneTriggerRuntime> {
    scene
        .triggers
        .iter()
        .enumerate()
        .map(|(index, trigger)| {
            (
                EncounterState::trigger_key(index, trigger),
                SceneTriggerRuntime {
                    fired: false,
                    enabled: trigger.enabled,
                },
            )
        })
        .collect()
}

fn zone_list(scene: &Scene, grid: Option<&GridMap>) -> String {
    let mut zones: Vec<String> = scene.zones.iter().map(|zone| zone.id.clone()).collect();
    if let Some(grid) = grid {
        for zone in grid.zone_ids() {
            if !zones.contains(&zone) {
                zones.push(zone);
            }
        }
    }
    zones.join(", ")
}

/// Condition ids active on a creature, including recursively implied ones.
pub fn active_condition_ids(content: &ContentRegistry, combatant: &CombatantState) -> Vec<String> {
    if combatant.conditions.is_empty() {
        return Vec::new();
    }
    let mut ids: Vec<String> = Vec::new();
    let mut stack: Vec<String> = combatant
        .conditions
        .iter()
        .map(|condition| condition.condition.clone())
        .collect();
    while let Some(id) = stack.pop() {
        if ids
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&id))
        {
            continue;
        }
        if let Some(def) = content.conditions.get(&id) {
            stack.extend(def.implies.iter().cloned());
        }
        ids.push(id);
    }
    ids
}

/// Resolves a `--state` argument.
///
/// `None` maps to [`DEFAULT_STATE_FILE`]. A value containing a path separator
/// is literal. A bare name is placed in the manifest `state_dir` when one is
/// known, otherwise in the current directory; `.state.json` is appended unless
/// already present.
pub fn resolve_state_path(requested: Option<&Path>, state_dir: Option<&Path>) -> PathBuf {
    let Some(requested) = requested else {
        return PathBuf::from(DEFAULT_STATE_FILE);
    };
    let text = requested.to_string_lossy();
    if text.is_empty() {
        return PathBuf::from(DEFAULT_STATE_FILE);
    }
    if text.contains('/') || text.contains('\\') {
        return requested.to_path_buf();
    }
    let mut file = text.into_owned();
    if !file.ends_with(STATE_SUFFIX) {
        file.push_str(STATE_SUFFIX);
    }
    match state_dir {
        Some(dir) => dir.join(file),
        None => PathBuf::from(format!("./{file}")),
    }
}

/// Governing ability of a standard 5e skill (core rules), used when a creature
/// has no explicit bonus for that skill.
fn skill_ability(skill: &str) -> Option<AbilityName> {
    let key = skill.to_ascii_lowercase().replace([' ', '-'], "_");
    let text = match key.as_str() {
        "athletics" => "str",
        "acrobatics" | "sleight_of_hand" | "stealth" => "dex",
        "arcana" | "history" | "investigation" | "nature" | "religion" => "int",
        "animal_handling" | "insight" | "medicine" | "perception" | "survival" => "wis",
        "deception" | "intimidation" | "performance" | "persuasion" => "cha",
        _ => return None,
    };
    ability_from_text(text)
}
