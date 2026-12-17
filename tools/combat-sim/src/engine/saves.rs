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

/// CLI `save` with Legendary Resistance and voluntary-failure options.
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
    if options.voluntary_fail {
        log.log(format_args!(
            "{} voluntarily fails the {} save (DC {dc})",
            state.combatants[index].name,
            ability.as_str().to_uppercase()
        ));
        return Ok(());
    }
    let (modifier_mode, bonuses, advantages, disadvantages, auto_fail) = save_modifiers(
        state,
        index,
        ability,
        &score_context(&state.combatants[index]),
        rng,
    )?;
    let mode = combine_modes(options.mode, modifier_mode);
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
    let result = roll_d20(
        state,
        index,
        base,
        mode,
        bonuses,
        advantages,
        disadvantages,
        rng,
    );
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
    let index = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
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
    let (modifier_mode, bonuses, advantages, disadvantages) =
        check_modifiers(state, index, effective_ability, skill_or_ability, rng);
    let mode = combine_modes(mode, modifier_mode);
    let result = roll_d20(
        state,
        index,
        base + bonus,
        mode,
        bonuses,
        advantages,
        disadvantages,
        rng,
    );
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
