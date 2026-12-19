use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_attack(
    state: &mut EncounterState,
    attacker: usize,
    target: usize,
    profile: &AttackProfile,
    source: Option<&EffectSource>,
    options: &AttackOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
    economy_spent: bool,
    ignore_range: bool,
) -> Result<()> {
    let wants_nonlethal = options.nonlethal
        || state.combatants[attacker]
            .creature
            .tags
            .as_ref()
            .is_some_and(|tags| tags.iter().any(|tag| tag == "nonlethal"));
    let melee = matches!(profile.kind, AttackKind::Melee | AttackKind::MeleeOrRanged)
        && attacker_in_melee_reach(state, attacker, target, profile);
    if options.nonlethal && !melee {
        log.log(format_args!(
            "note: non-lethal ignored for `{}`: only melee attacks can knock out (2024 PHB)",
            profile.name
        ));
    }
    let previous = state.nonlethal_active;
    state.nonlethal_active = wants_nonlethal && melee;
    let result = resolve_attack_inner(
        state,
        attacker,
        target,
        profile,
        source,
        options,
        rng,
        log,
        economy_spent,
        ignore_range,
    );
    state.nonlethal_active = previous;
    result?;
    run_ready_triggers(state, ReadyTrigger::Attacked, attacker, rng, log);
    Ok(())
}

pub(super) fn attacker_in_melee_reach(
    state: &EncounterState,
    attacker: usize,
    target: usize,
    profile: &AttackProfile,
) -> bool {
    if profile.kind == AttackKind::Melee {
        return true;
    }
    if spatial_query_enabled(state) {
        if let Some(reachable) = spatial_can_reach(state, attacker, target, profile.reach) {
            return reachable;
        }
    }
    let Some(space) = state.space() else {
        return true;
    };
    let from = state.combatants[attacker].position_ref();
    let to = state.combatants[target].position_ref();
    space.can_reach(from.as_ref(), to.as_ref(), profile.reach)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_attack_inner(
    state: &mut EncounterState,
    attacker: usize,
    target: usize,
    profile: &AttackProfile,
    source: Option<&EffectSource>,
    options: &AttackOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
    economy_spent: bool,
    ignore_range: bool,
) -> Result<()> {
    if economy_spent {
        // Caller already spent the action (multiattack / ability effect).
    }
    ensure_can_act(state, attacker)?;
    ensure_can_target_other(state, attacker, target)?;
    ensure_targetable(state, target)?;
    if options.use_bi {
        ensure_bonus_die_available(state, attacker)?;
    }
    if options.use_inspiration {
        ensure_inspiration_available(state, attacker)?;
    }
    let enchanted = apply_weapon_enchant(state, attacker, profile);
    let profile = enchanted.as_ref();

    let attacker_name = state.combatants[attacker].name.clone();
    let target_name = state.combatants[target].name.clone();
    // Collect both flags from every source, then resolve once: any advantage
    // plus any disadvantage cancels to a normal roll.
    let mut has_advantage = options.advantage;
    let mut has_disadvantage = options.disadvantage;
    let mut advantage_sources = Vec::new();
    let mut disadvantage_sources = Vec::new();
    if options.advantage {
        advantage_sources.push("command".to_string());
    }
    if options.disadvantage {
        disadvantage_sources.push("command".to_string());
    }

    let facts = profile.facts();
    let fast_path = source.is_none()
        && !has_modifier_sources(state, attacker)
        && !has_modifier_sources(state, target);
    let attack_ability = profile
        .ability
        .or_else(|| ability_name_from_attack_kind(profile.kind, &state.combatants[attacker]));
    if heavy_encumbrance(state, attacker, attack_ability) {
        has_disadvantage = true;
        disadvantage_sources.push("heavy encumbrance".to_string());
    }
    let attacker_context = PredicateContext {
        self_idx: attacker,
        actor: attacker,
        target: Some(target),
        attacker: Some(attacker),
        linked: None,
        source: None,
        attack: facts.clone(),
        has_advantage: false,
        has_disadvantage: false,
        damage_dealt: 0,
        slot_level: source.and_then(|source| source.slot_level),
        current_attack_total: None,
        current_ac: None,
        ability: attack_ability,
        skill: None,
        damage_type: None,
        source_tags: profile.tags.clone(),
        source_has_any_component: false,
    };
    let target_context = PredicateContext {
        self_idx: target,
        actor: target,
        target: Some(target),
        attacker: Some(attacker),
        linked: None,
        source: None,
        attack: facts.clone(),
        has_advantage: false,
        has_disadvantage: false,
        damage_dealt: 0,
        slot_level: source.and_then(|source| source.slot_level),
        current_attack_total: None,
        current_ac: None,
        ability: attack_ability,
        skill: None,
        damage_type: None,
        source_tags: profile.tags.clone(),
        source_has_any_component: false,
    };

    if !fast_path {
        for collected in collect_modifiers(
            state,
            attacker,
            ModifierApplies::AttackRoll,
            &attacker_context,
            source,
        ) {
            if visibility_condition_ignored(state, attacker, target, &collected) {
                continue;
            }
            match collected.modifier.effect {
                ModifierEffect::Advantage => {
                    advantage_sources.push(collected.label.clone());
                    has_advantage = true;
                }
                ModifierEffect::Disadvantage => {
                    disadvantage_sources.push(collected.label.clone());
                    has_disadvantage = true;
                }
                _ => {}
            }
        }
        for collected in collect_modifiers(
            state,
            target,
            ModifierApplies::IncomingAttack,
            &target_context,
            None,
        ) {
            if visibility_condition_ignored(state, target, attacker, &collected) {
                continue;
            }
            match collected.modifier.effect {
                ModifierEffect::Advantage => {
                    advantage_sources.push(collected.label.clone());
                    has_advantage = true;
                }
                ModifierEffect::Disadvantage => {
                    disadvantage_sources.push(collected.label.clone());
                    has_disadvantage = true;
                }
                _ => {}
            }
        }
    }

    // Range, reach and light.
    let space = state
        .space()
        .ok_or_else(|| anyhow!("this state has no scene"))?;
    let attacker_position = state.combatants[attacker].position_ref();
    let target_position = state.combatants[target].position_ref();
    let (attacker_position, target_position) =
        (attacker_position.as_ref(), target_position.as_ref());
    let spatial = spatial_query_enabled(state);
    let distance = if spatial {
        match spatial_body_distance(state, attacker, target) {
            Some(distance) => distance,
            None => space
                .distance(attacker_position, target_position)
                .ok_or_else(|| anyhow!("no path between the combatants"))?,
        }
    } else {
        space
            .distance(attacker_position, target_position)
            .ok_or_else(|| anyhow!("no path between the combatants"))?
    };
    let in_reach = if spatial {
        spatial_can_reach(state, attacker, target, profile.reach)
            .unwrap_or_else(|| space.can_reach(attacker_position, target_position, profile.reach))
    } else {
        space.can_reach(attacker_position, target_position, profile.reach)
    };
    if !ignore_range {
        let mut kind = profile.kind;
        if kind == AttackKind::MeleeOrRanged {
            kind = if in_reach {
                AttackKind::Melee
            } else {
                AttackKind::Ranged
            };
        }
        match kind {
            AttackKind::Melee => {
                if !in_reach {
                    bail!(
                        "`{target_name}` is out of reach ({distance} ft; reach {})",
                        profile.reach
                    );
                }
            }
            AttackKind::Ranged | AttackKind::MeleeOrRanged => {
                let Some([normal, long]) = profile.range else {
                    bail!("`{}` has no range", profile.name);
                };
                if distance > long {
                    bail!("`{target_name}` is out of range ({distance} ft; long range {long})");
                }
                if distance > normal {
                    disadvantage_sources.push("long range".to_string());
                    has_disadvantage = true;
                }
                if hostile_within_5(state, attacker) {
                    disadvantage_sources.push("ranged in melee".to_string());
                    has_disadvantage = true;
                }
            }
        }
        if spatial {
            ensure_spatial_line_of_sight(state, attacker, target)?;
        }
    }
    let hidden_modifier = disadvantage_sources.iter().any(|source| {
        source.eq_ignore_ascii_case("hidden") || source.eq_ignore_ascii_case("invisible")
    });
    let unseen_modifier = advantage_sources.iter().any(|source| {
        source.eq_ignore_ascii_case("hidden") || source.eq_ignore_ascii_case("invisible")
    });
    let attacker_view = can_see(state, attacker, target);
    if log.enabled()
        && state.content.ruleset == "2024"
        && visibility_penalty_from(&attacker_view)
        && locates_by_tremorsense(state, attacker, target)
    {
        log.log(format_args!(
            "{attacker_name} pinpoints the target with tremorsense"
        ));
    }
    if visibility_penalty_from(&attacker_view) && !hidden_modifier {
        let label = if attacker_view.light == Light::Dark
            && attacker_view.obscurement != Obscurement::Heavy
        {
            "darkness"
        } else if attacker_view.obscurement == Obscurement::Heavy {
            "heavy obscurement"
        } else {
            "unseen"
        };
        disadvantage_sources.push(format!(
            "{label} (cannot see target; {}: {})",
            attacker_view.source, attacker_view.reason
        ));
        has_disadvantage = true;
    }
    let target_view = can_see(state, target, attacker);
    if visibility_penalty_from(&target_view) && !unseen_modifier {
        advantage_sources.push(format!(
            "unseen (target cannot see attacker; {}: {})",
            target_view.source, target_view.reason
        ));
        has_advantage = true;
    }
    drop(space);

    // Attack roll bonuses.
    let mut bonuses = Vec::new();
    if !fast_path {
        for collected in collect_modifiers(
            state,
            attacker,
            ModifierApplies::AttackRoll,
            &attacker_context,
            source,
        ) {
            if matches!(
                collected.modifier.effect,
                ModifierEffect::Bonus | ModifierEffect::Penalty
            ) && modifier_available(state, &state.combatants[attacker], &collected, None)
            {
                bonuses.extend(roll_bonus_terms(
                    state,
                    attacker,
                    std::slice::from_ref(&collected),
                    rng,
                )?);
                mark_once(
                    &mut state.combatants[attacker],
                    &collected.key,
                    None,
                    state.round,
                );
            }
        }
        for collected in collect_modifiers(
            state,
            target,
            ModifierApplies::IncomingAttack,
            &target_context,
            None,
        ) {
            if matches!(
                collected.modifier.effect,
                ModifierEffect::Bonus | ModifierEffect::Penalty
            ) {
                bonuses.extend(roll_bonus_terms(
                    state,
                    target,
                    std::slice::from_ref(&collected),
                    rng,
                )?);
            }
        }
    }

    let is_melee_attack = matches!(profile.kind, AttackKind::Melee)
        || (profile.kind == AttackKind::MeleeOrRanged && in_reach);
    if forms_env::underwater_attack_disadvantage(state, attacker, profile, is_melee_attack) {
        has_disadvantage = true;
        disadvantage_sources.push("underwater".to_string());
    }
    if state.content.ruleset == "2024" {
        // 2024 allows 1 free weapon draw/stow per Attack action attack.
        state.combatants[attacker].weapon_swapped = false;
    }
    apply_flanking_to_attack(
        state,
        attacker,
        target,
        is_melee_attack,
        &mut has_advantage,
        &mut advantage_sources,
        &mut bonuses,
        log,
    );

    if options.use_bi {
        let term = consume_bonus_die(state, attacker, rng, log)?;
        bonuses.push(term);
    }
    let mut pending_heroic_reroll = false;
    if options.use_inspiration {
        match consume_inspiration(state, attacker, log)? {
            crate::content::schema::InspirationMode::PreRollAdvantage => {
                has_advantage = true;
                advantage_sources.push("inspiration".to_string());
            }
            crate::content::schema::InspirationMode::PostRollReroll => {
                pending_heroic_reroll = true;
            }
        }
    }
    let (base_ac, ac_terms) = effective_ac(state, target, Some(attacker), &facts)?;
    let attack_mod = profile.attack_modifier(&state.combatants[attacker]);
    let context = source_context(state, attacker, source, Some(attack_mod), None);
    let base = if log.enabled() {
        let (_, to_hit_expr) = evaluate_value(&context, &profile.to_hit)
            .with_context(|| format!("attack `{}` to_hit", profile.name))?;
        to_hit_expr.modifier
    } else {
        let bonus_total: i32 = bonuses.iter().map(|term| term.record.total).sum();
        evaluate_dice(&context, &profile.to_hit)
            .with_context(|| format!("attack `{}` to_hit", profile.name))?
            .modifier
            + bonus_total
    };
    let mode = RollMode::from_flags(has_advantage, has_disadvantage);
    let mut result = if log.enabled() {
        roll_d20(
            state,
            attacker,
            base,
            mode,
            bonuses,
            advantage_sources,
            disadvantage_sources,
            rng,
        )
    } else {
        roll_d20_quiet(
            state,
            attacker,
            base,
            mode,
            advantage_sources,
            disadvantage_sources,
            rng,
        )
    };
    if pending_heroic_reroll {
        let initial_hit = result.nat20 || (!result.nat1 && result.total >= base_ac);
        if !initial_hit {
            apply_heroic_reroll(&mut result, &attacker_name, rng, log);
        }
    }
    if try_mirror_image_pre_roll(
        state, attacker, target, distance, profile, &result, rng, log,
    ) {
        return Ok(());
    }
    let mut hit = result.nat20 || (!result.nat1 && result.total >= base_ac);
    let mut crit = result.nat20;
    let mut current_ac = base_ac;
    let mut current_terms = if log.enabled() {
        ac_terms.clone()
    } else {
        Vec::new()
    };
    if log.enabled() {
        log.log(format_args!(
            "{attacker_name} attacks {target_name} with {}: {} vs {} {}",
            profile.name,
            result.text(),
            ac_text(base_ac, &current_terms),
            if hit { "HIT" } else { "MISS" }
        ));
    }

    if hit
        && !options.no_reactions
        && try_defensive_reaction(
            state,
            target,
            DefensiveReactionEvent::Hit {
                attacker,
                profile,
                facts: &facts,
                total: result.total,
                ac: current_ac,
            },
            rng,
            log,
        )?
    {
        (current_ac, current_terms) = effective_ac(state, target, Some(attacker), &facts)?;
        if !result.nat20 && result.total < current_ac {
            hit = false;
            log.log(format_args!(
                "{} now misses: {} vs {} MISS",
                attacker_name,
                result.total,
                ac_text(current_ac, &current_terms)
            ));
        } else if current_ac != base_ac {
            log.log(format_args!(
                "{} still hits after the reaction's AC bonus: {} vs {} HIT",
                attacker_name,
                result.total,
                ac_text(current_ac, &current_terms)
            ));
        }
    }

    if hit {
        if try_mirror_image_on_hit(state, attacker, target, distance, profile, rng, log) {
            return Ok(());
        }
        for collected in collect_modifiers(
            state,
            target,
            ModifierApplies::IncomingAttack,
            &target_context,
            None,
        ) {
            if collected.modifier.effect == ModifierEffect::AutoCrit {
                crit = true;
            }
        }
        let mut attack_context = EffectContext {
            actor: attacker,
            target: Some(target),
            source: source.cloned(),
            attack: Some(profile.clone()),
            option: None,
            crit,
            damage_dealt: 0,
            damage_scale: 1.0,
            has_advantage: result.mode == RollMode::Advantage,
            has_disadvantage: result.mode == RollMode::Disadvantage,
            dc_override: None,
        };
        attack_context.damage_dealt =
            apply_attack_damage_parts(state, &attack_context, &profile.damage, rng, log)?;
        if is_melee_attack
            && profile.mastery.as_deref().is_some_and(|id| {
                state
                    .content
                    .masteries
                    .get(id)
                    .is_some_and(|def| def.extra_adjacent_attack)
            })
        {
            state.combatants[attacker].once_used.insert(
                format!(
                    "turn:mastery:extra-adjacent-hit:{}:{target_name}",
                    profile.id
                ),
                state.round,
            );
        }
        run_mastery_triggers(
            state,
            attacker,
            target,
            profile,
            &attack_context,
            TriggerWhen::OnHit,
            rng,
            log,
        )?;
        apply_effects(state, &attack_context, &profile.on_hit, rng, log)?;
        run_owned_triggers_for(
            state,
            attacker,
            TriggerWhen::OnHit,
            Some(target),
            profile,
            &attack_context,
            rng,
            log,
        )?;
        run_condition_triggers_for(
            state,
            attacker,
            TriggerWhen::OnHit,
            Some(target),
            profile,
            &attack_context,
            rng,
            log,
        )?;
        let defender_context = EffectContext {
            actor: target,
            target: Some(attacker),
            source: source.cloned(),
            attack: Some(profile.clone()),
            option: None,
            crit: false,
            damage_dealt: attack_context.damage_dealt,
            damage_scale: 1.0,
            has_advantage: false,
            has_disadvantage: false,
            dc_override: None,
        };
        run_condition_triggers_for(
            state,
            target,
            TriggerWhen::OnHitTaken,
            Some(attacker),
            profile,
            &defender_context,
            rng,
            log,
        )?;
    } else {
        let mut attack_context = EffectContext {
            actor: attacker,
            target: Some(target),
            source: source.cloned(),
            attack: Some(profile.clone()),
            option: None,
            crit: false,
            damage_dealt: 0,
            damage_scale: 1.0,
            has_advantage: result.mode == RollMode::Advantage,
            has_disadvantage: result.mode == RollMode::Disadvantage,
            dc_override: None,
        };
        if profile.half_on_miss {
            let half_context = EffectContext {
                damage_scale: 0.5,
                crit: false,
                ..attack_context.clone()
            };
            attack_context.damage_dealt =
                apply_attack_damage_parts(state, &half_context, &profile.damage, rng, log)?;
        }
        run_mastery_triggers(
            state,
            attacker,
            target,
            profile,
            &attack_context,
            TriggerWhen::OnMiss,
            rng,
            log,
        )?;
        apply_effects(state, &attack_context, &profile.on_miss, rng, log)?;
        run_owned_triggers_for(
            state,
            attacker,
            TriggerWhen::OnMiss,
            Some(target),
            profile,
            &attack_context,
            rng,
            log,
        )?;
        run_condition_triggers_for(
            state,
            attacker,
            TriggerWhen::OnMiss,
            Some(target),
            profile,
            &attack_context,
            rng,
            log,
        )?;
    }

    // Ends-on events tied to attacking / dealing damage.
    fire_ends_on(state, attacker, EndsOn::OwnAttack, log);
    if hit {
        fire_ends_on(state, attacker, EndsOn::DealsDamage, log);
    }
    if !fast_path {
        finish_collected_modifiers(
            state,
            attacker,
            ModifierApplies::AttackRoll,
            &attacker_context,
            source,
            log,
        );
        finish_collected_modifiers(
            state,
            target,
            ModifierApplies::IncomingAttack,
            &target_context,
            None,
            log,
        );
    }
    Ok(())
}

/// Returns true when `needle` matches `haystack` on ASCII word boundaries
/// (non-alphanumeric boundaries or string edges), so `"club"` matches `"club"`,
/// `"wooden-club"`, and `"+1 club"`, but never `"greatclub"`.
fn matches_word_boundary(haystack: &str, needle: &str) -> bool {
    let needle = needle.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return false;
    }
    let hay = haystack.to_ascii_lowercase();
    if hay == needle {
        return true;
    }
    let bytes = hay.as_bytes();
    let mut offset = 0;
    while let Some(pos) = hay[offset..].find(&needle) {
        let start = offset + pos;
        let end = start + needle.len();
        let left_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        offset = start + 1;
    }
    false
}

/// Applies any active `ConditionDef.weapon_enchant` (e.g. Shillelagh) to a
/// matching melee weapon attack profile.
fn apply_weapon_enchant<'a>(
    state: &EncounterState,
    attacker: usize,
    profile: &'a AttackProfile,
) -> std::borrow::Cow<'a, AttackProfile> {
    if profile.kind != AttackKind::Melee
        || profile.tags.iter().any(|t| t.eq_ignore_ascii_case("spell"))
    {
        return std::borrow::Cow::Borrowed(profile);
    }
    let combatant = &state.combatants[attacker];
    let spec = combatant.conditions.iter().find_map(|active| {
        let def = state.content.conditions.get(&active.condition)?;
        let spec = def.weapon_enchant.as_ref()?;
        let matches = spec.weapons.is_empty()
            || spec.weapons.iter().any(|w| {
                matches_word_boundary(&profile.id, w) || matches_word_boundary(&profile.name, w)
            });
        matches.then_some(spec)
    });
    let Some(spec) = spec else {
        return std::borrow::Cow::Borrowed(profile);
    };
    let mut updated = profile.clone();
    let base_ability_mod = profile.attack_modifier(combatant);
    let prof = combatant.creature.proficiency_bonus();
    let eval_ctx = score_context(combatant);
    let spell_mod = combatant
        .creature
        .spellcasting
        .as_ref()
        .map(|sc| combatant.creature.ability_modifier(sc.ability));
    if spec.use_spellcasting_ability {
        if let Some(mod_val) = spell_mod {
            let existing_magic = evaluate_value(&eval_ctx, &profile.to_hit)
                .ok()
                .map(|(_, expr)| (expr.modifier - (base_ability_mod + prof)).max(0))
                .unwrap_or(0);
            updated.to_hit = ExprValue::Number(i64::from(mod_val + prof + existing_magic));
        }
    }
    let level = combatant
        .creature
        .level
        .unwrap_or(1)
        .clamp(1, i32::from(u8::MAX)) as u8;
    let scaled_die = spec
        .dice_by_character_level
        .iter()
        .rev()
        .find(|(&tier, _)| level >= tier)
        .map(|(_, die)| die.as_str())
        .or(spec.damage_die.as_deref());
    if let Some(first) = updated.damage.first_mut() {
        if let Some(die) = scaled_die {
            let existing_magic = evaluate_value(&eval_ctx, &first.dice)
                .ok()
                .map(|(_, expr)| (expr.modifier - base_ability_mod).max(0))
                .unwrap_or(0);
            let bonus = if spec.use_spellcasting_ability {
                spell_mod.unwrap_or(0)
            } else {
                0
            } + existing_magic;
            first.dice = if bonus == 0 {
                ExprValue::Text(die.to_string())
            } else {
                ExprValue::Text(format!("{die}{bonus:+}"))
            };
        }
        if let Some(dtype) = &spec.damage_type {
            first.damage_type = crate::content::schema::DamageType(dtype.clone());
        }
    }
    std::borrow::Cow::Owned(updated)
}

/// True when `attacker` is immune to illusory duplicates on `target` (blinded,
/// or perceives `target` with blindsight or truesight within range).
fn attacker_immune_to_mirror_duplicates(
    state: &EncounterState,
    attacker: usize,
    distance: i32,
) -> bool {
    if state.combatants[attacker].has_condition(&state.content, "blinded") {
        return true;
    }
    let senses = parse_senses(state.combatants[attacker].creature.senses.as_deref());
    senses_in_range(senses.blindsight, distance) || senses_in_range(senses.truesight, distance)
}

/// Pre-AC illusory duplicate redirection (`MirrorDuplicatesMode::PreRollD20`, e.g. 2014 Mirror Image).
/// Returns `true` when the attack was redirected to a duplicate (consuming the attack).
#[allow(clippy::too_many_arguments)]
fn try_mirror_image_pre_roll(
    state: &mut EncounterState,
    attacker: usize,
    target: usize,
    distance: i32,
    profile: &AttackProfile,
    result: &D20Result,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> bool {
    use crate::content::schema::MirrorDuplicatesMode;
    if attacker_immune_to_mirror_duplicates(state, attacker, distance) {
        return false;
    }
    let found = state.combatants[target]
        .conditions
        .iter()
        .enumerate()
        .find_map(|(idx, active)| {
            let remaining = active.charges.unwrap_or(0);
            if remaining == 0 {
                return None;
            }
            let def = state.content.conditions.get(&active.condition)?;
            let spec = def.defense.mirror_duplicates.as_ref()?;
            match &spec.mode {
                MirrorDuplicatesMode::PreRollD20 {
                    thresholds,
                    ac_base,
                } => {
                    let threshold = *thresholds
                        .get((remaining - 1) as usize)
                        .or_else(|| thresholds.last())?;
                    Some((
                        idx,
                        active.condition.clone(),
                        def.display_name().to_string(),
                        remaining,
                        threshold,
                        *ac_base,
                    ))
                }
                _ => None,
            }
        });
    let Some((cond_idx, cond_id, label, remaining, threshold, ac_base)) = found else {
        return false;
    };
    let redirect_roll = rng.roll_die(20);
    if redirect_roll < threshold {
        if log.enabled() {
            log.log(format_args!(
                "{label}: d20({redirect_roll}) < {threshold} (with {remaining} duplicate(s)) — attack stays on {}",
                state.combatants[target].name
            ));
        }
        return false;
    }
    let dup_ac = ac_base
        + state.combatants[target]
            .creature
            .ability_modifier(AbilityName::Dex);
    let dup_hit = result.nat20 || (!result.nat1 && result.total >= dup_ac);
    let attacker_name = state.combatants[attacker].name.clone();
    let target_name = state.combatants[target].name.clone();
    if dup_hit {
        let new_remaining = remaining.saturating_sub(1);
        if new_remaining == 0 {
            state.combatants[target].conditions.remove(cond_idx);
        } else {
            state.combatants[target].conditions[cond_idx].charges = Some(new_remaining);
        }
        if log.enabled() {
            log.log(format_args!(
                "{label}: d20({redirect_roll}) >= {threshold} — {attacker_name}'s {} ({}) hits a duplicate of {target_name} (AC {dup_ac}) and destroys it ({new_remaining} remaining)",
                profile.name,
                result.text()
            ));
            if new_remaining == 0 {
                log.log(format_args!(
                    "{target_name} is no longer {cond_id} (all duplicates destroyed)"
                ));
            }
        }
    } else if log.enabled() {
        log.log(format_args!(
            "{label}: d20({redirect_roll}) >= {threshold} — {attacker_name}'s {} ({}) misses a duplicate of {target_name} (AC {dup_ac}; {remaining} remaining)",
            profile.name,
            result.text()
        ));
    }
    true
}

/// On-hit illusory duplicate redirection (`MirrorDuplicatesMode::OnHitD6`, e.g. 2024 Mirror Image).
/// Returns `true` when a duplicate absorbed the hit and was destroyed.
fn try_mirror_image_on_hit(
    state: &mut EncounterState,
    attacker: usize,
    target: usize,
    distance: i32,
    profile: &AttackProfile,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> bool {
    use crate::content::schema::MirrorDuplicatesMode;
    if attacker_immune_to_mirror_duplicates(state, attacker, distance) {
        return false;
    }
    let found = state.combatants[target]
        .conditions
        .iter()
        .enumerate()
        .find_map(|(idx, active)| {
            let remaining = active.charges.unwrap_or(0);
            if remaining == 0 {
                return None;
            }
            let def = state.content.conditions.get(&active.condition)?;
            let spec = def.defense.mirror_duplicates.as_ref()?;
            match &spec.mode {
                MirrorDuplicatesMode::OnHitD6 { min_die } => Some((
                    idx,
                    active.condition.clone(),
                    def.display_name().to_string(),
                    remaining,
                    *min_die,
                )),
                _ => None,
            }
        });
    let Some((cond_idx, cond_id, label, remaining, min_die)) = found else {
        return false;
    };
    let mut rolls = Vec::with_capacity(remaining as usize);
    let mut redirected = false;
    for _ in 0..remaining {
        let die = rng.roll_die(6);
        if die >= min_die {
            redirected = true;
        }
        rolls.push(die);
    }
    let target_name = state.combatants[target].name.clone();
    let attacker_name = state.combatants[attacker].name.clone();
    let dice_text = rolls
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    if !redirected {
        if log.enabled() {
            log.log(format_args!(
                "{label}: {remaining}d6({dice_text}) < {min_die} — {attacker_name}'s {} hits {target_name}",
                profile.name
            ));
        }
        return false;
    }
    let new_remaining = remaining.saturating_sub(1);
    if new_remaining == 0 {
        state.combatants[target].conditions.remove(cond_idx);
    } else {
        state.combatants[target].conditions[cond_idx].charges = Some(new_remaining);
    }
    if log.enabled() {
        log.log(format_args!(
            "{label}: {remaining}d6({dice_text}) >= {min_die} — {attacker_name}'s {} destroys a duplicate of {target_name} instead ({new_remaining} remaining)",
            profile.name
        ));
        if new_remaining == 0 {
            log.log(format_args!(
                "{target_name} is no longer {cond_id} (all duplicates destroyed)"
            ));
        }
    }
    true
}
