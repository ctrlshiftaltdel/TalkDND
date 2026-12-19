//! Generic, data-driven 5e combat engine.
//!
//! Rules that every 5e game shares live here. Campaign-specific behaviour is
//! read from the content snapshot stored in [`EncounterState`]: conditions,
//! masteries, abilities, creature attacks and the core-rule wiring in
//! `rules`. No content ids or display names appear in this module.

#![allow(clippy::too_many_arguments, clippy::type_complexity)]

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::content::expr::ExprContext;
use crate::content::schema::{
    Ability, AbilityCost, AbilityEntry, AbilityName, ActionResolution, Activation, Attack,
    AttackEffect, AttackKind, AttackProperty, BasicAction, CastingUnit, CheckEffect, CheckWho,
    ConditionFlag, Cover, CritMode, DamageEffect, DamagePart, DamageType, Direction, Duration,
    DurationUntil, Effect, EndsOn, ExprValue, ForcedMoveEffect, GrappleRule, InspirationMode,
    LairActionsSpec, LegendaryResistancePolicy, Light, MetamagicKind, Modifier, ModifierApplies,
    ModifierEffect, ModifierFilter, Obscurement, OncePer, PassiveAura, Predicate, Recharge,
    SaveEffect, SaveEndsAt, SceneMode, ShoveRule, Size, TargetRef, TargetSide, TargetType,
    ToggleTriggerEffect, Trigger, TriggerWhen, TwoWeaponRule, UnarmedStrikeRule, ZoneSide,
};
use crate::content::{ContentRegistry, ResolvedAbility};
use crate::dice::{seeded_rng, D20Roll, DiceExpr, DiceRng, RollMode, RollRecord};
use crate::space::{
    AreaShape, AreaSpecV1, BlockerKind, CellPos, CoverResult, Explain, Facing, FallAbility,
    FallCause, FallMap, FallResolution, FallResolver, FallRuleKind, FlightCheck, FlightConditions,
    FlightRules, FlightState, FlightSubject, Footprint, GridMap, HeightProfile, LandingCondition,
    LandingOutcome, LineOfSight, MovementCell, MovementMap, MovementPlanner, PlanOutcome, Position,
    Space, SpaceView, SpatialBlocker, SpatialBody, SpatialPose, SpatialProfile, TraversalCreature,
    OPEN_ZONE,
};
use crate::state::{
    ability_from_text, active_duration, ActiveCondition, ActiveDuration, ActiveSaveEnds,
    CombatOutcome, CombatantState, DeathSaves, EncounterState, LairRuntimeState, ReadyResponse,
    ReadyState, ReadyTrigger, LEGENDARY_ACTIONS_RESOURCE, LEGENDARY_RESISTANCE_RESOURCE,
};

/// Destination for engine log lines.
///
/// A disabled sink avoids formatting and allocation entirely, which keeps the
/// Monte Carlo hot path free of log-string work. `Vec<String>` keeps the
/// step-by-step command output unchanged.
pub trait LogSink {
    fn enabled(&self) -> bool;
    fn emit(&mut self, line: &str);

    fn log(&mut self, args: std::fmt::Arguments<'_>) {
        if self.enabled() {
            self.emit(&format!("{args}"));
        }
    }
}

impl LogSink for Vec<String> {
    fn enabled(&self) -> bool {
        true
    }

    fn emit(&mut self, line: &str) {
        self.push(line.to_string());
    }
}

/// Log sink that drops every line without formatting it.
#[derive(Debug, Clone, Copy, Default)]
pub struct NullSink;

impl LogSink for NullSink {
    fn enabled(&self) -> bool {
        false
    }

    fn emit(&mut self, _line: &str) {}
}

/// Attack command options.
#[derive(Debug, Clone, Copy, Default)]
pub struct AttackOptions {
    pub advantage: bool,
    pub disadvantage: bool,
    pub multi: bool,
    pub no_reactions: bool,
    /// Knock the target out instead of killing it if this melee attack drops it to 0 HP.
    pub nonlethal: bool,
    /// Spend a stored bonus die (e.g. Bardic Inspiration) on this attack roll.
    pub use_bi: bool,
    /// Spend Inspiration (2014 Advantage / 2024 Heroic Inspiration reroll) on this attack roll.
    pub use_inspiration: bool,
}

/// Unarmed Strike options (the attack itself, not the 2024 grapple/shove
/// replacements).
#[derive(Debug, Clone, Copy, Default)]
pub struct UnarmedOptions {
    pub advantage: bool,
    pub disadvantage: bool,
    pub no_reactions: bool,
    pub nonlethal: bool,
    /// Resolve exactly one Unarmed Strike and leave the remaining Attack action
    /// slots open.
    pub one: bool,
    /// Spend a stored bonus die on this attack roll.
    pub use_bi: bool,
    /// Spend Inspiration on this attack roll.
    pub use_inspiration: bool,
}

/// Ready action setup. The response is stored as structured state and later
/// resolved through the normal attack/ability/move paths.
#[derive(Debug, Clone)]
pub struct ReadyOptions {
    pub trigger: ReadyTrigger,
    pub description: String,
    pub response: ReadyResponse,
}

/// Result of an explicit or automatic trigger attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadyOutcome {
    /// The response resolved and the reaction was spent.
    Triggered,
    /// The ready is still held; the reason is logged and no reaction was spent.
    Refused(String),
    /// The ready was past its next-turn expiry or the holder was no longer
    /// able to use it, so it was cleared without spending a reaction.
    Expired,
}

/// Which parts of an ability's cost the caller has already settled. Normal
/// commands use the default (spend the action, pay the cost, begin
/// concentration). A readied ability is prepaid at Ready setup, so its release
/// uses `prepaid()` and only resolves the effects.
#[derive(Debug, Clone, Copy, Default)]
struct AbilitySettlement {
    /// The action was already spent by the caller (AI, nested effect, ready).
    action_spent: bool,
    /// The ability cost/resource was already paid (ready setup).
    cost_paid: bool,
    /// Concentration was already started (ready setup).
    concentration_started: bool,
}

impl AbilitySettlement {
    fn prepaid() -> Self {
        Self {
            action_spent: true,
            cost_paid: true,
            concentration_started: true,
        }
    }
}

/// Which outcome a successful shove chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShoveMode {
    #[default]
    KnockDown,
    Away,
}

/// Grapple options. `defense` is the target's chosen defense: an Athletics or
/// Acrobatics skill in 2014, or `str` / `dex` in 2024. `None` lets the target
/// use its best legal defense and is logged.
#[derive(Debug, Clone, Default)]
pub struct GrappleOptions {
    pub defense: Option<String>,
}

/// Shove options. `defense` follows [`GrappleOptions`].
#[derive(Debug, Clone, Default)]
pub struct ShoveOptions {
    pub defense: Option<String>,
    pub mode: ShoveMode,
}

/// Prefix for per-turn Attack action slots stored in `CombatantState::once_used`.
/// The `turn:` prefix is cleared by the existing turn-start reset.
const ATTACK_SLOT_PREFIX: &str = "turn:attack-action:slot:";
const TURN_BONUS_SPELL: &str = "casting-turn:bonus-spell";
const TURN_OTHER_SPELL: &str = "casting-turn:other-spell";
const TURN_SLOT_SPELL: &str = "casting-turn:slot-spell";

/// Persistent-zone cast options threaded through `use`/`cast`.
///
/// A struct (not loose fields on [`UseOptions`] / [`CastParams`]) so later
/// packages can add zone-only options without touching every literal.
#[derive(Debug, Clone, Default)]
pub struct ZoneCastOptions {
    /// Creatures the new zone's persistent triggers never affect.
    pub exempt: Vec<String>,
    /// `cast --unanchored` (DEC-B2-17): the zone is not anchored to solid
    /// ground and collapses at the start of the caster's next turn.
    pub unanchored: bool,
    /// `cast --ring` (DEC-B2-24): place a `line` zone as a ring wall. Data
    /// `ring: true` still means the zone is always a ring.
    pub ring: bool,
    /// `cast --side near|far` (DEC-B2-25): selected side of a wall. Overrides
    /// the data's `ZoneSpec.side`.
    pub side: Option<ZoneSide>,
    /// `cast --facing north|east|south|west` (DEC-B2-23): a straight wall's
    /// near-side normal. Overrides the default (wall centre -> caster).
    pub facing: Option<Facing>,
}

/// Ability/use command options.
#[derive(Debug, Clone, Default)]
pub struct UseOptions {
    pub targets: Vec<String>,
    pub option: Option<usize>,
    pub slot_level: Option<i32>,
    pub advantage: bool,
    pub disadvantage: bool,
    pub no_reactions: bool,
    /// Knock out instead of kill on a melee attack that drops the target to 0 HP.
    pub nonlethal: bool,
    /// Declared material component (v1.6 D-3: a verbatim declaration, never a
    /// lookup). Required for spells whose material has a price gate or is
    /// consumed; ignored for everything else.
    pub material: Option<String>,
    /// DM override that skips component declarations; logged as
    /// `COMPONENTS IGNORED` (v1.6 D-4).
    pub ignore_components: bool,
    /// Persistent-zone options (`cast --exempt`).
    pub zone: ZoneCastOptions,
    /// Suppress automatic Legendary Resistance on failed saves triggered by this command.
    pub no_legendary_resist: bool,
    /// Explicitly spend Legendary Resistance on failed saves triggered by this command.
    pub use_legendary_resist: bool,
    /// Reactivate an ongoing concentration ability (`sustained_action`) without spending a slot.
    pub sustain: bool,
    /// Variable resource spend for `cost.variable: true` abilities (e.g. Lay on Hands `--amount N`).
    pub amount: Option<u32>,
    /// Optional Metamagic option applied to a cast spell (`quickened`, `subtle`, `empowered`).
    pub metamagic: Option<MetamagicKind>,
    /// Cast from a Spell Scroll (no spell slot spent; class list & DC 10+level check).
    pub scroll: bool,
}

/// Saving throw command options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SaveOptions {
    pub mode: RollMode,
    /// Suppress automatic Legendary Resistance if the save fails.
    pub no_legendary_resist: bool,
    /// Explicitly spend Legendary Resistance if the save fails (including `Manual` policy).
    pub use_legendary_resist: bool,
    /// Voluntarily fail the saving throw (never triggers Legendary Resistance).
    pub voluntary_fail: bool,
    /// Spend a stored bonus die on this saving throw.
    pub use_bi: bool,
    /// Spend Inspiration on this saving throw.
    pub use_inspiration: bool,
}

/// Spell-cast parameters carried into the shared executor
/// (`use_resolved_ability`). There is exactly one spell executor; these
/// parameters only steer slot payment, component declarations and the
/// `{slot_level}` context inside it.
#[derive(Debug, Clone, Default)]
pub struct CastParams {
    pub slot_level: Option<i32>,
    pub material: Option<String>,
    pub ignore_components: bool,
    pub manual_confirmation: Option<bool>,
    /// Persistent-zone options resolved for this cast.
    pub zone: ZoneCastOptions,
    /// Reactivate an ongoing concentration ability without spending a slot.
    pub sustain: bool,
    /// Variable resource spend for `cost.variable: true` abilities.
    pub amount: Option<u32>,
    /// Optional Metamagic option applied to a cast spell.
    pub metamagic: Option<MetamagicKind>,
    /// Cast from a Spell Scroll.
    pub scroll: bool,
}

/// A character's condition-duration override supplied by the CLI.
#[derive(Debug, Clone, Default)]
pub struct AddConditionOptions {
    pub rounds: Option<u32>,
    pub minutes: Option<u32>,
    pub permanent: bool,
    pub until: Option<DurationUntil>,
    pub until_subject: Option<String>,
    pub source: Option<String>,
    pub linked: Option<String>,
    pub save_ends: Option<(AbilityName, i32)>,
    /// Exhaustion level (1-6). Ignored for other conditions.
    pub level: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestKind {
    Short,
    Long,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RestOptions {
    pub hit_dice: Option<u32>,
    pub food_and_water: bool,
}

// Domain submodules. Public items are re-exported so every `crate::engine::X`
// path that existed on the single-file module is unchanged.
mod abilities;
mod actions;
mod attack;
mod concentration;
mod conditions;
mod damage;
mod dispel;
mod effects;
mod flight;
mod forms_env;
mod helpers;
mod map;
mod modifiers;
mod movement;
mod optional_rules;
mod predicates;
mod ready;
mod resolve;
mod saves;
mod senses;
mod spatial;
mod standard_actions;
mod status;
mod triggers;
mod turn_brief;
mod turns;
mod zones;
mod zones_end;

pub use abilities::*;
// Shared with `crate::ai`: the planner must classify self-origin areas the
// same way the engine does, without a second copy of the predicate.
pub(crate) use abilities::is_self_source_area;
pub use actions::*;
pub use attack::*;
pub(crate) use attack::{is_spell_attack, simple_attack_forecast_with_ability};
pub use concentration::*;
pub use conditions::*;
pub use damage::*;
use effects::*;
pub use flight::*;
pub use forms_env::*;
pub(crate) use helpers::ability_name_from_attack_kind;
pub use helpers::*;
pub use map::*;
use modifiers::*;
pub use movement::*;
pub(crate) use movement::{spatial_route_cost, spatial_route_query};
use optional_rules::*;
pub use optional_rules::{is_flanked, is_morale_broken};
use predicates::*;
pub use ready::*;
use resolve::*;
pub use saves::*;
pub use senses::*;
use spatial::*;
pub(crate) use spatial::{
    effective_speed, spatial_body_distance, spatial_can_reach, spatial_can_reach_from_position,
    spatial_distance_from_position, spatial_query_enabled,
};
pub use standard_actions::*;
pub use status::*;
pub use triggers::*;
pub use turn_brief::*;
pub use turns::*;
pub use zones::{
    apply_escape_zone, apply_move_zone, plan_escape_zone, plan_move_zone, remove_zone,
    remove_zone_with_rng, zone_status, zone_status_line, EscapePlan, MovePlan, ZoneStatus,
};
/// Shared with `crate::ai`: the planner's tie-break counts harmful zones with
/// the same membership rule as the engine (DEC-B2-19).
pub(crate) use zones::{spell_blocked_by_barrier, teleport_blocked_cells, zone_threat_at};
