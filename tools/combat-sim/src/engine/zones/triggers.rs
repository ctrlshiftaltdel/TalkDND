use super::*;

/// A validated `zone move` request: every turn-independent check passed,
/// nothing has been paid or changed yet (`docs/SPELLCASTING.md` §11.5, Z-46).
#[derive(Debug, Clone)]
pub struct MovePlan {
    pub zone_id: String,
    pub ability: String,
    pub source_index: usize,
    pub source_name: String,
    pub activation: Activation,
    pub destination: Position,
    pub destination_label: String,
    pub distance_ft: i32,
    pub old_origin: Position,
    pub old_z_ft: i32,
}

/// Resolves and validates a `zone move` without side effects. The caller then
/// applies the turn gate and calls [`apply_move_zone`] to pay and sweep.
pub fn plan_move_zone(
    state: &EncounterState,
    id: &str,
    destination_label: &str,
) -> Result<MovePlan> {
    let zone = state
        .zones
        .iter()
        .find(|zone| zone.id == id)
        .cloned()
        .ok_or_else(|| anyhow!("unknown zone `{id}`; run `zone list`"))?;
    // 1. A followed emanation moves with its source; `zone move` is for fixed zones.
    if zone.follow_caster {
        bail!("`{id}` follows its source; only fixed zones can be moved with `zone move`");
    }
    let ability = state
        .content
        .abilities
        .get(&zone.ability)
        .cloned()
        .filter(|ability| ability.zone.is_some())
        .ok_or_else(|| {
            anyhow!(
                "`{}` has no persistent zone definition; `{id}` cannot be moved",
                zone.ability
            )
        })?;
    // 2. The ability must declare how far and at what cost it moves.
    let movement = ability
        .zone
        .as_ref()
        .and_then(|spec| spec.movement.clone())
        .ok_or_else(|| {
            anyhow!(
                "`{}` has no `zone.move`; `{id}` cannot be moved",
                zone.ability
            )
        })?;
    // 3. The zone source performs the move and must be able to act.
    let source_name = zone
        .source
        .clone()
        .ok_or_else(|| anyhow!("`{id}` has no source to move it; use `zone remove` instead"))?;
    let source_index = state
        .find_index(&source_name)
        .map_err(|_| anyhow!("`{id}` has no source to move it; use `zone remove` instead"))?;
    ensure_can_act(state, source_index)?;
    let source = state.combatants[source_index].name.clone();
    // 4. DEC-B2-21: no move on the round the zone was created. `--force` never
    // waives this rule constraint.
    if state.round == zone.created_round {
        bail!("`{id}` was created this round; move it on a later turn of {source}");
    }
    // 5. The destination must exist, differ from the current origin, and be
    // within `max_ft`.
    let (old_origin, old_z_ft) = zone_origin_anchor(state, &zone)
        .ok_or_else(|| anyhow!("cannot locate the origin of `{id}`"))?;
    let center = resolve_area_center(state, destination_label)?;
    let destination = center.position;
    let label = destination_label.trim().to_string();
    if destination == old_origin {
        bail!("`{id}` is already at {label}");
    }
    let distance_ft = state
        .space()
        .and_then(|space| space.distance(&old_origin, &destination))
        .ok_or_else(|| {
            anyhow!("cannot measure the distance from `{id}` to {label} in this scene")
        })?;
    if distance_ft > movement.max_ft {
        bail!(
            "`{id}` can move at most {} ft; {label} is {distance_ft} ft away",
            movement.max_ft
        );
    }
    Ok(MovePlan {
        zone_id: zone.id.clone(),
        ability: zone.ability.clone(),
        source_index,
        source_name: source,
        activation: movement.activation,
        destination,
        destination_label: label,
        distance_ft,
        old_origin,
        old_z_ft,
    })
}

/// Pays `ZoneMove.activation`, moves the origin, logs the move and sweeps the
/// old/new origins. A failed payment leaves the state untouched.
pub fn apply_move_zone(
    state: &mut EncounterState,
    plan: &MovePlan,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let Some(index) = state.zones.iter().position(|zone| zone.id == plan.zone_id) else {
        bail!("unknown zone `{}`; run `zone list`", plan.zone_id);
    };
    // Pay first; `spend_action` refuses before mutating when the action or
    // bonus action is already spent, so the state stays byte-identical.
    spend_action(state, plan.source_index, plan.activation, log)?;
    let facing = match &state.zones[index].origin {
        ZoneOrigin::Fixed { facing, .. } => *facing,
        ZoneOrigin::Caster { .. } => None,
    };
    state.zones[index].origin = ZoneOrigin::Fixed {
        position: plan.destination.clone(),
        facing,
    };
    log.log(format_args!(
        "ZONE MOVED: {} ({}) to {} ({} ft)",
        plan.zone_id, plan.ability, plan.destination_label, plan.distance_ft
    ));
    let zone = state.zones[index].clone();
    sweep_zone_origin(
        state,
        &zone,
        plan.source_index,
        None,
        (&plan.old_origin, plan.old_z_ft),
        (&plan.destination, 0),
        rng,
        log,
    )
}

/// Current origin position and vertical offset of `zone`.
pub(super) fn zone_origin_anchor(
    state: &EncounterState,
    zone: &ActiveZone,
) -> Option<(Position, i32)> {
    match &zone.origin {
        ZoneOrigin::Caster { name } => {
            let index = state.find_index(name).ok()?;
            Some((
                state.combatants[index].position(),
                combatant_z_ft(state, index),
            ))
        }
        ZoneOrigin::Fixed { position, .. } => Some((position.clone(), 0)),
    }
}

/// A validated `zone escape` request (DEC-B2-16). Nothing is paid or changed
/// until [`apply_escape_zone`] runs.
#[derive(Debug, Clone)]
pub struct EscapePlan {
    pub zone_id: String,
    pub zone_ability: String,
    pub creature_index: usize,
    pub creature_name: String,
    pub activation: Activation,
    pub condition: String,
    pub skill: Option<String>,
    pub escape_ability: Option<AbilityName>,
    pub dc: i32,
}

/// Resolves a `zone escape` request against its data without side effects.
/// `docs/SPELLCASTING.md` §11.5 fixes the validation order; the caller applies
/// the creature's turn gate between this plan and [`apply_escape_zone`].
pub fn plan_escape_zone(
    state: &EncounterState,
    id: &str,
    creature_name: &str,
) -> Result<EscapePlan> {
    let zone = state
        .zones
        .iter()
        .find(|zone| zone.id == id)
        .cloned()
        .ok_or_else(|| anyhow!("unknown zone `{id}`; run `zone list`"))?;
    let ability = state
        .content
        .abilities
        .get(&zone.ability)
        .cloned()
        .ok_or_else(|| {
            anyhow!(
                "`{}` is not in the loaded content; `{id}` cannot be escaped",
                zone.ability
            )
        })?;
    let escape = ability
        .zone
        .as_ref()
        .and_then(|spec| spec.escape.clone())
        .ok_or_else(|| {
            anyhow!(
                "`{}` has no `zone.escape`; `{id}` cannot be escaped",
                zone.ability
            )
        })?;
    let creature_index = state
        .find_index(creature_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    let creature = state.combatants[creature_index].name.clone();
    let has_condition = state.combatants[creature_index]
        .conditions
        .iter()
        .any(|active| active.condition.eq_ignore_ascii_case(&escape.condition));
    if !has_condition {
        bail!(
            "`{creature}` does not have {}; there is nothing to escape",
            escape.condition
        );
    }
    ensure_can_act(state, creature_index)?;
    let Some(dc) = zone.dc else {
        bail!("`{id}` has no DC recorded; `{creature}` cannot attempt an escape");
    };
    let chosen_ability = match (escape.ability, escape.alt_ability) {
        (Some(primary), Some(alt)) => {
            let primary_mod = state.combatants[creature_index].ability_modifier(primary);
            let alt_mod = state.combatants[creature_index].ability_modifier(alt);
            if alt_mod > primary_mod {
                Some(alt)
            } else {
                Some(primary)
            }
        }
        (primary, _) => primary,
    };
    Ok(EscapePlan {
        zone_id: zone.id.clone(),
        zone_ability: zone.ability.clone(),
        creature_index,
        creature_name: creature,
        activation: escape.activation,
        condition: escape.condition,
        skill: escape.skill,
        escape_ability: chosen_ability,
        dc,
    })
}

/// Pays `escape.activation` and settles the data-driven check. Success removes
/// `escape.condition`; a failure keeps it and still spends the action. Uses a
/// `RemoveCondition` effect through the shared `Check` pipeline, so the log
/// keeps the existing check format and `--seed` replays stay byte-identical.
pub fn apply_escape_zone(
    state: &mut EncounterState,
    plan: &EscapePlan,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    spend_action(state, plan.creature_index, plan.activation, log)?;
    let check = CheckEffect {
        skill: plan.skill.clone(),
        ability: plan.escape_ability,
        // A placeholder: `apply_check_effect` uses `dc_override` first.
        dc: ExprValue::Number(i64::from(plan.dc)),
        who: CheckWho::Actor,
        on_success: vec![Effect::RemoveCondition(RemoveConditionEffect {
            condition: plan.condition.clone(),
            from: TargetRef::Target,
        })],
        on_fail: Vec::new(),
    };
    let context = EffectContext {
        actor: plan.creature_index,
        target: Some(plan.creature_index),
        source: None,
        attack: None,
        option: None,
        crit: false,
        damage_dealt: 0,
        damage_scale: 1.0,
        has_advantage: false,
        has_disadvantage: false,
        dc_override: Some(plan.dc),
    };
    apply_effects(state, &context, &[Effect::Check(check)], rng, log)
}

pub(super) fn expire_reason(zone: &ActiveZone) -> String {
    if zone.anchored {
        "duration".to_string()
    } else {
        "collapsed: not anchored".to_string()
    }
}

pub(super) fn zone_has_on_leave(state: &EncounterState, zone: &ActiveZone) -> bool {
    state
        .content
        .abilities
        .get(&zone.ability)
        .and_then(|ability| ability.zone.as_ref())
        .is_some_and(|spec| !spec.triggers.on_leave.is_empty())
}

/// DEC-B2-15: fires `on_leave` for `member`. `on_leave` only accepts effects
/// that cannot roll dice (enforced by `content check`), so it settles against a
/// fixed stand-in rng and never writes `fired`.
pub(in crate::engine) fn fire_on_leave(
    state: &mut EncounterState,
    zone: &ActiveZone,
    member: usize,
    log: &mut dyn LogSink,
) -> Result<()> {
    let Some(ability) = state.content.abilities.get(&zone.ability).cloned() else {
        return Ok(());
    };
    let Some(zone_spec) = ability.zone.as_ref() else {
        return Ok(());
    };
    if zone_spec.triggers.on_leave.is_empty() {
        return Ok(());
    }
    let scaled = scale_zone_effects(&ability, zone.cast_level, &zone_spec.triggers.on_leave);
    let actor = zone
        .source
        .as_deref()
        .and_then(|name| state.find_index(name).ok())
        .unwrap_or(member);
    let mut effect_source = EffectSource::from_ability(&ability, &BTreeMap::new());
    if let Some(level) = zone.cast_level {
        effect_source.slot_level = Some(level as i32);
    }
    let context = EffectContext {
        actor,
        target: Some(member),
        source: Some(effect_source),
        attack: None,
        option: None,
        crit: false,
        damage_dealt: 0,
        damage_scale: 1.0,
        has_advantage: false,
        has_disadvantage: false,
        dc_override: zone.dc,
    };
    let mut rng = seeded_rng(0);
    apply_effects(state, &context, &scaled, &mut rng, log)
}

/// Whether `ability.zone` has at least one scalable main damage/heal dice.
pub(in crate::engine) fn zone_has_scalable_main_dice(zone: &ZoneSpec) -> bool {
    let triggers = &zone.triggers;
    has_scalable_main_dice(&triggers.on_appear)
        || has_scalable_main_dice(&triggers.on_enter)
        || triggers
            .on_move
            .as_ref()
            .is_some_and(|on_move| has_scalable_main_dice(&on_move.effects))
        || has_scalable_main_dice(&triggers.on_turn_start)
        || has_scalable_main_dice(&triggers.on_turn_end)
        || triggers
            .on_turn_end_side
            .as_ref()
            .is_some_and(|side| has_scalable_main_dice(&side.effects))
        || has_scalable_main_dice(&triggers.on_end)
}

/// Replaces all main damage/heal dice instances in `effects` with `dice`.
pub(in crate::engine) fn replace_all_main_dice(effects: &[Effect], dice: &str) -> Vec<Effect> {
    effects
        .iter()
        .map(|effect| match effect {
            Effect::Attack(attack) if !attack.damage.is_empty() => {
                let mut attack = attack.clone();
                attack.damage[0].dice = ExprValue::Text(dice.to_string());
                Effect::Attack(attack)
            }
            Effect::Save(save) => {
                let mut save = save.clone();
                for inner in &mut save.on_fail {
                    if let Effect::Damage(damage) = inner {
                        damage.dice = ExprValue::Text(dice.to_string());
                        break;
                    }
                }
                Effect::Save(save)
            }
            Effect::Heal(heal) if heal.dice.is_some() => {
                let mut heal = heal.clone();
                heal.dice = Some(ExprValue::Text(dice.to_string()));
                Effect::Heal(heal)
            }
            Effect::TempHp(temp_hp) => {
                let mut temp_hp = temp_hp.clone();
                temp_hp.dice = ExprValue::Text(dice.to_string());
                Effect::TempHp(temp_hp)
            }
            Effect::Damage(damage) => {
                let mut damage = damage.clone();
                damage.dice = ExprValue::Text(dice.to_string());
                Effect::Damage(damage)
            }
            other => other.clone(),
        })
        .collect()
}

#[derive(Clone, Copy)]
pub(super) enum ZoneTurnPhase {
    Start,
    End,
}

pub(super) fn fire_turn_phase(
    state: &mut EncounterState,
    actor: usize,
    phase: ZoneTurnPhase,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if state.combatants[actor].dormant || state.combatants[actor].is_dead() {
        return Ok(());
    }
    let mut zone_ids: Vec<String> = state.zones.iter().map(|zone| zone.id.clone()).collect();
    zone_ids.sort();

    for zone_id in zone_ids {
        let Some(zone) = state.zones.iter().find(|z| z.id == zone_id).cloned() else {
            continue;
        };
        let Some(ability) = state.content.abilities.get(&zone.ability).cloned() else {
            continue;
        };
        let Some(zone_spec) = ability.zone.as_ref() else {
            continue;
        };
        match phase {
            ZoneTurnPhase::Start => {
                if zone_spec.triggers.on_turn_start.is_empty() {
                    continue;
                }
                let members = zone_members_by_id(state, &zone_id, log)?;
                if members.contains(&actor) && mark_fired_if_new(state, &zone_id, actor) {
                    apply_zone_turn_effects(
                        state,
                        actor,
                        &zone,
                        &ability,
                        &zone_spec.triggers.on_turn_start,
                        rng,
                        log,
                    )?;
                }
            }
            ZoneTurnPhase::End => {
                // `on_turn_end_side` settles after the ordinary `on_turn_end`
                // (DEC-B2-25). Both share the same `fired` key (DEC-B2-26).
                if !zone_spec.triggers.on_turn_end.is_empty() {
                    let members = zone_members_by_id(state, &zone_id, log)?;
                    if members.contains(&actor) && mark_fired_if_new(state, &zone_id, actor) {
                        apply_zone_turn_effects(
                            state,
                            actor,
                            &zone,
                            &ability,
                            &zone_spec.triggers.on_turn_end,
                            rng,
                            log,
                        )?;
                    }
                }
                if let Some(side_trigger) = &zone_spec.triggers.on_turn_end_side {
                    if !side_trigger.effects.is_empty() {
                        let members = wall_side_band_members(state, &zone, side_trigger.within_ft)?;
                        if members.contains(&actor) && mark_fired_if_new(state, &zone_id, actor) {
                            apply_zone_turn_effects(
                                state,
                                actor,
                                &zone,
                                &ability,
                                &side_trigger.effects,
                                rng,
                                log,
                            )?;
                        }
                    }
                }
            }
        }
    }

    Ok(())
}

/// Applies one zone turn-trigger list to `actor`.
pub(super) fn apply_zone_turn_effects(
    state: &mut EncounterState,
    actor: usize,
    zone: &ActiveZone,
    ability: &Ability,
    trigger_effects: &[Effect],
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let scaled = scale_zone_effects(ability, zone.cast_level, trigger_effects);
    let source_actor = zone
        .source
        .as_deref()
        .and_then(|name| state.find_index(name).ok())
        .unwrap_or(actor);
    let mut effect_source = EffectSource::from_ability(ability, &BTreeMap::new());
    if let Some(level) = zone.cast_level {
        effect_source.slot_level = Some(level as i32);
    }
    let context = EffectContext {
        actor: source_actor,
        target: Some(actor),
        source: Some(effect_source),
        attack: None,
        option: None,
        crit: false,
        damage_dealt: 0,
        damage_scale: 1.0,
        has_advantage: false,
        has_disadvantage: false,
        dc_override: zone.dc,
    };
    let _ = apply_zone_effects_and_drain_pool(state, &zone.id, &context, &scaled, rng, log)?;
    Ok(())
}

/// Applies `effects` for `zone_id`, subtracts any HP lost by `context.target`
/// from `damage_pool_remaining`, and removes the zone when the pool reaches 0.
/// Returns `true` if the zone was removed due to pool exhaustion.
pub(super) fn apply_zone_effects_and_drain_pool(
    state: &mut EncounterState,
    zone_id: &str,
    context: &EffectContext,
    effects: &[Effect],
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<bool> {
    let hp_before = context.target.map(|idx| state.combatants[idx].hp);
    apply_effects(state, context, effects, rng, log)?;
    let dealt = match (hp_before, context.target) {
        (Some(before), Some(idx)) => (before - state.combatants[idx].hp).max(0),
        _ => 0,
    };
    if dealt <= 0 {
        return Ok(false);
    }
    let exhausted = if let Some(zone) = state.zones.iter_mut().find(|z| z.id == zone_id) {
        if let Some(remaining) = zone.damage_pool_remaining.as_mut() {
            *remaining = (*remaining - dealt).max(0);
            *remaining == 0
        } else {
            false
        }
    } else {
        false
    };
    if exhausted {
        let _ = remove_zone(state, zone_id, "damage pool exhausted", log)?;
        return Ok(true);
    }
    Ok(false)
}

/// Whether `target_idx` is excluded because `zone` is `exclude_caster` and
/// `target_idx` is the caster, or because `zone` is `hostile_only` and
/// `target_idx` shares the same side as the zone's caster.
pub(super) fn is_hostile_excluded(
    state: &EncounterState,
    zone: &ActiveZone,
    target_idx: usize,
) -> bool {
    let Some(spec) = state
        .content
        .abilities
        .get(&zone.ability)
        .and_then(|ability| ability.zone.as_ref())
    else {
        return false;
    };
    if !spec.hostile_only && !spec.ally_only && !spec.exclude_caster {
        return false;
    }
    let Some(source_name) = zone.source.as_deref() else {
        return false;
    };
    let Ok(source_idx) = state.find_index(source_name) else {
        return false;
    };
    if spec.exclude_caster && source_idx == target_idx {
        return true;
    }
    if spec.hostile_only && state.combatants[source_idx].side == state.combatants[target_idx].side {
        return true;
    }
    spec.ally_only && state.combatants[source_idx].side != state.combatants[target_idx].side
}

pub(super) fn next_zone_id(state: &EncounterState, ability_id: &str) -> String {
    let base = format!("{ability_id}-{}", state.round);
    if !state.zones.iter().any(|zone| zone.id == base) {
        return base;
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}-{suffix}");
        if !state.zones.iter().any(|zone| zone.id == candidate) {
            return candidate;
        }
        suffix += 1;
    }
}

fn has_scalable_main_dice(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| match effect {
        Effect::Attack(attack) => !attack.damage.is_empty(),
        Effect::Save(save) => save
            .on_fail
            .iter()
            .any(|inner| matches!(inner, Effect::Damage(_))),
        Effect::Heal(heal) => heal.dice.is_some(),
        Effect::TempHp(_) => true,
        // A bare top-level damage (e.g. Wall of Fire's chosen-side tick) is a
        // main instance too (Z-23).
        Effect::Damage(_) => true,
        _ => false,
    })
}

pub(in crate::engine) fn scale_zone_effects(
    ability: &Ability,
    cast_level: Option<u32>,
    effects: &[Effect],
) -> Vec<Effect> {
    let dice = cast_level.and_then(|level| {
        ability
            .spell
            .as_ref()
            .and_then(|spell| spell.upcast.as_ref())
            .and_then(|upcast| upcast.dice_by_level.get(&(level as u8)))
            .map(String::as_str)
    });
    match dice {
        Some(dice) => replace_all_main_dice(effects, dice),
        None => effects.to_vec(),
    }
}

pub(super) fn mark_fired_if_new(state: &mut EncounterState, zone_id: &str, target: usize) -> bool {
    let target_name = state.combatants[target].name.clone();
    let key = (state.round, state.turn);
    let Some(zone) = state.zones.iter_mut().find(|zone| zone.id == zone_id) else {
        return false;
    };
    if zone.fired.get(&target_name).copied() == Some(key) {
        return false;
    }
    zone.fired.insert(target_name, key);
    true
}

pub(super) fn is_immune(zone: &ActiveZone, name: &str) -> bool {
    zone.immune
        .iter()
        .any(|exempt| exempt.eq_ignore_ascii_case(name))
}

/// Number of zones covering `position` that are harmful to `mover` (DEC-B2-19).
///
/// A zone is harmful when a trigger list carries `damage` / `save` /
/// `apply_condition` / `forced_move`, or when it is tagged `speed_halved` /
/// `difficult_terrain`. Zones `mover` is immune to do not count. Used only as a
/// tie-break by the AI; with no zones every position scores 0.
pub(crate) fn zone_threat_at(state: &EncounterState, position: &Position, mover: usize) -> u32 {
    let name = &state.combatants[mover].name;
    let z_ft = combatant_z_ft(state, mover);
    let mut threat = 0;
    for zone in &state.zones {
        if is_immune(zone, name)
            || is_hostile_excluded(state, zone, mover)
            || !zone_is_harmful(state, zone)
        {
            continue;
        }
        if position_in_zone_with_origin(state, zone, position, z_ft, Some(mover), None)
            .unwrap_or(false)
        {
            threat += 1;
        }
    }
    threat
}

fn zone_is_harmful(state: &EncounterState, zone: &ActiveZone) -> bool {
    if zone
        .tags
        .iter()
        .any(|tag| matches!(tag, ZoneTag::SpeedHalved | ZoneTag::DifficultTerrain))
    {
        return true;
    }
    let Some(spec) = state
        .content
        .abilities
        .get(&zone.ability)
        .and_then(|ability| ability.zone.as_ref())
    else {
        return false;
    };
    let harmful = |effects: &[Effect]| effects.iter().any(is_harmful_effect);
    harmful(&spec.triggers.on_appear)
        || harmful(&spec.triggers.on_enter)
        || spec
            .triggers
            .on_move
            .as_ref()
            .is_some_and(|on_move| harmful(&on_move.effects))
        || harmful(&spec.triggers.on_turn_start)
        || harmful(&spec.triggers.on_turn_end)
}

fn is_harmful_effect(effect: &Effect) -> bool {
    matches!(
        effect,
        Effect::Damage(_) | Effect::Save(_) | Effect::ApplyCondition(_) | Effect::ForcedMove(_)
    )
}
