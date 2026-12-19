use super::*;

// ---------------------------------------------------------------------------
// Saves, checks and rolls
// ---------------------------------------------------------------------------

/// CLI `save`.
pub fn save(
    state: &mut EncounterState,
    who: &str,
    ability: &str,
    dc: i32,
    mode: RollMode,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    save_with_options(
        state,
        who,
        ability,
        dc,
        &SaveOptions {
            mode,
            ..SaveOptions::default()
        },
        rng,
        log,
    )
}

/// Validates that `owner` has at least one stored bonus die before spending.
pub(super) fn ensure_bonus_die_available(state: &EncounterState, owner: usize) -> Result<()> {
    if state.combatants[owner].bonus_dice.is_empty() {
        bail!(
            "`{}` has no bonus die (e.g. Bardic Inspiration) available",
            state.combatants[owner].name
        );
    }
    Ok(())
}

/// Pops and rolls the first stored bonus die on `owner`.
pub(super) fn consume_bonus_die(
    state: &mut EncounterState,
    owner: usize,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<BonusTerm> {
    if state.combatants[owner].bonus_dice.is_empty() {
        bail!(
            "`{}` has no bonus die available",
            state.combatants[owner].name
        );
    }
    let entry = state.combatants[owner].bonus_dice.remove(0);
    let expr: DiceExpr = entry
        .die
        .parse()
        .with_context(|| format!("invalid bonus die `{}`", entry.die))?;
    let record = expr.roll(rng);
    let name = state.combatants[owner].name.clone();
    log.log(format_args!(
        "{name} spends bonus die {} ({})",
        entry.id, record.text
    ));
    Ok(BonusTerm {
        label: entry.id,
        record,
    })
}

pub(super) fn inspiration_rules(state: &EncounterState) -> (String, InspirationMode) {
    match &state.content.rules.inspiration {
        Some(rules) => (
            rules.effective_resource().to_string(),
            rules.effective_mode(),
        ),
        None => ("inspiration".to_string(), InspirationMode::PreRollAdvantage),
    }
}

/// Validates that `owner` has Inspiration available before spending.
pub(super) fn ensure_inspiration_available(state: &EncounterState, owner: usize) -> Result<()> {
    let (resource_id, _) = inspiration_rules(state);
    let available = state.combatants[owner]
        .resources
        .get(&resource_id)
        .is_some_and(|pool| pool.current >= 1);
    if !available {
        bail!(
            "`{}` has no `{resource_id}` available",
            state.combatants[owner].name
        );
    }
    Ok(())
}

/// Spends 1 point of Inspiration and returns its edition mode.
pub(super) fn consume_inspiration(
    state: &mut EncounterState,
    owner: usize,
    log: &mut dyn LogSink,
) -> Result<InspirationMode> {
    let (resource_id, mode) = inspiration_rules(state);
    let Some(pool) = state.combatants[owner].resources.get_mut(&resource_id) else {
        bail!(
            "`{}` has no `{resource_id}` available",
            state.combatants[owner].name
        );
    };
    if pool.current < 1 {
        bail!(
            "`{}` has no `{resource_id}` available",
            state.combatants[owner].name
        );
    }
    pool.current -= 1;
    let rem = pool.current;
    let name = state.combatants[owner].name.clone();
    log.log(format_args!(
        "{name} spends {resource_id} ({rem} remaining)"
    ));
    Ok(mode)
}

/// Applies a 2024 Heroic Inspiration post-roll d20 reroll (must use new roll).
pub(super) fn apply_heroic_reroll(
    result: &mut D20Result,
    owner_name: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    let old_kept = result.kept;
    let new_die = rng.roll_die(20) as i32;
    let bonus_total: i32 = result.bonus_terms.iter().map(|t| t.record.total).sum();
    result.dice = vec![new_die];
    result.kept = new_die;
    result.mode = RollMode::Normal;
    result.nat1 = new_die == 1;
    result.nat20 = new_die == 20;
    result.total = new_die + result.base + bonus_total;
    log.log(format_args!(
        "{owner_name} uses Heroic Inspiration to reroll d20 ({old_kept} -> {new_die}, new total {})",
        result.total
    ));
}

/// CLI `save` with Legendary Resistance, voluntary-failure, bonus die, and Inspiration options.
pub fn save_with_options(
    state: &mut EncounterState,
    who: &str,
    ability: &str,
    dc: i32,
    options: &SaveOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if options.no_legendary_resist && options.use_legendary_resist {
        bail!("--no-legendary-resist and --use-legendary-resist cannot be used together");
    }
    let index = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    let ability = ability_from_text(ability).ok_or_else(|| {
        anyhow!("unknown ability `{ability}`; use str, dex, con, int, wis or cha")
    })?;
    if options.use_bi {
        ensure_bonus_die_available(state, index)?;
    }
    if options.use_inspiration {
        ensure_inspiration_available(state, index)?;
    }
    if options.voluntary_fail {
        log.log(format_args!(
            "{} voluntarily fails the {} save (DC {dc})",
            state.combatants[index].name,
            ability.as_str().to_uppercase()
        ));
        return Ok(());
    }
    let (modifier_mode, mut bonuses, mut advantages, disadvantages, auto_fail) = save_modifiers(
        state,
        index,
        ability,
        &score_context(&state.combatants[index]),
        rng,
    )?;
    let mut mode = combine_modes(options.mode, modifier_mode);
    let mut heroic_reroll = false;
    if options.use_inspiration {
        match consume_inspiration(state, index, log)? {
            InspirationMode::PreRollAdvantage => {
                advantages.push("inspiration".to_string());
                mode = combine_modes(mode, RollMode::Advantage);
            }
            InspirationMode::PostRollReroll => {
                heroic_reroll = true;
            }
        }
    }
    if options.use_bi {
        bonuses.push(consume_bonus_die(state, index, rng, log)?);
    }
    if auto_fail {
        log.log(format_args!(
            "{} automatically fails the {} save (DC {dc})",
            state.combatants[index].name,
            ability.as_str().to_uppercase()
        ));
        try_legendary_resistance(
            state,
            index,
            ability,
            dc,
            options.no_legendary_resist,
            options.use_legendary_resist,
            false,
            log,
        );
        return Ok(());
    }
    let base = state.combatants[index].save_bonus(ability);
    let mut result = roll_d20(
        state,
        index,
        base,
        mode,
        bonuses,
        advantages,
        disadvantages,
        rng,
    );
    if heroic_reroll {
        let name = state.combatants[index].name.clone();
        apply_heroic_reroll(&mut result, &name, rng, log);
    }
    let passed = result.total >= dc;
    log.log(format_args!(
        "{} {} save: {} vs DC {dc} {}",
        state.combatants[index].name,
        ability.as_str().to_uppercase(),
        result.text(),
        if passed { "PASS" } else { "FAIL" }
    ));
    if !passed {
        try_legendary_resistance(
            state,
            index,
            ability,
            dc,
            options.no_legendary_resist,
            options.use_legendary_resist,
            false,
            log,
        );
    }
    Ok(())
}

fn is_combatant_dead(state: &EncounterState, target: usize) -> bool {
    let combatant = &state.combatants[target];
    combatant.is_dead()
        || (combatant.hp <= 0 && !combatant.knocked_out && !combatant.makes_death_saves())
        || combatant.has_condition(&state.content, "dead")
        || state
            .content
            .rules
            .dead_monster_condition
            .as_deref()
            .is_some_and(|id| combatant.has_condition(&state.content, id))
}

/// Attempts to convert a failed saving throw into a success by spending one
/// Legendary Resistance use. Never triggers for dead targets or voluntary fails.
pub(super) fn try_legendary_resistance(
    state: &mut EncounterState,
    target: usize,
    ability: AbilityName,
    dc: i32,
    no_legendary_resist: bool,
    use_legendary_resist: bool,
    voluntary_fail: bool,
    log: &mut dyn LogSink,
) -> bool {
    if voluntary_fail || is_combatant_dead(state, target) {
        return false;
    }
    let policy = state.combatants[target].legendary_resistance_policy();
    let should_trigger = use_legendary_resist
        || (policy == LegendaryResistancePolicy::AutoOnFail && !no_legendary_resist);
    if !should_trigger {
        return false;
    }
    let Some(resource) = state.combatants[target]
        .resources
        .get_mut(LEGENDARY_RESISTANCE_RESOURCE)
    else {
        return false;
    };
    if resource.current <= 0 {
        return false;
    }
    resource.current -= 1;
    let rem = resource.current;
    let max = resource.max;
    let name = state.combatants[target].name.clone();
    log.log(format_args!(
        "{name} uses Legendary Resistance to succeed on the {} save (DC {dc}; {rem}/{max} remaining)",
        ability.as_str().to_uppercase()
    ));
    true
}

pub(super) fn combine_modes(a: RollMode, b: RollMode) -> RollMode {
    match (a, b) {
        (RollMode::Normal, other) | (other, RollMode::Normal) => other,
        (RollMode::Advantage, RollMode::Advantage) => RollMode::Advantage,
        (RollMode::Disadvantage, RollMode::Disadvantage) => RollMode::Disadvantage,
        _ => RollMode::Normal,
    }
}

/// CLI `check`.
pub fn check(
    state: &mut EncounterState,
    who: &str,
    skill_or_ability: &str,
    dc: i32,
    mode: RollMode,
    bonus: i32,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    check_with_options(
        state,
        who,
        skill_or_ability,
        dc,
        mode,
        bonus,
        false,
        false,
        rng,
        log,
    )
}

/// CLI `check` with optional bonus die and Inspiration spending.
#[allow(clippy::too_many_arguments)]
pub fn check_with_options(
    state: &mut EncounterState,
    who: &str,
    skill_or_ability: &str,
    dc: i32,
    mode: RollMode,
    bonus: i32,
    use_bi: bool,
    use_inspiration: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let index = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    if use_bi {
        ensure_bonus_die_available(state, index)?;
    }
    if use_inspiration {
        ensure_inspiration_available(state, index)?;
    }
    let ability = ability_from_text(skill_or_ability);
    let base = if ability.is_some()
        && state.combatants[index]
            .creature
            .skills
            .as_ref()
            .is_none_or(|skills| {
                !skills
                    .keys()
                    .any(|skill| skill.eq_ignore_ascii_case(skill_or_ability))
            }) {
        ability
            .map(|ability| state.combatants[index].creature.ability_modifier(ability))
            .unwrap_or(0)
    } else {
        state.combatants[index].skill_bonus(skill_or_ability)
    };
    let effective_ability = ability.or_else(|| crate::state::skill_ability(skill_or_ability));
    let (modifier_mode, mut bonuses, mut advantages, disadvantages) =
        check_modifiers(state, index, effective_ability, skill_or_ability, rng);
    let mut mode = combine_modes(mode, modifier_mode);
    let mut heroic_reroll = false;
    if use_inspiration {
        match consume_inspiration(state, index, log)? {
            InspirationMode::PreRollAdvantage => {
                advantages.push("inspiration".to_string());
                mode = combine_modes(mode, RollMode::Advantage);
            }
            InspirationMode::PostRollReroll => {
                heroic_reroll = true;
            }
        }
    }
    if use_bi {
        bonuses.push(consume_bonus_die(state, index, rng, log)?);
    }
    let mut result = roll_d20(
        state,
        index,
        base + bonus,
        mode,
        bonuses,
        advantages,
        disadvantages,
        rng,
    );
    if heroic_reroll {
        let name = state.combatants[index].name.clone();
        apply_heroic_reroll(&mut result, &name, rng, log);
    }
    log.log(format_args!(
        "{} {} check: {} vs DC {dc} {}",
        state.combatants[index].name,
        skill_or_ability,
        result.text(),
        if result.total >= dc { "PASS" } else { "FAIL" }
    ));
    Ok(())
}

/// CLI `roll`.
pub fn roll_expression(
    expression: &str,
    mode: RollMode,
    dc: Option<i32>,
    crit: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<crate::roll::RollOutcome> {
    let outcome = crate::roll::roll_command(expression, mode, dc, crit, rng)
        .with_context(|| format!("invalid dice expression `{expression}`"))?;
    log.emit(&outcome.text);
    Ok(outcome)
}
