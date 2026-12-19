use super::*;

// ---------------------------------------------------------------------------
// Movement, activation, death saves, rests
// ---------------------------------------------------------------------------

/// CLI `move` destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveTarget {
    Zone(String),
    Cell(i32, i32),
}

/// CLI `move` / forced movement destination helpers.
///
/// Resolves the route step by step so opportunity attacks and on-enter scene
/// triggers fire at every zone/cell boundary. Movement is never blocked for
/// exceeding the remaining speed; the overrun is logged instead.
pub fn move_to(
    state: &mut EncounterState,
    who: &str,
    target: &MoveTarget,
    no_oa: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let index = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    move_to_at(state, index, target, no_oa, rng, log)
}

/// Resolve a CLI destination. The legacy callers pass `check_occupancy`
/// because their 2D router treats any shared cell as occupied; the spatial
/// path defers to `can_occupy`, which understands altitude bands.
pub(super) fn resolve_move_destination(
    state: &EncounterState,
    index: usize,
    target: &MoveTarget,
    check_occupancy: bool,
    log: &mut dyn LogSink,
) -> Result<Option<Position>> {
    let Some(space) = state.space() else {
        bail!("this state has no scene");
    };
    let start = state.combatants[index].position();
    let destination = match (space.mode(), target) {
        (SceneMode::Zones, MoveTarget::Cell(..)) => {
            bail!("`--to` needs a grid scene; this scene uses zones")
        }
        (SceneMode::Zones, MoveTarget::Zone(zone)) => {
            if !space.has_zone(zone) {
                bail!("unknown zone `{zone}`");
            }
            Position::Zone { zone: zone.clone() }
        }
        (SceneMode::Grid, MoveTarget::Cell(x, y)) => {
            let position = Position::cell(*x, *y);
            if !space.contains(&position) {
                bail!("cell ({x},{y}) is a wall or outside the grid");
            }
            if check_occupancy
                && state
                    .combatants
                    .iter()
                    .enumerate()
                    .any(|(other, combatant)| {
                        other != index && !combatant.is_dead() && combatant.position() == position
                    })
            {
                bail!("cell ({x},{y}) is occupied");
            }
            position
        }
        (SceneMode::Grid, MoveTarget::Zone(zone)) => {
            if !space.has_zone(zone) {
                bail!("unknown zone `{zone}`");
            }
            let occupied: Vec<Position> = state
                .combatants
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index)
                .map(|(_, combatant)| combatant.position())
                .collect();
            let mut candidates = Vec::new();
            for cell in space.zone_positions(zone) {
                if cell == start || occupied.contains(&cell) {
                    continue;
                }
                if let Some(cost) = space.route_cost(&start, &cell, &occupied) {
                    candidates.push((cost, cell));
                }
            }
            candidates.sort_by_key(|(cost, cell)| {
                (
                    *cost,
                    cell.cell_coords().map(|(_, y)| y).unwrap_or(0),
                    cell.cell_coords().map(|(x, _)| x).unwrap_or(0),
                )
            });
            match candidates.into_iter().next() {
                Some((_, cell)) => cell,
                None => {
                    if space.zone_of(&start).as_deref() == Some(zone) {
                        log.log(format_args!(
                            "{} is already in {zone}",
                            state.combatants[index].name
                        ));
                        return Ok(None);
                    }
                    bail!("no free cell tagged `{zone}`");
                }
            }
        }
    };
    if destination == start {
        log.log(format_args!(
            "{} is already in {}",
            state.combatants[index].name, state.combatants[index].zone
        ));
        return Ok(None);
    }
    Ok(Some(destination))
}

/// [`move_to`] for callers that already hold the mover's index.
pub fn move_to_at(
    state: &mut EncounterState,
    index: usize,
    target: &MoveTarget,
    no_oa: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let combatant = &state.combatants[index];
    if combatant.dormant {
        bail!("`{}` is dormant and cannot move", combatant.name);
    }
    if combatant.is_dead() || combatant.hp <= 0 {
        bail!("`{}` cannot move", combatant.name);
    }
    if combatant.vertical_state().flight == FlightState::Falling {
        bail!(
            "`{}` is falling and cannot move; resolve `fall` first",
            combatant.name
        );
    }
    // F1: reject before any path-specific work so the move has zero side effects.
    if movement_forbidden(state, index) || effective_speed(state, index) <= 0 {
        bail!(
            "`{}` cannot move: its Speed is 0 or it is incapacitated",
            combatant.name
        );
    }
    // A rider on a controlled mount moves via the mount's speed and footprint
    // whether grounded or airborne.
    if let Some(link) = &combatant.mount {
        if !link.controlled {
            bail!("move the independent mount or dismount first");
        }
        let mount = state
            .find_index(&link.mount_name)
            .map_err(|err| anyhow!(err.to_string()))?;
        if state.combatants[mount].mount.is_some() {
            bail!("invalid nested mounts");
        }
        return move_to_at(state, mount, target, no_oa, rng, log);
    }
    if spatial_query_enabled(state)
        && state
            .space()
            .is_some_and(|space| space.mode() == SceneMode::Grid)
    {
        return spatial_move_to_at(state, index, target, no_oa, rng, log);
    }
    let Some(destination) = resolve_move_destination(state, index, target, true, log)? else {
        return Ok(());
    };
    let start = state.combatants[index].position();
    let Some(space) = state.space() else {
        bail!("this state has no scene");
    };
    let mut blocked: Vec<Position> = state
        .combatants
        .iter()
        .enumerate()
        .filter(|(other, combatant)| {
            *other != index
                && !combatant.dormant
                && !combatant.is_dead()
                && combatant.hp > 0
                && combatant.side != state.combatants[index].side
        })
        .map(|(_, combatant)| combatant.position())
        .collect();
    if let crate::space::SpaceView::Grid(grid_space) = &space {
        for (x, y) in zones::blocking_zone_cells(state, grid_space.map(), index, 0) {
            let pos = Position::Cell { x, y };
            if pos != start {
                blocked.push(pos);
            }
        }
    }
    let route = space
        .move_route(&start, &destination, &blocked)
        .ok_or_else(|| anyhow!("no path to the destination"))?;
    drop(space);
    let mut previous = start.clone();
    for step in &route {
        ensure_frightened_move(state, index, &previous, &step.position)?;
        previous = step.position.clone();
    }
    let name = state.combatants[index].name.clone();
    let mut current = start;
    let mut zone_move_accum = BTreeMap::new();
    for step in route {
        if state.combatants[index].is_dead() || state.combatants[index].hp <= 0 {
            break;
        }
        let from_position = current.clone();
        if step.locked {
            log.log(format_args!(
                "{name} finds a locked door and stops at {}",
                state.combatants[index].zone
            ));
            break;
        }
        if step.elevation_change > 0 {
            if let Some(climb) = &step.climb {
                let hands_free_climb = state.combatants[index].conditions.iter().any(|active| {
                    state
                        .content
                        .conditions
                        .get(&active.condition)
                        .is_some_and(|def| def.movement.climb_speed_equals_walk)
                });
                if !hands_free_climb && !roll_climb(state, index, climb, rng, log)? {
                    log.log(format_args!(
                        "{name} fails the climb and stops at {}",
                        state.combatants[index].zone
                    ));
                    break;
                }
            }
        }
        if !no_oa {
            opportunity_attacks(state, index, &current, rng, log)?;
            if state.combatants[index].is_dead() || state.combatants[index].hp <= 0 {
                break;
            }
        }
        // 2024 PHB: climbing (up or down) costs 1 extra foot per foot unless the
        // creature has a Climb Speed.
        let climb_extra = if step.elevation_change != 0 && effective_climb_speed(state, index) <= 0
        {
            step.elevation_change.abs()
        } else {
            0
        };
        if climb_extra > 0 {
            log.log(format_args!(
                "{name} climbs {} ft {}: +{climb_extra} ft movement (no Climb Speed)",
                step.elevation_change.abs(),
                if step.elevation_change > 0 {
                    "up"
                } else {
                    "down"
                }
            ));
        }
        let ignore_dt = ignores_difficult_terrain(state, index);
        let step_cost = if ignore_dt {
            step.edge_distance
        } else {
            step.cost
        };
        state.combatants[index].speed_left -= step_cost + climb_extra;
        let flying = matches!(
            state.combatants[index].vertical_state().flight,
            FlightState::Flying | FlightState::Hovering
        );
        let step_displacement_ft = if matches!(step.position, Position::Cell { .. }) {
            5
        } else {
            step_cost
        };
        if !flying && !ignore_dt && zones::position_is_zone_difficult(state, &step.position) {
            let already_difficult = matches!(
                step.position,
                Position::Cell { x, y }
                    if state
                        .scene
                        .as_deref()
                        .and_then(GridMap::parse)
                        .and_then(|grid| grid.cell_at(x, y).map(|cell| cell.difficult))
                        .unwrap_or(false)
            );
            if !already_difficult {
                state.combatants[index].speed_left -= step_displacement_ft;
                log.log(format_args!(
                    "{name} moves through difficult terrain (+{step_displacement_ft} ft)"
                ));
            }
        }
        if !flying && has_flag(state, index, ConditionFlag::StandUpHalfSpeed) {
            state.combatants[index].speed_left -= step_displacement_ft;
            log.log(format_args!("{name} crawls (+{step_displacement_ft} ft)"));
        }
        let (from_label, to_label) = {
            let space = state.space();
            let from_label = state.combatants[index].zone.clone();
            let to_label = space
                .as_ref()
                .and_then(|space| space.zone_of(&step.position))
                .unwrap_or_else(|| match &step.position {
                    Position::Zone { zone } => zone.clone(),
                    Position::Cell { .. } => OPEN_ZONE.to_string(),
                });
            (from_label, to_label)
        };
        match &step.position {
            Position::Cell { x, y } => state.combatants[index].set_cell(*x, *y, to_label.clone()),
            Position::Zone { zone } => state.combatants[index].set_zone(zone.clone()),
        }
        forms_env::sync_mounted_position(state, index);
        log.log(format_args!(
            "{name} moves {from_label} -> {to_label} ({step_cost} ft)",
        ));
        fire_enter_triggers(state, index, &step.position, rng, log)?;
        zones::fire_move(
            state,
            index,
            &from_position,
            0,
            &step.position,
            0,
            step_displacement_ft,
            Some(&mut zone_move_accum),
            rng,
            log,
        )?;
        run_enter_reach_triggers(state, index, &from_position, rng, log);
        if state.combatants[index].position() != step.position {
            log.log(format_args!(
                "{name}'s movement stops after a readied response moved them"
            ));
            break;
        }
        // R4: a zone hook may have removed the mover's ability to move.
        if movement_forbidden(state, index) {
            log.log(format_args!("{name} can no longer move and stops"));
            break;
        }
        current = step.position;
    }
    if state.combatants[index].speed_left < 0 {
        log.log(format_args!(
            "{name} has used {} ft more than the remaining movement",
            -state.combatants[index].speed_left
        ));
    }
    Ok(())
}

/// Movement map for one horizontal plane. Ground movement uses each cell's
/// floor; flight uses the mover's absolute altitude so walls and tall
/// obstacles below the feet no longer block.
pub(super) fn spatial_movement_map(
    state: &EncounterState,
    grid: &GridMap,
    mover: usize,
    plane_z: i32,
    flying: bool,
) -> Result<MovementMap> {
    let wall_height = state
        .scene
        .as_deref()
        .and_then(|scene| scene.cell_height_ft)
        .unwrap_or(10)
        .max(1);
    let difficult_zones = zones::difficult_zone_cells(state, grid);
    let blocked_zones = zones::blocking_zone_cells(state, grid, mover, plane_z);
    let ignore_dt = ignores_difficult_terrain(state, mover);
    let mut cells = Vec::with_capacity((grid.width * grid.height) as usize);
    for y in 0..grid.height {
        for x in 0..grid.width {
            let Some(cell) = grid.cell_at(x, y) else {
                bail!("grid cell ({x},{y}) is missing");
            };
            let floor = cell.elevation.unwrap_or(0);
            let mut movement = MovementCell::open();
            movement.elevation_ft = if flying { plane_z } else { floor };
            movement.difficult =
                (cell.difficult || difficult_zones.contains(&(x, y))) && !flying && !ignore_dt;
            if flying && floor > plane_z {
                // A flyer cannot pass through a floor above its feet.
                movement.blocked = true;
            }
            if blocked_zones.contains(&(x, y)) {
                movement.blocked = true;
            }
            if cell.wall {
                // A wall is solid up to its own height; a flyer above that
                // height passes over it.
                let top = floor.saturating_add(cell.height_ft.unwrap_or(wall_height));
                if plane_z < top {
                    movement.blocked = true;
                }
            } else if let Some(height) = cell.height_ft {
                // The obstacle occupies `floor..floor+height`; feet at or
                // above its top pass over it.
                if plane_z < floor.saturating_add(height) {
                    movement.blocked = true;
                }
            }
            cells.push(movement);
        }
    }
    let scene_terrain = state
        .scene
        .as_deref()
        .map_or(&[][..], |scene| scene.terrain_volumes.as_slice());
    let terrain = state
        .spatial
        .as_ref()
        .filter(|spatial| !spatial.terrain_volumes.is_empty())
        .map_or(scene_terrain, |spatial| spatial.terrain_volumes.as_slice());
    for volume in terrain {
        let top = volume.cell.z.saturating_add(volume.height_ft);
        if plane_z < volume.cell.z || plane_z >= top {
            continue;
        }
        for dy in 0..volume.footprint.depth {
            for dx in 0..volume.footprint.width {
                let x = volume.cell.x.saturating_add(dx as i32);
                let y = volume.cell.y.saturating_add(dy as i32);
                if x < 0 || y < 0 || x >= grid.width || y >= grid.height {
                    continue;
                }
                cells[(y * grid.width + x) as usize].blocked = true;
                cells[(y * grid.width + x) as usize].elevation_ft = if flying {
                    plane_z
                } else {
                    grid.cell_at(x, y)
                        .and_then(|cell| cell.elevation)
                        .unwrap_or(0)
                };
            }
        }
    }
    MovementMap::new(grid.width, grid.height, cells).map_err(|error| anyhow!(error.to_string()))
}

/// Reusable spatial route checker for AI movement planning so candidate
/// destinations match [`spatial_move_to_at`] (including 2014 alternating 5/10
/// diagonals and flight altitude) without rebuilding the movement map per cell.
pub(crate) struct SpatialRouteQuery {
    grid: GridMap,
    profile: SpatialProfile,
    mover: SpatialBody,
    occupants: Vec<TraversalCreature>,
    map: MovementMap,
    flying: bool,
    crawling: bool,
    start_z: i32,
}

impl SpatialRouteQuery {
    pub(crate) fn cost_within(&self, destination: &Position, budget: i32) -> Option<i32> {
        let Position::Cell {
            x: dest_x,
            y: dest_y,
        } = destination
        else {
            return None;
        };
        let dest_floor = self.grid.cell_at(*dest_x, *dest_y)?.elevation.unwrap_or(0);
        if !self.flying && self.grid.is_wall(*dest_x, *dest_y) {
            return None;
        }
        let goal_z = if self.flying {
            self.start_z
        } else {
            dest_floor
        };
        let goal_pose = SpatialPose {
            cell: CellPos {
                x: *dest_x,
                y: *dest_y,
                z: goal_z,
            },
            footprint: self.mover.pose.footprint,
            facing: self.mover.pose.facing,
        };
        let planner = MovementPlanner::new(&self.map, &self.profile, &self.mover)
            .with_occupants(&self.occupants);
        let plan = planner.path(&goal_pose, budget.max(0)).ok()?;
        match plan.outcome {
            PlanOutcome::Reached(path) => {
                let crawl_extra = if self.crawling {
                    (path.steps.len() as i32).saturating_mul(5)
                } else {
                    0
                };
                let total = path.total_cost_ft.saturating_add(crawl_extra);
                (total <= budget.max(0)).then_some(total)
            }
            PlanOutcome::OverBudget(_) | PlanOutcome::Unreachable { .. } => None,
        }
    }
}

pub(crate) fn spatial_route_query(
    state: &EncounterState,
    index: usize,
) -> Option<SpatialRouteQuery> {
    if !spatial_query_enabled(state)
        || !state
            .space()
            .is_some_and(|space| space.mode() == SceneMode::Grid)
    {
        return None;
    }
    let scene = state.scene.as_deref()?;
    let grid = GridMap::parse(scene)?;
    let profile = state.effective_spatial_profile();
    let start_pose = state.combatants.get(index)?.spatial_pose()?;
    let start_floor = grid
        .cell_at(start_pose.cell.x, start_pose.cell.y)?
        .elevation
        .unwrap_or(0);
    let vertical = state.combatants[index].vertical_state();
    let flying = matches!(vertical.flight, FlightState::Flying | FlightState::Hovering);
    let start_z = if flying {
        start_pose
            .cell
            .z
            .max(start_floor.saturating_add(vertical.altitude_ft))
    } else {
        start_floor
    };
    let mut mover = spatial_body_for(state, index)?;
    mover.pose = SpatialPose {
        cell: CellPos {
            x: start_pose.cell.x,
            y: start_pose.cell.y,
            z: start_z,
        },
        footprint: start_pose.footprint,
        facing: start_pose.facing,
    };
    let occupants = movement_occupants(state, index);
    let crawling = !flying && has_flag(state, index, ConditionFlag::StandUpHalfSpeed);
    let map = spatial_movement_map(state, &grid, index, start_z, flying).ok()?;
    Some(SpatialRouteQuery {
        grid,
        profile,
        mover,
        occupants,
        map,
        flying,
        crawling,
        start_z,
    })
}

pub(crate) fn spatial_route_cost(
    state: &EncounterState,
    index: usize,
    destination: &Position,
    budget: i32,
) -> Option<i32> {
    spatial_route_query(state, index)?.cost_within(destination, budget)
}

/// P3-backed grid movement. The path is validated before any state change and
/// every step is re-checked before it is applied, so a blocked/reaction stop
/// can never teleport the mover to the goal.
pub(super) fn spatial_move_to_at(
    state: &mut EncounterState,
    index: usize,
    target: &MoveTarget,
    no_oa: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let Some(destination) = resolve_move_destination(state, index, target, false, log)? else {
        return Ok(());
    };
    let Position::Cell {
        x: dest_x,
        y: dest_y,
    } = destination
    else {
        bail!("spatial movement needs a grid destination");
    };
    let scene = state
        .scene
        .as_deref()
        .ok_or_else(|| anyhow!("this state has no scene"))?
        .clone();
    let grid = GridMap::parse(&scene).ok_or_else(|| anyhow!("scene has no usable grid"))?;
    let profile = state.effective_spatial_profile();
    let start_pose = state.combatants[index]
        .spatial_pose()
        .ok_or_else(|| anyhow!("`{}` has no spatial pose", state.combatants[index].name))?;
    let start_floor = grid
        .cell_at(start_pose.cell.x, start_pose.cell.y)
        .map(|cell| cell.elevation.unwrap_or(0))
        .ok_or_else(|| anyhow!("the mover is outside the grid"))?;
    let vertical = state.combatants[index].vertical_state();
    let flying = matches!(vertical.flight, FlightState::Flying | FlightState::Hovering);
    let start_z = if flying {
        start_pose
            .cell
            .z
            .max(start_floor.saturating_add(vertical.altitude_ft))
    } else {
        start_floor
    };
    let dest_floor = grid
        .cell_at(dest_x, dest_y)
        .map(|cell| cell.elevation.unwrap_or(0))
        .ok_or_else(|| anyhow!("cell ({dest_x},{dest_y}) is outside the grid"))?;
    if !flying && grid.is_wall(dest_x, dest_y) {
        bail!("cell ({dest_x},{dest_y}) is a wall or outside the grid");
    }
    let goal_z = if flying { start_z } else { dest_floor };
    let goal_pose = SpatialPose {
        cell: CellPos {
            x: dest_x,
            y: dest_y,
            z: goal_z,
        },
        footprint: start_pose.footprint,
        facing: start_pose.facing,
    };
    let mut mover = spatial_body_for(state, index)
        .ok_or_else(|| anyhow!("`{}` has no spatial body", state.combatants[index].name))?;
    mover.pose = SpatialPose {
        cell: CellPos {
            x: start_pose.cell.x,
            y: start_pose.cell.y,
            z: start_z,
        },
        footprint: start_pose.footprint,
        facing: start_pose.facing,
    };
    let occupants = movement_occupants(state, index);
    let map = spatial_movement_map(state, &grid, index, start_z, flying)?;
    let planner = MovementPlanner::new(&map, &profile, &mover).with_occupants(&occupants);
    let budget = state.combatants[index].speed_left.max(0);
    let plan = planner
        .path(&goal_pose, budget)
        .map_err(|error| anyhow!(error.to_string()))?;
    let crawling = !flying && has_flag(state, index, ConditionFlag::StandUpHalfSpeed);
    let path = match plan.outcome {
        PlanOutcome::Reached(path) => {
            if crawling {
                let total_with_crawl = path
                    .total_cost_ft
                    .saturating_add((path.steps.len() as i32).saturating_mul(5));
                if total_with_crawl > budget {
                    bail!(
                        "cannot move to ({dest_x},{dest_y}): crawling needs {total_with_crawl} ft but only {budget} ft of movement remains"
                    );
                }
            }
            path
        }
        PlanOutcome::OverBudget(path) => {
            bail!(
                "cannot move to ({dest_x},{dest_y}): the route needs {} ft but only {budget} ft of movement remains",
                path.total_cost_ft
            );
        }
        PlanOutcome::Unreachable { reason, blockers } => {
            if blockers.is_empty() {
                bail!("cannot move to ({dest_x},{dest_y}): {}", reason.as_str());
            }
            bail!(
                "cannot move to ({dest_x},{dest_y}): {} ({})",
                reason.as_str(),
                blockers.join(", ")
            );
        }
    };
    let mut previous_position = Position::cell(start_pose.cell.x, start_pose.cell.y);
    for step in &path.steps {
        let next = Position::cell(step.to.cell.x, step.to.cell.y);
        ensure_frightened_move(state, index, &previous_position, &next)?;
        previous_position = next;
    }
    let name = state.combatants[index].name.clone();
    let mut current_pose = mover.pose;
    let mut current_position = Position::cell(start_pose.cell.x, start_pose.cell.y);
    let mut previous_zone = state
        .space()
        .and_then(|space| space.zone_of(&current_position))
        .unwrap_or_else(|| OPEN_ZONE.to_string());
    let mut zone_move_accum = BTreeMap::new();
    let mut zone_slowed = false;
    for (applied_steps, step) in path.steps.into_iter().enumerate() {
        if state.combatants[index].is_dead() || state.combatants[index].hp <= 0 {
            break;
        }
        // R3: a zone hook may have reduced `speed_left` mid-route. Stop at the
        // current cell instead of walking the pre-planned path into negatives.
        let step_crawl_extra = if crawling { 5 } else { 0 };
        if zone_slowed && state.combatants[index].speed_left < step.cost_ft + step_crawl_extra {
            log.log(format_args!(
                "{name} stops at ({},{}) after a zone reduced the remaining movement",
                current_pose.cell.x, current_pose.cell.y
            ));
            break;
        }
        if !no_oa {
            opportunity_attacks(state, index, &current_position, rng, log)?;
            if state.combatants[index].is_dead() || state.combatants[index].hp <= 0 {
                break;
            }
        }
        let check = planner.step(&current_pose, &step.to);
        if let Some(reason) = check.blocked {
            if check.blockers.is_empty() {
                log.log(format_args!(
                    "{name} stops at ({},{}) after step {applied_steps}: {}",
                    current_pose.cell.x,
                    current_pose.cell.y,
                    reason.as_str()
                ));
            } else {
                log.log(format_args!(
                    "{name} stops at ({},{}) after step {applied_steps}: {} ({})",
                    current_pose.cell.x,
                    current_pose.cell.y,
                    reason.as_str(),
                    check.blockers.join(", ")
                ));
            }
            break;
        }
        let x = step.to.cell.x;
        let y = step.to.cell.y;
        let zone = grid.zone_at(x, y).unwrap_or_else(|| OPEN_ZONE.to_string());
        state.combatants[index].set_cell(x, y, zone.clone());
        state.combatants[index].pose = Some(step.to);
        let floor = grid
            .cell_at(x, y)
            .map(|cell| cell.elevation.unwrap_or(0))
            .unwrap_or(0);
        let mut vertical = state.combatants[index].vertical_state();
        vertical.altitude_ft = (step.to.cell.z - floor).max(0);
        if vertical.flight == FlightState::Grounded && vertical.altitude_ft != 0 {
            vertical.flight = FlightState::Flying;
        }
        vertical
            .validate()
            .map_err(|error| anyhow!(error.to_string()))?;
        state.combatants[index].vertical = Some(vertical);
        forms_env::sync_mounted_position(state, index);
        state.combatants[index].speed_left -= step.cost_ft + step_crawl_extra;
        if crawling {
            log.log(format_args!(
                "{name} crawls {previous_zone} -> {zone} ({} ft; +5 ft crawling)",
                step.cost_ft + step_crawl_extra
            ));
        } else {
            log.log(format_args!(
                "{name} moves {previous_zone} -> {zone} ({} ft)",
                step.cost_ft
            ));
        }
        if zone != previous_zone {
            fire_enter_triggers(state, index, &Position::cell(x, y), rng, log)?;
            previous_zone = zone;
        }
        let speed_before_hooks = state.combatants[index].speed_left;
        zones::fire_move(
            state,
            index,
            &current_position,
            current_pose.cell.z,
            &Position::cell(x, y),
            step.to.cell.z,
            5,
            Some(&mut zone_move_accum),
            rng,
            log,
        )?;
        if state.combatants[index].speed_left < speed_before_hooks {
            zone_slowed = true;
        }
        run_enter_reach_triggers(state, index, &current_position, rng, log);
        enforce_max_source_distance(state, log);
        let expected = Position::cell(x, y);
        if state.combatants[index].position() != expected {
            log.log(format_args!(
                "{name}'s movement stops after a readied response moved them"
            ));
            break;
        }
        // R4: a zone hook may have removed the mover's ability to move.
        if movement_forbidden(state, index) {
            log.log(format_args!("{name} can no longer move and stops"));
            break;
        }
        current_pose = step.to;
        current_position = expected;
    }
    if state.combatants[index].speed_left < 0 {
        log.log(format_args!(
            "{name} has used {} ft more than the remaining movement",
            -state.combatants[index].speed_left
        ));
    }
    Ok(())
}

/// P3-backed forced movement. Forced movement spends no Speed and provokes no
/// opportunity attacks; area-entry triggers still fire on zone boundaries.
/// A drop larger than one step stops the push (`MoveBlock::Drop`); wiring that
/// into a fall is a separate follow-up because the caller must choose the
/// landing cell.
pub(super) fn spatial_forced_move(
    state: &mut EncounterState,
    target: usize,
    source: usize,
    effect: &ForcedMoveEffect,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<bool> {
    if !spatial_query_enabled(state)
        || !state
            .space()
            .is_some_and(|space| space.mode() == SceneMode::Grid)
    {
        return Ok(false);
    }
    let Some(scene) = state.scene.as_deref().cloned() else {
        return Ok(false);
    };
    let Some(grid) = GridMap::parse(&scene) else {
        return Ok(false);
    };
    let Some(mover_body) = spatial_body_for(state, target) else {
        return Ok(false);
    };
    let (tx, ty) = (mover_body.pose.cell.x, mover_body.pose.cell.y);
    let Some((sx, sy)) = state.combatants[source].position_ref().cell_coords() else {
        return Ok(false);
    };
    let (dx, dy) = match effect.direction {
        Direction::Away => ((tx - sx).signum(), (ty - sy).signum()),
        Direction::Toward => ((sx - tx).signum(), (sy - ty).signum()),
    };
    if dx == 0 && dy == 0 {
        return Ok(true);
    }
    let profile = state.effective_spatial_profile();
    let vertical = state.combatants[target].vertical_state();
    let flying = matches!(vertical.flight, FlightState::Flying | FlightState::Hovering);
    let map = spatial_movement_map(state, &grid, target, mover_body.pose.cell.z, flying)?;
    let occupants = movement_occupants(state, target);
    let planner = MovementPlanner::new(&map, &profile, &mover_body).with_occupants(&occupants);
    let plan = planner
        .forced_move((dx, dy), effect.distance.max(0))
        .map_err(|error| anyhow!(error.to_string()))?;
    let name = state.combatants[target].name.clone();
    let mut previous_zone = state
        .space()
        .and_then(|space| {
            space.zone_of(&Position::cell(
                mover_body.pose.cell.x,
                mover_body.pose.cell.y,
            ))
        })
        .unwrap_or_else(|| OPEN_ZONE.to_string());
    let mut zone_move_accum = BTreeMap::new();
    let mut prev_z_ft = mover_body.pose.cell.z;
    let mut unseated = false;
    for step in plan.steps {
        // S-a: a lethal area hook or a readied response ends the push.
        if state.combatants[target].is_dead() || state.combatants[target].hp <= 0 {
            break;
        }
        let before = state.combatants[target].position();
        let x = step.to.cell.x;
        let y = step.to.cell.y;
        let zone = grid.zone_at(x, y).unwrap_or_else(|| OPEN_ZONE.to_string());
        state.combatants[target].set_cell(x, y, zone.clone());
        state.combatants[target].pose = Some(step.to);
        let floor = grid
            .cell_at(x, y)
            .map(|cell| cell.elevation.unwrap_or(0))
            .unwrap_or(0);
        let mut vertical = state.combatants[target].vertical_state();
        vertical.altitude_ft = (step.to.cell.z - floor).max(0);
        if vertical.flight == FlightState::Grounded && vertical.altitude_ft != 0 {
            vertical.flight = FlightState::Flying;
        }
        vertical
            .validate()
            .map_err(|error| anyhow!(error.to_string()))?;
        state.combatants[target].vertical = Some(vertical);
        // Detach on the first actual step, then resolve a single fall at
        // the end. Later steps still carry the original airborne elevation.
        unseated |= state.combatants[target].mount.take().is_some();
        state.sync_riders(target);
        log.log(format_args!("{name} is moved to {zone}"));
        if zone != previous_zone {
            fire_enter_triggers(state, target, &Position::cell(x, y), rng, log)?;
            previous_zone = zone;
        }
        zones::fire_move(
            state,
            target,
            &before,
            prev_z_ft,
            &Position::cell(x, y),
            step.to.cell.z,
            5,
            Some(&mut zone_move_accum),
            rng,
            log,
        )?;
        prev_z_ft = step.to.cell.z;
        run_enter_reach_triggers(state, target, &before, rng, log);
        if state.combatants[target].is_dead()
            || state.combatants[target].hp <= 0
            || state.combatants[target].position() != Position::cell(x, y)
            || state.combatants[target].pose.map(|p| p.cell.z) != Some(step.to.cell.z)
            || (flying
                && !matches!(
                    state.combatants[target].vertical_state().flight,
                    FlightState::Flying | FlightState::Hovering
                ))
        {
            break;
        }
    }
    if unseated {
        maybe_fall_after_condition(state, target, rng, log)?;
    }
    if let Some(reason) = plan.stopped_by {
        log.log(format_args!(
            "{name}'s forced movement stops: {}",
            reason.as_str()
        ));
    }
    Ok(true)
}

pub(super) fn roll_climb(
    state: &mut EncounterState,
    index: usize,
    climb: &crate::content::schema::ClimbSpec,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<bool> {
    let skill = climb.skill.clone();
    let base = state.combatants[index].skill_bonus(&skill);
    let (mode, bonuses, advantages, disadvantages) =
        check_modifiers(state, index, ability_from_text(&skill), &skill, rng);
    let result = roll_d20(
        state,
        index,
        base,
        mode,
        bonuses,
        advantages,
        disadvantages,
        rng,
    );
    let name = state.combatants[index].name.clone();
    let success = result.total >= climb.dc;
    log.log(format_args!(
        "{name} {skill} check: {} vs DC {} {}",
        result.text(),
        climb.dc,
        if success { "PASS" } else { "FAIL" }
    ));
    Ok(success)
}

/// R4: whether a condition flag forbids further voluntary movement.
pub(super) fn movement_forbidden(state: &EncounterState, index: usize) -> bool {
    has_flag(state, index, ConditionFlag::SpeedZero)
        || has_flag(state, index, ConditionFlag::Incapacitated)
}

pub(super) fn is_disengaged(state: &EncounterState, index: usize) -> bool {
    state
        .content
        .rules
        .basic_actions
        .as_ref()
        .and_then(|actions| actions.get("disengage"))
        .is_some_and(|condition| state.combatants[index].has_condition(&state.content, condition))
}

pub(super) fn first_melee_attack(state: &EncounterState, index: usize) -> Option<Attack> {
    state.combatants[index]
        .creature
        .attacks
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|attack| matches!(attack.kind, AttackKind::Melee | AttackKind::MeleeOrRanged))
        .cloned()
}

pub(super) fn opportunity_attacks(
    state: &mut EncounterState,
    mover: usize,
    departure: &Position,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if is_disengaged(state, mover)
        || has_flag(state, mover, ConditionFlag::NoOpportunityAttacksAgainst)
    {
        return Ok(());
    }
    let Some(space) = state.space() else {
        return Ok(());
    };
    let candidates: Vec<usize> = state
        .combatants
        .iter()
        .enumerate()
        .filter(|(index, combatant)| {
            *index != mover
                && combatant.is_active()
                && combatant.side != state.combatants[mover].side
                && combatant.has_reaction(state.round)
                && !is_controlled_mount(state, *index)
                && !has_flag(state, *index, ConditionFlag::NoReactions)
                && !has_flag(state, *index, ConditionFlag::NoOpportunityAttacks)
                && !is_incapacitated(state, *index)
                && can_see(state, *index, mover).visibility <= Visibility::LightlyObscured
                && {
                    if spatial_query_enabled(state) {
                        let observer = spatial_body_for(state, *index);
                        let mover_body = spatial_body_for(state, mover);
                        match (observer, mover_body) {
                            (Some(observer), Some(mover_body)) => {
                                let reach = first_melee_attack(state, *index)
                                    .and_then(|attack| attack.reach)
                                    .unwrap_or(5);
                                let profile = state.effective_spatial_profile();
                                let reachable = crate::space::can_reach_bodies(
                                    &observer,
                                    &mover_body,
                                    reach,
                                    &profile,
                                )
                                .reachable;
                                let blockers = spatial_blockers(state, &profile);
                                let sight = crate::space::line_of_sight(
                                    &observer,
                                    &mover_body,
                                    &blockers,
                                    &profile,
                                );
                                reachable && sight.clear
                            }
                            _ => {
                                let position = combatant.position_ref();
                                space.opportunity_threat(position.as_ref(), departure)
                            }
                        }
                    } else {
                        let position = combatant.position_ref();
                        space.opportunity_threat(position.as_ref(), departure)
                    }
                }
        })
        .map(|(index, _)| index)
        .collect();
    drop(space);
    for hostile in candidates {
        if state.combatants[mover].is_dead() || state.combatants[mover].hp <= 0 {
            break;
        }
        let Some(attack) = first_melee_attack(state, hostile) else {
            continue;
        };
        if !state.combatants[hostile].has_reaction(state.round)
            || !confirm_player_reaction(state, hostile, "Opportunity Attack", || {
                format!("opportunity:{mover}:{departure:?}")
            })
        {
            continue;
        }
        let profile = if attack.id.eq_ignore_ascii_case("unarmed")
            || attack.id.eq_ignore_ascii_case("unarmed-strike")
        {
            // A character sheet's `unarmed` entry may carry a flat damage
            // number; the edition rules own the real unarmed strike profile.
            super::actions::unarmed_profile(state, hostile)?
        } else {
            AttackProfile::from_attack(&attack)
        };
        state.combatants[hostile].reaction_round = Some(state.round);
        log.log(format_args!(
            "{} makes an opportunity attack against {}",
            state.combatants[hostile].name, state.combatants[mover].name
        ));
        resolve_attack(
            state,
            hostile,
            mover,
            &profile,
            None,
            &AttackOptions::default(),
            rng,
            log,
            true,
            true,
        )?;
    }
    Ok(())
}

pub(super) fn confirm_player_reaction(
    state: &mut EncounterState,
    index: usize,
    label: &str,
    context: impl FnOnce() -> String,
) -> bool {
    let combatant = &state.combatants[index];
    if !combatant.is_pc() {
        return true;
    }
    state
        .reaction_replay
        .as_mut()
        .is_none_or(|replay| replay.ask(&combatant.name, label, context()))
}

pub(super) fn fire_enter_triggers(
    state: &mut EncounterState,
    mover: usize,
    position: &Position,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let trigger_count = state
        .scene
        .as_ref()
        .map(|scene| scene.triggers.len())
        .unwrap_or(0);
    if trigger_count == 0
        || !state.scene.as_ref().is_some_and(|scene| {
            scene
                .triggers
                .iter()
                .any(|trigger| trigger.on == TriggerWhen::OnEnterArea)
        })
    {
        return Ok(());
    }
    let Some(entered) = state.space().and_then(|space| space.zone_of(position)) else {
        return Ok(());
    };
    for index in 0..trigger_count {
        if state.scene.as_ref().is_none_or(|scene| {
            scene
                .triggers
                .get(index)
                .is_none_or(|trigger| trigger.on != TriggerWhen::OnEnterArea)
        }) {
            continue;
        }
        // Clone only the matching trigger; the scene itself is large.
        let Some(trigger) = state
            .scene
            .as_ref()
            .and_then(|scene| scene.triggers.get(index))
            .cloned()
        else {
            continue;
        };
        let trigger = &trigger;
        let key = EncounterState::trigger_key(index, trigger);
        if !state.trigger_enabled(&key) {
            continue;
        }
        let fired = state
            .triggers
            .get(&key)
            .map(|runtime| runtime.fired)
            .unwrap_or(false);
        if trigger.once && fired {
            continue;
        }
        let mut zones = Vec::new();
        if let Some(zone) = &trigger.zone {
            zones.push(zone.as_str());
        }
        zones.extend(trigger.zones.iter().map(String::as_str));
        if !zones.iter().any(|zone| zone.eq_ignore_ascii_case(&entered)) {
            continue;
        }
        if let Some(side) = &trigger.side {
            if !state.combatants[mover]
                .side
                .as_str()
                .eq_ignore_ascii_case(side.as_str())
            {
                continue;
            }
        }
        if let Some(predicate) = &trigger.when {
            let context = PredicateContext {
                target: Some(mover),
                ..PredicateContext::for_owner(mover)
            };
            if !eval_predicate(state, predicate, &context) {
                continue;
            }
        }
        if let Some(manual) = &trigger.manual {
            log.log(format_args!("MANUAL: {manual}"));
        }
        let occupants: Vec<usize> = match trigger.affects.unwrap_or_default() {
            crate::content::schema::TriggerAffects::Entering => vec![mover],
            crate::content::schema::TriggerAffects::ZoneOccupants => {
                let space = state.space();
                state
                    .combatants
                    .iter()
                    .enumerate()
                    .filter(|(_, combatant)| !combatant.dormant)
                    .filter(|(_, combatant)| {
                        space.as_ref().is_some_and(|space| {
                            space.zone_of(&combatant.position()).is_some_and(|zone| {
                                zones
                                    .iter()
                                    .any(|candidate| candidate.eq_ignore_ascii_case(&zone))
                            })
                        })
                    })
                    .map(|(index, _)| index)
                    .collect()
            }
        };
        let source = EffectContext {
            actor: mover,
            target: Some(mover),
            source: None,
            attack: None,
            option: None,
            crit: false,
            damage_dealt: 0,
            damage_scale: 1.0,
            has_advantage: false,
            has_disadvantage: false,
            dc_override: None,
        };
        for occupant in occupants {
            let context = EffectContext {
                target: Some(occupant),
                ..source.clone()
            };
            apply_effects(state, &context, &trigger.effects, rng, log)?;
        }
        state.set_trigger_fired(&key);
    }
    Ok(())
}

// Path previews, voluntary movement and forced moves must agree that a
// mount and its rider may share their starting space.
fn movement_occupants(state: &EncounterState, index: usize) -> Vec<TraversalCreature> {
    let mover = &state.combatants[index];
    state
        .combatants
        .iter()
        .enumerate()
        .filter(|(other, combatant)| {
            *other != index
                && !combatant.dormant
                && !combatant.is_dead()
                && combatant.hp > 0
                && !combatant
                    .mount
                    .as_ref()
                    .is_some_and(|link| link.mount_name.eq_ignore_ascii_case(&mover.name))
                && !mover
                    .mount
                    .as_ref()
                    .is_some_and(|link| link.mount_name.eq_ignore_ascii_case(&combatant.name))
        })
        .filter_map(|(other, combatant)| {
            spatial_body_for(state, other).map(|body| {
                TraversalCreature::new(
                    body,
                    combatant.side == mover.side,
                    is_incapacitated(state, other),
                )
            })
        })
        .collect()
}
