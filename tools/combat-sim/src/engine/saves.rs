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
    let index = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    let ability = ability_from_text(ability).ok_or_else(|| {
        anyhow!("unknown ability `{ability}`; use str, dex, con, int, wis or cha")
    })?;
    let (modifier_mode, bonuses, advantages, disadvantages, auto_fail) = save_modifiers(
        state,
        index,
        ability,
        &score_context(&state.combatants[index]),
        rng,
    )?;
    let mode = combine_modes(mode, modifier_mode);
    if auto_fail {
        log.log(format_args!(
            "{} automatically fails the {} save (DC {dc})",
            state.combatants[index].name,
            ability.as_str().to_uppercase()
        ));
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
    log.log(format_args!(
        "{} {} save: {} vs DC {dc} {}",
        state.combatants[index].name,
        ability.as_str().to_uppercase(),
        result.text(),
        if result.total >= dc { "PASS" } else { "FAIL" }
    ));
    Ok(())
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
    let (modifier_mode, advantages, disadvantages) =
        check_modifiers(state, index, ability, skill_or_ability);
    let mode = combine_modes(mode, modifier_mode);
    let result = roll_d20(
        state,
        index,
        base + bonus,
        mode,
        Vec::new(),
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
