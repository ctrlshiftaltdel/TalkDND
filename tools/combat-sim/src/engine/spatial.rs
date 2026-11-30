use super::*;

// ---------------------------------------------------------------------------
// P5 spatial query bridge (TASK-0090)
// ---------------------------------------------------------------------------
//
// These helpers are the single engine-facing entry to the P2/P3/P4 kernel.
// They are only consulted when the save explicitly carries P1 spatial data;
// legacy saves keep the old `Space` trait path (contract §11, AC-5).

/// Whether this save opted into the additive spatial state at all.
pub(super) fn spatial_query_enabled(state: &EncounterState) -> bool {
    spatial_flight_enabled(state)
}

pub(super) fn spatial_body_for(state: &EncounterState, index: usize) -> Option<SpatialBody> {
    let combatant = state.combatants.get(index)?;
    let mut pose = combatant.spatial_pose()?;
    // A pre-P1 combatant has no explicit pose. `spatial_pose` derives z=0;
    // add the scene floor so an elevated cell is not treated as ground level.
    if combatant.pose.is_none() {
        if let Some(cell) = state
            .scene
            .as_deref()
            .and_then(GridMap::parse)
            .and_then(|grid| {
                grid.cell_at(pose.cell.x, pose.cell.y)
                    .map(|cell| cell.elevation.unwrap_or(0))
            })
        {
            pose.cell.z = cell.saturating_add(combatant.vertical_state().altitude_ft);
        }
    }
    let height = HeightProfile::default()
        .resolve(combatant.creature.size(), None)
        .ok()?
        .height_ft;
    Some(
        SpatialBody::new(combatant.name.clone(), pose, combatant.creature.size())
            .with_height(height),
    )
}

pub(super) fn spatial_bodies(state: &EncounterState) -> Vec<(usize, SpatialBody)> {
    state
        .combatants
        .iter()
        .enumerate()
        .filter(|(_, combatant)| !combatant.dormant && !combatant.is_dead())
        .filter_map(|(index, _)| spatial_body_for(state, index).map(|body| (index, body)))
        .collect()
}

/// Blocker volumes for line of sight and cover. Walls use the scene ceiling as
/// their default height; `GridCell.height_ft` is a low-obstacle height above
/// the cell floor. Terrain volumes follow the same override rule as the fall
/// map: a non-empty `SpatialState` list replaces the scene list.
pub(super) fn spatial_blockers(
    state: &EncounterState,
    profile: &SpatialProfile,
) -> Vec<SpatialBlocker> {
    let mut blockers = Vec::new();
    if let Some(scene) = state.scene.as_deref() {
        if let Some(grid) = GridMap::parse(scene) {
            let wall_height = scene.cell_height_ft.unwrap_or(10).max(1);
            for y in 0..grid.height {
                for x in 0..grid.width {
                    let Some(cell) = grid.cell_at(x, y) else {
                        continue;
                    };
                    let floor = cell.elevation.unwrap_or(0);
                    let cell_pos = CellPos { x, y, z: floor };
                    if cell.wall {
                        let height = cell.height_ft.unwrap_or(wall_height);
                        if let Ok(blocker) = SpatialBlocker::wall(
                            format!("wall:{x},{y}"),
                            cell_pos,
                            Footprint::ONE,
                            height,
                        ) {
                            blockers.push(blocker);
                        }
                    } else if cell.height_ft.is_some() || cell.cover != Cover::None {
                        let height = cell.height_ft.unwrap_or(3);
                        let kind = if height >= 5 {
                            BlockerKind::Terrain
                        } else {
                            BlockerKind::LowObstacle
                        };
                        if let Ok(blocker) = SpatialBlocker::new(
                            format!("cell:{x},{y}"),
                            cell_pos,
                            Footprint::ONE,
                            height,
                            kind,
                        ) {
                            let cover = if cell.cover == Cover::None {
                                Cover::Half
                            } else {
                                cell.cover
                            };
                            blockers.push(blocker.with_cover(cover).with_sight(height >= 5));
                        }
                    }
                }
            }
        }
        let terrain = state
            .spatial
            .as_ref()
            .filter(|spatial| !spatial.terrain_volumes.is_empty())
            .map_or(scene.terrain_volumes.as_slice(), |spatial| {
                spatial.terrain_volumes.as_slice()
            });
        for volume in terrain {
            if let Ok(blocker) = SpatialBlocker::terrain(volume, Cover::Half) {
                blockers.push(blocker);
            }
        }
    } else if let Some(spatial) = state.spatial.as_ref() {
        for volume in &spatial.terrain_volumes {
            if let Ok(blocker) = SpatialBlocker::terrain(volume, Cover::Half) {
                blockers.push(blocker);
            }
        }
    }
    for (_, body) in spatial_bodies(state) {
        if let Ok(blocker) = SpatialBlocker::creature(&body, false) {
            blockers.push(blocker.with_cover(profile.creature_cover));
        }
    }
    blockers.sort_by(|left, right| left.id.cmp(&right.id));
    blockers
}

pub(super) fn spatial_cover_result(
    state: &EncounterState,
    attacker: usize,
    target: usize,
) -> Option<CoverResult> {
    let from = spatial_body_for(state, attacker)?;
    let to = spatial_body_for(state, target)?;
    let profile = state.effective_spatial_profile();
    let blockers = spatial_blockers(state, &profile);
    Some(crate::space::cover_between(&from, &to, &blockers, &profile))
}

pub(super) fn spatial_line_of_sight(
    state: &EncounterState,
    attacker: usize,
    target: usize,
) -> Option<LineOfSight> {
    let from = spatial_body_for(state, attacker)?;
    let to = spatial_body_for(state, target)?;
    let profile = state.effective_spatial_profile();
    let blockers = spatial_blockers(state, &profile);
    Some(crate::space::line_of_sight(&from, &to, &blockers, &profile))
}

pub(super) fn ensure_spatial_line_of_sight(
    state: &EncounterState,
    attacker: usize,
    target: usize,
) -> Result<()> {
    let Some(sight) = spatial_line_of_sight(state, attacker, target) else {
        return Ok(());
    };
    if !sight.clear {
        bail!(
            "`{}` has no line of sight to `{}` (blocked by {})",
            state.combatants[attacker].name,
            state.combatants[target].name,
            sight.blocked_by.join(", ")
        );
    }
    Ok(())
}

pub(super) fn spatial_body_distance(state: &EncounterState, from: usize, to: usize) -> Option<i32> {
    let from = spatial_body_for(state, from)?;
    let to = spatial_body_for(state, to)?;
    let profile = state.effective_spatial_profile();
    Some(crate::space::body_distance(&from, &to, &profile).feet)
}

pub(super) fn spatial_can_reach(
    state: &EncounterState,
    from: usize,
    to: usize,
    reach_ft: i32,
) -> Option<bool> {
    let from = spatial_body_for(state, from)?;
    let to = spatial_body_for(state, to)?;
    let profile = state.effective_spatial_profile();
    Some(crate::space::can_reach_bodies(&from, &to, reach_ft, &profile).reachable)
}

/// Pose for an area centre. A named creature keeps its full pose (altitude and
/// facing); an explicit `x,y` centre is always the cell floor. This prevents a
/// flyer standing over a cell from lifting a ground-targeted area to its own
/// altitude.
pub(super) fn spatial_pose_for_position(
    state: &EncounterState,
    position: &Position,
    creature: Option<usize>,
) -> Option<SpatialPose> {
    if let Some(index) = creature {
        return spatial_body_for(state, index).map(|body| body.pose);
    }
    match position {
        Position::Cell { x, y } => {
            let floor = state
                .scene
                .as_deref()
                .and_then(GridMap::parse)
                .and_then(|grid| grid.cell_at(*x, *y).map(|cell| cell.elevation.unwrap_or(0)))
                .unwrap_or(0);
            Some(SpatialPose {
                cell: CellPos {
                    x: *x,
                    y: *y,
                    z: floor,
                },
                footprint: Footprint::ONE,
                facing: None,
            })
        }
        Position::Zone { .. } => None,
    }
}

pub(super) fn spatial_distance_to_position(
    state: &EncounterState,
    from: usize,
    to: &Position,
) -> Option<i32> {
    let from = spatial_body_for(state, from)?;
    let to = SpatialBody::new(
        "target-position",
        spatial_pose_for_position(state, to, None)?,
        Size::Medium,
    );
    let profile = state.effective_spatial_profile();
    Some(crate::space::body_distance(&from, &to, &profile).feet)
}

pub(super) fn effective_speed(state: &EncounterState, index: usize) -> i32 {
    let base = state.combatants[index].base_speed();
    effective_speed_from(state, index, base)
}

/// Effective Fly Speed after `Speed` condition flags and modifiers. A Speed 0
/// or halved Speed applies to special speeds as well.
pub(super) fn effective_fly_speed(state: &EncounterState, index: usize) -> i32 {
    let base = state.combatants[index].creature.speed().fly.max(0);
    effective_speed_from(state, index, base)
}

pub(super) fn effective_speed_from(state: &EncounterState, index: usize, base: i32) -> i32 {
    let level = state.combatants[index].exhaustion_level;
    let exhaustion = state.content.rules.exhaustion.as_ref();
    if has_flag(state, index, ConditionFlag::SpeedZero)
        || exhaustion
            .and_then(|rules| rules.speed_zero_from)
            .is_some_and(|from| level >= from)
    {
        return 0;
    }
    let halved = has_flag(state, index, ConditionFlag::SpeedHalved)
        || exhaustion
            .and_then(|rules| rules.speed_halved_from)
            .is_some_and(|from| level >= from);
    let mut speed = base;
    if has_modifier_sources(state, index) {
        let modifiers = collect_modifiers(
            state,
            index,
            ModifierApplies::Speed,
            &PredicateContext::for_owner(index),
            None,
        );
        for modifier in modifiers {
            if modifier.modifier.effect == ModifierEffect::Bonus {
                let context = score_context(&state.combatants[index]);
                if let Some(value) = &modifier.modifier.value {
                    if let Ok((_, expression)) = evaluate_value(&context, value) {
                        speed += expression.modifier;
                    }
                }
            }
        }
    }
    if halved {
        speed /= 2;
    }
    if let Some(penalty) = exhaustion.and_then(|rules| rules.speed_penalty_per_level) {
        speed -= penalty.max(0).saturating_mul(level as i32);
    }
    speed.max(0)
}

pub(super) fn size_rank(size: Size) -> u8 {
    match size {
        Size::Tiny => 0,
        Size::Small => 1,
        Size::Medium => 2,
        Size::Large => 3,
        Size::Huge => 4,
        Size::Gargantuan => 5,
        Size::Unknown => 2,
    }
}

pub(super) fn check_size_limit(actual: Size, maximum: Option<Size>) -> bool {
    maximum.is_none_or(|maximum| size_rank(actual) <= size_rank(maximum))
}
