use super::*;

// ---------------------------------------------------------------------------
// Ability use
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
/// The slot level implied by a spell-slot-N cost resource name.
pub(super) fn cost_slot_level(resource: &str) -> Option<i32> {
    resource.strip_prefix("spell-slot-")?.parse().ok()
}

/// The ring level implied by an arcanum-N cost resource name.
pub(super) fn cost_arcanum_level(resource: &str) -> Option<i32> {
    resource.strip_prefix("arcanum-")?.parse().ok()
}

/// Returns the current turn's marker to write after the cast is paid.
pub(super) fn check_spell_turn(
    state: &EncounterState,
    actor: usize,
    ability: &Ability,
    cost: Option<&AbilityCost>,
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
    let bonus = ability
        .spell
        .as_ref()
        .map_or(ability.activation == Activation::Bonus, |spell| {
            spell.casting_time.unit == CastingUnit::BonusAction
        });
    let action_cantrip = ability.spell.as_ref().map_or(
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

pub(super) fn check_slot_spell_turn(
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

pub(super) fn uses_spell_slot(cost: Option<&AbilityCost>) -> bool {
    cost.is_some_and(|cost| {
        cost.amount > 0
            && (cost_slot_level(&cost.resource).is_some_and(|level| level > 0)
                || cost.resource == "spell-points")
    })
}

pub(super) fn spell_points_cost_for_level(state: &EncounterState, level: i32) -> Option<u32> {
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

pub(super) fn record_spell_turn(state: &mut EncounterState, actor: usize, marker: Option<&str>) {
    if let Some(marker) = marker {
        state.combatants[actor].once_used.insert(marker.into(), 1);
    }
}

/// The settlement computed for one spell cast before any state mutation.
///
/// Built only for abilities that carry spell metadata; everything here is
/// decided up front so a rejected cast leaves no partial state behind.
#[derive(Debug, Default)]
pub(super) struct SpellCastPlan {
    /// Resource actually charged (may be overridden by an explicit slot or spell points).
    pub(super) cost: Option<AbilityCost>,
    /// Optional secondary resource (e.g. `spell-points-high-6..9` 1/long-rest gate).
    pub(super) extra_cost: Option<AbilityCost>,
    /// Fallback per-encounter once-used key when `spell-points-high-N` resource is absent.
    pub(super) high_level_once_key: Option<String>,
    /// Effective slot level for the slot-level context and SlotLevelMin.
    pub(super) slot_level: Option<i32>,
    /// Replacement dice for the main damage/heal effect (upcast or cantrip
    /// scaling), if the data provides one.
    pub(super) main_dice: Option<String>,
    /// Component declaration lines logged after the cast is committed.
    pub(super) notes: Vec<String>,
    pub(super) manual_followup: bool,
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

pub(super) fn check_manual_spell_cast(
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
pub(super) fn ensure_dispel_caster_has_spellcasting(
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
pub(super) fn plan_spell_cast(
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
                    });
                    if level >= 6 {
                        let high_res = format!("spell-points-high-{level}");
                        if state.combatants[actor].resources.contains_key(&high_res) {
                            plan.extra_cost = Some(AbilityCost {
                                resource: high_res,
                                amount: 1,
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
    // spending action or spell slot unless the DM passes --ignore-components.
    if spell.components.verbal && !cast.ignore_components {
        let silenced_by_condition = state.combatants[actor].conditions.iter().any(|active| {
            state
                .content
                .conditions
                .get(&active.condition)
                .is_some_and(|def| def.blocks_verbal_spells)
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
        {
            bail!(
                "`{}` has no main damage or heal effect to scale with `{dice}`",
                ability.display_name()
            );
        }
    }
    Ok(plan)
}

/// Replaces the main damage/heal dice of the first matching effect
/// (attack damage, first save-on-fail damage, or heal). Returns None when
/// the effect list has no main damage/heal to scale; the caller fails closed.
pub(super) fn replace_main_dice(effects: &[Effect], dice: &str) -> Option<Vec<Effect>> {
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
            _ => {}
        }
    }
    None
}

/// Whether `ability` is an area whose origin is the caster and that resolves
/// creature effects. A self-targeted area whose effects are only manual notes
/// keeps the plain self path.
pub(crate) fn is_self_source_area(ability: &Ability) -> bool {
    ability.target.as_ref().map(|target| target.target_type) == Some(TargetType::SelfTarget)
        && ability.area.is_some()
        && !ability.effects.is_empty()
        && !ability
            .effects
            .iter()
            .all(|effect| matches!(effect, Effect::Note(_)))
}

pub(super) fn area_shape_label(shape: AreaShape) -> &'static str {
    match shape {
        AreaShape::Sphere => "sphere",
        AreaShape::Cone => "cone",
        AreaShape::Cube => "cube",
        AreaShape::Cylinder => "cylinder",
        AreaShape::Line => "line",
        AreaShape::Emanation => "emanation",
    }
}

fn facing_label(facing: Facing) -> &'static str {
    match facing {
        Facing::North => "north",
        Facing::East => "east",
        Facing::South => "south",
        Facing::West => "west",
    }
}

fn self_area_direction_hint(
    state: &EncounterState,
    actor: usize,
    ability: &Ability,
    shape: AreaShape,
) -> String {
    let caster = &state.combatants[actor].name;
    // Shell-style quoting: a leading command must keep a spaced name in one
    // argument, otherwise copying the hint verbatim addresses the wrong actor.
    let caster_arg = if caster.chars().any(char::is_whitespace) {
        format!("\"{caster}\"")
    } else {
        caster.clone()
    };
    format!(
        "`{}` is a {} from the caster: name a creature to aim at — `cast {} {} \"<creature>\"`",
        ability.display_name(),
        area_shape_label(shape),
        caster_arg,
        ability.id
    )
}

/// A directional self-origin area needs a direction. Naming a creature in the
/// caster's own cell supplies none, so report that instead of the generic
/// "name a creature to aim at" hint (the user already named one).
fn ensure_area_anchor_direction(
    state: &EncounterState,
    actor: usize,
    ability: &Ability,
    anchor: Option<usize>,
    facing: Option<Facing>,
) -> Result<()> {
    if facing.is_some() {
        return Ok(());
    }
    let Some(anchor) = anchor.filter(|anchor| *anchor != actor) else {
        return Ok(());
    };
    let shape = ability
        .area
        .as_ref()
        .and_then(|area| area.shape)
        .unwrap_or(AreaShape::Sphere);
    if !matches!(shape, AreaShape::Cone | AreaShape::Line | AreaShape::Cube) {
        return Ok(());
    }
    let actor_cell = combatant_cell(state, actor);
    if actor_cell.is_none() || actor_cell != combatant_cell(state, anchor) {
        return Ok(());
    }
    bail!(
        "`{}` is a {} from the caster: {} is in the same cell as the caster, so the direction is ambiguous — name a creature in a different cell",
        ability.display_name(),
        area_shape_label(shape),
        state.combatants[anchor].name
    )
}

/// Living creatures whose body intersects an area result.
fn area_members(
    state: &EncounterState,
    area: &crate::space::AreaResult,
    origin_pose: &SpatialPose,
    exclude: Option<usize>,
) -> Vec<usize> {
    let profile = state.effective_spatial_profile();
    let origin = SpatialBody::new("area-origin", *origin_pose, Size::Medium);
    let blockers = spatial_blockers(state, &profile);
    state
        .combatants
        .iter()
        .enumerate()
        .filter(|(index, combatant)| {
            Some(*index) != exclude && !combatant.dormant && !combatant.is_dead()
        })
        .filter(|(index, _)| {
            spatial_body_for(state, *index).is_some_and(|target| {
                crate::space::area_intersection(area, &origin, &target, &blockers).intersects
            })
        })
        .map(|(index, _)| index)
        .collect()
}

/// Members of an area that originates from the caster himself. The caster is
/// never a member. Directional shapes need a facing; in a grid scene the
/// template (not the radius) decides who is caught.
fn self_source_area_members(
    state: &EncounterState,
    actor: usize,
    ability: &Ability,
    facing: Option<Facing>,
    log: &mut dyn LogSink,
) -> Result<Vec<usize>> {
    let area_spec = ability
        .area
        .as_ref()
        .expect("self-source area always has an area spec");
    let shape = area_spec.shape.unwrap_or(AreaShape::Sphere);
    let directional = matches!(shape, AreaShape::Cone | AreaShape::Line | AreaShape::Cube);
    let grid_scene = state
        .space()
        .is_some_and(|space| space.mode() == SceneMode::Grid);
    let profile = state.effective_spatial_profile();
    let spec = AreaSpecV1 {
        shape,
        size_ft: area_spec.radius,
        width_ft: area_spec.width_ft,
    };
    if grid_scene {
        if spatial_query_enabled(state) {
            if let Some(mut pose) = spatial_body_for(state, actor).map(|body| body.pose) {
                if directional && facing.is_none() {
                    bail!("{}", self_area_direction_hint(state, actor, ability, shape));
                }
                if facing.is_some() {
                    pose.facing = facing;
                }
                let area = crate::space::area_cells(&spec, &pose, &profile)
                    .map_err(|error| anyhow!("area shape {shape:?}: {error}"))?;
                return Ok(area_members(state, &area, &pose, Some(actor)));
            }
        }
        // Legacy grid scene: synthesize a one-cell pose at the caster and use
        // the same template. z is ignored because legacy cells carry no height.
        if let Position::Cell { x, y } = state.combatants[actor].position() {
            if directional && facing.is_none() {
                bail!("{}", self_area_direction_hint(state, actor, ability, shape));
            }
            let pose = SpatialPose {
                cell: CellPos { x, y, z: 0 },
                footprint: Footprint::ONE,
                facing,
            };
            let area = crate::space::area_cells(&spec, &pose, &profile)
                .map_err(|error| anyhow!("area shape {shape:?}: {error}"))?;
            let cells: BTreeSet<(i32, i32)> =
                area.cells.iter().map(|cell| (cell.x, cell.y)).collect();
            return Ok(state
                .combatants
                .iter()
                .enumerate()
                .filter(|(index, combatant)| {
                    *index != actor && !combatant.dormant && !combatant.is_dead()
                })
                .filter(|(_, combatant)| {
                    matches!(
                        combatant.position(),
                        Position::Cell { x, y } if cells.contains(&(x, y))
                    )
                })
                .map(|(index, _)| index)
                .collect());
        }
    }
    // Zone-only scene: the graph cannot express a shape, so keep the radius
    // fallback and say so.
    log.log(format_args!(
        "`{}` — a zone scene cannot express the {}: using the radius",
        ability.display_name(),
        area_shape_label(shape)
    ));
    let members = area_targets(
        state,
        &state.combatants[actor].position(),
        Some(actor),
        Some(area_spec),
        None,
    )?;
    Ok(members
        .into_iter()
        .filter(|index| *index != actor)
        .collect())
}

/// Default facing for a point-centred directional shape: point from the caster
/// at the centre when the centre has no stored facing.
pub(super) fn zone_area_facing(
    state: &EncounterState,
    actor: usize,
    center: &Position,
    creature: Option<usize>,
    area: Option<&crate::content::schema::AreaSpec>,
) -> Option<Facing> {
    let shape = area.and_then(|area| area.shape)?;
    if !matches!(shape, AreaShape::Cone | AreaShape::Line | AreaShape::Cube) {
        return None;
    }
    if let Some(facing) =
        spatial_pose_for_position(state, center, creature).and_then(|pose| pose.facing)
    {
        return Some(facing);
    }
    match creature {
        Some(creature) => resolve_area_facing(state, actor, Some(creature)),
        None => facing_towards_position(state, actor, center),
    }
}

pub(super) fn use_resolved_ability(
    state: &mut EncounterState,
    actor: usize,
    resolved: &ResolvedAbility,
    source: &EffectSource,
    targets: &[usize],
    zone_center: Option<&AreaCenter>,
    options: &AttackOptions,
    option: Option<usize>,
    cast: &CastParams,
    settlement: AbilitySettlement,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let ability = &resolved.ability;
    ensure_can_act(state, actor)?;
    let mut sustain_cast_level: Option<u32> = None;
    let mut sustain_activation: Option<Activation> = None;
    if cast.sustain {
        if cast.slot_level.is_some()
            || cast.material.is_some()
            || cast.ignore_components
            || !cast.zone.exempt.is_empty()
            || cast.zone.unanchored
            || cast.zone.ring
            || cast.zone.side.is_some()
            || cast.zone.facing.is_some()
        {
            bail!("--sustain cannot be combined with --slot, --material, --ignore-components, or zone creation flags");
        }
        let sustained = ability.sustained_action.as_ref().ok_or_else(|| {
            anyhow!(
                "`{}` has no sustained concentration action",
                ability.display_name()
            )
        })?;
        let actor_name = &state.combatants[actor].name;
        let conc = state.concentration.get(actor_name).ok_or_else(|| {
            anyhow!(
                "{actor_name} is not concentrating on `{}`",
                ability.display_name()
            )
        })?;
        if conc.ability.as_deref() != Some(ability.id.as_str()) {
            bail!(
                "{actor_name} is not concentrating on `{}`",
                ability.display_name()
            );
        }
        if sustained.immune_on_save_success {
            for &target in targets {
                let target_name = &state.combatants[target].name;
                if conc
                    .immune_targets
                    .iter()
                    .any(|immune| immune.eq_ignore_ascii_case(target_name))
                {
                    bail!(
                        "`{target_name}` already succeeded on a save against this casting of `{}` and cannot be targeted again",
                        ability.display_name()
                    );
                }
            }
        }
        sustain_cast_level = conc.cast_level;
        sustain_activation = Some(sustained.activation);
    }
    let target_spec = ability.target.clone().unwrap_or_default();
    let self_area = is_self_source_area(ability);
    let split_damage = ability.split_damage().map_err(anyhow::Error::msg)?;
    let split_attack = ability.split_attack().map_err(anyhow::Error::msg)?;
    let mut effective_targets: Vec<usize> = targets.to_vec();
    let mut self_area_facing = None;
    match target_spec.target_type {
        TargetType::Zone => {
            let center = zone_center.cloned().unwrap_or_else(|| {
                if let Some(target) = targets.first().copied() {
                    AreaCenter {
                        position: state.combatants[target].position(),
                        creature: Some(target),
                    }
                } else {
                    AreaCenter {
                        position: state.combatants[actor].position(),
                        creature: Some(actor),
                    }
                }
            });
            let center_position = center.position.clone();
            if let (Some(range), Some(space)) = (
                effective_ability_range(state, actor, ability),
                state.space(),
            ) {
                if range > 0 {
                    let spatial_distance = if spatial_query_enabled(state) {
                        match center.creature {
                            Some(target) => spatial_body_distance(state, actor, target),
                            None => spatial_distance_to_position(state, actor, &center_position),
                        }
                    } else {
                        None
                    };
                    let distance = spatial_distance.unwrap_or_else(|| {
                        space
                            .distance(&state.combatants[actor].position(), &center_position)
                            .unwrap_or(i32::MAX)
                    });
                    if distance > range {
                        bail!(
                            "area centre is out of range for {} ({distance} ft; range {range})",
                            ability.display_name()
                        );
                    }
                }
            }
            let facing = zone_area_facing(
                state,
                actor,
                &center_position,
                center.creature,
                ability.area.as_ref(),
            );
            effective_targets = area_targets(
                state,
                &center_position,
                center.creature,
                ability.area.as_ref(),
                facing,
            )?;
        }
        TargetType::SelfTarget if self_area => {
            if targets.len() > 1 {
                bail!(
                    "`{}` is an area from the caster: name at most one creature to aim at",
                    ability.display_name()
                );
            }
            let anchor = targets.first().copied();
            self_area_facing = resolve_area_facing(state, actor, anchor);
            ensure_area_anchor_direction(state, actor, ability, anchor, self_area_facing)?;
            effective_targets =
                self_source_area_members(state, actor, ability, self_area_facing, log)?;
        }
        TargetType::SelfTarget => {
            if !targets.is_empty() && targets.iter().any(|target| *target != actor) {
                bail!("`{}` targets self", ability.display_name());
            }
        }
        TargetType::Creature => {
            if targets.is_empty() {
                bail!("`{}` needs a target", ability.display_name());
            }
            let base_max = target_spec.count.unwrap_or(1).max(1);
            let extra_targets = if !cast.sustain {
                extra_targets_for_cast(ability, cast.slot_level)
            } else {
                0
            };
            let split_attack_count = if split_attack.is_some() {
                Some(effective_attack_count(
                    state,
                    actor,
                    ability,
                    base_max,
                    if cast.sustain { None } else { cast.slot_level },
                ))
            } else {
                None
            };
            let max = split_attack_count.unwrap_or(base_max + extra_targets) as usize;
            if targets.len() > max {
                bail!(
                    "`{}` targets at most {max} creature(s)",
                    ability.display_name()
                );
            }
            if target_spec.unique_targets {
                let mut seen = BTreeSet::new();
                for &target in targets {
                    if !seen.insert(target) {
                        bail!(
                            "`{}` cannot target `{}` more than once",
                            ability.display_name(),
                            state.combatants[target].name
                        );
                    }
                }
            }
            if let Some(damage) = split_damage {
                let effective_repeat = damage.repeat + extra_targets;
                if targets.len() > 1 && targets.len() != effective_repeat as usize {
                    bail!(
                        "`{}` needs one target or one target entry per damage repeat ({effective_repeat} entries)",
                        ability.display_name(),
                    );
                }
            }
            if let Some(attack_count) = split_attack_count {
                if targets.len() > 1 && targets.len() != attack_count as usize {
                    bail!(
                        "`{}` needs one target or one target entry per attack ({attack_count} entries)",
                        ability.display_name(),
                    );
                }
            }
            let primary = targets[0];
            for (pos, target) in targets.iter().enumerate() {
                if !target_matches_side(state, actor, *target, target_spec.side) {
                    bail!(
                        "`{}` cannot target `{}` (target side restriction)",
                        ability.display_name(),
                        state.combatants[*target].name
                    );
                }
                if pos > 0 {
                    if let Some(leap_range) = target_spec.secondary_range_ft {
                        if let Some(space) = state.space() {
                            let spatial_distance = if spatial_query_enabled(state) {
                                spatial_body_distance(state, primary, *target)
                            } else {
                                None
                            };
                            let distance = spatial_distance.unwrap_or_else(|| {
                                space
                                    .distance(
                                        &state.combatants[primary].position(),
                                        &state.combatants[*target].position(),
                                    )
                                    .unwrap_or(i32::MAX)
                            });
                            if distance > leap_range {
                                bail!(
                                    "`{}` is out of secondary range from `{}` for {} ({distance} ft; range {leap_range})",
                                    state.combatants[*target].name,
                                    state.combatants[primary].name,
                                    ability.display_name()
                                );
                            }
                        }
                        ensure_targetable(state, *target)?;
                        continue;
                    }
                }
                if *target != actor {
                    if let (Some(range), Some(space)) = (
                        effective_ability_range(state, actor, ability),
                        state.space(),
                    ) {
                        let spatial_distance = if spatial_query_enabled(state) {
                            spatial_body_distance(state, actor, *target)
                        } else {
                            None
                        };
                        let distance = spatial_distance.unwrap_or_else(|| {
                            space
                                .distance(
                                    &state.combatants[actor].position(),
                                    &state.combatants[*target].position(),
                                )
                                .unwrap_or(i32::MAX)
                        });
                        if distance > range {
                            bail!(
                                "`{}` is out of range for {} ({distance} ft; range {range})",
                                state.combatants[*target].name,
                                ability.display_name()
                            );
                        }
                    }
                }
                if !ability_ignores_cover(ability) {
                    ensure_cover_allows(state, actor, *target)?;
                }
                ensure_targetable(state, *target)?;
            }
            if let (Some(spread), Some(space)) = (target_spec.max_target_spread_ft, state.space()) {
                for i in 0..targets.len() {
                    for j in (i + 1)..targets.len() {
                        let a = targets[i];
                        let b = targets[j];
                        let spatial_distance = if spatial_query_enabled(state) {
                            spatial_body_distance(state, a, b)
                        } else {
                            None
                        };
                        let distance = spatial_distance.unwrap_or_else(|| {
                            space
                                .distance(
                                    &state.combatants[a].position(),
                                    &state.combatants[b].position(),
                                )
                                .unwrap_or(i32::MAX)
                        });
                        if distance > spread {
                            bail!(
                                "`{}` and `{}` are too far apart for {} ({distance} ft; targets must be within {spread} ft of each other)",
                                state.combatants[a].name,
                                state.combatants[b].name,
                                ability.display_name()
                            );
                        }
                    }
                }
            }
        }
    }
    // Validate `Choice` selections (including nested choices such as `save.on_fail`)
    // before any action or cost is spent, so a rejected `--option` has zero side effects.
    validate_choice_options(&ability.effects, option)?;

    if let Some(activation) = sustain_activation {
        if !settlement.action_spent {
            spend_action(state, actor, activation, log)?;
        }
        let slot_level = sustain_cast_level.map(|level| level as i32);
        if let Some(manual) = &ability.manual {
            log.log(format_args!("MANUAL: {manual}"));
        }
        let mut effect_source = source.clone();
        effect_source.slot_level = slot_level;
        effect_source.concentration = true;
        let context_base = EffectContext {
            actor,
            target: None,
            source: Some(effect_source),
            attack: None,
            option,
            crit: false,
            damage_dealt: 0,
            damage_scale: 1.0,
            has_advantage: options.advantage,
            has_disadvantage: options.disadvantage,
            dc_override: None,
        };
        log.log(format_args!(
            "{} sustains {}",
            state.combatants[actor].name,
            ability.display_name()
        ));
        if self_area {
            let area_spec = ability
                .area
                .as_ref()
                .expect("self-source area always has an area spec");
            let shape = area_spec.shape.unwrap_or(AreaShape::Sphere);
            let direction = self_area_facing
                .map(|facing| format!(" facing {}", facing_label(facing)))
                .unwrap_or_default();
            if effective_targets.is_empty() {
                log.log(format_args!(
                    "`{}` — {} {} ft{}: no other creature in the area (the caster is excluded)",
                    ability.display_name(),
                    area_shape_label(shape),
                    area_spec.radius,
                    direction
                ));
            } else {
                let names = effective_targets
                    .iter()
                    .map(|index| state.combatants[*index].name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                log.log(format_args!(
                    "`{}` — {} {} ft{} hits {names} (the caster is excluded)",
                    ability.display_name(),
                    area_shape_label(shape),
                    area_spec.radius,
                    direction
                ));
            }
        }
        let sustain_scaled = sustain_cast_level.and_then(|level| {
            let spell = ability.spell.as_ref()?;
            let slot_i32 = i32::try_from(level).ok()?;
            if slot_i32 <= i32::from(spell.level) {
                return None;
            }
            let dice = u8::try_from(level)
                .ok()
                .and_then(|key| spell.upcast.as_ref()?.dice_by_level.get(&key))?;
            replace_main_dice(&ability.effects, dice)
        });
        let sustain_effects: &[Effect] = sustain_scaled.as_deref().unwrap_or(&ability.effects);
        match target_spec.target_type {
            TargetType::SelfTarget if self_area => {
                for target in &effective_targets {
                    let context = EffectContext {
                        target: Some(*target),
                        ..context_base.clone()
                    };
                    apply_effects(state, &context, sustain_effects, rng, log)?;
                }
            }
            TargetType::SelfTarget => {
                let context = EffectContext {
                    target: Some(actor),
                    ..context_base
                };
                apply_effects(state, &context, sustain_effects, rng, log)?;
            }
            TargetType::Creature | TargetType::Zone => {
                for target in &effective_targets {
                    let context = EffectContext {
                        target: Some(*target),
                        ..context_base.clone()
                    };
                    apply_effects(state, &context, sustain_effects, rng, log)?;
                }
            }
        }
        run_ready_triggers(state, ReadyTrigger::Ability, actor, rng, log);
        return Ok(());
    }
    // Spell settlement (v1.6 T4): validate slot/material/casting-time rules
    // for abilities that carry spell metadata and compute the effective cost
    // before any state mutation. Abilities without spell metadata and prepaid
    // casts (Ready) behave exactly as before.
    let plan = if ability.spell.is_some() && !settlement.cost_paid {
        Some(plan_spell_cast(state, actor, resolved, cast, log)?)
    } else {
        None
    };
    let manual_confirmed = check_manual_spell_cast(
        ability,
        plan.as_ref().is_some_and(|plan| plan.manual_followup),
        cast.manual_confirmation,
    )?;
    let effective_cost = plan
        .as_ref()
        .and_then(|plan| plan.cost.clone())
        .or_else(|| ability.cost.clone());
    let cast_marker = if settlement.cost_paid {
        None
    } else {
        check_spell_turn(state, actor, ability, effective_cost.as_ref())?
    };
    let extra_cost = plan.as_ref().and_then(|plan| plan.extra_cost.clone());
    if let Some(cost) = &effective_cost {
        if !settlement.cost_paid && !can_afford(state, actor, cost) {
            bail!(
                "`{}` cannot afford {} {}",
                state.combatants[actor].name,
                cost.amount,
                cost.resource
            );
        }
    }
    if let Some(extra) = &extra_cost {
        if !settlement.cost_paid && !can_afford(state, actor, extra) {
            bail!(
                "`{}` cannot afford {} {}",
                state.combatants[actor].name,
                extra.amount,
                extra.resource
            );
        }
    }
    if !settlement.action_spent {
        spend_action(state, actor, ability.activation, log)?;
    }
    if let Some(cost) = &effective_cost {
        if !settlement.cost_paid {
            let _ = spend_cost(state, actor, cost, log)?;
        }
    }
    if let Some(extra) = &extra_cost {
        if !settlement.cost_paid {
            let _ = spend_cost(state, actor, extra, log)?;
        }
    }
    if let Some(key) = plan
        .as_ref()
        .and_then(|plan| plan.high_level_once_key.as_deref())
    {
        if !settlement.cost_paid {
            let entry = state.combatants[actor]
                .once_used
                .entry(key.to_string())
                .or_insert(0);
            *entry += 1;
        }
    }
    record_spell_turn(state, actor, cast_marker);
    let slot_level = plan
        .as_ref()
        .and_then(|plan| plan.slot_level)
        .or(cast.slot_level)
        .or(ability.slot_level);
    let cast_level = slot_level
        .filter(|level| *level > 0)
        .map(|level| level as u32);
    let has_any_component = ability.spell.as_ref().is_some_and(|s| {
        s.components.verbal || s.components.somatic || s.components.material.is_some()
    });
    let spent_cost_for_counter = if !settlement.cost_paid {
        effective_cost.as_ref()
    } else {
        ability.cost.as_ref()
    };
    if !options.no_reactions
        && try_spell_cast_reactions(
            state,
            SpellCastEvent {
                caster: actor,
                ability,
                slot_level,
                spent_cost: spent_cost_for_counter,
                cast_marker,
                has_any_component,
            },
            rng,
            log,
        )?
    {
        if settlement.concentration_started {
            break_concentration_with_rng(state, actor, rng, log);
        }
        return Ok(());
    }
    if manual_confirmed {
        log.log(format_args!("MANUAL CONFIRMED: {}", ability.display_name()));
    }
    if ability.concentration && !settlement.concentration_started {
        begin_concentration_with_rng(state, actor, ability, cast_level, rng, log);
    }
    if let Some(manual) = &ability.manual {
        log.log(format_args!("MANUAL: {manual}"));
    }
    let mut effect_source = source.clone();
    if let Some(slot_level) = slot_level {
        effect_source.slot_level = Some(slot_level);
    }
    let source_is_spell = effect_source
        .tags
        .iter()
        .any(|tag| tag.eq_ignore_ascii_case("spell"));
    let zone_effect_source = effect_source.clone();
    let context_base = EffectContext {
        actor,
        target: None,
        source: Some(effect_source),
        attack: None,
        option,
        crit: false,
        damage_dealt: 0,
        damage_scale: 1.0,
        has_advantage: options.advantage,
        has_disadvantage: options.disadvantage,
        dc_override: None,
    };
    log.log(format_args!(
        "{} uses {}",
        state.combatants[actor].name,
        ability.display_name()
    ));
    for note in plan.iter().flat_map(|plan| plan.notes.iter()) {
        log.log(format_args!("{note}"));
    }
    if self_area {
        let area_spec = ability
            .area
            .as_ref()
            .expect("self-source area always has an area spec");
        let shape = area_spec.shape.unwrap_or(AreaShape::Sphere);
        let direction = self_area_facing
            .map(|facing| format!(" facing {}", facing_label(facing)))
            .unwrap_or_default();
        if effective_targets.is_empty() {
            log.log(format_args!(
                "`{}` — {} {} ft{}: no other creature in the area (the caster is excluded)",
                ability.display_name(),
                area_shape_label(shape),
                area_spec.radius,
                direction
            ));
        } else {
            let names = effective_targets
                .iter()
                .map(|index| state.combatants[*index].name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            log.log(format_args!(
                "`{}` — {} {} ft{} hits {names} (the caster is excluded)",
                ability.display_name(),
                area_shape_label(shape),
                area_spec.radius,
                direction
            ));
        }
    }
    // Upcast/cantrip scaling replaces the main damage/heal dice only; the
    // effect list itself never changes shape (v1.6 invariant).
    let effects: std::borrow::Cow<[Effect]> =
        match plan.as_ref().and_then(|plan| plan.main_dice.as_deref()) {
            Some(dice) => match replace_main_dice(&ability.effects, dice) {
                Some(patched) if ability.zone.is_some() => {
                    let _ = patched;
                    std::borrow::Cow::Owned(zones::replace_all_main_dice(&ability.effects, dice))
                }
                Some(patched) => std::borrow::Cow::Owned(patched),
                None if ability
                    .zone
                    .as_ref()
                    .is_some_and(zones::zone_has_scalable_main_dice) =>
                {
                    std::borrow::Cow::Borrowed(&ability.effects)
                }
                None => bail!(
                    "`{}` has no main damage or heal effect to scale with `{dice}`",
                    ability.display_name()
                ),
            },
            None => std::borrow::Cow::Borrowed(&ability.effects),
        };
    if source_is_spell && !options.no_reactions && target_spec.target_type == TargetType::Creature {
        let source = context_base.source.as_ref().expect("spell has a source");
        let mut offered = BTreeSet::new();
        for &target in &effective_targets {
            if offered.insert(target) {
                try_defensive_reaction(
                    state,
                    target,
                    DefensiveReactionEvent::TargetedSpell {
                        caster: actor,
                        source,
                    },
                    rng,
                    log,
                )?;
            }
        }
    }
    let deferred_own_spell_end = source_is_spell && effects_have_attack(&effects);
    if source_is_spell && !deferred_own_spell_end {
        fire_ends_on(state, actor, EndsOn::OwnSpell, log);
    }
    let prev_tp = state.teleport_destination.take();
    state.teleport_destination = zone_center.map(|center| center.position.clone());
    let run_result = (|| -> Result<()> {
        match target_spec.target_type {
            TargetType::SelfTarget if self_area => {
                for target in &effective_targets {
                    let context = EffectContext {
                        target: Some(*target),
                        ..context_base.clone()
                    };
                    apply_effects(state, &context, &effects, rng, log)?;
                }
            }
            TargetType::SelfTarget => {
                let context = EffectContext {
                    target: Some(actor),
                    ..context_base
                };
                apply_effects(state, &context, &effects, rng, log)?;
            }
            TargetType::Creature if split_damage.is_some() => {
                let [Effect::Damage(damage)] = effects.as_ref() else {
                    unreachable!("split damage validated before spell settlement");
                };
                let effective_repeat = damage.repeat + extra_targets_for_cast(ability, slot_level);
                if effective_targets.len() == 1 {
                    let mut damage = damage.clone();
                    damage.repeat = effective_repeat;
                    let context = EffectContext {
                        target: Some(effective_targets[0]),
                        ..context_base.clone()
                    };
                    apply_damage_effect(state, &context, &damage, rng, log)?;
                } else {
                    let mut resolved_targets = BTreeSet::new();
                    for &target in &effective_targets {
                        if !resolved_targets.insert(target) {
                            continue;
                        }
                        let mut damage = damage.clone();
                        damage.repeat =
                            effective_targets.iter().filter(|&&id| id == target).count() as u32;
                        let context = EffectContext {
                            target: Some(target),
                            ..context_base.clone()
                        };
                        apply_damage_effect(state, &context, &damage, rng, log)?;
                    }
                }
            }
            TargetType::Creature if split_attack.is_some() => {
                let base_count = target_spec.count.unwrap_or(1).max(1);
                let effective_count =
                    effective_attack_count(state, actor, ability, base_count, slot_level);
                let attack_targets: Vec<usize> = if effective_targets.len() == 1 {
                    vec![effective_targets[0]; effective_count as usize]
                } else {
                    effective_targets.clone()
                };
                let mut logged_dead = BTreeSet::new();
                for target in attack_targets {
                    if state.combatants[actor].is_dead() {
                        break;
                    }
                    if state.combatants[target].is_dead() {
                        if logged_dead.insert(target) {
                            let name = &state.combatants[target].name;
                            log.log(format_args!(
                                "{name} is already down; remaining attack(s) have no effect"
                            ));
                        }
                        continue;
                    }
                    let context = EffectContext {
                        target: Some(target),
                        ..context_base.clone()
                    };
                    apply_effects(state, &context, &effects, rng, log)?;
                }
            }
            TargetType::Creature | TargetType::Zone => {
                for target in &effective_targets {
                    let context = EffectContext {
                        target: Some(*target),
                        ..context_base.clone()
                    };
                    apply_effects(state, &context, &effects, rng, log)?;
                }
            }
        }
        Ok(())
    })();
    state.teleport_destination = prev_tp;
    run_result?;
    if let Some(zone_spec) = &ability.zone {
        zones::create_zone(
            state,
            actor,
            ability,
            zone_spec,
            &zone_effect_source,
            cast_level,
            targets,
            zone_center,
            &cast.zone,
            rng,
            log,
        )?;
    }
    if deferred_own_spell_end {
        fire_ends_on(state, actor, EndsOn::OwnSpell, log);
    }
    run_ready_triggers(state, ReadyTrigger::Ability, actor, rng, log);
    Ok(())
}

pub(super) fn ability_ignores_cover(ability: &Ability) -> bool {
    ability.effects.iter().any(|effect| {
        matches!(
            effect,
            Effect::Save(save) if save.ignore_cover
        )
    })
}

pub(super) fn target_matches_side(
    state: &EncounterState,
    actor: usize,
    target: usize,
    side: Option<TargetSide>,
) -> bool {
    match side {
        None | Some(TargetSide::Any) => true,
        Some(TargetSide::Enemy) => hostile_to(state, actor, target),
        Some(TargetSide::Ally) => state.combatants[actor].side == state.combatants[target].side,
    }
}

/// Every non-dormant, living creature inside an area.
pub(super) fn area_targets(
    state: &EncounterState,
    center: &Position,
    center_creature: Option<usize>,
    area_spec: Option<&crate::content::schema::AreaSpec>,
    facing: Option<Facing>,
) -> Result<Vec<usize>> {
    let radius = area_spec.map(|spec| spec.radius).unwrap_or(0);
    if spatial_query_enabled(state)
        && radius > 0
        && state
            .space()
            .is_some_and(|space| space.mode() == SceneMode::Grid)
    {
        if let Some(mut origin_pose) = spatial_pose_for_position(state, center, center_creature) {
            if facing.is_some() {
                origin_pose.facing = facing;
            }
            let profile = state.effective_spatial_profile();
            let spec = AreaSpecV1 {
                shape: area_spec
                    .and_then(|spec| spec.shape)
                    .unwrap_or(AreaShape::Sphere),
                size_ft: radius,
                width_ft: area_spec.and_then(|spec| spec.width_ft),
            };
            let area = crate::space::area_cells(&spec, &origin_pose, &profile)
                .map_err(|error| anyhow!("area shape {:?}: {error}", spec.shape))?;
            return Ok(area_members(state, &area, &origin_pose, None));
        }
    }
    let Some(space) = state.space() else {
        return Ok(Vec::new());
    };
    let owned;
    let positions: &[Position] = match space.area_slice(center, radius) {
        Some(positions) => positions,
        None => {
            owned = space.area_positions(center, radius);
            &owned
        }
    };
    Ok(state
        .combatants
        .iter()
        .enumerate()
        .filter(|(_, combatant)| !combatant.dormant && !combatant.is_dead())
        .filter(|(_, combatant)| positions.contains(&combatant.position()))
        .map(|(index, _)| index)
        .collect())
}

/// CLI `cast`/`use` for an owned ability.
pub fn use_ability(
    state: &mut EncounterState,
    actor_name: &str,
    ability_name: &str,
    options: &UseOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    use_ability_with_manual_confirmation(state, actor_name, ability_name, options, None, rng, log)
}

pub(crate) fn use_ability_with_manual_confirmation(
    state: &mut EncounterState,
    actor_name: &str,
    ability_name: &str,
    options: &UseOptions,
    manual_confirmation: Option<bool>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if options.no_legendary_resist && options.use_legendary_resist {
        bail!("--no-legendary-resist and --use-legendary-resist cannot be used together");
    }
    let actor = state
        .find_index(actor_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, actor)?;
    let resolved = state.combatants[actor].find_owned_ability(&state.content, ability_name)?;
    if resolved.ability.activation == Activation::Legendary {
        bail!(
            "`{}` is a legendary action; use `legendary {} {}`",
            resolved.ability.display_name(),
            state.combatants[actor].name,
            resolved.ability.id
        );
    }
    if resolved.ability.activation == Activation::Lair {
        bail!(
            "`{}` is a lair action; use `lair {}`",
            resolved.ability.display_name(),
            resolved.ability.id
        );
    }
    let prepared = prepare_ability_use(state, actor, &resolved, options)?;
    let prev_lr = (
        state.no_legendary_resist_request,
        state.use_legendary_resist_request,
    );
    state.no_legendary_resist_request = options.no_legendary_resist;
    state.use_legendary_resist_request = options.use_legendary_resist;
    let result = use_resolved_ability(
        state,
        actor,
        &resolved,
        &prepared.source,
        &prepared.targets,
        prepared.zone_center.as_ref(),
        &prepared.attack_options,
        options.option,
        &CastParams {
            slot_level: options.slot_level,
            material: options.material.clone(),
            ignore_components: options.ignore_components,
            manual_confirmation,
            zone: prepared.zone,
            sustain: options.sustain,
        },
        AbilitySettlement {
            action_spent: false,
            ..AbilitySettlement::default()
        },
        rng,
        log,
    );
    state.no_legendary_resist_request = prev_lr.0;
    state.use_legendary_resist_request = prev_lr.1;
    result?;
    log_outcome(state, log);
    Ok(())
}

struct PreparedAbilityUse {
    source: EffectSource,
    targets: Vec<usize>,
    zone_center: Option<AreaCenter>,
    attack_options: AttackOptions,
    zone: ZoneCastOptions,
}

fn prepare_ability_use(
    state: &EncounterState,
    actor: usize,
    resolved: &ResolvedAbility,
    options: &UseOptions,
) -> Result<PreparedAbilityUse> {
    // Validate `--exempt` before any slot/action is paid (Z-43), then carry the
    // canonical names through the existing zone options.
    let mut zone = options.zone.clone();
    let exempt = resolve_exempt(state, &resolved.ability, &zone.exempt)?;
    zone.exempt = exempt;
    // DEC-B2-17: only zone abilities can be unanchored; validate before any
    // slot/action is paid, next to the `--exempt` check.
    if zone.unanchored && resolved.ability.zone.is_none() {
        bail!(
            "`{}` has no persistent zone; `--unanchored` is only valid for zone abilities",
            resolved.ability.display_name()
        );
    }
    // DEC-B2-23 / DEC-B2-24 / DEC-B2-25: validate the wall cast options before
    // any slot or action is paid, next to the `--exempt` / `--unanchored`
    // checks.
    validate_wall_cast_options(&resolved.ability, &zone)?;
    let source = EffectSource::from_ability(&resolved.ability, &resolved.params);
    let target_type = resolved
        .ability
        .target
        .clone()
        .unwrap_or_default()
        .target_type;
    let mut targets = Vec::new();
    let mut zone_center: Option<AreaCenter> = None;
    if target_type == TargetType::Zone || effects_have_teleport(&resolved.ability.effects) {
        zone_center = options
            .targets
            .first()
            .map(|name| resolve_area_center(state, name))
            .transpose()?;
    } else {
        for name in &options.targets {
            let index = state
                .find_index(name)
                .map_err(|error| anyhow!(error.to_string()))?;
            targets.push(index);
        }
    }
    // An aim anchor for a self-origin area is not a target: being charmed by
    // the creature it points at does not block the spell.
    if !is_self_source_area(&resolved.ability) {
        let damaging = effects_have_damage(&resolved.ability.effects);
        for target in &targets {
            ensure_not_charmed_target(state, actor, *target, damaging)?;
        }
    }
    let attack_options = AttackOptions {
        advantage: options.advantage,
        disadvantage: options.disadvantage,
        multi: false,
        no_reactions: options.no_reactions,
        nonlethal: options.nonlethal,
    };
    Ok(PreparedAbilityUse {
        source,
        targets,
        zone_center,
        attack_options,
        zone,
    })
}

/// Executes an off-turn Legendary Action (`combat-sim legendary`) through the
/// unified ability/effect pipeline (DEC-C3), preserving reaction windows.
pub fn use_legendary_action(
    state: &mut EncounterState,
    boss_name: &str,
    ability_name: &str,
    options: &UseOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    use_legendary_action_with_manual_confirmation(
        state,
        boss_name,
        ability_name,
        options,
        None,
        rng,
        log,
    )
}

pub(crate) fn use_legendary_action_with_manual_confirmation(
    state: &mut EncounterState,
    boss_name: &str,
    ability_name: &str,
    options: &UseOptions,
    manual_confirmation: Option<bool>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if options.no_legendary_resist && options.use_legendary_resist {
        bail!("--no-legendary-resist and --use-legendary-resist cannot be used together");
    }
    if state.initiative.is_empty() {
        bail!("initiative has not been rolled; run `init` first");
    }
    let actor = state
        .find_index(boss_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    if state.current_index() == Some(actor) {
        bail!(
            "`{}` cannot use a legendary action on its own turn",
            state.combatants[actor].name
        );
    }
    if state.combatants[actor].dormant {
        bail!("`{}` is dormant", state.combatants[actor].name);
    }
    if state.combatants[actor].is_dead() || state.combatants[actor].hp <= 0 {
        bail!(
            "`{}` cannot use a legendary action while dead or at 0 HP",
            state.combatants[actor].name
        );
    }
    if is_incapacitated(state, actor) {
        bail!(
            "`{}` is incapacitated and cannot use legendary actions",
            state.combatants[actor].name
        );
    }
    if state.combatants[actor].legendary_after_turn_token == Some(state.turn_token) {
        bail!(
            "`{}` has already used a legendary action after this turn",
            state.combatants[actor].name
        );
    }
    let mut resolved = state.combatants[actor].find_owned_ability(&state.content, ability_name)?;
    if resolved.ability.activation != Activation::Legendary {
        bail!(
            "`{}` is not a legendary action (activation is {:?})",
            resolved.ability.display_name(),
            resolved.ability.activation
        );
    }
    match &resolved.ability.cost {
        Some(cost) => {
            if cost.resource != LEGENDARY_ACTIONS_RESOURCE {
                bail!(
                    "legendary action `{}` must cost `{}`, found `{}`",
                    resolved.ability.display_name(),
                    LEGENDARY_ACTIONS_RESOURCE,
                    cost.resource
                );
            }
            if cost.amount == 0 {
                bail!(
                    "legendary action `{}` must cost at least 1 point",
                    resolved.ability.display_name()
                );
            }
        }
        None => {
            resolved.ability.cost = Some(AbilityCost {
                resource: LEGENDARY_ACTIONS_RESOURCE.to_string(),
                amount: 1,
            });
        }
    }
    let prepared = prepare_ability_use(state, actor, &resolved, options)?;
    let prev_lr = (
        state.no_legendary_resist_request,
        state.use_legendary_resist_request,
    );
    state.no_legendary_resist_request = options.no_legendary_resist;
    state.use_legendary_resist_request = options.use_legendary_resist;
    let result = use_resolved_ability(
        state,
        actor,
        &resolved,
        &prepared.source,
        &prepared.targets,
        prepared.zone_center.as_ref(),
        &prepared.attack_options,
        options.option,
        &CastParams {
            slot_level: options.slot_level,
            material: options.material.clone(),
            ignore_components: options.ignore_components,
            manual_confirmation,
            zone: prepared.zone,
            sustain: false,
        },
        AbilitySettlement {
            action_spent: true,
            cost_paid: false,
            concentration_started: false,
        },
        rng,
        log,
    );
    state.no_legendary_resist_request = prev_lr.0;
    state.use_legendary_resist_request = prev_lr.1;
    result?;
    state.combatants[actor].legendary_after_turn_token = Some(state.turn_token);
    log_outcome(state, log);
    Ok(())
}

fn find_lair_ability(
    content: &ContentRegistry,
    entries: &[AbilityEntry],
    query: &str,
) -> Result<ResolvedAbility> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        bail!("lair action name cannot be empty");
    }
    let mut exact = Vec::new();
    let mut prefix = Vec::new();
    for entry in entries {
        let resolved = content.resolve_ability(entry)?;
        let id = &resolved.ability.id;
        let name = resolved.ability.display_name();
        if id.eq_ignore_ascii_case(&needle) || name.eq_ignore_ascii_case(&needle) {
            exact.push(resolved);
        } else if id.to_ascii_lowercase().starts_with(&needle)
            || name.to_ascii_lowercase().starts_with(&needle)
        {
            prefix.push(resolved);
        }
    }
    let mut matches = if !exact.is_empty() { exact } else { prefix };
    match matches.len() {
        1 => Ok(matches.remove(0)),
        0 => bail!("no lair action matches `{query}`"),
        _ => bail!(
            "lair action `{query}` is ambiguous; matches: {}",
            matches
                .iter()
                .map(|resolved| resolved.ability.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// Executes a Lair Action (`combat-sim lair`) through the unified
/// ability/effect pipeline (DEC-C3), preserving reaction windows.
pub fn use_lair_action(
    state: &mut EncounterState,
    ability_name: &str,
    options: &UseOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    use_lair_action_with_manual_confirmation(state, ability_name, options, None, rng, log)
}

pub(crate) fn use_lair_action_with_manual_confirmation(
    state: &mut EncounterState,
    ability_name: &str,
    options: &UseOptions,
    manual_confirmation: Option<bool>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if options.no_legendary_resist && options.use_legendary_resist {
        bail!("--no-legendary-resist and --use-legendary-resist cannot be used together");
    }
    if state.initiative.is_empty() {
        bail!("initiative has not been rolled; run `init` first");
    }
    let spec = state
        .effective_lair_actions()
        .cloned()
        .ok_or_else(|| anyhow!("this encounter has no lair actions configured"))?;
    let actor = if let Some(owner) = spec.owner.as_deref() {
        let owner_idx = resolve_lair_owner(state, owner)
            .ok_or_else(|| anyhow!("lair action owner `{owner}` is not in the encounter"))?;
        if !state.combatants[owner_idx].is_active() || is_incapacitated(state, owner_idx) {
            bail!(
                "lair action owner `{}` is dead or incapacitated and cannot trigger lair actions",
                state.combatants[owner_idx].name
            );
        }
        owner_idx
    } else {
        state
            .combatants
            .iter()
            .enumerate()
            .find(|(index, combatant)| combatant.is_active() && !is_incapacitated(state, *index))
            .map(|(index, _)| index)
            .ok_or_else(|| anyhow!("no active combatant remains for lair action context"))?
    };
    let effective_round = state
        .lair
        .as_ref()
        .and_then(|lair| lair.pending_round)
        .unwrap_or(state.round);
    if state.lair.as_ref().and_then(|lair| lair.triggered_round) == Some(effective_round) {
        bail!("a lair action has already been used in round {effective_round}");
    }
    let resolved = find_lair_ability(&state.content, &spec.actions, ability_name)?;
    if spec.no_consecutive_repeat
        && state
            .lair
            .as_ref()
            .and_then(|lair| lair.last_action_id.as_deref())
            .is_some_and(|last| last.eq_ignore_ascii_case(&resolved.ability.id))
    {
        bail!(
            "lair action `{}` cannot be used on two consecutive rounds",
            resolved.ability.display_name()
        );
    }
    let prepared = prepare_ability_use(state, actor, &resolved, options)?;
    log.log(format_args!(
        "Lair action (initiative {}, round {}): {}",
        spec.initiative_count,
        effective_round,
        resolved.ability.display_name()
    ));
    let prev_lr = (
        state.no_legendary_resist_request,
        state.use_legendary_resist_request,
    );
    state.no_legendary_resist_request = options.no_legendary_resist;
    state.use_legendary_resist_request = options.use_legendary_resist;
    let result = use_resolved_ability(
        state,
        actor,
        &resolved,
        &prepared.source,
        &prepared.targets,
        prepared.zone_center.as_ref(),
        &prepared.attack_options,
        options.option,
        &CastParams {
            slot_level: options.slot_level,
            material: options.material.clone(),
            ignore_components: options.ignore_components,
            manual_confirmation,
            zone: prepared.zone,
            sustain: false,
        },
        AbilitySettlement {
            action_spent: true,
            cost_paid: false,
            concentration_started: false,
        },
        rng,
        log,
    );
    state.no_legendary_resist_request = prev_lr.0;
    state.use_legendary_resist_request = prev_lr.1;
    result?;
    let lair = state.lair.get_or_insert_with(|| LairRuntimeState {
        spec: Some(spec),
        ..LairRuntimeState::default()
    });
    lair.last_action_id = Some(resolved.ability.id.clone());
    lair.triggered_round = Some(effective_round);
    lair.pending_round = None;
    lair.noticed_round = Some(effective_round);
    log_outcome(state, log);
    Ok(())
}

fn effective_attack_count(
    state: &EncounterState,
    actor: usize,
    ability: &Ability,
    base_count: u32,
    requested_slot: Option<i32>,
) -> u32 {
    if let Some(spell) = &ability.spell {
        if spell.level == 0 {
            if let Some(scaling) = &spell.cantrip_scaling {
                if !scaling.attacks_by_character_level.is_empty() {
                    let level = state.combatants[actor].creature.level;
                    if let Some(count) = level.and_then(|level| {
                        scaling
                            .attacks_by_character_level
                            .iter()
                            .rev()
                            .find(|(key, _)| i32::from(**key) <= level)
                            .map(|(_, count)| *count)
                    }) {
                        return count.max(1);
                    }
                }
            }
            return base_count;
        }
    }
    base_count + extra_targets_for_cast(ability, requested_slot)
}

fn extra_targets_for_cast(ability: &Ability, requested_slot: Option<i32>) -> u32 {
    let Some(spell) = &ability.spell else {
        return 0;
    };
    let Some(per_level) = spell
        .upcast
        .as_ref()
        .and_then(|upcast| upcast.extra_targets_per_level)
    else {
        return 0;
    };
    let base_level = i32::from(spell.level);
    let cost_slot = ability
        .cost
        .as_ref()
        .and_then(|cost| cost_slot_level(&cost.resource));
    let effective_slot = requested_slot
        .or(cost_slot)
        .or(ability.slot_level)
        .unwrap_or(base_level);
    if effective_slot <= base_level || effective_slot > 9 {
        return 0;
    }
    per_level.saturating_mul((effective_slot - base_level) as u32)
}

fn validate_choice_options(effects: &[Effect], option: Option<usize>) -> Result<()> {
    for effect in effects {
        match effect {
            Effect::Choice(options) => {
                if !options.is_empty() {
                    super::effects::choice_index(options, option)?;
                    for branch in options {
                        validate_choice_options(branch, option)?;
                    }
                }
            }
            Effect::Save(save) => {
                validate_choice_options(&save.on_fail, option)?;
                validate_choice_options(&save.on_success, option)?;
            }
            Effect::Attack(attack) => {
                validate_choice_options(&attack.on_hit, option)?;
                validate_choice_options(&attack.on_miss, option)?;
            }
            Effect::Check(check) => {
                validate_choice_options(&check.on_success, option)?;
                validate_choice_options(&check.on_fail, option)?;
            }
            Effect::If(branch) => {
                validate_choice_options(&branch.then, option)?;
                validate_choice_options(&branch.otherwise, option)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Validates `--ring` / `--side` / `--facing` before any slot or action is
/// paid (DEC-B2-23, DEC-B2-24, DEC-B2-25). All three options only make sense
/// for a `line`-shaped zone, and a zone with an `on_turn_end_side` trigger
/// needs a side from either the data or `--side`.
fn validate_wall_cast_options(ability: &Ability, zone: &ZoneCastOptions) -> Result<()> {
    let line = ability
        .zone
        .as_ref()
        .is_some_and(|spec| matches!(spec.area.shape, Some(AreaShape::Line)));
    if (zone.ring || zone.side.is_some() || zone.facing.is_some()) && !line {
        bail!(
            "`{}` has no `line`-shaped persistent zone; `--ring`, `--side` and `--facing` are only valid for line-shaped zones",
            ability.display_name()
        );
    }
    if let Some(spec) = &ability.zone {
        if spec.triggers.on_turn_end_side.is_some() && zone.side.or(spec.side).is_none() {
            bail!(
                "`{}` settles damage on a chosen side of its wall; pass `--side near` or `--side far`",
                ability.display_name()
            );
        }
    }
    Ok(())
}

/// Resolves `cast --exempt` names to canonical combatant names.
///
/// Runs after the ability is resolved and before any slot/action is paid, so
/// a bad request has zero side effects (Z-43). Duplicates collapse on the
/// canonical name; `--exempt` only ever feeds the persistent zone.
fn resolve_exempt(
    state: &EncounterState,
    ability: &Ability,
    names: &[String],
) -> Result<Vec<String>> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    if ability.zone.is_none() {
        bail!(
            "`{}` has no persistent zone; `--exempt` is only valid for zone abilities",
            ability.display_name()
        );
    }
    let mut exempt = Vec::new();
    for name in names {
        // Keep `LookupError`'s text: it distinguishes a missing name from an
        // ambiguous one and lists the candidates the user must spell out.
        let index = state
            .find_index(name)
            .map_err(|error| anyhow!("`--exempt` {error}"))?;
        let canonical = state.combatants[index].name.clone();
        if !exempt
            .iter()
            .any(|seen: &String| seen.eq_ignore_ascii_case(&canonical))
        {
            exempt.push(canonical);
        }
    }
    Ok(exempt)
}
