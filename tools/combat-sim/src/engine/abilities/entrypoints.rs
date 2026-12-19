//! Public CLI entrypoints for abilities, legendary actions, and lair actions.

use super::*;

/// CLI `cast`/`use` for an owned ability.
pub fn use_ability(
    state: &mut EncounterState,
    actor_name: &str,
    ability_name: &str,
    options: &UseOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    use_ability_with_manual_confirmation(state, actor_name, ability_name, options, None, rng, log)
}

pub(crate) fn use_ability_with_manual_confirmation(
    state: &mut EncounterState,
    actor_name: &str,
    ability_name: &str,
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
    ensure_can_act(state, actor)?;
    let resolved = if options.scroll {
        resolve_scroll_ability(state, actor, ability_name)?
    } else {
        state.combatants[actor].find_owned_ability(&state.content, ability_name)?
    };
    if resolved.ability.activation == Activation::Legendary {
        bail!(
            "`{}` is a legendary action; use `legendary {} {}`",
            resolved.ability.display_name(),
            state.combatants[actor].name,
            resolved.ability.id
        );
    }
    if resolved.ability.activation == Activation::Lair {
        bail!(
            "`{}` is a lair action; use `lair {}`",
            resolved.ability.display_name(),
            resolved.ability.id
        );
    }
    let prepared = prepare_ability_use(state, actor, &resolved, options)?;
    let prev_lr = (
        state.no_legendary_resist_request,
        state.use_legendary_resist_request,
    );
    state.no_legendary_resist_request = options.no_legendary_resist;
    state.use_legendary_resist_request = options.use_legendary_resist;
    let result = use_resolved_ability(
        state,
        actor,
        &resolved,
        &prepared.source,
        &prepared.targets,
        prepared.zone_center.as_ref(),
        &prepared.attack_options,
        options.option,
        &CastParams {
            slot_level: options.slot_level,
            material: options.material.clone(),
            ignore_components: options.ignore_components,
            manual_confirmation,
            zone: prepared.zone,
            sustain: options.sustain,
            amount: options.amount,
            metamagic: options.metamagic,
            scroll: options.scroll,
        },
        AbilitySettlement {
            action_spent: false,
            ..AbilitySettlement::default()
        },
        rng,
        log,
    );
    state.no_legendary_resist_request = prev_lr.0;
    state.use_legendary_resist_request = prev_lr.1;
    result?;
    log_outcome(state, log);
    Ok(())
}

fn resolve_scroll_ability(
    state: &EncounterState,
    actor: usize,
    ability_name: &str,
) -> Result<ResolvedAbility> {
    if let Ok(owned) = state.combatants[actor].find_owned_ability(&state.content, ability_name) {
        if owned.ability.spell.is_none() {
            bail!(
                "`{}` is not a spell and cannot be cast from a scroll",
                owned.ability.display_name()
            );
        }
        return Ok(owned);
    }
    let needle = ability_name.trim().to_ascii_lowercase();
    if needle.is_empty() {
        bail!("spell name cannot be empty");
    }
    let mut exact = Vec::new();
    let mut prefix = Vec::new();
    for (_, ability) in state.content.abilities.iter() {
        if ability.spell.is_none() {
            continue;
        }
        let id = &ability.id;
        let name = ability.display_name();
        if id.eq_ignore_ascii_case(&needle) || name.eq_ignore_ascii_case(&needle) {
            exact.push(ability.clone());
        } else if id.to_ascii_lowercase().starts_with(&needle)
            || name.to_ascii_lowercase().starts_with(&needle)
        {
            prefix.push(ability.clone());
        }
    }
    let mut matches = if !exact.is_empty() { exact } else { prefix };
    match matches.len() {
        1 => Ok(ResolvedAbility {
            ability: matches.remove(0),
            params: BTreeMap::new(),
        }),
        0 => bail!("no spell matches `{ability_name}` for scroll casting"),
        _ => bail!(
            "scroll spell `{ability_name}` is ambiguous; matches: {}",
            matches
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

struct PreparedAbilityUse {
    source: EffectSource,
    targets: Vec<usize>,
    zone_center: Option<AreaCenter>,
    attack_options: AttackOptions,
    zone: ZoneCastOptions,
}

fn prepare_ability_use(
    state: &EncounterState,
    actor: usize,
    resolved: &ResolvedAbility,
    options: &UseOptions,
) -> Result<PreparedAbilityUse> {
    // Validate `--exempt` before any slot/action is paid (Z-43), then carry the
    // canonical names through the existing zone options.
    let mut zone = options.zone.clone();
    let exempt = resolve_exempt(state, &resolved.ability, &zone.exempt)?;
    zone.exempt = exempt;
    // DEC-B2-17: only zone abilities can be unanchored; validate before any
    // slot/action is paid, next to the `--exempt` check.
    if zone.unanchored && resolved.ability.zone.is_none() {
        bail!(
            "`{}` has no persistent zone; `--unanchored` is only valid for zone abilities",
            resolved.ability.display_name()
        );
    }
    // DEC-B2-23 / DEC-B2-24 / DEC-B2-25: validate the wall cast options before
    // any slot or action is paid, next to the `--exempt` / `--unanchored`
    // checks.
    validate_wall_cast_options(&resolved.ability, &zone)?;
    let source = EffectSource::from_ability(&resolved.ability, &resolved.params);
    let target_type = resolved
        .ability
        .target
        .clone()
        .unwrap_or_default()
        .target_type;
    let mut targets = Vec::new();
    let mut zone_center: Option<AreaCenter> = None;
    if target_type == TargetType::Zone || effects_have_teleport(&resolved.ability.effects) {
        zone_center = options
            .targets
            .first()
            .map(|name| resolve_area_center(state, name))
            .transpose()?;
    } else {
        for name in &options.targets {
            let index = state
                .find_index(name)
                .map_err(|error| anyhow!(error.to_string()))?;
            targets.push(index);
        }
    }
    // An aim anchor for a self-origin area is not a target: being charmed by
    // the creature it points at does not block the spell.
    if !is_self_source_area(&resolved.ability) {
        let damaging = effects_have_damage(&resolved.ability.effects);
        for target in &targets {
            ensure_can_target_other(state, actor, *target)?;
            ensure_not_charmed_target(state, actor, *target, damaging)?;
        }
    }
    let attack_options = AttackOptions {
        advantage: options.advantage,
        disadvantage: options.disadvantage,
        multi: false,
        no_reactions: options.no_reactions,
        nonlethal: options.nonlethal,
        use_bi: false,
        use_inspiration: false,
    };
    Ok(PreparedAbilityUse {
        source,
        targets,
        zone_center,
        attack_options,
        zone,
    })
}

/// Executes an off-turn Legendary Action (`combat-sim legendary`) through the
/// unified ability/effect pipeline (DEC-C3), preserving reaction windows.
pub fn use_legendary_action(
    state: &mut EncounterState,
    boss_name: &str,
    ability_name: &str,
    options: &UseOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    use_legendary_action_with_manual_confirmation(
        state,
        boss_name,
        ability_name,
        options,
        None,
        rng,
        log,
    )
}

pub(crate) fn use_legendary_action_with_manual_confirmation(
    state: &mut EncounterState,
    boss_name: &str,
    ability_name: &str,
    options: &UseOptions,
    manual_confirmation: Option<bool>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if options.no_legendary_resist && options.use_legendary_resist {
        bail!("--no-legendary-resist and --use-legendary-resist cannot be used together");
    }
    if state.initiative.is_empty() {
        bail!("initiative has not been rolled; run `init` first");
    }
    let actor = state
        .find_index(boss_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    if state.current_index() == Some(actor) {
        bail!(
            "`{}` cannot use a legendary action on its own turn",
            state.combatants[actor].name
        );
    }
    if state.combatants[actor].dormant {
        bail!("`{}` is dormant", state.combatants[actor].name);
    }
    if state.combatants[actor].is_dead() || state.combatants[actor].hp <= 0 {
        bail!(
            "`{}` cannot use a legendary action while dead or at 0 HP",
            state.combatants[actor].name
        );
    }
    if is_incapacitated(state, actor) {
        bail!(
            "`{}` is incapacitated and cannot use legendary actions",
            state.combatants[actor].name
        );
    }
    if state.combatants[actor].legendary_after_turn_token == Some(state.turn_token) {
        bail!(
            "`{}` has already used a legendary action after this turn",
            state.combatants[actor].name
        );
    }
    let mut resolved = state.combatants[actor].find_owned_ability(&state.content, ability_name)?;
    if resolved.ability.activation != Activation::Legendary {
        bail!(
            "`{}` is not a legendary action (activation is {:?})",
            resolved.ability.display_name(),
            resolved.ability.activation
        );
    }
    match &resolved.ability.cost {
        Some(cost) => {
            if cost.resource != LEGENDARY_ACTIONS_RESOURCE {
                bail!(
                    "legendary action `{}` must cost `{}`, found `{}`",
                    resolved.ability.display_name(),
                    LEGENDARY_ACTIONS_RESOURCE,
                    cost.resource
                );
            }
            if cost.amount == 0 {
                bail!(
                    "legendary action `{}` must cost at least 1 point",
                    resolved.ability.display_name()
                );
            }
        }
        None => {
            resolved.ability.cost = Some(AbilityCost {
                resource: LEGENDARY_ACTIONS_RESOURCE.to_string(),
                amount: 1,
                variable: false,
                min_amount: None,
            });
        }
    }
    let prepared = prepare_ability_use(state, actor, &resolved, options)?;
    let prev_lr = (
        state.no_legendary_resist_request,
        state.use_legendary_resist_request,
    );
    state.no_legendary_resist_request = options.no_legendary_resist;
    state.use_legendary_resist_request = options.use_legendary_resist;
    let result = use_resolved_ability(
        state,
        actor,
        &resolved,
        &prepared.source,
        &prepared.targets,
        prepared.zone_center.as_ref(),
        &prepared.attack_options,
        options.option,
        &CastParams {
            slot_level: options.slot_level,
            material: options.material.clone(),
            ignore_components: options.ignore_components,
            manual_confirmation,
            zone: prepared.zone,
            sustain: false,
            amount: options.amount,
            metamagic: options.metamagic,
            scroll: false,
        },
        AbilitySettlement {
            action_spent: true,
            cost_paid: false,
            concentration_started: false,
        },
        rng,
        log,
    );
    state.no_legendary_resist_request = prev_lr.0;
    state.use_legendary_resist_request = prev_lr.1;
    result?;
    state.combatants[actor].legendary_after_turn_token = Some(state.turn_token);
    log_outcome(state, log);
    Ok(())
}

fn find_lair_ability(
    content: &ContentRegistry,
    entries: &[AbilityEntry],
    query: &str,
) -> Result<ResolvedAbility> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        bail!("lair action name cannot be empty");
    }
    let mut exact = Vec::new();
    let mut prefix = Vec::new();
    for entry in entries {
        let resolved = content.resolve_ability(entry)?;
        let id = &resolved.ability.id;
        let name = resolved.ability.display_name();
        if id.eq_ignore_ascii_case(&needle) || name.eq_ignore_ascii_case(&needle) {
            exact.push(resolved);
        } else if id.to_ascii_lowercase().starts_with(&needle)
            || name.to_ascii_lowercase().starts_with(&needle)
        {
            prefix.push(resolved);
        }
    }
    let mut matches = if !exact.is_empty() { exact } else { prefix };
    match matches.len() {
        1 => Ok(matches.remove(0)),
        0 => bail!("no lair action matches `{query}`"),
        _ => bail!(
            "lair action `{query}` is ambiguous; matches: {}",
            matches
                .iter()
                .map(|resolved| resolved.ability.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// Executes a Lair Action (`combat-sim lair`) through the unified
/// ability/effect pipeline (DEC-C3), preserving reaction windows.
pub fn use_lair_action(
    state: &mut EncounterState,
    ability_name: &str,
    options: &UseOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    use_lair_action_with_manual_confirmation(state, ability_name, options, None, rng, log)
}

pub(crate) fn use_lair_action_with_manual_confirmation(
    state: &mut EncounterState,
    ability_name: &str,
    options: &UseOptions,
    manual_confirmation: Option<bool>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if options.no_legendary_resist && options.use_legendary_resist {
        bail!("--no-legendary-resist and --use-legendary-resist cannot be used together");
    }
    if state.initiative.is_empty() {
        bail!("initiative has not been rolled; run `init` first");
    }
    let spec = state
        .effective_lair_actions()
        .cloned()
        .ok_or_else(|| anyhow!("this encounter has no lair actions configured"))?;
    let actor = if let Some(owner) = spec.owner.as_deref() {
        let owner_idx = resolve_lair_owner(state, owner)
            .ok_or_else(|| anyhow!("lair action owner `{owner}` is not in the encounter"))?;
        if !state.combatants[owner_idx].is_active() || is_incapacitated(state, owner_idx) {
            bail!(
                "lair action owner `{}` is dead or incapacitated and cannot trigger lair actions",
                state.combatants[owner_idx].name
            );
        }
        owner_idx
    } else {
        state
            .combatants
            .iter()
            .enumerate()
            .find(|(index, combatant)| combatant.is_active() && !is_incapacitated(state, *index))
            .map(|(index, _)| index)
            .ok_or_else(|| anyhow!("no active combatant remains for lair action context"))?
    };
    let effective_round = state
        .lair
        .as_ref()
        .and_then(|lair| lair.pending_round)
        .unwrap_or(state.round);
    if state.lair.as_ref().and_then(|lair| lair.triggered_round) == Some(effective_round) {
        bail!("a lair action has already been used in round {effective_round}");
    }
    let resolved = find_lair_ability(&state.content, &spec.actions, ability_name)?;
    if spec.no_consecutive_repeat
        && state
            .lair
            .as_ref()
            .and_then(|lair| lair.last_action_id.as_deref())
            .is_some_and(|last| last.eq_ignore_ascii_case(&resolved.ability.id))
    {
        bail!(
            "lair action `{}` cannot be used on two consecutive rounds",
            resolved.ability.display_name()
        );
    }
    let prepared = prepare_ability_use(state, actor, &resolved, options)?;
    log.log(format_args!(
        "Lair action (initiative {}, round {}): {}",
        spec.initiative_count,
        effective_round,
        resolved.ability.display_name()
    ));
    let prev_lr = (
        state.no_legendary_resist_request,
        state.use_legendary_resist_request,
    );
    state.no_legendary_resist_request = options.no_legendary_resist;
    state.use_legendary_resist_request = options.use_legendary_resist;
    let result = use_resolved_ability(
        state,
        actor,
        &resolved,
        &prepared.source,
        &prepared.targets,
        prepared.zone_center.as_ref(),
        &prepared.attack_options,
        options.option,
        &CastParams {
            slot_level: options.slot_level,
            material: options.material.clone(),
            ignore_components: options.ignore_components,
            manual_confirmation,
            zone: prepared.zone,
            sustain: false,
            amount: options.amount,
            metamagic: options.metamagic,
            scroll: false,
        },
        AbilitySettlement {
            action_spent: true,
            cost_paid: false,
            concentration_started: false,
        },
        rng,
        log,
    );
    state.no_legendary_resist_request = prev_lr.0;
    state.use_legendary_resist_request = prev_lr.1;
    result?;
    let lair = state.lair.get_or_insert_with(|| LairRuntimeState {
        spec: Some(spec),
        ..LairRuntimeState::default()
    });
    lair.last_action_id = Some(resolved.ability.id.clone());
    lair.triggered_round = Some(effective_round);
    lair.pending_round = None;
    lair.noticed_round = Some(effective_round);
    log_outcome(state, log);
    Ok(())
}
