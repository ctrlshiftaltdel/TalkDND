use super::*;

pub(super) fn approach_score(
    keep: i32,
    range_pref: Option<RangePreference>,
    min_enemy: i32,
    distance_target: i32,
    desired_distance: i32,
) -> f64 {
    if keep > 0 && matches!(range_pref, Some(RangePreference::Ranged)) && min_enemy < keep {
        return f64::from(min_enemy.min(keep + 10)) * 10.0 - f64::from(distance_target) * 0.05;
    }
    if desired_distance > 5 {
        if distance_target > desired_distance {
            -f64::from(distance_target - desired_distance) * 10.0 - f64::from(min_enemy) * 0.05
        } else if distance_target < keep.max(5) && keep > 0 {
            f64::from(min_enemy.min(keep + 10)) * 10.0 - f64::from(distance_target) * 0.05
        } else {
            1000.0
                - (f64::from(distance_target - desired_distance)).abs()
                - f64::from(min_enemy) * 0.01
        }
    } else if distance_target <= 5 {
        1000.0 - f64::from(min_enemy)
    } else {
        -f64::from(distance_target) * 10.0 - f64::from(min_enemy) * 0.05
    }
}

pub(super) fn action_distance(action: &PlannedAction) -> i32 {
    match action.attack_kind {
        Some(AttackKind::Melee) => action.reach.max(5),
        Some(AttackKind::Ranged) => action
            .attack_range
            .map(|[normal, _]| normal)
            .unwrap_or(30)
            .max(5),
        Some(AttackKind::MeleeOrRanged) => action
            .attack_range
            .map(|[normal, _]| normal)
            .unwrap_or(action.reach)
            .max(5),
        None => action.range.unwrap_or(5).max(5),
    }
}

pub(super) fn build_plan(state: &EncounterState, actor: usize) -> CombatantPlan {
    let combatant = &state.combatants[actor];
    let params = merged_params(&state.content, &combatant.ai);
    let tags = combatant.creature.tags.clone().unwrap_or_default();
    let mut actions = Vec::new();
    if let Some(attacks) = &combatant.creature.attacks {
        for attack in attacks {
            actions.push(planned_attack(state, actor, attack));
        }
    }
    let mut entries = Vec::new();
    if let Some(actions_list) = &combatant.creature.actions {
        entries.extend(actions_list.iter());
    }
    if let Some(features) = &combatant.creature.features {
        entries.extend(features.iter());
    }
    for entry in entries {
        let Ok(resolved) = state.content.resolve_ability(entry) else {
            continue;
        };
        let ability = &resolved.ability;
        if matches!(
            ability.activation,
            Activation::Passive | Activation::Reaction | Activation::Legendary | Activation::Lair
        ) {
            continue;
        }
        let role = ability
            .ai
            .as_ref()
            .map(|ai| ai.role)
            .unwrap_or(AiRole::None);
        let slot_level = ability.slot_level;
        let attack_mod = None;
        let effects = build_effects(
            state,
            actor,
            &ability.effects,
            &resolved.params,
            slot_level,
            attack_mod,
            &ability.tags,
        );
        let raw_damage = raw_effect_damage(&effects);
        actions.push(PlannedAction {
            id: ability.id.clone(),
            kind: PlannedKind::Ability(Box::new(resolved.clone())),
            role,
            activation: ability.activation,
            cost: ability.cost.clone(),
            range: ability.range,
            target_type: ability
                .target
                .as_ref()
                .map(|target| target.target_type)
                .unwrap_or(TargetType::SelfTarget),
            target_side: ability.target.as_ref().and_then(|target| target.side),
            target_count: ability
                .target
                .as_ref()
                .and_then(|target| target.count)
                .unwrap_or(1),
            area_radius: ability.area.as_ref().map(|area| area.radius).unwrap_or(0),
            self_source_area: engine::is_self_source_area(ability),
            effects,
            damage_parts: Vec::new(),
            on_hit: Vec::new(),
            on_miss: Vec::new(),
            reach: 5,
            attack_range: None,
            attack_kind: None,
            to_hit: 0,
            tags: ability.tags.clone(),
            slot_level,
            raw_damage,
            is_spell: ability.spell.is_some()
                || ability.tags.iter().any(|t| t.eq_ignore_ascii_case("spell")),
            spell_verbal: ability.spell.as_ref().is_some_and(|s| s.components.verbal),
            spell_base_level: ability
                .spell
                .as_ref()
                .map(|s| s.level)
                .or_else(|| ability.slot_level.map(|l| l.max(0) as u8)),
            sustained_activation: ability.sustained_action.as_ref().map(|s| s.activation),
            sustained_immune_on_save_success: ability
                .sustained_action
                .as_ref()
                .is_some_and(|s| s.immune_on_save_success),
        });
    }
    let multiattack = combatant
        .creature
        .multiattack
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter_map(|id| {
            actions
                .iter()
                .find(|action| action.id.eq_ignore_ascii_case(id))
                .cloned()
                .or_else(|| {
                    combatant
                        .creature
                        .attacks
                        .as_deref()
                        .unwrap_or(&[])
                        .iter()
                        .find(|attack| attack.id.eq_ignore_ascii_case(id))
                        .map(|attack| planned_attack(state, actor, attack))
                })
        })
        .collect::<Vec<_>>();
    let best_at_will_damage = actions
        .iter()
        .filter(|action| {
            action.activation == Activation::Action
                && action.role == AiRole::Damage
                && action.cost.is_none()
        })
        .map(|action| action.raw_damage)
        .fold(0.0, f64::max);
    let threat = actions
        .iter()
        .map(|action| action.raw_damage)
        .fold(0.0, f64::max)
        .max(1.0);
    let _ = tags;
    CombatantPlan {
        opening: params.opening.clone().unwrap_or_default(),
        params,
        actions,
        multiattack,
        best_at_will_damage,
        threat,
        monster: combatant.kind() == crate::content::schema::CreatureKind::Monster,
    }
}

pub(super) fn planned_attack(
    state: &EncounterState,
    actor: usize,
    attack: &Attack,
) -> PlannedAction {
    let attack_mod = attack
        .ability
        .map(|ability| state.combatants[actor].creature.ability_modifier(ability));
    let params = BTreeMap::new();
    let damage_parts = attack
        .damage
        .iter()
        .map(|part| {
            plan_damage(
                state,
                actor,
                &part.dice,
                &part.damage_type,
                1,
                &params,
                attack_mod,
                None,
            )
        })
        .collect();
    let on_hit = build_effects(state, actor, &attack.on_hit, &params, None, attack_mod, &[]);
    let raw_damage = attack
        .damage
        .iter()
        .map(|part| {
            plan_damage(
                state,
                actor,
                &part.dice,
                &part.damage_type,
                1,
                &params,
                attack_mod,
                None,
            )
            .average
        })
        .sum::<f64>()
        + raw_effect_damage(&on_hit);
    PlannedAction {
        id: attack.id.clone(),
        kind: PlannedKind::Attack(Box::new(attack.clone())),
        role: AiRole::Damage,
        activation: Activation::Action,
        cost: attack.cost.clone(),
        range: attack.range.map(|range| range[1]),
        target_type: TargetType::Creature,
        target_side: Some(TargetSide::Enemy),
        target_count: 1,
        area_radius: 0,
        self_source_area: false,
        effects: Vec::new(),
        damage_parts,
        on_hit,
        on_miss: Vec::new(),
        reach: attack.reach.unwrap_or(5),
        attack_range: attack.range,
        attack_kind: Some(attack.kind),
        to_hit: engine::evaluate_for_actor(
            state,
            actor,
            &attack.to_hit.clone().unwrap_or(ExprValue::Number(0)),
            &BTreeMap::new(),
            attack_mod,
            None,
        )
        .map(|expression| expression.modifier)
        .unwrap_or(0),
        tags: Vec::new(),
        slot_level: None,
        raw_damage,
        is_spell: false,
        spell_verbal: false,
        spell_base_level: None,
        sustained_activation: None,
        sustained_immune_on_save_success: false,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn plan_damage(
    state: &EncounterState,
    actor: usize,
    value: &ExprValue,
    damage_type: &crate::content::schema::DamageType,
    repeat: u32,
    params: &BTreeMap<String, ExprValue>,
    attack_mod: Option<i32>,
    slot_level: Option<i32>,
) -> PlanDamage {
    let expression =
        engine::evaluate_for_actor(state, actor, value, params, attack_mod, slot_level).ok();
    let (average, dice_average) = expression
        .as_ref()
        .map(|expression| {
            let dice: f64 = expression
                .terms
                .iter()
                .map(|&(count, sides)| f64::from(count) * (f64::from(sides) + 1.0) / 2.0)
                .sum();
            (expression.average(), dice)
        })
        .unwrap_or((0.0, 0.0));
    PlanDamage {
        average,
        dice_average,
        repeat,
        dtype: DType::new(damage_type.as_str()),
    }
}

pub(super) fn build_effects(
    state: &EncounterState,
    actor: usize,
    effects: &[Effect],
    params: &BTreeMap<String, ExprValue>,
    slot_level: Option<i32>,
    attack_mod: Option<i32>,
    tags: &[String],
) -> Vec<PlanEffect> {
    effects
        .iter()
        .map(|effect| build_effect(state, actor, effect, params, slot_level, attack_mod, tags))
        .collect()
}

pub(super) fn build_effect(
    state: &EncounterState,
    actor: usize,
    effect: &Effect,
    params: &BTreeMap<String, ExprValue>,
    slot_level: Option<i32>,
    attack_mod: Option<i32>,
    tags: &[String],
) -> PlanEffect {
    match effect {
        Effect::Attack(effect) => PlanEffect::Attack {
            effect: Box::new(effect.clone()),
            damages: effect
                .damage
                .iter()
                .map(|part| {
                    plan_damage(
                        state,
                        actor,
                        &part.dice,
                        &part.damage_type,
                        1,
                        params,
                        attack_mod,
                        slot_level,
                    )
                })
                .collect(),
            on_hit: build_effects(
                state,
                actor,
                &effect.on_hit,
                params,
                slot_level,
                attack_mod,
                tags,
            ),
            on_miss: build_effects(
                state,
                actor,
                &effect.on_miss,
                params,
                slot_level,
                attack_mod,
                tags,
            ),
            tags: tags.to_vec(),
            params: params.clone(),
            slot_level,
            range: None,
            to_hit: engine::evaluate_for_actor(
                state,
                actor,
                &effect.to_hit,
                params,
                attack_mod,
                slot_level,
            )
            .map(|expression| expression.modifier)
            .unwrap_or(0),
        },
        Effect::Save(effect) => {
            let dc = engine::average_expression(
                state, actor, &effect.dc, params, attack_mod, slot_level,
            )
            .unwrap_or(10.0) as i32;
            PlanEffect::Save {
                ability: effect.ability,
                dc,
                half: effect.half,
                ignore_cover: effect.ignore_cover,
                on_fail: build_effects(
                    state,
                    actor,
                    &effect.on_fail,
                    params,
                    slot_level,
                    attack_mod,
                    tags,
                ),
                on_success: build_effects(
                    state,
                    actor,
                    &effect.on_success,
                    params,
                    slot_level,
                    attack_mod,
                    tags,
                ),
            }
        }
        Effect::Damage(effect) => PlanEffect::Damage(plan_damage(
            state,
            actor,
            &effect.dice,
            &effect.damage_type,
            effect.repeat,
            params,
            attack_mod,
            slot_level,
        )),
        Effect::Heal(effect) => PlanEffect::Heal(
            effect
                .dice
                .as_ref()
                .and_then(|dice| {
                    engine::average_expression(state, actor, dice, params, attack_mod, slot_level)
                        .ok()
                })
                .unwrap_or(0.0),
        ),
        Effect::TempHp(effect) => PlanEffect::TempHp(
            engine::average_expression(state, actor, &effect.dice, params, attack_mod, slot_level)
                .unwrap_or(0.0),
        ),
        Effect::Teleport(effect) => PlanEffect::Teleport {
            range_ft: effect.range,
            require_sight: effect.require_sight,
        },
        Effect::ApplyCondition(effect) => PlanEffect::Condition {
            condition: effect.condition.clone(),
            on_self: effect.to == TargetRef::SelfTarget,
            value: condition_value(&state.content, &effect.condition),
        },
        Effect::Choice(options) => PlanEffect::Choice(
            options
                .iter()
                .map(|option| {
                    build_effects(state, actor, option, params, slot_level, attack_mod, tags)
                })
                .collect(),
        ),
        Effect::BasicAction(action) => PlanEffect::BasicAction(*action),
        _ => PlanEffect::Other,
    }
}

pub(super) fn raw_effect_damage(effects: &[PlanEffect]) -> f64 {
    effects
        .iter()
        .map(|effect| match effect {
            PlanEffect::Attack {
                damages,
                on_hit,
                on_miss,
                ..
            } => {
                damages.iter().map(|part| part.average).sum::<f64>()
                    + raw_effect_damage(on_hit) * 0.8
                    + raw_effect_damage(on_miss) * 0.2
            }
            PlanEffect::Save {
                on_fail,
                on_success,
                ..
            } => raw_effect_damage(on_fail) * 0.7 + raw_effect_damage(on_success) * 0.3,
            PlanEffect::Damage(part) => part.average * f64::from(part.repeat.max(1)),
            PlanEffect::Choice(options) => options
                .iter()
                .map(|option| raw_effect_damage(option))
                .fold(0.0, f64::max),
            _ => 0.0,
        })
        .sum()
}

pub(super) fn merged_params(
    content: &ContentRegistry,
    assignment: &Option<AiAssignment>,
) -> AiParams {
    let mut params = AiParams::default();
    let Some(assignment) = assignment else {
        return params;
    };
    if let Some(template) = content.ai_templates.get(&assignment.template) {
        params = merge_params(&params, &template.params);
    }
    if let Some(overrides) = &assignment.params {
        params = merge_params(&params, overrides);
    }
    params
}

pub(super) fn merge_params(base: &AiParams, overrides: &AiParams) -> AiParams {
    AiParams {
        targeting: overrides.targeting.or(base.targeting),
        range_pref: overrides.range_pref.or(base.range_pref),
        keep_distance: overrides.keep_distance.or(base.keep_distance),
        self_heal_below_pct: overrides.self_heal_below_pct.or(base.self_heal_below_pct),
        heal_ally_below_pct: overrides.heal_ally_below_pct.or(base.heal_ally_below_pct),
        heal_downed: overrides.heal_downed.or(base.heal_downed),
        resource_threshold: overrides.resource_threshold.or(base.resource_threshold),
        flee_below_pct: overrides.flee_below_pct.or(base.flee_below_pct),
        flee_zone: overrides
            .flee_zone
            .clone()
            .or_else(|| base.flee_zone.clone()),
        guard_zone: overrides
            .guard_zone
            .clone()
            .or_else(|| base.guard_zone.clone()),
        leash: overrides.leash.or(base.leash),
        attack_downed: overrides.attack_downed.or(base.attack_downed),
        opening: overrides.opening.clone().or_else(|| base.opening.clone()),
        avoid_targets_with: overrides
            .avoid_targets_with
            .clone()
            .or_else(|| base.avoid_targets_with.clone()),
    }
}

pub(super) fn condition_value(content: &ContentRegistry, id: &str) -> f64 {
    let Some(definition) = content.conditions.get(id) else {
        return 0.2;
    };
    condition_def_value(definition)
}

pub(super) fn condition_def_value(definition: &ConditionDef) -> f64 {
    use crate::content::schema::{ConditionFlag, ModifierApplies, ModifierEffect};
    let mut value: f64 = 0.0;
    for flag in &definition.flags {
        value += match flag {
            ConditionFlag::Incapacitated => 1.2,
            ConditionFlag::SpeedZero => 0.5,
            ConditionFlag::NoReactions => 0.25,
            ConditionFlag::NoBonusActions => 0.15,
            ConditionFlag::NoOpportunityAttacks => 0.2,
            ConditionFlag::NoOpportunityAttacksAgainst => 0.15,
            ConditionFlag::StandUpHalfSpeed => 0.1,
            ConditionFlag::Unaware => 0.35,
            ConditionFlag::SpeedHalved => 0.25,
        };
    }
    for modifier in &definition.modifiers {
        match (modifier.applies, modifier.effect) {
            (ModifierApplies::AttackRoll, ModifierEffect::Disadvantage) => value += 0.35,
            (ModifierApplies::AttackRoll, ModifierEffect::Penalty) => value += 0.25,
            (ModifierApplies::IncomingAttack, ModifierEffect::Advantage) => value += 0.3,
            (ModifierApplies::IncomingAttack, ModifierEffect::Disadvantage) => value += 0.3,
            (ModifierApplies::IncomingAttack, ModifierEffect::AutoCrit) => value += 0.3,
            (ModifierApplies::Save, ModifierEffect::AutoFail) => value += 0.45,
            (ModifierApplies::Save, ModifierEffect::Disadvantage) => value += 0.2,
            (ModifierApplies::Save, ModifierEffect::Penalty) => value += 0.2,
            (ModifierApplies::Ac, ModifierEffect::Bonus | ModifierEffect::Penalty) => value += 0.12,
            (ModifierApplies::DamageTaken, ModifierEffect::Resistance) => value += 0.2,
            (ModifierApplies::DamageTaken, ModifierEffect::Vulnerability) => value += 0.2,
            (ModifierApplies::Speed, ModifierEffect::Bonus | ModifierEffect::Penalty) => {
                value += 0.2
            }
            _ => {}
        }
    }
    if definition.targeting.untargetable {
        value += 0.8;
    }
    if definition.targeting.cannot_target_others {
        value += 0.7;
    }
    if definition.targeting.blocks_verbal_spells {
        value += 0.4;
    }
    if definition.defense.prevent_drop_to_zero {
        value += 0.45;
    }
    if definition.defense.mirror_duplicates.is_some() {
        value += 0.35;
    }
    if definition.defense.share_damage_with_source {
        value += 0.35;
    }
    if definition.movement.fly_speed_ft.is_some() {
        value += 0.3;
    }
    value.clamp(0.0, 1.6)
}

pub(super) fn is_sustaining(state: &EncounterState, actor: usize, action: &PlannedAction) -> bool {
    if action.sustained_activation.is_none() {
        return false;
    }
    let actor_name = &state.combatants[actor].name;
    state
        .concentration
        .get(actor_name)
        .and_then(|conc| conc.ability.as_deref())
        .is_some_and(|ability| ability == action.id)
}

pub(super) fn effective_activation(
    state: &EncounterState,
    actor: usize,
    action: &PlannedAction,
) -> Activation {
    if is_sustaining(state, actor, action) {
        action.sustained_activation.unwrap_or(action.activation)
    } else {
        action.activation
    }
}

pub(super) fn sustain_target_immune(
    state: &EncounterState,
    actor: usize,
    action: &PlannedAction,
    target: usize,
) -> bool {
    if !action.sustained_immune_on_save_success || !is_sustaining(state, actor, action) {
        return false;
    }
    let actor_name = &state.combatants[actor].name;
    let target_name = &state.combatants[target].name;
    state.concentration.get(actor_name).is_some_and(|conc| {
        conc.immune_targets
            .iter()
            .any(|immune| immune.eq_ignore_ascii_case(target_name))
    })
}

pub(super) fn action_blocked_by_silence(
    state: &EncounterState,
    actor: usize,
    action: &PlannedAction,
) -> bool {
    action.spell_verbal
        && !is_sustaining(state, actor, action)
        && engine::actor_is_silenced(state, actor)
}

pub(super) fn action_blocked_by_barrier(
    state: &EncounterState,
    actor: usize,
    target: usize,
    action: &PlannedAction,
) -> bool {
    if !action.is_spell || target == actor {
        return false;
    }
    action.spell_base_level.is_some_and(|level| {
        engine::spell_blocked_by_barrier(state, actor, target, level).is_some()
    })
}

pub(super) fn teleport_spec(action: &PlannedAction) -> Option<(i32, bool)> {
    fn walk(effects: &[PlanEffect]) -> Option<(i32, bool)> {
        for effect in effects {
            match effect {
                PlanEffect::Teleport {
                    range_ft,
                    require_sight,
                } => return Some((*range_ft, *require_sight)),
                PlanEffect::Choice(options) => {
                    for option in options {
                        if let Some(spec) = walk(option) {
                            return Some(spec);
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }
    walk(&action.effects)
}

pub(super) fn choose_teleport_destination(
    state: &EncounterState,
    actor: usize,
    range_ft: i32,
    require_sight: bool,
) -> Option<Position> {
    let space = state.space()?;
    let start = state.combatants[actor].position();
    let blocked: Vec<Position> = state
        .combatants
        .iter()
        .enumerate()
        .filter(|(index, combatant)| *index != actor && !combatant.is_dead())
        .map(|(_, combatant)| combatant.position())
        .collect();
    let blocking_cells = if state.zones.is_empty() {
        std::collections::BTreeSet::new()
    } else {
        engine::teleport_blocked_cells(state, actor)
    };
    let hostiles: Vec<Position> = state
        .combatants
        .iter()
        .enumerate()
        .filter(|(index, combatant)| {
            *index != actor
                && combatant.side != state.combatants[actor].side
                && !combatant.dormant
                && !combatant.is_dead()
                && combatant.hp > 0
        })
        .map(|(_, combatant)| combatant.position())
        .collect();
    let current_min = hostiles
        .iter()
        .filter_map(|enemy| space.distance(&start, enemy))
        .min()
        .unwrap_or(9999);
    let owned;
    let positions: &[Position] = match space.positions_slice() {
        Some(positions) => positions,
        None => {
            owned = space.all_positions();
            &owned
        }
    };
    positions
        .iter()
        .filter(|pos| **pos != start && !blocked.contains(pos))
        .filter(|pos| match pos {
            Position::Cell { x, y } => {
                if blocking_cells.contains(&(*x, *y)) {
                    return false;
                }
                if let crate::space::SpaceView::Grid(grid) = &space {
                    grid.map()
                        .cell_at(*x, *y)
                        .is_some_and(|cell| !cell.wall && !cell.height_ft.is_some_and(|h| h > 0))
                } else {
                    true
                }
            }
            Position::Zone { .. } => true,
        })
        .filter(|pos| {
            space
                .distance(&start, pos)
                .is_some_and(|d| d > 0 && d <= range_ft)
        })
        .filter(|pos| {
            !require_sight || space.cover(&start, pos) != crate::content::schema::Cover::Total
        })
        .filter_map(|pos| {
            let min_enemy = hostiles
                .iter()
                .filter_map(|enemy| space.distance(pos, enemy))
                .min()
                .unwrap_or(9999);
            if min_enemy <= current_min {
                return None;
            }
            let threat = if state.zones.is_empty() {
                0
            } else {
                engine::zone_threat_at(state, pos, actor)
            };
            Some((min_enemy, std::cmp::Reverse(threat), pos.clone()))
        })
        .max_by_key(|(dist, rev_threat, _)| (*dist, *rev_threat))
        .map(|(_, _, pos)| pos)
}

pub(super) fn affordable(state: &EncounterState, actor: usize, action: &PlannedAction) -> bool {
    if is_sustaining(state, actor, action) {
        return true;
    }
    let Some(cost) = &action.cost else {
        return true;
    };
    state.combatants[actor]
        .resources
        .get(&cost.resource)
        .is_some_and(|resource| resource.current >= cost.amount as i32)
}

pub(super) fn action_in_range(
    state: &EncounterState,
    actor: usize,
    action: &PlannedAction,
    target: usize,
) -> bool {
    if (action.target_type == TargetType::SelfTarget && !action.self_source_area) || target == actor
    {
        return true;
    }
    let Some(space) = state.space() else {
        return true;
    };
    let spatial = engine::spatial_query_enabled(state);
    let from = state.combatants[actor].position_ref();
    let to = state.combatants[target].position_ref();
    let (from, to) = (from.as_ref(), to.as_ref());
    let distance = if spatial {
        engine::spatial_body_distance(state, actor, target).or_else(|| space.distance(from, to))
    } else {
        space.distance(from, to)
    };
    let Some(distance) = distance else {
        return false;
    };
    let can_reach_melee = || {
        if spatial {
            engine::spatial_can_reach(state, actor, target, action.reach)
                .unwrap_or_else(|| space.can_reach(from, to, action.reach))
        } else {
            space.can_reach(from, to, action.reach)
        }
    };
    match action.attack_kind {
        Some(AttackKind::Melee) => can_reach_melee(),
        Some(AttackKind::Ranged) => action
            .attack_range
            .is_some_and(|[_, long]| distance <= long),
        Some(AttackKind::MeleeOrRanged) => {
            can_reach_melee()
                || action
                    .attack_range
                    .is_some_and(|[_, long]| distance <= long)
        }
        None => {
            let limit = if action.self_source_area && action.area_radius > 0 {
                Some(action.area_radius)
            } else {
                action.range
            };
            limit.is_none_or(|range| range <= 0 || distance <= range)
        }
    }
}

pub(super) fn hit_chance(to_hit: i32, ac: i32, advantage: bool, disadvantage: bool) -> f64 {
    let need = f64::from(ac - to_hit);
    let single = ((21.0 - need).clamp(0.0, 20.0)) / 20.0;
    match (advantage, disadvantage) {
        (true, false) => 1.0 - (1.0 - single) * (1.0 - single),
        (false, true) => single * single,
        _ => single,
    }
}

pub(super) fn hp_percent(combatant: &crate::state::CombatantState) -> i32 {
    if combatant.max_hp <= 0 {
        return 0;
    }
    (combatant.hp.max(0) * 100) / combatant.max_hp
}

pub(super) fn distance(
    space: Option<&crate::space::SpaceView<'_>>,
    state: &EncounterState,
    a: usize,
    b: usize,
) -> i32 {
    if engine::spatial_query_enabled(state) {
        if let Some(feet) = engine::spatial_body_distance(state, a, b) {
            return feet;
        }
    }
    space
        .and_then(|space| {
            let from = state.combatants[a].position_ref();
            let to = state.combatants[b].position_ref();
            space.distance(from.as_ref(), to.as_ref())
        })
        .unwrap_or(9999)
}

pub(super) fn nearest_hostile_distance(state: &EncounterState, actor: usize) -> i32 {
    let Some(space) = state.space() else {
        return 9999;
    };
    state
        .combatants
        .iter()
        .enumerate()
        .filter(|(index, combatant)| {
            *index != actor
                && combatant.side != state.combatants[actor].side
                && !combatant.dormant
                && !combatant.is_dead()
                && combatant.hp > 0
        })
        .map(|(index, _)| distance(Some(&space), state, actor, index))
        .min()
        .unwrap_or(9999)
}

pub(super) fn zone_position(space: &crate::space::SpaceView<'_>, zone: &str) -> Option<Position> {
    if !space.has_zone(zone) {
        return None;
    }
    match space.mode() {
        crate::content::schema::SceneMode::Zones => Some(Position::Zone {
            zone: zone.to_string(),
        }),
        crate::content::schema::SceneMode::Grid => space.zone_positions(zone).first().cloned(),
    }
}

pub(super) fn option_for_basic_action(
    action: &PlannedAction,
    wanted: BasicAction,
) -> Option<usize> {
    fn contains(effects: &[PlanEffect], wanted: BasicAction) -> bool {
        effects.iter().any(|effect| match effect {
            PlanEffect::BasicAction(action) => *action == wanted,
            PlanEffect::Choice(options) => options.iter().any(|option| contains(option, wanted)),
            _ => false,
        })
    }
    for (index, effect) in action.effects.iter().enumerate() {
        let _ = index;
        if contains(std::slice::from_ref(effect), wanted) {
            if let PlanEffect::Choice(options) = effect {
                for (option_index, option) in options.iter().enumerate() {
                    if contains(option, wanted) {
                        return Some(option_index + 1);
                    }
                }
            }
            return None;
        }
    }
    None
}

pub(super) fn best_option(
    _state: &EncounterState,
    _actor: usize,
    action: &PlannedAction,
    _target: usize,
) -> Option<usize> {
    for effect in &action.effects {
        if let PlanEffect::Choice(options) = effect {
            if options.is_empty() {
                return None;
            }
            return Some(1);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// P6 tactical utility planner
// ---------------------------------------------------------------------------
//
// The planner underlies the default `AiStrategy::Search` and `AiStrategy::Utility`,
// while the legacy heuristic remains explicitly selectable and acts as the
// execution fallback when no tactical candidate can execute. Everything below
// is private except the structures the tests and P7 need to inspect.
