use super::*;

// ---------------------------------------------------------------------------
// Predicates
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) struct AttackFacts {
    pub(super) kind: AttackKind,
    pub(super) properties: Vec<AttackProperty>,
    pub(super) ability: Option<AbilityName>,
    pub(super) tags: Vec<String>,
}

impl Default for AttackFacts {
    fn default() -> Self {
        Self {
            kind: AttackKind::Melee,
            properties: Vec::new(),
            ability: None,
            tags: Vec::new(),
        }
    }
}

impl AttackFacts {
    fn has_property(&self, property: AttackProperty) -> bool {
        if self.properties.contains(&property) {
            return true;
        }
        property == AttackProperty::Ranged && self.kind == AttackKind::Ranged
    }
}

#[derive(Debug, Clone)]
pub(super) struct PredicateContext {
    /// Owner of the modifier/condition being evaluated.
    pub(super) self_idx: usize,
    /// Creature performing the current action.
    pub(super) actor: usize,
    pub(super) target: Option<usize>,
    pub(super) attacker: Option<usize>,
    pub(super) linked: Option<String>,
    pub(super) source: Option<String>,
    pub(super) attack: AttackFacts,
    pub(super) has_advantage: bool,
    pub(super) has_disadvantage: bool,
    pub(super) damage_dealt: i32,
    pub(super) slot_level: Option<i32>,
    pub(super) current_attack_total: Option<i32>,
    pub(super) current_ac: Option<i32>,
    pub(super) ability: Option<AbilityName>,
    pub(super) skill: Option<String>,
    pub(super) damage_type: Option<String>,
    pub(super) source_tags: Vec<String>,
    pub(super) source_has_any_component: bool,
}

impl PredicateContext {
    pub(super) fn for_owner(index: usize) -> Self {
        Self {
            self_idx: index,
            actor: index,
            target: None,
            attacker: None,
            linked: None,
            source: None,
            attack: AttackFacts::default(),
            has_advantage: false,
            has_disadvantage: false,
            damage_dealt: 0,
            slot_level: None,
            current_attack_total: None,
            current_ac: None,
            ability: None,
            skill: None,
            damage_type: None,
            source_tags: Vec::new(),
            source_has_any_component: false,
        }
    }
}

pub(super) fn eval_predicate(
    state: &EncounterState,
    predicate: &Predicate,
    context: &PredicateContext,
) -> bool {
    match predicate {
        Predicate::All(items) => items
            .iter()
            .all(|item| eval_predicate(state, item, context)),
        Predicate::Any(items) => items
            .iter()
            .any(|item| eval_predicate(state, item, context)),
        Predicate::Not(item) => !eval_predicate(state, item, context),
        Predicate::HasAdvantage(flag) => context.has_advantage == flag.get(),
        Predicate::HasDisadvantage(flag) => context.has_disadvantage == flag.get(),
        Predicate::AllyWithin5OfTarget(flag) => {
            let value = ally_within_5(state, context.actor, context.target);
            value == flag.get()
        }
        Predicate::TargetHasCondition(condition) => context.target.is_some_and(|target| {
            state.combatants[target].has_condition(&state.content, condition)
        }),
        Predicate::SelfHasCondition(condition) => {
            state.combatants[context.self_idx].has_condition(&state.content, condition)
        }
        Predicate::AttackerWithin(feet) => {
            distance_between(state, context.attacker, context.target)
                .is_some_and(|distance| distance <= *feet)
        }
        Predicate::AttackerBeyond(feet) => {
            distance_between(state, context.attacker, context.target)
                .is_some_and(|distance| distance > *feet)
        }
        Predicate::LinkedIsAttacker(flag) => {
            let value = match (&context.linked, context.attacker) {
                (Some(linked), Some(attacker)) => {
                    state.combatants[attacker].name.eq_ignore_ascii_case(linked)
                }
                _ => false,
            };
            value == flag.get()
        }
        Predicate::LinkedIsTarget(flag) => {
            let value = match (&context.linked, context.target) {
                (Some(linked), Some(target)) => {
                    state.combatants[target].name.eq_ignore_ascii_case(linked)
                }
                _ => false,
            };
            value == flag.get()
        }
        Predicate::AttackHasProperty(properties) => properties
            .iter()
            .any(|property| context.attack.has_property(*property)),
        Predicate::AttackKind(kind) => context.attack.kind == *kind,
        Predicate::SelfHpBelowPct(percent) => hp_below_pct(state, context.self_idx, *percent),
        Predicate::TargetHpBelowPct(percent) => context
            .target
            .is_some_and(|target| hp_below_pct(state, target, *percent)),
        Predicate::TargetHpAtMost(limit) => context
            .target
            .is_some_and(|target| state.combatants[target].hp <= *limit),
        Predicate::Bloodied(flag) => is_bloodied(state, context.self_idx) == flag.get(),
        Predicate::TargetBloodied(flag) => context
            .target
            .is_some_and(|target| is_bloodied(state, target) == flag.get()),
        Predicate::SourceInLineOfSight(flag) => {
            let visible = context
                .source
                .as_deref()
                .is_none_or(|source| source_is_visible(state, context.self_idx, source));
            visible == flag.get()
        }
        Predicate::ExhaustionLevelMin(minimum) => {
            state.combatants[context.self_idx].exhaustion_level >= *minimum
        }
        Predicate::IsSpell(flag) => {
            let is_spell = context
                .source_tags
                .iter()
                .any(|tag| tag.eq_ignore_ascii_case("spell"));
            is_spell == flag.get()
        }
        Predicate::SourceHasTag(tag) => context
            .source_tags
            .iter()
            .any(|source| source.eq_ignore_ascii_case(tag)),
        Predicate::SlotLevelMin(minimum) => context.slot_level.unwrap_or(0) >= *minimum,
        Predicate::CastLevelAtLeast(minimum) => {
            context.slot_level.unwrap_or(0) >= i32::from(*minimum)
        }
        Predicate::DamageDealt(flag) => (context.damage_dealt > 0) == flag.get(),
        Predicate::WouldMissWithAcBonus(bonus) => {
            match (context.current_attack_total, context.current_ac) {
                (Some(total), Some(ac)) => total < ac.saturating_add(*bonus),
                _ => false,
            }
        }
        Predicate::TargetSizeMax(maximum) => context.target.is_some_and(|target| {
            check_size_limit(state.combatants[target].creature.size(), Some(*maximum))
        }),
        Predicate::SourceHasAnyComponent(flag) => context.source_has_any_component == flag.get(),
        Predicate::DamageType(types) => context.damage_type.as_deref().is_some_and(|raw| {
            raw.split(',').any(|dealt| {
                types
                    .iter()
                    .any(|expected| expected.as_str().eq_ignore_ascii_case(dealt.trim()))
            })
        }),
        Predicate::AttackerHasBlindsightOrTruesight(flag) => {
            let bypasses = match (context.attacker, context.target) {
                (Some(attacker), Some(target)) => {
                    let senses =
                        senses::parse_senses(state.combatants[attacker].creature.senses.as_deref());
                    senses::sense_distance(state, attacker, target).is_some_and(|distance| {
                        senses::senses_in_range(senses.blindsight, distance)
                            || senses::senses_in_range(senses.truesight, distance)
                    })
                }
                _ => false,
            };
            bypasses == flag.get()
        }
        Predicate::AttackerCreatureType(types) => context.attacker.is_some_and(|attacker| {
            creature_type_matches(
                state.combatants[attacker].creature.creature_type.as_deref(),
                types,
            )
        }),
        Predicate::TargetCreatureType(types) => context.target.is_some_and(|target| {
            creature_type_matches(
                state.combatants[target].creature.creature_type.as_deref(),
                types,
            )
        }),
        Predicate::CanSeeAttacker(flag) => {
            let visible = match (context.attacker, context.target) {
                (Some(attacker), Some(target)) => {
                    source_is_visible(state, target, &state.combatants[attacker].name)
                }
                _ => true,
            };
            visible == flag.get()
        }
        Predicate::AttackActionTaken(flag) => {
            let taken = attack_slots_used(state, context.actor) > 0
                || state.combatants[context.actor]
                    .once_used
                    .contains_key(&turn_key("attack_action_taken"));
            taken == flag.get()
        }
    }
}

pub(super) fn creature_type_matches(raw: Option<&str>, expected: &[String]) -> bool {
    let Some(raw) = raw else {
        return false;
    };
    let lower = raw.trim().to_ascii_lowercase();
    expected.iter().any(|candidate| {
        let cand = candidate.trim().to_ascii_lowercase();
        !cand.is_empty()
            && (lower == cand
                || lower
                    .strip_prefix(&cand)
                    .is_some_and(|rest| rest.starts_with([' ', '(', ',', '/'])))
    })
}

pub(super) fn hp_below_pct(state: &EncounterState, index: usize, percent: i32) -> bool {
    let max = effective_max_hp(state, index);
    if max <= 0 {
        return state.combatants[index].hp <= 0;
    }
    state.combatants[index].hp.saturating_mul(100) <= max.saturating_mul(percent)
}

pub(super) fn distance_between(
    state: &EncounterState,
    a: Option<usize>,
    b: Option<usize>,
) -> Option<i32> {
    let (a, b) = (a?, b?);
    let space = state.space()?;
    let from = state.combatants[a].position_ref();
    let to = state.combatants[b].position_ref();
    space.distance(from.as_ref(), to.as_ref())
}

pub(super) fn ally_within_5(state: &EncounterState, actor: usize, target: Option<usize>) -> bool {
    let Some(target) = target else {
        return false;
    };
    let Some(space) = state.space() else {
        return false;
    };
    let target_pos = state.combatants[target].position_ref();
    state
        .combatants
        .iter()
        .enumerate()
        .any(|(index, combatant)| {
            index != actor
                && index != target
                && combatant.side == state.combatants[actor].side
                && combatant.is_active()
                && !is_incapacitated(state, index)
                && {
                    let position = combatant.position_ref();
                    space
                        .distance(position.as_ref(), target_pos.as_ref())
                        .is_some_and(|distance| distance <= 5)
                }
        })
}
