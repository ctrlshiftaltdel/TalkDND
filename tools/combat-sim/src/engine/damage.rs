use super::*;

// ---------------------------------------------------------------------------
// Damage and healing
// ---------------------------------------------------------------------------

pub(super) fn apply_damage_rolls(
    state: &mut EncounterState,
    target: usize,
    source: usize,
    rolls: Vec<(RollRecord, String)>,
    source_tags: &[String],
    critical: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<i32> {
    apply_damage_rolls_with_floor(
        state,
        target,
        source,
        rolls,
        source_tags,
        critical,
        None,
        rng,
        log,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_damage_rolls_with_floor(
    state: &mut EncounterState,
    target: usize,
    source: usize,
    rolls: Vec<(RollRecord, String)>,
    source_tags: &[String],
    critical: bool,
    min_hp: Option<i32>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<i32> {
    if rolls.is_empty() {
        return Ok(0);
    }
    let name = if log.enabled() {
        state.combatants[target].name.clone()
    } else {
        String::new()
    };
    // Resistance, vulnerability and immunity apply once to the summed raw
    // damage of each type, not to each part separately: two 1-point slashing
    // parts against resistance deal 1, not 0 + 0.
    let logging = log.enabled();
    let mut grouped: BTreeMap<String, (i32, Vec<String>)> = BTreeMap::new();
    for (record, damage_type) in &rolls {
        let entry = grouped
            .entry(damage_type.clone())
            .or_insert_with(|| (0, Vec::new()));
        entry.0 += record.total;
        if logging {
            entry.1.push(record.text.clone());
        }
    }
    let mut total = 0;
    let mut parts = Vec::new();
    let mut dealt_types = Vec::new();
    for (damage_type, (raw, formulas)) in grouped {
        let amount = mitigate(state, target, source, raw, &damage_type, source_tags)?;
        total += amount;
        if amount > 0 {
            dealt_types.push(damage_type.clone());
        }
        if logging {
            parts.push(format!("{amount} {damage_type} ({})", formulas.join(", ")));
        }
    }
    if total <= 0 {
        if log.enabled() {
            log.log(format_args!(
                "{name} takes no damage ({})",
                parts.join("; ")
            ));
        }
        return Ok(0);
    }

    let temp = state.combatants[target].temp_hp;
    let absorbed = temp.min(total);
    if absorbed > 0 {
        state.combatants[target].temp_hp -= absorbed;
    }
    let hp_damage = total - absorbed;
    let before = state.combatants[target].hp;
    let was_at_zero = before <= 0;
    let floor = match min_hp {
        Some(floor) => floor.max(0).min(before.max(0)),
        None => 0,
    };
    state.combatants[target].hp = (before - hp_damage).max(floor);
    if log.enabled() {
        log.log(format_args!(
            "{name} takes {total} damage ({}){}",
            parts.join("; "),
            if absorbed > 0 {
                format!("; {absorbed} absorbed by temporary HP")
            } else {
                String::new()
            }
        ));
    }
    if !was_at_zero && state.combatants[target].hp <= 0 {
        if let Some((cond_id, label)) = consume_prevent_drop_to_zero(state, target) {
            state.combatants[target].hp = 1;
            if log.enabled() {
                log.log(format_args!(
                    "{name} drops to 1 HP instead of 0 HP ({label}); {name} is no longer {cond_id}"
                ));
            }
        }
    }
    if state.combatants[target].hp <= 0 {
        clear_ready_if_any(state, target, "0 HP", log);
        break_concentration(state, target, log);
    }

    // Massive damage.
    let overflow = hp_damage.saturating_sub(before.max(0));
    let max_hp = effective_max_hp(state, target);
    if state.combatants[target].hp == 0 && !was_at_zero && state.nonlethal_active {
        // 2024 PHB "Knocking Out a Creature": Unconscious and stable instead.
        knock_out(state, target, source, log);
        concentration_damage_check(state, target, total, rng, log)?;
        run_damage_taken_triggers(state, target, source, total, &dealt_types, rng, log);
        fire_ends_on(state, target, EndsOn::DamageTaken, log);
        return Ok(total);
    }
    if state.combatants[target].hp == 0 && overflow >= max_hp {
        if log.enabled() {
            log.log(format_args!("{name} dies from massive damage"));
        }
        state.combatants[target].dead = true;
        if state.combatants[target].makes_death_saves() {
            state.combatants[target].death_saves.dead = true;
        }
        on_death_with_rng(state, target, rng, log);
    }

    if state.combatants[target].hp == 0 && !state.combatants[target].is_dead() {
        if state.combatants[target].makes_death_saves() {
            if was_at_zero {
                // Damage taken while already at 0 HP is a death-save failure;
                // it never re-applies the dying state or repeats the drop log.
                if hp_damage > 0 {
                    let failures = if critical { 2 } else { 1 };
                    add_death_save_failures(state, target, failures, log);
                }
            } else {
                apply_dying(state, target, log);
            }
        } else {
            state.combatants[target].dead = true;
            on_death_with_rng(state, target, rng, log);
            if let Some(condition_id) = state.content.rules.dead_monster_condition.clone() {
                let mut rng = seeded_rng(0);
                let _ = apply_condition_internal(
                    state,
                    target,
                    &condition_id,
                    Some(source),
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
                );
            }
            if log.enabled() {
                log.log(format_args!("{name} is dead"));
            }
        }
    }

    // DMG Optional Rule: Massive Damage System Shock (only when creature remains > 0 HP).
    check_massive_damage(state, target, source, hp_damage, max_hp, rng, log);

    // DMG Optional Rule: Hybrid Morale triggers (first_bloodied, leader_down, half_side_down).
    check_morale_triggers(state, target, before, max_hp, rng, log);

    // Damage-taken triggers and concentration.
    concentration_damage_check(state, target, total, rng, log)?;
    run_damage_taken_triggers(state, target, source, total, &dealt_types, rng, log);
    fire_ends_on(state, target, EndsOn::DamageTaken, log);

    // If this combatant dropped to 0 HP, end any damage-sharing bonds they sourced.
    if state.combatants[target].hp <= 0 {
        end_sourced_damage_bonds(state, target, "caster dropped to 0 HP", log);
    }

    // Shared-damage bonds (e.g. Warding Bond): deal equal untyped damage to the
    // condition's source combatant without re-entering bond sharing.
    if total > 0 {
        apply_shared_bond_damage(state, target, total, rng, log)?;
    }
    Ok(total)
}

fn end_sourced_damage_bonds(
    state: &mut EncounterState,
    caster: usize,
    reason: &str,
    log: &mut dyn LogSink,
) {
    let caster_name = state.combatants[caster].name.clone();
    let mut to_end: Vec<(usize, String)> = Vec::new();
    for (idx, c) in state.combatants.iter().enumerate() {
        for active in &c.conditions {
            let shares = state
                .content
                .conditions
                .get(&active.condition)
                .is_some_and(|def| def.share_damage_with_source);
            if shares
                && active
                    .source
                    .as_deref()
                    .is_some_and(|src| src.eq_ignore_ascii_case(&caster_name))
            {
                to_end.push((idx, active.condition.clone()));
            }
        }
    }
    for (holder, cond_id) in to_end {
        remove_condition_from(state, holder, &cond_id, reason, log);
    }
}

fn apply_shared_bond_damage(
    state: &mut EncounterState,
    target: usize,
    shared_amount: i32,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let bonds: Vec<(String, String, Option<i32>)> = state.combatants[target]
        .conditions
        .iter()
        .filter_map(|active| {
            let def = state.content.conditions.get(&active.condition)?;
            if !def.share_damage_with_source {
                return None;
            }
            let src = active.source.clone()?;
            Some((active.condition.clone(), src, def.max_source_distance_ft))
        })
        .collect();
    for (cond_id, source_name, max_dist) in bonds {
        let Some(src_idx) = state
            .combatants
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(&source_name))
        else {
            continue;
        };
        if src_idx == target || state.combatants[src_idx].hp <= 0 {
            continue;
        }
        if let Some(max_ft) = max_dist {
            if let Some(space) = state.space() {
                let dist = space
                    .distance(
                        &state.combatants[target].position(),
                        &state.combatants[src_idx].position(),
                    )
                    .unwrap_or(i32::MAX);
                if dist > max_ft {
                    remove_condition_from(
                        state,
                        target,
                        &cond_id,
                        &format!("separated by {dist} ft (max {max_ft} ft)"),
                        log,
                    );
                    continue;
                }
            }
        }
        let target_name = state.combatants[target].name.clone();
        let src_name = state.combatants[src_idx].name.clone();
        let mut remaining = shared_amount;
        if state.combatants[src_idx].temp_hp > 0 {
            let absorbed = state.combatants[src_idx].temp_hp.min(remaining);
            state.combatants[src_idx].temp_hp -= absorbed;
            remaining -= absorbed;
        }
        let before = state.combatants[src_idx].hp;
        let max_hp = effective_max_hp(state, src_idx);
        state.combatants[src_idx].hp = (before - remaining).max(0);
        let after = state.combatants[src_idx].hp;
        log.log(format_args!(
            "{src_name} takes {shared_amount} shared damage via {cond_id} from {target_name} (HP {before} -> {after}/{max_hp})"
        ));
        if after == 0 {
            if state.combatants[src_idx].makes_death_saves() {
                let dying = state
                    .content
                    .rules
                    .dying_conditions
                    .clone()
                    .unwrap_or_default();
                for cond in dying {
                    let _ = apply_condition_internal(
                        state,
                        src_idx,
                        &cond,
                        Some(target),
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
            } else {
                state.combatants[src_idx].dead = true;
            }
            break_concentration(state, src_idx, log);
            end_sourced_damage_bonds(state, src_idx, "caster dropped to 0 HP", log);
        } else {
            concentration_damage_check(state, src_idx, shared_amount, rng, log)?;
        }
    }
    Ok(())
}

pub(super) fn mitigate(
    state: &EncounterState,
    target: usize,
    source: usize,
    amount: i32,
    damage_type: &str,
    source_tags: &[String],
) -> Result<i32> {
    let multiplier = damage_multiplier(state, target, Some(source), damage_type, source_tags);
    Ok(((amount as f64) * multiplier).floor() as i32)
}

pub(super) fn knock_out(
    state: &mut EncounterState,
    target: usize,
    source: usize,
    log: &mut dyn LogSink,
) {
    let name = state.combatants[target].name.clone();
    state.combatants[target].knocked_out = true;
    state.combatants[target].death_saves.stable = true;
    let conditions = state
        .content
        .rules
        .dying_conditions
        .clone()
        .unwrap_or_default();
    for condition in conditions {
        let mut rng = seeded_rng(0);
        let _ = apply_condition_internal(
            state,
            target,
            &condition,
            Some(source),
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
        );
    }
    if log.enabled() {
        log.log(format_args!(
            "{name} is knocked out (non-lethal): out of the fight (dying conditions applied, stable); wakes at 1 HP after a Short Rest, on any healing, or DC 10 Medicine first aid"
        ));
    }
}

pub(super) fn apply_dying(state: &mut EncounterState, target: usize, log: &mut dyn LogSink) {
    let name = state.combatants[target].name.clone();
    state.combatants[target].death_saves.stable = false;
    log.log(format_args!(
        "{name} drops to 0 HP ({}/{} death saves)",
        state.combatants[target].death_saves.successes,
        state.combatants[target].death_saves.failures
    ));
    let conditions = state
        .content
        .rules
        .dying_conditions
        .clone()
        .unwrap_or_default();
    for condition in conditions {
        let mut rng = seeded_rng(0);
        let _ = apply_condition_internal(
            state,
            target,
            &condition,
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
        );
    }
}

/// Damage taken while a PC is already at 0 HP adds death-save failures.
pub(super) fn add_death_save_failures(
    state: &mut EncounterState,
    target: usize,
    failures: u8,
    log: &mut dyn LogSink,
) {
    let name = state.combatants[target].name.clone();
    state.combatants[target].death_saves.stable = false;
    state.combatants[target].death_saves.failures = state.combatants[target]
        .death_saves
        .failures
        .saturating_add(failures);
    let total = state.combatants[target].death_saves.failures;
    log.log(format_args!(
        "{name} fails {failures} death saving throw{} from damage ({total}/3)",
        if failures == 1 { "" } else { "s" }
    ));
    if total >= 3 {
        state.combatants[target].death_saves.dead = true;
        state.combatants[target].dead = true;
        on_death(state, target, log);
        log.log(format_args!("{name} dies"));
    }
}

pub(super) fn run_damage_taken_triggers(
    state: &mut EncounterState,
    target: usize,
    source: usize,
    damage: i32,
    damage_types: &[String],
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    let abilities = trigger_abilities(state, target, TriggerWhen::OnDamageTaken);
    if abilities.is_empty() {
        return;
    }
    let damage_type = if damage_types.is_empty() {
        None
    } else {
        Some(damage_types.join(","))
    };
    for resolved in abilities {
        for (index, trigger) in resolved.ability.triggers.iter().enumerate() {
            if trigger.on != TriggerWhen::OnDamageTaken {
                continue;
            }
            let key = format!("trigger:{}:{}:{}", target, resolved.ability.id, index);
            if !trigger_available(state, target, trigger, &key) {
                continue;
            }
            if !trigger_affordable(state, target, trigger) {
                continue;
            }
            let context = PredicateContext {
                self_idx: target,
                actor: target,
                target: Some(target),
                attacker: Some(source),
                linked: None,
                source: None,
                attack: AttackFacts::default(),
                has_advantage: false,
                has_disadvantage: false,
                damage_dealt: damage,
                slot_level: resolved.ability.slot_level,
                current_attack_total: None,
                current_ac: None,
                ability: None,
                skill: None,
                damage_type: damage_type.clone(),
                source_tags: resolved.ability.tags.clone(),
                source_has_any_component: false,
            };
            if let Some(predicate) = &trigger.when {
                if !eval_predicate(state, predicate, &context) {
                    continue;
                }
            }
            if let Some(cost) = trigger
                .cost
                .clone()
                .or_else(|| resolved.ability.cost.clone())
            {
                if !spend_cost(state, target, &cost, log).unwrap_or(false) {
                    continue;
                }
            }
            mark_trigger_used(state, target, trigger, &key);
            let effect_context = EffectContext {
                actor: target,
                target: Some(source),
                source: Some(EffectSource::from_ability(
                    &resolved.ability,
                    &resolved.params,
                )),
                attack: None,
                option: None,
                crit: false,
                damage_dealt: damage,
                damage_scale: 1.0,
                has_advantage: false,
                has_disadvantage: false,
                dc_override: None,
            };
            let _ = apply_effects(state, &effect_context, &trigger.effects, rng, log);
        }
    }
}

/// CLI `damage`.
pub fn damage(
    state: &mut EncounterState,
    target_name: &str,
    expression: &str,
    damage_type: Option<&str>,
    crit: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let target = state
        .find_index(target_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_targetable(state, target)?;
    let parsed = expression
        .parse::<DiceExpr>()
        .with_context(|| format!("invalid damage expression `{expression}`"))?;
    let record = if crit {
        parsed.roll_doubled(rng)
    } else {
        parsed.roll(rng)
    };
    let damage_type = damage_type.unwrap_or("untyped");
    // A manual damage command has no attacker; use the target as the source
    // index for context-only lookups.
    apply_damage_rolls(
        state,
        target,
        target,
        vec![(record, damage_type.to_string())],
        &[],
        crit,
        rng,
        log,
    )?;
    log_outcome(state, log);
    Ok(())
}

/// CLI `heal`.
pub fn heal(
    state: &mut EncounterState,
    target_name: &str,
    expression: &str,
    from: Option<&str>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let target = state
        .find_index(target_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    let from_index = match from {
        Some(name) => Some(
            state
                .find_index(name)
                .map_err(|error| anyhow!(error.to_string()))?,
        ),
        None => None,
    };
    // Direct healing is a DM correction, but when a source creature is named
    // the spatial target rules still apply: no healing through total cover.
    if let Some(source) = from_index {
        if source != target && spatial_query_enabled(state) {
            ensure_cover_allows(state, source, target)?;
        }
    }
    let parsed = expression
        .parse::<DiceExpr>()
        .with_context(|| format!("invalid healing expression `{expression}`"))?;
    let received_context = PredicateContext {
        self_idx: target,
        actor: target,
        target: Some(target),
        attacker: None,
        linked: None,
        source: None,
        attack: AttackFacts::default(),
        has_advantage: false,
        has_disadvantage: false,
        damage_dealt: 0,
        slot_level: None,
        current_attack_total: None,
        current_ac: None,
        ability: None,
        skill: None,
        damage_type: None,
        source_tags: Vec::new(),
        source_has_any_component: false,
    };
    let received_modifiers = collect_modifiers(
        state,
        target,
        ModifierApplies::HealingReceived,
        &received_context,
        None,
    );
    if let Some(blocked) = received_modifiers
        .iter()
        .find(|collected| collected.modifier.effect == ModifierEffect::Immunity)
    {
        let name = state.combatants[target].name.clone();
        log.log(format_args!("{name} cannot regain HP ({})", blocked.label));
        return Ok(());
    }
    let maximized_by = received_modifiers
        .iter()
        .find(|collected| collected.modifier.effect == ModifierEffect::Maximize)
        .map(|collected| collected.label.clone());
    let record = if maximized_by.is_some() {
        parsed.roll_max()
    } else {
        parsed.roll(rng)
    };
    let mut amount = record.total;
    let mut terms = Vec::new();
    if let Some(label) = &maximized_by {
        terms.push(format!("maximized[{label}]"));
    }
    if let Some(source) = from_index {
        let context = PredicateContext {
            self_idx: source,
            actor: source,
            target: Some(target),
            attacker: None,
            linked: None,
            source: None,
            attack: AttackFacts::default(),
            has_advantage: false,
            has_disadvantage: false,
            damage_dealt: 0,
            slot_level: None,
            current_attack_total: None,
            current_ac: None,
            ability: None,
            skill: None,
            damage_type: None,
            source_tags: Vec::new(),
            source_has_any_component: false,
        };
        for collected in
            collect_modifiers(state, source, ModifierApplies::HealingDone, &context, None)
        {
            if matches!(
                collected.modifier.effect,
                ModifierEffect::Bonus | ModifierEffect::Penalty
            ) {
                if let Some(value) = &collected.modifier.value {
                    let context = score_context(&state.combatants[source]).with_slot_level(1);
                    let (_, expression) = evaluate_value(&context, value)?;
                    let mut delta = if maximized_by.is_some()
                        && collected.modifier.effect == ModifierEffect::Bonus
                    {
                        expression.roll_max().total
                    } else {
                        expression.roll(rng).total
                    };
                    if collected.modifier.effect == ModifierEffect::Penalty {
                        delta = -delta;
                    }
                    amount += delta;
                    terms.push(format!("{delta:+}[{}]", collected.label));
                }
            }
        }
    }
    let received_value_context = score_context(&state.combatants[from_index.unwrap_or(target)]);
    for collected in &received_modifiers {
        if matches!(
            collected.modifier.effect,
            ModifierEffect::Bonus | ModifierEffect::Penalty
        ) {
            if let Some(value) = &collected.modifier.value {
                let (_, expression) = evaluate_value(&received_value_context, value)?;
                let mut delta = if maximized_by.is_some()
                    && collected.modifier.effect == ModifierEffect::Bonus
                {
                    expression.roll_max().total
                } else {
                    expression.roll(rng).total
                };
                if collected.modifier.effect == ModifierEffect::Penalty {
                    delta = -delta;
                }
                amount += delta;
                terms.push(format!("{delta:+}[{}]", collected.label));
            }
        }
    }
    amount = amount.max(0);
    let name = state.combatants[target].name.clone();
    let before = state.combatants[target].hp;
    let max_hp = effective_max_hp(state, target);
    state.combatants[target].hp = (before + amount).min(max_hp);
    let healed = state.combatants[target].hp - before;
    log.log(format_args!(
        "{name} regains {healed} HP ({} {})",
        record.text,
        terms.join(" ")
    ));
    if before == 0 && state.combatants[target].hp > 0 && !state.combatants[target].is_dead() {
        revive_from_zero(state, target, log);
    }
    Ok(())
}
