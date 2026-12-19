use super::*;

// ---------------------------------------------------------------------------
// P5 spatial query bridge (TASK-0090)
// ---------------------------------------------------------------------------
//
// These helpers are the single engine-facing entry to the P2/P3/P4 kernel.
// They are only consulted when the save explicitly carries P1 spatial data;
// legacy saves keep the old `Space` trait path (contract §11, AC-5).

/// Whether this save opted into the additive spatial state at all.
pub(crate) fn spatial_query_enabled(state: &EncounterState) -> bool {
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

pub(crate) fn spatial_body_distance(state: &EncounterState, from: usize, to: usize) -> Option<i32> {
    let from = spatial_body_for(state, from)?;
    let to = spatial_body_for(state, to)?;
    let profile = state.effective_spatial_profile();
    Some(crate::space::body_distance(&from, &to, &profile).feet)
}

pub(crate) fn spatial_can_reach(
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

fn spatial_body_at_position(
    state: &EncounterState,
    index: usize,
    at: &Position,
) -> Option<SpatialBody> {
    let mut body = spatial_body_for(state, index)?;
    let Position::Cell { x, y } = at else {
        return Some(body);
    };
    let vertical = state.combatants[index].vertical_state();
    let flying = matches!(vertical.flight, FlightState::Flying | FlightState::Hovering);
    let floor = state
        .scene
        .as_deref()
        .and_then(GridMap::parse)
        .and_then(|grid| grid.cell_at(*x, *y).map(|cell| cell.elevation.unwrap_or(0)))
        .unwrap_or(0);
    body.pose.cell.x = *x;
    body.pose.cell.y = *y;
    if !flying {
        body.pose.cell.z = floor;
    }
    Some(body)
}

pub(crate) fn spatial_distance_from_position(
    state: &EncounterState,
    actor: usize,
    from: &Position,
    target: usize,
) -> Option<i32> {
    let from = spatial_body_at_position(state, actor, from)?;
    let to = spatial_body_for(state, target)?;
    let profile = state.effective_spatial_profile();
    Some(crate::space::body_distance(&from, &to, &profile).feet)
}

pub(crate) fn spatial_can_reach_from_position(
    state: &EncounterState,
    actor: usize,
    from: &Position,
    target: usize,
    reach_ft: i32,
) -> Option<bool> {
    let from = spatial_body_at_position(state, actor, from)?;
    let to = spatial_body_for(state, target)?;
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

/// Grid cell of a combatant. Spatial saves use the body pose; legacy saves
/// derive the cell from `Position::Cell`. A zone-only position has no cell.
pub(super) fn combatant_cell(state: &EncounterState, index: usize) -> Option<CellPos> {
    if spatial_query_enabled(state) {
        if let Some(body) = spatial_body_for(state, index) {
            return Some(body.pose.cell);
        }
    }
    match state.combatants[index].position() {
        Position::Cell { x, y } => Some(CellPos { x, y, z: 0 }),
        Position::Zone { .. } => None,
    }
}

/// Dominant-axis facing from one cell to another. `None` when both cells are
/// the same. East is +x, South is +y (see `space::forward_cell`).
pub(super) fn facing_towards(from: CellPos, to: CellPos) -> Option<Facing> {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    if dx == 0 && dy == 0 {
        return None;
    }
    Some(if dx.abs() >= dy.abs() {
        if dx >= 0 {
            Facing::East
        } else {
            Facing::West
        }
    } else if dy >= 0 {
        Facing::South
    } else {
        Facing::North
    })
}

/// Resolve the direction a self-origin area points at. A named anchor that is
/// not the caster gives the direction; otherwise the caster's stored pose
/// facing is used (usually absent).
pub(super) fn resolve_area_facing(
    state: &EncounterState,
    actor: usize,
    anchor: Option<usize>,
) -> Option<Facing> {
    if let Some(anchor) = anchor.filter(|anchor| *anchor != actor) {
        if let (Some(from), Some(to)) =
            (combatant_cell(state, actor), combatant_cell(state, anchor))
        {
            if let Some(facing) = facing_towards(from, to) {
                return Some(facing);
            }
        }
    }
    state
        .combatants
        .get(actor)
        .and_then(|combatant| combatant.spatial_pose())
        .and_then(|pose| pose.facing)
}

/// Facing from the caster to an explicit position (used for a point-centred
/// cube whose centre has no stored facing).
pub(super) fn facing_towards_position(
    state: &EncounterState,
    actor: usize,
    position: &Position,
) -> Option<Facing> {
    let from = combatant_cell(state, actor)?;
    let to = spatial_pose_for_position(state, position, None)?.cell;
    facing_towards(from, to)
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

pub(crate) fn effective_speed(state: &EncounterState, index: usize) -> i32 {
    let base = state.combatants[index].base_speed();
    effective_speed_from(state, index, base)
}

/// Effective Climb Speed, honoring active conditions with `climb_speed_equals_walk`
/// (e.g. Spider Climb).
pub(super) fn effective_climb_speed(state: &EncounterState, index: usize) -> i32 {
    let innate = state.combatants[index].creature.speed().climb.max(0);
    let equals_walk = state.combatants[index].conditions.iter().any(|active| {
        state
            .content
            .conditions
            .get(&active.condition)
            .is_some_and(|def| def.movement.climb_speed_equals_walk)
    });
    if equals_walk {
        innate.max(effective_speed(state, index))
    } else {
        innate
    }
}

/// Highest flying speed (in feet) and hover flag granted by active conditions.
pub(super) fn condition_fly_speed(state: &EncounterState, index: usize) -> (i32, bool) {
    let mut best_fly = 0i32;
    let mut hover = false;
    for active in &state.combatants[index].conditions {
        if let Some(def) = state.content.conditions.get(&active.condition) {
            if let Some(fly) = def.movement.fly_speed_ft {
                best_fly = best_fly.max(fly as i32);
            }
            if def.movement.hover {
                hover = true;
            }
        }
    }
    (best_fly, hover)
}

/// Effective flight capability combining innate creature speed and active
/// flight-granting conditions (e.g. `fly`).
pub(super) fn effective_flight_capability(
    state: &EncounterState,
    index: usize,
) -> crate::space::FlightCapability {
    let mut speed = state.combatants[index].creature.speed();
    let (cond_fly, cond_hover) = condition_fly_speed(state, index);
    speed.fly = speed.fly.max(cond_fly);
    speed.hover = speed.hover || cond_hover;
    crate::space::FlightCapability::from_speed(&speed)
}

/// Effective Fly Speed after `Speed` condition flags and modifiers. A Speed 0
/// or halved Speed applies to special speeds as well.
pub(super) fn effective_fly_speed(state: &EncounterState, index: usize) -> i32 {
    let (cond_fly, _) = condition_fly_speed(state, index);
    let base = state.combatants[index]
        .creature
        .speed()
        .fly
        .max(cond_fly)
        .max(0);
    effective_speed_from(state, index, base)
}

pub(super) fn has_non_zone_speed_halved(state: &EncounterState, index: usize) -> bool {
    let level = state.combatants[index].exhaustion_level;
    let exhaustion = state.content.rules.exhaustion.as_ref();
    has_flag(state, index, ConditionFlag::SpeedHalved)
        || exhaustion
            .and_then(|rules| rules.speed_halved_from)
            .is_some_and(|from| level >= from)
}

pub(super) fn unhalved_effective_speed(state: &EncounterState, index: usize) -> i32 {
    let base = state.combatants[index].base_speed();
    effective_speed_with_halving(state, index, base, false)
}

pub(super) fn effective_speed_from(state: &EncounterState, index: usize, base: i32) -> i32 {
    let halved =
        has_non_zone_speed_halved(state, index) || zones::in_speed_halved_zone(state, index);
    effective_speed_with_halving(state, index, base, halved)
}

fn effective_speed_with_halving(
    state: &EncounterState,
    index: usize,
    base: i32,
    halved: bool,
) -> i32 {
    let level = state.combatants[index].exhaustion_level;
    let exhaustion = state.content.rules.exhaustion.as_ref();
    if has_flag(state, index, ConditionFlag::SpeedZero)
        || exhaustion
            .and_then(|rules| rules.speed_zero_from)
            .is_some_and(|from| level >= from)
    {
        return 0;
    }
    let mut speed = base.saturating_sub(encumbrance_speed_penalty(state, index));
    if has_modifier_sources(state, index) {
        let modifiers = collect_modifiers(
            state,
            index,
            ModifierApplies::Speed,
            &PredicateContext::for_owner(index),
            None,
        );
        for modifier in modifiers {
            if matches!(
                modifier.modifier.effect,
                ModifierEffect::Bonus | ModifierEffect::Penalty
            ) {
                let context = score_context(&state.combatants[index]);
                if let Some(value) = &modifier.modifier.value {
                    if let Ok((_, expression)) = evaluate_value(&context, value) {
                        if modifier.modifier.effect == ModifierEffect::Penalty {
                            speed -= expression.modifier;
                        } else {
                            speed += expression.modifier;
                        }
                    }
                }
            }
        }
    }
    if has_speed_doubled(state, index) {
        speed = speed.saturating_mul(2);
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
