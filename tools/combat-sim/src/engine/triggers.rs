use super::*;

pub(super) fn hostile_within_5(state: &EncounterState, index: usize) -> bool {
    let spatial = spatial_query_enabled(state);
    let Some(space) = state.space() else {
        return false;
    };
    let position = state.combatants[index].position_ref();
    state
        .combatants
        .iter()
        .enumerate()
        .any(|(other, combatant)| {
            other != index
                && combatant.is_active()
                && combatant.side != state.combatants[index].side
                && {
                    if spatial {
                        if let Some(distance) = spatial_body_distance(state, index, other) {
                            return distance <= 5;
                        }
                    }
                    let other_position = combatant.position_ref();
                    space
                        .distance(position.as_ref(), other_position.as_ref())
                        .is_some_and(|distance| distance <= 5)
                }
        })
}

#[allow(clippy::too_many_arguments)]
/// Whether a combatant has conditions or passive abilities that can emit
/// modifiers. AI uses this to take a cheap forecast path.
pub fn combatant_has_modifier_sources(state: &EncounterState, owner: usize) -> bool {
    has_modifier_sources(state, owner)
}

pub(super) fn has_modifier_sources(state: &EncounterState, owner: usize) -> bool {
    if !state.combatants[owner].conditions.is_empty()
        || state.combatants[owner].exhaustion_level > 0
    {
        return true;
    }
    state.has_static_modifier_sources(owner)
}

/// Resolves only the owned abilities that declare a trigger for `when`.
pub(super) fn trigger_abilities(
    state: &EncounterState,
    owner: usize,
    when: TriggerWhen,
) -> Vec<ResolvedAbility> {
    let combatant = &state.combatants[owner];
    let actions = combatant.creature.actions.as_deref().unwrap_or(&[]);
    let features = combatant.creature.features.as_deref().unwrap_or(&[]);
    let mut resolved = Vec::new();
    for entry in actions.iter().chain(features.iter()) {
        let matches = match entry {
            AbilityEntry::Inline(ability) => {
                ability.triggers.iter().any(|trigger| trigger.on == when)
            }
            AbilityEntry::Ref(reference) => state
                .content
                .abilities
                .get(&reference.reference)
                .is_some_and(|ability| ability.triggers.iter().any(|trigger| trigger.on == when)),
        };
        if matches {
            if let Ok(ability) = state.content.resolve_ability(entry) {
                resolved.push(ability);
            }
        }
    }
    resolved
}

#[derive(Clone, Copy)]
pub(super) enum DefensiveReactionEvent<'a> {
    Hit {
        attacker: usize,
        profile: &'a AttackProfile,
        facts: &'a AttackFacts,
        total: i32,
        ac: i32,
    },
    TargetedSpell {
        caster: usize,
        source: &'a EffectSource,
    },
}

pub(super) fn try_defensive_reaction(
    state: &mut EncounterState,
    target: usize,
    event: DefensiveReactionEvent<'_>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<bool> {
    if !state.combatants[target].has_reaction(state.round)
        || has_flag(state, target, ConditionFlag::NoReactions)
        || is_incapacitated(state, target)
        || state.combatants[target].dormant
    {
        return Ok(false);
    }
    let when = match event {
        DefensiveReactionEvent::Hit { .. } => TriggerWhen::OnHitTaken,
        DefensiveReactionEvent::TargetedSpell { .. } => TriggerWhen::OnTargetedSpell,
    };
    for resolved in trigger_abilities(state, target, when) {
        for (trigger_index, trigger) in resolved.ability.triggers.iter().enumerate() {
            if trigger.on != when
                || (!trigger.reaction && resolved.ability.activation != Activation::Reaction)
            {
                continue;
            }
            let key = format!("trigger:{target}:{}:{trigger_index}", resolved.ability.id);
            if !trigger_available(state, target, trigger, &key) {
                continue;
            }
            let cost = trigger.cost.as_ref().or(resolved.ability.cost.as_ref());
            if cost.is_some_and(|cost| !can_afford(state, target, cost)) {
                continue;
            }
            let Ok(cast_marker) = check_spell_turn(state, target, &resolved.ability, cost) else {
                continue;
            };

            let mut predicate = PredicateContext::for_owner(target);
            predicate.target = Some(target);
            let (attack, fingerprint) = match event {
                DefensiveReactionEvent::Hit {
                    attacker,
                    profile,
                    facts,
                    total,
                    ac,
                } => {
                    predicate.attacker = Some(attacker);
                    predicate.attack = facts.clone();
                    predicate.ability = profile.ability;
                    predicate.current_attack_total = Some(total);
                    predicate.current_ac = Some(ac);
                    predicate.slot_level = resolved.ability.slot_level;
                    predicate.source_tags = resolved.ability.tags.clone();
                    (Some(profile), format!("hit:{attacker}:{key}:{total}:{ac}"))
                }
                DefensiveReactionEvent::TargetedSpell { caster, source } => {
                    predicate.attacker = Some(caster);
                    predicate.source = Some(state.combatants[caster].name.clone());
                    predicate.slot_level = source.slot_level;
                    predicate.source_tags = source.tags.clone();
                    (None, format!("targeted:{caster}:{key}:{}", source.id))
                }
            };
            if let Some(condition) = &trigger.when {
                let tactical_ac_check = when == TriggerWhen::OnHitTaken
                    && matches!(condition, Predicate::WouldMissWithAcBonus(_))
                    && state.reaction_replay.is_some()
                    && state.combatants[target].is_pc();
                if !tactical_ac_check && !eval_predicate(state, condition, &predicate) {
                    continue;
                }
            }
            if !confirm_player_reaction(state, target, resolved.ability.display_name(), || {
                fingerprint
            }) {
                continue;
            }
            if let Some(cost) = cost {
                if !spend_cost(state, target, cost, log)? {
                    continue;
                }
            }
            spend_reaction(state, target, log)?;
            record_spell_turn(state, target, cast_marker);
            mark_trigger_used(state, target, trigger, &key);
            let owner_name = &state.combatants[target].name;
            log.log(format_args!(
                "{owner_name} uses {} (reaction)",
                resolved.ability.display_name()
            ));
            let effect_context = EffectContext {
                actor: target,
                target: Some(target),
                source: Some(EffectSource::from_ability(
                    &resolved.ability,
                    &resolved.params,
                )),
                attack: attack.cloned(),
                option: None,
                crit: false,
                damage_dealt: 0,
                damage_scale: 1.0,
                has_advantage: false,
                has_disadvantage: false,
            };
            apply_effects(state, &effect_context, &trigger.effects, rng, log)?;
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn trigger_available(
    state: &EncounterState,
    owner: usize,
    trigger: &Trigger,
    key: &str,
) -> bool {
    match trigger.once_per {
        Some(OncePer::Turn) => !state.combatants[owner]
            .once_used
            .contains_key(&turn_key(key)),
        Some(OncePer::Round) => state.combatants[owner]
            .once_used
            .get(&round_key(key))
            .is_none_or(|round| *round != state.round),
        None => true,
    }
}

pub(super) fn mark_trigger_used(
    state: &mut EncounterState,
    owner: usize,
    trigger: &Trigger,
    key: &str,
) {
    let round = state.round;
    mark_once(&mut state.combatants[owner], key, trigger.once_per, round);
}

pub(super) fn trigger_affordable(state: &EncounterState, owner: usize, trigger: &Trigger) -> bool {
    match &trigger.cost {
        Some(cost) => can_afford(state, owner, cost),
        None => true,
    }
}

pub(super) fn can_afford(state: &EncounterState, owner: usize, cost: &AbilityCost) -> bool {
    state.combatants[owner]
        .resources
        .get(&cost.resource)
        .is_some_and(|resource| resource.current >= i32::try_from(cost.amount).unwrap_or(i32::MAX))
}

/// Spends one `spell-slot-N` from `owner` (used by `heal --slot`).
pub fn spend_spell_slot(
    state: &mut EncounterState,
    owner_name: &str,
    level: i32,
    log: &mut dyn LogSink,
) -> Result<()> {
    let owner = state
        .find_index(owner_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    let cost = AbilityCost {
        resource: format!("spell-slot-{level}"),
        amount: 1,
    };
    let cast_marker = check_slot_spell_turn(state, owner, Some(&cost))?;
    if !spend_cost(state, owner, &cost, log)? {
        bail!(
            "`{}` has no level {level} spell slot left",
            state.combatants[owner].name
        );
    }
    record_spell_turn(state, owner, cast_marker);
    Ok(())
}

pub(super) fn spend_cost(
    state: &mut EncounterState,
    owner: usize,
    cost: &AbilityCost,
    log: &mut dyn LogSink,
) -> Result<bool> {
    let Some(resource) = state.combatants[owner].resources.get_mut(&cost.resource) else {
        bail!(
            "`{}` has no resource `{}`",
            state.combatants[owner].name,
            cost.resource
        );
    };
    let amount = i32::try_from(cost.amount).unwrap_or(i32::MAX);
    if resource.current < amount {
        return Ok(false);
    }
    resource.current -= amount;
    let name = state.combatants[owner].name.clone();
    log.log(format_args!(
        "{name} spends {} {}{}",
        cost.amount,
        cost.resource,
        if cost.amount == 1 { "" } else { "s" }
    ));
    Ok(true)
}

pub(super) fn apply_attack_damage_parts(
    state: &mut EncounterState,
    context: &EffectContext,
    parts: &[DamagePart],
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<i32> {
    let Some(target) = context.target else {
        return Ok(0);
    };
    if parts.is_empty() {
        return Ok(0);
    }
    let attack_mod = context
        .attack
        .as_ref()
        .map(|attack| attack.attack_modifier(&state.combatants[context.actor]))
        .unwrap_or(0);
    let expr_context = source_context(
        state,
        context.actor,
        context.source.as_ref(),
        Some(attack_mod),
        None,
    );
    let reroll = context.attack.as_ref().and_then(|attack| {
        attack
            .reroll_damage_below
            .map(|n| (n, false))
            .or(attack.damage_die_min.map(|n| (n, true)))
    });
    let mut rolls = Vec::new();
    for part in parts {
        let record = if let Some((n, floor)) = reroll {
            let expression = evaluate_dice(&expr_context, &part.dice)?;
            let mut record = if floor {
                expression.roll_floored(n, context.crit, rng)
            } else {
                expression.roll_rerolling(n, context.crit, rng)
            };
            if !log.enabled() {
                record.text.clear();
            }
            record
        } else if log.enabled() {
            roll_value(&expr_context, &part.dice, context.crit, rng)?.1
        } else {
            let expression = evaluate_dice(&expr_context, &part.dice)?;
            let total = if context.crit {
                expression.roll_doubled_total(rng)
            } else {
                expression.roll_total(rng)
            };
            RollRecord {
                formula: String::new(),
                dice: Vec::new(),
                modifier: expression.modifier,
                total,
                text: String::new(),
            }
        };
        rolls.push((record, part.damage_type.as_str().to_string()));
    }
    if let Some(attack) = context.attack.as_ref() {
        if attack.damage_modifier != 0 {
            if let Some((record, _)) = rolls.first_mut() {
                record.total += attack.damage_modifier;
                if log.enabled() {
                    record
                        .text
                        .push_str(&format!(" off-hand {:+}", attack.damage_modifier));
                }
            }
        }
    }
    if let Some(first) = parts.first() {
        if context.source.is_some() || has_modifier_sources(state, context.actor) {
            if let Some(bonus) = damage_roll_bonus(
                state,
                context.actor,
                context.source.as_ref(),
                Some(first.damage_type.as_str()),
                rng,
            )? {
                if let Some((record, _)) = rolls.first_mut() {
                    record.total += bonus.record.total;
                    if log.enabled() {
                        record.text.push_str(&format!(" +{}", bonus.record.total));
                    }
                }
            }
        }
    }
    let tags = context
        .source
        .as_ref()
        .map(|source| source.tags.clone())
        .unwrap_or_default();
    apply_damage_rolls(
        state,
        target,
        context.actor,
        rolls,
        &tags,
        context.crit,
        rng,
        log,
    )
}

pub(super) fn run_mastery_triggers(
    state: &mut EncounterState,
    attacker: usize,
    _target: usize,
    profile: &AttackProfile,
    base_context: &EffectContext,
    when: TriggerWhen,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let Some(mastery_id) = &profile.mastery else {
        return Ok(());
    };
    let Some(mastery) = state.content.masteries.get(mastery_id).cloned() else {
        return Ok(());
    };
    for (index, trigger) in mastery.triggers.iter().enumerate() {
        if trigger.on != when {
            continue;
        }
        let key = format!("mastery:{}:{index}", mastery.id);
        if !trigger_available(state, attacker, trigger, &key) {
            continue;
        }
        if !trigger_affordable(state, attacker, trigger) {
            continue;
        }
        let predicate_context = predicate_from_effect(state, base_context, profile.facts());
        if let Some(predicate) = &trigger.when {
            if !eval_predicate(state, predicate, &predicate_context) {
                continue;
            }
        }
        mark_trigger_used(state, attacker, trigger, &key);
        let source = EffectSource {
            id: mastery.id.clone(),
            name: mastery.display_name().to_string(),
            tags: Vec::new(),
            slot_level: None,
            concentration: false,
            params: BTreeMap::new(),
            duration: None,
            range: None,
            modifiers: mastery.modifiers.clone(),
        };
        let mut context = base_context.clone();
        context.source = Some(source);
        apply_effects(state, &context, &trigger.effects, rng, log)?;
    }
    Ok(())
}

pub(super) fn predicate_from_effect(
    _state: &EncounterState,
    context: &EffectContext,
    facts: AttackFacts,
) -> PredicateContext {
    let target = context.target;
    let attacker = if context.attack.is_some() {
        Some(context.actor)
    } else {
        None
    };
    PredicateContext {
        self_idx: context.actor,
        actor: context.actor,
        target,
        attacker,
        linked: None,
        source: None,
        attack: facts,
        has_advantage: context.has_advantage,
        has_disadvantage: context.has_disadvantage,
        damage_dealt: context.damage_dealt,
        slot_level: context.source.as_ref().and_then(|source| source.slot_level),
        current_attack_total: None,
        current_ac: None,
        ability: context.attack.as_ref().and_then(|attack| attack.ability),
        damage_type: None,
        source_tags: context
            .source
            .as_ref()
            .map(|source| source.tags.clone())
            .unwrap_or_default(),
    }
}

pub(super) fn run_owned_triggers_for(
    state: &mut EncounterState,
    owner: usize,
    when: TriggerWhen,
    target: Option<usize>,
    profile: &AttackProfile,
    base_context: &EffectContext,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let abilities = trigger_abilities(state, owner, when);
    if abilities.is_empty() {
        return Ok(());
    }
    for resolved in abilities {
        for (index, trigger) in resolved.ability.triggers.iter().enumerate() {
            if trigger.on != when {
                continue;
            }
            if trigger.reaction {
                continue;
            }
            if !trigger_affordable(state, owner, trigger) {
                continue;
            }
            let key = format!("trigger:{}:{}:{}", owner, resolved.ability.id, index);
            if !trigger_available(state, owner, trigger, &key) {
                continue;
            }
            let mut predicate_context = predicate_from_effect(state, base_context, profile.facts());
            predicate_context.target = target;
            predicate_context.self_idx = owner;
            predicate_context.actor = owner;
            if let Some(predicate) = &trigger.when {
                if !eval_predicate(state, predicate, &predicate_context) {
                    continue;
                }
            }
            if let Some(cost) = trigger
                .cost
                .clone()
                .or_else(|| resolved.ability.cost.clone())
            {
                if !spend_cost(state, owner, &cost, log).unwrap_or(false) {
                    continue;
                }
            }
            mark_trigger_used(state, owner, trigger, &key);
            let mut context = base_context.clone();
            context.actor = owner;
            context.target = target;
            context.source = Some(EffectSource::from_ability(
                &resolved.ability,
                &resolved.params,
            ));
            apply_effects(state, &context, &trigger.effects, rng, log)?;
        }
    }
    Ok(())
}

pub(super) fn run_owned_triggers(
    state: &mut EncounterState,
    owner: usize,
    when: TriggerWhen,
    _target: Option<usize>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    let abilities = trigger_abilities(state, owner, when);
    if abilities.is_empty() {
        return;
    }
    for resolved in abilities {
        for (index, trigger) in resolved.ability.triggers.iter().enumerate() {
            if trigger.on != when {
                continue;
            }
            let key = format!("trigger:{}:{}:{}", owner, resolved.ability.id, index);
            if !trigger_available(state, owner, trigger, &key) {
                continue;
            }
            if !trigger_affordable(state, owner, trigger) {
                continue;
            }
            let context = PredicateContext {
                self_idx: owner,
                actor: owner,
                target: None,
                attacker: None,
                linked: None,
                source: None,
                attack: AttackFacts::default(),
                has_advantage: false,
                has_disadvantage: false,
                damage_dealt: 0,
                slot_level: resolved.ability.slot_level,
                current_attack_total: None,
                current_ac: None,
                ability: None,
                damage_type: None,
                source_tags: resolved.ability.tags.clone(),
            };
            if let Some(predicate) = &trigger.when {
                if !eval_predicate(state, predicate, &context) {
                    continue;
                }
            }
            let cost = trigger
                .cost
                .clone()
                .or_else(|| resolved.ability.cost.clone());
            if let Some(cost) = cost {
                if !spend_cost(state, owner, &cost, log).unwrap_or(false) {
                    continue;
                }
            }
            mark_trigger_used(state, owner, trigger, &key);
            let effect_source = EffectSource::from_ability(&resolved.ability, &resolved.params);
            let effect_context = EffectContext {
                actor: owner,
                target: None,
                source: Some(effect_source),
                attack: None,
                option: None,
                crit: false,
                damage_dealt: 0,
                damage_scale: 1.0,
                has_advantage: false,
                has_disadvantage: false,
            };
            let _ = apply_effects(state, &effect_context, &trigger.effects, rng, log);
        }
    }
}

pub(super) fn fire_ends_on(
    state: &mut EncounterState,
    owner: usize,
    event: EndsOn,
    log: &mut dyn LogSink,
) {
    let name = state.combatants[owner].name.clone();
    let exhaustion_id = exhaustion_condition_id(state).to_string();
    let mut kept = Vec::new();
    let mut concentration_broken = false;
    let mut exhaustion_ended = false;
    for instance in state.combatants[owner].conditions.drain(..) {
        let ends = instance.ends_on.contains(&event)
            || state
                .content
                .conditions
                .get(&instance.condition)
                .is_some_and(|def| def.ends_on.contains(&event));
        if ends {
            log.log(format_args!("{name} is no longer {}", instance.condition));
            if instance.condition.eq_ignore_ascii_case(&exhaustion_id) {
                exhaustion_ended = true;
            }
            if instance.concentration {
                concentration_broken = true;
            }
        } else {
            kept.push(instance);
        }
    }
    state.combatants[owner].conditions = kept;
    if exhaustion_ended {
        let previous = state.combatants[owner].exhaustion_level;
        state.combatants[owner].exhaustion_level = 0;
        log.log(format_args!(
            "{name}'s exhaustion ends (level {previous} -> 0)"
        ));
    }
    if concentration_broken {
        break_concentration(state, owner, log);
    }
}
