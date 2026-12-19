use super::*;

pub(in crate::ai::tactics) fn execute_candidates(
    ai: &Ai,
    state: &mut EncounterState,
    actor: usize,
    candidates: &[CandidateEvaluation],
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<bool> {
    for candidate in candidates {
        if candidate.score <= 0.0 && candidate.kind != CandidateKind::Wait {
            continue;
        }
        if candidate.kind == CandidateKind::Wait {
            return Ok(true);
        }
        match validate_candidate(ai, state, actor, candidate) {
            Ok(()) => {}
            Err(reason) => {
                log.log(format_args!(
                    "tactical candidate skipped ({}): {reason}",
                    candidate.kind_label()
                ));
                continue;
            }
        }
        match execute_candidate(ai, state, actor, candidate, rng, log) {
            Ok(()) => return Ok(true),
            Err(error) => {
                log.log(format_args!(
                    "tactical candidate failed ({}): {error:#}; trying next",
                    candidate.kind_label()
                ));
            }
        }
    }
    Ok(false)
}

impl CandidateEvaluation {
    pub(in crate::ai::tactics) fn kind_label(&self) -> String {
        match &self.kind {
            CandidateKind::Action { action_id, .. } => action_id.clone(),
            CandidateKind::Move { purpose, .. } => format!("{purpose:?}"),
            CandidateKind::Interact { object_id, .. } => object_id.clone(),
            CandidateKind::Wait => "wait".to_string(),
        }
    }
}

pub(in crate::ai::tactics) fn validate_candidate(
    ai: &Ai,
    state: &EncounterState,
    actor: usize,
    candidate: &CandidateEvaluation,
) -> std::result::Result<(), String> {
    let plan = ai.plans.get(actor).ok_or("actor has no plan")?;
    match &candidate.kind {
        CandidateKind::Action { .. } => {
            if let Some(index) = candidate.action_index {
                let action = plan.actions.get(index).ok_or("action no longer exists")?;
                action_precondition(state, actor, plan, action)?;
                if !target_still_legal(state, actor, action, candidate.target_index) {
                    return Err("target is no longer observable/legal".to_string());
                }
                if let Some(waypoint) = &candidate.waypoint {
                    if !movement_legal(state, actor, &waypoint.position) {
                        return Err("approach path is no longer legal".to_string());
                    }
                    if !action_legal_at_state(
                        state,
                        action,
                        actor,
                        candidate.target_index,
                        &waypoint.position,
                    ) {
                        return Err("action is no longer legal at the waypoint".to_string());
                    }
                } else if !action_legal_at_state(
                    state,
                    action,
                    actor,
                    candidate.target_index,
                    &state.combatants[actor].position(),
                ) {
                    return Err("action is no longer legal".to_string());
                }
            } else if candidate.multiattack {
                if state.combatants[actor].action_used {
                    return Err("action already used".to_string());
                }
                let from = if let Some(waypoint) = &candidate.waypoint {
                    if !movement_legal(state, actor, &waypoint.position) {
                        return Err("multiattack approach path is no longer legal".to_string());
                    }
                    waypoint.position.clone()
                } else {
                    state.combatants[actor].position()
                };
                for action in &plan.multiattack {
                    if !action_legal_at_state(state, action, actor, candidate.target_index, &from) {
                        return Err("multiattack entry is no longer legal".to_string());
                    }
                    if !affordable(state, actor, action) {
                        return Err("multiattack entry is no longer affordable".to_string());
                    }
                }
            }
            Ok(())
        }
        CandidateKind::Move { to, .. } => {
            if movement_legal(state, actor, to) {
                Ok(())
            } else {
                Err("movement is no longer legal".to_string())
            }
        }
        CandidateKind::Interact { object_id, .. } => {
            if let Some(waypoint) = &candidate.waypoint {
                if !movement_legal(state, actor, &waypoint.position) {
                    return Err("interaction approach is no longer legal".to_string());
                }
            }
            let from = candidate
                .waypoint
                .as_ref()
                .map(|w| w.position.clone())
                .unwrap_or_else(|| state.combatants[actor].position());
            if interaction_legal(state, &from, object_id) {
                Ok(())
            } else {
                Err("scene object is no longer reachable".to_string())
            }
        }
        CandidateKind::Wait => Ok(()),
    }
}

pub(in crate::ai::tactics) fn action_precondition(
    state: &EncounterState,
    actor: usize,
    plan: &CombatantPlan,
    action: &PlannedAction,
) -> std::result::Result<(), String> {
    match effective_activation(state, actor, action) {
        Activation::Action if state.combatants[actor].action_used => {
            return Err("action already used".to_string())
        }
        Activation::Bonus if state.combatants[actor].bonus_action_used => {
            return Err("bonus action already used".to_string())
        }
        _ => {}
    }
    if action_blocked_by_silence(state, actor, action) {
        return Err("silenced (cannot cast verbal spell)".to_string());
    }
    if !affordable(state, actor, action) {
        return Err("resource not affordable".to_string());
    }
    if !is_sustaining(state, actor, action)
        && action.cost.is_some()
        && action.role == AiRole::Damage
        && plan.best_at_will_damage > 0.0
    {
        let threshold = plan
            .params
            .resource_threshold
            .unwrap_or(DEFAULT_RESOURCE_THRESHOLD);
        if action.raw_damage + 1.0e-9 < threshold * plan.best_at_will_damage {
            return Err("resource threshold".to_string());
        }
    }
    Ok(())
}

pub(in crate::ai::tactics) fn target_still_legal(
    state: &EncounterState,
    actor: usize,
    action: &PlannedAction,
    target: Option<usize>,
) -> bool {
    let Some(target) = target else {
        return true;
    };
    if target == actor || (action.target_type == TargetType::SelfTarget && !action.self_source_area)
    {
        return true;
    }
    if engine::actor_cannot_target_others(state, actor)
        || engine::is_untargetable(state, target)
        || sustain_target_immune(state, actor, action, target)
    {
        return false;
    }
    let combatant = &state.combatants[target];
    if combatant.dormant || combatant.is_dead() {
        return false;
    }
    if action.role == AiRole::Heal && combatant.hp <= 0 {
        // `heal_downed` is a profile gate applied during generation; a
        // target that went down after planning is still a valid rescue.
        return true;
    }
    if combatant.hp <= 0 {
        return false;
    }
    true
}

pub(in crate::ai::tactics) fn action_legal_at_state(
    state: &EncounterState,
    action: &PlannedAction,
    actor: usize,
    target: Option<usize>,
    from: &Position,
) -> bool {
    let Some(target) = target else {
        return true;
    };
    if target == actor || (action.target_type == TargetType::SelfTarget && !action.self_source_area)
    {
        return true;
    }
    if engine::actor_cannot_target_others(state, actor)
        || engine::is_untargetable(state, target)
        || action_blocked_by_barrier(state, actor, target, action)
        || sustain_target_immune(state, actor, action, target)
    {
        return false;
    }
    let to = state.combatants[target].position();
    if let Some(space) = state.space() {
        let spatial = engine::spatial_query_enabled(state);
        let feet = if spatial {
            engine::spatial_distance_from_position(state, actor, from, target)
                .or_else(|| space.distance(from, &to))
        } else {
            space.distance(from, &to)
        };
        let Some(feet) = feet else {
            return false;
        };
        let can_reach_melee = || {
            if spatial {
                engine::spatial_can_reach_from_position(state, actor, from, target, action.reach)
                    .unwrap_or_else(|| space.can_reach(from, &to, action.reach))
            } else {
                space.can_reach(from, &to, action.reach)
            }
        };
        let in_range = match action.attack_kind {
            Some(AttackKind::Melee) => can_reach_melee(),
            Some(AttackKind::Ranged) => action.attack_range.is_some_and(|[_, long]| feet <= long),
            Some(AttackKind::MeleeOrRanged) => {
                can_reach_melee() || action.attack_range.is_some_and(|[_, long]| feet <= long)
            }
            None => {
                let limit = if action.self_source_area && action.area_radius > 0 {
                    Some(action.area_radius)
                } else {
                    action.range
                };
                limit.is_none_or(|range| range <= 0 || feet <= range)
            }
        };
        if !in_range {
            return false;
        }
        if action.target_type != TargetType::Zone
            && space.cover(from, &to) == Cover::Total
            && !action_ignores_cover(action)
        {
            return false;
        }
    }
    true
}

pub(in crate::ai::tactics) fn execute_candidate(
    ai: &Ai,
    state: &mut EncounterState,
    actor: usize,
    candidate: &CandidateEvaluation,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if let Some(waypoint) = &candidate.waypoint {
        move_to(state, actor, &waypoint.position, rng, log)?;
    }
    match &candidate.kind {
        CandidateKind::Action { .. } => {
            if candidate.multiattack {
                let target = candidate
                    .target_index
                    .ok_or_else(|| anyhow::anyhow!("multiattack candidate has no target"))?;
                return engine::attack_at(
                    state,
                    actor,
                    target,
                    "",
                    &engine::AttackOptions {
                        multi: true,
                        ..engine::AttackOptions::default()
                    },
                    rng,
                    log,
                );
            }
            let index = candidate
                .action_index
                .ok_or_else(|| anyhow::anyhow!("action candidate has no action"))?;
            let plan = &ai.plans[actor];
            let action = &plan.actions[index];
            let target = candidate
                .target_index
                .ok_or_else(|| anyhow::anyhow!("action candidate has no target"))?;
            if !action_legal_at_state(
                state,
                action,
                actor,
                Some(target),
                &state.combatants[actor].position(),
            ) {
                bail!("`{}` is no longer legal at this position", action.id);
            }
            ai.execute(state, actor, action, target, candidate.option, rng, log)
        }
        CandidateKind::Move { to, .. } => move_to(state, actor, to, rng, log),
        CandidateKind::Interact { object_id, .. } => {
            if !interaction_legal(state, &state.combatants[actor].position(), object_id) {
                bail!("scene object `{object_id}` is no longer reachable");
            }
            let name = state.combatants[actor].name.clone();
            engine::interact(state, &name, object_id, None, rng, log)
        }
        CandidateKind::Wait => Ok(()),
    }
}

pub(in crate::ai::tactics) fn move_to(
    state: &mut EncounterState,
    actor: usize,
    position: &Position,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let target = match position {
        Position::Cell { x, y } => engine::MoveTarget::Cell(*x, *y),
        Position::Zone { zone } => engine::MoveTarget::Zone(zone.clone()),
    };
    engine::move_to_at(state, actor, &target, false, rng, log)
}

pub(in crate::ai::tactics) fn movement_legal(
    state: &EncounterState,
    actor: usize,
    position: &Position,
) -> bool {
    let Some(space) = state.space() else {
        return true;
    };
    let budget = state.combatants[actor].speed_left;
    if let Some(cost) = engine::spatial_route_cost(state, actor, position, budget) {
        return cost <= budget;
    }
    if engine::spatial_query_enabled(state) && space.mode() == SceneMode::Grid {
        return false;
    }
    let start = state.combatants[actor].position();
    let blocked: Vec<Position> = state
        .combatants
        .iter()
        .enumerate()
        .filter(|(index, combatant)| *index != actor && !combatant.is_dead())
        .map(|(_, combatant)| combatant.position())
        .collect();
    space
        .route_cost(&start, position, &blocked)
        .is_some_and(|cost| cost <= budget)
}

pub(in crate::ai::tactics) fn interaction_legal(
    state: &EncounterState,
    from: &Position,
    object_id: &str,
) -> bool {
    let Some(scene) = state.scene.as_deref() else {
        return false;
    };
    let Some(object) = scene
        .objects
        .iter()
        .find(|object| object.id.eq_ignore_ascii_case(object_id))
    else {
        return false;
    };
    if object.interact.is_none() {
        return false;
    }
    if scene.mode == SceneMode::Grid {
        let actor_zone = state.space().and_then(|space| space.zone_of(from));
        if actor_zone.as_deref() != Some(object.zone.as_str()) {
            return false;
        }
    }
    true
}

pub(in crate::ai::tactics) fn action_ignores_cover(action: &PlannedAction) -> bool {
    action.effects.iter().any(|effect| match effect {
        PlanEffect::Save { ignore_cover, .. } => *ignore_cover,
        _ => false,
    })
}

pub(in crate::ai::tactics) fn has_objective_effect(interact: &Interact) -> bool {
    fn effects_have(effects: &[Effect]) -> bool {
        effects.iter().any(|effect| match effect {
            Effect::ToggleTrigger(_) | Effect::Activate(_) => true,
            Effect::Choice(options) => options.iter().any(|option| effects_have(option)),
            _ => false,
        })
    }
    if let Some(effects) = &interact.effects {
        if effects_have(effects) {
            return true;
        }
    }
    if let Some(effects) = &interact.on_success {
        if effects_have(effects) {
            return true;
        }
    }
    if let Some(effects) = &interact.on_fail {
        if effects_have(effects) {
            return true;
        }
    }
    interact
        .options
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|option| {
            option.effects.as_deref().is_some_and(effects_have)
                || option.on_success.as_deref().is_some_and(effects_have)
                || option.on_fail.as_deref().is_some_and(effects_have)
        })
}

pub(in crate::ai::tactics) fn unsupported_effects(action: &PlannedAction) -> Option<String> {
    struct Support {
        supported: bool,
        unsupported: Vec<&'static str>,
    }
    fn walk(effects: &[Effect], support: &mut Support) {
        for effect in effects {
            match effect {
                Effect::Attack(effect) => {
                    support.supported = true;
                    walk(&effect.on_hit, support);
                    walk(&effect.on_miss, support);
                }
                Effect::Save(effect) => {
                    support.supported = true;
                    walk(&effect.on_fail, support);
                    walk(&effect.on_success, support);
                }
                Effect::Damage(_)
                | Effect::Heal(_)
                | Effect::TempHp(_)
                | Effect::Teleport(_)
                | Effect::ApplyCondition(_) => {
                    support.supported = true;
                }
                Effect::BasicAction(_) => support.supported = true,
                Effect::Choice(options) => {
                    for option in options {
                        walk(option, support);
                    }
                }
                Effect::RemoveCondition(_) => support.unsupported.push("remove_condition"),
                Effect::ForcedMove(_) => support.unsupported.push("forced_move"),
                Effect::Use(_) => support.unsupported.push("use"),
                Effect::Activate(_) => support.unsupported.push("activate"),
                Effect::Check(_) => support.unsupported.push("check"),
                Effect::Note(_) => support.unsupported.push("note"),
                Effect::ToggleTrigger(_) => support.unsupported.push("toggle_trigger"),
                Effect::InterruptSpell(_) => support.unsupported.push("interrupt_spell"),
                Effect::DispelMagic(_) => support.unsupported.push("dispel_magic"),
                Effect::AdjustExhaustion(_) => support.unsupported.push("adjust_exhaustion"),
                Effect::If(_) => support.unsupported.push("if"),
                Effect::Kill(_) => support.unsupported.push("kill"),
                Effect::Stabilize(_) => support.unsupported.push("stabilize"),
                Effect::GrantAction(_) => support.unsupported.push("grant_action"),
                Effect::ReduceDamage(_) => support.unsupported.push("reduce_damage"),
                Effect::GrantBonusDie(_) => support.unsupported.push("grant_bonus_die"),
            }
        }
    }
    let mut support = Support {
        supported: matches!(action.kind, PlannedKind::Attack(_)),
        unsupported: Vec::new(),
    };
    match &action.kind {
        PlannedKind::Attack(attack) => {
            walk(&attack.on_hit, &mut support);
        }
        PlannedKind::Ability(ability) => walk(&ability.ability.effects, &mut support),
    }
    if !support.supported {
        return Some(if support.unsupported.is_empty() {
            "no valued effect".to_string()
        } else {
            support.unsupported.join(", ")
        });
    }
    None
}

pub(in crate::ai::tactics) fn action_consistency(
    state: &EncounterState,
    actor: usize,
    action: &PlannedAction,
    target: usize,
    targeting: AiTargeting,
    profile: &BehaviourProfile,
    waypoint: Option<&Waypoint>,
) -> f64 {
    let mut value = target_preference(state, actor, target, targeting);
    if let Some(preference) = profile.range_preference {
        let ranged = action
            .attack_kind
            .is_some_and(|kind| kind != AttackKind::Melee)
            || (action.attack_kind.is_none() && action.range.is_some_and(|range| range > 5));
        value += match preference {
            RangePreference::Melee if !ranged => 0.5,
            RangePreference::Melee => -0.5,
            RangePreference::Ranged if ranged => 0.5,
            RangePreference::Ranged => -0.5,
            RangePreference::Any => 0.0,
        };
    }
    if !state.combatants[actor].opening_used && profile.opening.iter().any(|id| id == &action.id) {
        value += 2.0;
    }
    if profile.heal_downed && action.role == AiRole::Heal && state.combatants[target].hp <= 0 {
        value += 2.0;
    }
    if profile
        .target
        .avoid_conditions
        .iter()
        .any(|condition| state.combatants[target].has_condition(&state.content, condition))
    {
        value -= 4.0;
    }
    if let Some(waypoint) = waypoint {
        if let Some(zone) = profile.guard_zone.as_deref() {
            if waypoint.position.zone_id() != Some(zone) {
                value -= 3.0;
            }
        }
    }
    value
}

pub(in crate::ai::tactics) fn target_preference(
    state: &EncounterState,
    actor: usize,
    target: usize,
    targeting: AiTargeting,
) -> f64 {
    let space = state.space();
    let distance = distance(space.as_ref(), state, actor, target);
    match targeting {
        AiTargeting::Nearest => 1.0 / (1.0 + f64::from(distance) / 5.0),
        AiTargeting::LowestHp => 1.0 - f64::from(hp_percent(&state.combatants[target])) / 100.0,
        AiTargeting::HighestDamage => 0.5,
        AiTargeting::Random => 0.5,
    }
}

pub(in crate::ai::tactics) fn cover_value(
    state: &EncounterState,
    space: &crate::space::SpaceView<'_>,
    at: &Position,
    actor: usize,
) -> f64 {
    (0..state.combatants.len())
        .filter(|&index| {
            state.combatants[index].side != state.combatants[actor].side
                && !state.combatants[index].dormant
                && !state.combatants[index].is_dead()
                && state.combatants[index].hp > 0
        })
        .map(
            |index| match space.cover(&state.combatants[index].position(), at) {
                Cover::None => 0.0,
                Cover::Half => 1.0,
                Cover::ThreeQuarters => 2.0,
                Cover::Total => 3.0,
            },
        )
        .fold(0.0, f64::max)
}

pub(in crate::ai::tactics) fn allies_near(
    state: &EncounterState,
    actor: usize,
    target: usize,
) -> usize {
    state
        .combatants
        .iter()
        .enumerate()
        .filter(|(index, combatant)| {
            *index != actor
                && combatant.side == state.combatants[actor].side
                && !combatant.dormant
                && !combatant.is_dead()
                && distance(state.space().as_ref(), state, *index, target) <= 5
        })
        .count()
}

pub(in crate::ai::tactics) fn is_unaware(state: &EncounterState, index: usize) -> bool {
    state.combatants[index].conditions.iter().any(|active| {
        state
            .content
            .conditions
            .get(&active.condition)
            .is_some_and(|definition| definition.flags.contains(&ConditionFlag::Unaware))
    })
}

pub(in crate::ai::tactics) fn neighbour_positions(
    space: &crate::space::SpaceView<'_>,
    position: &Position,
) -> Vec<Position> {
    if let Some((x, y)) = position.cell_coords() {
        NEIGHBOURS
            .iter()
            .map(|(dx, dy)| Position::cell(x + dx, y + dy))
            .filter(|position| space.contains(position))
            .collect()
    } else {
        Vec::new()
    }
}

pub(in crate::ai::tactics) fn toward_positions(
    space: &crate::space::SpaceView<'_>,
    from: &Position,
    to: &Position,
    blocked: &[Position],
    budget: i32,
) -> Vec<Position> {
    let (Some((x, y)), Some((tx, ty))) = (from.cell_coords(), to.cell_coords()) else {
        return Vec::new();
    };
    let max_steps = (budget / 5).max(1);
    let dx = (tx - x).signum();
    let dy = (ty - y).signum();
    let distance = (tx - x).abs().max((ty - y).abs());
    if distance <= 1 {
        return Vec::new();
    }
    let step = max_steps.min(distance - 1);
    let mut out = Vec::new();
    let direct = Position::cell(x + dx * step, y + dy * step);
    if space.contains(&direct) && !blocked.contains(&direct) {
        out.push(direct);
    } else {
        for s in (1..step).rev() {
            let cand = Position::cell(x + dx * s, y + dy * s);
            if space.contains(&cand) && !blocked.contains(&cand) {
                out.push(cand);
                break;
            }
        }
    }
    // Oblique flank approaches around cover pillars or intervening blockers.
    let flanks: &[(i32, i32)] = if dx != 0 && dy == 0 {
        &[(dx, -1), (dx, 1)]
    } else if dy != 0 && dx == 0 {
        &[(-1, dy), (1, dy)]
    } else {
        &[(dx, 0), (0, dy)]
    };
    for &(fx, fy) in flanks {
        let cand = Position::cell(x + fx * step.min(2), y + fy * step.min(2));
        if space.contains(&cand) && !blocked.contains(&cand) && !out.contains(&cand) {
            out.push(cand);
        }
    }
    out
}

pub(in crate::ai::tactics) fn zone_of_position(
    space: &crate::space::SpaceView<'_>,
    position: &Position,
) -> Option<String> {
    match position {
        Position::Zone { zone } => Some(zone.clone()),
        Position::Cell { .. } => space.zone_of(position),
    }
}

pub(in crate::ai::tactics) fn same_zone(
    state: &EncounterState,
    space: &crate::space::SpaceView<'_>,
    actor: usize,
    zone: &str,
) -> bool {
    space
        .zone_of(&state.combatants[actor].position())
        .as_deref()
        == Some(zone)
}

pub(in crate::ai::tactics) const NEIGHBOURS: [(i32, i32); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];
