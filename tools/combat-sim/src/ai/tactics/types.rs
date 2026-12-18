use super::*;

/// Hard cap on distinct movement waypoints generated in one turn.
///
/// The planner never asks the geometry kernel for "all reachable cells": it
/// builds a small set of tactical anchors (guard/flee/objective zones,
/// target/ally rings, cover neighbours) and keeps the first
/// `MAX_MOVEMENT_CANDIDATES` legal ones in deterministic order.
pub const MAX_MOVEMENT_CANDIDATES: usize = 8;

pub(in crate::ai::tactics) const MAX_CANDIDATES: usize = 128;
pub(in crate::ai::tactics) const MAX_REJECTED: usize = 64;
pub(in crate::ai::tactics) const RESCUE_MULTIPLIER: f64 = 2.5;

/// Explicit strategy weights. P6 keeps these in code on purpose: the task
/// forbids `content/schema.rs` changes, so a data-driven policy is a later
/// task. No creature/class/spell name appears here.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UtilityWeights {
    pub expected_damage: f64,
    pub ally_risk_reduction: f64,
    pub healing: f64,
    pub control: f64,
    pub objective_progress: f64,
    pub resource_opportunity_cost: f64,
    pub cover_positioning: f64,
    pub cooperation: f64,
    pub retreat_alert_cost: f64,
    pub behaviour_consistency: f64,
    pub movement_cost: f64,
}

impl UtilityWeights {
    pub const DEFAULT: Self = Self {
        expected_damage: 1.0,
        ally_risk_reduction: 1.4,
        healing: 1.2,
        control: 2.2,
        objective_progress: 6.0,
        resource_opportunity_cost: 1.5,
        cover_positioning: 2.0,
        cooperation: 1.2,
        retreat_alert_cost: 1.5,
        behaviour_consistency: 1.0,
        movement_cost: 0.05,
    };
}

impl Default for UtilityWeights {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// One candidate's utility decomposition. Positive terms add value; cost
/// terms are subtracted by [`Self::score`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct UtilityTerms {
    pub expected_damage: f64,
    pub ally_risk_reduction: f64,
    pub healing: f64,
    pub control: f64,
    pub objective_progress: f64,
    pub resource_opportunity_cost: f64,
    pub cover_positioning: f64,
    pub cooperation: f64,
    pub retreat_alert_cost: f64,
    pub behaviour_consistency: f64,
    pub movement_cost: f64,
}

impl UtilityTerms {
    pub fn score(&self, weights: &UtilityWeights) -> f64 {
        weights.expected_damage * self.expected_damage
            + weights.ally_risk_reduction * self.ally_risk_reduction
            + weights.healing * self.healing
            + weights.control * self.control
            + weights.objective_progress * self.objective_progress
            - weights.resource_opportunity_cost * self.resource_opportunity_cost
            + weights.cover_positioning * self.cover_positioning
            + weights.cooperation * self.cooperation
            - weights.retreat_alert_cost * self.retreat_alert_cost
            + weights.behaviour_consistency * self.behaviour_consistency
            - weights.movement_cost * self.movement_cost
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BehaviourRole {
    Guardian,
    Escort,
    Retreat,
    Support,
    Controller,
    Skirmisher,
    Striker,
}

impl BehaviourRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Guardian => "guardian",
            Self::Escort => "escort",
            Self::Retreat => "retreat",
            Self::Support => "support",
            Self::Controller => "controller",
            Self::Skirmisher => "skirmisher",
            Self::Striker => "striker",
        }
    }
}

/// Targeting policy separated from the behaviour role.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetProfile {
    pub targeting: AiTargeting,
    pub avoid_conditions: Vec<String>,
    pub attack_downed: bool,
}

/// Read-only description of what this combatant is trying to do.
#[derive(Debug, Clone, PartialEq)]
pub struct BehaviourProfile {
    pub role: BehaviourRole,
    pub target: TargetProfile,
    pub guard_zone: Option<String>,
    pub flee_zone: Option<String>,
    pub leash: Option<i32>,
    pub range_preference: Option<RangePreference>,
    pub keep_distance: Option<i32>,
    pub heal_ally_below_pct: Option<i32>,
    pub heal_downed: bool,
    pub self_heal_below_pct: Option<i32>,
    pub flee_below_pct: Option<i32>,
    pub resource_threshold: f64,
    pub opening: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovePurpose {
    HoldPoint,
    Approach,
    Cover,
    Escort,
    Objective,
    Retreat,
    Reposition,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CandidateKind {
    Action {
        action_id: String,
        target: Option<String>,
        role: AiRole,
        approach: Option<Position>,
    },
    Move {
        purpose: MovePurpose,
        to: Position,
    },
    Interact {
        object_id: String,
        approach: Option<Position>,
    },
    Wait,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RejectedCandidate {
    pub action_id: String,
    pub target: Option<String>,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::ai::tactics) struct Waypoint {
    pub(in crate::ai::tactics) position: Position,
    pub(in crate::ai::tactics) cost: i32,
    pub(in crate::ai::tactics) purpose: MovePurpose,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CandidateEvaluation {
    pub kind: CandidateKind,
    pub terms: UtilityTerms,
    pub score: f64,
    pub(in crate::ai::tactics) action_index: Option<usize>,
    pub(in crate::ai::tactics) target_index: Option<usize>,
    pub(in crate::ai::tactics) option: Option<usize>,
    pub(in crate::ai::tactics) waypoint: Option<Waypoint>,
    pub(in crate::ai::tactics) multiattack: bool,
}

impl CandidateEvaluation {
    pub(in crate::ai::tactics) fn sort_key(&self) -> String {
        match &self.kind {
            CandidateKind::Action {
                action_id,
                target,
                role,
                approach,
            } => format!(
                "0:{action_id}:{role:?}:{}:{}",
                target.as_deref().unwrap_or(""),
                position_key(approach.as_ref())
            ),
            CandidateKind::Move { purpose, to } => {
                format!("1:{purpose:?}:{}", position_key(Some(to)))
            }
            CandidateKind::Interact {
                object_id,
                approach,
            } => format!("2:{object_id}:{}", position_key(approach.as_ref())),
            CandidateKind::Wait => "9:wait".to_string(),
        }
    }
}

pub(in crate::ai::tactics) fn position_key(position: Option<&Position>) -> String {
    match position {
        Some(Position::Cell { x, y }) => format!("cell:{x},{y}"),
        Some(Position::Zone { zone }) => format!("zone:{zone}"),
        None => "here".to_string(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TacticalPlan {
    pub actor: usize,
    pub profile: BehaviourProfile,
    pub candidates: Vec<CandidateEvaluation>,
    pub rejected: Vec<RejectedCandidate>,
    pub selected_index: Option<usize>,
}

impl TacticalPlan {
    pub fn selected(&self) -> Option<&CandidateEvaluation> {
        self.selected_index
            .and_then(|index| self.candidates.get(index))
    }

    /// Number of distinct movement destinations referenced by candidates.
    /// This is the value bounded by [`MAX_MOVEMENT_CANDIDATES`].
    pub fn movement_waypoint_count(&self) -> usize {
        let mut positions: Vec<Position> = Vec::new();
        for candidate in &self.candidates {
            if let Some(waypoint) = &candidate.waypoint {
                if !positions.contains(&waypoint.position) {
                    positions.push(waypoint.position.clone());
                }
            }
        }
        positions.len()
    }
}
