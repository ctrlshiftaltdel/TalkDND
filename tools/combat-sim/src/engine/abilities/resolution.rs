//! Core resolved ability and spell execution pipeline.

use super::*;

fn validate_grant_action_prereqs(
    state: &EncounterState,
    actor: usize,
    effects: &[Effect],
) -> Result<()> {
    for effect in effects {
        match effect {
            Effect::GrantAction(grant) if grant.require_attack_action => {
                if attack_slots_used(state, actor) == 0
                    && !state.combatants[actor]
                        .once_used
                        .contains_key(&turn_key("attack_action_taken"))
                {
                    bail!(
                        "`{}` must take the Attack action on this turn before using this feature",
                        state.combatants[actor].name
                    );
                }
            }
            Effect::If(branch) => {
                validate_grant_action_prereqs(state, actor, &branch.then)?;
                validate_grant_action_prereqs(state, actor, &branch.otherwise)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn find_owned_metamagic(
    state: &EncounterState,
    actor: usize,
    kind: crate::content::schema::MetamagicKind,
) -> Option<Ability> {
    let combatant = &state.combatants[actor];
    for entry in combatant.creature.features.iter().flatten() {
        if let Ok(resolved) = state.content.resolve_ability(entry) {
            if resolved.ability.metamagic == Some(kind) {
                return Some(resolved.ability);
            }
        }
    }
    None
}

fn append_main_damage_dice(
    effects: &[Effect],
    steps: u32,
    per_level_dice: &str,
) -> Option<Vec<Effect>> {
    if steps == 0 {
        return None;
    }
    let extra = (0..steps)
        .map(|_| per_level_dice)
        .collect::<Vec<_>>()
        .join("+");
    for (index, effect) in effects.iter().enumerate() {
        match effect {
            Effect::Damage(damage) => {
                let mut patched = effects.to_vec();
                let mut damage = damage.clone();
                damage.dice = ExprValue::Text(format!("{}+{extra}", damage.dice.as_text()));
                patched[index] = Effect::Damage(damage);
                return Some(patched);
            }
            Effect::Attack(attack) if !attack.damage.is_empty() => {
                let mut patched = effects.to_vec();
                let mut attack = attack.clone();
                attack.damage[0].dice =
                    ExprValue::Text(format!("{}+{extra}", attack.damage[0].dice.as_text()));
                patched[index] = Effect::Attack(attack);
                return Some(patched);
            }
            Effect::Save(save) => {
                if let Some(pos) = save
                    .on_fail
                    .iter()
                    .position(|e| matches!(e, Effect::Damage(_)))
                {
                    let mut patched = effects.to_vec();
                    let mut save = save.clone();
                    if let Effect::Damage(damage) = &mut save.on_fail[pos] {
                        damage.dice = ExprValue::Text(format!("{}+{extra}", damage.dice.as_text()));
                    }
                    patched[index] = Effect::Save(save);
                    return Some(patched);
                }
            }
            _ => {}
        }
    }
    None
}

pub(in crate::engine) fn use_resolved_ability(
    state: &mut EncounterState,
    actor: usize,
    resolved: &ResolvedAbility,
    source: &EffectSource,
    targets: &[usize],
    zone_center: Option<&AreaCenter>,
    options: &AttackOptions,
    option: Option<usize>,
    cast: &CastParams,
    settlement: AbilitySettlement,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let ability = &resolved.ability;
    ensure_can_act(state, actor)?;
    let mut sustain_cast_level: Option<u32> = None;
    let mut sustain_activation: Option<Activation> = None;
    if cast.sustain {
        if cast.slot_level.is_some()
            || cast.material.is_some()
            || cast.ignore_components
            || !cast.zone.exempt.is_empty()
            || cast.zone.unanchored
            || cast.zone.ring
            || cast.zone.side.is_some()
            || cast.zone.facing.is_some()
        {
            bail!("--sustain cannot be combined with --slot, --material, --ignore-components, or zone creation flags");
        }
        let sustained = ability.sustained_action.as_ref().ok_or_else(|| {
            anyhow!(
                "`{}` has no sustained concentration action",
                ability.display_name()
            )
        })?;
        let actor_name = &state.combatants[actor].name;
        let conc = state.concentration.get(actor_name).ok_or_else(|| {
            anyhow!(
                "{actor_name} is not concentrating on `{}`",
                ability.display_name()
            )
        })?;
        if conc.ability.as_deref() != Some(ability.id.as_str()) {
            bail!(
                "{actor_name} is not concentrating on `{}`",
                ability.display_name()
            );
        }
        if sustained.immune_on_save_success {
            for &target in targets {
                let target_name = &state.combatants[target].name;
                if conc
                    .immune_targets
                    .iter()
                    .any(|immune| immune.eq_ignore_ascii_case(target_name))
                {
                    bail!(
                        "`{target_name}` already succeeded on a save against this casting of `{}` and cannot be targeted again",
                        ability.display_name()
                    );
                }
            }
        }
        sustain_cast_level = conc.cast_level;
        sustain_activation = Some(sustained.activation);
    }
    let target_spec = ability.target.clone().unwrap_or_default();
    let self_area = is_self_source_area(ability);
    let split_damage = ability.split_damage().map_err(anyhow::Error::msg)?;
    let split_attack = ability.split_attack().map_err(anyhow::Error::msg)?;
    let mut effective_targets: Vec<usize> = targets.to_vec();
    let mut self_area_facing = None;
    match target_spec.target_type {
        TargetType::Zone => {
            let center = zone_center.cloned().unwrap_or_else(|| {
                if let Some(target) = targets.first().copied() {
                    AreaCenter {
                        position: state.combatants[target].position(),
                        creature: Some(target),
                    }
                } else {
                    AreaCenter {
                        position: state.combatants[actor].position(),
                        creature: Some(actor),
                    }
                }
            });
            let center_position = center.position.clone();
            if let (Some(range), Some(space)) = (
                effective_ability_range(state, actor, ability),
                state.space(),
            ) {
                if range > 0 {
                    let spatial_distance = if spatial_query_enabled(state) {
                        match center.creature {
                            Some(target) => spatial_body_distance(state, actor, target),
                            None => spatial_distance_to_position(state, actor, &center_position),
                        }
                    } else {
                        None
                    };
                    let distance = spatial_distance.unwrap_or_else(|| {
                        space
                            .distance(&state.combatants[actor].position(), &center_position)
                            .unwrap_or(i32::MAX)
                    });
                    if distance > range {
                        bail!(
                            "area centre is out of range for {} ({distance} ft; range {range})",
                            ability.display_name()
                        );
                    }
                }
            }
            let scaled_area = ability.area.as_ref().map(|spec| {
                let extra = ability
                    .spell
                    .as_ref()
                    .and_then(|s| s.upcast.as_ref())
                    .and_then(|u| u.extra_radius_ft_per_level)
                    .unwrap_or(0);
                let base_slot = ability.slot_level.unwrap_or(0);
                let steps = cast.slot_level.map_or(0, |s| (s - base_slot).max(0));
                if extra > 0 && steps > 0 {
                    let mut cloned = spec.clone();
                    cloned.radius = cloned.radius.saturating_add(extra.saturating_mul(steps));
                    cloned
                } else {
                    spec.clone()
                }
            });
            let facing = zone_area_facing(
                state,
                actor,
                &center_position,
                center.creature,
                scaled_area.as_ref(),
            );
            effective_targets = area_targets(
                state,
                &center_position,
                center.creature,
                scaled_area.as_ref(),
                facing,
            )?;
        }
        TargetType::SelfTarget if self_area => {
            if targets.len() > 1 {
                bail!(
                    "`{}` is an area from the caster: name at most one creature to aim at",
                    ability.display_name()
                );
            }
            let anchor = targets.first().copied();
            self_area_facing = resolve_area_facing(state, actor, anchor);
            ensure_area_anchor_direction(state, actor, ability, anchor, self_area_facing)?;
            effective_targets =
                self_source_area_members(state, actor, ability, self_area_facing, log)?;
        }
        TargetType::SelfTarget => {
            if !targets.is_empty() && targets.iter().any(|target| *target != actor) {
                bail!("`{}` targets self", ability.display_name());
            }
        }
        TargetType::Creature => {
            if targets.is_empty() {
                bail!("`{}` needs a target", ability.display_name());
            }
            let base_max = target_spec.count.unwrap_or(1).max(1);
            let extra_targets = if !cast.sustain {
                extra_targets_for_cast(ability, cast.slot_level)
            } else {
                0
            };
            let split_attack_count = if split_attack.is_some() {
                Some(effective_attack_count(
                    state,
                    actor,
                    ability,
                    base_max,
                    if cast.sustain { None } else { cast.slot_level },
                ))
            } else {
                None
            };
            let max = split_attack_count.unwrap_or(base_max + extra_targets) as usize;
            if targets.len() > max {
                bail!(
                    "`{}` targets at most {max} creature(s)",
                    ability.display_name()
                );
            }
            if target_spec.unique_targets {
                let mut seen = BTreeSet::new();
                for &target in targets {
                    if !seen.insert(target) {
                        bail!(
                            "`{}` cannot target `{}` more than once",
                            ability.display_name(),
                            state.combatants[target].name
                        );
                    }
                }
            }
            if let Some(damage) = split_damage {
                let effective_repeat = damage.repeat + extra_targets;
                if targets.len() > 1 && targets.len() != effective_repeat as usize {
                    bail!(
                        "`{}` needs one target or one target entry per damage repeat ({effective_repeat} entries)",
                        ability.display_name(),
                    );
                }
            }
            if let Some(attack_count) = split_attack_count {
                if targets.len() > 1 && targets.len() != attack_count as usize {
                    bail!(
                        "`{}` needs one target or one target entry per attack ({attack_count} entries)",
                        ability.display_name(),
                    );
                }
            }
            let primary = targets[0];
            for (pos, target) in targets.iter().enumerate() {
                if !target_matches_side(state, actor, *target, target_spec.side) {
                    bail!(
                        "`{}` cannot target `{}` (target side restriction)",
                        ability.display_name(),
                        state.combatants[*target].name
                    );
                }
                if pos > 0 {
                    if let Some(leap_range) = target_spec.secondary_range_ft {
                        if let Some(space) = state.space() {
                            let spatial_distance = if spatial_query_enabled(state) {
                                spatial_body_distance(state, primary, *target)
                            } else {
                                None
                            };
                            let distance = spatial_distance.unwrap_or_else(|| {
                                space
                                    .distance(
                                        &state.combatants[primary].position(),
                                        &state.combatants[*target].position(),
                                    )
                                    .unwrap_or(i32::MAX)
                            });
                            if distance > leap_range {
                                bail!(
                                    "`{}` is out of secondary range from `{}` for {} ({distance} ft; range {leap_range})",
                                    state.combatants[*target].name,
                                    state.combatants[primary].name,
                                    ability.display_name()
                                );
                            }
                        }
                        ensure_targetable(state, *target)?;
                        continue;
                    }
                }
                if *target != actor {
                    if let (Some(range), Some(space)) = (
                        effective_ability_range(state, actor, ability),
                        state.space(),
                    ) {
                        let spatial_distance = if spatial_query_enabled(state) {
                            spatial_body_distance(state, actor, *target)
                        } else {
                            None
                        };
                        let distance = spatial_distance.unwrap_or_else(|| {
                            space
                                .distance(
                                    &state.combatants[actor].position(),
                                    &state.combatants[*target].position(),
                                )
                                .unwrap_or(i32::MAX)
                        });
                        if distance > range {
                            bail!(
                                "`{}` is out of range for {} ({distance} ft; range {range})",
                                state.combatants[*target].name,
                                ability.display_name()
                            );
                        }
                    }
                }
                if !ability_ignores_cover(ability) {
                    ensure_cover_allows(state, actor, *target)?;
                }
                ensure_targetable(state, *target)?;
            }
            if let (Some(spread), Some(space)) = (target_spec.max_target_spread_ft, state.space()) {
                for i in 0..targets.len() {
                    for j in (i + 1)..targets.len() {
                        let a = targets[i];
                        let b = targets[j];
                        let spatial_distance = if spatial_query_enabled(state) {
                            spatial_body_distance(state, a, b)
                        } else {
                            None
                        };
                        let distance = spatial_distance.unwrap_or_else(|| {
                            space
                                .distance(
                                    &state.combatants[a].position(),
                                    &state.combatants[b].position(),
                                )
                                .unwrap_or(i32::MAX)
                        });
                        if distance > spread {
                            bail!(
                                "`{}` and `{}` are too far apart for {} ({distance} ft; targets must be within {spread} ft of each other)",
                                state.combatants[a].name,
                                state.combatants[b].name,
                                ability.display_name()
                            );
                        }
                    }
                }
            }
        }
    }
    // Reject targeting creatures outside an enclosure (e.g. Resilient Sphere)
    // before spending actions, slots, once_used markers, or triggering reactions.
    for &target in &effective_targets {
        ensure_can_target_other(state, actor, target)?;
    }
    // Validate `Choice` selections (including nested choices such as `save.on_fail`)
    // before any action or cost is spent, so a rejected `--option` has zero side effects.
    validate_choice_options(&ability.effects, option)?;
    // Pre-spend validate GrantAction prerequisites (e.g. Flurry of Blows requiring
    // Attack action first) so failure leaves zero mutation.
    validate_grant_action_prereqs(state, actor, &ability.effects)?;

    if let Some(activation) = sustain_activation {
        if !settlement.action_spent {
            let mut action_tags = ability.tags.clone();
            if ability.spell.is_some()
                && !action_tags.iter().any(|t| t.eq_ignore_ascii_case("magic"))
            {
                action_tags.push("magic".to_string());
            }
            spend_action_with_tags(state, actor, activation, &action_tags, log)?;
        }
        let slot_level = sustain_cast_level.map(|level| level as i32);
        if let Some(manual) = &ability.manual {
            log.log(format_args!("MANUAL: {manual}"));
        }
        let mut effect_source = source.clone();
        effect_source.slot_level = slot_level;
        effect_source.concentration = true;
        let context_base = EffectContext {
            actor,
            target: None,
            source: Some(effect_source),
            attack: None,
            option,
            crit: false,
            damage_dealt: 0,
            damage_scale: 1.0,
            has_advantage: options.advantage,
            has_disadvantage: options.disadvantage,
            dc_override: None,
        };
        log.log(format_args!(
            "{} sustains {}",
            state.combatants[actor].name,
            ability.display_name()
        ));
        if self_area {
            let area_spec = ability
                .area
                .as_ref()
                .expect("self-source area always has an area spec");
            let shape = area_spec.shape.unwrap_or(AreaShape::Sphere);
            let direction = self_area_facing
                .map(|facing| format!(" facing {}", facing_label(facing)))
                .unwrap_or_default();
            if effective_targets.is_empty() {
                log.log(format_args!(
                    "`{}` — {} {} ft{}: no other creature in the area (the caster is excluded)",
                    ability.display_name(),
                    area_shape_label(shape),
                    area_spec.radius,
                    direction
                ));
            } else {
                let names = effective_targets
                    .iter()
                    .map(|index| state.combatants[*index].name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                log.log(format_args!(
                    "`{}` — {} {} ft{} hits {names} (the caster is excluded)",
                    ability.display_name(),
                    area_shape_label(shape),
                    area_spec.radius,
                    direction
                ));
            }
        }
        let sustain_scaled = sustain_cast_level.and_then(|level| {
            let spell = ability.spell.as_ref()?;
            let slot_i32 = i32::try_from(level).ok()?;
            if slot_i32 <= i32::from(spell.level) {
                return None;
            }
            let dice = u8::try_from(level)
                .ok()
                .and_then(|key| spell.upcast.as_ref()?.dice_by_level.get(&key))?;
            replace_main_dice(&ability.effects, dice)
        });
        let sustain_effects: &[Effect] = sustain_scaled.as_deref().unwrap_or(&ability.effects);
        match target_spec.target_type {
            TargetType::SelfTarget if self_area => {
                for target in &effective_targets {
                    let context = EffectContext {
                        target: Some(*target),
                        ..context_base.clone()
                    };
                    apply_effects(state, &context, sustain_effects, rng, log)?;
                }
            }
            TargetType::SelfTarget => {
                let context = EffectContext {
                    target: Some(actor),
                    ..context_base
                };
                apply_effects(state, &context, sustain_effects, rng, log)?;
            }
            TargetType::Creature | TargetType::Zone => {
                for target in &effective_targets {
                    let context = EffectContext {
                        target: Some(*target),
                        ..context_base.clone()
                    };
                    apply_effects(state, &context, sustain_effects, rng, log)?;
                }
            }
        }
        run_ready_triggers(state, ReadyTrigger::Ability, actor, rng, log);
        return Ok(());
    }

    // Metamagic pre-spend validation (Quickened / Subtle / Empowered).
    let mut metamagic_cost: Option<AbilityCost> = None;
    let mut metamagic_name: Option<String> = None;
    if let Some(kind) = cast.metamagic {
        if ability.spell.is_none() {
            bail!(
                "--metamagic is only valid when casting a spell, not `{}`",
                ability.display_name()
            );
        }
        let meta = find_owned_metamagic(state, actor, kind).ok_or_else(|| {
            anyhow!(
                "`{}` does not have {:?} metamagic",
                state.combatants[actor].name,
                kind
            )
        })?;
        if kind == crate::content::schema::MetamagicKind::Quickened
            && ability.activation != Activation::Action
        {
            bail!(
                "Quickened metamagic requires a spell with Action casting time (`{}` is {:?})",
                ability.display_name(),
                ability.activation
            );
        }
        if let Some(cost) = &meta.cost {
            if !can_afford(state, actor, cost) {
                bail!(
                    "`{}` cannot afford {} {} for {}",
                    state.combatants[actor].name,
                    cost.amount,
                    cost.resource,
                    meta.display_name()
                );
            }
            metamagic_cost = Some(cost.clone());
        }
        metamagic_name = Some(meta.display_name().to_string());
    }
    let effective_activation =
        if cast.metamagic == Some(crate::content::schema::MetamagicKind::Quickened) {
            Activation::Bonus
        } else {
            ability.activation
        };

    // Spell Scroll pre-spend validation (Phase L3.2): validate spell metadata,
    // class-list eligibility, incompatible flags, and scroll resource availability
    // before any action or state mutation occurs.
    let mut scroll_resource_key: Option<String> = None;
    let mut scroll_check_dc: Option<i32> = None;
    if cast.scroll {
        if cast.slot_level.is_some() || cast.sustain {
            bail!("--scroll cannot be combined with --slot or --sustain");
        }
        let spell = ability.spell.as_ref().ok_or_else(|| {
            anyhow!(
                "`{}` is not a spell and cannot be cast from a scroll",
                ability.display_name()
            )
        })?;
        // Data-driven class-list check (no hardcoded class names):
        let known_classes: BTreeSet<String> = state
            .content
            .abilities
            .iter()
            .filter_map(|(_, a)| a.spell.as_ref())
            .flat_map(|s| s.classes.iter().map(|c| c.to_ascii_lowercase()))
            .collect();
        let combatant = &state.combatants[actor];
        let caster_classes: Vec<String> = combatant
            .creature
            .tags
            .iter()
            .flatten()
            .map(|t| t.to_ascii_lowercase())
            .filter(|t| known_classes.contains(t))
            .collect();
        let has_casting = combatant.creature.spellcasting.is_some()
            || combatant.resources.keys().any(|k| {
                cost_slot_level(k).is_some()
                    || casting::cost_arcanum_level(k).is_some()
                    || k == "spell-points"
            });
        let owns_spell = combatant
            .find_owned_ability(&state.content, &ability.id)
            .is_ok();
        if !has_casting && caster_classes.is_empty() && !owns_spell {
            bail!(
                "`{}` cannot cast `{}` from a spell scroll: no spellcasting or matching class list",
                combatant.name,
                ability.display_name()
            );
        }
        if !spell.classes.is_empty() && !caster_classes.is_empty() {
            let matches_class = caster_classes
                .iter()
                .any(|c| spell.classes.iter().any(|sc| sc.eq_ignore_ascii_case(c)));
            if !matches_class {
                bail!(
                    "`{}` cannot cast `{}` from a spell scroll: spell is not on the caster's class list",
                    combatant.name,
                    ability.display_name()
                );
            }
        }
        let specific_key = format!("scroll-{}", ability.id);
        let key = if combatant.resources.contains_key(&specific_key) {
            Some(specific_key)
        } else if combatant.resources.contains_key("spell-scroll") {
            Some("spell-scroll".to_string())
        } else {
            None
        };
        if let Some(ref k) = key {
            if combatant.resources.get(k).is_none_or(|r| r.current < 1) {
                bail!("`{}` has no remaining scroll (`{k}`)", combatant.name);
            }
        }
        scroll_resource_key = key;
        let max_castable_level = combatant
            .resources
            .iter()
            .filter(|(_, r)| r.max > 0)
            .filter_map(|(k, _)| cost_slot_level(k).or_else(|| casting::cost_arcanum_level(k)))
            .max()
            .unwrap_or_else(|| {
                if combatant.resources.contains_key("spell-points") {
                    ((combatant.creature.level() + 1) / 2).clamp(1, 9)
                } else {
                    0
                }
            });
        let spell_level = i32::from(spell.level);
        if spell_level > 0 && spell_level > max_castable_level {
            scroll_check_dc = Some(10 + spell_level);
        }
    }

    // Spell settlement (v1.6 T4): validate slot/material/casting-time rules
    // for abilities that carry spell metadata and compute the effective cost
    // before any state mutation. Abilities without spell metadata and prepaid
    // casts (Ready) behave exactly as before.
    let plan = if ability.spell.is_some() && !settlement.cost_paid && !cast.scroll {
        Some(plan_spell_cast(state, actor, resolved, cast, log)?)
    } else {
        None
    };
    let manual_confirmed = check_manual_spell_cast(
        ability,
        plan.as_ref().is_some_and(|plan| plan.manual_followup),
        cast.manual_confirmation,
    )?;
    let mut effective_cost = if cast.scroll {
        None
    } else {
        plan.as_ref()
            .and_then(|plan| plan.cost.clone())
            .or_else(|| ability.cost.clone())
    };
    let mut slot_scale_steps: Option<(u32, String)> = None;
    let mut slot_scale_level: Option<i32> = None;
    if ability.spell.is_none() {
        if let Some(scale) = &ability.slot_scale {
            let base_slot = ability.slot_level.unwrap_or(1);
            let requested = cast.slot_level.unwrap_or(base_slot);
            if requested < base_slot {
                bail!(
                    "--slot {requested} is below minimum slot level {base_slot} for `{}`",
                    ability.display_name()
                );
            }
            if requested > 9 {
                bail!("--slot {requested} exceeds the highest spell slot level (9)");
            }
            effective_cost = Some(AbilityCost {
                resource: format!("spell-slot-{requested}"),
                amount: 1,
                variable: false,
                min_amount: None,
            });
            slot_scale_level = Some(requested);
            let capped = requested.min(scale.max_slot_level.map(i32::from).unwrap_or(9));
            let steps = (capped - base_slot).max(0) as u32;
            if steps > 0 {
                slot_scale_steps = Some((steps, scale.per_level_dice.clone()));
            }
        }
    }
    if let Some(cost) = effective_cost.as_mut() {
        if cost.variable {
            let amount = cast.amount.ok_or_else(|| {
                anyhow!(
                    "`{}` has a variable cost; pass --amount N",
                    ability.display_name()
                )
            })?;
            let min = cost.min_amount.unwrap_or(1);
            if amount < min {
                bail!(
                    "--amount {amount} is below minimum {min} for `{}`",
                    ability.display_name()
                );
            }
            cost.amount = amount;
        } else if cast.amount.is_some() {
            bail!(
                "`{}` does not have a variable cost; --amount is not accepted",
                ability.display_name()
            );
        }
    } else if cast.amount.is_some() {
        bail!(
            "`{}` does not have a variable cost; --amount is not accepted",
            ability.display_name()
        );
    }
    let cast_marker = if settlement.cost_paid {
        None
    } else {
        check_spell_turn(
            state,
            actor,
            ability,
            effective_cost.as_ref(),
            effective_activation == Activation::Bonus,
        )?
    };
    let extra_cost = plan.as_ref().and_then(|plan| plan.extra_cost.clone());
    if let Some(cost) = &effective_cost {
        if !settlement.cost_paid && !can_afford(state, actor, cost) {
            bail!(
                "`{}` cannot afford {} {}",
                state.combatants[actor].name,
                cost.amount,
                cost.resource
            );
        }
    }
    if let Some(extra) = &extra_cost {
        if !settlement.cost_paid && !can_afford(state, actor, extra) {
            bail!(
                "`{}` cannot afford {} {}",
                state.combatants[actor].name,
                extra.amount,
                extra.resource
            );
        }
    }
    if !settlement.action_spent {
        let mut action_tags = ability.tags.clone();
        if ability.spell.is_some() && !action_tags.iter().any(|t| t.eq_ignore_ascii_case("magic")) {
            action_tags.push("magic".to_string());
        }
        spend_action_with_tags(state, actor, effective_activation, &action_tags, log)?;
    }
    if cast.scroll {
        if let Some(ref key) = scroll_resource_key {
            let cost = AbilityCost {
                resource: key.clone(),
                amount: 1,
                variable: false,
                min_amount: None,
            };
            let _ = spend_cost(state, actor, &cost, log)?;
        }
        log.log(format_args!(
            "SCROLL CONSUMED: {} uses a spell scroll of {}",
            state.combatants[actor].name,
            ability.display_name()
        ));
        if let Some(dc) = scroll_check_dc {
            let sc_ability = state.combatants[actor]
                .creature
                .spellcasting
                .as_ref()
                .map(|sc| sc.ability)
                .unwrap_or(AbilityName::Int);
            let modifier = state.combatants[actor]
                .creature
                .ability_modifier(sc_ability);
            let roll = rng.roll_die(20) as i32;
            let total = roll + modifier;
            if total < dc {
                log.log(format_args!(
                    "SCROLL FIZZLED: {} fails DC {dc} {} check (d20={roll} {modifier:+} = {total}); scroll of {} is consumed with no effect",
                    state.combatants[actor].name,
                    sc_ability.as_str(),
                    ability.display_name()
                ));
                return Ok(());
            }
            log.log(format_args!(
                "SCROLL CHECK PASSED: {} passes DC {dc} {} check (d20={roll} {modifier:+} = {total})",
                state.combatants[actor].name,
                sc_ability.as_str()
            ));
        }
    }
    if let Some(cost) = &effective_cost {
        if !settlement.cost_paid {
            let _ = spend_cost(state, actor, cost, log)?;
        }
    }
    if let Some(extra) = &extra_cost {
        if !settlement.cost_paid {
            let _ = spend_cost(state, actor, extra, log)?;
        }
    }
    if let Some(meta_cost) = &metamagic_cost {
        let _ = spend_cost(state, actor, meta_cost, log)?;
    }
    if let Some(meta_label) = &metamagic_name {
        log.log(format_args!(
            "{} applies {meta_label} to {}",
            state.combatants[actor].name,
            ability.display_name()
        ));
    }
    if let Some(key) = plan
        .as_ref()
        .and_then(|plan| plan.high_level_once_key.as_deref())
    {
        if !settlement.cost_paid {
            let entry = state.combatants[actor]
                .once_used
                .entry(key.to_string())
                .or_insert(0);
            *entry += 1;
        }
    }
    record_spell_turn(state, actor, cast_marker);
    let slot_level = plan
        .as_ref()
        .and_then(|plan| plan.slot_level)
        .or(slot_scale_level)
        .or(cast.slot_level)
        .or(ability.slot_level);
    let cast_level = slot_level
        .filter(|level| *level > 0)
        .map(|level| level as u32);
    let subtle_active = cast.metamagic == Some(crate::content::schema::MetamagicKind::Subtle);
    let has_any_component = ability.spell.as_ref().is_some_and(|s| {
        if subtle_active {
            s.components.material.is_some()
        } else {
            s.components.verbal || s.components.somatic || s.components.material.is_some()
        }
    });
    let spent_cost_for_counter = if !settlement.cost_paid {
        effective_cost.as_ref()
    } else {
        ability.cost.as_ref()
    };
    if !options.no_reactions
        && try_spell_cast_reactions(
            state,
            SpellCastEvent {
                caster: actor,
                ability,
                slot_level,
                spent_cost: spent_cost_for_counter,
                cast_marker,
                has_any_component,
            },
            rng,
            log,
        )?
    {
        if settlement.concentration_started {
            break_concentration_with_rng(state, actor, rng, log);
        }
        return Ok(());
    }
    if manual_confirmed {
        log.log(format_args!("MANUAL CONFIRMED: {}", ability.display_name()));
    }
    let requires_concentration = ability.concentration
        && !ability
            .no_concentration_at_slot
            .is_some_and(|min| slot_level.is_some_and(|s| s >= i32::from(min)));
    if requires_concentration && !settlement.concentration_started {
        begin_concentration_with_rng(state, actor, ability, cast_level, rng, log);
    }
    if let Some(manual) = &ability.manual {
        log.log(format_args!("MANUAL: {manual}"));
    }
    let mut effect_source = source.clone();
    if !requires_concentration {
        effect_source.concentration = false;
    }
    if let Some(slot_level) = slot_level {
        effect_source.slot_level = Some(slot_level);
    }
    if let Some(amount) = cast.amount {
        effect_source.amount = Some(amount as i32);
    }
    if cast.metamagic == Some(crate::content::schema::MetamagicKind::Empowered) {
        let cha_mod = state.combatants[actor]
            .creature
            .ability_modifier(AbilityName::Cha)
            .max(1) as u32;
        effect_source.empowered_rerolls = Some(cha_mod);
    }
    let source_is_spell = effect_source
        .tags
        .iter()
        .any(|tag| tag.eq_ignore_ascii_case("spell"));
    let zone_effect_source = effect_source.clone();
    let context_base = EffectContext {
        actor,
        target: None,
        source: Some(effect_source),
        attack: None,
        option,
        crit: false,
        damage_dealt: 0,
        damage_scale: 1.0,
        has_advantage: options.advantage,
        has_disadvantage: options.disadvantage,
        dc_override: None,
    };
    log.log(format_args!(
        "{} uses {}",
        state.combatants[actor].name,
        ability.display_name()
    ));
    for note in plan.iter().flat_map(|plan| plan.notes.iter()) {
        log.log(format_args!("{note}"));
    }
    if self_area {
        let area_spec = ability
            .area
            .as_ref()
            .expect("self-source area always has an area spec");
        let shape = area_spec.shape.unwrap_or(AreaShape::Sphere);
        let direction = self_area_facing
            .map(|facing| format!(" facing {}", facing_label(facing)))
            .unwrap_or_default();
        if effective_targets.is_empty() {
            log.log(format_args!(
                "`{}` — {} {} ft{}: no other creature in the area (the caster is excluded)",
                ability.display_name(),
                area_shape_label(shape),
                area_spec.radius,
                direction
            ));
        } else {
            let names = effective_targets
                .iter()
                .map(|index| state.combatants[*index].name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            log.log(format_args!(
                "`{}` — {} {} ft{} hits {names} (the caster is excluded)",
                ability.display_name(),
                area_shape_label(shape),
                area_spec.radius,
                direction
            ));
        }
    }
    // Upcast/cantrip scaling replaces the main damage/heal dice only; the
    // effect list itself never changes shape (v1.6 invariant).
    let effects: std::borrow::Cow<[Effect]> =
        match plan.as_ref().and_then(|plan| plan.main_dice.as_deref()) {
            Some(dice) => match replace_main_dice(&ability.effects, dice) {
                Some(patched) if ability.zone.is_some() => {
                    let _ = patched;
                    std::borrow::Cow::Owned(zones::replace_all_main_dice(&ability.effects, dice))
                }
                Some(patched) => std::borrow::Cow::Owned(patched),
                None if ability
                    .zone
                    .as_ref()
                    .is_some_and(zones::zone_has_scalable_main_dice)
                    || casting::effects_have_weapon_enchant_scaling(state, &ability.effects) =>
                {
                    std::borrow::Cow::Borrowed(&ability.effects)
                }
                None => bail!(
                    "`{}` has no main damage or heal effect to scale with `{dice}`",
                    ability.display_name()
                ),
            },
            None => match slot_scale_steps {
                Some((steps, extra_die)) => {
                    if let Some(patched) =
                        append_main_damage_dice(&ability.effects, steps, &extra_die)
                    {
                        std::borrow::Cow::Owned(patched)
                    } else {
                        std::borrow::Cow::Borrowed(&ability.effects)
                    }
                }
                None => std::borrow::Cow::Borrowed(&ability.effects),
            },
        };
    if source_is_spell && !options.no_reactions && target_spec.target_type == TargetType::Creature {
        let source = context_base.source.as_ref().expect("spell has a source");
        let mut offered = BTreeSet::new();
        for &target in &effective_targets {
            if offered.insert(target) {
                try_defensive_reaction(
                    state,
                    target,
                    DefensiveReactionEvent::TargetedSpell {
                        caster: actor,
                        source,
                    },
                    rng,
                    log,
                )?;
            }
        }
    }
    let deferred_own_spell_end = source_is_spell && effects_have_attack(&effects);
    if source_is_spell && !deferred_own_spell_end {
        fire_ends_on(state, actor, EndsOn::OwnSpell, log);
    }
    if source_is_spell
        && !subtle_active
        && ability.spell.as_ref().is_some_and(|s| s.components.verbal)
    {
        let hide_cond = state
            .content
            .rules
            .combat_actions
            .as_ref()
            .and_then(|ca| ca.hide.as_ref())
            .and_then(|h| h.condition.clone())
            .or_else(|| {
                state
                    .content
                    .rules
                    .basic_actions
                    .as_ref()
                    .and_then(|actions| actions.get("hide").cloned())
            })
            .unwrap_or_else(|| "hidden".to_string());
        if state.combatants[actor].has_condition(&state.content, &hide_cond) {
            remove_condition_from(state, actor, &hide_cond, "cast verbal spell", log);
        }
    }
    if source_is_spell && !effective_targets.is_empty() {
        let base_spell_level = ability
            .spell
            .as_ref()
            .map(|s| s.level)
            .or_else(|| ability.slot_level.map(|l| l.max(0) as u8))
            .unwrap_or(0);
        let ability_name = ability.display_name().to_string();
        effective_targets.retain(|&target| {
            if let Some((barrier_name, max_level)) =
                zones::spell_blocked_by_barrier(state, actor, target, base_spell_level)
            {
                log.log(format_args!(
                    "{} is unaffected by {ability_name} (blocked by {barrier_name}, blocks spells up to level {max_level})",
                    state.combatants[target].name
                ));
                false
            } else {
                true
            }
        });
    }
    let prev_tp = state.teleport_destination.take();
    state.teleport_destination = zone_center.map(|center| center.position.clone());
    let run_result = (|| -> Result<()> {
        match target_spec.target_type {
            TargetType::SelfTarget if self_area => {
                for target in &effective_targets {
                    let context = EffectContext {
                        target: Some(*target),
                        ..context_base.clone()
                    };
                    apply_effects(state, &context, &effects, rng, log)?;
                }
            }
            TargetType::SelfTarget => {
                let context = EffectContext {
                    target: Some(actor),
                    ..context_base
                };
                apply_effects(state, &context, &effects, rng, log)?;
            }
            TargetType::Creature if split_damage.is_some() => {
                let [Effect::Damage(damage)] = effects.as_ref() else {
                    unreachable!("split damage validated before spell settlement");
                };
                let effective_repeat = damage.repeat + extra_targets_for_cast(ability, slot_level);
                if effective_targets.len() == 1 {
                    let mut damage = damage.clone();
                    damage.repeat = effective_repeat;
                    let context = EffectContext {
                        target: Some(effective_targets[0]),
                        ..context_base.clone()
                    };
                    apply_damage_effect(state, &context, &damage, rng, log)?;
                } else {
                    let mut resolved_targets = BTreeSet::new();
                    for &target in &effective_targets {
                        if !resolved_targets.insert(target) {
                            continue;
                        }
                        let mut damage = damage.clone();
                        damage.repeat =
                            effective_targets.iter().filter(|&&id| id == target).count() as u32;
                        let context = EffectContext {
                            target: Some(target),
                            ..context_base.clone()
                        };
                        apply_damage_effect(state, &context, &damage, rng, log)?;
                    }
                }
            }
            TargetType::Creature if split_attack.is_some() => {
                let base_count = target_spec.count.unwrap_or(1).max(1);
                let effective_count =
                    effective_attack_count(state, actor, ability, base_count, slot_level);
                let attack_targets: Vec<usize> = if effective_targets.len() == 1 {
                    vec![effective_targets[0]; effective_count as usize]
                } else {
                    effective_targets.clone()
                };
                let mut logged_dead = BTreeSet::new();
                for target in attack_targets {
                    if state.combatants[actor].is_dead() {
                        break;
                    }
                    if state.combatants[target].is_dead() {
                        if logged_dead.insert(target) {
                            let name = &state.combatants[target].name;
                            log.log(format_args!(
                                "{name} is already down; remaining attack(s) have no effect"
                            ));
                        }
                        continue;
                    }
                    let context = EffectContext {
                        target: Some(target),
                        ..context_base.clone()
                    };
                    apply_effects(state, &context, &effects, rng, log)?;
                }
            }
            TargetType::Creature | TargetType::Zone => {
                for target in &effective_targets {
                    let context = EffectContext {
                        target: Some(*target),
                        ..context_base.clone()
                    };
                    apply_effects(state, &context, &effects, rng, log)?;
                }
            }
        }
        Ok(())
    })();
    state.teleport_destination = prev_tp;
    run_result?;
    if let Some(zone_spec) = &ability.zone {
        zones::create_zone(
            state,
            actor,
            ability,
            zone_spec,
            &zone_effect_source,
            cast_level,
            targets,
            zone_center,
            &cast.zone,
            rng,
            log,
        )?;
    }
    if deferred_own_spell_end {
        fire_ends_on(state, actor, EndsOn::OwnSpell, log);
    }
    run_ready_triggers(state, ReadyTrigger::Ability, actor, rng, log);
    Ok(())
}
