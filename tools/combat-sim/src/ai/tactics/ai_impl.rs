use super::*;

impl Ai {
    /// Plans the current turn without mutating state or consuming dice.
    pub fn preview_turn(&self, state: &EncounterState) -> Option<TacticalPlan> {
        let actor = state.current_index()?;
        let plan = self.plans.get(actor)?;
        if !can_act(state, actor) {
            return None;
        }
        Some(Planner::new(self, state, actor, plan).build())
    }

    /// Executes the best still-legal candidate from a previously built
    /// plan. Candidates are re-validated against the current state before
    /// every engine call.
    pub fn execute_tactical_plan(
        &self,
        state: &mut EncounterState,
        plan: &TacticalPlan,
        rng: &mut dyn DiceRng,
        log: &mut dyn LogSink,
    ) -> Result<bool> {
        if plan.actor >= self.plans.len() {
            return Ok(false);
        }
        let candidates: Vec<CandidateEvaluation> = plan.candidates.clone();
        execute_candidates(self, state, plan.actor, &candidates, rng, log)
    }
}

pub(in crate::ai) fn take_utility_turn(
    ai: &Ai,
    state: &mut EncounterState,
    actor: usize,
    plan: &CombatantPlan,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<bool> {
    let profile = build_profile(state, actor, plan);
    let fleeing = profile.flee_below_pct.is_some_and(|threshold| {
        threshold > 0 && hp_percent(&state.combatants[actor]) <= threshold
    }) || engine::is_morale_broken(state, actor);

    if fleeing {
        let preview = Planner::new(ai, state, actor, plan).build();
        let (defense, movement): (Vec<CandidateEvaluation>, Vec<CandidateEvaluation>) = preview
            .candidates
            .into_iter()
            .filter(is_retreat_candidate)
            .partition(is_defense_candidate);
        // Disengage/Dash first so the retreat path does not eat an
        // opportunity attack; then the movement candidate. Return whether
        // either phase actually executed so a fully failed retreat still
        // reaches the legacy fallback.
        let defense_ok = execute_candidates(ai, state, actor, &defense, rng, log)?;
        let movement_ok = execute_candidates(ai, state, actor, &movement, rng, log)?;
        return Ok(defense_ok || movement_ok);
    }

    // Bonus-action support/defence first; this keeps the legacy economy
    // (self-heal, disengage) without a second, hidden planner.
    if !state.combatants[actor].bonus_action_used {
        let preview = Planner::new(ai, state, actor, plan).build();
        let bonus: Vec<CandidateEvaluation> = preview
            .candidates
            .into_iter()
            .filter(|candidate| is_bonus_support(ai, state, actor, candidate))
            .collect();
        if !bonus.is_empty() {
            let _ = execute_candidates(ai, state, actor, &bonus, rng, log)?;
        }
    }

    let preview = Planner::new(ai, state, actor, plan).build();
    let executed = execute_candidates(ai, state, actor, &preview.candidates, rng, log)?;
    if executed
        && !state.combatants[actor].action_used
        && can_act(state, actor)
        && profile.range_preference != Some(RangePreference::Ranged)
        && profile.guard_zone.is_none()
    {
        let should_dash = preview.selected().is_some_and(|candidate| {
            matches!(
                candidate.kind,
                CandidateKind::Move {
                    purpose: MovePurpose::Approach,
                    ..
                }
            )
        });
        if should_dash
            && should_dash_toward_enemy(state, actor)
            && engine::dash_at(state, actor, log).is_ok()
        {
            let follow_up = Planner::new(ai, state, actor, plan).build();
            let approach_only: Vec<CandidateEvaluation> = follow_up
                .candidates
                .into_iter()
                .filter(|candidate| {
                    matches!(
                        candidate.kind,
                        CandidateKind::Move {
                            purpose: MovePurpose::Approach,
                            ..
                        }
                    )
                })
                .collect();
            let _ = execute_candidates(ai, state, actor, &approach_only, rng, log)?;
        }
    }
    Ok(executed)
}

fn should_dash_toward_enemy(state: &EncounterState, actor: usize) -> bool {
    let Some(space) = state.space() else {
        return false;
    };
    let pos = state.combatants[actor].position();
    let Some((ax, ay)) = pos.cell_coords() else {
        return false;
    };
    let mut min_horiz_ft = i32::MAX;
    for (idx, c) in state.combatants.iter().enumerate() {
        if idx == actor
            || c.side == state.combatants[actor].side
            || c.dormant
            || c.is_dead()
            || c.hp <= 0
            || is_unaware(state, idx)
            || engine::is_untargetable(state, idx)
        {
            continue;
        }
        if let Some((ex, ey)) = c.position().cell_coords() {
            let horiz = (ax - ex).abs().max((ay - ey).abs()) * 5;
            min_horiz_ft = min_horiz_ft.min(horiz);
        }
    }
    let _ = space;
    min_horiz_ft > 5 && min_horiz_ft < i32::MAX
}
