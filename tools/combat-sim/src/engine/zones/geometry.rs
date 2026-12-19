use super::*;

pub(super) fn zone_members_by_id(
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
            height_ft, ring, ..
        } => wall_members(state, zone, *height_ft, *ring)?,
    };

    Ok(raw_members
        .into_iter()
        .filter(|index| Some(*index) != exclude)
        .filter(|index| !state.combatants[*index].dormant && !state.combatants[*index].is_dead())
        .filter(|index| !is_immune(zone, &state.combatants[*index].name))
        .filter(|index| !is_hostile_excluded(state, zone, *index))
        .collect())
}

fn wall_members(
    state: &EncounterState,
    zone: &ActiveZone,
    height_ft: i32,
    ring: bool,
) -> Result<Vec<usize>> {
    let Some((origin_pos, origin_z_ft, origin_facing, origin_creature, _)) =
        resolve_zone_origin(state, zone, None)
    else {
        return Ok(Vec::new());
    };
    let ZoneGeometry::Wall { length_ft, .. } = &zone.geometry else {
        return Ok(Vec::new());
    };
    // A pure zone graph has no horizontal footprint: keep the existing
    // radius approximation.
    if matches!(origin_pos, Position::Zone { .. }) {
        let area_spec = AreaSpec {
            shape: Some(AreaShape::Sphere),
            radius: *length_ft,
            width_ft: None,
        };
        return area_targets(
            state,
            &origin_pos,
            origin_creature,
            Some(&area_spec),
            origin_facing,
        );
    }
    let cells = wall_cells(state, zone, None)?;
    Ok(state
        .combatants
        .iter()
        .enumerate()
        .filter(|(_, combatant)| !combatant.dormant && !combatant.is_dead())
        .filter(|(index, combatant)| {
            let z_ft = if ring {
                let Some(body) = spatial_body_for(state, *index) else {
                    return false;
                };
                body.pose.cell.z
            } else {
                spatial_body_for(state, *index)
                    .map(|body| body.pose.cell.z)
                    .unwrap_or(0)
            };
            if z_ft < origin_z_ft || z_ft >= origin_z_ft + height_ft {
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

/// Horizontal cell footprint of a wall zone, in grid coordinates.
///
/// The single implementation shared by `wall_members`, `zone_grid_cells` and
/// `position_in_zone_with_origin` (U-B2-13). `origin` overrides the stored
/// origin position and its z in feet (sweeps use the old/new origin). A
/// `Position::Zone` origin has no grid footprint: it returns an empty set and
/// callers keep their pure-zone-graph approximation.
pub(super) fn wall_cells(
    state: &EncounterState,
    zone: &ActiveZone,
    origin: Option<(&Position, i32)>,
) -> Result<BTreeSet<(i32, i32)>> {
    let ZoneGeometry::Wall {
        length_ft, ring, ..
    } = &zone.geometry
    else {
        bail!("zone `{}` is not a wall", zone.id);
    };
    let (origin_pos, origin_z_ft, origin_facing, origin_creature) = match origin {
        // A moved origin keeps the wall's stored near-side normal.
        Some((position, z_ft)) => {
            let facing = match &zone.origin {
                ZoneOrigin::Fixed { facing, .. } => *facing,
                ZoneOrigin::Caster { .. } => None,
            };
            (position.clone(), z_ft, facing, None)
        }
        None => {
            let Some((position, z_ft, facing, creature, _)) =
                resolve_zone_origin(state, zone, None)
            else {
                return Ok(BTreeSet::new());
            };
            (position, z_ft, facing, creature)
        }
    };
    let Position::Cell { x, y } = origin_pos else {
        return Ok(BTreeSet::new());
    };
    let mut origin_pose =
        spatial_pose_for_position(state, &origin_pos, origin_creature).unwrap_or(SpatialPose {
            cell: CellPos {
                x,
                y,
                z: origin_z_ft,
            },
            footprint: Footprint::ONE,
            facing: origin_facing,
        });
    if origin_facing.is_some() {
        origin_pose.facing = origin_facing;
    }

    let cell_size_ft = 5;
    if *ring {
        let radius_ft = (length_ft / 2).max(cell_size_ft);
        let min_r = (radius_ft - cell_size_ft).max(0);
        let max_cells = radius_ft / cell_size_ft + 1;
        let mut cells = BTreeSet::new();
        for dy in -max_cells..=max_cells {
            for dx in -max_cells..=max_cells {
                let dist = dx.abs().max(dy.abs()) * cell_size_ft;
                if dist >= min_r && dist <= radius_ft {
                    cells.insert((origin_pose.cell.x + dx, origin_pose.cell.y + dy));
                }
            }
        }
        return Ok(cells);
    }

    // DEC-B2-23: a straight wall is centred on the target point and runs
    // perpendicular to its near-side normal. `n = ceil(length_ft / 5)` cells,
    // offsets `-(n-1)/2 ..= n/2` relative to the centre cell (Cube's centred
    // convention), one cell thick.
    let n = ((*length_ft + cell_size_ft - 1) / cell_size_ft).max(1);
    let left = (n - 1) / 2;
    let right = n / 2;
    let near = origin_pose.facing.unwrap_or(Facing::North);
    let mut cells = BTreeSet::new();
    for side in -left..=right {
        let (x, y) = match near {
            Facing::North | Facing::South => {
                (origin_pose.cell.x.saturating_add(side), origin_pose.cell.y)
            }
            Facing::East | Facing::West => {
                (origin_pose.cell.x, origin_pose.cell.y.saturating_add(side))
            }
        };
        cells.insert((x, y));
    }
    Ok(cells)
}

/// F2: whether a hook has killed the mover or displaced it from the cell the
/// rest of this step's membership was computed against.
fn move_subject_lost(state: &EncounterState, mover: usize, new_pos: &Position) -> bool {
    state.combatants[mover].is_dead()
        || state.combatants[mover].hp <= 0
        || state.combatants[mover].position() != new_pos.clone()
}

/// Sweeps a zone whose origin moved from `old_origin` to `new_origin`: settles
/// `on_leave` for creatures no longer covered, and — only when the data sets
/// `enter_on_moved_into` — `on_enter` for creatures newly covered (DEC-B2-22,
/// Z-52). Shared by followed emanations and `zone move`.
pub(super) fn sweep_zone_origin(
    state: &mut EncounterState,
    zone: &ActiveZone,
    actor: usize,
    exclude: Option<usize>,
    old_origin: (&Position, i32),
    new_origin: (&Position, i32),
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let Some(ability) = state.content.abilities.get(&zone.ability).cloned() else {
        return Ok(());
    };
    let Some(zone_spec) = ability.zone.as_ref() else {
        return Ok(());
    };
    if zone_spec.triggers.on_enter.is_empty() && zone_spec.triggers.on_leave.is_empty() {
        return Ok(());
    }
    let enter_on_moved_into = zone_spec.enter_on_moved_into;
    let scaled = scale_zone_effects(&ability, zone.cast_level, &zone_spec.triggers.on_enter);
    let mut effect_source = EffectSource::from_ability(&ability, &BTreeMap::new());
    if let Some(level) = zone.cast_level {
        effect_source.slot_level = Some(level as i32);
    }
    let candidate_count = state.combatants.len();
    for other in 0..candidate_count {
        if Some(other) == exclude
            || state.combatants[other].dormant
            || state.combatants[other].is_dead()
            || is_immune(zone, &state.combatants[other].name)
            || is_hostile_excluded(state, zone, other)
        {
            continue;
        }
        let other_pos = state.combatants[other].position();
        let other_z_ft = combatant_z_ft(state, other);
        let was_in = position_in_zone_with_origin(
            state,
            zone,
            &other_pos,
            other_z_ft,
            Some(other),
            Some((old_origin.0, old_origin.1, None)),
        )?;
        let now_in = position_in_zone_with_origin(
            state,
            zone,
            &other_pos,
            other_z_ft,
            Some(other),
            Some((new_origin.0, new_origin.1, None)),
        )?;
        if enter_on_moved_into
            && !was_in
            && now_in
            && !zone_spec.triggers.on_enter.is_empty()
            && mark_fired_if_new(state, &zone.id, other)
        {
            let context = EffectContext {
                actor,
                target: Some(other),
                source: Some(effect_source.clone()),
                attack: None,
                option: None,
                crit: false,
                damage_dealt: 0,
                damage_scale: 1.0,
                has_advantage: false,
                has_disadvantage: false,
                dc_override: zone.dc,
            };
            if apply_zone_effects_and_drain_pool(state, &zone.id, &context, &scaled, rng, log)? {
                break;
            }
        }
        // DEC-B2-15: a creature swept out of the zone leaves it. `on_leave` is
        // not bound by `fired`, and it is not gated on `enter_on_moved_into`.
        if was_in && !now_in {
            fire_on_leave(state, zone, other, log)?;
        }
    }
    Ok(())
}

/// Creatures hit by a wall's `on_turn_end_side`: inside the wall or within
/// `within_ft` of the selected side (DEC-B2-25).
///
/// The band is a four-neighbour flood that starts from the wall cells and
/// takes at most `within_ft / 5` steps without crossing the wall. A straight
/// wall keeps the chosen half by the signed coordinate along its near-side
/// normal (cells on the wall-axis extension at coordinate 0 belong to neither
/// side); a ring keeps the inner (`near`) or outer (`far`) side by Chebyshev
/// distance to the centre.
pub(super) fn wall_side_band_members(
    state: &EncounterState,
    zone: &ActiveZone,
    within_ft: i32,
) -> Result<Vec<usize>> {
    let ZoneGeometry::Wall {
        length_ft,
        height_ft,
        ring,
    } = &zone.geometry
    else {
        return Ok(Vec::new());
    };
    let Some(side) = zone.side else {
        return Ok(Vec::new());
    };
    let Some((origin_pos, origin_z_ft, origin_facing, _, _)) =
        resolve_zone_origin(state, zone, None)
    else {
        return Ok(Vec::new());
    };
    let Position::Cell {
        x: origin_x,
        y: origin_y,
    } = origin_pos
    else {
        return Ok(Vec::new());
    };
    let wall = wall_cells(state, zone, None)?;
    if wall.is_empty() {
        return Ok(Vec::new());
    }

    let cell_size_ft = 5;
    let steps = (within_ft / cell_size_ft).max(0);
    let mut reachable = wall.clone();
    let mut frontier: Vec<(i32, i32)> = wall.iter().copied().collect();
    for _ in 0..steps {
        let mut next = Vec::new();
        for (x, y) in frontier {
            for (nx, ny) in [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)] {
                if wall.contains(&(nx, ny)) || !reachable.insert((nx, ny)) {
                    continue;
                }
                next.push((nx, ny));
            }
        }
        frontier = next;
        if frontier.is_empty() {
            break;
        }
    }

    let near = origin_facing.unwrap_or(Facing::North);
    let radius_ft = (*length_ft / 2).max(cell_size_ft);
    let mut band: BTreeSet<(i32, i32)> = BTreeSet::new();
    for &(x, y) in &reachable {
        if wall.contains(&(x, y)) {
            continue;
        }
        let on_side = if *ring {
            let dist = (x - origin_x).abs().max((y - origin_y).abs()) * cell_size_ft;
            match side {
                ZoneSide::Near => dist < radius_ft,
                ZoneSide::Far => dist > radius_ft,
            }
        } else {
            let signed = signed_along_normal(near, x - origin_x, y - origin_y);
            match side {
                ZoneSide::Near => signed > 0,
                ZoneSide::Far => signed < 0,
            }
        };
        if on_side {
            band.insert((x, y));
        }
    }

    Ok(state
        .combatants
        .iter()
        .enumerate()
        .filter(|(_, combatant)| !combatant.dormant && !combatant.is_dead())
        .filter(|(index, combatant)| {
            if is_immune(zone, &combatant.name) {
                return false;
            }
            let Position::Cell { x, y } = combatant.position() else {
                return false;
            };
            if wall.contains(&(x, y)) {
                // Inside the wall still respects its vertical extent.
                let z_ft = combatant_z_ft(state, *index);
                return z_ft >= origin_z_ft && z_ft < origin_z_ft + *height_ft;
            }
            band.contains(&(x, y))
        })
        .map(|(index, _)| index)
        .collect())
}

/// Signed coordinate of `(dx, dy)` along `facing`'s normal (positive = the
/// direction the normal points at, which is the wall's near side).
fn signed_along_normal(facing: Facing, dx: i32, dy: i32) -> i32 {
    match facing {
        Facing::North => -dy,
        Facing::East => dx,
        Facing::South => dy,
        Facing::West => -dx,
    }
}

/// Handles zone entry, per-foot movement triggers, followed-emanation sweeps,
/// and mid-turn `SpeedHalved` adjustments when `mover` moves from `old_pos`
/// (`old_z_ft`) to `new_pos` (`new_z_ft`).
pub(in crate::engine) fn fire_move(
    state: &mut EncounterState,
    mover: usize,
    old_pos: &Position,
    old_z_ft: i32,
    new_pos: &Position,
    new_z_ft: i32,
    step_ft: i32,
    mut move_accum: Option<&mut BTreeMap<String, i32>>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if state.zones.is_empty()
        || state.combatants[mover].dormant
        || state.combatants[mover].is_dead()
    {
        return Ok(());
    }

    let mover_name = state.combatants[mover].name.clone();
    let mut zone_ids: Vec<String> = state.zones.iter().map(|zone| zone.id.clone()).collect();
    zone_ids.sort();

    // 1. Followed emanations carried by `mover`: sweep newly covered creatures.
    // The sweep is shared with `zone move` (DEC-B2-22).
    for zone_id in &zone_ids {
        let Some(zone) = state.zones.iter().find(|z| z.id == *zone_id).cloned() else {
            continue;
        };
        if !zone.follow_caster
            || !matches!(&zone.origin, ZoneOrigin::Caster { name } if name.eq_ignore_ascii_case(&mover_name))
        {
            continue;
        }
        sweep_zone_origin(
            state,
            &zone,
            mover,
            Some(mover),
            (old_pos, old_z_ft),
            (new_pos, new_z_ft),
            rng,
            log,
        )?;
    }

    // 2a. Zones the mover just left: settle `on_leave` before this step's
    // `on_enter` / `on_move` (DEC-B2-15; order is part of the contract).
    for zone_id in &zone_ids {
        let Some(zone) = state.zones.iter().find(|z| z.id == *zone_id).cloned() else {
            continue;
        };
        if is_immune(&zone, &mover_name) || !zone_has_on_leave(state, &zone) {
            continue;
        }
        let was_in =
            position_in_zone_with_origin(state, &zone, old_pos, old_z_ft, Some(mover), None)?;
        let now_in =
            position_in_zone_with_origin(state, &zone, new_pos, new_z_ft, Some(mover), None)?;
        if was_in && !now_in {
            fire_on_leave(state, &zone, mover, log)?;
        }
    }

    // 2. Zones that `mover` enters or moves through.
    for zone_id in &zone_ids {
        let Some(zone) = state.zones.iter().find(|z| z.id == *zone_id).cloned() else {
            continue;
        };
        if is_immune(&zone, &mover_name) || is_hostile_excluded(state, &zone, mover) {
            continue;
        }
        if zone.follow_caster
            && matches!(&zone.origin, ZoneOrigin::Caster { name } if name.eq_ignore_ascii_case(&mover_name))
        {
            continue;
        }
        let Some(ability) = state.content.abilities.get(&zone.ability).cloned() else {
            continue;
        };
        let Some(zone_spec) = ability.zone.as_ref() else {
            continue;
        };
        let was_in =
            position_in_zone_with_origin(state, &zone, old_pos, old_z_ft, Some(mover), None)?;
        let now_in =
            position_in_zone_with_origin(state, &zone, new_pos, new_z_ft, Some(mover), None)?;
        let source_actor = zone
            .source
            .as_deref()
            .and_then(|name| state.find_index(name).ok())
            .unwrap_or(mover);
        let mut effect_source = EffectSource::from_ability(&ability, &BTreeMap::new());
        if let Some(level) = zone.cast_level {
            effect_source.slot_level = Some(level as i32);
        }

        let mut pool_exhausted = false;
        if !was_in
            && now_in
            && !zone_spec.triggers.on_enter.is_empty()
            && mark_fired_if_new(state, zone_id, mover)
        {
            let scaled =
                scale_zone_effects(&ability, zone.cast_level, &zone_spec.triggers.on_enter);
            let context = EffectContext {
                actor: source_actor,
                target: Some(mover),
                source: Some(effect_source.clone()),
                attack: None,
                option: None,
                crit: false,
                damage_dealt: 0,
                damage_scale: 1.0,
                has_advantage: false,
                has_disadvantage: false,
                dc_override: zone.dc,
            };
            pool_exhausted =
                apply_zone_effects_and_drain_pool(state, zone_id, &context, &scaled, rng, log)?;
        }

        // F2: a lethal/displacing `on_enter` expires `was_in` / `now_in` and
        // the whole step (including later zones and the speed section).
        if move_subject_lost(state, mover, new_pos) {
            return Ok(());
        }
        if pool_exhausted {
            continue;
        }

        if now_in && step_ft > 0 {
            if let (Some(accum), Some(on_move)) = (
                move_accum.as_deref_mut(),
                zone_spec.triggers.on_move.as_ref(),
            ) {
                let entry = accum.entry(zone_id.clone()).or_insert(0);
                *entry += step_ft;
                if on_move.per_feet > 0 && !on_move.effects.is_empty() {
                    let scaled = scale_zone_effects(&ability, zone.cast_level, &on_move.effects);
                    while *entry >= on_move.per_feet {
                        *entry -= on_move.per_feet;
                        let context = EffectContext {
                            actor: source_actor,
                            target: Some(mover),
                            source: Some(effect_source.clone()),
                            attack: None,
                            option: None,
                            crit: false,
                            damage_dealt: 0,
                            damage_scale: 1.0,
                            has_advantage: false,
                            has_disadvantage: false,
                            dc_override: zone.dc,
                        };
                        let exhausted = apply_zone_effects_and_drain_pool(
                            state, zone_id, &context, &scaled, rng, log,
                        )?;
                        // S-b: a lethal tick (or one that moves the subject)
                        // ends the remaining per-foot settlements. The unused
                        // remainder stays in the accumulator.
                        if exhausted || move_subject_lost(state, mover, new_pos) {
                            break;
                        }
                    }
                    // F2: stop the whole step rather than moving on to the next
                    // zone with stale membership.
                    if move_subject_lost(state, mover, new_pos) {
                        return Ok(());
                    }
                }
            }
        }
    }

    // 3. Mid-turn SpeedHalved adjustment (DEC-B2-6).
    if !has_non_zone_speed_halved(state, mover) {
        let was_slowed = any_speed_halved_at(state, mover, &mover_name, old_pos, old_z_ft)?;
        let now_slowed = any_speed_halved_at(state, mover, &mover_name, new_pos, new_z_ft)?;
        let delta = unhalved_effective_speed(state, mover) / 2;
        if delta > 0 {
            if !was_slowed && now_slowed {
                let next_left = (state.combatants[mover].speed_left - delta).max(0);
                state.combatants[mover].speed_left = next_left;
                log.log(format_args!(
                    "{mover_name} enters a speed-halving zone (-{delta} ft remaining movement)"
                ));
            } else if was_slowed && !now_slowed {
                state.combatants[mover].speed_left += delta;
                log.log(format_args!(
                    "{mover_name} leaves speed-halving zone (+{delta} ft remaining movement)"
                ));
            }
        }
    }

    Ok(())
}

/// Grid cells covered by any active zone tagged `DifficultTerrain`.
pub(in crate::engine) fn difficult_zone_cells(
    state: &EncounterState,
    grid: &GridMap,
) -> BTreeSet<(i32, i32)> {
    let mut cells = BTreeSet::new();
    for zone in &state.zones {
        if !zone.tags.contains(&ZoneTag::DifficultTerrain) {
            continue;
        }
        let Ok(zone_cells) = zone_grid_cells(state, zone) else {
            continue;
        };
        for (x, y) in zone_cells {
            if x >= 0 && y >= 0 && x < grid.width && y < grid.height {
                cells.insert((x, y));
            }
        }
    }
    cells
}

/// Grid cells blocked for `mover` at altitude `plane_z` by any active zone
/// tagged `BlocksMovement` (e.g. Wall of Force, Wall of Stone, Antilife Shell).
pub(in crate::engine) fn blocking_zone_cells(
    state: &EncounterState,
    grid: &GridMap,
    mover: usize,
    plane_z: i32,
) -> BTreeSet<(i32, i32)> {
    let mover_name = &state.combatants[mover].name;
    let mut cells = BTreeSet::new();
    for zone in &state.zones {
        if !zone.tags.contains(&ZoneTag::BlocksMovement)
            || is_immune(zone, mover_name)
            || is_hostile_excluded(state, zone, mover)
        {
            continue;
        }
        if zone.follow_caster
            && matches!(&zone.origin, ZoneOrigin::Caster { name } if name.eq_ignore_ascii_case(mover_name))
        {
            continue;
        }
        let origin_z = resolve_zone_origin(state, zone, None)
            .map(|(_, z, _, _, _)| z)
            .unwrap_or(0);
        if let ZoneGeometry::Wall { height_ft, .. } = &zone.geometry {
            if plane_z < origin_z || plane_z >= origin_z + *height_ft {
                continue;
            }
        }
        let Ok(zone_cells) = zone_grid_cells(state, zone) else {
            continue;
        };
        for (x, y) in zone_cells {
            if x >= 0 && y >= 0 && x < grid.width && y < grid.height {
                cells.insert((x, y));
            }
        }
    }
    cells
}

/// Whether `pos` lies inside any active zone tagged `DifficultTerrain`.
pub(in crate::engine) fn position_is_zone_difficult(
    state: &EncounterState,
    pos: &Position,
) -> bool {
    state.zones.iter().any(|zone| {
        zone.tags.contains(&ZoneTag::DifficultTerrain)
            && position_in_zone_with_origin(state, zone, pos, 0, None, None).unwrap_or(false)
    })
}

/// Whether combatant `index` is currently inside a non-immune `SpeedHalved` zone.
pub(in crate::engine) fn in_speed_halved_zone(state: &EncounterState, index: usize) -> bool {
    let combatant = &state.combatants[index];
    if combatant.dormant || combatant.is_dead() {
        return false;
    }
    let pos = combatant.position();
    let z_ft = combatant_z_ft(state, index);
    any_speed_halved_at(state, index, &combatant.name, &pos, z_ft).unwrap_or(false)
}

fn any_speed_halved_at(
    state: &EncounterState,
    subject_idx: usize,
    subject_name: &str,
    pos: &Position,
    z_ft: i32,
) -> Result<bool> {
    for zone in &state.zones {
        if !zone.tags.contains(&ZoneTag::SpeedHalved) || is_immune(zone, subject_name) {
            continue;
        }
        if position_in_zone_with_origin(state, zone, pos, z_ft, Some(subject_idx), None)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn combatant_in_silenced_zone(state: &EncounterState, subject: usize) -> bool {
    let pos = state.combatants[subject].position();
    let z_ft = combatant_z_ft(state, subject);
    let subject_name = &state.combatants[subject].name;
    state.zones.iter().any(|zone| {
        if !zone.tags.contains(&ZoneTag::Silenced) || is_immune(zone, subject_name) {
            return false;
        }
        position_in_zone_with_origin(state, zone, &pos, z_ft, Some(subject), None).unwrap_or(false)
    })
}

pub(crate) fn spell_blocked_by_barrier(
    state: &EncounterState,
    caster: usize,
    target: usize,
    spell_level: u8,
) -> Option<(String, u8)> {
    let caster_pos = state.combatants[caster].position();
    let caster_z = combatant_z_ft(state, caster);
    let target_pos = state.combatants[target].position();
    let target_z = combatant_z_ft(state, target);
    for zone in &state.zones {
        let Some(ability) = state.content.abilities.get(&zone.ability) else {
            continue;
        };
        let Some(spec) = ability.zone.as_ref() else {
            continue;
        };
        let Some(base_max) = spec.blocks_spells_up_to_level else {
            continue;
        };
        let max_level = if spec.blocks_spells_scale_with_slot {
            let spell_base = ability.slot_level.unwrap_or(0).max(0) as u8;
            let cast_lvl = zone.cast_level.unwrap_or(u32::from(spell_base)) as u8;
            base_max.saturating_add(cast_lvl.saturating_sub(spell_base))
        } else {
            base_max
        };
        if spell_level > max_level {
            continue;
        }
        let target_inside =
            position_in_zone_with_origin(state, zone, &target_pos, target_z, Some(target), None)
                .unwrap_or(false);
        if !target_inside {
            continue;
        }
        let caster_inside =
            position_in_zone_with_origin(state, zone, &caster_pos, caster_z, Some(caster), None)
                .unwrap_or(false);
        if !caster_inside {
            return Some((ability.display_name().to_string(), max_level));
        }
    }
    None
}

pub(super) fn combatant_z_ft(state: &EncounterState, index: usize) -> i32 {
    state.combatants[index]
        .pose
        .map(|pose| pose.cell.z)
        .unwrap_or_else(|| state.combatants[index].vertical_state().altitude_ft)
}

pub(in crate::engine) fn zone_grid_cells(
    state: &EncounterState,
    zone: &ActiveZone,
) -> Result<BTreeSet<(i32, i32)>> {
    let Some((origin_pos, origin_z_ft, origin_facing, origin_creature, _)) =
        resolve_zone_origin(state, zone, None)
    else {
        return Ok(BTreeSet::new());
    };
    let profile = state.effective_spatial_profile();
    let origin_pose = spatial_pose_for_position(state, &origin_pos, origin_creature)
        .map(|mut pose| {
            if origin_facing.is_some() {
                pose.facing = origin_facing;
            }
            pose
        })
        .unwrap_or(match origin_pos {
            Position::Cell { x, y } => SpatialPose {
                cell: CellPos {
                    x,
                    y,
                    z: origin_z_ft,
                },
                footprint: Footprint::ONE,
                facing: origin_facing,
            },
            Position::Zone { .. } => return Ok(BTreeSet::new()),
        });

    match &zone.geometry {
        ZoneGeometry::Area {
            shape,
            size_ft,
            width_ft,
        } => {
            let spec = AreaSpecV1 {
                shape: *shape,
                size_ft: *size_ft,
                width_ft: *width_ft,
            };
            let area = crate::space::area_cells(&spec, &origin_pose, &profile)
                .map_err(|error| anyhow!("zone grid area {shape:?}: {error}"))?;
            Ok(area.cells.iter().map(|cell| (cell.x, cell.y)).collect())
        }
        ZoneGeometry::Wall { .. } => wall_cells(state, zone, None),
    }
}

fn resolve_zone_origin(
    state: &EncounterState,
    zone: &ActiveZone,
    origin_override: Option<(&Position, i32, Option<Facing>)>,
) -> Option<(Position, i32, Option<Facing>, Option<usize>, Option<usize>)> {
    if let Some((pos, z_ft, facing)) = origin_override {
        let exclude = match &zone.origin {
            ZoneOrigin::Caster { name } if zone.follow_caster => state.find_index(name).ok(),
            _ => None,
        };
        return Some((pos.clone(), z_ft, facing, None, exclude));
    }
    match &zone.origin {
        ZoneOrigin::Caster { name } => {
            let caster_idx = state.find_index(name).ok()?;
            let pos = state.combatants[caster_idx].position();
            let z_ft = combatant_z_ft(state, caster_idx);
            let facing =
                spatial_pose_for_position(state, &pos, Some(caster_idx)).and_then(|p| p.facing);
            let exclude = if zone.follow_caster {
                Some(caster_idx)
            } else {
                None
            };
            Some((pos, z_ft, facing, Some(caster_idx), exclude))
        }
        ZoneOrigin::Fixed { position, facing } => Some((position.clone(), 0, *facing, None, None)),
    }
}

pub(in crate::engine) fn position_in_zone_with_origin(
    state: &EncounterState,
    zone: &ActiveZone,
    pos: &Position,
    z_ft: i32,
    subject_idx: Option<usize>,
    origin_override: Option<(&Position, i32, Option<Facing>)>,
) -> Result<bool> {
    let Some((origin_pos, origin_z_ft, origin_facing, origin_creature, exclude)) =
        resolve_zone_origin(state, zone, origin_override)
    else {
        return Ok(false);
    };
    if subject_idx.is_some() && subject_idx == exclude {
        return Ok(false);
    }

    match &zone.geometry {
        ZoneGeometry::Area {
            shape,
            size_ft,
            width_ft,
        } => {
            let grid_scene = state
                .space()
                .is_some_and(|space| space.mode() == SceneMode::Grid);
            // R5: a spatial grid judges membership by the subject's whole body
            // (footprint x vertical band), the same rule as
            // `zone_members_by_id` -> `area_members`.
            if grid_scene && spatial_query_enabled(state) {
                if let Some(subject) = subject_idx {
                    let Position::Cell { x, y } = pos else {
                        return Ok(false);
                    };
                    let profile = state.effective_spatial_profile();
                    let origin_pose =
                        spatial_pose_for_position(state, &origin_pos, origin_creature)
                            .map(|mut pose| {
                                if origin_facing.is_some() {
                                    pose.facing = origin_facing;
                                }
                                pose
                            })
                            .unwrap_or(match origin_pos {
                                Position::Cell { x: ox, y: oy } => SpatialPose {
                                    cell: CellPos {
                                        x: ox,
                                        y: oy,
                                        z: origin_z_ft,
                                    },
                                    footprint: Footprint::ONE,
                                    facing: origin_facing,
                                },
                                Position::Zone { .. } => return Ok(false),
                            });
                    let spec = AreaSpecV1 {
                        shape: *shape,
                        size_ft: *size_ft,
                        width_ft: *width_ft,
                    };
                    let area = crate::space::area_cells(&spec, &origin_pose, &profile)
                        .map_err(|error| anyhow!("area shape {shape:?}: {error}"))?;
                    let Some(subject_body) = spatial_body_for(state, subject) else {
                        return Ok(false);
                    };
                    let mut subject_pose = subject_body.pose;
                    subject_pose.cell = CellPos {
                        x: *x,
                        y: *y,
                        z: z_ft,
                    };
                    let target =
                        SpatialBody::new(subject_body.id.clone(), subject_pose, subject_body.size)
                            .with_height(subject_body.height_ft);
                    let origin_body = SpatialBody::new("area-origin", origin_pose, Size::Medium);
                    let blockers = spatial_blockers(state, &profile);
                    return Ok(crate::space::area_intersection(
                        &area,
                        &origin_body,
                        &target,
                        &blockers,
                    )
                    .intersects);
                }
            }
            let height_ft = match shape {
                AreaShape::Cylinder => width_ft.unwrap_or(*size_ft),
                _ => *size_ft,
            };
            if z_ft < origin_z_ft || z_ft >= origin_z_ft + height_ft.max(5) {
                return Ok(false);
            }
            if grid_scene {
                let Position::Cell { x, y } = pos else {
                    return Ok(false);
                };
                let profile = state.effective_spatial_profile();
                let origin_pose = spatial_pose_for_position(state, &origin_pos, origin_creature)
                    .map(|mut pose| {
                        if origin_facing.is_some() {
                            pose.facing = origin_facing;
                        }
                        pose
                    })
                    .unwrap_or(match origin_pos {
                        Position::Cell { x: ox, y: oy } => SpatialPose {
                            cell: CellPos {
                                x: ox,
                                y: oy,
                                z: origin_z_ft,
                            },
                            footprint: Footprint::ONE,
                            facing: origin_facing,
                        },
                        Position::Zone { .. } => return Ok(false),
                    });
                let spec = AreaSpecV1 {
                    shape: *shape,
                    size_ft: *size_ft,
                    width_ft: *width_ft,
                };
                let area = crate::space::area_cells(&spec, &origin_pose, &profile)
                    .map_err(|error| anyhow!("area shape {shape:?}: {error}"))?;
                return Ok(area.cells.iter().any(|cell| cell.x == *x && cell.y == *y));
            }
            let Some(space) = state.space() else {
                return Ok(false);
            };
            let positions = space.area_positions(&origin_pos, *size_ft);
            Ok(positions.contains(pos))
        }
        ZoneGeometry::Wall {
            length_ft,
            height_ft,
            ..
        } => {
            if z_ft < origin_z_ft || z_ft >= origin_z_ft + *height_ft {
                return Ok(false);
            }
            let Position::Cell { x, y } = pos else {
                let Some(space) = state.space() else {
                    return Ok(false);
                };
                return Ok(space.area_positions(&origin_pos, *length_ft).contains(pos));
            };
            let cells = wall_cells(
                state,
                zone,
                origin_override.map(|(position, z_ft, _)| (position, z_ft)),
            )?;
            Ok(cells.contains(&(*x, *y)))
        }
    }
}

/// Returns all grid cells `(x, y)` currently blocked for `actor` by active
/// `BlocksMovement` zones at the actor's altitude.
pub(crate) fn teleport_blocked_cells(state: &EncounterState, actor: usize) -> BTreeSet<(i32, i32)> {
    let Some(SpaceView::Grid(grid)) = state.space() else {
        return BTreeSet::new();
    };
    blocking_zone_cells(state, grid.map(), actor, combatant_z_ft(state, actor))
}

/// Returns true when two active zones overlap spatially (by grid cells on a
/// grid scene, or by origin proximity on a zone/abstract scene).
pub(super) fn zones_overlap(state: &EncounterState, a: &ActiveZone, b: &ActiveZone) -> bool {
    let grid_scene = state
        .space()
        .is_some_and(|space| space.mode() == SceneMode::Grid);
    if grid_scene {
        if let (Ok(cells_a), Ok(cells_b)) = (zone_grid_cells(state, a), zone_grid_cells(state, b)) {
            if !cells_a.is_empty() && !cells_b.is_empty() {
                return cells_a.iter().any(|cell| cells_b.contains(cell));
            }
        }
    }
    let Some((pos_a, _, _, _, _)) = resolve_zone_origin(state, a, None) else {
        return false;
    };
    let Some((pos_b, _, _, _, _)) = resolve_zone_origin(state, b, None) else {
        return false;
    };
    if pos_a == pos_b {
        return true;
    }
    let radius = |zone: &ActiveZone| match &zone.geometry {
        ZoneGeometry::Area { size_ft, .. } => *size_ft,
        ZoneGeometry::Wall { length_ft, .. } => *length_ft,
    };
    let max_dist = radius(a).saturating_add(radius(b));
    if let Some(space) = state.space() {
        return space
            .distance(&pos_a, &pos_b)
            .is_some_and(|dist| dist <= max_dist);
    }
    true
}
