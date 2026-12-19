use super::*;

pub(in crate::ai::tactics) fn is_retreat_candidate(candidate: &CandidateEvaluation) -> bool {
    match &candidate.kind {
        CandidateKind::Move {
            purpose: MovePurpose::Retreat,
            ..
        } => true,
        CandidateKind::Action { role, .. } => *role == AiRole::Defense,
        _ => false,
    }
}

pub(in crate::ai::tactics) fn is_defense_candidate(candidate: &CandidateEvaluation) -> bool {
    matches!(
        &candidate.kind,
        CandidateKind::Action {
            role: AiRole::Defense,
            ..
        }
    )
}

pub(in crate::ai::tactics) fn defense_option(action: &PlannedAction) -> Option<usize> {
    if action.role != AiRole::Defense {
        return None;
    }
    option_for_basic_action(action, BasicAction::Disengage)
        .or_else(|| option_for_basic_action(action, BasicAction::Dash))
}

pub(in crate::ai::tactics) fn is_bonus_support(
    ai: &Ai,
    state: &EncounterState,
    actor: usize,
    candidate: &CandidateEvaluation,
) -> bool {
    let Some(index) = candidate.action_index else {
        return false;
    };
    let Some(action) = ai.plans[actor].actions.get(index) else {
        return false;
    };
    if action.role == AiRole::Defense && !is_threatened(state, actor) {
        return false;
    }
    effective_activation(state, actor, action) == Activation::Bonus
        && matches!(
            action.role,
            AiRole::SelfHeal | AiRole::Defense | AiRole::Buff
        )
        && candidate.score > 0.0
}

pub(in crate::ai::tactics) fn is_threatened(state: &EncounterState, actor: usize) -> bool {
    hp_percent(&state.combatants[actor]) < 60
        || state.space().is_some_and(|space| {
            state
                .combatants
                .iter()
                .enumerate()
                .any(|(index, combatant)| {
                    index != actor
                        && combatant.side != state.combatants[actor].side
                        && !combatant.dormant
                        && !combatant.is_dead()
                        && !is_unaware(state, index)
                        && combatant.hp > 0
                        && space
                            .distance(&state.combatants[actor].position(), &combatant.position())
                            .is_some_and(|distance| distance <= 5)
                })
        })
}

pub(in crate::ai::tactics) fn zone_threat_delta(
    state: &EncounterState,
    actor: usize,
    from: &Position,
    to: &Position,
) -> (f64, f64) {
    if state.zones.is_empty() {
        return (0.0, 0.0);
    }
    let from_threat = engine::zone_threat_at(state, from, actor);
    let to_threat = engine::zone_threat_at(state, to, actor);
    let penalty = f64::from(to_threat.saturating_sub(from_threat)) * 0.5;
    let relief = f64::from(from_threat.saturating_sub(to_threat)) * 0.5;
    (penalty, relief)
}

pub(in crate::ai::tactics) fn can_act(state: &EncounterState, actor: usize) -> bool {
    let combatant = &state.combatants[actor];
    !combatant.dormant
        && !combatant.is_dead()
        && combatant.hp > 0
        && !combatant.is_dying()
        && !engine::has_condition_flag(state, actor, ConditionFlag::Incapacitated)
}

/// Builds the behaviour/target profile for one actor.
pub(in crate::ai::tactics) fn build_profile(
    state: &EncounterState,
    actor: usize,
    plan: &CombatantPlan,
) -> BehaviourProfile {
    let params = &plan.params;
    let guard_zone = params.guard_zone.clone();
    let fleeing = params.flee_below_pct.is_some_and(|threshold| {
        threshold > 0 && hp_percent(&state.combatants[actor]) <= threshold
    }) || engine::is_morale_broken(state, actor);
    let ally_in_guard = guard_zone.as_deref().is_some_and(|zone| {
        state
            .combatants
            .iter()
            .enumerate()
            .any(|(index, combatant)| {
                index != actor
                    && combatant.side == state.combatants[actor].side
                    && !combatant.is_dead()
                    && combatant.zone == zone
            })
    });
    let healing =
        params.heal_ally_below_pct.unwrap_or(0) > 0 || params.heal_downed.unwrap_or(false);
    let controller = plan
        .actions
        .iter()
        .any(|action| action.role == AiRole::Control);
    let skirmisher = plan
        .actions
        .iter()
        .any(|action| action.role == AiRole::Defense)
        || params.range_pref == Some(RangePreference::Ranged);
    let role = if fleeing {
        BehaviourRole::Retreat
    } else if guard_zone.is_some() && ally_in_guard {
        BehaviourRole::Escort
    } else if guard_zone.is_some() {
        BehaviourRole::Guardian
    } else if healing {
        BehaviourRole::Support
    } else if controller {
        BehaviourRole::Controller
    } else if skirmisher {
        BehaviourRole::Skirmisher
    } else {
        BehaviourRole::Striker
    };
    BehaviourProfile {
        role,
        target: TargetProfile {
            targeting: params.targeting.unwrap_or(AiTargeting::Nearest),
            avoid_conditions: params.avoid_targets_with.clone().unwrap_or_default(),
            attack_downed: params.attack_downed.unwrap_or(false),
        },
        guard_zone,
        flee_zone: params.flee_zone.clone(),
        leash: params.leash,
        range_preference: params.range_pref,
        keep_distance: params.keep_distance,
        heal_ally_below_pct: params.heal_ally_below_pct,
        heal_downed: params.heal_downed.unwrap_or(false),
        self_heal_below_pct: params.self_heal_below_pct,
        flee_below_pct: params.flee_below_pct,
        resource_threshold: params
            .resource_threshold
            .unwrap_or(DEFAULT_RESOURCE_THRESHOLD),
        opening: params.opening.clone().unwrap_or_default(),
    }
}

pub(in crate::ai::tactics) struct Planner<'a> {
    pub(in crate::ai::tactics) ai: &'a Ai,
    pub(in crate::ai::tactics) state: &'a EncounterState,
    pub(in crate::ai::tactics) actor: usize,
    pub(in crate::ai::tactics) plan: &'a CombatantPlan,
    pub(in crate::ai::tactics) profile: BehaviourProfile,
    pub(in crate::ai::tactics) weights: UtilityWeights,
    pub(in crate::ai::tactics) waypoints: Vec<Waypoint>,
    pub(in crate::ai::tactics) candidates: Vec<CandidateEvaluation>,
    pub(in crate::ai::tactics) rejected: Vec<RejectedCandidate>,
}

impl<'a> Planner<'a> {
    pub(in crate::ai::tactics) fn new(
        ai: &'a Ai,
        state: &'a EncounterState,
        actor: usize,
        plan: &'a CombatantPlan,
    ) -> Self {
        Self {
            ai,
            state,
            actor,
            plan,
            profile: build_profile(state, actor, plan),
            weights: UtilityWeights::DEFAULT,
            waypoints: Vec::new(),
            candidates: Vec::new(),
            rejected: Vec::new(),
        }
    }

    pub(in crate::ai::tactics) fn build(mut self) -> TacticalPlan {
        self.collect_waypoints();
        self.generate_actions();
        self.generate_multiattack();
        self.generate_interactions();
        self.generate_moves();
        self.generate_wait();
        self.candidates.sort_by(|left, right| {
            right
                .score
                .total_cmp(&left.score)
                .then_with(|| left.sort_key().cmp(&right.sort_key()))
        });
        let selected_index = self
            .candidates
            .iter()
            .position(|candidate| candidate.score > 0.0 || candidate.kind == CandidateKind::Wait);
        TacticalPlan {
            actor: self.actor,
            profile: self.profile,
            candidates: self.candidates,
            rejected: self.rejected,
            selected_index,
        }
    }

    fn fleeing(&self) -> bool {
        self.profile.flee_below_pct.is_some_and(|threshold| {
            threshold > 0 && hp_percent(&self.state.combatants[self.actor]) <= threshold
        }) || engine::is_morale_broken(self.state, self.actor)
    }

    fn current_position(&self) -> Position {
        self.state.combatants[self.actor].position()
    }

    fn blocked_positions(&self) -> Vec<Position> {
        self.state
            .combatants
            .iter()
            .enumerate()
            .filter(|(index, combatant)| *index != self.actor && !combatant.is_dead())
            .map(|(_, combatant)| combatant.position())
            .collect()
    }

    fn observable_enemies(&self) -> Vec<usize> {
        if engine::actor_cannot_target_others(self.state, self.actor) {
            return Vec::new();
        }
        (0..self.state.combatants.len())
            .filter(|&index| {
                index != self.actor
                    && self.state.combatants[index].side != self.state.combatants[self.actor].side
                    && !self.state.combatants[index].dormant
                    && !self.state.combatants[index].is_dead()
                    && !engine::is_untargetable(self.state, index)
                    && (self.state.combatants[index].hp > 0
                        || (self.profile.target.attack_downed && self.plan.monster))
                    && !is_unaware(self.state, index)
            })
            .collect()
    }

    fn observable_allies(&self) -> Vec<usize> {
        if engine::actor_cannot_target_others(self.state, self.actor) {
            return Vec::new();
        }
        (0..self.state.combatants.len())
            .filter(|&index| {
                index != self.actor
                    && self.state.combatants[index].side == self.state.combatants[self.actor].side
                    && !self.state.combatants[index].dormant
                    && !self.state.combatants[index].is_dead()
                    && !engine::is_untargetable(self.state, index)
            })
            .collect()
    }

    fn collect_waypoints(&mut self) {
        let Some(space) = self.state.space() else {
            return;
        };
        let start = self.current_position();
        let blocked = self.blocked_positions();
        let budget = self.state.combatants[self.actor].speed_left;
        let mut anchors: Vec<(Position, MovePurpose)> =
            vec![(start.clone(), MovePurpose::Reposition)];

        if let Some(zone) = self.profile.guard_zone.as_deref() {
            if let Some(position) = zone_position(&space, zone) {
                anchors.push((position, MovePurpose::HoldPoint));
            }
        }
        if self.fleeing() {
            if let Some(position) = self
                .profile
                .flee_zone
                .as_deref()
                .and_then(|zone| zone_position(&space, zone))
            {
                anchors.push((position, MovePurpose::Retreat));
            } else if let Some(position) = self.away_position(&space, &start, &blocked, budget) {
                anchors.push((position, MovePurpose::Retreat));
            }
        }

        for object in self.objective_objects() {
            if let Some(position) = zone_position(&space, &object.zone) {
                anchors.push((position, MovePurpose::Objective));
            }
        }

        let airborne = self.state.combatants[self.actor]
            .vertical_state()
            .altitude_ft
            > 0;
        if !airborne {
            if let Some(position) = self.cover_position(&space, &start, budget) {
                anchors.push((position, MovePurpose::Cover));
            }
        }
        let wants_kite = self.profile.range_preference == Some(RangePreference::Ranged)
            || self.profile.keep_distance.unwrap_or(0) > 0;
        if !airborne
            && wants_kite
            && !self.fleeing()
            && self.nearest_observable_enemy_distance()
                < self.profile.keep_distance.unwrap_or(25).max(20)
        {
            if let Some(position) = self.away_position(&space, &start, &blocked, budget) {
                anchors.push((position, MovePurpose::Reposition));
            }
        }

        let enemies = self.observable_enemies();
        for &enemy in enemies.iter().take(3) {
            let position = self.state.combatants[enemy].position();
            for anchor in neighbour_positions(&space, &position) {
                anchors.push((anchor, MovePurpose::Approach));
            }
        }
        if let Some(&enemy) = enemies.first() {
            let target = self.state.combatants[enemy].position();
            for position in toward_positions(&space, &start, &target, &blocked, budget) {
                anchors.push((position, MovePurpose::Approach));
            }
        }

        for &ally in self.observable_allies().iter().take(2) {
            let position = self.state.combatants[ally].position();
            for anchor in neighbour_positions(&space, &position) {
                anchors.push((anchor, MovePurpose::Escort));
            }
        }

        let spatial_route = engine::spatial_route_query(self.state, self.actor);
        let mut seen: Vec<Position> = Vec::new();
        for (position, purpose) in anchors {
            if self.waypoints.len() >= MAX_MOVEMENT_CANDIDATES {
                break;
            }
            if seen.contains(&position) {
                continue;
            }
            seen.push(position.clone());
            let cost = if position == start {
                Some(0)
            } else if let Some(query) = spatial_route.as_ref() {
                query.cost_within(&position, budget)
            } else {
                space
                    .route_cost(&start, &position, &blocked)
                    .filter(|&cost| cost <= budget)
            };
            let Some(cost) = cost else {
                continue;
            };
            self.waypoints.push(Waypoint {
                position,
                cost,
                purpose,
            });
        }
    }

    fn away_position(
        &self,
        space: &crate::space::SpaceView<'_>,
        start: &Position,
        blocked: &[Position],
        budget: i32,
    ) -> Option<Position> {
        let enemy = self
            .observable_enemies()
            .into_iter()
            .min_by_key(|&index| distance(Some(space), self.state, self.actor, index))?;
        let enemy_position = self.state.combatants[enemy].position();
        match (start, &enemy_position) {
            (Position::Zone { zone }, _) => {
                let scene = self.state.scene.as_deref()?;
                scene
                    .zones
                    .iter()
                    .filter(|candidate| candidate.id != *zone)
                    .filter_map(|candidate| {
                        let position = Position::Zone {
                            zone: candidate.id.clone(),
                        };
                        space
                            .distance(start, &position)
                            .map(|distance| (distance, position))
                    })
                    .max_by_key(|(distance, _)| *distance)
                    .map(|(_, position)| position)
            }
            (Position::Cell { x, y }, Position::Cell { x: ex, y: ey }) => {
                let max_steps = (budget / 5).max(1);
                let dx = (x - ex).signum();
                let dy = (y - ey).signum();
                let mut dirs = vec![(dx, dy)];
                if dx != 0 && dy == 0 {
                    dirs.push((dx, -1));
                    dirs.push((dx, 1));
                    dirs.push((0, -1));
                    dirs.push((0, 1));
                } else if dy != 0 && dx == 0 {
                    dirs.push((-1, dy));
                    dirs.push((1, dy));
                    dirs.push((-1, 0));
                    dirs.push((1, 0));
                } else if dx != 0 && dy != 0 {
                    dirs.push((dx, 0));
                    dirs.push((0, dy));
                }
                let start_dist = space.distance(start, &enemy_position).unwrap_or(0);
                let mut best: Option<(i32, Position)> = None;
                for (ddx, ddy) in dirs {
                    for step in (1..=max_steps).rev() {
                        let candidate = Position::cell(x + ddx * step, y + ddy * step);
                        if !space.contains(&candidate) || blocked.contains(&candidate) {
                            continue;
                        }
                        let Some(cost) = space.route_cost(start, &candidate, blocked) else {
                            continue;
                        };
                        if cost > budget {
                            continue;
                        }
                        let dist = space.distance(&candidate, &enemy_position).unwrap_or(0);
                        if dist > start_dist
                            && best.as_ref().is_none_or(|(best_dist, _)| dist > *best_dist)
                        {
                            best = Some((dist, candidate));
                            break;
                        }
                    }
                }
                best.map(|(_, pos)| pos)
            }
            _ => None,
        }
    }

    fn cover_position(
        &self,
        space: &crate::space::SpaceView<'_>,
        start: &Position,
        budget: i32,
    ) -> Option<Position> {
        let (x, y) = start.cell_coords()?;
        let scene = self.state.scene.as_deref()?;
        let grid = GridMap::parse(scene)?;
        let current_cover = cover_value(self.state, space, start, self.actor);
        let blocked = self.blocked_positions();
        let max_steps = (budget / 5).clamp(1, 3);
        let mut best: Option<(f64, i32, Position)> = None;
        for dy in -max_steps..=max_steps {
            for dx in -max_steps..=max_steps {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (nx, ny) = (x + dx, y + dy);
                if grid.cell_at(nx, ny).is_none() {
                    continue;
                }
                let position = Position::cell(nx, ny);
                if blocked.contains(&position) {
                    continue;
                }
                let candidate_cover = cover_value(self.state, space, &position, self.actor);
                if candidate_cover <= current_cover {
                    continue;
                }
                let cost = if let Some(query) = engine::spatial_route_query(self.state, self.actor)
                {
                    query.cost_within(&position, budget)
                } else {
                    space
                        .route_cost(start, &position, &blocked)
                        .filter(|&cost| cost <= budget)
                };
                let Some(cost) = cost else {
                    continue;
                };
                let better = best.as_ref().is_none_or(|(best_cover, best_cost, _)| {
                    candidate_cover > *best_cover
                        || ((candidate_cover - *best_cover).abs() < 1.0e-9 && cost < *best_cost)
                });
                if better {
                    best = Some((candidate_cover, cost, position));
                }
            }
        }
        if let Some((_, _, position)) = best {
            return Some(position);
        }
        for (dx, dy) in NEIGHBOURS {
            let (nx, ny) = (x + dx, y + dy);
            let Some(cell) = grid.cell_at(nx, ny) else {
                continue;
            };
            if cell.cover != Cover::None {
                let position = Position::cell(nx, ny);
                if space
                    .route_cost(start, &position, &blocked)
                    .is_some_and(|cost| cost <= budget)
                {
                    return Some(position);
                }
            }
        }
        None
    }

    fn objective_objects(&self) -> Vec<crate::content::schema::SceneObject> {
        self.state
            .scene
            .as_deref()
            .map(|scene| {
                scene
                    .objects
                    .iter()
                    .filter(|object| object.interact.as_ref().is_some_and(has_objective_effect))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn generate_actions(&mut self) {
        for (index, action) in self.plan.actions.iter().enumerate() {
            if self.candidates.len() >= MAX_CANDIDATES {
                break;
            }
            if matches!(
                action.activation,
                Activation::Passive
                    | Activation::Reaction
                    | Activation::Legendary
                    | Activation::Lair
            ) {
                continue;
            }
            if action.role == AiRole::None {
                self.reject(
                    &action.id,
                    None,
                    "unsupported AI role (no valuation)".to_string(),
                );
                continue;
            }
            if let Some(reason) = unsupported_effects(action) {
                self.reject(&action.id, None, format!("unsupported effect: {reason}"));
                continue;
            }
            let targets = self.targets_for(action);
            if targets.is_empty() {
                self.reject(
                    &action.id,
                    None,
                    "no observable target for this action".to_string(),
                );
                continue;
            }
            for target in targets {
                if self.candidates.len() >= MAX_CANDIDATES {
                    break;
                }
                if !self.target_allowed(action, target) {
                    continue;
                }
                self.add_action_candidate(index, action, target);
            }
        }
    }

    fn generate_multiattack(&mut self) {
        if self.plan.multiattack.is_empty()
            || self.state.combatants[self.actor].action_used
            || self.candidates.len() >= MAX_CANDIDATES
        {
            return;
        }
        let start = self.current_position();
        let enemies = self.observable_enemies();
        for target in enemies {
            if self.candidates.len() >= MAX_CANDIDATES {
                break;
            }
            if self.multiattack_rejection_at(target, &start).is_none() {
                let terms = self.multiattack_terms(target, None);
                let score = terms.score(&self.weights);
                if score > 0.0 {
                    self.candidates.push(CandidateEvaluation {
                        kind: CandidateKind::Action {
                            action_id: "multiattack".to_string(),
                            target: Some(self.name(target)),
                            role: AiRole::Damage,
                            approach: None,
                        },
                        terms,
                        score,
                        action_index: None,
                        target_index: Some(target),
                        option: None,
                        waypoint: None,
                        multiattack: true,
                    });
                }
                continue;
            }
            let mut approaches: Vec<Waypoint> = Vec::new();
            for waypoint in &self.waypoints {
                if waypoint.position == start {
                    continue;
                }
                if self
                    .multiattack_rejection_at(target, &waypoint.position)
                    .is_none()
                {
                    approaches.push(waypoint.clone());
                    if self.state.zones.is_empty() && approaches.len() >= 2 {
                        break;
                    }
                }
            }
            if !self.state.zones.is_empty() {
                approaches
                    .sort_by_key(|wp| engine::zone_threat_at(self.state, &wp.position, self.actor));
                approaches.truncate(2);
            }
            if approaches.is_empty() {
                if let Some(reason) = self.multiattack_rejection_at(target, &start) {
                    self.reject("multiattack", Some(self.name(target)), reason);
                }
                continue;
            }
            for waypoint in approaches {
                let terms = self.multiattack_terms(target, Some(&waypoint));
                let score = terms.score(&self.weights);
                if score <= 0.0 {
                    continue;
                }
                self.candidates.push(CandidateEvaluation {
                    kind: CandidateKind::Action {
                        action_id: "multiattack".to_string(),
                        target: Some(self.name(target)),
                        role: AiRole::Damage,
                        approach: Some(waypoint.position.clone()),
                    },
                    terms,
                    score,
                    action_index: None,
                    target_index: Some(target),
                    option: None,
                    waypoint: Some(waypoint),
                    multiattack: true,
                });
            }
        }
    }

    fn generate_interactions(&mut self) {
        let Some(scene) = self.state.scene.as_deref() else {
            return;
        };
        let space = self.state.space();
        for object in &scene.objects {
            if self.candidates.len() >= MAX_CANDIDATES {
                break;
            }
            let Some(interact) = object.interact.as_ref() else {
                if object.manual.is_some() {
                    self.reject(
                        &object.id,
                        None,
                        "manual scene interaction is not valued".to_string(),
                    );
                }
                continue;
            };
            if !has_objective_effect(interact) {
                self.reject(
                    &object.id,
                    None,
                    "interaction has no valued objective effect".to_string(),
                );
                continue;
            }
            let mut waypoint = None;
            let mut legal = match &space {
                Some(space) => same_zone(self.state, space, self.actor, object.zone.as_str()),
                None => true,
            };
            if !legal {
                if let Some(space) = space.as_ref() {
                    waypoint = self
                        .waypoints
                        .iter()
                        .find(|waypoint| {
                            zone_of_position(space, &waypoint.position).as_deref()
                                == Some(object.zone.as_str())
                        })
                        .cloned();
                    legal = waypoint.is_some();
                }
            }
            if !legal {
                self.reject(
                    &object.id,
                    None,
                    format!("no reachable approach to object zone `{}`", object.zone),
                );
                continue;
            }
            let urgency = self.objective_urgency(&object.zone);
            let mut terms = UtilityTerms {
                objective_progress: 1.0 + urgency,
                behaviour_consistency: 0.8,
                ..UtilityTerms::default()
            };
            if let Some(waypoint) = &waypoint {
                terms.movement_cost = f64::from(waypoint.cost.max(0)) / 5.0;
            }
            let kind = CandidateKind::Interact {
                object_id: object.id.clone(),
                approach: waypoint.as_ref().map(|waypoint| waypoint.position.clone()),
            };
            self.candidates.push(CandidateEvaluation {
                kind,
                terms,
                score: terms.score(&self.weights),
                action_index: None,
                target_index: None,
                option: None,
                waypoint,
                multiattack: false,
            });
        }
    }

    fn generate_moves(&mut self) {
        let Some(space) = self.state.space() else {
            return;
        };
        let start = self.current_position();
        let current_cover = cover_value(self.state, &space, &start, self.actor);
        let current_threat = self.threat_at(&space, &start);
        let provokes_oa = !self.fleeing()
            && self.nearest_observable_enemy_distance() <= 5
            && !engine::has_condition_flag(
                self.state,
                self.actor,
                ConditionFlag::NoOpportunityAttacksAgainst,
            );
        let has_offensive_action = self.candidates.iter().any(|candidate| {
            matches!(
                candidate.kind,
                CandidateKind::Action {
                    role: AiRole::Damage | AiRole::Control,
                    ..
                }
            ) && candidate.score > 0.0
        });
        for waypoint in self.waypoints.clone() {
            if self.candidates.len() >= MAX_CANDIDATES {
                break;
            }
            if waypoint.cost == 0 && waypoint.purpose == MovePurpose::Reposition {
                continue;
            }
            let cover = cover_value(self.state, &space, &waypoint.position, self.actor);
            let threat = self.threat_at(&space, &waypoint.position);
            let retreat = waypoint.purpose == MovePurpose::Retreat;
            let oa_penalty = if provokes_oa && waypoint.position != start {
                1.5
            } else {
                0.0
            };
            let closing_gap = !has_offensive_action
                && waypoint.purpose == MovePurpose::Approach
                && self.profile.range_preference != Some(RangePreference::Ranged)
                && self.nearest_observable_enemy_distance() > 5;
            let (zone_penalty, zone_relief) =
                zone_threat_delta(self.state, self.actor, &start, &waypoint.position);
            let terms = UtilityTerms {
                objective_progress: match waypoint.purpose {
                    MovePurpose::HoldPoint => 0.8,
                    MovePurpose::Retreat => 1.0,
                    MovePurpose::Objective => 0.7,
                    MovePurpose::Cover => 0.25,
                    MovePurpose::Escort => 0.15,
                    MovePurpose::Approach if closing_gap => 0.75,
                    MovePurpose::Approach => 0.15,
                    MovePurpose::Reposition => 0.05,
                },
                cover_positioning: (cover - current_cover).clamp(-3.0, 3.0),
                cooperation: self.ally_support_value(&space, &waypoint.position),
                ally_risk_reduction: if retreat {
                    (current_threat - threat).max(0.0) + zone_relief
                } else {
                    zone_relief
                },
                retreat_alert_cost: if retreat {
                    self.retreat_alert_cost(&space, &waypoint.position) + zone_penalty
                } else {
                    oa_penalty + zone_penalty
                },
                behaviour_consistency: self.move_consistency(&waypoint),
                movement_cost: f64::from(waypoint.cost.max(0)) / 5.0,
                ..UtilityTerms::default()
            };
            let kind = CandidateKind::Move {
                purpose: waypoint.purpose,
                to: waypoint.position.clone(),
            };
            self.candidates.push(CandidateEvaluation {
                kind,
                terms,
                score: terms.score(&self.weights),
                action_index: None,
                target_index: None,
                option: None,
                waypoint: Some(waypoint),
                multiattack: false,
            });
        }
    }

    fn generate_wait(&mut self) {
        let holding = self.profile.guard_zone.as_deref().is_some_and(|zone| {
            self.current_position().zone_id() == Some(zone)
                && self.nearest_observable_enemy_distance() > self.profile.leash.unwrap_or(i32::MAX)
        });
        let terms = UtilityTerms {
            objective_progress: if holding { 0.8 } else { 0.0 },
            behaviour_consistency: if holding { 1.0 } else { 0.0 },
            ..UtilityTerms::default()
        };
        self.candidates.push(CandidateEvaluation {
            kind: CandidateKind::Wait,
            terms,
            score: terms.score(&self.weights),
            action_index: None,
            target_index: None,
            option: None,
            waypoint: None,
            multiattack: false,
        });
    }

    fn targets_for(&self, action: &PlannedAction) -> Vec<usize> {
        if (action.target_type == TargetType::SelfTarget && !action.self_source_area)
            || action.role == AiRole::SelfHeal
        {
            return vec![self.actor];
        }
        let allies = if action.role == AiRole::Heal
            || action.role == AiRole::Buff
            || action.role == AiRole::Defense
            || action.target_side == Some(TargetSide::Ally)
        {
            self.support_targets(action)
        } else {
            Vec::new()
        };
        let enemies = if action.target_side == Some(TargetSide::Ally) {
            Vec::new()
        } else {
            self.observable_enemies()
        };
        match action.target_type {
            TargetType::Zone => {
                if action.target_side == Some(TargetSide::Ally) {
                    allies
                } else {
                    enemies
                }
            }
            TargetType::Creature | TargetType::SelfTarget => {
                let mut targets = if action.role == AiRole::Heal
                    || action.role == AiRole::Buff
                    || action.role == AiRole::Defense
                {
                    allies
                } else {
                    enemies
                };
                if matches!(action.role, AiRole::Buff | AiRole::Defense)
                    && action.target_side == Some(TargetSide::Ally)
                    && !targets.contains(&self.actor)
                {
                    targets.push(self.actor);
                }
                targets
            }
        }
    }

    fn support_targets(&self, action: &PlannedAction) -> Vec<usize> {
        let allies = self.observable_allies();
        if action.role == AiRole::Heal {
            return allies
                .into_iter()
                .filter(|&index| {
                    let hp = self.state.combatants[index].hp;
                    if hp <= 0 {
                        self.profile.heal_downed
                    } else {
                        let threshold = self.profile.heal_ally_below_pct.unwrap_or(100);
                        hp_percent(&self.state.combatants[index]) <= threshold
                    }
                })
                .collect();
        }
        allies
    }

    fn target_allowed(&self, action: &PlannedAction, target: usize) -> bool {
        if target == self.actor {
            return true;
        }
        if action.role == AiRole::Heal {
            let hp = self.state.combatants[target].hp;
            if hp <= 0 && !self.profile.heal_downed {
                return false;
            }
        }
        true
    }

    fn add_action_candidate(&mut self, action_index: usize, action: &PlannedAction, target: usize) {
        let start = self.current_position();
        if let Err(reason) = self.action_precondition(action) {
            self.reject(&action.id, Some(self.name(target)), reason);
            return;
        }
        let mut legal_here = false;
        if self.action_legal_at(action, target, &start) {
            legal_here = true;
            let terms = self.action_terms(action, target, None);
            let score = terms.score(&self.weights);
            if score > 0.0 {
                self.candidates.push(CandidateEvaluation {
                    kind: CandidateKind::Action {
                        action_id: action.id.clone(),
                        target: Some(self.name(target)),
                        role: action.role,
                        approach: None,
                    },
                    terms,
                    score,
                    action_index: Some(action_index),
                    target_index: Some(target),
                    option: defense_option(action),
                    waypoint: None,
                    multiattack: false,
                });
            }
            let ranged_reposition = matches!(action.role, AiRole::Damage | AiRole::Control)
                && action.target_type != TargetType::SelfTarget
                && (action.attack_kind == Some(AttackKind::Ranged)
                    || self.profile.range_preference == Some(RangePreference::Ranged));
            if !ranged_reposition {
                return;
            }
        }
        let mut approaches: Vec<Waypoint> = Vec::new();
        for waypoint in self.waypoints.iter() {
            if waypoint.position == start {
                continue;
            }
            if legal_here
                && !matches!(
                    waypoint.purpose,
                    MovePurpose::Cover | MovePurpose::Reposition
                )
            {
                continue;
            }
            if self.action_legal_at(action, target, &waypoint.position) {
                approaches.push(waypoint.clone());
                if self.state.zones.is_empty() && approaches.len() >= 2 {
                    break;
                }
            }
        }
        if !self.state.zones.is_empty() {
            approaches
                .sort_by_key(|wp| engine::zone_threat_at(self.state, &wp.position, self.actor));
            approaches.truncate(2);
        }
        if approaches.is_empty() {
            if !legal_here {
                self.reject(
                    &action.id,
                    Some(self.name(target)),
                    self.action_rejection(action, target, &start),
                );
            }
            return;
        }
        for waypoint in approaches {
            let terms = self.action_terms(action, target, Some(&waypoint));
            let score = terms.score(&self.weights);
            if score <= 0.0 {
                continue;
            }
            self.candidates.push(CandidateEvaluation {
                kind: CandidateKind::Action {
                    action_id: action.id.clone(),
                    target: Some(self.name(target)),
                    role: action.role,
                    approach: Some(waypoint.position.clone()),
                },
                terms,
                score,
                action_index: Some(action_index),
                target_index: Some(target),
                option: defense_option(action),
                waypoint: Some(waypoint),
                multiattack: false,
            });
        }
    }

    fn action_precondition(&self, action: &PlannedAction) -> std::result::Result<(), String> {
        action_precondition(self.state, self.actor, self.plan, action)
    }

    fn action_legal_at(&self, action: &PlannedAction, target: usize, from: &Position) -> bool {
        action_legal_at_state(self.state, action, self.actor, Some(target), from)
    }

    fn action_rejection(&self, action: &PlannedAction, target: usize, from: &Position) -> String {
        if !affordable(self.state, self.actor, action) {
            return "resource not affordable".to_string();
        }
        if !self.ai.resource_allows(self.state, self.plan, action) {
            return "resource threshold".to_string();
        }
        let to = self.state.combatants[target].position();
        if let Some(space) = self.state.space() {
            if let Some(feet) = space.distance(from, &to) {
                if action.target_type != TargetType::Zone && space.cover(from, &to) == Cover::Total
                {
                    return "total cover".to_string();
                }
                let limit = action
                    .attack_range
                    .map(|[_, long]| long)
                    .or(action.range)
                    .unwrap_or(action.reach);
                if feet > limit {
                    return "out of range".to_string();
                }
            }
        }
        "no legal approach".to_string()
    }

    fn action_terms(
        &self,
        action: &PlannedAction,
        target: usize,
        waypoint: Option<&Waypoint>,
    ) -> UtilityTerms {
        let mut terms = Self::terms_for_outcome(
            self.ai,
            self.state,
            self.actor,
            action,
            target,
            self.profile.target.targeting,
            &self.profile,
            waypoint,
            self.current_position(),
        );
        if action.role == AiRole::Defense && self.nearest_observable_enemy_distance() <= 5 {
            terms.ally_risk_reduction += 1.0;
        }
        terms
    }

    #[allow(clippy::too_many_arguments)]
    fn terms_for_outcome(
        ai: &Ai,
        state: &EncounterState,
        actor: usize,
        action: &PlannedAction,
        target: usize,
        targeting: AiTargeting,
        profile: &BehaviourProfile,
        waypoint: Option<&Waypoint>,
        current: Position,
    ) -> UtilityTerms {
        let outcome = ai.action_outcome(state, actor, action, target);
        let target_combatant = &state.combatants[target];
        let threat = ai.plans.get(target).map(|plan| plan.threat).unwrap_or(1.0);
        let hostile = target_combatant.side != state.combatants[actor].side;
        let hp = target_combatant.hp.max(0) + target_combatant.temp_hp.max(0);
        let expected_damage = if hostile {
            outcome.damage.max(0.0).min(f64::from(hp.max(1)))
        } else {
            0.0
        };
        let healing = if outcome.heal > 0.0 {
            let rescue = if target_combatant.hp <= 0 {
                RESCUE_MULTIPLIER
            } else {
                1.0
            };
            outcome.heal.max(0.0) * rescue
        } else {
            0.0
        };
        let control = if hostile {
            outcome.control.max(0.0) * (1.0 + threat)
        } else {
            0.0
        };
        let mut ally_risk_reduction = outcome.defense.max(0.0) + outcome.buff.max(0.0);
        if !hostile && action.role == AiRole::Buff {
            ally_risk_reduction += outcome.control.max(0.0);
        }
        if hostile && expected_damage > 0.0 && hp > 0 {
            // Focus fire: wounding or finishing a damaged hostile removes its future turns.
            let max_hp = f64::from(target_combatant.max_hp.max(1));
            let missing_ratio = (1.0 - f64::from(hp) / max_hp).clamp(0.0, 1.0);
            ally_risk_reduction += missing_ratio * 1.5;
            if expected_damage >= f64::from(hp) {
                ally_risk_reduction += 2.0;
            }
        }
        if action.role == AiRole::Control {
            ally_risk_reduction += control * 0.2;
        }
        if !matches!(action.role, AiRole::Defense)
            && expected_damage <= 0.0
            && healing <= 0.0
            && control <= 0.0
            && ally_risk_reduction <= 0.0
        {
            return UtilityTerms::default();
        }
        let resource_opportunity_cost = if is_sustaining(state, actor, action) {
            0.0
        } else {
            action
                .cost
                .as_ref()
                .map(|cost| {
                    let remaining = state.combatants[actor]
                        .resources
                        .get(&cost.resource)
                        .map(|resource| resource.current.max(1))
                        .unwrap_or(1);
                    f64::from(cost.amount) * (1.0 + 1.0 / f64::from(remaining))
                })
                .unwrap_or(0.0)
        };
        let current_cover = state
            .space()
            .as_ref()
            .map(|space| cover_value(state, space, &current, actor))
            .unwrap_or(0.0);
        let cover_positioning = waypoint
            .map(|waypoint| {
                state
                    .space()
                    .as_ref()
                    .map(|space| {
                        (cover_value(state, space, &waypoint.position, actor) - current_cover)
                            .clamp(-3.0, 3.0)
                    })
                    .unwrap_or(0.0)
            })
            .unwrap_or(0.0);
        let (zone_penalty, zone_relief) = waypoint
            .map(|wp| zone_threat_delta(state, actor, &current, &wp.position))
            .unwrap_or((0.0, 0.0));
        ally_risk_reduction += zone_relief;
        let mut retreat_alert_cost = zone_penalty;
        if let (Some(waypoint), Some(space)) = (waypoint, state.space().as_ref()) {
            let min_enemy_at = |pos: &Position| -> i32 {
                (0..state.combatants.len())
                    .filter(|&index| {
                        index != actor
                            && state.combatants[index].side != state.combatants[actor].side
                            && !state.combatants[index].dormant
                            && !state.combatants[index].is_dead()
                            && state.combatants[index].hp > 0
                    })
                    .filter_map(|index| space.distance(pos, &state.combatants[index].position()))
                    .min()
                    .unwrap_or(9999)
            };
            let old_min = min_enemy_at(&current);
            let new_min = min_enemy_at(&waypoint.position);
            let disengaged = engine::has_condition_flag(
                state,
                actor,
                ConditionFlag::NoOpportunityAttacksAgainst,
            );
            if old_min <= 5 && waypoint.position != current && !disengaged {
                retreat_alert_cost += 1.5;
            }
            let ranged_kiter = profile.range_preference == Some(RangePreference::Ranged)
                || action.attack_kind == Some(AttackKind::Ranged)
                || profile.keep_distance.unwrap_or(0) > 0;
            if ranged_kiter && new_min > old_min {
                let desired = profile.keep_distance.unwrap_or(25).max(20);
                if old_min <= 5 && new_min > 5 {
                    // Leaving melee clears ranged-attack disadvantage and avoids melee counterattacks.
                    ally_risk_reduction += if disengaged { 3.0 } else { 1.2 };
                }
                if old_min < desired {
                    ally_risk_reduction +=
                        (f64::from(new_min.min(desired + 5) - old_min) / 10.0).clamp(0.0, 2.0);
                }
            }
        }
        let cooperation = if hostile {
            allies_near(state, actor, target) as f64 * 0.2
        } else {
            1.0 + (1.0 - hp_percent(target_combatant) as f64 / 100.0)
        };
        let consistency =
            action_consistency(state, actor, action, target, targeting, profile, waypoint);
        let movement_cost = waypoint
            .map(|waypoint| f64::from(waypoint.cost.max(0)) / 5.0)
            .unwrap_or(0.0);
        UtilityTerms {
            expected_damage,
            ally_risk_reduction,
            healing,
            control,
            objective_progress: 0.0,
            resource_opportunity_cost,
            cover_positioning,
            cooperation,
            retreat_alert_cost,
            behaviour_consistency: consistency,
            movement_cost,
        }
    }

    fn multiattack_rejection_at(&self, target: usize, from: &Position) -> Option<String> {
        for action in &self.plan.multiattack {
            if !self.action_legal_at(action, target, from) {
                return Some("multiattack entry out of range or blocked".to_string());
            }
            if !affordable(self.state, self.actor, action) {
                return Some("multiattack entry not affordable".to_string());
            }
        }
        None
    }

    fn multiattack_terms(&self, target: usize, waypoint: Option<&Waypoint>) -> UtilityTerms {
        let mut total = UtilityTerms::default();
        for action in &self.plan.multiattack {
            let terms = Self::terms_for_outcome(
                self.ai,
                self.state,
                self.actor,
                action,
                target,
                self.profile.target.targeting,
                &self.profile,
                waypoint,
                self.current_position(),
            );
            total.expected_damage += terms.expected_damage;
            total.ally_risk_reduction += terms.ally_risk_reduction;
            total.healing += terms.healing;
            total.control += terms.control;
            total.cooperation += terms.cooperation;
            total.behaviour_consistency += terms.behaviour_consistency;
            total.movement_cost = total.movement_cost.max(terms.movement_cost);
        }
        total
    }

    fn nearest_observable_enemy_distance(&self) -> i32 {
        let space = self.state.space();
        self.observable_enemies()
            .into_iter()
            .filter_map(|enemy| distance(space.as_ref(), self.state, self.actor, enemy).into())
            .min()
            .unwrap_or(9999)
    }

    fn threat_at(&self, space: &crate::space::SpaceView<'_>, at: &Position) -> f64 {
        self.observable_enemies()
            .into_iter()
            .map(|enemy| {
                let position = self.state.combatants[enemy].position();
                let distance = space.distance(at, &position).unwrap_or(9999);
                let threat = self
                    .ai
                    .plans
                    .get(enemy)
                    .map(|plan| plan.threat)
                    .unwrap_or(1.0);
                threat / (1.0 + f64::from(distance) / 5.0)
            })
            .sum()
    }

    fn ally_support_value(&self, space: &crate::space::SpaceView<'_>, at: &Position) -> f64 {
        self.observable_allies()
            .into_iter()
            .map(|ally| {
                let position = self.state.combatants[ally].position();
                let distance = space.distance(at, &position).unwrap_or(9999);
                let mut value = (0.75 - f64::from(distance) / 40.0).max(0.0);
                if self.state.combatants[ally].hp <= 0 && distance <= 5 {
                    value += 1.5;
                }
                value
            })
            .sum()
    }

    fn retreat_alert_cost(&self, space: &crate::space::SpaceView<'_>, at: &Position) -> f64 {
        let adjacent = self
            .observable_enemies()
            .into_iter()
            .filter(|&enemy| {
                space
                    .distance(at, &self.state.combatants[enemy].position())
                    .is_some_and(|distance| distance <= 5)
            })
            .count() as f64;
        let guard_penalty =
            self.profile
                .guard_zone
                .as_deref()
                .is_some_and(|zone| at.zone_id() != Some(zone)) as i32 as f64;
        adjacent * 0.5 + guard_penalty
    }

    fn move_consistency(&self, waypoint: &Waypoint) -> f64 {
        let mut value = 0.0;
        if let Some(zone) = self.profile.guard_zone.as_deref() {
            if waypoint.position.zone_id() == Some(zone) {
                value += 0.8;
            }
        }
        if let Some(zone) = self.profile.flee_zone.as_deref() {
            if waypoint.purpose == MovePurpose::Retreat && waypoint.position.zone_id() == Some(zone)
            {
                value += 0.8;
            }
        }
        value
    }

    fn objective_urgency(&self, object_zone: &str) -> f64 {
        let Some(space) = self.state.space() else {
            return 0.0;
        };
        let Some(object_position) = zone_position(&space, object_zone) else {
            return 0.0;
        };
        let actor_distance = space
            .distance(&self.current_position(), &object_position)
            .unwrap_or(9999);
        let enemy_distance = self
            .observable_enemies()
            .into_iter()
            .filter_map(|enemy| {
                space.distance(&self.state.combatants[enemy].position(), &object_position)
            })
            .min()
            .unwrap_or(9999);
        if enemy_distance < actor_distance {
            0.5
        } else {
            0.0
        }
    }

    fn name(&self, index: usize) -> String {
        self.state.combatants[index].name.clone()
    }

    fn reject(&mut self, action_id: &str, target: Option<String>, reason: String) {
        if self.rejected.len() >= MAX_REJECTED {
            return;
        }
        self.rejected.push(RejectedCandidate {
            action_id: action_id.to_string(),
            target,
            reason,
        });
    }
}
