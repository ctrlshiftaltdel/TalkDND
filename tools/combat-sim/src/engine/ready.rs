use super::*;

// ---------------------------------------------------------------------------
// Ready actions (v1.5c)
// ---------------------------------------------------------------------------

/// Prepares one response. Setting Ready spends the holder's action; the
/// response itself spends the reaction when it triggers. Repeat, no-action,
/// incapacitated and no-reaction cases fail before any state change.
pub fn ready(
    state: &mut EncounterState,
    who: &str,
    options: &ReadyOptions,
    log: &mut dyn LogSink,
) -> Result<()> {
    ready_with_manual_confirmation(state, who, options, None, log)
}

pub(crate) fn ready_with_manual_confirmation(
    state: &mut EncounterState,
    who: &str,
    options: &ReadyOptions,
    manual_confirmation: Option<bool>,
    log: &mut dyn LogSink,
) -> Result<()> {
    let index = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, index)?;
    let name = state.combatants[index].name.clone();
    if state.combatants[index].ready.is_some() {
        bail!("`{name}` already has a readied action");
    }
    let max_responses = state
        .content
        .rules
        .ready
        .as_ref()
        .map(|rules| rules.max_responses())
        .unwrap_or(1);
    if max_responses != 1 {
        bail!("rules.ready.max_responses must be 1; got {max_responses}");
    }
    if state.combatants[index].action_used {
        bail!("`{name}` has already used an action this turn");
    }
    if has_flag(state, index, ConditionFlag::NoReactions) {
        bail!("`{name}` cannot use reactions");
    }
    let description = normalize_ready_description(&options.description)?;
    validate_ready_response(state, index, &options.response)?;
    let ready_ability = ready_ability(state, index, &options.response)?;
    if let Some(resolved) = &ready_ability {
        // Ready prepays the cast; run the same pre-cost `dispel_magic` check
        // the normal cast path runs so a failure spends nothing.
        super::abilities::ensure_dispel_caster_has_spellcasting(state, index, &resolved.ability)?;
    }
    let manual_confirmed = match &ready_ability {
        Some(resolved) => check_manual_spell_cast(&resolved.ability, false, manual_confirmation)?,
        None => false,
    };
    let ready_cost = ready_ability
        .as_ref()
        .and_then(|resolved| resolved.ability.cost.as_ref());
    let cast_marker = match &ready_ability {
        Some(resolved) => check_spell_turn(state, index, &resolved.ability, ready_cost, false)?,
        None => None,
    };

    // RAW: setting Ready casts/holds the spell. Pay its cost now, then spend
    // the action; a failed payment or action spend leaves no partial state.
    if let Some(cost) = ready_cost {
        if !spend_cost(state, index, cost, log)? {
            bail!(
                "`{}` cannot afford {} {}",
                state.combatants[index].name,
                cost.amount,
                cost.resource
            );
        }
    }
    if let Err(error) = spend_action(state, index, Activation::Action, log) {
        if let Some(cost) = ready_cost {
            refund_cost(state, index, cost);
        }
        return Err(error);
    }
    record_spell_turn(state, index, cast_marker);
    if let Some(resolved) = &ready_ability {
        if manual_confirmed {
            log.log(format_args!(
                "MANUAL CONFIRMED: {}",
                resolved.ability.display_name()
            ));
        }
        if resolved.ability.concentration {
            let cast_level = resolved
                .ability
                .slot_level
                .filter(|level| *level > 0)
                .map(|level| level as u32);
            begin_concentration(state, index, &resolved.ability, cast_level, log);
        }
    }

    let expires_round = next_named_turn_round(state, &name);
    let summary = describe_ready_response(&options.response);
    state.combatants[index].ready = Some(ReadyState {
        trigger: options.trigger,
        description: description.clone(),
        response: options.response.clone(),
        set_round: state.round,
        expires_round,
    });
    log.log(format_args!(
        "{name} readies {summary} (trigger {}: {description})",
        options.trigger.as_str()
    ));
    Ok(())
}

pub(super) fn ready_ability(
    state: &EncounterState,
    holder: usize,
    response: &ReadyResponse,
) -> Result<Option<ResolvedAbility>> {
    let ReadyResponse::Ability { ability, .. } = response else {
        return Ok(None);
    };
    Ok(Some(
        state.combatants[holder].find_owned_ability(&state.content, ability)?,
    ))
}

pub(super) fn ready_ability_concentration_active(
    state: &EncounterState,
    holder: usize,
    ability: &str,
) -> bool {
    state
        .concentration
        .get(&state.combatants[holder].name)
        .and_then(|concentration| concentration.ability.as_deref())
        .is_some_and(|active| active.eq_ignore_ascii_case(ability))
}

pub(super) fn refund_cost(state: &mut EncounterState, owner: usize, cost: &AbilityCost) {
    if let Some(resource) = state.combatants[owner].resources.get_mut(&cost.resource) {
        let amount = i32::try_from(cost.amount).unwrap_or(i32::MAX);
        resource.current = resource.current.saturating_add(amount).min(resource.max);
    }
}

/// Fires the holder's prepared response explicitly (DM trigger). A legal
/// refusal keeps the ready and spends no reaction; the reason is logged.
pub fn trigger_ready(
    state: &mut EncounterState,
    who: &str,
    source: Option<&str>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<ReadyOutcome> {
    let index = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    let source = match source {
        Some(source) => Some(
            state
                .find_index(source)
                .map_err(|error| anyhow!(error.to_string()))?,
        ),
        None => None,
    };
    trigger_ready_at(state, index, source, None, rng, log)
}

/// Clears a prepared response without triggering it. Returns whether one was
/// present.
pub fn clear_ready(
    state: &mut EncounterState,
    who: &str,
    reason: &str,
    log: &mut dyn LogSink,
) -> Result<bool> {
    let index = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    Ok(clear_ready_if_any(state, index, reason, log))
}

pub(super) fn clear_ready_if_any(
    state: &mut EncounterState,
    index: usize,
    reason: &str,
    log: &mut dyn LogSink,
) -> bool {
    let name = state.combatants[index].name.clone();
    if state.combatants[index].ready.is_some() {
        log.log(format_args!(
            "{name}'s readied action is cleared ({reason})"
        ));
        end_ready_concentration(state, index, reason, log);
        state.combatants[index].ready = None;
        true
    } else {
        false
    }
}

pub(super) fn expire_ready(
    state: &mut EncounterState,
    index: usize,
    log: &mut dyn LogSink,
) -> bool {
    let name = state.combatants[index].name.clone();
    if state.combatants[index].ready.is_some() {
        log.log(format_args!(
            "{name}'s readied action expires (start of their next turn)"
        ));
        end_ready_concentration(state, index, "start of their next turn", log);
        state.combatants[index].ready = None;
        true
    } else {
        false
    }
}

/// Ends the concentration that a readied spell started, but only when the
/// holder is still concentrating on that exact ability. A replacement or a
/// different concentration is left untouched.
pub(super) fn end_ready_concentration(
    state: &mut EncounterState,
    index: usize,
    reason: &str,
    log: &mut dyn LogSink,
) {
    let name = state.combatants[index].name.clone();
    let Some(ability) =
        state.combatants[index]
            .ready
            .as_ref()
            .and_then(|ready| match &ready.response {
                ReadyResponse::Ability { ability, .. } => Some(ability.clone()),
                _ => None,
            })
    else {
        return;
    };
    let Ok(resolved) = state.combatants[index].find_owned_ability(&state.content, &ability) else {
        return;
    };
    if !resolved.ability.concentration {
        return;
    }
    let active = state
        .concentration
        .get(&name)
        .and_then(|concentration| concentration.ability.as_deref())
        .is_some_and(|active| active.eq_ignore_ascii_case(&resolved.ability.id));
    if !active {
        return;
    }
    log.log(format_args!(
        "{name}'s readied spell concentration ends ({reason})"
    ));
    break_concentration(state, index, log);
}

pub(super) fn normalize_ready_description(text: &str) -> Result<String> {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        bail!("ready needs a non-empty --trigger description");
    }
    let mut bounded: String = collapsed.chars().take(160).collect();
    if collapsed.chars().count() > 160 {
        bounded.push('…');
    }
    Ok(bounded)
}

pub(super) fn validate_ready_response(
    state: &EncounterState,
    holder: usize,
    response: &ReadyResponse,
) -> Result<()> {
    match response {
        ReadyResponse::Attack { attack, target } => {
            state.combatants[holder].find_attack(attack)?;
            validate_ready_attack_target(state, holder, target.as_deref())?;
        }
        ReadyResponse::Unarmed { target } => {
            unarmed_profile(state, holder)?;
            validate_ready_attack_target(state, holder, target.as_deref())?;
        }
        ReadyResponse::Ability { ability, target } => {
            let resolved = state.combatants[holder].find_owned_ability(&state.content, ability)?;
            if resolved.ability.activation != Activation::Action {
                bail!(
                    "`{ability}` is a {} ability; only an action can be readied",
                    activation_label(resolved.ability.activation)
                );
            }
            if let Some(cost) = &resolved.ability.cost {
                if !can_afford(state, holder, cost) {
                    bail!(
                        "`{}` cannot afford {} {}",
                        state.combatants[holder].name,
                        cost.amount,
                        cost.resource
                    );
                }
            }
            let target_type = resolved
                .ability
                .target
                .clone()
                .unwrap_or_default()
                .target_type;
            match target_type {
                TargetType::SelfTarget => {
                    if is_self_source_area(&resolved.ability) {
                        // The stored target is the aim anchor for a
                        // self-origin area, not a spell target.
                        if let Some(target) = target {
                            state
                                .find_index(target)
                                .map_err(|error| anyhow!(error.to_string()))?;
                        }
                    } else if target.is_some() {
                        bail!("`{ability}` targets self and does not take --target");
                    }
                }
                TargetType::Zone => {
                    let label = target.as_deref().ok_or_else(|| {
                        anyhow!(
                            "readied area ability `{ability}` needs --target <zone|X,Y|creature>"
                        )
                    })?;
                    resolve_area_center(state, label)?;
                }
                TargetType::Creature => {
                    if let Some(target) = target {
                        state
                            .find_index(target)
                            .map_err(|error| anyhow!(error.to_string()))?;
                    }
                }
            }
        }
        ReadyResponse::Move { zone, cell } => {
            let target = ready_move_target(zone.as_deref(), *cell)?;
            let mut silent = Vec::new();
            if resolve_move_destination(state, holder, &target, true, &mut silent)?.is_none() {
                bail!("readied move destination is already the holder's position");
            }
        }
    }
    Ok(())
}

pub(super) fn validate_ready_attack_target(
    state: &EncounterState,
    holder: usize,
    target: Option<&str>,
) -> Result<()> {
    let Some(target) = target else {
        return Ok(());
    };
    let target = state
        .find_index(target)
        .map_err(|error| anyhow!(error.to_string()))?;
    if target == holder {
        bail!("a creature cannot ready an attack against itself");
    }
    if !hostile_to(state, holder, target) {
        bail!(
            "`{}` is not hostile to `{}`",
            state.combatants[target].name,
            state.combatants[holder].name
        );
    }
    Ok(())
}

pub(super) fn activation_label(activation: Activation) -> &'static str {
    match activation {
        Activation::Action => "action",
        Activation::Bonus => "bonus-action",
        Activation::Reaction => "reaction",
        Activation::Passive => "passive",
        Activation::Free => "free",
        Activation::Legendary => "legendary-action",
        Activation::Lair => "lair-action",
    }
}

pub(super) fn describe_ready_response(response: &ReadyResponse) -> String {
    let target_suffix = |target: &Option<String>| {
        target
            .as_ref()
            .map(|target| format!(" against {target}"))
            .unwrap_or_default()
    };
    match response {
        ReadyResponse::Attack { attack, target } => {
            format!("weapon attack `{attack}`{}", target_suffix(target))
        }
        ReadyResponse::Unarmed { target } => {
            format!("unarmed strike{}", target_suffix(target))
        }
        ReadyResponse::Ability { ability, target } => {
            format!("ability `{ability}`{}", target_suffix(target))
        }
        ReadyResponse::Move {
            zone: Some(zone), ..
        } => format!("a move to zone `{zone}`"),
        ReadyResponse::Move {
            cell: Some([x, y]), ..
        } => format!("a move to cell ({x},{y})"),
        ReadyResponse::Move { .. } => "a move".to_string(),
    }
}

pub(super) fn ready_move_target(zone: Option<&str>, cell: Option<[i32; 2]>) -> Result<MoveTarget> {
    match (zone, cell) {
        (Some(zone), None) => Ok(MoveTarget::Zone(zone.to_string())),
        (None, Some([x, y])) => Ok(MoveTarget::Cell(x, y)),
        _ => bail!("a readied move needs exactly one of --zone or --to"),
    }
}

pub(super) fn trigger_ready_at(
    state: &mut EncounterState,
    index: usize,
    source: Option<usize>,
    automatic: Option<ReadyTrigger>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<ReadyOutcome> {
    let name = state.combatants[index].name.clone();
    let Some(ready) = state.combatants[index].ready.clone() else {
        bail!("`{name}` has no readied action");
    };
    if state.combatants[index].is_dead() {
        clear_ready_if_any(state, index, "dead", log);
        return Ok(ReadyOutcome::Expired);
    }
    if state.combatants[index].dormant {
        clear_ready_if_any(state, index, "no longer active", log);
        return Ok(ReadyOutcome::Expired);
    }
    if is_incapacitated(state, index) {
        clear_ready_if_any(state, index, "incapacitated", log);
        return Ok(ReadyOutcome::Expired);
    }
    if state.combatants[index].hp <= 0 {
        clear_ready_if_any(state, index, "0 HP", log);
        return Ok(ReadyOutcome::Expired);
    }
    if ready.expires_round > 0 && state.round > ready.expires_round {
        clear_ready_if_any(state, index, "expired", log);
        return Ok(ReadyOutcome::Expired);
    }
    if !state.combatants[index].has_reaction(state.round)
        || has_flag(state, index, ConditionFlag::NoReactions)
    {
        let reason = format!("`{name}` has no reaction available");
        log.log(format_args!("{name}'s readied action is refused: {reason}"));
        return Ok(ReadyOutcome::Refused(reason));
    }
    if let Some(kind) = automatic {
        if !confirm_player_reaction(state, index, "Ready", || {
            format!("ready:{kind:?}:{source:?}:{}", ready.description)
        }) {
            return Ok(ReadyOutcome::Refused("player confirmation required".into()));
        }
    }
    let trigger_label = automatic.map(ReadyTrigger::as_str).unwrap_or("explicit");
    log.log(format_args!(
        "{name}'s readied action triggers ({trigger_label}: {})",
        ready.description
    ));
    state.ready_in_progress = true;
    let result = execute_ready_response(state, index, &ready.response, source, rng, log);
    state.ready_in_progress = false;
    match result {
        Ok(()) => {
            state.combatants[index].reaction_round = Some(state.round);
            state.combatants[index].ready = None;
            log.log(format_args!(
                "{name} uses their reaction for the readied response"
            ));
            Ok(ReadyOutcome::Triggered)
        }
        Err(error) => {
            let reason = error.to_string();
            log.log(format_args!("{name}'s readied action is refused: {reason}"));
            Ok(ReadyOutcome::Refused(reason))
        }
    }
}

pub(super) fn execute_ready_response(
    state: &mut EncounterState,
    holder: usize,
    response: &ReadyResponse,
    source: Option<usize>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    match response {
        ReadyResponse::Attack { attack, target } => {
            let target = resolve_ready_target(state, holder, target.as_deref(), source, "attack")?;
            ensure_ready_attack_target(state, holder, target)?;
            let profile = AttackProfile::from_attack(state.combatants[holder].find_attack(attack)?);
            resolve_attack(
                state,
                holder,
                target,
                &profile,
                None,
                &AttackOptions::default(),
                rng,
                log,
                true,
                false,
            )?;
            log_outcome(state, log);
        }
        ReadyResponse::Unarmed { target } => {
            let target = resolve_ready_target(state, holder, target.as_deref(), source, "attack")?;
            ensure_ready_attack_target(state, holder, target)?;
            let profile = unarmed_profile(state, holder)?;
            ensure_melee_reachable(state, holder, target, profile.reach)?;
            resolve_attack(
                state,
                holder,
                target,
                &profile,
                None,
                &AttackOptions::default(),
                rng,
                log,
                true,
                false,
            )?;
            log_outcome(state, log);
        }
        ReadyResponse::Ability { ability, target } => {
            let resolved = state.combatants[holder].find_owned_ability(&state.content, ability)?;
            if resolved.ability.activation != Activation::Action {
                bail!(
                    "`{ability}` is a {} ability; only an action can be readied",
                    activation_label(resolved.ability.activation)
                );
            }
            let effect_source = EffectSource::from_ability(&resolved.ability, &resolved.params);
            let target_type = resolved
                .ability
                .target
                .clone()
                .unwrap_or_default()
                .target_type;
            let mut targets = Vec::new();
            let mut zone_center = None;
            match target_type {
                TargetType::SelfTarget => {
                    if is_self_source_area(&resolved.ability) {
                        if let Some(label) = target.as_deref() {
                            targets.push(resolve_ready_target(
                                state,
                                holder,
                                Some(label),
                                source,
                                "ability",
                            )?);
                        }
                    }
                }
                TargetType::Zone => {
                    let label = target.as_deref().ok_or_else(|| {
                        anyhow!("readied area ability `{ability}` has no stored target")
                    })?;
                    zone_center = Some(resolve_area_center(state, label)?);
                }
                TargetType::Creature => {
                    let target =
                        resolve_ready_target(state, holder, target.as_deref(), source, "ability")?;
                    targets.push(target);
                }
            }
            if !is_self_source_area(&resolved.ability) {
                let damaging = effects_have_damage(&resolved.ability.effects);
                for target in &targets {
                    ensure_not_charmed_target(state, holder, *target, damaging)?;
                }
            }
            if resolved.ability.concentration
                && !ready_ability_concentration_active(state, holder, &resolved.ability.id)
            {
                bail!("the readied spell's concentration is no longer active");
            }
            use_resolved_ability(
                state,
                holder,
                &resolved,
                &effect_source,
                &targets,
                zone_center.as_ref(),
                &AttackOptions::default(),
                None,
                &CastParams::default(),
                AbilitySettlement::prepaid(),
                rng,
                log,
            )?;
            log_outcome(state, log);
        }
        ReadyResponse::Move { zone, cell } => {
            let target = ready_move_target(zone.as_deref(), *cell)?;
            move_to_at(state, holder, &target, false, rng, log)?;
        }
    }
    Ok(())
}

pub(super) fn resolve_ready_target(
    state: &EncounterState,
    holder: usize,
    stored: Option<&str>,
    source: Option<usize>,
    what: &str,
) -> Result<usize> {
    if let Some(target) = stored {
        return state
            .find_index(target)
            .map_err(|error| anyhow!(error.to_string()));
    }
    if let Some(source) = source {
        return Ok(source);
    }
    bail!(
        "readied {what} needs a target: name one at ready time with --target or pass --source to `trigger` (holder `{}`)",
        state.combatants[holder].name
    )
}

pub(super) fn ensure_ready_attack_target(
    state: &EncounterState,
    holder: usize,
    target: usize,
) -> Result<()> {
    ensure_targetable(state, target)?;
    ensure_not_charmed_target(state, holder, target, true)?;
    if holder == target {
        bail!("a creature cannot attack itself");
    }
    if !hostile_to(state, holder, target) {
        bail!(
            "`{}` is not hostile to `{}`",
            state.combatants[target].name,
            state.combatants[holder].name
        );
    }
    Ok(())
}

/// Automatic triggers from an enemy attack, ability or turn start.
pub(super) fn run_ready_triggers(
    state: &mut EncounterState,
    kind: ReadyTrigger,
    actor: usize,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    if state.ready_in_progress {
        return;
    }
    let Some(actor_state) = state.combatants.get(actor) else {
        return;
    };
    if actor_state.is_dead() || actor_state.dormant {
        return;
    }
    let actor_side = actor_state.side.clone();
    let candidates: Vec<usize> = state
        .combatants
        .iter()
        .enumerate()
        .filter(|(index, combatant)| {
            *index != actor
                && combatant.side != actor_side
                && combatant
                    .ready
                    .as_ref()
                    .is_some_and(|ready| ready.trigger == kind)
        })
        .map(|(index, _)| index)
        .collect();
    for index in candidates {
        if state.combatants[index]
            .ready
            .as_ref()
            .is_none_or(|ready| ready.trigger != kind)
        {
            continue;
        }
        let _ = trigger_ready_at(state, index, Some(actor), Some(kind), rng, log);
    }
}

/// Automatic trigger for a mover crossing into a holder's reach/range. The
/// caller passes the position before the step, so a move that starts inside
/// reach does not count as entering it.
pub(super) fn run_enter_reach_triggers(
    state: &mut EncounterState,
    mover: usize,
    before: &Position,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    if state.ready_in_progress {
        return;
    }
    let Some(mover_state) = state.combatants.get(mover) else {
        return;
    };
    if mover_state.is_dead() || mover_state.dormant {
        return;
    }
    let mover_side = mover_state.side.clone();
    let candidates: Vec<usize> = state
        .combatants
        .iter()
        .enumerate()
        .filter(|(index, combatant)| {
            *index != mover
                && combatant.side != mover_side
                && combatant
                    .ready
                    .as_ref()
                    .is_some_and(|ready| ready.trigger == ReadyTrigger::EnterReach)
        })
        .map(|(index, _)| index)
        .collect();
    for index in candidates {
        let Some(ready) = state.combatants[index].ready.clone() else {
            continue;
        };
        if ready.trigger != ReadyTrigger::EnterReach {
            continue;
        }
        if state.combatants[mover].is_dead() || state.combatants[mover].hp <= 0 {
            break;
        }
        let reach = ready_watch_reach(state, index, &ready.response);
        let after = state.combatants[mover].position();
        let Some(now) = ready_distance_to_position(state, index, &after) else {
            continue;
        };
        let Some(was) = ready_distance_to_position(state, index, before) else {
            continue;
        };
        if was <= reach || now > reach {
            continue;
        }
        let _ = trigger_ready_at(
            state,
            index,
            Some(mover),
            Some(ReadyTrigger::EnterReach),
            rng,
            log,
        );
    }
}

pub(super) fn ready_watch_reach(
    state: &EncounterState,
    holder: usize,
    response: &ReadyResponse,
) -> i32 {
    match response {
        ReadyResponse::Attack { attack, .. } => state.combatants[holder]
            .find_attack(attack)
            .ok()
            .map(|attack| {
                let reach = attack.reach.unwrap_or(5);
                match attack.kind {
                    AttackKind::Melee => reach,
                    AttackKind::Ranged => attack.range.map(|range| range[0]).unwrap_or(reach),
                    AttackKind::MeleeOrRanged => {
                        reach.max(attack.range.map(|range| range[0]).unwrap_or(reach))
                    }
                }
            })
            .unwrap_or(5),
        ReadyResponse::Unarmed { .. } => unarmed_profile(state, holder)
            .map(|profile| profile.reach)
            .unwrap_or(5),
        ReadyResponse::Ability { ability, .. } => state.combatants[holder]
            .find_owned_ability(&state.content, ability)
            .ok()
            .and_then(|resolved| resolved.ability.range)
            .filter(|range| *range > 0)
            .unwrap_or(5),
        ReadyResponse::Move { .. } => 5,
    }
}

pub(super) fn ready_distance_to_position(
    state: &EncounterState,
    holder: usize,
    position: &Position,
) -> Option<i32> {
    if spatial_query_enabled(state) {
        if let Some(distance) = spatial_distance_to_position(state, holder, position) {
            return Some(distance);
        }
    }
    let space = state.space()?;
    let from = state.combatants[holder].position_ref();
    space.distance(from.as_ref(), position)
}

/// A resolved area centre. `creature` is `Some` only when the caller named a
/// creature; an explicit `x,y` or zone centre keeps the cell/zone floor.
#[derive(Debug, Clone)]
pub(super) struct AreaCenter {
    pub(super) position: Position,
    pub(super) creature: Option<usize>,
}

/// Resolves a zone id, `x,y` grid cell, or creature name to an area centre.
pub(super) fn resolve_area_center(state: &EncounterState, label: &str) -> Result<AreaCenter> {
    let label = label.trim();
    if let Some((x, y)) = label.split_once(',') {
        if let (Ok(x), Ok(y)) = (x.trim().parse::<i32>(), y.trim().parse::<i32>()) {
            return Ok(AreaCenter {
                position: Position::cell(x, y),
                creature: None,
            });
        }
    }
    if let Some(space) = state.space() {
        if space.has_zone(label) {
            return Ok(AreaCenter {
                position: Position::Zone {
                    zone: label.to_string(),
                },
                creature: None,
            });
        }
    }
    if let Ok(index) = state.find_index(label) {
        return Ok(AreaCenter {
            position: state.combatants[index].position(),
            creature: Some(index),
        });
    }
    bail!("unknown zone or area target `{label}`")
}

/// CLI `use <who> <attack-or-ability>`: falls back to a creature attack.
pub fn use_entry(
    state: &mut EncounterState,
    actor_name: &str,
    name: &str,
    targets: &[String],
    options: &UseOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    use_entry_with_manual_confirmation(state, actor_name, name, targets, options, None, rng, log)
}

pub(crate) fn use_entry_with_manual_confirmation(
    state: &mut EncounterState,
    actor_name: &str,
    name: &str,
    targets: &[String],
    options: &UseOptions,
    manual_confirmation: Option<bool>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if options.no_legendary_resist && options.use_legendary_resist {
        bail!("--no-legendary-resist and --use-legendary-resist cannot be used together");
    }
    let actor = state
        .find_index(actor_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    if state.combatants[actor].find_attack(name).is_ok() {
        let Some(target_name) = targets.first() else {
            bail!("attack `{name}` needs a target");
        };
        let target = state
            .find_index(target_name)
            .map_err(|error| anyhow!(error.to_string()))?;
        ensure_can_act(state, actor)?;
        ensure_targetable(state, target)?;
        ensure_not_charmed_target(state, actor, target, true)?;
        spend_action(state, actor, Activation::Action, log)?;
        let attack = state.combatants[actor].find_attack(name)?.clone();
        let profile = AttackProfile::from_attack(&attack);
        let attack_options = AttackOptions {
            advantage: options.advantage,
            disadvantage: options.disadvantage,
            multi: false,
            no_reactions: options.no_reactions,
            nonlethal: options.nonlethal,
            use_bi: false,
            use_inspiration: false,
        };
        let prev_lr = (
            state.no_legendary_resist_request,
            state.use_legendary_resist_request,
        );
        state.no_legendary_resist_request = options.no_legendary_resist;
        state.use_legendary_resist_request = options.use_legendary_resist;
        let result = resolve_attack(
            state,
            actor,
            target,
            &profile,
            None,
            &attack_options,
            rng,
            log,
            false,
            false,
        );
        state.no_legendary_resist_request = prev_lr.0;
        state.use_legendary_resist_request = prev_lr.1;
        result?;
        log_outcome(state, log);
        return Ok(());
    }
    use_ability_with_manual_confirmation(
        state,
        actor_name,
        name,
        options,
        manual_confirmation,
        rng,
        log,
    )
}
