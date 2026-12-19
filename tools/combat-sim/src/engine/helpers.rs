use super::*;

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

pub(super) fn score_context(combatant: &CombatantState) -> ExprContext {
    let empty = BTreeMap::new();
    let scores = combatant.creature.abilities.as_ref().unwrap_or(&empty);
    let mut context = ExprContext::new()
        .with_ability_scores(scores)
        .with_prof(combatant.creature.proficiency_bonus())
        .with_level(combatant.creature.level());
    if let Some(spellcasting) = &combatant.creature.spellcasting {
        let modifier = combatant.creature.ability_modifier(spellcasting.ability);
        let attack = spellcasting
            .attack
            .unwrap_or(combatant.creature.proficiency_bonus() + modifier);
        let dc = spellcasting
            .dc
            .unwrap_or(8 + combatant.creature.proficiency_bonus() + modifier);
        context = context.with_spellcasting(Some(modifier), Some(attack), Some(dc));
    }
    context
}

pub(super) fn source_context(
    state: &EncounterState,
    actor: usize,
    source: Option<&EffectSource>,
    attack_mod: Option<i32>,
    slot_level: Option<i32>,
) -> ExprContext {
    let mut context = score_context(&state.combatants[actor]);
    if let Some(source) = source {
        if let Some(source_idx) = source.condition_source {
            if let Some(spellcasting) = &state.combatants[source_idx].creature.spellcasting {
                let modifier = state.combatants[source_idx]
                    .creature
                    .ability_modifier(spellcasting.ability);
                let attack = spellcasting.attack.unwrap_or(
                    state.combatants[source_idx].creature.proficiency_bonus() + modifier,
                );
                let dc = spellcasting.dc.unwrap_or(
                    8 + state.combatants[source_idx].creature.proficiency_bonus() + modifier,
                );
                context = context.with_spellcasting(Some(modifier), Some(attack), Some(dc));
            }
        }
        context = context.with_params(source.params.clone());
        if let Some(slot) = slot_level.or(source.slot_level) {
            context = context.with_slot_level(slot);
        }
        if let Some(amount) = source.amount {
            context = context.with_amount(amount);
        }
    } else if let Some(slot) = slot_level {
        context = context.with_slot_level(slot);
    }
    if let Some(attack_mod) = attack_mod {
        context = context.with_attack_mod(attack_mod);
    }
    context
}

pub(super) fn evaluate_value(
    context: &ExprContext,
    value: &ExprValue,
) -> Result<(String, DiceExpr)> {
    context.evaluate(&value.as_text())
}

pub(super) fn roll_value(
    context: &ExprContext,
    value: &ExprValue,
    crit: bool,
    rng: &mut dyn DiceRng,
) -> Result<(String, RollRecord)> {
    let (formula, expression) = evaluate_value(context, value)?;
    let record = if crit {
        expression.roll_doubled(rng)
    } else {
        expression.roll(rng)
    };
    Ok((formula, record))
}

pub(crate) fn ability_name_from_attack_kind(
    kind: AttackKind,
    creature: &CombatantState,
) -> Option<AbilityName> {
    match kind {
        AttackKind::Melee => Some(AbilityName::Str),
        AttackKind::Ranged => Some(AbilityName::Dex),
        AttackKind::MeleeOrRanged => {
            if creature.creature.ability_modifier(AbilityName::Str)
                >= creature.creature.ability_modifier(AbilityName::Dex)
            {
                Some(AbilityName::Str)
            } else {
                Some(AbilityName::Dex)
            }
        }
    }
}

pub(super) fn has_flag(state: &EncounterState, index: usize, flag: ConditionFlag) -> bool {
    let combatant = &state.combatants[index];
    if combatant.conditions.is_empty() {
        return false;
    }
    let mut stack: Vec<&str> = combatant
        .conditions
        .iter()
        .map(|active| active.condition.as_str())
        .collect();
    let mut seen: Vec<&str> = Vec::with_capacity(stack.len());
    while let Some(id) = stack.pop() {
        if seen.iter().any(|known| known.eq_ignore_ascii_case(id)) {
            continue;
        }
        seen.push(id);
        if let Some(def) = state.content.conditions.get(id) {
            if def.flags.contains(&flag) {
                return true;
            }
            stack.extend(def.implies.iter().map(String::as_str));
        }
    }
    false
}

pub(super) fn is_incapacitated(state: &EncounterState, index: usize) -> bool {
    has_flag(state, index, ConditionFlag::Incapacitated)
}

pub(super) fn has_condition_property<F>(state: &EncounterState, index: usize, pred: F) -> bool
where
    F: Fn(&crate::content::schema::ConditionDef) -> bool,
{
    let combatant = &state.combatants[index];
    if combatant.conditions.is_empty() {
        return false;
    }
    let mut stack: Vec<&str> = combatant
        .conditions
        .iter()
        .map(|active| active.condition.as_str())
        .collect();
    let mut seen: Vec<&str> = Vec::with_capacity(stack.len());
    while let Some(id) = stack.pop() {
        if seen.iter().any(|known| known.eq_ignore_ascii_case(id)) {
            continue;
        }
        seen.push(id);
        if let Some(def) = state.content.conditions.get(id) {
            if pred(def) {
                return true;
            }
            stack.extend(def.implies.iter().map(String::as_str));
        }
    }
    false
}

pub(super) fn ignores_difficult_terrain(state: &EncounterState, index: usize) -> bool {
    has_condition_property(state, index, |def| def.movement.ignore_difficult_terrain)
}

pub(super) fn has_speed_doubled(state: &EncounterState, index: usize) -> bool {
    has_condition_property(state, index, |def| def.movement.speed_doubled)
}

/// The condition id used for the additive exhaustion level.
pub fn exhaustion_condition_id(state: &EncounterState) -> &str {
    state
        .content
        .rules
        .exhaustion
        .as_ref()
        .map(|rules| rules.condition_id())
        .unwrap_or("exhaustion")
}

pub(super) fn exact_index(state: &EncounterState, name: &str) -> Option<usize> {
    state
        .combatants
        .iter()
        .position(|combatant| combatant.name.eq_ignore_ascii_case(name))
}

/// Effective HP maximum after max-HP reductions and 2014 level-4 exhaustion.
pub fn effective_max_hp(state: &EncounterState, index: usize) -> i32 {
    let base =
        (state.combatants[index].max_hp - state.combatants[index].max_hp_reduction.max(0)).max(1);
    let halved_from = state
        .content
        .rules
        .exhaustion
        .as_ref()
        .and_then(|rules| rules.hp_max_halved_from);
    if halved_from.is_some_and(|level| state.combatants[index].exhaustion_level >= level) {
        (base / 2).max(1)
    } else {
        base
    }
}

/// HP at or below half of the effective maximum. This is a derived status:
/// it is always current after damage, healing or temporary-HP changes without
/// writing an extra state flag.
pub fn is_bloodied(state: &EncounterState, index: usize) -> bool {
    let max = effective_max_hp(state, index);
    state.combatants[index].hp <= max / 2
}

pub(super) fn exhaustion_d20_penalty(state: &EncounterState, index: usize) -> i32 {
    let level = state.combatants[index].exhaustion_level;
    if level == 0 {
        return 0;
    }
    let per_level = state
        .content
        .rules
        .exhaustion
        .as_ref()
        .and_then(|rules| rules.d20_penalty_per_level)
        .unwrap_or(0)
        .max(0);
    -(per_level.saturating_mul(level as i32))
}

pub(super) fn exhaustion_attack_save_disadvantage(state: &EncounterState, index: usize) -> bool {
    let level = state.combatants[index].exhaustion_level;
    state
        .content
        .rules
        .exhaustion
        .as_ref()
        .and_then(|rules| rules.attack_save_disadvantage_from)
        .is_some_and(|from| level >= from)
}

pub(super) fn condition_behavior<'a>(
    state: &'a EncounterState,
    condition: &str,
) -> Option<&'a crate::content::schema::ConditionBehavior> {
    let behaviors = state.content.rules.condition_behaviors.as_ref()?;
    behaviors.get(condition).or_else(|| {
        behaviors
            .iter()
            .find(|(id, _)| id.eq_ignore_ascii_case(condition))
            .map(|(_, behavior)| behavior)
    })
}

pub(super) fn combatant_is_hidden(state: &EncounterState, index: usize) -> bool {
    state.combatants[index].conditions.iter().any(|active| {
        condition_behavior(state, &active.condition).is_some_and(|behavior| behavior.hidden)
    })
}

/// Whether a combatant carries a condition whose data marks it hidden from
/// sight (for example `hidden` or `invisible`). Used by concise text status.
pub fn combatant_is_unseen(state: &EncounterState, index: usize) -> bool {
    combatant_is_hidden(state, index)
}

/// Whether `source_name` is alive, not hidden and in line of sight of the
/// holder. Uses the same LOS kernel as the rest of the engine.
pub(super) fn source_is_visible(state: &EncounterState, holder: usize, source_name: &str) -> bool {
    let Some(source) = exact_index(state, source_name) else {
        return false;
    };
    if state.combatants[source].is_dead() || state.combatants[source].hp <= 0 {
        return false;
    }
    if combatant_is_hidden(state, source) {
        return false;
    }
    if source == holder {
        return true;
    }
    if let Some(sight) = spatial_line_of_sight(state, holder, source) {
        return sight.clear;
    }
    let Some(space) = state.space() else {
        return true;
    };
    let from = state.combatants[holder].position_ref();
    let to = state.combatants[source].position_ref();
    space.cover(from.as_ref(), to.as_ref()) != Cover::Total
}

pub(super) fn distance_from_source(
    state: &EncounterState,
    source: usize,
    position: &Position,
) -> Option<i32> {
    if spatial_query_enabled(state) {
        return spatial_distance_to_position(state, source, position);
    }
    let space = state.space()?;
    let source_position = state.combatants[source].position_ref();
    space.distance(source_position.as_ref(), position)
}

pub(super) fn ensure_frightened_move(
    state: &EncounterState,
    holder: usize,
    from: &Position,
    to: &Position,
) -> Result<()> {
    for active in &state.combatants[holder].conditions {
        if !condition_behavior(state, &active.condition)
            .is_some_and(|behavior| behavior.cannot_move_closer_to_source)
        {
            continue;
        }
        let Some(source) = active
            .source
            .as_deref()
            .or(active.linked.as_deref())
            .and_then(|name| exact_index(state, name))
        else {
            continue;
        };
        if state.combatants[source].is_dead() {
            continue;
        }
        let Some(from_ft) = distance_from_source(state, source, from) else {
            continue;
        };
        let Some(to_ft) = distance_from_source(state, source, to) else {
            continue;
        };
        if to_ft < from_ft {
            bail!(
                "`{}` can't willingly move closer to the source of fear",
                state.combatants[holder].name
            );
        }
    }
    Ok(())
}

/// The charmer recorded by a `cannot_target_source` condition, if it is still
/// alive. Supports both the structured `source` and the older `linked` field.
pub(super) fn charmed_source_name(state: &EncounterState, holder: usize) -> Option<String> {
    state.combatants[holder]
        .conditions
        .iter()
        .filter_map(|active| {
            if !condition_behavior(state, &active.condition)
                .is_some_and(|behavior| behavior.cannot_target_source)
            {
                return None;
            }
            let name = active
                .source
                .as_deref()
                .or(active.linked.as_deref())?
                .to_string();
            let source = exact_index(state, &name)?;
            (!state.combatants[source].is_dead()).then_some(name)
        })
        .next()
}

pub(super) fn ensure_not_charmed_target(
    state: &EncounterState,
    holder: usize,
    target: usize,
    damaging: bool,
) -> Result<()> {
    if !damaging {
        return Ok(());
    }
    let Some(source) = charmed_source_name(state, holder) else {
        return Ok(());
    };
    if state.combatants[target].name.eq_ignore_ascii_case(&source) {
        bail!(
            "`{}` is charmed by `{}` and cannot attack or target it with damaging effects",
            state.combatants[holder].name,
            source
        );
    }
    Ok(())
}

pub(super) fn effects_have_teleport(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| match effect {
        Effect::Teleport(_) => true,
        Effect::Save(save) => {
            effects_have_teleport(&save.on_fail) || effects_have_teleport(&save.on_success)
        }
        Effect::Choice(branches) => branches.iter().any(|branch| effects_have_teleport(branch)),
        Effect::If(branch) => {
            effects_have_teleport(&branch.then) || effects_have_teleport(&branch.otherwise)
        }
        _ => false,
    })
}

pub(super) fn effects_have_attack(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| match effect {
        Effect::Attack(_) => true,
        Effect::Save(save) => {
            effects_have_attack(&save.on_fail) || effects_have_attack(&save.on_success)
        }
        Effect::Choice(branches) => branches.iter().any(|branch| effects_have_attack(branch)),
        Effect::If(branch) => {
            effects_have_attack(&branch.then) || effects_have_attack(&branch.otherwise)
        }
        _ => false,
    })
}

pub(super) fn effects_have_damage(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| match effect {
        Effect::Damage(_) | Effect::Kill(_) => true,
        Effect::Attack(attack) => {
            !attack.damage.is_empty()
                || effects_have_damage(&attack.on_hit)
                || effects_have_damage(&attack.on_miss)
        }
        Effect::Save(save) => {
            effects_have_damage(&save.on_fail) || effects_have_damage(&save.on_success)
        }
        Effect::Choice(branches) => branches.iter().any(|branch| effects_have_damage(branch)),
        Effect::If(branch) => {
            effects_have_damage(&branch.then) || effects_have_damage(&branch.otherwise)
        }
        _ => false,
    })
}

pub(crate) fn is_controlled_mount(state: &EncounterState, index: usize) -> bool {
    let mount_name = &state.combatants[index].name;
    state
        .combatants
        .iter()
        .enumerate()
        .any(|(rider_idx, rider)| {
            !rider.dormant
                && !rider.is_dead()
                && rider.hp > 0
                && !is_incapacitated(state, rider_idx)
                && rider.mount.as_ref().is_some_and(|link| {
                    link.controlled && link.mount_name.eq_ignore_ascii_case(mount_name)
                })
        })
}

pub(super) fn ensure_can_act(state: &EncounterState, index: usize) -> Result<()> {
    ensure_mobile_actor(state, index)?;
    if is_controlled_mount(state, index) {
        bail!("a controlled mount can only Dash, Disengage or Dodge");
    }
    Ok(())
}

pub(super) fn ensure_mobile_actor(state: &EncounterState, index: usize) -> Result<()> {
    let combatant = &state.combatants[index];
    if combatant.dormant {
        bail!(
            "`{}` is dormant and cannot act until activated",
            combatant.name
        );
    }
    if combatant.is_dead() {
        bail!("`{}` is dead", combatant.name);
    }
    if combatant.hp <= 0 {
        bail!("`{}` has 0 HP and cannot act", combatant.name);
    }
    if is_incapacitated(state, index) {
        bail!("`{}` is incapacitated and cannot act", combatant.name);
    }
    Ok(())
}

pub(crate) fn is_untargetable(state: &EncounterState, index: usize) -> bool {
    state.combatants[index].conditions.iter().any(|active| {
        state
            .content
            .conditions
            .get(&active.condition)
            .is_some_and(|def| def.targeting.untargetable)
    })
}

pub(crate) fn actor_cannot_target_others(state: &EncounterState, actor: usize) -> bool {
    state.combatants[actor].conditions.iter().any(|active| {
        state
            .content
            .conditions
            .get(&active.condition)
            .is_some_and(|def| def.targeting.cannot_target_others)
    })
}

pub(crate) fn actor_is_silenced(state: &EncounterState, actor: usize) -> bool {
    let by_condition = state.combatants[actor].conditions.iter().any(|active| {
        state
            .content
            .conditions
            .get(&active.condition)
            .is_some_and(|def| def.targeting.blocks_verbal_spells)
    });
    by_condition || zones::combatant_in_silenced_zone(state, actor)
}

pub(super) fn ensure_can_target_other(
    state: &EncounterState,
    actor: usize,
    target: usize,
) -> Result<()> {
    if actor == target {
        return Ok(());
    }
    if actor_cannot_target_others(state, actor) {
        bail!(
            "`{}` cannot target or affect creatures outside its enclosure",
            state.combatants[actor].name
        );
    }
    Ok(())
}

pub(super) fn ensure_targetable(state: &EncounterState, index: usize) -> Result<()> {
    let combatant = &state.combatants[index];
    if combatant.dormant {
        bail!(
            "`{}` is dormant and cannot be targeted until activated",
            combatant.name
        );
    }
    if combatant.is_dead() {
        bail!("`{}` is already dead", combatant.name);
    }
    if is_untargetable(state, index) {
        bail!(
            "`{}` is untargetable (banished or removed from the battlefield)",
            combatant.name
        );
    }
    Ok(())
}

pub(super) fn hostile_to(state: &EncounterState, a: usize, b: usize) -> bool {
    state.combatants[a].side != state.combatants[b].side
}

/// Effective ability range in feet, applying `spell.cantrip_scaling.range_by_character_level`
/// when present for the actor's level (e.g. 2024 Spare the Dying: 15/30/60/120 ft).
pub(super) fn effective_ability_range(
    state: &EncounterState,
    actor: usize,
    ability: &Ability,
) -> Option<i32> {
    if let Some(table) = ability
        .spell
        .as_ref()
        .and_then(|s| s.cantrip_scaling.as_ref())
        .map(|c| &c.range_by_character_level)
        .filter(|t| !t.is_empty())
    {
        let level = state.combatants[actor]
            .creature
            .level
            .unwrap_or(1)
            .clamp(1, i32::from(u8::MAX)) as u8;
        if let Some((_, &scaled)) = table.iter().rev().find(|(&tier, _)| level >= tier) {
            return Some(scaled);
        }
    }
    ability.range
}
