//! Spell-turn, slot/point cost, manual confirmation, and cast planning.

use super::*;

// ---------------------------------------------------------------------------
// Ability use
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
/// The slot level implied by a spell-slot-N cost resource name.
pub(in crate::engine) fn cost_slot_level(resource: &str) -> Option<i32> {
    resource.strip_prefix("spell-slot-")?.parse().ok()
}

/// The ring level implied by an arcanum-N cost resource name.
pub(in crate::engine) fn cost_arcanum_level(resource: &str) -> Option<i32> {
    resource.strip_prefix("arcanum-")?.parse().ok()
}

/// Returns the current turn's marker to write after the cast is paid.
pub(in crate::engine) fn check_spell_turn(
    state: &EncounterState,
    actor: usize,
    ability: &Ability,
    cost: Option<&AbilityCost>,
    bonus_override: bool,
) -> Result<Option<&'static str>> {
    let has_tag = |name: &str| {
        ability
            .tags
            .iter()
            .any(|tag| tag.eq_ignore_ascii_case(name))
    };
    if state.current_index().is_none()
        || (ability.spell.is_none() && !has_tag("spell") && !uses_spell_slot(cost))
    {
        return Ok(None);
    }
    let used = &state.combatants[actor].once_used;
    let edition = state.content.ruleset.as_str();
    if edition == "2024" {
        return check_slot_spell_turn(state, actor, cost);
    }
    if edition != "2014" {
        return Ok(None);
    }
    let bonus = bonus_override
        || ability
            .spell
            .as_ref()
            .map_or(ability.activation == Activation::Bonus, |spell| {
                spell.casting_time.unit == CastingUnit::BonusAction
            });
    let action_cantrip = !bonus_override
        && ability.spell.as_ref().map_or(
            ability.activation == Activation::Action
                && (ability.slot_level == Some(0) || has_tag("cantrip")),
            |spell| {
                spell.level == 0
                    && spell.casting_time.unit == CastingUnit::Action
                    && spell.casting_time.amount.unwrap_or(1) == 1
            },
        );
    if action_cantrip {
        return Ok(None);
    }
    if used.contains_key(TURN_BONUS_SPELL) || (bonus && used.contains_key(TURN_OTHER_SPELL)) {
        bail!(
            "2014 allows only a one-action cantrip alongside a bonus-action spell on the same turn"
        );
    }
    Ok(Some(if bonus {
        TURN_BONUS_SPELL
    } else {
        TURN_OTHER_SPELL
    }))
}

pub(in crate::engine) fn check_slot_spell_turn(
    state: &EncounterState,
    actor: usize,
    cost: Option<&AbilityCost>,
) -> Result<Option<&'static str>> {
    if !uses_spell_slot(cost) || state.content.ruleset != "2024" || state.current_index().is_none()
    {
        return Ok(None);
    }
    if state.combatants[actor]
        .once_used
        .contains_key(TURN_SLOT_SPELL)
    {
        bail!("2024 allows expending only one spell slot to cast a spell on the same turn");
    }
    Ok(Some(TURN_SLOT_SPELL))
}

pub(in crate::engine) fn uses_spell_slot(cost: Option<&AbilityCost>) -> bool {
    cost.is_some_and(|cost| {
        cost.amount > 0
            && (cost_slot_level(&cost.resource).is_some_and(|level| level > 0)
                || cost.resource == "spell-points")
    })
}

pub(in crate::engine) fn spell_points_cost_for_level(
    state: &EncounterState,
    level: i32,
) -> Option<u32> {
    let lvl = u32::try_from(level).ok()?;
    let rule = state
        .content
        .rules
        .optional_rules
        .as_ref()
        .and_then(|o| o.spell_points.as_ref())
        .cloned()
        .unwrap_or_default();
    rule.cost_for_level(lvl)
        .and_then(|pts| u32::try_from(pts).ok())
}

pub(in crate::engine) fn record_spell_turn(
    state: &mut EncounterState,
    actor: usize,
    marker: Option<&str>,
) {
    if let Some(marker) = marker {
        state.combatants[actor].once_used.insert(marker.into(), 1);
    }
}

/// The settlement computed for one spell cast before any state mutation.
///
/// Built only for abilities that carry spell metadata; everything here is
/// decided up front so a rejected cast leaves no partial state behind.
#[derive(Debug, Default)]
pub(in crate::engine) struct SpellCastPlan {
    /// Resource actually charged (may be overridden by an explicit slot or spell points).
    pub(in crate::engine) cost: Option<AbilityCost>,
    /// Optional secondary resource (e.g. `spell-points-high-6..9` 1/long-rest gate).
    pub(in crate::engine) extra_cost: Option<AbilityCost>,
    /// Fallback per-encounter once-used key when `spell-points-high-N` resource is absent.
    pub(in crate::engine) high_level_once_key: Option<String>,
    /// Effective slot level for the slot-level context and SlotLevelMin.
    pub(in crate::engine) slot_level: Option<i32>,
    /// Replacement dice for the main damage/heal effect (upcast or cantrip
    /// scaling), if the data provides one.
    pub(in crate::engine) main_dice: Option<String>,
    /// Component declaration lines logged after the cast is committed.
    pub(in crate::engine) notes: Vec<String>,
    pub(in crate::engine) manual_followup: bool,
}

/// Whether the engine settles anything for this ability: one non-`Note`
/// effect in `ability.effects`, or in the zone triggers that can settle
/// (`on_appear` / `on_enter` / `on_move` / `on_turn_start` / `on_turn_end`).
///
/// `on_leave` is excluded: it can only carry `remove_condition` / `note`.
/// Only each list's top level is inspected; nested lists such as `on_fail`
/// do not count on their own.
fn has_automated_effects(ability: &Ability) -> bool {
    fn any_settling(effects: &[Effect]) -> bool {
        effects
            .iter()
            .any(|effect| !matches!(effect, Effect::Note(_)))
    }
    if any_settling(&ability.effects) {
        return true;
    }
    ability.zone.as_ref().is_some_and(|zone| {
        let triggers = &zone.triggers;
        !zone.tags.is_empty()
            || any_settling(&triggers.on_appear)
            || any_settling(&triggers.on_enter)
            || triggers
                .on_move
                .as_ref()
                .is_some_and(|on_move| any_settling(&on_move.effects))
            || any_settling(&triggers.on_turn_start)
            || any_settling(&triggers.on_turn_end)
            || any_settling(&triggers.on_end)
            || triggers
                .on_turn_end_side
                .as_ref()
                .is_some_and(|side| any_settling(&side.effects))
    })
}

pub(in crate::engine) fn check_manual_spell_cast(
    ability: &Ability,
    plan_has_manual_followup: bool,
    confirmation: Option<bool>,
) -> Result<bool> {
    let Some(confirmed) = confirmation else {
        // Library callers and already-pending commands use their original behavior.
        return Ok(false);
    };
    let spell = ability.spell.is_some()
        || ability
            .tags
            .iter()
            .any(|tag| tag.eq_ignore_ascii_case("spell"));
    let notes_only = !ability.effects.is_empty()
        && ability
            .effects
            .iter()
            .all(|effect| matches!(effect, Effect::Note(_)));
    // A spell only needs confirmation when the engine settles nothing for it.
    let requires_confirmation = plan_has_manual_followup
        || (spell && !has_automated_effects(ability) && (ability.manual.is_some() || notes_only));
    if requires_confirmation && !confirmed {
        bail!(
            "`{}` needs manual settlement. Confirm with --confirm-manual before spending actions or resources",
            ability.display_name()
        );
    }
    Ok(requires_confirmation)
}

/// A `dispel_magic` effect whose `check.ability` is `spellcasting` needs the
/// caster's own spellcasting attribute. This is a pre-cost check so a failure
/// leaves the action, slot and target state untouched (DEC-B1-7 option A).
pub(in crate::engine) fn ensure_dispel_caster_has_spellcasting(
    state: &EncounterState,
    actor: usize,
    ability: &Ability,
) -> Result<()> {
    if state.combatants[actor].creature.spellcasting.is_some() {
        return Ok(());
    }
    if effects_need_spellcasting_modifier(&ability.effects) {
        bail!(
            "`{}` checks the caster's spellcasting ability, but {} has no spellcasting attribute",
            ability.display_name(),
            state.combatants[actor].name
        );
    }
    Ok(())
}

fn effects_need_spellcasting_modifier(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| match effect {
        Effect::DispelMagic(dispel) => dispel.check.ability.eq_ignore_ascii_case("spellcasting"),
        Effect::Save(save) => {
            effects_need_spellcasting_modifier(&save.on_fail)
                || effects_need_spellcasting_modifier(&save.on_success)
        }
        Effect::Attack(attack) => {
            effects_need_spellcasting_modifier(&attack.on_hit)
                || effects_need_spellcasting_modifier(&attack.on_miss)
        }
        Effect::Check(check) => {
            effects_need_spellcasting_modifier(&check.on_success)
                || effects_need_spellcasting_modifier(&check.on_fail)
        }
        Effect::Choice(options) => options
            .iter()
            .any(|branch| effects_need_spellcasting_modifier(branch)),
        Effect::If(branch) => {
            effects_need_spellcasting_modifier(&branch.then)
                || effects_need_spellcasting_modifier(&branch.otherwise)
        }
        _ => false,
    })
}

/// Validates one spell cast against its spell metadata and computes the
/// effective cost, slot context and main-dice replacement (v1.6 T4).
///
/// Runs before any state mutation. Fails closed on: long casting times
/// (D-11), slots on cantrips/pact casters/Mystic Arcanum, slots below the
/// base ring, missing upcast table entries (D-6), and costly or consumed
/// materials declared without a material declaration (D-3/D-4).
pub(in crate::engine) fn plan_spell_cast(
    state: &EncounterState,
    actor: usize,
    resolved: &ResolvedAbility,
    cast: &CastParams,
    log: &mut dyn LogSink,
) -> Result<SpellCastPlan> {
    let ability = &resolved.ability;
    let spell = ability
        .spell
        .as_ref()
        .expect("plan_spell_cast is only called for spell abilities");
    let base_level = i32::from(spell.level);

    // A `dispel_magic` check that reads the caster's own spellcasting ability
    // cannot resolve without one; fail before any cost or state change.
    ensure_dispel_caster_has_spellcasting(state, actor, ability)?;

    // Minute/hour casting uses the campaign handoff and its own action path.
    let unit_name = match spell.casting_time.unit {
        crate::content::schema::CastingUnit::Minute => Some("minute"),
        crate::content::schema::CastingUnit::Hour => Some("hour"),
        _ => None,
    };
    if let Some(unit_name) = unit_name {
        let amount = spell
            .casting_time
            .amount
            .map(|amount| format!("{amount} "))
            .unwrap_or_default();
        bail!(
            "`{}` has a casting time of {amount}{unit_name}s and cannot be completed within a \
             combat round; use talkdnd time casting for a long spell",
            ability.display_name()
        );
    }

    // Classify the resolved cost resource: a spell-slot-N resource that
    // differs from the base ring is a pact-slot override written by spells
    // sync (T3); arcanum-N is Mystic Arcanum.
    let cost_slot = ability
        .cost
        .as_ref()
        .and_then(|cost| cost_slot_level(&cost.resource));
    let cost_arcanum = ability
        .cost
        .as_ref()
        .and_then(|cost| cost_arcanum_level(&cost.resource));
    let pact_level = cost_slot.filter(|level| *level != base_level);
    let mut plan = SpellCastPlan::default();

    if let Some(requested) = cast.slot_level {
        if let Some(ring) = cost_arcanum {
            bail!(
                "`{}` is a Mystic Arcanum spell and consumes arcanum-{ring}; \
                 --slot is not accepted",
                ability.display_name()
            );
        }
        if let Some(pact) = pact_level {
            bail!(
                "`{}` is cast with pact magic slots and can only be cast at slot level \
                 {pact}; --slot is not accepted",
                ability.display_name()
            );
        }
        if base_level == 0 {
            bail!(
                "`{}` is a cantrip and cannot be cast with a spell slot",
                ability.display_name()
            );
        }
        if requested < base_level {
            bail!(
                "--slot {requested} is below the base level {base_level} of `{}`",
                ability.display_name()
            );
        }
        if requested > 9 {
            bail!("--slot {requested} exceeds the highest spell slot level (9)",);
        }
        // An explicit slot request overrides the cost resource name (AC-1).
        let amount = ability.cost.as_ref().map(|cost| cost.amount).unwrap_or(1);
        plan.cost = Some(AbilityCost {
            resource: format!("spell-slot-{requested}"),
            amount,
            variable: false,
            min_amount: None,
        });
        plan.slot_level = Some(requested);
    } else {
        // Pact casters cast at their pact ring; arcanum at its own ring;
        // everyone else at the base ring.
        plan.slot_level = pact_level.or(cost_arcanum).or(ability.slot_level);
        plan.cost = ability.cost.clone();
    }

    // DMG Spell Points variant: rewrite standard `spell-slot-N` casts to
    // `spell-points` when active and the caster holds a `spell-points` pool.
    // Pact Magic and Mystic Arcanum stay untouched.
    if state.encounter_options.spell_points && pact_level.is_none() && cost_arcanum.is_none() {
        if let Some(cost) = plan.cost.as_ref() {
            if let Some(level) = cost_slot_level(&cost.resource).filter(|level| *level >= 1) {
                if state.combatants[actor]
                    .resources
                    .contains_key("spell-points")
                {
                    let pts = spell_points_cost_for_level(state, level).ok_or_else(|| {
                        anyhow!("no spell-points cost configured for spell level {level}")
                    })?;
                    let total_pts = pts.saturating_mul(cost.amount.max(1));
                    plan.cost = Some(AbilityCost {
                        resource: "spell-points".to_string(),
                        amount: total_pts,
                        variable: false,
                        min_amount: None,
                    });
                    if level >= 6 {
                        let high_res = format!("spell-points-high-{level}");
                        if state.combatants[actor].resources.contains_key(&high_res) {
                            plan.extra_cost = Some(AbilityCost {
                                resource: high_res,
                                amount: 1,
                                variable: false,
                                min_amount: None,
                            });
                        } else {
                            let once_key = format!("long_rest:spell-points-high-{level}");
                            let max_casts = state
                                .content
                                .rules
                                .optional_rules
                                .as_ref()
                                .and_then(|o| o.spell_points.as_ref())
                                .map(|sp| sp.max_high_level_casts())
                                .unwrap_or(1);
                            let used = state.combatants[actor]
                                .once_used
                                .get(&once_key)
                                .copied()
                                .unwrap_or(0) as u32;
                            if used >= max_casts {
                                bail!(
                                    "`{}` has already used its spell-points limit ({max_casts}) for level {level} spells until a long rest",
                                    state.combatants[actor].name
                                );
                            }
                            plan.high_level_once_key = Some(once_key);
                        }
                    }
                }
            }
        }
    }

    // Main-dice replacement (D-6). Arcanum never adds dice; cantrips grow
    // with character level; everything else looks up the upcast table.
    if base_level == 0 {
        if let Some(scaling) = &spell.cantrip_scaling {
            let level = state.combatants[actor].creature.level;
            if let Some(dice) = level.and_then(|level| {
                scaling
                    .dice_by_character_level
                    .iter()
                    .rev()
                    .find(|(key, _)| i32::from(**key) <= level)
                    .map(|(_, dice)| dice.clone())
            }) {
                plan.main_dice = Some(dice);
            }
        }
    } else if cost_arcanum.is_none() {
        if let Some(slot) = plan.slot_level {
            let entry = u8::try_from(slot).ok().and_then(|level| {
                spell
                    .upcast
                    .as_ref()
                    .and_then(|spec| spec.dice_by_level.get(&level))
            });
            match entry {
                Some(dice) => plan.main_dice = Some(dice.clone()),
                None if slot > base_level => match &spell.upcast {
                    Some(spec) if spec.dice_unchanged => {
                        log.log(format_args!(
                            "UPCAST: {} slot {slot} (no dice; effects scale)",
                            ability.display_name()
                        ));
                    }
                    Some(_) => bail!(
                        "`{}` has no upcast entry for slot level {slot}; \
                         refusing to guess (add it to spell.upcast.dice_by_level)",
                        ability.display_name()
                    ),
                    // Allowed, but the cast only produces base effects.
                    None => {
                        plan.manual_followup = true;
                        log.log(format_args!(
                            "UPCAST NOT MODELED: `{}` has no upcast table; casting at slot \
                             level {slot} produces base effects",
                            ability.display_name()
                        ));
                    }
                },
                None => {}
            }
        }
    }

    // Silence / verbal-component suppression (Wave B12): fail closed before
    // spending action or spell slot unless the DM passes --ignore-components
    // or Subtle Metamagic removes Verbal/Somatic components.
    let subtle = cast.metamagic == Some(crate::content::schema::MetamagicKind::Subtle);
    if spell.components.verbal && !cast.ignore_components && !subtle {
        let silenced_by_condition = state.combatants[actor].conditions.iter().any(|active| {
            state
                .content
                .conditions
                .get(&active.condition)
                .is_some_and(|def| def.targeting.blocks_verbal_spells)
        });
        if silenced_by_condition || zones::combatant_in_silenced_zone(state, actor) {
            bail!(
                "`{}` cannot cast `{}` because it requires a verbal component and the caster is silenced",
                state.combatants[actor].name,
                ability.display_name()
            );
        }
    }

    // Component declarations (D-3/D-4): only costly or consumed materials
    // demand a non-empty declaration; ignore-components is the DM override.
    let declared = cast
        .material
        .as_deref()
        .map(|text| !text.trim().is_empty())
        .unwrap_or(false);
    if declared {
        plan.notes.push(format!(
            "MATERIAL DECLARED: {}",
            cast.material.as_deref().unwrap_or_default().trim()
        ));
    }
    if let Some(material) = &spell.components.material {
        if material.cost_gp.is_some() || material.consumed {
            if cast.ignore_components {
                plan.notes.push(format!(
                    "COMPONENTS IGNORED: `{}` cast without a declared material component \
                     (DM override)",
                    ability.display_name()
                ));
            } else if !declared {
                let mut why = String::new();
                if let Some(cost) = material.cost_gp {
                    why.push_str(&format!("costs {cost} gp"));
                }
                if material.consumed {
                    if why.is_empty() {
                        why.push_str("is consumed");
                    } else {
                        why.push_str(" and is consumed");
                    }
                }
                bail!(
                    "`{}` needs a material component that {} (`{}`); declare it with a \
                     non-empty --material, or a DM may pass --ignore-components",
                    ability.display_name(),
                    why,
                    material.text
                );
            }
            if material.consumed {
                plan.notes
                    .push(format!("MATERIAL CONSUMED: {}", material.text));
            }
        }
    }

    // Validate the replacement dice now so a bad expression cannot fail
    // after the slot was already spent. The dice must also land on a main
    // damage/heal effect; otherwise the replacement in use_resolved_ability
    // would fail after the action and slot were already spent, so fail
    // closed here before any state mutation.
    if let Some(dice) = &plan.main_dice {
        evaluate_for_actor(
            state,
            actor,
            &ExprValue::Text(dice.clone()),
            &resolved.params,
            None,
            plan.slot_level,
        )
        .with_context(|| {
            format!(
                "`{}` upcast dice `{dice}` do not evaluate",
                ability.display_name()
            )
        })?;
        if replace_main_dice(&ability.effects, dice).is_none()
            && !ability
                .zone
                .as_ref()
                .is_some_and(zones::zone_has_scalable_main_dice)
            && !effects_have_weapon_enchant_scaling(state, &ability.effects)
        {
            bail!(
                "`{}` has no main damage or heal effect to scale with `{dice}`",
                ability.display_name()
            );
        }
    }
    Ok(plan)
}

pub(super) fn effects_have_weapon_enchant_scaling(
    state: &EncounterState,
    effects: &[Effect],
) -> bool {
    effects.iter().any(|effect| match effect {
        Effect::ApplyCondition(apply) => state
            .content
            .conditions
            .get(&apply.condition)
            .and_then(|def| def.weapon_enchant.as_ref())
            .is_some_and(|w| !w.dice_by_character_level.is_empty()),
        Effect::Choice(branches) => branches
            .iter()
            .any(|branch| effects_have_weapon_enchant_scaling(state, branch)),
        Effect::If(branch) => {
            effects_have_weapon_enchant_scaling(state, &branch.then)
                || effects_have_weapon_enchant_scaling(state, &branch.otherwise)
        }
        _ => false,
    })
}

/// Replaces the main damage/heal dice of the first matching effect
/// (attack damage, first save-on-fail damage, or heal). Returns None when
/// the effect list has no main damage/heal to scale; the caller fails closed.
pub(in crate::engine) fn replace_main_dice(effects: &[Effect], dice: &str) -> Option<Vec<Effect>> {
    for (index, effect) in effects.iter().enumerate() {
        match effect {
            Effect::Attack(attack) => {
                if attack.damage.is_empty() {
                    return None;
                }
                let mut patched = effects.to_vec();
                let mut attack = attack.clone();
                attack.damage[0].dice = ExprValue::Text(dice.to_string());
                patched[index] = Effect::Attack(attack);
                return Some(patched);
            }
            Effect::Save(save) => {
                let position = save
                    .on_fail
                    .iter()
                    .position(|effect| matches!(effect, Effect::Damage(_)))?;
                let mut patched = effects.to_vec();
                let mut save = save.clone();
                if let Effect::Damage(damage) = &mut save.on_fail[position] {
                    damage.dice = ExprValue::Text(dice.to_string());
                }
                patched[index] = Effect::Save(save);
                return Some(patched);
            }
            Effect::Damage(damage) => {
                let mut patched = effects.to_vec();
                let mut damage = damage.clone();
                damage.dice = ExprValue::Text(dice.to_string());
                patched[index] = Effect::Damage(damage);
                return Some(patched);
            }
            Effect::Heal(heal) if heal.dice.is_some() => {
                let mut patched = effects.to_vec();
                let mut heal = heal.clone();
                heal.dice = Some(ExprValue::Text(dice.to_string()));
                patched[index] = Effect::Heal(heal);
                return Some(patched);
            }
            Effect::TempHp(temp_hp) => {
                let mut patched = effects.to_vec();
                let mut temp_hp = temp_hp.clone();
                temp_hp.dice = ExprValue::Text(dice.to_string());
                patched[index] = Effect::TempHp(temp_hp);
                return Some(patched);
            }
            Effect::Choice(branches) => {
                let mut new_branches = Vec::with_capacity(branches.len());
                let mut any_replaced = false;
                for branch in branches {
                    if let Some(patched_branch) = replace_main_dice(branch, dice) {
                        new_branches.push(patched_branch);
                        any_replaced = true;
                    } else {
                        new_branches.push(branch.clone());
                    }
                }
                if any_replaced {
                    let mut patched = effects.to_vec();
                    patched[index] = Effect::Choice(new_branches);
                    return Some(patched);
                }
            }
            _ => {}
        }
    }
    None
}
