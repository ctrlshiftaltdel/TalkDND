use super::effects::EffectContext;
use super::triggers::{format_signed_term, spellcasting_check_modifier};
use super::*;

// ---------------------------------------------------------------------------
// Dispel magic (docs/SPELLCASTING.md §10)
// ---------------------------------------------------------------------------

/// One ongoing spell on the target, grouped by `(source, created_by, level)`.
#[derive(Debug, Clone)]
struct DispelItem {
    /// Name of the creature that cast the ongoing spell.
    source: String,
    /// Ability id that created the condition(s).
    created_by: String,
    level: i32,
    spell_name: String,
    /// The item is the target's own concentration spell.
    own_concentration: bool,
}

/// Effective level of one condition: the paid ring, then the ability's base
/// ring (only when it is a real ring), then the spell's intrinsic level.
/// `spell.level` is mandatory, so the returned value is only `None` for a
/// non-spell ability, which callers filter out before this point.
fn resolved_level(ability: &Ability, stored: Option<u32>) -> Option<i32> {
    stored
        .map(|level| level as i32)
        .or_else(|| ability.slot_level.filter(|level| *level > 0))
        .or_else(|| ability.spell.as_ref().map(|spell| i32::from(spell.level)))
}

/// Group key `(source, created_by, level)` for one active condition, or `None`
/// when it is not a spell condition at all (no creator, unknown creator or no
/// `spell` metadata).
fn condition_group(
    state: &EncounterState,
    condition: &ActiveCondition,
) -> Option<(String, String, i32)> {
    let created_by = condition.created_by.clone()?;
    let ability = state.content.abilities.get(&created_by)?;
    ability.spell.as_ref()?;
    let source = condition.source.clone()?;
    let level = resolved_level(ability, condition.cast_level)?;
    Some((source, created_by, level))
}

pub(super) fn resolve_dispel_magic(
    state: &mut EncounterState,
    context: &EffectContext,
    effect: &crate::content::schema::DispelMagicEffect,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let caster = context.actor;
    let target = match context.target {
        Some(target) => target,
        None => bail!("dispel_magic needs a creature target"),
    };
    let slot = match context.source.as_ref().and_then(|source| source.slot_level) {
        Some(slot) => slot,
        None => bail!("dispel_magic requires the caster's spell slot level"),
    };
    let auto_max = if effect.scale_with_slot {
        i32::from(effect.auto_max_level).max(slot)
    } else {
        i32::from(effect.auto_max_level)
    };
    let caster_name = state.combatants[caster].name.clone();
    let target_name = state.combatants[target].name.clone();

    // --- Group the target's spell conditions into items. -------------------
    let mut items: Vec<DispelItem> = Vec::new();
    let conditions = state.combatants[target].conditions.clone();
    for condition in &conditions {
        let Some(created_by) = condition.created_by.clone() else {
            continue; // ordinary condition: silently ignored
        };
        let Some(ability) = state.content.abilities.get(&created_by) else {
            continue; // unknown creator: silently ignored
        };
        if ability.spell.is_none() {
            continue; // not a spell: silently ignored
        }
        let Some(source) = condition.source.clone() else {
            log.log(format_args!(
                "DISPEL SKIP: {} (unknown source)",
                condition.condition
            ));
            continue;
        };
        if state.find_index(&source).is_err() {
            log.log(format_args!(
                "DISPEL SKIP: {} (unknown source)",
                condition.condition
            ));
            continue;
        }
        let Some(level) = resolved_level(ability, condition.cast_level) else {
            log.log(format_args!(
                "DISPEL SKIP: {} (unknown level)",
                ability.display_name()
            ));
            continue;
        };
        let already_grouped = items.iter().any(|item| {
            item.source == source && item.created_by == created_by && item.level == level
        });
        if !already_grouped {
            items.push(DispelItem {
                source,
                created_by,
                level,
                spell_name: ability.display_name().to_string(),
                own_concentration: false,
            });
        }
    }

    // --- The target's own concentration is an item even without a condition. --
    let own_concentration = state
        .concentration
        .get(&target_name)
        .and_then(|concentration| {
            let ability_id = concentration.ability.as_deref()?;
            if ability_id.starts_with(crate::long_cast::CONCENTRATION_PREFIX) {
                return None;
            }
            let ability = state.content.abilities.get(ability_id)?;
            ability.spell.as_ref()?;
            let level = resolved_level(ability, concentration.cast_level)?;
            Some((
                ability_id.to_string(),
                ability.display_name().to_string(),
                level,
            ))
        });
    if let Some((ability_id, spell_name, level)) = own_concentration {
        let existing = items.iter_mut().find(|item| {
            item.source == target_name && item.created_by == ability_id && item.level == level
        });
        match existing {
            Some(item) => item.own_concentration = true,
            None => items.push(DispelItem {
                source: target_name.clone(),
                created_by: ability_id,
                level,
                spell_name,
                own_concentration: true,
            }),
        }
    }

    // --- Stable order: (level, created_by, source). ------------------------
    items.sort_by(|a, b| {
        (a.level, &a.created_by, &a.source).cmp(&(b.level, &b.created_by, &b.source))
    });

    if items.is_empty() {
        log.log(format_args!(
            "DISPEL NONE: {target_name} has no dispellable spell"
        ));
        return Ok(());
    }

    for item in &items {
        // `break_concentration` may already have removed the conditions of a
        // later item on this target; a vanished item produces no line or roll.
        if !item_still_present(state, target, &target_name, item) {
            continue;
        }
        let spell_name = item.spell_name.clone();
        let level = item.level;
        let mut success = level <= auto_max;
        if !success {
            let dc = effect.check.dc_base
                + if effect.check.plus_spell_level {
                    level
                } else {
                    0
                };
            let die = rng.roll_die(20) as i32;
            let modifier = spellcasting_check_modifier(state, caster, &effect.check.ability);
            let total = die + modifier;
            success = total >= dc;
            log.log(format_args!(
                "DISPEL CHECK: {caster_name} d20 {die} {} = {total} vs DC {dc} {}",
                format_signed_term(modifier),
                if success { "success" } else { "failure" }
            ));
        }
        if success {
            log.log(format_args!(
                "DISPEL: {caster_name} ends {spell_name} (level {level}) on {target_name}"
            ));
            if item.own_concentration {
                log.log(format_args!(
                    "DISPEL CONCENTRATION: {target_name}'s concentration on {spell_name} ends"
                ));
                super::concentration::break_concentration_with_rng(state, target, rng, log);
            } else {
                remove_group_conditions(state, target, item, rng, log);
            }
        } else {
            log.log(format_args!(
                "DISPEL FAILED: {spell_name} (level {level}) remains on {target_name}"
            ));
        }
    }
    Ok(())
}

/// Whether at least one condition (or the concentration record) of this item
/// is still present after earlier items were resolved.
fn item_still_present(
    state: &EncounterState,
    target: usize,
    target_name: &str,
    item: &DispelItem,
) -> bool {
    let has_condition = state.combatants[target].conditions.iter().any(|condition| {
        condition_group(state, condition).is_some_and(|(source, created_by, level)| {
            source == item.source && created_by == item.created_by && level == item.level
        })
    });
    if has_condition {
        return true;
    }
    item.own_concentration
        && state
            .concentration
            .get(target_name)
            .and_then(|concentration| concentration.ability.as_deref())
            == Some(item.created_by.as_str())
}

/// Removes every condition on the target that belongs to this grouping key.
/// Does not touch `state.concentration` for spells the target merely benefits
/// from (DEC-B1-11 option A).
fn remove_group_conditions(
    state: &mut EncounterState,
    target: usize,
    item: &DispelItem,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    let indices: Vec<usize> = state.combatants[target]
        .conditions
        .iter()
        .enumerate()
        .filter(|(_, condition)| {
            condition_group(state, condition).is_some_and(|(source, created_by, level)| {
                source == item.source && created_by == item.created_by && level == item.level
            })
        })
        .map(|(index, _)| index)
        .collect();
    let mut removed = Vec::new();
    {
        let conditions = &mut state.combatants[target].conditions;
        for index in indices.into_iter().rev() {
            removed.push(conditions.remove(index).condition);
        }
    }
    for cond_id in removed.into_iter().rev() {
        handle_condition_removed(state, target, &cond_id, rng, log);
    }
    cleanup_linked_companion_conditions(
        state,
        target,
        &[(item.source.clone(), item.created_by.clone())],
        rng,
        log,
    );
}
