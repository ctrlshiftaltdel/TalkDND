use super::*;

// ---------------------------------------------------------------------------
// Concentration
// ---------------------------------------------------------------------------

pub(super) fn begin_concentration(
    state: &mut EncounterState,
    actor: usize,
    ability: &Ability,
    cast_level: Option<u32>,
    log: &mut dyn LogSink,
) {
    let mut rng = seeded_rng(0);
    begin_concentration_with_rng(state, actor, ability, cast_level, &mut rng, log);
}

pub(super) fn begin_concentration_with_rng(
    state: &mut EncounterState,
    actor: usize,
    ability: &Ability,
    cast_level: Option<u32>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    let name = state.combatants[actor].name.clone();
    clear_ready_lost_to_concentration(state, actor, ability, log);
    if state.concentration.contains_key(&name) {
        break_concentration_with_rng(state, actor, rng, log);
    }
    state.concentration.insert(
        name.clone(),
        crate::state::ConcentrationState {
            ability: Some(ability.id.clone()),
            round: state.round,
            cast_level,
            immune_targets: Vec::new(),
        },
    );
    if let Some(condition_id) = state.content.rules.concentration_condition.clone() {
        let mut rng = seeded_rng(0);
        let _ = apply_condition_internal(
            state,
            actor,
            &condition_id,
            Some(actor),
            None,
            None,
            None,
            None,
            Vec::new(),
            Some(ability.id.clone()),
            cast_level,
            true,
            &mut rng,
            log,
        );
    }
    log.log(format_args!(
        "{name} is concentrating on {}",
        ability.display_name()
    ));
}

/// A new concentration replaces a held readied spell's concentration. The
/// readied spell is lost (its slot/resource is not refunded), so the ready is
/// cleared instead of leaving an unusable response behind.
pub(super) fn clear_ready_lost_to_concentration(
    state: &mut EncounterState,
    actor: usize,
    ability: &Ability,
    log: &mut dyn LogSink,
) {
    let Some(ready_ability) = state.combatants[actor]
        .ready
        .as_ref()
        .and_then(|ready| match &ready.response {
            ReadyResponse::Ability { ability, .. } => Some(ability.clone()),
            _ => None,
        })
    else {
        return;
    };
    let Ok(resolved) = state.combatants[actor].find_owned_ability(&state.content, &ready_ability)
    else {
        return;
    };
    if !resolved.ability.concentration {
        return;
    }
    let reason = format!(
        "a new concentration ({}) replaced the readied spell",
        ability.id
    );
    clear_ready_if_any(state, actor, &reason, log);
}

/// A creature that dies stops concentrating and loses the conditions that came
/// from other creatures' concentration spells (e.g. a bless it was under), so
/// `status` no longer lists them.
pub(super) fn on_death(state: &mut EncounterState, target: usize, log: &mut dyn LogSink) {
    let mut rng = seeded_rng(0);
    on_death_with_rng(state, target, &mut rng, log);
}

pub(super) fn on_death_with_rng(
    state: &mut EncounterState,
    target: usize,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    let name = state.combatants[target].name.clone();
    clear_ready_if_any(state, target, "dead", log);
    // End the dead creature's own concentration (and its conditions on others).
    break_concentration_with_rng(state, target, rng, log);
    forms_env::dismiss_summons_for(state, &name, None, "summoner died", log);
    // Drop conditions the dead creature got from other creatures' concentration.
    let mut kept = Vec::new();
    for condition in state.combatants[target].conditions.drain(..) {
        if condition.concentration && condition.source.as_deref() != Some(name.as_str()) {
            log.log(format_args!(
                "{} is no longer {}",
                name, condition.condition
            ));
        } else {
            kept.push(condition);
        }
    }
    state.combatants[target].conditions = kept;

    // Conditions whose data says they end when their recorded source dies.
    for holder in 0..state.combatants.len() {
        let ended: Vec<String> = state.combatants[holder]
            .conditions
            .iter()
            .filter(|condition| {
                condition
                    .source
                    .as_deref()
                    .or(condition.linked.as_deref())
                    .is_some_and(|source| source.eq_ignore_ascii_case(&name))
                    && condition_behavior(state, &condition.condition)
                        .is_some_and(|behavior| behavior.ends_when_source_dies)
            })
            .map(|condition| condition.condition.clone())
            .collect();
        if ended.is_empty() {
            continue;
        }
        let holder_name = state.combatants[holder].name.clone();
        state.combatants[holder].conditions.retain(|condition| {
            !ended
                .iter()
                .any(|id| condition.condition.eq_ignore_ascii_case(id))
        });
        for condition in ended {
            log.log(format_args!(
                "{holder_name} is no longer {condition} (source died)"
            ));
        }
    }

    let riders: Vec<String> = state
        .combatants
        .iter()
        .filter(|combatant| {
            !combatant.dormant
                && !combatant.is_dead()
                && combatant.hp > 0
                && combatant
                    .mount
                    .as_ref()
                    .is_some_and(|link| link.mount_name.eq_ignore_ascii_case(&name))
        })
        .map(|combatant| combatant.name.clone())
        .collect();
    for rider_name in riders {
        let Ok(rider_idx) = state.find_index(&rider_name) else {
            continue;
        };
        if state.combatants[rider_idx].dormant
            || state.combatants[rider_idx].is_dead()
            || state.combatants[rider_idx].hp <= 0
        {
            continue;
        }
        state.combatants[rider_idx].mount = None;
        log.log(format_args!(
            "{rider_name} is dismounted because {name} died"
        ));
        let _ = maybe_fall_after_condition(state, rider_idx, rng, log);
    }
}

pub(super) fn casting_actor(state: &EncounterState, caster_id: &str) -> Result<usize> {
    let mut matches =
        state.combatants.iter().enumerate().filter(|(_, actor)| {
            actor.side.as_str() == "party" && actor.creature_id() == caster_id
        });
    match (matches.next(), matches.next()) {
        (Some((actor, _)), None) => Ok(actor),
        _ => bail!("the encounter does not have a unique party member with ID `{caster_id}`"),
    }
}

/// Imports the campaign's active casts into a trial encounter. The same
/// concentration and action paths handle damage, other spells and missed turns.
pub fn attach_long_casts(
    state: &mut EncounterState,
    casting: crate::long_cast::EncounterCasting,
    log: &mut dyn LogSink,
) -> Result<()> {
    use crate::long_cast::{CastRecipe, CONCENTRATION_PREFIX};
    let mut prepared = Vec::new();
    for (id, cast) in &casting.casts {
        let recipe = &cast.progress.recipe;
        let actor = casting_actor(state, &recipe.caster_id)?;
        ensure_can_act(state, actor)?;
        let resolved =
            state.combatants[actor].find_owned_ability(&state.content, &recipe.spell_id)?;
        let mut ability = resolved.ability;
        let current = CastRecipe::from_ability(
            &recipe.caster_id,
            &state.content.ruleset,
            &ability,
            recipe.material.clone(),
        )?;
        if &current != recipe {
            bail!("the encounter's spell, edition or cost differs from the campaign casting");
        }
        ability.id = format!("{CONCENTRATION_PREFIX}{id}");
        prepared.push((actor, ability, recipe.slot_level));
    }
    for index in 0..state.combatants.len() {
        let name = &state.combatants[index].name;
        if state
            .concentration
            .get(name)
            .and_then(|focus| focus.ability.as_deref())
            .is_some_and(|ability| ability.starts_with(CONCENTRATION_PREFIX))
        {
            break_concentration(state, index, log);
        }
    }
    state.casting = Some(casting);
    for (actor, ability, slot_level) in prepared {
        let cast_level = slot_level
            .filter(|level| *level > 0)
            .map(|level| level as u32);
        begin_concentration(state, actor, &ability, cast_level, log);
    }
    state.refresh_schema_version();
    Ok(())
}

pub(super) fn active_long_cast(
    state: &EncounterState,
    id: &str,
) -> Result<(usize, crate::long_cast::EncounterCast)> {
    use crate::long_cast::{CastStatus, CONCENTRATION_PREFIX};
    let cast = state
        .casting
        .as_ref()
        .and_then(|casting| casting.casts.get(id))
        .with_context(|| format!("no attached long casting with ID `{id}`"))?;
    if cast.progress.status != CastStatus::Casting {
        bail!("this long casting is no longer active");
    }
    let actor = casting_actor(state, &cast.progress.recipe.caster_id)?;
    let marker = format!("{CONCENTRATION_PREFIX}{id}");
    let focus = state.concentration.get(&state.combatants[actor].name);
    if focus.and_then(|focus| focus.ability.as_deref()) != Some(marker.as_str()) {
        bail!("the caster no longer has concentration for this casting");
    }
    Ok((actor, cast.clone()))
}

pub fn continue_long_cast(
    state: &mut EncounterState,
    id: &str,
    log: &mut dyn LogSink,
) -> Result<()> {
    continue_long_cast_with_rng(state, id, &mut seeded_rng(0), log)
}

pub fn continue_long_cast_with_rng(
    state: &mut EncounterState,
    id: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let (actor, mut cast) = active_long_cast(state, id)?;
    ensure_can_act(state, actor)?;
    if state.current_index() != Some(actor) {
        bail!("long casting continues during the caster's turn");
    }
    cast.spend_turn(state.round)?;
    let spell = state.combatants[actor]
        .find_owned_ability(&state.content, &cast.progress.recipe.spell_id)?;
    let marker = check_spell_turn(state, actor, &spell.ability, None, false)?;
    spend_action(state, actor, Activation::Action, log)?;
    record_spell_turn(state, actor, marker);
    let has_any_component = spell.ability.spell.as_ref().is_some_and(|s| {
        s.components.verbal || s.components.somatic || s.components.material.is_some()
    });
    if try_spell_cast_reactions(
        state,
        SpellCastEvent {
            caster: actor,
            ability: &spell.ability,
            slot_level: cast.progress.recipe.slot_level,
            spent_cost: None,
            cast_marker: marker,
            has_any_component,
        },
        rng,
        log,
    )? {
        cast.progress.status = crate::long_cast::CastStatus::Interrupted;
        state
            .casting
            .as_mut()
            .expect("cast is attached")
            .casts
            .insert(id.into(), cast);
        break_concentration_with_rng(state, actor, rng, log);
        return Ok(());
    }
    log.log(format_args!(
        "{} continues `{id}` ({} of {} seconds)",
        state.combatants[actor].name,
        cast.progress.elapsed_seconds,
        cast.progress.recipe.required_seconds,
    ));
    state
        .casting
        .as_mut()
        .expect("cast is attached")
        .casts
        .insert(id.into(), cast);
    Ok(())
}

pub fn finish_long_cast(
    state: &mut EncounterState,
    id: &str,
    confirm_manual: bool,
    log: &mut dyn LogSink,
) -> Result<()> {
    finish_long_cast_with_rng(state, id, confirm_manual, &mut seeded_rng(0), log)
}

pub fn finish_long_cast_with_rng(
    state: &mut EncounterState,
    id: &str,
    confirm_manual: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let (actor, mut cast) = active_long_cast(state, id)?;
    ensure_can_act(state, actor)?;
    if state.current_index() != Some(actor) || !cast.progress.ready_to_complete() {
        bail!("finish the long casting on the caster's turn once its full duration has elapsed");
    }
    if !confirm_manual {
        bail!("confirm the long spell's manual effects with --confirm-manual");
    }
    let recipe = &cast.progress.recipe;
    let cast_level = recipe
        .slot_level
        .filter(|level| *level > 0)
        .map(|level| level as u32);
    let resolved = state.combatants[actor].find_owned_ability(&state.content, &recipe.spell_id)?;
    let marker = check_spell_turn(state, actor, &resolved.ability, recipe.cost.as_ref(), false)?;
    if let Some(cost) = &recipe.cost {
        if !spend_cost(state, actor, cost, log)? {
            bail!("the spell's resource is no longer available");
        }
    }
    record_spell_turn(state, actor, marker);
    let has_any_component = resolved.ability.spell.as_ref().is_some_and(|s| {
        s.components.verbal || s.components.somatic || s.components.material.is_some()
    });
    if try_spell_cast_reactions(
        state,
        SpellCastEvent {
            caster: actor,
            ability: &resolved.ability,
            slot_level: recipe.slot_level,
            spent_cost: recipe.cost.as_ref(),
            cast_marker: marker,
            has_any_component,
        },
        rng,
        log,
    )? {
        cast.progress.status = crate::long_cast::CastStatus::Interrupted;
        state
            .casting
            .as_mut()
            .expect("cast is attached")
            .casts
            .insert(id.into(), cast);
        break_concentration_with_rng(state, actor, rng, log);
        return Ok(());
    }
    cast.progress.status = crate::long_cast::CastStatus::Completed;
    state
        .casting
        .as_mut()
        .expect("cast is attached")
        .casts
        .insert(id.into(), cast);
    if resolved.ability.concentration {
        begin_concentration_with_rng(state, actor, &resolved.ability, cast_level, rng, log);
    } else {
        break_concentration_with_rng(state, actor, rng, log);
    }
    log.log(format_args!(
        "MANUAL CONFIRMED: completed long casting `{id}`"
    ));
    Ok(())
}

pub(crate) fn interrupt_long_cast(
    state: &mut EncounterState,
    id: &str,
    log: &mut dyn LogSink,
) -> Result<()> {
    let (actor, _) = active_long_cast(state, id)?;
    break_concentration(state, actor, log);
    Ok(())
}

pub(super) fn break_concentration(state: &mut EncounterState, actor: usize, log: &mut dyn LogSink) {
    let mut rng = seeded_rng(0);
    break_concentration_with_rng(state, actor, &mut rng, log);
}

pub(super) fn break_concentration_with_rng(
    state: &mut EncounterState,
    actor: usize,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    let name = state.combatants[actor].name.clone();
    let Some(previous) = state.concentration.remove(&name) else {
        return;
    };
    if let Some(id) = previous
        .ability
        .as_deref()
        .and_then(|id| id.strip_prefix(crate::long_cast::CONCENTRATION_PREFIX))
    {
        if let Some(cast) = state
            .casting
            .as_mut()
            .and_then(|casting| casting.casts.get_mut(id))
        {
            if cast.progress.status == crate::long_cast::CastStatus::Casting {
                cast.progress.status = crate::long_cast::CastStatus::Interrupted;
                log.log(format_args!(
                    "{name}'s long casting is interrupted without spending its slot"
                ));
            }
        }
    }
    log.log(format_args!("{name}'s concentration ends"));
    let mut removed_conditions: Vec<(usize, String)> = Vec::new();
    for (idx, combatant) in state.combatants.iter_mut().enumerate() {
        let mut kept = Vec::new();
        for condition in combatant.conditions.drain(..) {
            if condition.concentration && condition.source.as_deref() == Some(name.as_str()) {
                log.log(format_args!(
                    "{} is no longer {}",
                    combatant.name, condition.condition
                ));
                removed_conditions.push((idx, condition.condition));
            } else {
                kept.push(condition);
            }
        }
        combatant.conditions = kept;
    }
    if let Some(condition_id) = state.content.rules.concentration_condition.clone() {
        state.combatants[actor]
            .conditions
            .retain(|condition| !condition.condition.eq_ignore_ascii_case(&condition_id));
    }
    for (idx, cond_id) in removed_conditions {
        handle_condition_removed(state, idx, &cond_id, rng, log);
    }
    zones::end_concentration_zones_with_rng(state, &name, rng, log);
    forms_env::dismiss_summons_for(
        state,
        &name,
        previous.ability.as_deref(),
        "concentration ended",
        log,
    );
}

pub(super) fn concentration_damage_check(
    state: &mut EncounterState,
    target: usize,
    damage: i32,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let name = state.combatants[target].name.clone();
    if !state.concentration.contains_key(&name) || damage <= 0 {
        return Ok(());
    }
    let dc = 10.max(damage / 2);
    let conc_tags = vec!["concentration".to_string()];
    let (mode, bonuses, advantages, disadvantages, auto_fail) = save_modifiers_with_tags(
        state,
        target,
        AbilityName::Con,
        &conc_tags,
        &score_context(&state.combatants[target]),
        rng,
    )?;
    if auto_fail {
        log.log(format_args!(
            "{name} automatically fails the concentration save (DC {dc})"
        ));
        break_concentration_with_rng(state, target, rng, log);
        return Ok(());
    }
    let bonus = state.combatants[target].save_bonus(AbilityName::Con);
    let result = roll_d20(
        state,
        target,
        bonus,
        mode,
        bonuses,
        advantages,
        disadvantages,
        rng,
    );
    log.log(format_args!(
        "{name} concentration save: {} vs DC {dc} {}",
        result.text(),
        if result.total >= dc { "PASS" } else { "FAIL" }
    ));
    if result.total < dc {
        break_concentration_with_rng(state, target, rng, log);
    }
    Ok(())
}
