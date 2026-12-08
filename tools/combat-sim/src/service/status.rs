//! Read-only encounter status projection.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::content::schema::{Light, Obscurement};
use crate::engine;
use crate::reactions::ReactionNotice;
use crate::state::{CombatantState, EncounterState};

use super::context::Context;
use super::errors::DomainError;

/// Options for one status projection.
#[derive(Debug, Clone, Copy, Default)]
pub struct StatusRequest {
    /// Produce the JSON projection instead of text lines.
    pub json: bool,
    /// Hide save DCs (`--hide-dc`).
    pub hide_dc: bool,
}

/// Rendered status: exactly what the CLI prints, in both modes.
#[derive(Debug, Serialize)]
pub struct StatusResponse {
    /// Text lines (empty when `json` is set).
    pub lines: Vec<String>,
    /// JSON projection (empty when `json` is not set).
    pub json: Option<serde_json::Value>,
}

/// Project the current encounter status. Never writes.
pub fn status(ctx: &Context, request: StatusRequest) -> Result<StatusResponse, DomainError> {
    let path = ctx.state_path();
    let state = EncounterState::load(&path).map_err(|error| {
        let mut detail = format!("{error:#}");
        if let Some(hint) = ctx.missing_state_hint() {
            detail.push_str("; ");
            detail.push_str(&hint);
        }
        DomainError::StateUnavailable {
            path: path.display().to_string(),
            detail,
        }
    })?;
    if request.json {
        let output = StatusOutput::from_state(&state, request.hide_dc);
        let mut value = serde_json::to_value(&output).map_err(|error| DomainError::Engine {
            detail: format!("failed to serialize status JSON: {error}"),
        })?;
        if ctx.player {
            crate::player::mask_status_json(&mut value, &state, &ctx.player_mask());
        }
        return Ok(StatusResponse {
            lines: Vec::new(),
            json: Some(value),
        });
    }
    let mask = ctx.player_mask();
    let replacements = if ctx.player {
        mask.replacements(&state)
    } else {
        Vec::new()
    };
    let mut lines = Vec::new();
    for line in engine::status_lines_for_view(&state, ctx.player) {
        let line = mask.line(&line, &replacements);
        lines.push(if request.hide_dc {
            crate::player::hide_dcs(&line)
        } else {
            line
        });
    }
    if let Some(pending) = &state.pending_command {
        lines.push(pending.window.prompt());
    }
    Ok(StatusResponse { lines, json: None })
}

/// Rendered `zone list` output: text lines or the JSON array.
#[derive(Debug, Serialize)]
pub struct ZoneListResponse {
    /// Text lines (empty when `json` is set, and when no zone exists).
    pub lines: Vec<String>,
    /// JSON array (empty when `json` is not set).
    pub json: Option<serde_json::Value>,
}

/// Project every active persistent zone. Read-only; never writes.
///
/// `zone list` has its own `--json` branch: the global flag is ignored by many
/// commands, so this one renders `[]` explicitly when no zone exists.
pub fn zone_list(ctx: &Context, json: bool) -> Result<ZoneListResponse, DomainError> {
    let path = ctx.state_path();
    let state = EncounterState::load(&path).map_err(|error| {
        let mut detail = format!("{error:#}");
        if let Some(hint) = ctx.missing_state_hint() {
            detail.push_str("; ");
            detail.push_str(&hint);
        }
        DomainError::StateUnavailable {
            path: path.display().to_string(),
            detail,
        }
    })?;
    if json {
        let statuses = engine::zone_status(&state);
        let mut value = serde_json::to_value(&statuses).map_err(|error| DomainError::Engine {
            detail: format!("failed to serialize zone JSON: {error}"),
        })?;
        if ctx.player {
            crate::player::mask_zone_origins(&mut value, &state, &ctx.player_mask());
        }
        return Ok(ZoneListResponse {
            lines: Vec::new(),
            json: Some(value),
        });
    }
    let mask = ctx.player_mask();
    let replacements = if ctx.player {
        mask.replacements(&state)
    } else {
        Vec::new()
    };
    let lines = engine::zone_status(&state)
        .iter()
        .map(engine::zone_status_line)
        .map(|line| mask.line(&line, &replacements))
        .collect();
    Ok(ZoneListResponse { lines, json: None })
}

#[derive(Debug, Serialize)]
pub struct StatusOutput {
    round: u32,
    turn: usize,
    active: Option<String>,
    outcome: Option<crate::state::CombatOutcome>,
    combatants: Vec<CombatantStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pending_reaction: Option<ReactionNotice>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    zones: Vec<engine::ZoneStatus>,
}

#[derive(Debug, Serialize)]
pub struct CombatantStatus {
    name: String,
    side: String,
    kind: crate::content::schema::CreatureKind,
    initiative: Option<i32>,
    current: bool,
    hp: i32,
    max_hp: i32,
    effective_max_hp: i32,
    bloodied: bool,
    temp_hp: i32,
    ac: i32,
    zone: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pos: Option<[i32; 2]>,
    conditions: Vec<ConditionStatus>,
    resources: BTreeMap<String, ResourceStatus>,
    death_saves: Option<crate::state::DeathSaves>,
    dormant: bool,
    concentrating: bool,
    dead: bool,
    knocked_out: bool,
    speed_left: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    ready: Option<crate::state::ReadyState>,
    /// Raw `Creature.senses` text, preserved exactly as authored.
    #[serde(skip_serializing_if = "Option::is_none")]
    senses: Option<String>,
    /// Parsed vision facts for this combatant.
    vision: VisionStatus,
}

#[derive(Debug, Serialize)]
pub struct VisionStatus {
    light: Light,
    effective_light: Light,
    obscurement: Obscurement,
    #[serde(skip_serializing_if = "Option::is_none")]
    darkvision_ft: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    blindsight_ft: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tremorsense_ft: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    truesight_ft: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    passive_perception: Option<i32>,
}

#[derive(Debug, Serialize)]
pub struct ConditionStatus {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    level: Option<u32>,
    source: Option<String>,
    linked: Option<String>,
    remaining: Option<String>,
    save_ends: Option<String>,
    concentration: bool,
}

#[derive(Debug, Serialize)]
pub struct ResourceStatus {
    current: i32,
    max: i32,
    recharge: String,
}

impl StatusOutput {
    fn from_state(state: &EncounterState, hide_dc: bool) -> Self {
        let current = state.current_index();
        let combatants = engine::status_order(state)
            .into_iter()
            .map(|index| {
                let combatant: &CombatantState = &state.combatants[index];
                let vision = engine::vision_profile(state, index);
                CombatantStatus {
                    name: combatant.name.clone(),
                    side: combatant.side.as_str().to_string(),
                    kind: combatant.kind(),
                    initiative: combatant.initiative_total,
                    current: current == Some(index),
                    hp: combatant.hp,
                    max_hp: combatant.max_hp,
                    effective_max_hp: engine::effective_max_hp(state, index),
                    bloodied: engine::is_bloodied(state, index),
                    temp_hp: combatant.temp_hp,
                    ac: engine::armor_class(state, index),
                    zone: combatant.zone.clone(),
                    pos: combatant.cell(),
                    conditions: {
                        let exhaustion = engine::exhaustion_condition_id(state);
                        let mut conditions: Vec<ConditionStatus> = combatant
                            .conditions
                            .iter()
                            .map(|condition| ConditionStatus {
                                id: condition.condition.clone(),
                                level: condition
                                    .condition
                                    .eq_ignore_ascii_case(exhaustion)
                                    .then_some(combatant.exhaustion_level),
                                source: condition.source.clone(),
                                linked: condition.linked.clone(),
                                remaining: condition
                                    .duration
                                    .as_ref()
                                    .map(crate::state::ActiveDuration::describe),
                                save_ends: condition.save_ends.as_ref().map(|save_ends| {
                                    if hide_dc {
                                        format!("{}:?", save_ends.ability.as_str())
                                    } else {
                                        format!("{}:{}", save_ends.ability.as_str(), save_ends.dc)
                                    }
                                }),
                                concentration: condition.concentration,
                            })
                            .collect();
                        if combatant.exhaustion_level > 0
                            && !conditions
                                .iter()
                                .any(|condition| condition.id.eq_ignore_ascii_case(exhaustion))
                        {
                            conditions.push(ConditionStatus {
                                id: exhaustion.to_string(),
                                level: Some(combatant.exhaustion_level),
                                source: None,
                                linked: None,
                                remaining: None,
                                save_ends: None,
                                concentration: false,
                            });
                        }
                        conditions
                    },
                    resources: combatant
                        .resources
                        .iter()
                        .map(|(id, resource)| {
                            (
                                id.clone(),
                                ResourceStatus {
                                    current: resource.current,
                                    max: resource.max,
                                    recharge: resource.recharge.to_string(),
                                },
                            )
                        })
                        .collect(),
                    death_saves: if combatant.makes_death_saves() {
                        Some(combatant.death_saves)
                    } else {
                        None
                    },
                    dormant: combatant.dormant,
                    concentrating: state.concentration.contains_key(&combatant.name),
                    dead: combatant.is_dead(),
                    knocked_out: combatant.knocked_out,
                    speed_left: combatant.speed_left,
                    ready: combatant.ready.clone(),
                    senses: combatant.creature.senses.clone(),
                    vision: VisionStatus {
                        light: vision.light,
                        effective_light: vision.effective_light,
                        obscurement: vision.obscurement,
                        darkvision_ft: vision.senses.darkvision,
                        blindsight_ft: vision.senses.blindsight,
                        tremorsense_ft: vision.senses.tremorsense,
                        truesight_ft: vision.senses.truesight,
                        passive_perception: vision.senses.passive_perception,
                    },
                }
            })
            .collect();
        Self {
            round: state.round,
            turn: state.turn,
            active: state.current().map(|combatant| combatant.name.clone()),
            outcome: state.outcome.clone(),
            combatants,
            pending_reaction: state
                .pending_command
                .as_ref()
                .map(|pending| pending.window.notice()),
            zones: engine::zone_status(state),
        }
    }
}
