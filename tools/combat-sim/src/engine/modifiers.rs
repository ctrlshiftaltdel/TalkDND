use super::*;

// ---------------------------------------------------------------------------
// Modifiers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) struct CollectedModifier {
    pub(super) modifier: Modifier,
    pub(super) label: String,
    pub(super) key: String,
    pub(super) origin_condition: Option<String>,
    pub(super) expr_owner: Option<usize>,
}

pub(super) fn aura_matches_recipient(
    state: &EncounterState,
    bearer: usize,
    recipient: usize,
    aura: &PassiveAura,
) -> bool {
    let bearer_state = &state.combatants[bearer];
    if !bearer_state.is_active() {
        return false;
    }
    if aura.active_while_conscious && (bearer_state.hp <= 0 || is_incapacitated(state, bearer)) {
        return false;
    }
    if bearer == recipient {
        return aura.include_self;
    }
    match aura.side {
        Some(TargetSide::Ally) => {
            if bearer_state.side != state.combatants[recipient].side {
                return false;
            }
        }
        Some(TargetSide::Enemy) => {
            if bearer_state.side == state.combatants[recipient].side {
                return false;
            }
        }
        Some(TargetSide::Any) | None => {}
    }
    if state.space().is_none() {
        return true;
    }
    distance_between(state, Some(bearer), Some(recipient))
        .is_some_and(|distance| distance <= aura.radius_ft)
}

pub(super) fn modifier_filter_matches(filter: &ModifierFilter, context: &PredicateContext) -> bool {
    if let Some(abilities) = &filter.ability {
        let matches = context
            .ability
            .is_some_and(|ability| abilities.contains(&ability));
        if !matches {
            return false;
        }
    }
    if let Some(skills) = &filter.skill {
        let matches = context.skill.as_deref().is_some_and(|skill| {
            skills
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(skill))
        });
        if !matches {
            return false;
        }
    }
    if let Some(types) = &filter.damage_type {
        let matches = context.damage_type.as_ref().is_some_and(|damage_type| {
            types
                .iter()
                .any(|candidate| candidate.as_str().eq_ignore_ascii_case(damage_type))
        });
        if !matches {
            return false;
        }
    }
    if let Some(kinds) = &filter.attack_kind {
        if !kinds.contains(&context.attack.kind) {
            return false;
        }
    }
    if let Some(tags) = &filter.tags {
        let matches = tags.iter().any(|tag| {
            context
                .source_tags
                .iter()
                .any(|source| source.eq_ignore_ascii_case(tag))
        });
        if !matches {
            return false;
        }
    }
    true
}

pub(super) fn modifier_once_available(
    state: &EncounterState,
    owner: usize,
    key: &str,
    once_per: Option<OncePer>,
) -> bool {
    match once_per {
        Some(OncePer::Turn) => !state.combatants[owner]
            .once_used
            .contains_key(&turn_key(key)),
        Some(OncePer::Round) => state.combatants[owner]
            .once_used
            .get(&round_key(key))
            .is_none_or(|round| *round != state.round),
        None => true,
    }
}

pub(super) fn collect_modifiers(
    state: &EncounterState,
    owner: usize,
    applies: ModifierApplies,
    context: &PredicateContext,
    source: Option<&EffectSource>,
) -> Vec<CollectedModifier> {
    let combatant = &state.combatants[owner];
    let mut out = Vec::new();
    let active = combatant.conditions.clone();
    for (instance_index, instance) in active.iter().enumerate() {
        let mut scoped = context.clone();
        scoped.linked = instance.linked.clone();
        scoped.source = instance.source.clone();
        let mut condition_ids = Vec::new();
        collect_condition_chain(&state.content, &instance.condition, &mut condition_ids);
        for condition_id in condition_ids {
            if state.combatants[owner].is_immune_to_condition(&condition_id)
                || condition_granted_immunity(state, owner, &condition_id).is_some()
            {
                continue;
            }
            let Some(def) = state.content.conditions.get(&condition_id) else {
                continue;
            };
            for (modifier_index, modifier) in def.modifiers.iter().enumerate() {
                if modifier.applies != applies {
                    continue;
                }
                if !modifier_filter_matches_opt(&modifier.filter, &scoped) {
                    continue;
                }
                if let Some(when) = &modifier.when {
                    if !eval_predicate(state, when, &scoped) {
                        continue;
                    }
                }
                let key = format!(
                    "condition:{}:{}:mod:{modifier_index}",
                    instance.condition, instance_index
                );
                if !modifier_once_available(state, owner, &key, modifier.once_per) {
                    continue;
                }
                out.push(CollectedModifier {
                    modifier: modifier.clone(),
                    label: def.display_name().to_string(),
                    key,
                    origin_condition: Some(instance.condition.clone()),
                    expr_owner: None,
                });
            }
        }
    }

    // Scan passive abilities without resolving (and cloning) every owned
    // action. Most creatures have no passive modifiers, so this avoids a large
    // amount of allocation on the attack hot path.
    let actions = combatant.creature.actions.as_deref().unwrap_or(&[]);
    let features = combatant.creature.features.as_deref().unwrap_or(&[]);
    for entry in actions.iter().chain(features.iter()) {
        let ability: &Ability = match entry {
            AbilityEntry::Inline(ability) => ability,
            AbilityEntry::Ref(reference) => {
                let Some(ability) = state.content.abilities.get(&reference.reference) else {
                    continue;
                };
                ability
            }
        };
        if ability.activation != Activation::Passive || ability.modifiers.is_empty() {
            continue;
        }
        for (modifier_index, modifier) in ability.modifiers.iter().enumerate() {
            if modifier.applies != applies {
                continue;
            }
            if !modifier_filter_matches_opt(&modifier.filter, context) {
                continue;
            }
            if let Some(when) = &modifier.when {
                if !eval_predicate(state, when, context) {
                    continue;
                }
            }
            let key = format!("ability:{}:mod:{modifier_index}", ability.id);
            if !modifier_once_available(state, owner, &key, modifier.once_per) {
                continue;
            }
            out.push(CollectedModifier {
                modifier: modifier.clone(),
                label: ability.display_name().to_string(),
                key,
                origin_condition: None,
                expr_owner: None,
            });
        }
    }

    // Scan passive auras from all active bearers in range (same-id auras do not stack;
    // highest CHA modifier bearer wins when multiple overlap).
    let mut best_auras: BTreeMap<(String, usize), (i32, CollectedModifier)> = BTreeMap::new();
    for (bearer_idx, bearer) in state.combatants.iter().enumerate() {
        let b_actions = bearer.creature.actions.as_deref().unwrap_or(&[]);
        let b_features = bearer.creature.features.as_deref().unwrap_or(&[]);
        for entry in b_actions.iter().chain(b_features.iter()) {
            let ability: &Ability = match entry {
                AbilityEntry::Inline(ability) => ability,
                AbilityEntry::Ref(reference) => {
                    let Some(ability) = state.content.abilities.get(&reference.reference) else {
                        continue;
                    };
                    ability
                }
            };
            if ability.activation != Activation::Passive {
                continue;
            }
            let Some(aura) = &ability.aura else {
                continue;
            };
            if aura.modifiers.is_empty() || !aura_matches_recipient(state, bearer_idx, owner, aura)
            {
                continue;
            }
            let rank = bearer.creature.ability_modifier(AbilityName::Cha);
            for (modifier_index, modifier) in aura.modifiers.iter().enumerate() {
                if modifier.applies != applies {
                    continue;
                }
                if !modifier_filter_matches_opt(&modifier.filter, context) {
                    continue;
                }
                if let Some(when) = &modifier.when {
                    if !eval_predicate(state, when, context) {
                        continue;
                    }
                }
                let key = format!(
                    "aura:{}:bearer:{bearer_idx}:mod:{modifier_index}",
                    ability.id
                );
                if !modifier_once_available(state, owner, &key, modifier.once_per) {
                    continue;
                }
                let collected = CollectedModifier {
                    modifier: modifier.clone(),
                    label: format!("{} ({})", ability.display_name(), bearer.name),
                    key,
                    origin_condition: None,
                    expr_owner: Some(bearer_idx),
                };
                let dedup_key = (ability.id.clone(), modifier_index);
                match best_auras.get(&dedup_key) {
                    Some((prev_rank, _)) if *prev_rank >= rank => {}
                    _ => {
                        best_auras.insert(dedup_key, (rank, collected));
                    }
                }
            }
        }
    }
    for (_, (_, collected)) in best_auras {
        out.push(collected);
    }

    if let Some(source) = source {
        for (modifier_index, modifier) in source.modifiers.iter().enumerate() {
            if modifier.applies != applies {
                continue;
            }
            if !modifier_filter_matches_opt(&modifier.filter, context) {
                continue;
            }
            if let Some(when) = &modifier.when {
                if !eval_predicate(state, when, context) {
                    continue;
                }
            }
            let key = format!("source:{}:mod:{modifier_index}", source.id);
            if !modifier_once_available(state, owner, &key, modifier.once_per) {
                continue;
            }
            out.push(CollectedModifier {
                modifier: modifier.clone(),
                label: source.name.clone(),
                key,
                origin_condition: None,
                expr_owner: None,
            });
        }
    }
    out
}

pub(super) fn modifier_filter_matches_opt(
    filter: &Option<ModifierFilter>,
    context: &PredicateContext,
) -> bool {
    filter
        .as_ref()
        .is_none_or(|filter| modifier_filter_matches(filter, context))
}

pub(super) fn collect_condition_chain(content: &ContentRegistry, id: &str, out: &mut Vec<String>) {
    if out.iter().any(|known| known.eq_ignore_ascii_case(id)) {
        return;
    }
    out.push(id.to_string());
    if let Some(def) = content.conditions.get(id) {
        for implied in &def.implies {
            collect_condition_chain(content, implied, out);
        }
    }
}

pub(super) fn modifier_available(
    state: &EncounterState,
    combatant: &CombatantState,
    collected: &CollectedModifier,
    once_per: Option<OncePer>,
) -> bool {
    match once_per {
        Some(OncePer::Turn) => !combatant.once_used.contains_key(&turn_key(&collected.key)),
        Some(OncePer::Round) => combatant
            .once_used
            .get(&round_key(&collected.key))
            .is_none_or(|round| *round != state.round),
        None => true,
    }
}

pub(super) fn mark_once(
    combatant: &mut CombatantState,
    key: &str,
    once_per: Option<OncePer>,
    round: u32,
) {
    match once_per {
        Some(OncePer::Turn) => {
            combatant.once_used.insert(turn_key(key), round);
        }
        Some(OncePer::Round) => {
            combatant.once_used.insert(round_key(key), round);
        }
        None => {}
    }
}

pub(super) fn turn_key(key: &str) -> String {
    format!("turn:{key}")
}

pub(super) fn round_key(key: &str) -> String {
    format!("round:{key}")
}

pub(super) fn consume_modifier_source(
    state: &mut EncounterState,
    owner: usize,
    collected: &CollectedModifier,
    log: &mut dyn LogSink,
) {
    if let Some(condition) = &collected.origin_condition {
        let name = state.combatants[owner].name.clone();
        let before = state.combatants[owner].conditions.len();
        state.combatants[owner]
            .conditions
            .retain(|active| !active.condition.eq_ignore_ascii_case(condition));
        if state.combatants[owner].conditions.len() != before {
            log.log(format_args!("{name} is no longer {condition}"));
        }
    }
    mark_once(
        &mut state.combatants[owner],
        &collected.key,
        None,
        state.round,
    );
}

pub(super) fn finish_collected_modifiers(
    state: &mut EncounterState,
    owner: usize,
    applies: ModifierApplies,
    context: &PredicateContext,
    source: Option<&EffectSource>,
    log: &mut dyn LogSink,
) {
    let collected = collect_modifiers(state, owner, applies, context, source);
    for modifier in collected {
        if let Some(once_per) = modifier.modifier.once_per {
            mark_once(
                &mut state.combatants[owner],
                &modifier.key,
                Some(once_per),
                state.round,
            );
        }
        if modifier.modifier.consume {
            consume_modifier_source(state, owner, &modifier, log);
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct BonusTerm {
    pub(super) label: String,
    pub(super) record: RollRecord,
}

pub(super) fn flat_bonus_term(value: i32, label: impl Into<String>) -> BonusTerm {
    BonusTerm {
        label: label.into(),
        record: RollRecord {
            formula: value.to_string(),
            dice: Vec::new(),
            modifier: value,
            total: value,
            text: value.to_string(),
        },
    }
}

pub(super) fn negate_roll_record(mut record: RollRecord) -> RollRecord {
    record.total = -record.total;
    record.modifier = -record.modifier;
    if let Some((lhs, _)) = record.text.split_once('=') {
        record.text = format!("-{lhs}={}", record.total);
    } else {
        record.text = record.total.to_string();
    }
    record
}

pub(super) fn roll_bonus_terms(
    state: &EncounterState,
    owner: usize,
    modifiers: &[CollectedModifier],
    rng: &mut dyn DiceRng,
) -> Result<Vec<BonusTerm>> {
    let default_context = score_context(&state.combatants[owner]);
    let mut terms = Vec::new();
    for collected in modifiers {
        let modifier = &collected.modifier;
        let value = modifier
            .value
            .as_ref()
            .ok_or_else(|| anyhow!("modifier from `{}` has no value", collected.label))?;
        let owned_ctx;
        let context = if let Some(expr_owner) = collected.expr_owner {
            owned_ctx = score_context(&state.combatants[expr_owner]);
            &owned_ctx
        } else {
            &default_context
        };
        let (_, expression) = evaluate_value(context, value)?;
        let mut record = expression.roll(rng);
        if let Some(min_val) = modifier.min_value {
            if record.total < min_val {
                record.total = min_val;
                record.text = min_val.to_string();
            }
        }
        if modifier.effect == ModifierEffect::Penalty {
            record = negate_roll_record(record);
        }
        terms.push(BonusTerm {
            label: collected.label.clone(),
            record,
        });
    }
    Ok(terms)
}

pub(super) fn damage_roll_modifiers(
    state: &EncounterState,
    owner: usize,
    source: Option<&EffectSource>,
    attack: Option<&AttackFacts>,
    damage_type: Option<&str>,
    ability: Option<AbilityName>,
    rng: &mut dyn DiceRng,
) -> Result<(Option<BonusTerm>, Option<String>, Option<i32>)> {
    let context = PredicateContext {
        self_idx: owner,
        actor: owner,
        target: None,
        attacker: None,
        linked: None,
        source: None,
        attack: attack.cloned().unwrap_or_default(),
        has_advantage: false,
        has_disadvantage: false,
        damage_dealt: 0,
        slot_level: source.and_then(|source| source.slot_level),
        current_attack_total: None,
        current_ac: None,
        ability,
        skill: None,
        damage_type: damage_type.map(ToString::to_string),
        source_tags: source.map(|source| source.tags.clone()).unwrap_or_default(),
        source_has_any_component: false,
    };
    let modifiers = collect_modifiers(state, owner, ModifierApplies::DamageRoll, &context, source);
    let context_expr = score_context(&state.combatants[owner]);
    let mut total = 0;
    let mut labels = Vec::new();
    let mut halved_by = None;
    let mut min_total: Option<i32> = None;
    for collected in &modifiers {
        match collected.modifier.effect {
            ModifierEffect::Half => {
                if halved_by.is_none() {
                    halved_by = Some(collected.label.clone());
                }
            }
            ModifierEffect::Bonus | ModifierEffect::Penalty => {
                let sign = if collected.modifier.effect == ModifierEffect::Penalty {
                    -1
                } else {
                    1
                };
                if let Some(value) = &collected.modifier.value {
                    let owned_ctx;
                    let eval_ctx = if let Some(expr_owner) = collected.expr_owner {
                        owned_ctx = score_context(&state.combatants[expr_owner]);
                        &owned_ctx
                    } else {
                        &context_expr
                    };
                    let (_, expression) = evaluate_value(eval_ctx, value)?;
                    let record = expression.roll(rng);
                    let mut raw = record.total;
                    if let Some(min_val) = collected.modifier.min_value {
                        raw = raw.max(min_val);
                    }
                    let delta = sign * raw;
                    total += delta;
                    labels.push(format!("{delta:+}[{}]", collected.label));
                }
                if let Some(floor) = collected.modifier.min_total {
                    min_total = Some(min_total.map_or(floor, |current| current.max(floor)));
                }
            }
            _ => continue,
        }
    }
    let bonus = if total == 0 {
        None
    } else {
        Some(BonusTerm {
            label: labels.join(","),
            record: RollRecord {
                formula: "bonus".to_string(),
                dice: Vec::new(),
                modifier: total,
                total,
                text: format!("{total:+}"),
            },
        })
    };
    Ok((bonus, halved_by, min_total))
}
