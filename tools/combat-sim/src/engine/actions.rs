use super::*;

// ---------------------------------------------------------------------------
// Core combat actions: grapple, shove, unarmed strike, two-weapon fighting
// ---------------------------------------------------------------------------

pub(super) fn unarmed_rule(state: &EncounterState) -> Result<&UnarmedStrikeRule> {
    state
        .content
        .rules
        .combat_actions
        .as_ref()
        .and_then(|actions| actions.unarmed_strike.as_ref())
        .ok_or_else(|| {
            anyhow!(
                "this ruleset has no `combat_actions.unarmed_strike` data; load the edition rules and run `content check`"
            )
        })
}

pub(super) fn grapple_rule(state: &EncounterState) -> Result<&GrappleRule> {
    state
        .content
        .rules
        .combat_actions
        .as_ref()
        .and_then(|actions| actions.grapple.as_ref())
        .ok_or_else(|| {
            anyhow!(
                "this ruleset has no `combat_actions.grapple` data; load the edition rules and run `content check`"
            )
        })
}

pub(super) fn shove_rule(state: &EncounterState) -> Result<&ShoveRule> {
    state
        .content
        .rules
        .combat_actions
        .as_ref()
        .and_then(|actions| actions.shove.as_ref())
        .ok_or_else(|| {
            anyhow!(
                "this ruleset has no `combat_actions.shove` data; load the edition rules and run `content check`"
            )
        })
}

pub(super) fn two_weapon_rule(state: &EncounterState) -> Result<&TwoWeaponRule> {
    state
        .content
        .rules
        .combat_actions
        .as_ref()
        .and_then(|actions| actions.two_weapon_fighting.as_ref())
        .ok_or_else(|| {
            anyhow!(
                "this ruleset has no `combat_actions.two_weapon_fighting` data; load the edition rules and run `content check`"
            )
        })
}

pub(super) fn extra_attack_count(state: &EncounterState, index: usize) -> u32 {
    let combatant = &state.combatants[index];
    let mut extra = combatant.creature.extra_attacks.unwrap_or(0);
    for entry in combatant.creature.features.iter().flatten() {
        let ability = match entry {
            AbilityEntry::Inline(ability) => ability.as_ref(),
            AbilityEntry::Ref(reference) => {
                let Some(ability) = state.content.abilities.get(&reference.reference) else {
                    continue;
                };
                ability
            }
        };
        if ability.activation == Activation::Passive {
            if let Some(value) = ability.extra_attacks {
                extra = extra.max(value);
            }
        }
    }
    extra
}

pub(super) fn is_light_melee(profile: &AttackProfile) -> bool {
    matches!(profile.kind, AttackKind::Melee | AttackKind::MeleeOrRanged)
        && profile.properties.contains(&AttackProperty::Light)
}

pub(super) fn skill_label(skill: &str) -> String {
    let mut chars = skill.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

pub(super) fn ensure_action_size(
    state: &EncounterState,
    attacker: usize,
    target: usize,
    max_size_difference: Option<i32>,
) -> Result<()> {
    let maximum = u8::try_from(max_size_difference.unwrap_or(1).max(0)).unwrap_or(u8::MAX);
    let allowed = size_rank(state.combatants[attacker].creature.size()).saturating_add(maximum);
    let actual = size_rank(state.combatants[target].creature.size());
    if actual > allowed {
        bail!(
            "`{}` is too large to affect: target size {:?}, attacker size {:?} (at most {} size larger)",
            state.combatants[target].name,
            state.combatants[target].creature.size(),
            state.combatants[attacker].creature.size(),
            maximum
        );
    }
    Ok(())
}

pub(super) fn ensure_melee_reachable(
    state: &EncounterState,
    attacker: usize,
    target: usize,
    reach: i32,
) -> Result<()> {
    let space = state
        .space()
        .ok_or_else(|| anyhow!("this state has no scene"))?;
    let from = state.combatants[attacker].position_ref();
    let to = state.combatants[target].position_ref();
    let (from, to) = (from.as_ref(), to.as_ref());
    let spatial = spatial_query_enabled(state);
    let in_reach = if spatial {
        spatial_can_reach(state, attacker, target, reach)
            .unwrap_or_else(|| space.can_reach(from, to, reach))
    } else {
        space.can_reach(from, to, reach)
    };
    if !in_reach {
        let distance = if spatial {
            spatial_body_distance(state, attacker, target)
        } else {
            space.distance(from, to)
        }
        .unwrap_or(0);
        bail!(
            "`{}` is out of reach ({distance} ft; reach {reach})",
            state.combatants[target].name
        );
    }
    if spatial {
        ensure_spatial_line_of_sight(state, attacker, target)?;
    }
    Ok(())
}

pub(super) fn choose_contest_defense(
    state: &EncounterState,
    target: usize,
    skills: &[String],
    requested: Option<&str>,
    log: &mut dyn LogSink,
) -> Result<String> {
    if skills.is_empty() {
        bail!("grapple/shove contest has no defender skill");
    }
    let chosen = if let Some(requested) = requested {
        let requested = requested.trim();
        skills
            .iter()
            .find(|skill| skill.eq_ignore_ascii_case(requested))
            .cloned()
            .ok_or_else(|| {
                anyhow!(
                    "`{requested}` is not a legal defense; choose one of {}",
                    skills.join(", ")
                )
            })?
    } else {
        let mut best = skills[0].clone();
        let mut best_bonus = state.combatants[target].skill_bonus(&best);
        for skill in &skills[1..] {
            let bonus = state.combatants[target].skill_bonus(skill);
            if bonus > best_bonus {
                best = skill.clone();
                best_bonus = bonus;
            }
        }
        log.log(format_args!(
            "{} chooses {} ({best_bonus:+}) to defend",
            state.combatants[target].name,
            skill_label(&best)
        ));
        best
    };
    Ok(chosen)
}

pub(super) fn choose_save_ability(
    state: &EncounterState,
    target: usize,
    abilities: &[AbilityName],
    requested: Option<&str>,
    log: &mut dyn LogSink,
) -> Result<AbilityName> {
    if abilities.is_empty() {
        bail!("grapple/shove save has no legal ability");
    }
    let chosen = if let Some(requested) = requested {
        let requested = ability_from_text(requested).ok_or_else(|| {
            anyhow!(
                "`{requested}` is not a legal save ability; choose one of {}",
                abilities
                    .iter()
                    .map(|ability| ability.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })?;
        if !abilities.contains(&requested) {
            bail!(
                "`{}` is not a legal save ability; choose one of {}",
                requested.as_str(),
                abilities
                    .iter()
                    .map(|ability| ability.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        requested
    } else {
        let mut best = abilities[0];
        let mut best_bonus = state.combatants[target].save_bonus(best);
        for ability in &abilities[1..] {
            let bonus = state.combatants[target].save_bonus(*ability);
            if bonus > best_bonus {
                best = *ability;
                best_bonus = bonus;
            }
        }
        log.log(format_args!(
            "{} chooses a {} save ({best_bonus:+}) to defend",
            state.combatants[target].name,
            best.as_str().to_uppercase()
        ));
        best
    };
    Ok(chosen)
}

pub(super) enum ActionDefense {
    Contest {
        skill: String,
        defense: String,
    },
    Save {
        ability: AbilityName,
        dc: i32,
        formula: String,
    },
}

pub(super) fn resolve_action_contest(
    state: &mut EncounterState,
    attacker: usize,
    target: usize,
    attacker_skill: &str,
    defense: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<bool> {
    let attacker_base = state.combatants[attacker].skill_bonus(attacker_skill);
    let (mode, bonuses, advantages, disadvantages) =
        check_modifiers(state, attacker, None, attacker_skill, rng);
    let attacker_roll = roll_d20(
        state,
        attacker,
        attacker_base,
        mode,
        bonuses,
        advantages,
        disadvantages,
        rng,
    );
    let target_base = state.combatants[target].skill_bonus(defense);
    let (mode, bonuses, advantages, disadvantages) =
        check_modifiers(state, target, None, defense, rng);
    let target_roll = roll_d20(
        state,
        target,
        target_base,
        mode,
        bonuses,
        advantages,
        disadvantages,
        rng,
    );
    let success = attacker_roll.total > target_roll.total;
    log.log(format_args!(
        "{} {} contest: {} vs {} {} contest: {} — {} (defender wins ties)",
        state.combatants[attacker].name,
        skill_label(attacker_skill),
        attacker_roll.text(),
        state.combatants[target].name,
        skill_label(defense),
        target_roll.text(),
        if success { "PASS" } else { "FAIL" }
    ));
    Ok(success)
}

pub(super) fn action_dc(
    state: &EncounterState,
    attacker: usize,
    value: Option<&ExprValue>,
) -> Result<(i32, String)> {
    let value =
        value.ok_or_else(|| anyhow!("combat action save is missing `dc`; run `content check`"))?;
    let context = score_context(&state.combatants[attacker]);
    let (formula, expression) = evaluate_value(&context, value)?;
    if !expression.terms.is_empty() {
        bail!("combat action DC `{formula}` must be a flat number");
    }
    Ok((expression.modifier, formula))
}

pub(super) fn resolve_action_save(
    state: &mut EncounterState,
    target: usize,
    ability: AbilityName,
    dc: i32,
    formula: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<bool> {
    let (mode, bonuses, advantages, disadvantages, auto_fail) = save_modifiers(
        state,
        target,
        ability,
        &score_context(&state.combatants[target]),
        rng,
    )?;
    if auto_fail {
        log.log(format_args!(
            "{} automatically fails the {} save (DC {dc})",
            state.combatants[target].name,
            ability.as_str().to_uppercase()
        ));
        return Ok(false);
    }
    let base = state.combatants[target].save_bonus(ability);
    let result = roll_d20(
        state,
        target,
        base,
        mode,
        bonuses,
        advantages,
        disadvantages,
        rng,
    );
    let success = result.total >= dc;
    log.log(format_args!(
        "{} {} save: {} vs DC {dc} ({formula}) {}",
        state.combatants[target].name,
        ability.as_str().to_uppercase(),
        result.text(),
        if success { "PASS" } else { "FAIL" }
    ));
    Ok(success)
}

pub(super) fn action_condition_notes(
    state: &EncounterState,
    attacker: usize,
    dc: Option<i32>,
) -> String {
    match dc {
        Some(dc) => format!("escape DC {dc}: action, Athletics or Acrobatics check"),
        None => {
            let bonus = state.combatants[attacker].skill_bonus("athletics");
            format!("escape: action, Athletics or Acrobatics contest vs Athletics {bonus:+}")
        }
    }
}

pub(super) fn apply_action_condition(
    state: &mut EncounterState,
    target: usize,
    condition: &str,
    source: usize,
    linked: bool,
    notes: String,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let source_name = state.combatants[source].name.clone();
    let duration = Duration {
        rounds: None,
        until: None,
        minutes: None,
        permanent: Some(true),
        ends_on: Vec::new(),
    };
    apply_condition_internal(
        state,
        target,
        condition,
        Some(source),
        linked.then(|| source_name.clone()),
        Some(duration),
        None,
        None,
        Vec::new(),
        Some("combat-actions".to_string()),
        None,
        false,
        rng,
        log,
    )?;
    if let Some(active) = state.combatants[target]
        .conditions
        .iter_mut()
        .find(|active| active.condition.eq_ignore_ascii_case(condition))
    {
        active.notes = Some(notes);
    }
    Ok(())
}

/// The 2014/2024 grapple action.
pub fn grapple(
    state: &mut EncounterState,
    attacker_name: &str,
    target_name: &str,
    options: &GrappleOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let attacker = state
        .find_index(attacker_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    let target = state
        .find_index(target_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, attacker)?;
    ensure_targetable(state, target)?;
    ensure_can_target_other(state, attacker, target)?;
    ensure_not_charmed_target(state, attacker, target, true)?;
    if attacker == target {
        bail!("a creature cannot grapple itself");
    }
    if !hostile_to(state, attacker, target) {
        bail!(
            "`{}` is not hostile to `{}`",
            state.combatants[target].name,
            state.combatants[attacker].name
        );
    }
    let rule = grapple_rule(state)?.clone();
    let condition = rule.condition.clone().ok_or_else(|| {
        anyhow!("`combat_actions.grapple.condition` is missing; run `content check`")
    })?;
    let target_label = state.combatants[target].name.clone();
    if state.combatants[target].has_condition(&state.content, &condition) {
        bail!("`{target_label}` is already {condition}");
    }
    if state.combatants[target].is_immune_to_condition(&condition) {
        bail!("`{target_label}` is immune to `{condition}`");
    }
    ensure_action_size(state, attacker, target, rule.max_size_difference)?;
    let reach = unarmed_rule(state)?.reach.unwrap_or(5);
    ensure_melee_reachable(state, attacker, target, reach)?;

    let resolution = rule.resolution.unwrap_or_default();
    let defense = match resolution {
        ActionResolution::Contest => {
            let skill = rule.attacker_skill.clone().ok_or_else(|| {
                anyhow!("combat action contest is missing `attacker_skill`; run `content check`")
            })?;
            let skills = rule.defender_skills.as_deref().ok_or_else(|| {
                anyhow!("combat action contest is missing `defender_skills`; run `content check`")
            })?;
            let defense =
                choose_contest_defense(state, target, skills, options.defense.as_deref(), log)?;
            ActionDefense::Contest { skill, defense }
        }
        ActionResolution::Save => {
            let abilities = rule.save_abilities.as_deref().ok_or_else(|| {
                anyhow!("combat action save is missing `save_abilities`; run `content check`")
            })?;
            let (dc, formula) = action_dc(state, attacker, rule.dc.as_ref())?;
            let ability =
                choose_save_ability(state, target, abilities, options.defense.as_deref(), log)?;
            ActionDefense::Save {
                ability,
                dc,
                formula,
            }
        }
    };

    begin_attack_slots(state, attacker)?;
    consume_attack_slot(state, attacker);
    let success = match &defense {
        ActionDefense::Contest { skill, defense } => {
            resolve_action_contest(state, attacker, target, skill, defense, rng, log)?
        }
        ActionDefense::Save {
            ability,
            dc,
            formula,
        } => {
            // resolve_action_save reports whether the *defender's* save
            // succeeded (PASS); the grapple lands only when that save fails.
            !resolve_action_save(state, target, *ability, *dc, formula, rng, log)?
        }
    };
    let dc = match &defense {
        ActionDefense::Save { dc, .. } => Some(*dc),
        ActionDefense::Contest { .. } => None,
    };

    let attacker_label = state.combatants[attacker].name.clone();
    if success {
        let notes = action_condition_notes(state, attacker, dc);
        apply_action_condition(
            state,
            target,
            &condition,
            attacker,
            true,
            notes.clone(),
            rng,
            log,
        )?;
        log.log(format_args!(
            "{attacker_label} grapples {target_label}; {target_label} is {condition} ({notes})"
        ));
    } else {
        log.log(format_args!(
            "{attacker_label} fails to grapple {target_label}; no condition applied"
        ));
    }
    log_outcome(state, log);
    Ok(())
}

/// The 2014/2024 shove action.
pub fn shove(
    state: &mut EncounterState,
    attacker_name: &str,
    target_name: &str,
    options: &ShoveOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let attacker = state
        .find_index(attacker_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    let target = state
        .find_index(target_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, attacker)?;
    ensure_targetable(state, target)?;
    ensure_can_target_other(state, attacker, target)?;
    ensure_not_charmed_target(state, attacker, target, true)?;
    if attacker == target {
        bail!("a creature cannot shove itself");
    }
    if !hostile_to(state, attacker, target) {
        bail!(
            "`{}` is not hostile to `{}`",
            state.combatants[target].name,
            state.combatants[attacker].name
        );
    }
    let rule = shove_rule(state)?.clone();
    let prone_condition = rule.prone_condition.clone().ok_or_else(|| {
        anyhow!("`combat_actions.shove.prone_condition` is missing; run `content check`")
    })?;
    let target_label = state.combatants[target].name.clone();
    if options.mode == ShoveMode::KnockDown {
        if state.combatants[target].has_condition(&state.content, &prone_condition) {
            bail!("`{target_label}` is already {prone_condition}");
        }
        if state.combatants[target].is_immune_to_condition(&prone_condition) {
            bail!("`{target_label}` is immune to `{prone_condition}`");
        }
    }
    ensure_action_size(state, attacker, target, rule.max_size_difference)?;
    let reach = unarmed_rule(state)?.reach.unwrap_or(5);
    ensure_melee_reachable(state, attacker, target, reach)?;

    let resolution = rule.resolution.unwrap_or_default();
    let defense = match resolution {
        ActionResolution::Contest => {
            let skill = rule.attacker_skill.clone().ok_or_else(|| {
                anyhow!("combat action contest is missing `attacker_skill`; run `content check`")
            })?;
            let skills = rule.defender_skills.as_deref().ok_or_else(|| {
                anyhow!("combat action contest is missing `defender_skills`; run `content check`")
            })?;
            let defense =
                choose_contest_defense(state, target, skills, options.defense.as_deref(), log)?;
            ActionDefense::Contest { skill, defense }
        }
        ActionResolution::Save => {
            let abilities = rule.save_abilities.as_deref().ok_or_else(|| {
                anyhow!("combat action save is missing `save_abilities`; run `content check`")
            })?;
            let (dc, formula) = action_dc(state, attacker, rule.dc.as_ref())?;
            let ability =
                choose_save_ability(state, target, abilities, options.defense.as_deref(), log)?;
            ActionDefense::Save {
                ability,
                dc,
                formula,
            }
        }
    };

    begin_attack_slots(state, attacker)?;
    consume_attack_slot(state, attacker);
    let success = match &defense {
        ActionDefense::Contest { skill, defense } => {
            resolve_action_contest(state, attacker, target, skill, defense, rng, log)?
        }
        ActionDefense::Save {
            ability,
            dc,
            formula,
        } => {
            // resolve_action_save reports whether the *defender's* save
            // succeeded (PASS); the shove lands only when that save fails.
            !resolve_action_save(state, target, *ability, *dc, formula, rng, log)?
        }
    };

    let attacker_label = state.combatants[attacker].name.clone();
    if !success {
        log.log(format_args!(
            "{attacker_label} fails to shove {target_label}; no effect"
        ));
        log_outcome(state, log);
        return Ok(());
    }

    match options.mode {
        ShoveMode::KnockDown => {
            let notes = format!("shoved down by {attacker_label}");
            apply_action_condition(
                state,
                target,
                &prone_condition,
                attacker,
                false,
                notes.clone(),
                rng,
                log,
            )?;
            log.log(format_args!(
                "{attacker_label} shoves {target_label} down: {target_label} is {prone_condition} ({notes})"
            ));
        }
        ShoveMode::Away => {
            let distance = rule.distance.ok_or_else(|| {
                anyhow!("combat action shove is missing `distance`; run `content check`")
            })?;
            let before = state.combatants[target].position();
            let context = EffectContext {
                actor: attacker,
                target: Some(target),
                source: None,
                attack: None,
                option: None,
                crit: false,
                damage_dealt: 0,
                damage_scale: 1.0,
                has_advantage: false,
                has_disadvantage: false,
                dc_override: None,
            };
            apply_forced_move(
                state,
                &context,
                &ForcedMoveEffect {
                    distance,
                    direction: Direction::Away,
                    max_size: None,
                },
                rng,
                log,
            )?;
            let after = state.combatants[target].position();
            if before == after {
                log.log(format_args!(
                    "{target_label} cannot be pushed further (blocked by a wall, occupied space or the scene boundary)"
                ));
            } else {
                log.log(format_args!(
                    "{attacker_label} pushes {target_label} {distance} ft away"
                ));
            }
        }
    }
    log_outcome(state, log);
    Ok(())
}

pub(super) fn unarmed_profile(state: &EncounterState, attacker: usize) -> Result<AttackProfile> {
    let rule = unarmed_rule(state)?.clone();
    let ability = rule.ability.unwrap_or(AbilityName::Str);
    let proficient = rule.proficient.unwrap_or(true);
    let modifier = state.combatants[attacker]
        .creature
        .ability_modifier(ability);
    let to_hit = modifier
        + if proficient {
            state.combatants[attacker].creature.proficiency_bonus()
        } else {
            0
        };
    let damage = rule.damage.ok_or_else(|| {
        anyhow!("`combat_actions.unarmed_strike.damage` is missing; run `content check`")
    })?;
    Ok(AttackProfile {
        id: "unarmed-strike".to_string(),
        name: "Unarmed Strike".to_string(),
        kind: AttackKind::Melee,
        ability: Some(ability),
        to_hit: ExprValue::Number(i64::from(to_hit)),
        damage: vec![DamagePart {
            dice: damage,
            damage_type: rule
                .damage_type
                .unwrap_or_else(|| DamageType("bludgeoning".to_string())),
        }],
        reach: rule.reach.unwrap_or(5),
        range: None,
        properties: Vec::new(),
        mastery: None,
        reroll_damage_below: None,
        damage_die_min: None,
        damage_modifier: 0,
        damage_modifier_label: None,
        half_on_miss: false,
        on_hit: Vec::new(),
        on_miss: Vec::new(),
        tags: Vec::new(),
    })
}

/// The Unarmed Strike attack action (both editions).
pub fn attack_unarmed(
    state: &mut EncounterState,
    attacker_name: &str,
    target_name: &str,
    options: &UnarmedOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let attacker = state
        .find_index(attacker_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    let target = state
        .find_index(target_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, attacker)?;
    ensure_targetable(state, target)?;
    ensure_can_target_other(state, attacker, target)?;
    ensure_not_charmed_target(state, attacker, target, true)?;
    if attacker == target {
        bail!("a creature cannot attack itself");
    }
    if !hostile_to(state, attacker, target) {
        bail!(
            "`{}` is not hostile to `{}`",
            state.combatants[target].name,
            state.combatants[attacker].name
        );
    }
    let profile = unarmed_profile(state, attacker)?;
    ensure_melee_reachable(state, attacker, target, profile.reach)?;
    if options.use_bi {
        ensure_bonus_die_available(state, attacker)?;
    }
    if options.use_inspiration {
        ensure_inspiration_available(state, attacker)?;
    }
    let attacks = if state.combatants[attacker].extra_unarmed_strikes > 0 {
        let bonus_strikes = state.combatants[attacker].extra_unarmed_strikes;
        let to_take = if options.one { 1 } else { bonus_strikes };
        state.combatants[attacker].extra_unarmed_strikes -= to_take;
        log.log(format_args!(
            "{} uses {to_take} extra Unarmed Strike(s) ({} remaining)",
            state.combatants[attacker].name, state.combatants[attacker].extra_unarmed_strikes
        ));
        to_take
    } else {
        let remaining = begin_attack_slots(state, attacker)?;
        let attacks = if options.one {
            1.min(remaining)
        } else {
            remaining
        };
        consume_attack_slots(state, attacker, attacks);
        if options.one && remaining > 1 {
            log.log(format_args!(
                "{} uses one Unarmed Strike; {} Attack action attack(s) remain",
                state.combatants[attacker].name,
                remaining - 1
            ));
        }
        attacks
    };

    if attacks > 1 {
        log.log(format_args!(
            "{}'s Extra Attack: {attacks} Unarmed Strikes",
            state.combatants[attacker].name
        ));
    }
    for attack_number in 1..=attacks {
        if state.combatants[target].is_dead() {
            log.log(format_args!(
                "{} is already down; remaining attacks are skipped",
                state.combatants[target].name
            ));
            break;
        }
        if attacks > 1 {
            log.log(format_args!("attack {attack_number}/{attacks}"));
        }
        let attack_options = AttackOptions {
            advantage: options.advantage,
            disadvantage: options.disadvantage,
            multi: false,
            no_reactions: options.no_reactions,
            nonlethal: options.nonlethal,
            use_bi: attack_number == 1 && options.use_bi,
            use_inspiration: attack_number == 1 && options.use_inspiration,
        };
        resolve_attack(
            state,
            attacker,
            target,
            &profile,
            None,
            &attack_options,
            rng,
            log,
            true,
            false,
        )?;
    }
    log_outcome(state, log);
    Ok(())
}

/// The Two-Weapon Fighting bonus-action attack.
pub fn attack_offhand(
    state: &mut EncounterState,
    attacker_name: &str,
    target_name: &str,
    attack_name: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    attack_offhand_with_options(
        state,
        attacker_name,
        target_name,
        attack_name,
        &AttackOptions::default(),
        rng,
        log,
    )
}

/// [`attack_offhand`] with explicit attack options (advantage, non-lethal).
pub fn attack_offhand_with_options(
    state: &mut EncounterState,
    attacker_name: &str,
    target_name: &str,
    attack_name: &str,
    options: &AttackOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let attacker = state
        .find_index(attacker_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    let target = state
        .find_index(target_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, attacker)?;
    ensure_targetable(state, target)?;
    ensure_can_target_other(state, attacker, target)?;
    ensure_not_charmed_target(state, attacker, target, true)?;
    if attacker == target {
        bail!("a creature cannot attack itself");
    }
    if !hostile_to(state, attacker, target) {
        bail!(
            "`{}` is not hostile to `{}`",
            state.combatants[target].name,
            state.combatants[attacker].name
        );
    }
    let attack = state.combatants[attacker]
        .find_attack(attack_name)
        .with_context(|| {
            format!(
                "`{}` cannot attack with `{attack_name}`",
                state.combatants[attacker].name
            )
        })?
        .clone();
    let mut profile = AttackProfile::from_attack(&attack);
    if !matches!(profile.kind, AttackKind::Melee | AttackKind::MeleeOrRanged) {
        bail!("off-hand attack `{}` must be a melee weapon", profile.name);
    }
    let rule = two_weapon_rule(state)?.clone();
    if rule.require_light.unwrap_or(true) && !profile.properties.contains(&AttackProperty::Light) {
        bail!("off-hand attack `{}` is not a Light weapon", profile.name);
    }
    let marker = "turn:combat-actions:light-main:";
    let main_hand = state.combatants[attacker]
        .once_used
        .iter()
        .find(|(key, round)| key.starts_with(marker) && **round == state.round)
        .map(|(key, _)| key[marker.len()..].to_string());
    let Some(main_hand) = main_hand else {
        bail!(
            "`{}` must first attack with a Light melee weapon using the Attack action before an off-hand attack",
            state.combatants[attacker].name
        );
    };
    if main_hand.eq_ignore_ascii_case(&profile.id) {
        bail!(
            "off-hand attack needs a different Light melee weapon; `{}` was already used in the main hand",
            profile.name
        );
    }
    let main_mastery = state.combatants[attacker]
        .find_attack(&main_hand)
        .ok()
        .and_then(|atk| atk.mastery.clone());
    let free_offhand_mastery = [profile.mastery.as_deref(), main_mastery.as_deref()]
        .into_iter()
        .flatten()
        .find_map(|id| {
            let def = state.content.masteries.get(id)?;
            def.offhand_in_attack_action
                .then(|| def.display_name().to_string())
        });
    let free_offhand_key = "turn:mastery:offhand-in-attack-action";
    let free_offhand_available = free_offhand_mastery.is_some()
        && state.combatants[attacker].once_used.get(free_offhand_key) != Some(&state.round);
    if !free_offhand_available && state.combatants[attacker].bonus_action_used {
        bail!(
            "`{}` has already used a bonus action this turn",
            state.combatants[attacker].name
        );
    }
    ensure_melee_reachable(state, attacker, target, profile.reach)?;
    if options.use_bi {
        ensure_bonus_die_available(state, attacker)?;
    }
    if options.use_inspiration {
        ensure_inspiration_available(state, attacker)?;
    }
    if let Some(mastery_name) = free_offhand_mastery.filter(|_| free_offhand_available) {
        state.combatants[attacker]
            .once_used
            .insert(free_offhand_key.to_string(), state.round);
        log.log(format_args!(
            "{} makes the extra Light-weapon attack with {} as part of the Attack action ({mastery_name})",
            state.combatants[attacker].name, profile.name
        ));
    } else {
        spend_action(state, attacker, Activation::Bonus, log)?;
        log.log(format_args!(
            "{} uses a bonus action for an off-hand attack with {}",
            state.combatants[attacker].name, profile.name
        ));
    }
    let modifier = profile.attack_modifier(&state.combatants[attacker]);
    if modifier > 0 && !rule.add_positive_ability_modifier.unwrap_or(false) {
        profile.damage_modifier = -modifier;
    }
    resolve_attack(
        state, attacker, target, &profile, None, options, rng, log, true, false,
    )?;
    log_outcome(state, log);
    Ok(())
}

/// Extra melee weapon attack granted by a mastery with `extra_adjacent_attack: true`.
pub fn attack_adjacent(
    state: &mut EncounterState,
    attacker_name: &str,
    target_name: &str,
    attack_name: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    attack_adjacent_with_options(
        state,
        attacker_name,
        target_name,
        attack_name,
        &AttackOptions::default(),
        rng,
        log,
    )
}

/// [`attack_adjacent`] with explicit attack options (advantage, non-lethal, no-reactions).
pub fn attack_adjacent_with_options(
    state: &mut EncounterState,
    attacker_name: &str,
    target_name: &str,
    attack_name: &str,
    options: &AttackOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let attacker = state
        .find_index(attacker_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    let target = state
        .find_index(target_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, attacker)?;
    ensure_targetable(state, target)?;
    ensure_can_target_other(state, attacker, target)?;
    ensure_not_charmed_target(state, attacker, target, true)?;
    if attacker == target {
        bail!("a creature cannot attack itself");
    }
    if !hostile_to(state, attacker, target) {
        bail!(
            "`{}` is not hostile to `{}`",
            state.combatants[target].name,
            state.combatants[attacker].name
        );
    }
    let attack = state.combatants[attacker]
        .find_attack(attack_name)
        .with_context(|| {
            format!(
                "`{}` cannot attack with `{attack_name}`",
                state.combatants[attacker].name
            )
        })?
        .clone();
    let mut profile = AttackProfile::from_attack(&attack);
    if !matches!(profile.kind, AttackKind::Melee | AttackKind::MeleeOrRanged) {
        bail!(
            "extra adjacent attack `{}` must use a melee weapon",
            profile.name
        );
    }
    let Some(mastery_name) = profile.mastery.as_deref().and_then(|id| {
        let def = state.content.masteries.get(id)?;
        def.extra_adjacent_attack
            .then(|| def.display_name().to_string())
    }) else {
        bail!(
            "`{}` does not have a weapon mastery that grants an extra attack against an adjacent creature",
            profile.name
        );
    };
    let used_key = "turn:mastery:extra-adjacent-used";
    if state.combatants[attacker].once_used.get(used_key) == Some(&state.round) {
        bail!(
            "`{}` has already used the {mastery_name} extra attack this turn",
            state.combatants[attacker].name
        );
    }
    let hit_prefix = format!("turn:mastery:extra-adjacent-hit:{}:", profile.id);
    let hit_targets: Vec<usize> = state.combatants[attacker]
        .once_used
        .iter()
        .filter(|(key, round)| key.starts_with(&hit_prefix) && **round == state.round)
        .filter_map(|(key, _)| {
            let name = &key[hit_prefix.len()..];
            state
                .combatants
                .iter()
                .position(|combatant| combatant.name == name)
        })
        .collect();
    if hit_targets.is_empty() {
        bail!(
            "`{}` must first hit a creature with a melee attack using `{}` this turn before making a {mastery_name} extra attack",
            state.combatants[attacker].name,
            profile.name
        );
    }
    let other_hit_targets: Vec<usize> = hit_targets
        .into_iter()
        .filter(|&first_idx| first_idx != target)
        .collect();
    if other_hit_targets.is_empty() {
        bail!(
            "{mastery_name} extra attack must target a second creature, not `{}`",
            state.combatants[target].name
        );
    }
    let first_adjacent = {
        let space = state
            .space()
            .ok_or_else(|| anyhow!("this state has no scene"))?;
        let target_pos = state.combatants[target].position_ref();
        let target_pos_ref = target_pos.as_ref();
        let spatial = spatial_query_enabled(state);
        other_hit_targets.into_iter().find(|&first_idx| {
            let first_pos = state.combatants[first_idx].position_ref();
            let dist = if spatial {
                spatial_body_distance(state, first_idx, target)
                    .or_else(|| space.distance(first_pos.as_ref(), target_pos_ref))
            } else {
                space.distance(first_pos.as_ref(), target_pos_ref)
            };
            dist.is_some_and(|d| d <= 5)
        })
    };
    let Some(first_idx) = first_adjacent else {
        bail!(
            "`{}` is not within 5 ft of a creature hit by `{}` this turn",
            state.combatants[target].name,
            profile.name
        );
    };
    ensure_melee_reachable(state, attacker, target, profile.reach)?;
    if options.use_bi {
        ensure_bonus_die_available(state, attacker)?;
    }
    if options.use_inspiration {
        ensure_inspiration_available(state, attacker)?;
    }
    state.combatants[attacker]
        .once_used
        .insert(used_key.to_string(), state.round);
    let first_name = state.combatants[first_idx].name.clone();
    log.log(format_args!(
        "{} makes a {mastery_name} extra attack with {} against {} (within 5 ft of {first_name})",
        state.combatants[attacker].name, profile.name, state.combatants[target].name
    ));
    let modifier = profile.attack_modifier(&state.combatants[attacker]);
    if modifier > 0 {
        profile.damage_modifier = -modifier;
        profile.damage_modifier_label = Some(mastery_name);
    }
    resolve_attack(
        state, attacker, target, &profile, None, options, rng, log, true, false,
    )?;
    log_outcome(state, log);
    Ok(())
}

/// The basic Dash action: spends the actor's Action and adds their effective
/// speed to `speed_left` for the current turn.
pub fn dash_at(state: &mut EncounterState, actor: usize, log: &mut dyn LogSink) -> Result<()> {
    ensure_can_act(state, actor)?;
    if state.combatants[actor].action_used {
        bail!(
            "`{}` has already used an action this turn",
            state.combatants[actor].name
        );
    }
    let speed = effective_speed(state, actor);
    if speed <= 0 {
        bail!(
            "`{}` has 0 speed and cannot Dash",
            state.combatants[actor].name
        );
    }
    spend_action(state, actor, Activation::Action, log)?;
    let context = EffectContext {
        actor,
        target: None,
        source: None,
        attack: None,
        option: None,
        crit: false,
        damage_dealt: 0,
        damage_scale: 1.0,
        has_advantage: false,
        has_disadvantage: false,
        dc_override: None,
    };
    apply_basic_action(state, &context, BasicAction::Dash, log)
}
