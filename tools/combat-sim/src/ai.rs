//! Generic, data-driven combat AI.
//!
//! Everything a creature decides is derived from content data: attack/ability
//! roles, ranges, damage/heal effects, condition flags and the optional
//! [`AiParams`] on an AI template or creature assignment. The module contains no
//! campaign, spell, condition or monster names.
//!
//! Plans are built once per simulation from the self-contained state snapshot,
//! then reused for every Monte Carlo clone. A plan holds resolved abilities and
//! pre-evaluated average damage/heal values, so a turn does not parse strings or
//! rebuild static data.

use std::collections::BTreeMap;

use anyhow::Result;

use crate::content::schema::{
    AbilityCost, AbilityName, Activation, AiAssignment, AiParams, AiRole, AiTargeting, Attack,
    AttackEffect, AttackKind, BasicAction, ConditionDef, Effect, ExprValue, RangePreference,
    TargetRef, TargetSide, TargetType,
};
use crate::content::{ContentRegistry, ResolvedAbility};
use crate::dice::DiceRng;
use crate::engine::{self, AttackOptions, LogSink};
use crate::space::{Position, Space};
use crate::state::EncounterState;

/// Default ratio for costed damage abilities when a template omits it.
const DEFAULT_RESOURCE_THRESHOLD: f64 = 1.2;
const NEGATIVE: f64 = -1.0e9;

/// Which decision procedure a caller uses.
///
/// [`AiStrategy::Search`] (bounded P7 lookahead over P6 utility candidates,
/// with automatic fallback to [`AiStrategy::Utility`] and then
/// [`AiStrategy::LegacyHeuristic`]) is the default. Callers can still select
/// `Utility` or `LegacyHeuristic` explicitly via [`Ai::prepare_with`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AiStrategy {
    /// The pre-P6 heuristic. Still available explicitly and as execution fallback.
    LegacyHeuristic,
    /// Structured candidate generation and utility scoring.
    Utility,
    /// P7 bounded search over the same P6 candidates (default). Any search
    /// failure falls back to [`AiStrategy::Utility`] and then the legacy
    /// heuristic.
    #[default]
    Search,
}

/// Prepared AI plans for every combatant of one encounter template.
pub struct Ai {
    plans: Vec<CombatantPlan>,
    strategy: AiStrategy,
    /// Search configuration used when [`Self::strategy`] is [`AiStrategy::Search`].
    /// [`Self::prepare`] populates [`tactics::SearchConfig::default`];
    /// `prepare_with(Utility | LegacyHeuristic)` leaves this `None`.
    search: Option<tactics::SearchConfig>,
}

#[derive(Clone)]
struct CombatantPlan {
    params: AiParams,
    /// Action- and bonus-action abilities/attacks.
    actions: Vec<PlannedAction>,
    /// Entries of `multiattack`, resolved against the same action list.
    multiattack: Vec<PlannedAction>,
    /// Best raw damage from a free action, used by `resource_threshold`.
    best_at_will_damage: f64,
    /// Rough offensive threat, used by `targeting: highest_damage`.
    threat: f64,
    monster: bool,
    opening: Vec<String>,
}

#[derive(Clone)]
struct PlannedAction {
    id: String,
    kind: PlannedKind,
    role: AiRole,
    activation: Activation,
    cost: Option<AbilityCost>,
    range: Option<i32>,
    target_type: TargetType,
    target_side: Option<TargetSide>,
    target_count: u32,
    area_radius: i32,
    /// A self-targeted area with real effects: the AI picks a victim as the
    /// aim anchor instead of aiming at itself.
    self_source_area: bool,
    /// Effects for ability actions.
    effects: Vec<PlanEffect>,
    /// Shorthand-attack base damage.
    damage_parts: Vec<PlanDamage>,
    /// Shorthand-attack extra effects.
    on_hit: Vec<PlanEffect>,
    on_miss: Vec<PlanEffect>,
    /// Attack reach/range for shorthand attacks.
    reach: i32,
    attack_range: Option<[i32; 2]>,
    attack_kind: Option<AttackKind>,
    to_hit: i32,
    tags: Vec<String>,
    slot_level: Option<i32>,
    raw_damage: f64,
    is_spell: bool,
    spell_verbal: bool,
    spell_base_level: Option<u8>,
    sustained_activation: Option<Activation>,
    sustained_immune_on_save_success: bool,
}

#[derive(Clone)]
enum PlannedKind {
    Attack(Box<Attack>),
    Ability(Box<ResolvedAbility>),
}

#[derive(Clone)]
enum PlanEffect {
    Attack {
        effect: Box<AttackEffect>,
        damages: Vec<PlanDamage>,
        on_hit: Vec<PlanEffect>,
        on_miss: Vec<PlanEffect>,
        tags: Vec<String>,
        params: BTreeMap<String, ExprValue>,
        slot_level: Option<i32>,
        range: Option<i32>,
        to_hit: i32,
    },
    Save {
        ability: AbilityName,
        dc: i32,
        half: bool,
        ignore_cover: bool,
        on_fail: Vec<PlanEffect>,
        on_success: Vec<PlanEffect>,
    },
    Damage(PlanDamage),
    Heal(f64),
    TempHp(f64),
    Teleport {
        range_ft: i32,
        require_sight: bool,
    },
    Condition {
        condition: String,
        on_self: bool,
        value: f64,
    },
    Choice(Vec<Vec<PlanEffect>>),
    BasicAction(BasicAction),
    Other,
}

#[derive(Clone, Copy, Default)]
struct PlanDamage {
    average: f64,
    dice_average: f64,
    repeat: u32,
    dtype: DType,
}

/// A tiny string storage for a damage type without allocating per score.
#[derive(Clone, Copy, Default)]
struct DType {
    len: usize,
    bytes: [u8; 16],
}

impl DType {
    fn new(text: &str) -> Self {
        let mut bytes = [0u8; 16];
        let mut len = 0;
        for byte in text.as_bytes().iter().take(16) {
            bytes[len] = byte.to_ascii_lowercase();
            len += 1;
        }
        Self { len, bytes }
    }

    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

#[derive(Clone, Copy, Default)]
struct Score {
    damage: f64,
    heal: f64,
    control: f64,
    buff: f64,
    defense: f64,
}

impl Score {
    fn total(&self) -> f64 {
        self.damage + self.heal + self.control + self.buff + self.defense
    }

    fn add(self, other: Score) -> Score {
        Score {
            damage: self.damage + other.damage,
            heal: self.heal + other.heal,
            control: self.control + other.control,
            buff: self.buff + other.buff,
            defense: self.defense + other.defense,
        }
    }

    fn scaled(self, factor: f64) -> Score {
        Score {
            damage: self.damage * factor,
            heal: self.heal * factor,
            control: self.control * factor,
            buff: self.buff * factor,
            defense: self.defense * factor,
        }
    }
}

#[derive(Clone, Copy)]
enum TargetChoice {
    Action(usize),
    Multiattack,
}

impl Ai {
    /// Builds one plan per combatant from the encounter template using the
    /// default bounded search strategy ([`AiStrategy::Search`]).
    pub fn prepare(state: &EncounterState) -> Self {
        Self::prepare_with(state, AiStrategy::Search)
    }

    /// Builds plans and selects the decision procedure explicitly.
    pub fn prepare_with(state: &EncounterState, strategy: AiStrategy) -> Self {
        let plans = state
            .combatants
            .iter()
            .enumerate()
            .map(|(index, _)| build_plan(state, index))
            .collect();
        let search = (strategy == AiStrategy::Search).then(tactics::SearchConfig::default);
        Self {
            plans,
            strategy,
            search,
        }
    }

    /// Configures the P7 bounded search planner with a custom [`tactics::SearchConfig`].
    ///
    /// [`Ai::prepare`] uses [`AiStrategy::Search`] with
    /// [`tactics::SearchConfig::default`]; `Ai::prepare_with` keeps explicit
    /// `Utility` or `LegacyHeuristic` strategies selectable.
    pub fn prepare_with_search(state: &EncounterState, config: tactics::SearchConfig) -> Self {
        let mut ai = Self::prepare_with(state, AiStrategy::Search);
        ai.search = Some(config);
        ai
    }

    /// The strategy this prepared AI uses.
    pub fn strategy(&self) -> AiStrategy {
        self.strategy
    }

    /// The opt-in search configuration, if search is enabled.
    pub fn search_config(&self) -> Option<&tactics::SearchConfig> {
        self.search.as_ref()
    }

    /// Executes an eligible non-repeating Lair Action when a lair window is
    /// pending (used by automated simulation in `sim::play`).
    pub fn try_lair_action(
        &self,
        state: &mut EncounterState,
        rng: &mut dyn DiceRng,
        log: &mut dyn LogSink,
    ) -> Result<bool> {
        if state
            .lair
            .as_ref()
            .and_then(|lair| lair.pending_round)
            .is_none()
        {
            return Ok(false);
        }
        let Some(spec) = state.effective_lair_actions().cloned() else {
            return Ok(false);
        };
        let last_id = state
            .lair
            .as_ref()
            .and_then(|lair| lair.last_action_id.clone());
        let owner_side = spec.owner.as_deref().and_then(|owner| {
            state
                .combatants
                .iter()
                .find(|c| {
                    c.name.eq_ignore_ascii_case(owner) || c.creature.id.eq_ignore_ascii_case(owner)
                })
                .map(|c| c.side.clone())
        });
        for entry in &spec.actions {
            let Ok(resolved) = state.content.resolve_ability(entry) else {
                continue;
            };
            if spec.no_consecutive_repeat
                && last_id
                    .as_deref()
                    .is_some_and(|last| last.eq_ignore_ascii_case(&resolved.ability.id))
            {
                continue;
            }
            let target_spec = resolved.ability.target.clone().unwrap_or_default();
            let targets = match target_spec.target_type {
                TargetType::SelfTarget if !engine::is_self_source_area(&resolved.ability) => {
                    Vec::new()
                }
                _ => {
                    let count = if target_spec.target_type == TargetType::Zone
                        || engine::is_self_source_area(&resolved.ability)
                    {
                        1
                    } else {
                        target_spec.count.unwrap_or(1).max(1) as usize
                    };
                    let mut chosen: Vec<String> = state
                        .combatants
                        .iter()
                        .filter(|c| c.is_active())
                        .filter(|c| match (&owner_side, target_spec.side) {
                            (_, Some(TargetSide::Any)) => true,
                            (Some(side), Some(TargetSide::Ally)) => &c.side == side,
                            (Some(side), Some(TargetSide::Enemy) | None) => &c.side != side,
                            (None, _) => c.side.as_str() == "party",
                        })
                        .take(count)
                        .map(|c| c.name.clone())
                        .collect();
                    if chosen.is_empty() {
                        if let Some(any) = state.combatants.iter().find(|c| c.is_active()) {
                            chosen.push(any.name.clone());
                        }
                    }
                    chosen
                }
            };
            let options = engine::UseOptions {
                targets,
                ..engine::UseOptions::default()
            };
            if engine::use_lair_action(state, &resolved.ability.id, &options, rng, log).is_ok() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Executes up to one eligible Legendary Action per boss after another
    /// creature's turn ends (used by automated simulation in `sim::play`).
    pub fn try_legendary_actions(
        &self,
        state: &mut EncounterState,
        ended_actor: usize,
        rng: &mut dyn DiceRng,
        log: &mut dyn LogSink,
    ) -> Result<()> {
        let count = state.combatants.len();
        for boss_idx in 0..count {
            if boss_idx == ended_actor || state.current_index() == Some(boss_idx) {
                continue;
            }
            if engine::combat_outcome(state).is_some() {
                break;
            }
            let (boss_name, boss_side, remaining) = {
                let boss = &state.combatants[boss_idx];
                if !boss.is_active() || boss.legendary_after_turn_token == Some(state.turn_token) {
                    continue;
                }
                let rem = boss
                    .resources
                    .get(crate::state::LEGENDARY_ACTIONS_RESOURCE)
                    .map(|pool| pool.current)
                    .unwrap_or(0);
                if rem <= 0 {
                    continue;
                }
                (boss.name.clone(), boss.side.clone(), rem)
            };
            let entries: Vec<_> = state.combatants[boss_idx]
                .creature
                .actions
                .iter()
                .flatten()
                .chain(
                    state.combatants[boss_idx]
                        .creature
                        .features
                        .iter()
                        .flatten(),
                )
                .cloned()
                .collect();
            for entry in &entries {
                let Ok(resolved) = state.content.resolve_ability(entry) else {
                    continue;
                };
                if resolved.ability.activation != Activation::Legendary {
                    continue;
                }
                let cost = resolved
                    .ability
                    .cost
                    .as_ref()
                    .map(|c| c.amount)
                    .unwrap_or(1);
                if i32::try_from(cost).unwrap_or(i32::MAX) > remaining {
                    continue;
                }
                let target_spec = resolved.ability.target.clone().unwrap_or_default();
                let targets = match target_spec.target_type {
                    TargetType::SelfTarget if !engine::is_self_source_area(&resolved.ability) => {
                        Vec::new()
                    }
                    _ => {
                        let max_targets = if target_spec.target_type == TargetType::Zone
                            || engine::is_self_source_area(&resolved.ability)
                        {
                            1
                        } else {
                            target_spec.count.unwrap_or(1).max(1) as usize
                        };
                        state
                            .combatants
                            .iter()
                            .filter(|c| c.is_active())
                            .filter(|c| match target_spec.side {
                                Some(TargetSide::Ally) => c.side == boss_side,
                                Some(TargetSide::Any) => true,
                                Some(TargetSide::Enemy) | None => c.side != boss_side,
                            })
                            .take(max_targets)
                            .map(|c| c.name.clone())
                            .collect()
                    }
                };
                let options = engine::UseOptions {
                    targets,
                    ..engine::UseOptions::default()
                };
                if engine::use_legendary_action(
                    state,
                    &boss_name,
                    &resolved.ability.id,
                    &options,
                    rng,
                    log,
                )
                .is_ok()
                {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Plays the current combatant's turn through the generic engine.
    pub fn take_turn(
        &self,
        state: &mut EncounterState,
        rng: &mut dyn DiceRng,
        log: &mut dyn LogSink,
    ) -> Result<()> {
        if engine::combat_outcome(state).is_some() {
            return Ok(());
        }
        let Some(actor) = state.current_index() else {
            return Ok(());
        };
        if actor >= self.plans.len() {
            return Ok(());
        }
        {
            let combatant = &state.combatants[actor];
            if combatant.dormant || combatant.is_dead() || combatant.hp <= 0 {
                return Ok(());
            }
            // `start_turn` already rolled the automatic death save; a still
            // dying creature has no actions to take.
            if combatant.is_dying() {
                return Ok(());
            }
            if engine::has_condition_flag(
                state,
                actor,
                crate::content::schema::ConditionFlag::Incapacitated,
            ) {
                return Ok(());
            }
        }
        if engine::is_controlled_mount(state, actor) {
            if !state.combatants[actor].action_used
                && engine::effective_speed(state, actor) > 0
                && !engine::has_condition_flag(
                    state,
                    actor,
                    crate::content::schema::ConditionFlag::SpeedZero,
                )
            {
                let name = state.combatants[actor].name.clone();
                let _ = engine::dodge(state, &name, false, rng, log);
            }
            return Ok(());
        }
        let plan = &self.plans[actor];
        if self.strategy == AiStrategy::Search {
            let config = self.search.clone().unwrap_or_default();
            match tactics::take_search_turn(self, state, actor, plan, &config, rng, log) {
                Ok(true) => {
                    state.combatants[actor].opening_used = true;
                    return Ok(());
                }
                Ok(false) => {
                    log.log(format_args!(
                        "search planner found no executable candidate for {}; using utility fallback",
                        state.combatants[actor].name
                    ));
                }
                Err(error) => {
                    log.log(format_args!(
                        "search planner failed for {}: {error:#}; falling back to utility",
                        state.combatants[actor].name
                    ));
                }
            }
        }
        if matches!(self.strategy, AiStrategy::Utility | AiStrategy::Search) {
            match tactics::take_utility_turn(self, state, actor, plan, rng, log) {
                Ok(true) => {
                    state.combatants[actor].opening_used = true;
                    return Ok(());
                }
                Ok(false) => {
                    log.log(format_args!(
                        "tactical planner found no executable candidate for {}; using heuristic fallback",
                        state.combatants[actor].name
                    ));
                }
                Err(error) => {
                    log.log(format_args!(
                        "tactical plan failed for {}: {error:#}; falling back to heuristic",
                        state.combatants[actor].name
                    ));
                }
            }
        }
        let hp_pct = hp_percent(&state.combatants[actor]);
        let flee_below = plan.params.flee_below_pct.unwrap_or(0);
        if (flee_below > 0 && hp_pct <= flee_below) || engine::is_morale_broken(state, actor) {
            self.flee(state, actor, plan, rng, log)?;
            state.combatants[actor].opening_used = true;
            return Ok(());
        }

        self.maybe_self_heal(state, actor, plan, rng, log)?;
        self.maybe_heal_ally(state, actor, plan, rng, log)?;
        self.maybe_opening(state, actor, plan, rng, log)?;

        if !state.combatants[actor].action_used {
            let target = { self.choose_target(state, actor, plan, rng) };
            if let Some(target) = target {
                {
                    self.move_for_action(state, actor, plan, target, rng, log)?;
                }
                {
                    self.take_action(state, actor, plan, target, rng, log)?;
                }
            }
        }
        state.combatants[actor].opening_used = true;
        Ok(())
    }

    fn maybe_self_heal(
        &self,
        state: &mut EncounterState,
        actor: usize,
        plan: &CombatantPlan,
        rng: &mut dyn DiceRng,
        log: &mut dyn LogSink,
    ) -> Result<()> {
        if state.combatants[actor].bonus_action_used {
            return Ok(());
        }
        let threshold = plan.params.self_heal_below_pct.unwrap_or(0);
        if threshold <= 0 || hp_percent(&state.combatants[actor]) > threshold {
            return Ok(());
        }
        let mut best: Option<(f64, usize)> = None;
        for (index, action) in plan.actions.iter().enumerate() {
            if action.activation != Activation::Bonus || action.role != AiRole::SelfHeal {
                continue;
            }
            if !affordable(state, actor, action) {
                continue;
            }
            let heal = self
                .score_effects(state, actor, actor, &action.effects)
                .heal;
            if heal > best.map(|(value, _)| value).unwrap_or(0.0) {
                best = Some((heal, index));
            }
        }
        if let Some((_, index)) = best {
            let action = &plan.actions[index];
            self.execute(state, actor, action, actor, None, rng, log)?;
        }
        Ok(())
    }

    fn maybe_heal_ally(
        &self,
        state: &mut EncounterState,
        actor: usize,
        plan: &CombatantPlan,
        rng: &mut dyn DiceRng,
        log: &mut dyn LogSink,
    ) -> Result<()> {
        if state.combatants[actor].action_used {
            return Ok(());
        }
        let threshold = plan.params.heal_ally_below_pct.unwrap_or(0);
        let heal_downed = plan.params.heal_downed.unwrap_or(false);
        if threshold <= 0 && !heal_downed {
            return Ok(());
        }
        let mut wounded: Vec<usize> = (0..state.combatants.len())
            .filter(|&index| {
                index != actor
                    && state.combatants[index].side == state.combatants[actor].side
                    && !state.combatants[index].dormant
                    && !state.combatants[index].is_dead()
            })
            .filter(|&index| {
                let combatant = &state.combatants[index];
                (heal_downed && combatant.hp <= 0)
                    || (combatant.hp > 0 && hp_percent(combatant) <= threshold)
            })
            .collect();
        wounded.sort_by_key(|&index| state.combatants[index].hp);
        let heal_actions: Vec<usize> = plan
            .actions
            .iter()
            .enumerate()
            .filter(|(_, action)| {
                action.activation == Activation::Action && action.role == AiRole::Heal
            })
            .map(|(index, _)| index)
            .collect();
        for ally in wounded {
            for &action_index in &heal_actions {
                let action = &plan.actions[action_index];
                if !affordable(state, actor, action) || !action_in_range(state, actor, action, ally)
                {
                    continue;
                }
                self.execute(state, actor, action, ally, None, rng, log)?;
                return Ok(());
            }
        }
        Ok(())
    }

    fn maybe_opening(
        &self,
        state: &mut EncounterState,
        actor: usize,
        plan: &CombatantPlan,
        rng: &mut dyn DiceRng,
        log: &mut dyn LogSink,
    ) -> Result<()> {
        if state.combatants[actor].opening_used || plan.opening.is_empty() {
            return Ok(());
        }
        for id in &plan.opening {
            let Some(action) = plan.actions.iter().find(|action| action.id == *id) else {
                continue;
            };
            if action.activation == Activation::Action && state.combatants[actor].action_used {
                continue;
            }
            if action.activation == Activation::Bonus && state.combatants[actor].bonus_action_used {
                continue;
            }
            if !affordable(state, actor, action) {
                continue;
            }
            let target = if (action.target_type == TargetType::SelfTarget
                && !action.self_source_area)
                || action.target_side == Some(TargetSide::Ally)
            {
                actor
            } else {
                let Some(target) = self.choose_target(state, actor, plan, rng) else {
                    continue;
                };
                target
            };
            if action.target_type == TargetType::Creature
                && !action_in_range(state, actor, action, target)
            {
                continue;
            }
            let used_action = action.activation == Activation::Action;
            let used_bonus = action.activation == Activation::Bonus;
            self.execute(state, actor, action, target, None, rng, log)?;
            if used_action || used_bonus {
                break;
            }
        }
        Ok(())
    }

    fn choose_target(
        &self,
        state: &EncounterState,
        actor: usize,
        plan: &CombatantPlan,
        rng: &mut dyn DiceRng,
    ) -> Option<usize> {
        let attack_downed = plan.params.attack_downed.unwrap_or(false) && plan.monster;
        let avoid = plan.params.avoid_targets_with.clone().unwrap_or_default();
        if engine::actor_cannot_target_others(state, actor) {
            return None;
        }
        let build = |include_avoided: bool| -> Vec<usize> {
            (0..state.combatants.len())
                .filter(|&index| {
                    index != actor
                        && state.combatants[index].side != state.combatants[actor].side
                        && !state.combatants[index].dormant
                        && !state.combatants[index].is_dead()
                        && !engine::is_untargetable(state, index)
                        && (state.combatants[index].hp > 0 || attack_downed)
                        && (include_avoided
                            || !avoid.iter().any(|condition| {
                                state.combatants[index].has_condition(&state.content, condition)
                            }))
                })
                .collect()
        };
        let mut candidates = build(false);
        if candidates.is_empty() {
            candidates = build(true);
        }
        if candidates.is_empty() {
            return None;
        }
        let space = state.space();
        match plan.params.targeting.unwrap_or(AiTargeting::Nearest) {
            AiTargeting::Random => {
                let roll = rng.roll_die(candidates.len() as u32) as usize;
                candidates.get(roll.saturating_sub(1)).copied()
            }
            AiTargeting::LowestHp => candidates.into_iter().min_by_key(|&index| {
                (
                    state.combatants[index].hp,
                    distance(space.as_ref(), state, actor, index),
                    index,
                )
            }),
            AiTargeting::HighestDamage => candidates.into_iter().max_by(|&a, &b| {
                let ta = self.plans.get(a).map(|plan| plan.threat).unwrap_or(0.0);
                let tb = self.plans.get(b).map(|plan| plan.threat).unwrap_or(0.0);
                ta.partial_cmp(&tb)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| {
                        distance(space.as_ref(), state, b, actor).cmp(&distance(
                            space.as_ref(),
                            state,
                            a,
                            actor,
                        ))
                    })
            }),
            AiTargeting::Nearest => candidates.into_iter().min_by_key(|&index| {
                (
                    distance(space.as_ref(), state, actor, index),
                    state.combatants[index].hp,
                    index,
                )
            }),
        }
    }

    fn take_action(
        &self,
        state: &mut EncounterState,
        actor: usize,
        plan: &CombatantPlan,
        target: usize,
        rng: &mut dyn DiceRng,
        log: &mut dyn LogSink,
    ) -> Result<()> {
        if state.combatants[actor].action_used
            || state.combatants[actor].hp <= 0
            || state.combatants[actor].is_dead()
        {
            return Ok(());
        }
        let choice = { self.choose_action(state, actor, plan, target) };
        match choice {
            Some(TargetChoice::Action(index)) => {
                let action = &plan.actions[index];
                self.execute(state, actor, action, target, None, rng, log)
            }
            Some(TargetChoice::Multiattack) => engine::attack_at(
                state,
                actor,
                target,
                "",
                &AttackOptions {
                    multi: true,
                    ..AttackOptions::default()
                },
                rng,
                log,
            ),
            None => Ok(()),
        }
    }

    fn choose_action(
        &self,
        state: &EncounterState,
        actor: usize,
        plan: &CombatantPlan,
        target: usize,
    ) -> Option<TargetChoice> {
        let mut best: Option<(f64, TargetChoice)> = None;
        for (index, action) in plan.actions.iter().enumerate() {
            if effective_activation(state, actor, action) != Activation::Action
                || !action_in_range(state, actor, action, target)
            {
                continue;
            }
            if action_blocked_by_silence(state, actor, action)
                || action_blocked_by_barrier(state, actor, target, action)
                || sustain_target_immune(state, actor, action, target)
            {
                continue;
            }
            if !affordable(state, actor, action) {
                continue;
            }
            if !is_sustaining(state, actor, action) && !self.resource_allows(state, plan, action) {
                continue;
            }
            let score = self.score_action(state, actor, action, target);
            if score > 0.0 && score > best.map(|(value, _)| value).unwrap_or(NEGATIVE) {
                best = Some((score, TargetChoice::Action(index)));
            }
        }
        if !plan.multiattack.is_empty()
            && plan
                .multiattack
                .iter()
                .all(|action| action_in_range(state, actor, action, target))
        {
            let score: f64 = plan
                .multiattack
                .iter()
                .map(|action| self.score_action(state, actor, action, target))
                .sum();
            if score > 0.0 && score > best.map(|(value, _)| value).unwrap_or(NEGATIVE) {
                best = Some((score, TargetChoice::Multiattack));
            }
        }
        best.map(|(_, choice)| choice)
    }

    fn resource_allows(
        &self,
        state: &EncounterState,
        plan: &CombatantPlan,
        action: &PlannedAction,
    ) -> bool {
        if action.cost.is_none() || action.role != AiRole::Damage {
            return true;
        }
        let threshold = plan
            .params
            .resource_threshold
            .unwrap_or(DEFAULT_RESOURCE_THRESHOLD);
        if plan.best_at_will_damage <= 0.0 {
            return true;
        }
        let _ = state;
        action.raw_damage + 1.0e-9 >= threshold * plan.best_at_will_damage
    }

    /// Raw, role-adjusted-free outcome of one action against one target.
    ///
    /// This is shared by the legacy score and the utility terms so both use
    /// the same damage/heal/control estimates.
    fn action_outcome(
        &self,
        state: &EncounterState,
        actor: usize,
        action: &PlannedAction,
        target: usize,
    ) -> Score {
        let mut score = match &action.kind {
            PlannedKind::Attack(attack) => {
                let forecast = if engine::combatant_has_modifier_sources(state, actor)
                    || engine::combatant_has_modifier_sources(state, target)
                {
                    engine::forecast_attack(state, actor, target, attack)
                } else {
                    let attack_ability = attack.ability.or_else(|| {
                        if attack
                            .to_hit
                            .as_ref()
                            .is_some_and(|v| engine::is_spell_attack(&action.tags, v))
                        {
                            state.combatants[actor]
                                .creature
                                .spellcasting
                                .as_ref()
                                .map(|sc| sc.ability)
                        } else {
                            engine::ability_name_from_attack_kind(
                                attack.kind,
                                &state.combatants[actor],
                            )
                        }
                    });
                    engine::simple_attack_forecast_with_ability(
                        state,
                        actor,
                        target,
                        action.to_hit,
                        attack.kind,
                        attack_ability,
                        action.reach,
                        attack.range,
                    )
                };
                let hit = hit_chance(
                    forecast.to_hit,
                    forecast.ac,
                    forecast.advantage,
                    forecast.disadvantage,
                );
                let mut damage = 0.0;
                for part in &action.damage_parts {
                    let multiplier = engine::damage_multiplier(
                        state,
                        target,
                        Some(actor),
                        part.dtype.as_str(),
                        &action.tags,
                    );
                    damage +=
                        (part.average + part.dice_average * forecast.crit_chance) * multiplier;
                }
                let on_hit = self.score_effects(state, actor, target, &action.on_hit);
                let on_miss = self.score_effects(state, actor, target, &action.on_miss);
                Score {
                    damage: damage * hit + on_hit.damage * hit + on_miss.damage * (1.0 - hit),
                    heal: on_hit.heal * hit,
                    control: on_hit.control * hit,
                    buff: on_hit.buff * hit,
                    defense: on_hit.defense * hit,
                }
            }
            PlannedKind::Ability(_) => {
                let effect_target = if matches!(action.role, AiRole::Buff | AiRole::Defense) {
                    actor
                } else {
                    target
                };
                self.score_effects(state, actor, effect_target, &action.effects)
            }
        };
        if action.target_type == TargetType::Zone {
            let count = self.area_enemy_count(state, actor, action, target);
            if count > 1 {
                score.damage *= count as f64;
                score.control *= count as f64;
            }
        }
        score
    }

    fn score_action(
        &self,
        state: &EncounterState,
        actor: usize,
        action: &PlannedAction,
        target: usize,
    ) -> f64 {
        if action.role == AiRole::Heal || action.role == AiRole::SelfHeal {
            return 0.0;
        }
        let mut score = self.action_outcome(state, actor, action, target);
        match action.role {
            AiRole::Damage => {
                score.damage += score.control * 0.35;
                score.damage + score.heal * 0.2
            }
            AiRole::Control => {
                if score.control <= 0.0 {
                    0.0
                } else {
                    let target_value = 3.0
                        + self
                            .plans
                            .get(target)
                            .map(|plan| plan.threat)
                            .unwrap_or(0.0);
                    score.control * target_value + score.damage * 0.35
                }
            }
            AiRole::Buff => (score.buff + score.defense + score.control).max(0.0),
            AiRole::Defense => {
                let threatened = hp_percent(&state.combatants[actor]) < 60
                    || nearest_hostile_distance(state, actor) <= 5;
                if threatened {
                    1.0 + score.defense + score.control
                } else {
                    (score.defense + score.control) * 0.25
                }
            }
            AiRole::Heal | AiRole::SelfHeal | AiRole::None => 0.0,
        }
    }

    fn score_effects(
        &self,
        state: &EncounterState,
        actor: usize,
        target: usize,
        effects: &[PlanEffect],
    ) -> Score {
        let mut total = Score::default();
        for effect in effects {
            total = total.add(self.score_effect(state, actor, target, effect));
        }
        total
    }

    fn score_effect(
        &self,
        state: &EncounterState,
        actor: usize,
        target: usize,
        effect: &PlanEffect,
    ) -> Score {
        match effect {
            PlanEffect::Attack {
                effect,
                damages,
                on_hit,
                on_miss,
                tags,
                params,
                slot_level,
                range,
                to_hit,
            } => {
                let forecast = if !engine::combatant_has_modifier_sources(state, actor)
                    && !engine::combatant_has_modifier_sources(state, target)
                {
                    let attack_ability = if engine::is_spell_attack(tags, &effect.to_hit) {
                        state.combatants[actor]
                            .creature
                            .spellcasting
                            .as_ref()
                            .map(|sc| sc.ability)
                    } else {
                        engine::ability_name_from_attack_kind(effect.kind, &state.combatants[actor])
                    };
                    engine::simple_attack_forecast_with_ability(
                        state,
                        actor,
                        target,
                        *to_hit,
                        effect.kind,
                        attack_ability,
                        5,
                        range.map(|range| [range, range]),
                    )
                } else {
                    engine::forecast_attack_effect(
                        state,
                        actor,
                        target,
                        effect,
                        tags,
                        params,
                        *slot_level,
                        *range,
                    )
                };
                let hit = hit_chance(
                    forecast.to_hit,
                    forecast.ac,
                    forecast.advantage,
                    forecast.disadvantage,
                );
                let mut damage = 0.0;
                for part in damages {
                    let multiplier = engine::damage_multiplier(
                        state,
                        target,
                        Some(actor),
                        part.dtype.as_str(),
                        tags,
                    );
                    damage += part.average * multiplier
                        + part.dice_average * multiplier * forecast.crit_chance;
                }
                let hit_score = self.score_effects(state, actor, target, on_hit);
                let miss_score = self.score_effects(state, actor, target, on_miss);
                Score {
                    damage: damage * hit + hit_score.damage * hit + miss_score.damage * (1.0 - hit),
                    heal: hit_score.heal * hit,
                    control: hit_score.control * hit,
                    buff: hit_score.buff * hit,
                    defense: hit_score.defense * hit,
                }
            }
            PlanEffect::Save {
                ability,
                dc,
                half,
                ignore_cover,
                on_fail,
                on_success,
            } => {
                let fail = engine::save_fail_chance(
                    state,
                    target,
                    *ability,
                    *dc,
                    *ignore_cover,
                    Some(actor),
                );
                let fail_score = self.score_effects(state, actor, target, on_fail);
                let mut success_score = self.score_effects(state, actor, target, on_success);
                if *half {
                    success_score.damage += fail_score.damage * 0.5;
                }
                fail_score
                    .scaled(fail)
                    .add(success_score.scaled(1.0 - fail))
            }
            PlanEffect::Damage(part) => {
                let multiplier =
                    engine::damage_multiplier(state, target, Some(actor), part.dtype.as_str(), &[]);
                let repeats = f64::from(part.repeat.max(1));
                Score {
                    damage: part.average * multiplier * repeats,
                    ..Score::default()
                }
            }
            PlanEffect::Heal(amount) => Score {
                heal: *amount,
                ..Score::default()
            },
            PlanEffect::TempHp(amount) => {
                let current = f64::from(state.combatants[target].temp_hp.max(0));
                let gain = (*amount - current).max(0.0);
                Score {
                    defense: gain * 0.7,
                    ..Score::default()
                }
            }
            PlanEffect::Teleport {
                range_ft,
                require_sight,
            } => {
                let threatened = nearest_hostile_distance(state, actor) <= 5
                    || hp_percent(&state.combatants[actor]) < 50;
                if threatened
                    && choose_teleport_destination(state, actor, *range_ft, *require_sight)
                        .is_some()
                {
                    Score {
                        defense: 2.5,
                        ..Score::default()
                    }
                } else {
                    Score::default()
                }
            }
            PlanEffect::Condition {
                condition,
                on_self,
                value,
            } => {
                if *on_self {
                    Score {
                        buff: *value,
                        ..Score::default()
                    }
                } else if state.combatants[target].has_condition(&state.content, condition) {
                    Score::default()
                } else {
                    Score {
                        control: *value,
                        ..Score::default()
                    }
                }
            }
            PlanEffect::Choice(options) => options
                .iter()
                .map(|option| self.score_effects(state, actor, target, option))
                .max_by(|a, b| {
                    a.total()
                        .partial_cmp(&b.total())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .unwrap_or_default(),
            PlanEffect::BasicAction(_) | PlanEffect::Other => Score::default(),
        }
    }

    fn area_enemy_count(
        &self,
        state: &EncounterState,
        actor: usize,
        action: &PlannedAction,
        target: usize,
    ) -> usize {
        let Some(space) = state.space() else {
            return 1;
        };
        let center = state.combatants[target].position();
        let owned;
        let positions: &[Position] = match space.area_slice(&center, action.area_radius) {
            Some(positions) => positions,
            None => {
                owned = space.area_positions(&center, action.area_radius);
                &owned
            }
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
                    && positions.contains(&combatant.position())
            })
            .count()
            .max(1)
    }

    #[allow(clippy::too_many_arguments)]
    fn execute(
        &self,
        state: &mut EncounterState,
        actor: usize,
        action: &PlannedAction,
        target: usize,
        option: Option<usize>,
        rng: &mut dyn DiceRng,
        log: &mut dyn LogSink,
    ) -> Result<()> {
        match &action.kind {
            PlannedKind::Attack(attack) => engine::attack_at(
                state,
                actor,
                target,
                &attack.id,
                &AttackOptions::default(),
                rng,
                log,
            ),
            PlannedKind::Ability(resolved) => {
                let sustain = is_sustaining(state, actor, action);
                let targets = self.ability_targets(state, actor, action, target);
                let center = if let Some((range_ft, require_sight)) = teleport_spec(action) {
                    choose_teleport_destination(state, actor, range_ft, require_sight)
                } else if action.target_type == TargetType::Zone {
                    Some(state.combatants[target].position())
                } else {
                    None
                };
                let option = option.or_else(|| best_option(state, actor, action, target));
                engine::use_planned_ability_with_sustain(
                    state,
                    actor,
                    resolved,
                    &targets,
                    center.as_ref(),
                    option,
                    action.slot_level,
                    sustain,
                    rng,
                    log,
                )
            }
        }
    }

    fn ability_targets(
        &self,
        state: &EncounterState,
        actor: usize,
        action: &PlannedAction,
        primary: usize,
    ) -> Vec<usize> {
        if action.target_type == TargetType::SelfTarget {
            // A self-origin area aims at the chosen victim; the engine turns
            // that into a facing and never targets the anchor itself.
            if action.self_source_area && primary != actor {
                return vec![primary];
            }
            return vec![actor];
        }
        if action.target_type == TargetType::Zone {
            return Vec::new();
        }
        let count = action.target_count.max(1) as usize;
        let side = action.target_side.unwrap_or(TargetSide::Any);
        let mut targets = if side == TargetSide::Ally {
            if state.combatants[primary].side == state.combatants[actor].side {
                vec![primary]
            } else {
                vec![actor]
            }
        } else {
            vec![primary]
        };
        if count > 1 {
            let mut others: Vec<usize> = (0..state.combatants.len())
                .filter(|&index| {
                    index != targets[0]
                        && !state.combatants[index].dormant
                        && !state.combatants[index].is_dead()
                })
                .filter(|&index| match side {
                    TargetSide::Enemy => {
                        state.combatants[index].side != state.combatants[actor].side
                    }
                    TargetSide::Ally | TargetSide::Any => {
                        state.combatants[index].side == state.combatants[actor].side
                    }
                })
                .filter(|&index| action_in_range(state, actor, action, index))
                .collect();
            others.sort_by_key(|&index| state.combatants[index].hp);
            targets.extend(others.into_iter().take(count - 1));
        }
        if (action.role == AiRole::Buff || action.role == AiRole::Defense)
            && !targets.contains(&actor)
            && action.target_side == Some(TargetSide::Ally)
        {
            targets.insert(0, actor);
        }
        targets.truncate(count);
        targets
    }

    fn flee(
        &self,
        state: &mut EncounterState,
        actor: usize,
        plan: &CombatantPlan,
        rng: &mut dyn DiceRng,
        log: &mut dyn LogSink,
    ) -> Result<()> {
        let adjacent = nearest_hostile_distance(state, actor) <= 5;
        if !state.combatants[actor].bonus_action_used {
            let wanted = if adjacent {
                BasicAction::Disengage
            } else {
                BasicAction::Dash
            };
            if self.use_bonus_basic(state, actor, plan, wanted, rng, log)? && !adjacent {
                // Dash increased the movement budget; movement below sees it.
            } else if adjacent
                && self.use_bonus_basic(state, actor, plan, BasicAction::Dash, rng, log)?
            {
                // Disengage was unavailable; dash is still better than nothing.
            }
        }
        self.advance(state, actor, plan, None, 5, true, rng, log)
    }

    fn move_for_action(
        &self,
        state: &mut EncounterState,
        actor: usize,
        plan: &CombatantPlan,
        target: usize,
        rng: &mut dyn DiceRng,
        log: &mut dyn LogSink,
    ) -> Result<()> {
        let best = { self.best_action_for_position(state, actor, plan, target) };
        let Some(action) = best else {
            return self.advance(state, actor, plan, Some(target), 5, false, rng, log);
        };
        let desired = action_distance(action);
        let wants_ranged = plan.params.range_pref == Some(RangePreference::Ranged)
            || (plan.params.range_pref != Some(RangePreference::Melee)
                && action.attack_range.is_some()
                && action.attack_kind != Some(AttackKind::Melee)
                && !action_in_range(state, actor, action, target));
        let keep = plan.params.keep_distance.unwrap_or(0);
        let nearest = { nearest_hostile_distance(state, actor) };
        if keep > 0 && wants_ranged && nearest < keep {
            if nearest <= 5 && !state.combatants[actor].bonus_action_used {
                let _ =
                    self.use_bonus_basic(state, actor, plan, BasicAction::Disengage, rng, log)?;
            }
            return self.advance(state, actor, plan, Some(target), desired, false, rng, log);
        }
        if !action_in_range(state, actor, action, target) {
            return self.advance(state, actor, plan, Some(target), desired, false, rng, log);
        }
        Ok(())
    }

    fn best_action_for_position<'a>(
        &self,
        state: &EncounterState,
        actor: usize,
        plan: &'a CombatantPlan,
        _target: usize,
    ) -> Option<&'a PlannedAction> {
        // Position selection only needs an action's range and rough value.
        // Avoid a full accuracy forecast here; the chosen action is scored
        // once more after movement.
        plan.actions
            .iter()
            .filter(|action| {
                action.activation == Activation::Action
                    && matches!(action.role, AiRole::Damage | AiRole::Control)
                    && affordable(state, actor, action)
                    && self.resource_allows(state, plan, action)
            })
            .max_by(|a, b| {
                let value = |action: &PlannedAction| {
                    action.raw_damage
                        + if action.role == AiRole::Control {
                            0.5
                        } else {
                            0.0
                        }
                };
                value(a)
                    .partial_cmp(&value(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }

    fn use_bonus_basic(
        &self,
        state: &mut EncounterState,
        actor: usize,
        plan: &CombatantPlan,
        wanted: BasicAction,
        rng: &mut dyn DiceRng,
        log: &mut dyn LogSink,
    ) -> Result<bool> {
        if state.combatants[actor].bonus_action_used {
            return Ok(false);
        }
        for action in &plan.actions {
            if action.activation != Activation::Bonus {
                continue;
            }
            if let Some(option) = option_for_basic_action(action, wanted) {
                if affordable(state, actor, action) {
                    self.execute(state, actor, action, actor, Some(option), rng, log)?;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Moves according to posted-zone/leash, keep-distance, approach or flee rules.
    #[allow(clippy::too_many_arguments)]
    fn advance(
        &self,
        state: &mut EncounterState,
        actor: usize,
        plan: &CombatantPlan,
        target: Option<usize>,
        desired_distance: i32,
        fleeing: bool,
        rng: &mut dyn DiceRng,
        log: &mut dyn LogSink,
    ) -> Result<()> {
        let Some(space) = state.space() else {
            return Ok(());
        };
        let budget = state.combatants[actor].speed_left;
        if budget <= 0 {
            return Ok(());
        }
        let start = state.combatants[actor].position();
        let target_position = target.map(|index| state.combatants[index].position());
        let visible_target = target_position
            .as_ref()
            .and_then(|position| space.distance(&start, position));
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
        let blocked: Vec<Position> = state
            .combatants
            .iter()
            .enumerate()
            .filter(|(index, combatant)| *index != actor && !combatant.is_dead())
            .map(|(_, combatant)| combatant.position())
            .collect();
        let start_ref = state.combatants[actor].position_ref();
        let nearest = hostiles
            .iter()
            .filter_map(|position| space.distance(start_ref.as_ref(), position))
            .min()
            .unwrap_or(9999);

        let guard_zone = plan.params.guard_zone.clone();
        let leash = plan.params.leash.unwrap_or(i32::MAX);
        let in_guard = guard_zone
            .as_deref()
            .is_none_or(|zone| space.zone_of(&start).as_deref() == Some(zone));
        if let Some(zone) = guard_zone.as_deref() {
            if !in_guard && nearest > leash {
                return self.move_toward_zone(state, actor, zone, rng, log);
            }
            if in_guard && nearest > leash {
                return Ok(());
            }
        }

        let flee_target = plan
            .params
            .flee_zone
            .as_deref()
            .and_then(|zone| zone_position(&space, zone));
        let keep = plan.params.keep_distance.unwrap_or(0);
        let range_pref = plan.params.range_pref;
        let owned_positions;
        let positions: &[Position] = match space.positions_slice() {
            Some(positions) => positions,
            None => {
                owned_positions = space.all_positions();
                &owned_positions
            }
        };
        let spatial_route = engine::spatial_route_query(state, actor);
        let mut candidates: Vec<(i32, Position)> = Vec::new();
        for position in positions {
            if *position == start {
                candidates.push((0, position.clone()));
                continue;
            }
            if blocked.contains(position) {
                continue;
            }
            let Some(cost) = spatial_route
                .as_ref()
                .map(|query| query.cost_within(position, budget))
                .unwrap_or_else(|| {
                    space
                        .route_cost(&start, position, &blocked)
                        .filter(|&cost| cost <= budget)
                })
            else {
                continue;
            };
            candidates.push((cost, position.clone()));
        }
        if candidates.is_empty() {
            return Ok(());
        }
        let mut best: Option<(f64, u32, Position)> = None;
        for (cost, position) in candidates {
            if !fleeing {
                if let Some(post) = guard_zone.as_deref() {
                    if nearest <= leash && !in_guard {
                        // Chasing is allowed, but do not wander away from the
                        // posted zone beyond the leash.
                    } else if space.zone_tag(&position) != Some(post) {
                        continue;
                    }
                }
            }
            let min_enemy = hostiles
                .iter()
                .filter_map(|enemy| space.distance(&position, enemy))
                .min()
                .unwrap_or(9999);
            let distance_target = target_position
                .as_ref()
                .and_then(|target| space.distance(&position, target))
                .unwrap_or(visible_target.unwrap_or(9999));
            let score = if fleeing {
                let flee_bonus = flee_target
                    .as_ref()
                    .and_then(|zone| space.distance(&position, zone))
                    .map(|distance| -f64::from(distance) * 0.4)
                    .unwrap_or(0.0);
                f64::from(min_enemy) * 10.0
                    + flee_bonus
                    + if position == start { -1.0 } else { 0.0 }
            } else if let Some(zone) = guard_zone.as_deref() {
                if !in_guard && nearest > leash {
                    let zone_distance = zone_position(&space, zone)
                        .and_then(|zone| space.distance(&position, &zone))
                        .unwrap_or(9999);
                    -f64::from(zone_distance) * 10.0 - f64::from(cost) * 0.01
                } else if target_position.is_some() {
                    approach_score(
                        keep,
                        range_pref,
                        min_enemy,
                        distance_target,
                        desired_distance,
                    )
                } else {
                    0.0
                }
            } else if target_position.is_some() {
                approach_score(
                    keep,
                    range_pref,
                    min_enemy,
                    distance_target,
                    desired_distance,
                )
            } else {
                -f64::from(cost) * 0.01
            };
            // DEC-B2-19: identical scores prefer the position with less zone
            // threat. With no zones every threat is 0, so the first candidate
            // still wins and legacy movement is byte-identical; the query is
            // skipped entirely so a zone-free encounter never touches it.
            let threat = if state.zones.is_empty() {
                0
            } else {
                engine::zone_threat_at(state, &position, actor)
            };
            let better = best.as_ref().is_none_or(|(value, best_threat, _)| {
                score > *value || (score == *value && threat < *best_threat)
            });
            if better {
                best = Some((score, threat, position));
            }
        }
        let Some((_, _, destination)) = best else {
            return Ok(());
        };
        if destination == start {
            return Ok(());
        }
        let move_target = match &destination {
            Position::Cell { x, y } => engine::MoveTarget::Cell(*x, *y),
            Position::Zone { zone } => engine::MoveTarget::Zone(zone.clone()),
        };
        let _ = rng;
        engine::move_to_at(state, actor, &move_target, false, rng, log)
    }

    fn move_toward_zone(
        &self,
        state: &mut EncounterState,
        actor: usize,
        zone: &str,
        rng: &mut dyn DiceRng,
        log: &mut dyn LogSink,
    ) -> Result<()> {
        let Some(space) = state.space() else {
            return Ok(());
        };
        let start = state.combatants[actor].position();
        let budget = state.combatants[actor].speed_left;
        let blocked: Vec<Position> = state
            .combatants
            .iter()
            .enumerate()
            .filter(|(index, combatant)| *index != actor && !combatant.is_dead())
            .map(|(_, combatant)| combatant.position())
            .collect();
        let spatial_route = engine::spatial_route_query(state, actor);
        let mut best: Option<(i32, u32, Position)> = None;
        for position in space.zone_positions(zone) {
            if position == start || blocked.contains(&position) {
                continue;
            }
            let Some(cost) = spatial_route
                .as_ref()
                .map(|query| query.cost_within(&position, budget))
                .unwrap_or_else(|| {
                    space
                        .route_cost(&start, &position, &blocked)
                        .filter(|&cost| cost <= budget)
                })
            else {
                continue;
            };
            let threat = if state.zones.is_empty() {
                0
            } else {
                engine::zone_threat_at(state, &position, actor)
            };
            let better = best.as_ref().is_none_or(|(best_cost, best_threat, _)| {
                cost < *best_cost || (cost == *best_cost && threat < *best_threat)
            });
            if better {
                best = Some((cost, threat, position));
            }
        }
        let Some((_, _, destination)) = best else {
            return Ok(());
        };
        let move_target = match &destination {
            Position::Cell { x, y } => engine::MoveTarget::Cell(*x, *y),
            Position::Zone { zone } => engine::MoveTarget::Zone(zone.clone()),
        };
        engine::move_to_at(state, actor, &move_target, false, rng, log)
    }
}

pub use tactics::{
    BehaviourProfile, BehaviourRole, CandidateEvaluation, CandidateKind, MovePurpose,
    RejectedCandidate, SearchConfig, SearchDecision, SearchFailure, SearchFallbackReason,
    SearchPlanner, SearchStats, TacticalPlan, TargetProfile, UtilityTerms, UtilityWeights,
    MAX_MOVEMENT_CANDIDATES,
};

mod plan;
pub mod tactics;

use plan::*;
