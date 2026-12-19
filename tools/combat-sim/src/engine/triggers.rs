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
        || state.has_static_modifier_sources(owner)
    {
        return true;
    }
    for (bearer_idx, bearer) in state.combatants.iter().enumerate() {
        let actions = bearer.creature.actions.as_deref().unwrap_or(&[]);
        let features = bearer.creature.features.as_deref().unwrap_or(&[]);
        for entry in actions.iter().chain(features.iter()) {
            let ability = match entry {
                AbilityEntry::Inline(ability) => Some(ability.as_ref()),
                AbilityEntry::Ref(reference) => state.content.abilities.get(&reference.reference),
            };
            if let Some(ability) = ability {
                if ability.activation == Activation::Passive {
                    if let Some(aura) = &ability.aura {
                        if !aura.modifiers.is_empty()
                            && aura_matches_recipient(state, bearer_idx, owner, aura)
                        {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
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
            let Ok(cast_marker) = check_spell_turn(state, target, &resolved.ability, cost, false)
            else {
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
                dc_override: None,
            };
            apply_effects(state, &effect_context, &trigger.effects, rng, log)?;
            return Ok(true);
        }
    }
    Ok(false)
}

#[derive(Clone, Copy)]
pub(super) struct SpellCastEvent<'a> {
    pub(super) caster: usize,
    pub(super) ability: &'a Ability,
    pub(super) slot_level: Option<i32>,
    pub(super) spent_cost: Option<&'a AbilityCost>,
    pub(super) cast_marker: Option<&'static str>,
    pub(super) has_any_component: bool,
}

fn counterspell_cost(
    state: &EncounterState,
    observer: usize,
    base_cost: Option<&AbilityCost>,
    scale_with_slot: bool,
) -> Option<(Option<AbilityCost>, Option<i32>)> {
    let Some(base) = base_cost else {
        return Some((None, None));
    };
    if can_afford(state, observer, base) {
        return Some((Some(base.clone()), cost_slot_level(&base.resource)));
    }
    if scale_with_slot {
        if let Some(base_level) = cost_slot_level(&base.resource) {
            for level in (base_level + 1)..=9 {
                let candidate = AbilityCost {
                    resource: format!("spell-slot-{level}"),
                    amount: base.amount,
                    variable: false,
                    min_amount: None,
                };
                if can_afford(state, observer, &candidate) {
                    return Some((Some(candidate), Some(level)));
                }
            }
        }
    }
    None
}

pub(super) fn spellcasting_check_modifier(
    state: &EncounterState,
    observer: usize,
    ability: &str,
) -> i32 {
    let creature = &state.combatants[observer].creature;
    let parsed = match ability.to_ascii_lowercase().as_str() {
        "str" => Some(AbilityName::Str),
        "dex" => Some(AbilityName::Dex),
        "con" => Some(AbilityName::Con),
        "int" => Some(AbilityName::Int),
        "wis" => Some(AbilityName::Wis),
        "cha" => Some(AbilityName::Cha),
        _ => creature.spellcasting.as_ref().map(|s| s.ability),
    };
    parsed.map(|ab| creature.ability_modifier(ab)).unwrap_or(0)
}

pub(super) fn format_signed_term(value: i32) -> String {
    if value >= 0 {
        format!("+ {value}")
    } else {
        format!("- {}", -value)
    }
}

fn resolve_interrupt_spell(
    state: &mut EncounterState,
    observer: usize,
    event: SpellCastEvent<'_>,
    interrupt: &crate::content::schema::InterruptSpellEffect,
    counter_slot_level: Option<i32>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<bool> {
    let target_spell_level = event
        .slot_level
        .or_else(|| event.ability.spell.as_ref().map(|s| i32::from(s.level)))
        .unwrap_or(0);
    let effective_auto_max = interrupt.auto_max_level.map(|max_lvl| {
        let base = i32::from(max_lvl);
        if interrupt.scale_with_slot {
            base.max(counter_slot_level.unwrap_or(base))
        } else {
            base
        }
    });
    let countered = if effective_auto_max.is_some_and(|max_lvl| target_spell_level <= max_lvl) {
        true
    } else if let Some(check) = &interrupt.check {
        let dc = check.dc_base.unwrap_or(10)
            + if check.plus_source_level {
                target_spell_level
            } else {
                0
            };
        let die = rng.roll_die(20) as i32;
        let modifier = spellcasting_check_modifier(state, observer, &check.ability);
        let total = die + modifier;
        let success = total >= dc;
        log.log(format_args!(
            "COUNTERSPELL CHECK: {} d20 {die} {} = {total} vs DC {dc} {}",
            state.combatants[observer].name,
            format_signed_term(modifier),
            if success { "success" } else { "failure" }
        ));
        success
    } else if let Some(save) = &interrupt.save {
        let expr_context = source_context(state, observer, None, None, counter_slot_level);
        let (_, dc_val) = evaluate_value(&expr_context, &save.dc)?;
        let dc = dc_val.modifier;
        let (mode, bonuses, adv_sources, dis_sources, auto_fail) =
            save_modifiers(state, event.caster, save.ability, &expr_context, rng)?;
        if auto_fail {
            log.log(format_args!(
                "COUNTERSPELL SAVE: {} {} auto-fail vs DC {dc} failure",
                state.combatants[event.caster].name,
                save.ability.as_str().to_uppercase(),
            ));
            true
        } else {
            let base = state.combatants[event.caster].save_bonus(save.ability);
            let result = roll_d20(
                state,
                event.caster,
                base,
                mode,
                bonuses,
                adv_sources,
                dis_sources,
                rng,
            );
            let save_success = result.total >= dc;
            let modifier = result.total - result.kept;
            log.log(format_args!(
                "COUNTERSPELL SAVE: {} {} {} {} = {} vs DC {dc} {}",
                state.combatants[event.caster].name,
                save.ability.as_str().to_uppercase(),
                result.kept,
                format_signed_term(modifier),
                result.total,
                if save_success { "success" } else { "failure" }
            ));
            !save_success
        }
    } else {
        true
    };

    if countered {
        log.log(format_args!(
            "COUNTERSPELL: {} counters {}",
            state.combatants[observer].name,
            event.ability.display_name()
        ));
        if interrupt.cancel.refund_slot {
            if let Some(cost) = event.spent_cost {
                if cost.amount > 0
                    && (cost_slot_level(&cost.resource).is_some_and(|l| l > 0)
                        || cost.resource == "spell-points")
                {
                    refund_cost(state, event.caster, cost);
                    log.log(format_args!("SLOT REFUNDED: {}", cost.resource));
                }
            }
        }
        if interrupt.cancel.clear_turn_marker {
            state.combatants[event.caster]
                .once_used
                .remove(TURN_SLOT_SPELL);
            if let Some(marker) = event.cast_marker {
                state.combatants[event.caster].once_used.remove(marker);
            }
        }
        Ok(true)
    } else {
        log.log(format_args!(
            "COUNTERSPELL FAILED: {} resolves",
            event.ability.display_name()
        ));
        Ok(false)
    }
}

pub(super) fn try_spell_cast_reactions(
    state: &mut EncounterState,
    event: SpellCastEvent<'_>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<bool> {
    if event.ability.spell.is_none() {
        return Ok(false);
    }
    let mut candidates: Vec<(i32, std::cmp::Reverse<i32>, usize)> = (0..state.combatants.len())
        .filter(|&obs| {
            obs != event.caster
                && state.combatants[obs].is_active()
                && !state.combatants[obs].dormant
                && !is_incapacitated(state, obs)
                && state.combatants[obs].has_reaction(state.round)
                && !has_flag(state, obs, ConditionFlag::NoReactions)
                && hostile_to(state, obs, event.caster)
                && matches!(
                    super::senses::can_see(state, obs, event.caster).visibility,
                    Visibility::Clear | Visibility::LightlyObscured
                )
        })
        .map(|obs| {
            let dist = distance_between(state, Some(event.caster), Some(obs)).unwrap_or(i32::MAX);
            let init = state.combatants[obs].initiative_total.unwrap_or(i32::MIN);
            (dist, std::cmp::Reverse(init), obs)
        })
        .collect();
    candidates.sort();

    for (_, _, obs) in candidates {
        for resolved in trigger_abilities(state, obs, TriggerWhen::OnSpellCast) {
            for (trigger_index, trigger) in resolved.ability.triggers.iter().enumerate() {
                if trigger.on != TriggerWhen::OnSpellCast
                    || (!trigger.reaction && resolved.ability.activation != Activation::Reaction)
                {
                    continue;
                }
                let key = format!("trigger:{obs}:{}:{trigger_index}", resolved.ability.id);
                if !trigger_available(state, obs, trigger, &key) {
                    continue;
                }
                let interrupt = trigger.effects.iter().find_map(|effect| match effect {
                    Effect::InterruptSpell(interrupt) => Some(interrupt),
                    _ => None,
                });
                let base_cost = trigger.cost.as_ref().or(resolved.ability.cost.as_ref());
                let Some((effective_cost, counter_slot_level)) = counterspell_cost(
                    state,
                    obs,
                    base_cost,
                    interrupt.is_some_and(|i| i.scale_with_slot),
                ) else {
                    continue;
                };
                let Ok(cast_marker) = check_spell_turn(
                    state,
                    obs,
                    &resolved.ability,
                    effective_cost.as_ref(),
                    false,
                ) else {
                    continue;
                };
                let mut predicate = PredicateContext::for_owner(obs);
                predicate.target = Some(obs);
                predicate.attacker = Some(event.caster);
                predicate.source = Some(state.combatants[event.caster].name.clone());
                predicate.slot_level = event.slot_level;
                predicate.source_tags = event.ability.tags.clone();
                predicate.source_has_any_component = event.has_any_component;
                if let Some(condition) = &trigger.when {
                    if !eval_predicate(state, condition, &predicate) {
                        continue;
                    }
                }
                let fingerprint = format!("spell_cast:{}:{key}:{}", event.caster, event.ability.id);
                if !confirm_player_reaction(state, obs, resolved.ability.display_name(), || {
                    fingerprint
                }) {
                    continue;
                }
                if let Some(cost) = &effective_cost {
                    if !spend_cost(state, obs, cost, log)? {
                        continue;
                    }
                }
                spend_reaction(state, obs, log)?;
                record_spell_turn(state, obs, cast_marker);
                mark_trigger_used(state, obs, trigger, &key);
                let obs_name = state.combatants[obs].name.clone();
                log.log(format_args!(
                    "{obs_name} uses {} (reaction)",
                    resolved.ability.display_name()
                ));

                // LIFO counterspell chain (DEC-E = A): counterspell itself is a spell
                // that can be counterspelled before its interruption resolves.
                let counter_has_components = resolved.ability.spell.as_ref().is_some_and(|s| {
                    s.components.verbal || s.components.somatic || s.components.material.is_some()
                });
                let counter_was_countered = try_spell_cast_reactions(
                    state,
                    SpellCastEvent {
                        caster: obs,
                        ability: &resolved.ability,
                        slot_level: counter_slot_level,
                        spent_cost: effective_cost.as_ref(),
                        cast_marker,
                        has_any_component: counter_has_components,
                    },
                    rng,
                    log,
                )?;
                if counter_was_countered {
                    // Counterspell was itself countered: this observer failed to counter.
                    continue;
                }

                if let Some(interrupt) = interrupt {
                    if resolve_interrupt_spell(
                        state,
                        obs,
                        event,
                        interrupt,
                        counter_slot_level,
                        rng,
                        log,
                    )? {
                        return Ok(true);
                    }
                } else {
                    let effect_context = EffectContext {
                        actor: obs,
                        target: Some(event.caster),
                        source: Some(EffectSource::from_ability(
                            &resolved.ability,
                            &resolved.params,
                        )),
                        attack: None,
                        option: None,
                        crit: false,
                        damage_dealt: 0,
                        damage_scale: 1.0,
                        has_advantage: false,
                        has_disadvantage: false,
                        dc_override: None,
                    };
                    apply_effects(state, &effect_context, &trigger.effects, rng, log)?;
                }
            }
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

/// Spends one `spell-slot-N` (or equivalent `spell-points` when enabled) from `owner` (used by `heal --slot`).
pub fn spend_spell_slot(
    state: &mut EncounterState,
    owner_name: &str,
    level: i32,
    log: &mut dyn LogSink,
) -> Result<()> {
    let owner = state
        .find_index(owner_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    let use_points = state.encounter_options.spell_points
        && state.combatants[owner]
            .resources
            .contains_key("spell-points");
    let cost = if use_points {
        let pts = spell_points_cost_for_level(state, level)
            .ok_or_else(|| anyhow!("no spell-points cost configured for spell level {level}"))?;
        AbilityCost {
            resource: "spell-points".to_string(),
            amount: pts,
            variable: false,
            min_amount: None,
        }
    } else {
        AbilityCost {
            resource: format!("spell-slot-{level}"),
            amount: 1,
            variable: false,
            min_amount: None,
        }
    };
    let extra_cost = if use_points && level >= 6 {
        let high_res = format!("spell-points-high-{level}");
        if state.combatants[owner].resources.contains_key(&high_res) {
            let c = AbilityCost {
                resource: high_res,
                amount: 1,
                variable: false,
                min_amount: None,
            };
            if !can_afford(state, owner, &c) {
                bail!(
                    "`{}` cannot afford {} {}",
                    state.combatants[owner].name,
                    c.amount,
                    c.resource
                );
            }
            Some(c)
        } else {
            None
        }
    } else {
        None
    };
    let cast_marker = check_slot_spell_turn(state, owner, Some(&cost))?;
    if !spend_cost(state, owner, &cost, log)? {
        bail!(
            "`{}` has no level {level} {} left",
            state.combatants[owner].name,
            if use_points {
                "spell points"
            } else {
                "spell slot"
            }
        );
    }
    if let Some(extra) = &extra_cost {
        let _ = spend_cost(state, owner, extra, log)?;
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
    let damage_advantage = if context.source.is_some() || has_modifier_sources(state, context.actor)
    {
        let facts = context
            .attack
            .as_ref()
            .map(AttackProfile::facts)
            .unwrap_or_default();
        let pred_ctx = PredicateContext {
            self_idx: context.actor,
            actor: context.actor,
            target: Some(target),
            attacker: Some(context.actor),
            linked: None,
            source: None,
            attack: facts,
            has_advantage: context.has_advantage,
            has_disadvantage: context.has_disadvantage,
            damage_dealt: 0,
            slot_level: context.source.as_ref().and_then(|s| s.slot_level),
            current_attack_total: None,
            current_ac: None,
            ability: context.attack.as_ref().and_then(|a| a.ability),
            skill: None,
            damage_type: parts.first().map(|p| p.damage_type.as_str().to_string()),
            source_tags: context
                .source
                .as_ref()
                .map(|s| s.tags.clone())
                .unwrap_or_default(),
            source_has_any_component: false,
        };
        collect_modifiers(
            state,
            context.actor,
            ModifierApplies::DamageRoll,
            &pred_ctx,
            context.source.as_ref(),
        )
        .into_iter()
        .find(|collected| collected.modifier.effect == ModifierEffect::Advantage)
    } else {
        None
    };
    let roll_once = |rng: &mut dyn DiceRng| -> Result<Vec<(RollRecord, String)>> {
        let mut out = Vec::new();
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
            out.push((record, part.damage_type.as_str().to_string()));
        }
        Ok(out)
    };
    let mut rolls = roll_once(rng)?;
    if let Some(adv_mod) = damage_advantage {
        let second = roll_once(rng)?;
        let first_total: i32 = rolls.iter().map(|(r, _)| r.total).sum();
        let second_total: i32 = second.iter().map(|(r, _)| r.total).sum();
        if second_total > first_total {
            rolls = second;
        }
        if log.enabled() {
            if let Some((record, _)) = rolls.first_mut() {
                record.text.push_str(&format!(
                    " [{} adv {first_total}/{second_total}]",
                    adv_mod.label
                ));
            }
        }
        if let Some(once_per) = adv_mod.modifier.once_per {
            mark_once(
                &mut state.combatants[context.actor],
                &adv_mod.key,
                Some(once_per),
                state.round,
            );
        }
        if adv_mod.modifier.consume {
            consume_modifier_source(state, context.actor, &adv_mod, log);
        }
    }
    if let Some(attack) = context.attack.as_ref() {
        if attack.damage_modifier != 0 {
            if let Some((record, _)) = rolls.first_mut() {
                record.total += attack.damage_modifier;
                if log.enabled() {
                    let label = attack
                        .damage_modifier_label
                        .as_deref()
                        .unwrap_or("off-hand");
                    record
                        .text
                        .push_str(&format!(" {label} {:+}", attack.damage_modifier));
                }
            }
        }
    }
    if let Some(first) = parts.first() {
        if context.source.is_some() || has_modifier_sources(state, context.actor) {
            let attack_ability = context.attack.as_ref().and_then(|attack| {
                attack.ability.or_else(|| {
                    ability_name_from_attack_kind(attack.kind, &state.combatants[context.actor])
                })
            });
            let attack_facts = context.attack.as_ref().map(AttackProfile::facts);
            let (bonus, halved_by, min_total) = damage_roll_modifiers(
                state,
                context.actor,
                context.source.as_ref(),
                attack_facts.as_ref(),
                Some(first.damage_type.as_str()),
                attack_ability,
                rng,
            )?;
            if let Some(bonus) = bonus {
                if let Some((record, _)) = rolls.first_mut() {
                    let floor = if record.total > 0 {
                        min_total.unwrap_or(0)
                    } else {
                        0
                    };
                    record.total = (record.total + bonus.record.total).max(floor);
                    if log.enabled() {
                        record.text.push_str(&format!(" {}", bonus.label));
                    }
                }
            }
            if let Some(label) = halved_by {
                for (record, _) in &mut rolls {
                    record.total = (record.total / 2).max(0);
                    if log.enabled() {
                        record.text.push_str(&format!(" halved[{label}]"));
                    }
                }
            }
        }
    }
    if (context.damage_scale - 1.0).abs() > f64::EPSILON {
        for (record, _) in &mut rolls {
            record.total = ((record.total as f64) * context.damage_scale).floor() as i32;
            if log.enabled() {
                record.text = format!("{} x{}", record.text, context.damage_scale);
            }
        }
    }
    let tags = context
        .source
        .as_ref()
        .map(|source| source.tags.clone())
        .unwrap_or_default();
    let attack_kind = context.attack.as_ref().map(|attack| attack.kind);
    apply_attack_damage_rolls(
        state,
        target,
        context.actor,
        rolls,
        &tags,
        context.crit,
        attack_kind,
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
            amount: None,
            empowered_rerolls: None,
            concentration: false,
            params: BTreeMap::new(),
            duration: None,
            range: None,
            modifiers: mastery.modifiers.clone(),
            record_save_immunity: false,
            condition_source: None,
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
        skill: None,
        damage_type: None,
        source_tags: context
            .source
            .as_ref()
            .map(|source| source.tags.clone())
            .unwrap_or_default(),
        source_has_any_component: false,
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
                skill: None,
                damage_type: None,
                source_tags: resolved.ability.tags.clone(),
                source_has_any_component: false,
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
                dc_override: None,
            };
            let _ = apply_effects(state, &effect_context, &trigger.effects, rng, log);
        }
    }
}

/// Runs `triggers` declared on active [`ConditionDef`] instances held by `owner`
/// in response to an attack event (`OnHit` / `OnMiss`), propagating attack facts,
/// `is_spell`, `crit`, and `target`.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_condition_triggers_for(
    state: &mut EncounterState,
    owner: usize,
    when: TriggerWhen,
    target: Option<usize>,
    profile: &AttackProfile,
    base_context: &EffectContext,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if state.combatants[owner].is_dead() || state.combatants[owner].conditions.is_empty() {
        return Ok(());
    }
    let active_conditions: Vec<(String, Option<u32>, Option<String>, Option<String>)> = state
        .combatants[owner]
        .conditions
        .iter()
        .map(|active| {
            (
                active.condition.clone(),
                active.cast_level,
                active.linked.clone(),
                active.source.clone(),
            )
        })
        .collect();
    for (condition_id, cast_level, linked, cond_source) in active_conditions {
        let mut chain = Vec::new();
        collect_condition_chain(&state.content, &condition_id, &mut chain);
        for chain_id in chain {
            if state.combatants[owner].is_immune_to_condition(&chain_id)
                || condition_granted_immunity(state, owner, &chain_id).is_some()
            {
                continue;
            }
            let Some(def) = state.content.conditions.get(&chain_id).cloned() else {
                continue;
            };
            if def.triggers.is_empty() {
                continue;
            }
            let slot_level = cast_level.map(|level| level as i32);
            for (index, trigger) in def.triggers.iter().enumerate() {
                if trigger.on != when || trigger.reaction {
                    continue;
                }
                let key = format!("cond-trigger:{owner}:{}:{index}", def.id);
                if !trigger_available(state, owner, trigger, &key) {
                    continue;
                }
                if !trigger_affordable(state, owner, trigger) {
                    continue;
                }
                let mut predicate_context =
                    predicate_from_effect(state, base_context, profile.facts());
                predicate_context.self_idx = owner;
                predicate_context.actor = owner;
                if when == TriggerWhen::OnHitTaken {
                    predicate_context.attacker = target;
                    predicate_context.target = Some(owner);
                } else {
                    predicate_context.target = target;
                }
                predicate_context.linked = linked.clone();
                predicate_context.source = cond_source.clone();
                if slot_level.is_some() {
                    predicate_context.slot_level = slot_level;
                }
                for tag in &profile.tags {
                    if !predicate_context
                        .source_tags
                        .iter()
                        .any(|existing| existing.eq_ignore_ascii_case(tag))
                    {
                        predicate_context.source_tags.push(tag.clone());
                    }
                }
                if let Some(predicate) = &trigger.when {
                    if !eval_predicate(state, predicate, &predicate_context) {
                        continue;
                    }
                }
                if let Some(cost) = &trigger.cost {
                    if !spend_cost(state, owner, cost, log).unwrap_or(false) {
                        continue;
                    }
                }
                mark_trigger_used(state, owner, trigger, &key);
                let source_idx = cond_source
                    .as_deref()
                    .and_then(|name| exact_index(state, name));
                let effect_source = EffectSource {
                    id: def.id.clone(),
                    name: def.display_name().to_string(),
                    tags: Vec::new(),
                    slot_level,
                    amount: None,
                    empowered_rerolls: None,
                    concentration: false,
                    params: BTreeMap::new(),
                    duration: None,
                    range: None,
                    modifiers: Vec::new(),
                    record_save_immunity: false,
                    condition_source: source_idx,
                };
                let mut context = base_context.clone();
                context.actor = owner;
                context.target = target;
                context.source = Some(effect_source);
                apply_effects(state, &context, &trigger.effects, rng, log)?;
            }
        }
    }
    Ok(())
}

/// Runs `triggers` declared on active [`ConditionDef`] instances held by `owner`.
pub(super) fn run_condition_triggers(
    state: &mut EncounterState,
    owner: usize,
    when: TriggerWhen,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    if state.combatants[owner].is_dead() || state.combatants[owner].conditions.is_empty() {
        return;
    }
    let active_conditions: Vec<(String, Option<u32>, Option<String>, Option<String>)> = state
        .combatants[owner]
        .conditions
        .iter()
        .map(|active| {
            (
                active.condition.clone(),
                active.cast_level,
                active.linked.clone(),
                active.source.clone(),
            )
        })
        .collect();
    for (condition_id, cast_level, linked, cond_source) in active_conditions {
        let Some(def) = state.content.conditions.get(&condition_id).cloned() else {
            continue;
        };
        let slot_level = cast_level.map(|level| level as i32);
        let source_idx = cond_source
            .as_deref()
            .and_then(|name| exact_index(state, name));
        for (index, trigger) in def.triggers.iter().enumerate() {
            if trigger.on != when {
                continue;
            }
            let key = format!("cond-trigger:{owner}:{}:{index}", def.id);
            if !trigger_available(state, owner, trigger, &key) {
                continue;
            }
            if !trigger_affordable(state, owner, trigger) {
                continue;
            }
            let predicate_context = PredicateContext {
                self_idx: owner,
                actor: owner,
                target: Some(owner),
                attacker: None,
                linked: linked.clone(),
                source: cond_source.clone(),
                attack: AttackFacts::default(),
                has_advantage: false,
                has_disadvantage: false,
                damage_dealt: 0,
                slot_level,
                current_attack_total: None,
                current_ac: None,
                ability: None,
                skill: None,
                damage_type: None,
                source_tags: Vec::new(),
                source_has_any_component: false,
            };
            if let Some(predicate) = &trigger.when {
                if !eval_predicate(state, predicate, &predicate_context) {
                    continue;
                }
            }
            if let Some(cost) = &trigger.cost {
                if !spend_cost(state, owner, cost, log).unwrap_or(false) {
                    continue;
                }
            }
            mark_trigger_used(state, owner, trigger, &key);
            let effect_source = EffectSource {
                id: def.id.clone(),
                name: def.display_name().to_string(),
                tags: Vec::new(),
                slot_level,
                amount: None,
                empowered_rerolls: None,
                concentration: false,
                params: BTreeMap::new(),
                duration: None,
                range: None,
                modifiers: Vec::new(),
                record_save_immunity: false,
                condition_source: source_idx,
            };
            let effect_context = EffectContext {
                actor: owner,
                target: Some(owner),
                source: Some(effect_source),
                attack: None,
                option: None,
                crit: false,
                damage_dealt: 0,
                damage_scale: 1.0,
                has_advantage: false,
                has_disadvantage: false,
                dc_override: None,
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
