//! Runtime encounter state and its persisted JSON form.
//!
//! A state file is self-contained: it embeds the loaded content registry, the
//! scene it uses and every combatant's resolved creature. Step commands only
//! need `--state`, never a campaign manifest.

#![allow(clippy::too_many_arguments)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::content::schema::{
    AbilityName, Creature, Duration, DurationUntil, LairActionsSpec, Scene, Side, ZoneSide, ZoneTag,
};
use crate::content::ContentRegistry;
use crate::space::{
    AreaShape, Facing, GridMap, Position, SpaceCache, SpatialProfile, TerrainVolume,
    MAX_VOLUME_HEIGHT_FT,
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
    /// Identity snapshots of combatants removed mid-encounter (e.g. dismissed summons)
    /// so player-view log masking still hides their real names after reload.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_combatants: Vec<DismissedCombatant>,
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
    /// Transient: destination position for a `TeleportEffect` in the current `use`/`cast`.
    #[serde(skip)]
    pub(crate) teleport_destination: Option<Position>,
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
            && self.removed_combatants == other.removed_combatants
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

/// Minimal identity snapshot of a combatant removed mid-encounter (such as a
/// dismissed summon) so `--player log` keeps masking its real name after reload.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct DismissedCombatant {
    pub name: String,
    pub creature: Arc<Creature>,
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
    #[serde(default, skip_serializing_if = "is_false")]
    pub encumbrance: bool,
}

impl EncounterOptions {
    pub fn is_default(&self) -> bool {
        !self.flanking
            && !self.massive_damage
            && !self.morale
            && !self.spell_points
            && !self.encumbrance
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
        if self.encumbrance {
            names.push("encumbrance");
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
    /// Returns true if a PC reaction window has opened during the current
    /// command replay and execution should stop advancing further turns.
    pub(crate) fn reaction_waiting(&self) -> bool {
        self.reaction_replay
            .as_ref()
            .is_some_and(crate::reactions::ReactionReplay::is_waiting)
    }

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

mod combatant;
mod encounter;
pub use combatant::{
    ability_from_text, find_creature_ability, ActiveCondition, ActiveDuration, ActiveSaveEnds,
    AddSpec, AttachedLight, BonusDieState, CombatantState, DeathSaves, FormMode, FormOverlay,
    LookupError, MountLink, NewEncounter, ResourceState,
};

impl EncounterState {
    pub fn is_underwater(&self) -> bool {
        self.scene.as_deref().is_some_and(Scene::is_underwater)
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

mod placement;

pub(crate) use placement::skill_ability;
pub use placement::{active_condition_ids, resolve_state_path};
