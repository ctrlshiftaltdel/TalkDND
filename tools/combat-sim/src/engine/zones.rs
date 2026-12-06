use super::*;
use crate::content::schema::{AreaSpec, ZoneSpec};
use crate::state::{ActiveZone, ZoneGeometry, ZoneOrigin};

/// Creates a persistent zone from `ability` + `zone_spec` and fires `on_appear`.
pub(super) fn create_zone(
    state: &mut EncounterState,
    actor: usize,
    ability: &Ability,
    zone_spec: &ZoneSpec,
    effect_source: &EffectSource,
    cast_level: Option<u32>,
    targets: &[usize],
    zone_center: Option<&AreaCenter>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let caster_name = state.combatants[actor].name.clone();
    if ability.concentration {
        // U-B2-7: a caster has at most one active concentration source at a time.
        debug_assert!(
            state.zones.iter().all(|zone| !(zone.concentration
                && zone.source.as_deref() == Some(caster_name.as_str()))),
            "caster `{caster_name}` already has an active concentration zone"
        );
    }

    let id = next_zone_id(state, &ability.id);
    let shape = zone_spec.area.shape.unwrap_or(AreaShape::Sphere);
    let geometry = if shape == AreaShape::Line {
        ZoneGeometry::Wall {
            length_ft: zone_spec.area.radius,
            height_ft: zone_spec.height_ft.unwrap_or(20),
            ring: zone_spec.ring,
        }
    } else {
        ZoneGeometry::Area {
            shape,
            size_ft: zone_spec.area.radius,
            width_ft: zone_spec.area.width_ft,
        }
    };

    let origin = if zone_spec.follow_caster {
        ZoneOrigin::Caster {
            name: caster_name.clone(),
        }
    } else {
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
        let facing = zone_area_facing(
            state,
            actor,
            &center.position,
            center.creature,
            Some(&zone_spec.area),
        );
        ZoneOrigin::Fixed {
            position: center.position,
            facing,
        }
    };

    let dc = score_context(&state.combatants[actor]).spell_dc;
    let remaining_rounds = ability
        .duration
        .as_ref()
        .and_then(|duration| duration.rounds.or_else(|| duration.minutes.map(|m| m * 10)));

    let zone = ActiveZone {
        id: id.clone(),
        ability: ability.id.clone(),
        source: Some(caster_name),
        cast_level,
        geometry,
        origin,
        follow_caster: zone_spec.follow_caster,
        tags: zone_spec.tags.clone(),
        dc,
        remaining_rounds,
        concentration: ability.concentration,
        fired: BTreeMap::new(),
        created_round: state.round,
        side: zone_spec.side,
        anchored: true,
        immune: Vec::new(),
        manual: ability.manual.clone(),
    };

    state.zones.push(zone);
    log.log(format_args!("ZONE CREATED: {id} ({})", ability.id));

    if !zone_spec.triggers.on_appear.is_empty() {
        let scaled = scale_zone_effects(ability, cast_level, &zone_spec.triggers.on_appear);
        let members = zone_members_by_id(state, &id, log)?;
        for member in members {
            if !mark_fired_if_new(state, &id, member) {
                continue;
            }
            let context = EffectContext {
                actor,
                target: Some(member),
                source: Some(effect_source.clone()),
                attack: None,
                option: None,
                crit: false,
                damage_dealt: 0,
                damage_scale: 1.0,
                has_advantage: false,
                has_disadvantage: false,
                dc_override: dc,
            };
            apply_effects(state, &context, &scaled, rng, log)?;
        }
    }

    Ok(())
}

/// Fires `on_turn_start` for `actor` across all active zones (sorted by `id`).
pub(super) fn fire_turn_start(
    state: &mut EncounterState,
    actor: usize,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    fire_turn_phase(state, actor, ZoneTurnPhase::Start, rng, log)
}

/// Fires `on_turn_end` for `actor` across all active zones (sorted by `id`).
pub(super) fn fire_turn_end(
    state: &mut EncounterState,
    actor: usize,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    fire_turn_phase(state, actor, ZoneTurnPhase::End, rng, log)
}

/// Decrements `remaining_rounds` for zones owned by `actor` at the start of their turn.
pub(super) fn expire_caster_zones(state: &mut EncounterState, actor: usize, log: &mut dyn LogSink) {
    let caster_name = state.combatants[actor].name.clone();
    let drained = std::mem::take(&mut state.zones);
    let mut kept = Vec::with_capacity(drained.len());
    for mut zone in drained {
        if zone.source.as_deref() == Some(caster_name.as_str()) {
            if let Some(remaining) = zone.remaining_rounds.as_mut() {
                if *remaining <= 1 {
                    log.log(format_args!("ZONE EXPIRED: {} ({})", zone.id, zone.ability));
                    continue;
                }
                *remaining -= 1;
            }
        }
        kept.push(zone);
    }
    state.zones = kept;
}

/// Decrements `remaining_rounds` for sourceless zones (or zones whose caster is
/// absent/dead/dormant) when the round advances.
pub(super) fn expire_sourceless_zones(state: &mut EncounterState, log: &mut dyn LogSink) {
    let drained = std::mem::take(&mut state.zones);
    let mut kept = Vec::with_capacity(drained.len());
    for mut zone in drained {
        let caster_active = zone
            .source
            .as_deref()
            .and_then(|name| state.find_index(name).ok())
            .is_some_and(|idx| !state.combatants[idx].dormant && !state.combatants[idx].is_dead());
        if !caster_active {
            if let Some(remaining) = zone.remaining_rounds.as_mut() {
                if *remaining <= 1 {
                    log.log(format_args!("ZONE EXPIRED: {} ({})", zone.id, zone.ability));
                    continue;
                }
                *remaining -= 1;
            }
        }
        kept.push(zone);
    }
    state.zones = kept;
}

/// Removes all concentration zones belonging to `caster_name`.
pub(super) fn end_concentration_zones(
    state: &mut EncounterState,
    caster_name: &str,
    log: &mut dyn LogSink,
) {
    let mut kept = Vec::with_capacity(state.zones.len());
    for zone in state.zones.drain(..) {
        if zone.concentration && zone.source.as_deref() == Some(caster_name) {
            log.log(format_args!(
                "ZONE EXPIRED: {} ({}) (concentration ended)",
                zone.id, zone.ability
            ));
            continue;
        }
        kept.push(zone);
    }
    state.zones = kept;
}

/// Whether `ability.zone` has at least one scalable main damage/heal dice.
pub(super) fn zone_has_scalable_main_dice(zone: &ZoneSpec) -> bool {
    let triggers = &zone.triggers;
    has_scalable_main_dice(&triggers.on_appear)
        || has_scalable_main_dice(&triggers.on_enter)
        || triggers
            .on_move
            .as_ref()
            .is_some_and(|on_move| has_scalable_main_dice(&on_move.effects))
        || has_scalable_main_dice(&triggers.on_turn_start)
        || has_scalable_main_dice(&triggers.on_turn_end)
}

/// Replaces all main damage/heal dice instances in `effects` with `dice`.
pub(super) fn replace_all_main_dice(effects: &[Effect], dice: &str) -> Vec<Effect> {
    effects
        .iter()
        .map(|effect| match effect {
            Effect::Attack(attack) if !attack.damage.is_empty() => {
                let mut attack = attack.clone();
                attack.damage[0].dice = ExprValue::Text(dice.to_string());
                Effect::Attack(attack)
            }
            Effect::Save(save) => {
                let mut save = save.clone();
                for inner in &mut save.on_fail {
                    if let Effect::Damage(damage) = inner {
                        damage.dice = ExprValue::Text(dice.to_string());
                    }
                }
                Effect::Save(save)
            }
            Effect::Heal(heal) => {
                let mut heal = heal.clone();
                heal.dice = ExprValue::Text(dice.to_string());
                Effect::Heal(heal)
            }
            other => other.clone(),
        })
        .collect()
}

#[derive(Clone, Copy)]
enum ZoneTurnPhase {
    Start,
    End,
}

fn fire_turn_phase(
    state: &mut EncounterState,
    actor: usize,
    phase: ZoneTurnPhase,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if state.combatants[actor].dormant || state.combatants[actor].is_dead() {
        return Ok(());
    }
    let mut zone_ids: Vec<String> = state.zones.iter().map(|zone| zone.id.clone()).collect();
    zone_ids.sort();

    for zone_id in zone_ids {
        let Some(zone) = state.zones.iter().find(|z| z.id == zone_id).cloned() else {
            continue;
        };
        let Some(ability) = state.content.abilities.get(&zone.ability).cloned() else {
            continue;
        };
        let Some(zone_spec) = ability.zone.as_ref() else {
            continue;
        };
        let trigger_effects = match phase {
            ZoneTurnPhase::Start => &zone_spec.triggers.on_turn_start,
            ZoneTurnPhase::End => &zone_spec.triggers.on_turn_end,
        };
        if trigger_effects.is_empty() {
            continue;
        }
        let members = zone_members_by_id(state, &zone_id, log)?;
        if !members.contains(&actor) {
            continue;
        }
        if !mark_fired_if_new(state, &zone_id, actor) {
            continue;
        }
        let scaled = scale_zone_effects(&ability, zone.cast_level, trigger_effects);
        let source_actor = zone
            .source
            .as_deref()
            .and_then(|name| state.find_index(name).ok())
            .unwrap_or(actor);
        let mut effect_source = EffectSource::from_ability(&ability, &BTreeMap::new());
        if let Some(level) = zone.cast_level {
            effect_source.slot_level = Some(level as i32);
        }
        let context = EffectContext {
            actor: source_actor,
            target: Some(actor),
            source: Some(effect_source),
            attack: None,
            option: None,
            crit: false,
            damage_dealt: 0,
            damage_scale: 1.0,
            has_advantage: false,
            has_disadvantage: false,
            dc_override: zone.dc,
        };
        apply_effects(state, &context, &scaled, rng, log)?;
    }

    Ok(())
}

fn next_zone_id(state: &EncounterState, ability_id: &str) -> String {
    let base = format!("{ability_id}-{}", state.round);
    if !state.zones.iter().any(|zone| zone.id == base) {
        return base;
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}-{suffix}");
        if !state.zones.iter().any(|zone| zone.id == candidate) {
            return candidate;
        }
        suffix += 1;
    }
}

fn has_scalable_main_dice(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| match effect {
        Effect::Attack(attack) => !attack.damage.is_empty(),
        Effect::Save(save) => save
            .on_fail
            .iter()
            .any(|inner| matches!(inner, Effect::Damage(_))),
        Effect::Heal(_) => true,
        _ => false,
    })
}

fn scale_zone_effects(
    ability: &Ability,
    cast_level: Option<u32>,
    effects: &[Effect],
) -> Vec<Effect> {
    let dice = cast_level.and_then(|level| {
        ability
            .spell
            .as_ref()
            .and_then(|spell| spell.upcast.as_ref())
            .and_then(|upcast| upcast.dice_by_level.get(&(level as u8)))
            .map(String::as_str)
    });
    match dice {
        Some(dice) => replace_all_main_dice(effects, dice),
        None => effects.to_vec(),
    }
}

fn mark_fired_if_new(state: &mut EncounterState, zone_id: &str, target: usize) -> bool {
    let target_name = state.combatants[target].name.clone();
    let key = (state.round, state.turn);
    let Some(zone) = state.zones.iter_mut().find(|zone| zone.id == zone_id) else {
        return false;
    };
    if zone.fired.get(&target_name).copied() == Some(key) {
        return false;
    }
    zone.fired.insert(target_name, key);
    true
}

fn is_immune(zone: &ActiveZone, name: &str) -> bool {
    zone.immune
        .iter()
        .any(|exempt| exempt.eq_ignore_ascii_case(name))
}

fn zone_members_by_id(
    state: &EncounterState,
    zone_id: &str,
    log: &mut dyn LogSink,
) -> Result<Vec<usize>> {
    let Some(zone) = state.zones.iter().find(|zone| zone.id == zone_id) else {
        return Ok(Vec::new());
    };
    let (origin_pos, origin_facing, origin_creature, exclude) = match &zone.origin {
        ZoneOrigin::Caster { name } => {
            let Ok(caster_idx) = state.find_index(name) else {
                return Ok(Vec::new());
            };
            let pose_facing = spatial_pose_for_position(
                state,
                &state.combatants[caster_idx].position(),
                Some(caster_idx),
            )
            .and_then(|pose| pose.facing);
            let exclude = if zone.follow_caster {
                Some(caster_idx)
            } else {
                None
            };
            (
                state.combatants[caster_idx].position(),
                pose_facing,
                Some(caster_idx),
                exclude,
            )
        }
        ZoneOrigin::Fixed { position, facing } => (position.clone(), *facing, None, None),
    };

    let raw_members = match &zone.geometry {
        ZoneGeometry::Area {
            shape,
            size_ft,
            width_ft,
        } => {
            let area_spec = AreaSpec {
                shape: Some(*shape),
                radius: *size_ft,
                width_ft: *width_ft,
            };
            let grid_scene = state
                .space()
                .is_some_and(|space| space.mode() == SceneMode::Grid);
            if grid_scene && !spatial_query_enabled(state) {
                if let Position::Cell { x, y } = origin_pos {
                    let pose = SpatialPose {
                        cell: CellPos { x, y, z: 0 },
                        footprint: Footprint::ONE,
                        facing: origin_facing,
                    };
                    let profile = state.effective_spatial_profile();
                    let spec = AreaSpecV1 {
                        shape: *shape,
                        size_ft: *size_ft,
                        width_ft: *width_ft,
                    };
                    let area = crate::space::area_cells(&spec, &pose, &profile)
                        .map_err(|error| anyhow!("area shape {shape:?}: {error}"))?;
                    let cells: BTreeSet<(i32, i32)> =
                        area.cells.iter().map(|cell| (cell.x, cell.y)).collect();
                    state
                        .combatants
                        .iter()
                        .enumerate()
                        .filter(|(index, combatant)| {
                            Some(*index) != exclude && !combatant.dormant && !combatant.is_dead()
                        })
                        .filter(|(_, combatant)| {
                            matches!(
                                combatant.position(),
                                Position::Cell { x, y } if cells.contains(&(x, y))
                            )
                        })
                        .map(|(index, _)| index)
                        .collect()
                } else {
                    area_targets(
                        state,
                        &origin_pos,
                        origin_creature,
                        Some(&area_spec),
                        origin_facing,
                    )?
                }
            } else if !grid_scene && state.space().is_some() {
                log.log(format_args!(
                    "zone `{}` — a zone scene cannot express the {}: using the radius",
                    zone.id,
                    area_shape_label(*shape)
                ));
                area_targets(
                    state,
                    &origin_pos,
                    origin_creature,
                    Some(&area_spec),
                    origin_facing,
                )?
            } else {
                area_targets(
                    state,
                    &origin_pos,
                    origin_creature,
                    Some(&area_spec),
                    origin_facing,
                )?
            }
        }
        ZoneGeometry::Wall {
            length_ft,
            height_ft,
            ring,
        } => wall_members(
            state,
            &origin_pos,
            origin_facing,
            origin_creature,
            *length_ft,
            *height_ft,
            *ring,
        )?,
    };

    Ok(raw_members
        .into_iter()
        .filter(|index| Some(*index) != exclude)
        .filter(|index| !state.combatants[*index].dormant && !state.combatants[*index].is_dead())
        .filter(|index| !is_immune(zone, &state.combatants[*index].name))
        .collect())
}

fn wall_members(
    state: &EncounterState,
    origin_pos: &Position,
    origin_facing: Option<Facing>,
    origin_creature: Option<usize>,
    length_ft: i32,
    height_ft: i32,
    ring: bool,
) -> Result<Vec<usize>> {
    let profile = state.effective_spatial_profile();
    let origin_pose =
        spatial_pose_for_position(state, origin_pos, origin_creature).unwrap_or(match origin_pos {
            Position::Cell { x, y } => SpatialPose {
                cell: CellPos { x: *x, y: *y, z: 0 },
                footprint: Footprint::ONE,
                facing: origin_facing,
            },
            Position::Zone { .. } => {
                let area_spec = AreaSpec {
                    shape: Some(AreaShape::Sphere),
                    radius: length_ft,
                    width_ft: None,
                };
                return area_targets(
                    state,
                    origin_pos,
                    origin_creature,
                    Some(&area_spec),
                    origin_facing,
                );
            }
        });
    let cell_size_ft = 5;
    let cell_height_ft = state
        .scene
        .as_ref()
        .and_then(|scene| scene.cell_height_ft)
        .unwrap_or(5);
    let origin_z_ft = origin_pose.cell.z * cell_height_ft;
    if ring {
        let radius_ft = (length_ft / 2).max(cell_size_ft);
        let min_r = (radius_ft - cell_size_ft).max(0);
        let max_r = radius_ft;
        return Ok(state
            .combatants
            .iter()
            .enumerate()
            .filter(|(_, combatant)| !combatant.dormant && !combatant.is_dead())
            .filter(|(index, _)| {
                let Some(body) = spatial_body_for(state, *index) else {
                    return false;
                };
                let body_z_ft = body.pose.cell.z * cell_height_ft;
                if body_z_ft >= origin_z_ft + height_ft {
                    return false;
                }
                let dx = (body.pose.cell.x - origin_pose.cell.x).abs() * cell_size_ft;
                let dy = (body.pose.cell.y - origin_pose.cell.y).abs() * cell_size_ft;
                let dist = dx.max(dy);
                dist >= min_r && dist <= max_r
            })
            .map(|(index, _)| index)
            .collect());
    }

    let mut pose = origin_pose;
    if origin_facing.is_some() {
        pose.facing = origin_facing;
    }
    let spec = AreaSpecV1 {
        shape: AreaShape::Line,
        size_ft: length_ft,
        width_ft: Some(cell_size_ft),
    };
    let area = crate::space::area_cells(&spec, &pose, &profile)
        .map_err(|error| anyhow!("wall line: {error}"))?;
    let cells: BTreeSet<(i32, i32)> = area.cells.iter().map(|cell| (cell.x, cell.y)).collect();
    Ok(state
        .combatants
        .iter()
        .enumerate()
        .filter(|(_, combatant)| !combatant.dormant && !combatant.is_dead())
        .filter(|(index, combatant)| {
            let z_ft = spatial_body_for(state, *index)
                .map(|body| body.pose.cell.z * cell_height_ft)
                .unwrap_or(0);
            if z_ft >= origin_z_ft + height_ft {
                return false;
            }
            matches!(
                combatant.position(),
                Position::Cell { x, y } if cells.contains(&(x, y))
            )
        })
        .map(|(index, _)| index)
        .collect())
}
