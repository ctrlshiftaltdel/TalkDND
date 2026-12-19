use super::*;

// ---------------------------------------------------------------------------
// Initiative and turns
// ---------------------------------------------------------------------------

/// Rolls initiative for every non-dormant combatant.
pub fn init(
    state: &mut EncounterState,
    overrides: &[(usize, i32)],
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    init_with_modes(state, overrides, &[], rng, log)
}

/// [`init`] with per-combatant roll modes. 2024 PHB: a Surprised creature
/// rolls initiative with Disadvantage; Invisible creatures roll with Advantage.
pub fn init_with_modes(
    state: &mut EncounterState,
    overrides: &[(usize, i32)],
    modes: &[(usize, RollMode)],
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    state.initiative.clear();
    state.round = 1;
    state.turn = 0;
    state.turn_token = 0;
    state.outcome = None;
    if let Some(lair) = &mut state.lair {
        lair.triggered_round = None;
        lair.pending_round = None;
        lair.noticed_round = None;
    }

    let mut rows: Vec<(usize, i32, i32, bool)> = Vec::new();
    let count = state.combatants.len();
    for index in 0..count {
        state.combatants[index].initiative_total = None;
        state.combatants[index].legendary_after_turn_token = None;
        if state.combatants[index].dormant || state.combatants[index].is_dead() {
            continue;
        }
        let base_init = state.combatants[index].creature.init_bonus();
        if let Some((_, total)) = overrides.iter().find(|(target, _)| *target == index) {
            state.combatants[index].initiative_total = Some(*total);
            rows.push((index, *total, base_init, true));
            continue;
        }
        let mut has_advantage = modes
            .iter()
            .any(|(target, mode)| *target == index && *mode == RollMode::Advantage);
        let mut has_disadvantage = modes
            .iter()
            .any(|(target, mode)| *target == index && *mode == RollMode::Disadvantage);
        let mut extra_bonus = 0i32;
        if has_modifier_sources(state, index) {
            let context = PredicateContext::for_owner(index);
            let collected =
                collect_modifiers(state, index, ModifierApplies::Initiative, &context, None);
            for item in &collected {
                match item.modifier.effect {
                    ModifierEffect::Advantage => has_advantage = true,
                    ModifierEffect::Disadvantage => has_disadvantage = true,
                    ModifierEffect::Bonus | ModifierEffect::Penalty => {
                        if let Some(value) = &item.modifier.value {
                            let expr_owner = item.expr_owner.unwrap_or(index);
                            let expr_ctx = score_context(&state.combatants[expr_owner]);
                            let (_, expr) = evaluate_value(&expr_ctx, value)?;
                            let mut delta = expr.roll(rng).total;
                            if let Some(min_val) = item.modifier.min_value {
                                delta = delta.max(min_val);
                            }
                            if item.modifier.effect == ModifierEffect::Penalty {
                                delta = -delta;
                            }
                            extra_bonus += delta;
                        }
                    }
                    _ => {}
                }
            }
        }
        let mode = RollMode::from_flags(has_advantage, has_disadvantage);
        let effective_init = base_init + extra_bonus;
        let roll = D20Roll::roll(effective_init, mode, rng);
        state.combatants[index].initiative_total = Some(roll.total);
        log.log(format_args!(
            "Initiative {}: {}",
            state.combatants[index].name,
            roll.text()
        ));
        rows.push((index, roll.total, effective_init, false));
    }

    rows.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| {
                state.combatants[b.0]
                    .creature
                    .ability_modifier(AbilityName::Dex)
                    .cmp(
                        &state.combatants[a.0]
                            .creature
                            .ability_modifier(AbilityName::Dex),
                    )
            })
            .then_with(|| a.0.cmp(&b.0))
    });
    state.initiative = rows.iter().map(|(index, _, _, _)| *index).collect();
    if state.initiative.is_empty() {
        bail!("no non-dormant combatants to roll initiative for");
    }
    for (index, total, _, set) in rows {
        if set {
            log.log(format_args!(
                "Initiative {}: {total} (set)",
                state.combatants[index].name
            ));
        }
    }

    let first = state.initiative[0];
    if let Some(count) = state
        .effective_lair_actions()
        .map(|spec| spec.initiative_count)
    {
        let first_init = state.combatants[first].initiative_total.unwrap_or(0);
        if first_init < count {
            maybe_notify_lair_ready(state, state.round, log);
        }
    }
    let _ = start_turn(state, first, rng, log);
    if let Some(combatant) = state.combatants.get(first) {
        log.log(format_args!(
            "Round {} - {}'s turn",
            state.round, combatant.name
        ));
    }
    Ok(())
}

pub(super) fn eligible_for_turn(combatant: &CombatantState) -> bool {
    !combatant.dormant && !combatant.is_dead()
}

/// Ends the current turn and starts the next eligible one.
pub fn next_turn(
    state: &mut EncounterState,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if state.initiative.is_empty() {
        bail!("initiative has not been rolled; run `init` first");
    }
    let current = state
        .initiative
        .get(state.turn)
        .copied()
        .ok_or_else(|| anyhow!("turn index is outside the initiative order"))?;
    let old_round = state.round;
    let prev_init = state.combatants[current].initiative_total.unwrap_or(0);
    end_turn(state, current, rng, log)?;

    let len = state.initiative.len();
    let mut position = state.turn;
    let mut wrapped = false;
    let lair_count = state
        .effective_lair_actions()
        .map(|spec| spec.initiative_count);
    loop {
        let mut found = None;
        for _ in 0..len {
            position += 1;
            if position >= len {
                position = 0;
                if !wrapped {
                    wrapped = true;
                    state.round = state.round.saturating_add(1);
                    reset_round_state(state, rng, log);
                }
            }
            let candidate = state.initiative[position];
            if eligible_for_turn(&state.combatants[candidate]) {
                found = Some(candidate);
                break;
            }
        }
        let Some(next_index) = found else {
            bail!("no eligible combatant remains in the initiative order");
        };
        state.turn = position;
        if !wrapped && state.round == 0 {
            state.round = 1;
        }
        if let Some(count) = lair_count {
            let next_init = state.combatants[next_index].initiative_total.unwrap_or(0);
            if wrapped {
                if prev_init >= count {
                    maybe_notify_lair_ready(state, old_round, log);
                } else if next_init < count {
                    maybe_notify_lair_ready(state, state.round, log);
                }
            } else if prev_init >= count && next_init < count {
                maybe_notify_lair_ready(state, state.round, log);
            }
        }
        if !start_turn(state, next_index, rng, log) {
            // The automatic death save at the start of the turn killed this
            // combatant; keep advancing without running their turn.
            continue;
        }
        let name = state.combatants[next_index].name.clone();
        log.log(format_args!("Round {} - {name}'s turn", state.round));
        log_outcome(state, log);
        return Ok(());
    }
}

pub(super) fn reset_round_state(
    state: &mut EncounterState,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    for index in 0..state.combatants.len() {
        state.combatants[index]
            .once_used
            .retain(|key, _| !key.starts_with("round:"));
    }
    for index in 0..state.combatants.len() {
        recharge_resources(state, index, RechargePhase::Round, rng, log);
    }
    zones::expire_sourceless_zones_with_rng(state, rng, log);
}

pub(super) fn start_turn(
    state: &mut EncounterState,
    index: usize,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> bool {
    for combatant in &mut state.combatants {
        combatant.once_used.remove(TURN_BONUS_SPELL);
        combatant.once_used.remove(TURN_OTHER_SPELL);
        combatant.once_used.remove(TURN_SLOT_SPELL);
    }
    let mut speed = effective_speed(state, index);
    let encumbrance_pen = forms_env::encumbrance_speed_penalty(state, index);
    if encumbrance_pen > 0 {
        speed = (speed - encumbrance_pen).max(0);
    }
    if state.is_underwater() && !forms_env::has_swim_speed(&state.combatants[index]) {
        speed /= 2;
    }
    {
        let combatant = &mut state.combatants[index];
        combatant.action_used = false;
        combatant.bonus_action_used = false;
        combatant.extra_actions = 0;
        combatant.extra_action_exclude_tags.clear();
        combatant.extra_unarmed_strikes = 0;
        combatant.reaction_round = None;
        combatant.legendary_after_turn_token = None;
        combatant.weapon_swapped = false;
        combatant.speed_left = speed;
        combatant
            .once_used
            .retain(|key, _| !key.starts_with("turn:"));
    }
    if state.combatants[index].is_dead() {
        clear_ready_if_any(state, index, "dead", log);
        return false;
    }
    if state.combatants[index].dormant {
        clear_ready_if_any(state, index, "no longer active", log);
        return false;
    }
    expire_ready(state, index, log);
    expire_start_phases(state, index, log);
    expire_subject_conditions(state, index, UntilPhase::Start, log);
    recharge_resources(state, index, RechargePhase::Turn, rng, log);
    run_condition_triggers(state, index, TriggerWhen::StartOfTurn, rng, log);
    if state.combatants[index].is_dying() {
        let name = state.combatants[index].name.clone();
        log.log(format_args!(
            "{name} is dying and must make a death saving throw"
        ));
        let _ = death_save_at(state, index, rng, log);
        if state.combatants[index].is_dead() {
            clear_ready_if_any(state, index, "dead", log);
            return false;
        }
    }
    run_ready_triggers(state, ReadyTrigger::TurnStart, index, rng, log);
    if state.combatants[index].is_dead() {
        return false;
    }
    run_owned_triggers(state, index, TriggerWhen::StartOfTurn, None, rng, log);
    zones::expire_caster_zones_with_rng(state, index, rng, log);
    if let Err(error) = zones::auto_move_caster_zones(state, index, rng, log) {
        log.log(format_args!("ZONE TRIGGER ERROR: {error}"));
    }
    if let Err(error) = zones::fire_turn_start(state, index, rng, log) {
        log.log(format_args!("ZONE TRIGGER ERROR: {error}"));
    }
    true
}

pub(super) fn end_turn(
    state: &mut EncounterState,
    index: usize,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let missed = state.casting.as_ref().is_some_and(|casting| {
        casting.casts.values().any(|cast| {
            cast.progress.status == crate::long_cast::CastStatus::Casting
                && cast.progress.recipe.caster_id == state.combatants[index].creature_id()
                && (cast.last_action_round != Some(state.round)
                    || cast.progress.ready_to_complete())
        })
    });
    if missed {
        break_concentration_with_rng(state, index, rng, log);
    }
    zones_end::charge_caster_zones(state, index, log);
    run_owned_triggers(state, index, TriggerWhen::EndOfTurn, None, rng, log);
    run_condition_triggers(state, index, TriggerWhen::EndOfTurn, rng, log);
    zones::fire_turn_end(state, index, rng, log)?;
    expire_conditions(state, index, rng, log)?;
    expire_subject_conditions(state, index, UntilPhase::End, log);
    expire_bonus_dice(state, index, log);
    forms_env::tick_summon_durations(state, index, log);
    state.turn_token = state.turn_token.saturating_add(1);
    let ended_name = state.combatants[index].name.clone();
    let available: Vec<String> = (0..state.combatants.len())
        .filter(|&i| i != index)
        .filter_map(|i| {
            let combatant = &state.combatants[i];
            if !combatant.is_active() || is_incapacitated(state, i) {
                return None;
            }
            let pool = combatant.resources.get(LEGENDARY_ACTIONS_RESOURCE)?;
            if pool.current > 0 {
                Some(format!(
                    "{} ({}/{})",
                    combatant.name, pool.current, pool.max
                ))
            } else {
                None
            }
        })
        .collect();
    if !available.is_empty() {
        log.log(format_args!(
            "Legendary actions available after {ended_name}'s turn: {}",
            available.join(", ")
        ));
    }
    Ok(())
}

/// Resolves `LairActionsSpec::owner` (instance name or creature id) to a combatant index.
pub(super) fn resolve_lair_owner(state: &EncounterState, owner: &str) -> Option<usize> {
    let needle = owner.trim();
    if needle.is_empty() {
        return None;
    }
    if let Some(index) = state
        .combatants
        .iter()
        .position(|combatant| combatant.name.eq_ignore_ascii_case(needle))
    {
        return Some(index);
    }
    if let Some(index) = state.combatants.iter().position(|combatant| {
        combatant.creature.id.eq_ignore_ascii_case(needle) && combatant.is_active()
    }) {
        return Some(index);
    }
    if let Some(index) = state
        .combatants
        .iter()
        .position(|combatant| combatant.creature.id.eq_ignore_ascii_case(needle))
    {
        return Some(index);
    }
    state.find_index(needle).ok()
}

pub(super) fn lair_owner_available(state: &EncounterState, spec: &LairActionsSpec) -> bool {
    let Some(owner) = spec.owner.as_deref() else {
        return true;
    };
    let Some(index) = resolve_lair_owner(state, owner) else {
        return false;
    };
    state.combatants[index].is_active() && !is_incapacitated(state, index)
}

fn maybe_notify_lair_ready(state: &mut EncounterState, round: u32, log: &mut dyn LogSink) {
    let Some(spec) = state.effective_lair_actions().cloned() else {
        return;
    };
    if spec.actions.is_empty() {
        return;
    }
    if state.lair.as_ref().is_some_and(|lair| {
        lair.triggered_round == Some(round) || lair.noticed_round == Some(round)
    }) {
        return;
    }
    if !lair_owner_available(state, &spec) {
        return;
    }
    let last_id = state
        .lair
        .as_ref()
        .and_then(|lair| lair.last_action_id.clone());
    let available: Vec<String> = spec
        .actions
        .iter()
        .filter_map(|entry| state.content.resolve_ability(entry).ok())
        .filter(|resolved| {
            !(spec.no_consecutive_repeat
                && last_id
                    .as_deref()
                    .is_some_and(|last| last.eq_ignore_ascii_case(&resolved.ability.id)))
        })
        .map(|resolved| resolved.ability.id)
        .collect();
    if available.is_empty() {
        return;
    }
    let lair = state.lair.get_or_insert_with(|| LairRuntimeState {
        spec: Some(spec.clone()),
        ..LairRuntimeState::default()
    });
    lair.pending_round = Some(round);
    lair.noticed_round = Some(round);
    log.log(format_args!(
        "Lair action ready (initiative {}, round {}): {} — use `lair <ability-id> [targets...]`",
        spec.initiative_count,
        round,
        available.join(", ")
    ));
}

pub(super) fn expire_conditions(
    state: &mut EncounterState,
    index: usize,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if state.combatants[index].conditions.is_empty() {
        return Ok(());
    }
    let name = state.combatants[index].name.clone();
    let exhaustion_id = exhaustion_condition_id(state).to_string();
    let mut remove = Vec::new();
    let mut still_active = Vec::new();
    let mut expired_ids = Vec::new();
    let mut concentration_broken = false;
    let conditions = state.combatants[index].conditions.clone();
    for (position, mut instance) in conditions.into_iter().enumerate() {
        let mut expired = false;
        if let Some(save_ends) = instance.save_ends.clone() {
            let bonus = state.combatants[index].save_bonus(save_ends.ability);
            let roll = D20Roll::roll(bonus, RollMode::Normal, rng);
            log.log(format_args!(
                "{} save to end {}: {}",
                name,
                instance.condition,
                roll.vs_dc(save_ends.dc)
            ));
            if roll.total >= save_ends.dc {
                expired = true;
            }
        }
        if !expired {
            match instance.duration.as_mut() {
                Some(ActiveDuration::Rounds { remaining }) => {
                    if *remaining > 0 {
                        *remaining -= 1;
                    }
                    if *remaining == 0 {
                        expired = true;
                    }
                }
                Some(ActiveDuration::Minutes { remaining }) => {
                    if *remaining > 0 {
                        *remaining -= 1;
                    }
                    if *remaining == 0 {
                        expired = true;
                    }
                }
                Some(ActiveDuration::Until {
                    until,
                    subject,
                    end_round,
                }) => {
                    let is_end_phase = matches!(
                        until,
                        DurationUntil::EndOfSourceNextTurn | DurationUntil::EndOfTargetNextTurn
                    );
                    if is_end_phase
                        && subject.eq_ignore_ascii_case(&name)
                        && state.round >= *end_round
                    {
                        expired = true;
                    }
                }
                Some(ActiveDuration::Permanent) | None => {}
            }
        }
        if expired {
            remove.push(position);
            log.log(format_args!("{name} is no longer {}", instance.condition));
            if instance.condition.eq_ignore_ascii_case(&exhaustion_id) {
                let previous = state.combatants[index].exhaustion_level;
                state.combatants[index].exhaustion_level = 0;
                log.log(format_args!(
                    "{name}'s exhaustion ends (level {previous} -> 0)"
                ));
            }
            if instance.concentration {
                concentration_broken = true;
            }
            expired_ids.push(instance.condition);
        } else {
            instance.applied_round = instance.applied_round.min(state.round);
            still_active.push(instance);
        }
    }
    let _ = remove;
    if concentration_broken {
        still_active.retain(|condition| !condition.concentration);
    }
    state.combatants[index].conditions = still_active;
    for cond_id in expired_ids {
        handle_condition_removed(state, index, &cond_id, rng, log);
    }
    if concentration_broken {
        break_concentration(state, index, log);
    }
    Ok(())
}

pub(super) fn expire_start_phases(state: &mut EncounterState, index: usize, log: &mut dyn LogSink) {
    if state.combatants[index].conditions.is_empty() {
        return;
    }
    let name = state.combatants[index].name.clone();
    let mut keep = Vec::new();
    let mut expired_ids = Vec::new();
    for instance in state.combatants[index].conditions.clone() {
        let expired = match &instance.duration {
            Some(ActiveDuration::Until {
                until: DurationUntil::StartOfSourceNextTurn | DurationUntil::StartOfTargetNextTurn,
                subject,
                end_round,
            }) => subject.eq_ignore_ascii_case(&name) && state.round >= *end_round,
            _ => false,
        };
        if expired {
            log.log(format_args!("{name} is no longer {}", instance.condition));
            expired_ids.push(instance.condition);
        } else {
            keep.push(instance);
        }
    }
    state.combatants[index].conditions = keep;
    if !expired_ids.is_empty() {
        let mut rng = seeded_rng(0);
        for cond_id in expired_ids {
            handle_condition_removed(state, index, &cond_id, &mut rng, log);
        }
    }
}

fn expire_bonus_dice(state: &mut EncounterState, index: usize, log: &mut dyn LogSink) {
    if state.combatants[index].bonus_dice.is_empty() {
        return;
    }
    let name = state.combatants[index].name.clone();
    let mut keep = Vec::new();
    for mut entry in std::mem::take(&mut state.combatants[index].bonus_dice) {
        entry.remaining_rounds = entry.remaining_rounds.saturating_sub(1);
        if entry.remaining_rounds == 0 {
            log.log(format_args!(
                "{name}'s bonus die {} ({}) expires",
                entry.id, entry.die
            ));
        } else {
            keep.push(entry);
        }
    }
    state.combatants[index].bonus_dice = keep;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UntilPhase {
    Start,
    End,
}

/// Ends `Until` conditions held by another combatant when the named subject
/// reaches the matching phase. Conditions held by the subject itself are
/// handled by `expire_start_phases`/`expire_conditions`.
pub(super) fn expire_subject_conditions(
    state: &mut EncounterState,
    subject_index: usize,
    phase: UntilPhase,
    log: &mut dyn LogSink,
) {
    if state
        .combatants
        .iter()
        .all(|combatant| combatant.conditions.is_empty())
    {
        return;
    }
    let subject = state.combatants[subject_index].name.clone();
    for holder in 0..state.combatants.len() {
        if holder == subject_index {
            continue;
        }
        let holder_name = state.combatants[holder].name.clone();
        let mut concentration_broken = false;
        let mut keep = Vec::new();
        let mut expired_ids = Vec::new();
        for instance in state.combatants[holder].conditions.clone() {
            let expired = match &instance.duration {
                Some(ActiveDuration::Until {
                    until,
                    subject: named,
                    end_round,
                }) => {
                    let matches_phase = match phase {
                        UntilPhase::Start => matches!(
                            until,
                            DurationUntil::StartOfSourceNextTurn
                                | DurationUntil::StartOfTargetNextTurn
                        ),
                        UntilPhase::End => matches!(
                            until,
                            DurationUntil::EndOfSourceNextTurn | DurationUntil::EndOfTargetNextTurn
                        ),
                    };
                    matches_phase
                        && named.eq_ignore_ascii_case(&subject)
                        && state.round >= *end_round
                }
                _ => false,
            };
            if expired {
                log.log(format_args!(
                    "{holder_name} is no longer {}",
                    instance.condition
                ));
                if instance.concentration {
                    concentration_broken = true;
                }
                expired_ids.push(instance.condition);
            } else {
                keep.push(instance);
            }
        }
        state.combatants[holder].conditions = keep;
        if !expired_ids.is_empty() {
            let mut rng = seeded_rng(0);
            for cond_id in expired_ids {
                handle_condition_removed(state, holder, &cond_id, &mut rng, log);
            }
        }
        if concentration_broken {
            break_concentration(state, holder, log);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RechargePhase {
    Turn,
    Round,
}

pub(super) fn recharge_resources(
    state: &mut EncounterState,
    index: usize,
    phase: RechargePhase,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    if state.combatants[index].resources.is_empty() {
        return;
    }
    let name = state.combatants[index].name.clone();
    let ids: Vec<String> = state.combatants[index].resources.keys().cloned().collect();
    for id in ids {
        let resource = state.combatants[index]
            .resources
            .get(&id)
            .expect("resource id came from the same map");
        if resource.is_full() {
            continue;
        }
        let recharge = resource.recharge.clone();
        let applies = matches!(
            (phase, &recharge),
            (RechargePhase::Turn, Recharge::Turn) | (RechargePhase::Round, Recharge::Round)
        );
        if applies {
            restore_resource(state, index, &id, log);
            continue;
        }
        let in_range = match (&recharge, phase) {
            (Recharge::Single(minimum), RechargePhase::Turn) => rng.roll_die(6) >= *minimum,
            (Recharge::Range { min, max }, RechargePhase::Turn) => {
                let roll = rng.roll_die(6);
                roll >= *min && roll <= *max
            }
            _ => false,
        };
        if in_range {
            log.log(format_args!("{name} recharges {id}"));
            restore_resource(state, index, &id, log);
        }
    }
}

pub(super) fn restore_resource(
    state: &mut EncounterState,
    index: usize,
    id: &str,
    _log: &mut dyn LogSink,
) {
    if let Some(resource) = state.combatants[index].resources.get_mut(id) {
        resource.current = resource.max;
    }
}

// ---------------------------------------------------------------------------
// Combat outcome
// ---------------------------------------------------------------------------

pub fn combat_outcome(state: &EncounterState) -> Option<CombatOutcome> {
    let mut side: Option<&str> = None;
    for combatant in state
        .combatants
        .iter()
        .filter(|combatant| combatant.is_active())
    {
        match side {
            None => side = Some(combatant.side.as_str()),
            Some(known) if known == combatant.side.as_str() => {}
            Some(_) => return None,
        }
    }
    match side {
        None => Some(CombatOutcome::Draw),
        Some(side) => Some(CombatOutcome::Winner(side.to_string())),
    }
}

pub(super) fn log_outcome(state: &mut EncounterState, log: &mut dyn LogSink) {
    let outcome = combat_outcome(state);
    if outcome.is_some() && state.outcome != outcome {
        if let Some(outcome) = &outcome {
            log.log(format_args!("Outcome: {outcome}"));
        }
    }
    state.outcome = outcome;
}
