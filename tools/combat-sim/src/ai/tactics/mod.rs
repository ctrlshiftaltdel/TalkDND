use crate::content::schema::{
    Activation, AiRole, AiTargeting, AttackKind, ConditionFlag, Cover, Effect, Interact,
    RangePreference, SceneMode, TargetSide, TargetType,
};
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use crate::dice::{self, DiceRng};
use crate::engine::{self, LogSink, NullSink};
use crate::space::{GridMap, Position, Space};
use crate::state::EncounterState;

use anyhow::{bail, Result};

use super::{
    action_blocked_by_barrier, action_blocked_by_silence, affordable, distance,
    effective_activation, hp_percent, is_sustaining, option_for_basic_action,
    sustain_target_immune, zone_position, Ai, CombatantPlan, PlanEffect, PlannedAction,
    PlannedKind, DEFAULT_RESOURCE_THRESHOLD,
};
use crate::content::schema::BasicAction;

mod ai_impl;
mod execute;
mod planner;
mod search;
mod types;

pub use search::*;
pub use types::*;

pub(in crate::ai) use ai_impl::take_utility_turn;
use execute::*;
use planner::*;
