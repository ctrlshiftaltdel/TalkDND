use super::*;

// ---------------------------------------------------------------------------
// Conditions
// ---------------------------------------------------------------------------

/// Removes and returns `(condition_id, display_name)` for the first active
/// condition on `target` whose definition (or implied chain) sets
/// `prevent_drop_to_zero: true`.
pub(super) fn consume_prevent_drop_to_zero(
    state: &mut EncounterState,
    target: usize,
) -> Option<(String, String)> {
    let mut chain = Vec::new();
    let mut matched = None;
    for (idx, active) in state.combatants[target].conditions.iter().enumerate() {
        chain.clear();
        collect_condition_chain(&state.content, &active.condition, &mut chain);
        if chain.iter().any(|id| {
            state
                .content
                .conditions
                .get(id)
                .is_some_and(|def| def.defense.prevent_drop_to_zero)
        }) {
            let label = state
                .content
                .conditions
                .get(&active.condition)
                .map(|def| def.display_name().to_string())
                .unwrap_or_else(|| active.condition.clone());
            matched = Some((idx, active.condition.clone(), label));
            break;
        }
    }
    let (idx, cond_id, label) = matched?;
    state.combatants[target].conditions.remove(idx);
    Some((cond_id, label))
}

/// Returns the active condition id granting typed immunity to `condition_id`
/// against `source_idx`'s creature type, if any.
pub(super) fn condition_granted_typed_immunity(
    state: &EncounterState,
    target: usize,
    condition_id: &str,
    source_idx: usize,
) -> Option<String> {
    let source_type = state.combatants[source_idx]
        .creature
        .creature_type
        .as_deref()?;
    let mut chain = Vec::new();
    for active in &state.combatants[target].conditions {
        chain.clear();
        collect_condition_chain(&state.content, &active.condition, &mut chain);
        for id in &chain {
            if let Some(def) = state.content.conditions.get(id) {
                for typed in &def.immune_conditions_from_types {
                    if typed
                        .conditions
                        .iter()
                        .any(|immune| immune.eq_ignore_ascii_case(condition_id))
                        && creature_type_matches(Some(source_type), &typed.creature_types)
                    {
                        return Some(active.condition.clone());
                    }
                }
            }
        }
    }
    None
}

/// Returns the active condition id or passive aura name granting immunity to `condition_id` on `target`, if any.
pub(super) fn condition_granted_immunity(
    state: &EncounterState,
    target: usize,
    condition_id: &str,
) -> Option<String> {
    let mut chain = Vec::new();
    for active in &state.combatants[target].conditions {
        chain.clear();
        collect_condition_chain(&state.content, &active.condition, &mut chain);
        for id in &chain {
            if let Some(def) = state.content.conditions.get(id) {
                if def
                    .immune_conditions
                    .iter()
                    .any(|immune| immune.eq_ignore_ascii_case(condition_id))
                {
                    return Some(active.condition.clone());
                }
            }
        }
    }
    for (bearer_idx, bearer) in state.combatants.iter().enumerate() {
        let actions = bearer.creature.actions.as_deref().unwrap_or(&[]);
        let features = bearer.creature.features.as_deref().unwrap_or(&[]);
        for entry in actions.iter().chain(features.iter()) {
            let ability: &Ability = match entry {
                AbilityEntry::Inline(ability) => ability,
                AbilityEntry::Ref(reference) => {
                    let Some(ability) = state.content.abilities.get(&reference.reference) else {
                        continue;
                    };
                    ability
                }
            };
            if ability.activation != Activation::Passive {
                continue;
            }
            let Some(aura) = &ability.aura else {
                continue;
            };
            if aura.condition_immunities.is_empty()
                || !aura_matches_recipient(state, bearer_idx, target, aura)
            {
                continue;
            }
            if aura
                .condition_immunities
                .iter()
                .any(|immune| immune.eq_ignore_ascii_case(condition_id))
            {
                return Some(format!("{} ({})", ability.display_name(), bearer.name));
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_condition_internal(
    state: &mut EncounterState,
    target: usize,
    condition_id: &str,
    source: Option<usize>,
    linked: Option<String>,
    duration: Option<Duration>,
    until_subject: Option<String>,
    save_ends: Option<(AbilityName, i32, SaveEndsAt)>,
    ends_on: Vec<EndsOn>,
    created_by: Option<String>,
    cast_level: Option<u32>,
    concentration: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let Some(def) = state.content.conditions.get(condition_id) else {
        bail!("unknown condition `{condition_id}`");
    };
    let target_name = state.combatants[target].name.clone();
    if state.combatants[target].is_immune_to_condition(condition_id) {
        log.log(format_args!("{target_name} is immune to {condition_id}"));
        return Ok(());
    }
    if let Some(granting) = condition_granted_immunity(state, target, condition_id) {
        log.log(format_args!(
            "{target_name} is immune to {condition_id} ({granting})"
        ));
        return Ok(());
    }
    if let Some(src_idx) = source {
        if let Some(granting) =
            condition_granted_typed_immunity(state, target, condition_id, src_idx)
        {
            log.log(format_args!(
                "{target_name} is immune to {condition_id} ({granting})"
            ));
            return Ok(());
        }
    }
    let def = def.clone();
    let source_name = source.map(|index| state.combatants[index].name.clone());
    let duration = duration.or_else(|| def.duration_default.clone());
    let active_duration = duration.as_ref().map(|duration| {
        if let Some(until) = duration.until {
            let subject = until_subject.clone().unwrap_or_else(|| match until {
                DurationUntil::StartOfTargetNextTurn | DurationUntil::EndOfTargetNextTurn => {
                    target_name.clone()
                }
                DurationUntil::EndOfSourceNextTurn | DurationUntil::StartOfSourceNextTurn => {
                    source_name.clone().unwrap_or_else(|| target_name.clone())
                }
            });
            let end_round = next_named_turn_round(state, &subject);
            ActiveDuration::Until {
                until,
                subject,
                end_round,
            }
        } else {
            active_duration(duration, &target_name, state.round)
        }
    });
    let mut ends = ends_on;
    ends.extend(def.ends_on.iter().copied());
    ends.sort_by_key(|event| format!("{event:?}"));
    ends.dedup();
    let mut detail = String::new();
    if let Some(source) = &source_name {
        detail.push_str(&format!("; source: {source}"));
    }
    if let Some(linked) = &linked {
        detail.push_str(&format!("; linked: {linked}"));
    }
    if let Some(behavior) = condition_behavior(state, condition_id) {
        if behavior.cannot_target_source {
            detail.push_str("; cannot attack or damage the source");
        }
        if behavior.cannot_move_closer_to_source {
            detail.push_str("; cannot willingly move closer to the source");
        }
        if behavior.ends_when_source_dies {
            detail.push_str("; ends when the source dies");
        }
        if behavior.hidden {
            detail.push_str("; hidden from sight");
        }
    }
    let unique_per_source = state
        .content
        .conditions
        .get(condition_id)
        .is_some_and(|def| def.defense.unique_per_source);
    if unique_per_source {
        let new_target_name = state.combatants[target].name.clone();
        let to_clear: Vec<usize> = state
            .combatants
            .iter()
            .enumerate()
            .filter(|(idx, c)| {
                c.conditions.iter().any(|existing| {
                    existing.condition.eq_ignore_ascii_case(condition_id)
                        && (*idx == target
                            || source_name.as_deref().is_some_and(|src| {
                                existing
                                    .source
                                    .as_deref()
                                    .is_some_and(|es| es.eq_ignore_ascii_case(src))
                                    || c.name.eq_ignore_ascii_case(src)
                            })
                            || existing
                                .source
                                .as_deref()
                                .is_some_and(|es| es.eq_ignore_ascii_case(&new_target_name)))
                })
            })
            .map(|(idx, _)| idx)
            .collect();
        for idx in to_clear {
            remove_condition_from(state, idx, condition_id, "bond recast", log);
        }
    }
    let initial_charges = state
        .content
        .conditions
        .get(condition_id)
        .and_then(|def| def.defense.mirror_duplicates.as_ref())
        .map(|spec| spec.count);
    let active = ActiveCondition {
        condition: condition_id.to_string(),
        source: source_name,
        linked,
        duration: active_duration,
        save_ends: save_ends.map(|(ability, dc, at)| ActiveSaveEnds { ability, dc, at }),
        ends_on: ends,
        created_by,
        cast_level,
        concentration,
        applied_round: state.round,
        charges: initial_charges,
        notes: None,
    };
    if let Some(existing) = state.combatants[target]
        .conditions
        .iter_mut()
        .find(|existing| existing.condition.eq_ignore_ascii_case(condition_id))
    {
        *existing = active;
        log.log(format_args!(
            "{target_name}'s {condition_id} is refreshed{detail}"
        ));
    } else {
        state.combatants[target].conditions.push(active);
        log.log(format_args!("{target_name} is now {condition_id}{detail}"));
    }
    let incapacitated = has_flag(state, target, ConditionFlag::Incapacitated);
    let speed_zero = has_flag(state, target, ConditionFlag::SpeedZero);
    if incapacitated {
        clear_ready_if_any(state, target, "incapacitated", log);
    }
    if incapacitated && state.concentration.contains_key(&target_name) {
        break_concentration(state, target, log);
    }
    if incapacitated || speed_zero {
        let dodge_id = state
            .content
            .rules
            .basic_actions
            .as_ref()
            .and_then(|actions| actions.get("dodge"))
            .cloned()
            .unwrap_or_else(|| "dodging".to_string());
        if !condition_id.eq_ignore_ascii_case(&dodge_id)
            && state.combatants[target].has_condition(&state.content, &dodge_id)
        {
            let reason = if incapacitated {
                "incapacitated"
            } else {
                "speed reduced to 0"
            };
            remove_condition_from(state, target, &dodge_id, reason, log);
        }
    }
    maybe_fall_after_condition(state, target, rng, log)?;
    Ok(())
}

pub(super) fn next_named_turn_round(state: &EncounterState, subject: &str) -> u32 {
    if state.round == 0 || state.initiative.is_empty() {
        return state.round.saturating_add(1);
    }
    let Some(index) = state
        .combatants
        .iter()
        .position(|combatant| combatant.name.eq_ignore_ascii_case(subject))
    else {
        return state.round.saturating_add(1);
    };
    let Some(position) = state.initiative.iter().position(|entry| *entry == index) else {
        return state.round.saturating_add(1);
    };
    if position > state.turn {
        state.round
    } else {
        state.round.saturating_add(1)
    }
}

/// Applies any `ConditionDef.on_remove_condition` follow-up when `removed_id`
/// ends on `target`, provided `target` is still alive with `hp > 0`.
pub(super) fn handle_condition_removed(
    state: &mut EncounterState,
    target: usize,
    removed_id: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    if state.combatants[target].is_dead() || state.combatants[target].hp <= 0 {
        return;
    }
    let removed_def = state.content.conditions.get(removed_id);
    let lost_flight =
        removed_def.is_some_and(|def| def.movement.fly_speed_ft.is_some() || def.movement.hover);
    let follow_id = removed_def.and_then(|def| def.defense.on_remove_condition.clone());
    if lost_flight {
        let _ = maybe_fall_after_condition(state, target, rng, log);
    }
    let Some(follow_id) = follow_id else {
        return;
    };
    let _ = apply_condition_internal(
        state,
        target,
        &follow_id,
        None,
        None,
        None,
        None,
        None,
        Vec::new(),
        None,
        None,
        false,
        rng,
        log,
    );
}

/// Removes any active condition whose `ConditionDef.max_source_distance_ft`
/// is exceeded between the holder and the condition's `source` combatant
/// (e.g. Warding Bond > 60 ft).
pub(super) fn enforce_max_source_distance(state: &mut EncounterState, log: &mut dyn LogSink) {
    let Some(space) = state.space() else {
        return;
    };
    let spatial = spatial_query_enabled(state);
    let mut expired: Vec<(usize, String, i32, i32)> = Vec::new();
    for (holder_idx, holder) in state.combatants.iter().enumerate() {
        for active in &holder.conditions {
            let Some(max_ft) = state
                .content
                .conditions
                .get(&active.condition)
                .and_then(|def| def.defense.max_source_distance_ft)
            else {
                continue;
            };
            let Some(source_name) = active.source.as_deref() else {
                continue;
            };
            let Some(source_idx) = state
                .combatants
                .iter()
                .position(|c| c.name.eq_ignore_ascii_case(source_name))
            else {
                continue;
            };
            let dist = if spatial {
                spatial_body_distance(state, holder_idx, source_idx)
            } else {
                None
            }
            .or_else(|| {
                space.distance(&holder.position(), &state.combatants[source_idx].position())
            })
            .unwrap_or(i32::MAX);
            if dist > max_ft {
                expired.push((holder_idx, active.condition.clone(), dist, max_ft));
            }
        }
    }
    drop(space);
    for (holder_idx, cond_id, dist, max_ft) in expired {
        remove_condition_from(
            state,
            holder_idx,
            &cond_id,
            &format!("separated by {dist} ft (max {max_ft} ft)"),
            log,
        );
    }
}

/// Cleans up companion conditions on other combatants whose `linked` target
/// is `target` when `target` loses the last condition sharing `(source, created_by)`
/// (for example, clearing the caster's linked `bestow-curse-rider` when
/// `remove-curse` or `dispel-magic` ends `bestow-curse-necrotic` on the target).
pub(super) fn cleanup_linked_companion_conditions(
    state: &mut EncounterState,
    target: usize,
    removed_meta: &[(String, String)],
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    if removed_meta.is_empty() {
        return;
    }
    let target_name = state.combatants[target].name.clone();
    let mut seen: Vec<(String, String)> = Vec::new();
    for (source_name, created_by) in removed_meta {
        if seen
            .iter()
            .any(|(s, c)| s.eq_ignore_ascii_case(source_name) && c.eq_ignore_ascii_case(created_by))
        {
            continue;
        }
        seen.push((source_name.clone(), created_by.clone()));

        let still_present = state.combatants[target].conditions.iter().any(|condition| {
            condition
                .source
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(source_name))
                && condition
                    .created_by
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(created_by))
        });
        if still_present {
            continue;
        }

        for other in 0..state.combatants.len() {
            if other == target {
                continue;
            }
            let indices: Vec<usize> = state.combatants[other]
                .conditions
                .iter()
                .enumerate()
                .filter(|(_, condition)| {
                    condition
                        .source
                        .as_deref()
                        .is_some_and(|s| s.eq_ignore_ascii_case(source_name))
                        && condition
                            .created_by
                            .as_deref()
                            .is_some_and(|c| c.eq_ignore_ascii_case(created_by))
                        && condition
                            .linked
                            .as_deref()
                            .is_some_and(|linked| linked.eq_ignore_ascii_case(&target_name))
                })
                .map(|(idx, _)| idx)
                .collect();
            if indices.is_empty() {
                continue;
            }
            let other_name = state.combatants[other].name.clone();
            let mut removed_ids = Vec::with_capacity(indices.len());
            {
                let conditions = &mut state.combatants[other].conditions;
                for idx in indices.into_iter().rev() {
                    removed_ids.push(conditions.remove(idx).condition);
                }
            }
            for cond_id in removed_ids.into_iter().rev() {
                log.log(format_args!(
                    "{other_name} is no longer {cond_id} (linked target {target_name} cleared)"
                ));
                handle_condition_removed(state, other, &cond_id, rng, log);
            }
        }
    }
}

pub(super) fn remove_condition_from(
    state: &mut EncounterState,
    target: usize,
    condition_id: &str,
    reason: &str,
    log: &mut dyn LogSink,
) {
    let name = state.combatants[target].name.clone();
    let before = state.combatants[target].conditions.len();
    let was_exhaustion = condition_id.eq_ignore_ascii_case(exhaustion_condition_id(state));
    let removed_meta: Vec<(String, String)> = state.combatants[target]
        .conditions
        .iter()
        .filter(|condition| condition.condition.eq_ignore_ascii_case(condition_id))
        .filter_map(|condition| Some((condition.source.clone()?, condition.created_by.clone()?)))
        .collect();
    state.combatants[target]
        .conditions
        .retain(|condition| !condition.condition.eq_ignore_ascii_case(condition_id));
    if state.combatants[target].conditions.len() != before {
        log.log(format_args!(
            "{name} is no longer {condition_id} ({reason})"
        ));
        if was_exhaustion {
            let previous = state.combatants[target].exhaustion_level;
            state.combatants[target].exhaustion_level = 0;
            log.log(format_args!(
                "{name}'s exhaustion ends (level {previous} -> 0)"
            ));
        }
        let concentration_condition = state.content.rules.concentration_condition.clone();
        if concentration_condition
            .as_deref()
            .is_some_and(|condition| condition.eq_ignore_ascii_case(condition_id))
        {
            break_concentration(state, target, log);
        }
        let mut rng = seeded_rng(0);
        handle_condition_removed(state, target, condition_id, &mut rng, log);
        cleanup_linked_companion_conditions(state, target, &removed_meta, &mut rng, log);
    }
}

pub(super) fn exhaustion_effect_summary(state: &EncounterState, level: u32) -> String {
    let Some(rules) = state.content.rules.exhaustion.as_ref() else {
        return String::new();
    };
    let mut parts = Vec::new();
    if let Some(from) = rules.check_disadvantage_from {
        if level >= from {
            parts.push("ability-check disadvantage".to_string());
        }
    }
    if let Some(from) = rules.speed_halved_from {
        if level >= from {
            parts.push("Speed halved".to_string());
        }
    }
    if let Some(from) = rules.attack_save_disadvantage_from {
        if level >= from {
            parts.push("attack/save disadvantage".to_string());
        }
    }
    if let Some(from) = rules.hp_max_halved_from {
        if level >= from {
            parts.push("HP maximum halved".to_string());
        }
    }
    if let Some(from) = rules.speed_zero_from {
        if level >= from {
            parts.push("Speed 0".to_string());
        }
    }
    if let Some(penalty) = rules.d20_penalty_per_level {
        parts.push(format!(
            "{} to d20 tests",
            signed(-(penalty.max(0).saturating_mul(level as i32)))
        ));
    }
    if let Some(penalty) = rules.speed_penalty_per_level {
        parts.push(format!(
            "{} ft Speed",
            signed(-(penalty.max(0).saturating_mul(level as i32)))
        ));
    }
    parts.join(", ")
}

/// Set or clear the additive exhaustion level. The marker condition is kept in
/// sync so existing modifier/status paths see it.
pub(super) fn set_exhaustion_level(
    state: &mut EncounterState,
    index: usize,
    level: u32,
    reason: &str,
    log: &mut dyn LogSink,
) -> Result<()> {
    let rules = state.content.rules.exhaustion.clone().unwrap_or_default();
    let max = rules.max_level();
    if level > max {
        bail!("exhaustion level {level} is outside 0..={max} for this ruleset");
    }
    let condition_id = rules.condition_id().to_string();
    let name = state.combatants[index].name.clone();
    let previous = state.combatants[index].exhaustion_level;
    if level == 0 {
        state.combatants[index].exhaustion_level = 0;
        let before = state.combatants[index].conditions.len();
        state.combatants[index]
            .conditions
            .retain(|condition| !condition.condition.eq_ignore_ascii_case(&condition_id));
        if state.combatants[index].conditions.len() != before {
            log.log(format_args!(
                "{name} is no longer {condition_id} (level {previous} -> 0; {reason})"
            ));
        }
        return Ok(());
    }
    if !state.combatants[index].has_condition(&state.content, &condition_id) {
        let mut rng = seeded_rng(0);
        apply_condition_internal(
            state,
            index,
            &condition_id,
            None,
            None,
            Some(Duration {
                rounds: None,
                until: None,
                minutes: None,
                permanent: Some(true),
                ends_on: Vec::new(),
            }),
            None,
            None,
            Vec::new(),
            None,
            None,
            false,
            &mut rng,
            log,
        )?;
    }
    let rules = state.content.rules.exhaustion.clone().unwrap_or_default();
    let already_dead = state.combatants[index].is_dead();
    state.combatants[index].exhaustion_level = level;
    if level >= rules.death_level() {
        state.combatants[index].hp = 0;
        state.combatants[index].dead = true;
        if state.combatants[index].makes_death_saves() {
            state.combatants[index].death_saves.dead = true;
        }
        if !already_dead {
            log.log(format_args!("{name} dies from exhaustion (level {level})"));
            on_death(state, index, log);
        }
        return Ok(());
    }
    let max_hp = effective_max_hp(state, index);
    if state.combatants[index].hp > max_hp {
        state.combatants[index].hp = max_hp;
        log.log(format_args!(
            "{name}'s current HP is capped at the effective maximum {max_hp}"
        ));
    }
    let summary = exhaustion_effect_summary(state, level);
    if summary.is_empty() {
        log.log(format_args!("{name}'s exhaustion is now level {level}"));
    } else {
        log.log(format_args!(
            "{name}'s exhaustion is now level {level} ({summary})"
        ));
    }
    Ok(())
}

/// CLI `condition add`.
pub fn add_condition(
    state: &mut EncounterState,
    who: &str,
    condition_id: &str,
    options: &AddConditionOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let target = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    let source_sensitive = condition_behavior(state, condition_id).is_some_and(|behavior| {
        behavior.cannot_target_source
            || behavior.cannot_move_closer_to_source
            || behavior.ends_when_source_dies
    });
    if source_sensitive {
        for (label, name) in [
            ("source", options.source.as_deref()),
            ("linked", options.linked.as_deref()),
        ] {
            if let Some(name) = name {
                state.find_index(name).map_err(|_| {
                    anyhow!(
                        "unknown or ambiguous {label} `{name}` for `{condition_id}`; it must name exactly one existing combatant"
                    )
                })?;
            }
        }
    }
    let exhaustion_id = exhaustion_condition_id(state).to_string();
    if condition_id.eq_ignore_ascii_case(&exhaustion_id) {
        if let Some(level) = options.level {
            if level == 0 {
                bail!("exhaustion level must be between 1 and the ruleset maximum");
            }
            set_exhaustion_level(state, target, level, "set by command", log)?;
            return Ok(());
        }
        // No --level keeps the legacy manual-marker behavior: add/refresh the
        // condition without changing the exhaustion level.
    } else if options.level.is_some() {
        bail!("`level` only applies to exhaustion, not `{condition_id}`");
    }
    if options.rounds.is_none()
        && options.minutes.is_none()
        && options.until.is_none()
        && !options.permanent
        && state.content.conditions.get(condition_id).is_none()
    {
        bail!("unknown condition `{condition_id}`");
    }
    let until_subject = if options.until.is_some() {
        options
            .until_subject
            .as_deref()
            .map(|name| {
                state
                    .find_index(name)
                    .map(|index| state.combatants[index].name.clone())
                    .map_err(|error| anyhow!(error.to_string()))
            })
            .transpose()?
    } else {
        None
    };
    let duration = if let Some(rounds) = options.rounds {
        Some(Duration {
            rounds: Some(rounds),
            until: None,
            minutes: None,
            permanent: None,
            ends_on: Vec::new(),
        })
    } else if let Some(minutes) = options.minutes {
        Some(Duration {
            rounds: None,
            until: None,
            minutes: Some(minutes),
            permanent: None,
            ends_on: Vec::new(),
        })
    } else if let Some(until) = options.until {
        Some(Duration {
            rounds: None,
            until: Some(until),
            minutes: None,
            permanent: None,
            ends_on: Vec::new(),
        })
    } else if options.permanent {
        Some(Duration {
            rounds: None,
            until: None,
            minutes: None,
            permanent: Some(true),
            ends_on: Vec::new(),
        })
    } else {
        None
    };
    let source = options
        .source
        .as_deref()
        .map(|name| {
            state
                .find_index(name)
                .map_err(|error| anyhow!(error.to_string()))
        })
        .transpose()?;
    let linked = options
        .linked
        .as_deref()
        .map(|name| {
            state
                .find_index(name)
                .map(|index| state.combatants[index].name.clone())
                .map_err(|error| anyhow!(error.to_string()))
        })
        .transpose()?;
    let save_ends = options
        .save_ends
        .map(|(ability, dc)| (ability, dc, SaveEndsAt::EndOfTurn));
    apply_condition_internal(
        state,
        target,
        condition_id,
        source,
        linked,
        duration,
        until_subject,
        save_ends,
        Vec::new(),
        None,
        None,
        false,
        rng,
        log,
    )
}

/// CLI `condition remove`.
pub fn remove_condition(
    state: &mut EncounterState,
    who: &str,
    condition_id: &str,
    log: &mut dyn LogSink,
) -> Result<()> {
    let target = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    if condition_id.eq_ignore_ascii_case(exhaustion_condition_id(state))
        && state.combatants[target].exhaustion_level > 0
    {
        return set_exhaustion_level(state, target, 0, "removed by command", log);
    }
    remove_condition_from(state, target, condition_id, "removed by command", log);
    Ok(())
}
