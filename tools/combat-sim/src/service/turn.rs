//! Turn gates and RNG construction shared by state commands.

use anyhow::{bail, Result};

use crate::dice::{self, DiceRng};
use crate::state::EncounterState;

pub fn make_rng(seed: Option<u64>) -> Box<dyn DiceRng> {
    match seed {
        Some(seed) => Box::new(dice::seeded_rng(seed)),
        None => Box::new(dice::step_rng()),
    }
}

/// Name of the active combatant, or `None` when turn tracking does not apply
/// (no initiative rolled yet, or the fight has already ended).
pub fn active_combatant(state: &EncounterState) -> Option<&str> {
    if state.initiative.is_empty() || state.outcome.is_some() {
        return None;
    }
    let &active = state.initiative.get(state.turn)?;
    Some(state.combatants[active].name.as_str())
}

/// Warns (does not block) when someone other than the active combatant moves
/// or interacts: neither consumes an action in this engine, so out-of-turn
/// use stays a bookkeeping warning for the DM.
pub fn warn_out_of_turn(state: &EncounterState, actor: &str, lines: &mut Vec<String>) {
    let Some(active_name) = active_combatant(state) else {
        return;
    };
    if !active_name.eq_ignore_ascii_case(actor) {
        lines.push(format!(
            "WARNING: {actor} is acting out of turn (round {}, active: {active_name}). OK for reactions/readied actions; otherwise run `next` first.",
            state.round
        ));
    }
}

/// Shared tail of the turn gates: `--force` logs an audit WARNING and lets
/// the action proceed; without it the command fails here, before any roll,
/// log line, action spend or other state change. Callers must have checked
/// that `actor` is not the active combatant.
pub fn force_or_deny(
    state: &EncounterState,
    actor: &str,
    action: &str,
    exception: &str,
    force: bool,
    lines: &mut Vec<String>,
) -> Result<()> {
    let active_name = active_combatant(state).expect("caller checked the active combatant");
    if force {
        lines.push(format!(
            "WARNING: {actor} acts out of turn to {action} (round {}, active: {active_name}) with --force",
            state.round
        ));
        return Ok(());
    }
    bail!(
        "{actor} cannot {action} now: it is {active_name}'s turn (round {}). {exception}Run `next` first, or add --force for a readied action or DM ruling",
        state.round
    )
}

/// Blocks an attack outside the attacker's turn unless `--force` (readied
/// attack or DM ruling). Unlike [`check_turn`] there is no reaction
/// exception: an attack always spends the attacker's action.
pub fn check_action_turn(
    state: &EncounterState,
    attacker: &str,
    force: bool,
    lines: &mut Vec<String>,
) -> Result<()> {
    let Some(active_name) = active_combatant(state) else {
        return Ok(());
    };
    if active_name.eq_ignore_ascii_case(attacker) {
        return Ok(());
    }
    force_or_deny(state, attacker, "attack", "", force, lines)
}

/// Blocks an action that is only legal on the actor's own turn (Ready). It has
/// no `--force` escape hatch: a readied response is the out-of-turn action.
pub fn check_own_turn(state: &EncounterState, actor: &str, action: &str) -> Result<()> {
    let Some(active_name) = active_combatant(state) else {
        return Ok(());
    };
    if active_name.eq_ignore_ascii_case(actor) {
        return Ok(());
    }
    bail!(
        "{actor} cannot {action} now: it is {active_name}'s turn (round {}). Run `next` first",
        state.round
    )
}

/// Blocks a non-reaction ability outside the actor's turn unless `--force`
/// (readied action or DM ruling); reactions stay allowed.
pub fn check_turn(
    state: &EncounterState,
    actor: &str,
    ability: &str,
    force: bool,
    lines: &mut Vec<String>,
) -> Result<()> {
    let Some(active_name) = active_combatant(state) else {
        return Ok(());
    };
    if active_name.eq_ignore_ascii_case(actor) {
        return Ok(());
    }
    let reaction = state
        .find_index(actor)
        .ok()
        .and_then(|i| {
            state.combatants[i]
                .find_owned_ability(&state.content, ability)
                .ok()
        })
        .is_some_and(|r| r.ability.activation == crate::content::schema::Activation::Reaction);
    if reaction {
        return Ok(());
    }
    force_or_deny(
        state,
        actor,
        &format!("use {ability}"),
        "Only reactions work out of turn. ",
        force,
        lines,
    )
}
