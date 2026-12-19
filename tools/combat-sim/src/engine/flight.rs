use super::*;

// ---------------------------------------------------------------------------
// P4 flight and fall interface (TASK-0089)
// ---------------------------------------------------------------------------
//
// This is a seam, not a turn-loop integration. P5 (#174) owns CLI/AI wiring
// and trigger order. A legacy 2D save has no pose, vertical state, spatial
// state or 3D scene data, so `spatial_flight_enabled` stays false and the
// fall entry points return `None` without changing any existing behaviour.

/// Whether this encounter has explicitly opted into the P1 spatial fields.
pub fn spatial_flight_enabled(state: &EncounterState) -> bool {
    state.spatial.is_some()
        || state
            .combatants
            .iter()
            .any(|combatant| combatant.pose.is_some() || combatant.vertical.is_some())
        || state.scene.as_deref().is_some_and(|scene| {
            scene.cell_height_ft.is_some() || !scene.terrain_volumes.is_empty()
        })
}

/// Build the vertical map for a grid encounter. Zone scenes have no metric
/// vertical map; a fall there stays an explicit error rather than an invented
/// approximation.
pub(super) fn build_fall_map(state: &EncounterState) -> Result<FallMap> {
    let scene = state
        .scene
        .as_deref()
        .ok_or_else(|| anyhow!("spatial flight is enabled without a scene"))?;
    let mut map =
        FallMap::from_scene(scene).ok_or_else(|| anyhow!("scene has no usable grid fall map"))?;
    if let Some(spatial) = &state.spatial {
        if spatial.cell_height_ft.is_some() {
            map.set_default_ceiling(spatial.cell_height_ft)
                .map_err(|error| anyhow!(error.to_string()))?;
        }
        if !spatial.terrain_volumes.is_empty() {
            map.clear_terrain();
            for terrain in &spatial.terrain_volumes {
                map.add_terrain(terrain)
                    .map_err(|error| anyhow!(error.to_string()))?;
            }
        }
    }
    Ok(map)
}

pub fn fall_map_for_state(state: &EncounterState) -> Result<Option<FallMap>> {
    if !spatial_flight_enabled(state) {
        return Ok(None);
    }
    build_fall_map(state).map(Some)
}

/// Edition-specific "loses flight support" check for one combatant. A creature
/// that is not Flying/Hovering never falls from a flight trigger.
pub fn flight_check(state: &EncounterState, who: &str) -> Result<FlightCheck> {
    let index = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    let rules = FlightRules::try_for_ruleset(Some(&state.content.ruleset))
        .map_err(|error| anyhow!(error.to_string()))?;
    let combatant = &state.combatants[index];
    let vertical = combatant.vertical_state();
    if !matches!(vertical.flight, FlightState::Flying | FlightState::Hovering) {
        return Ok(FlightCheck {
            edition: rules.edition,
            falls: false,
            reason: None,
            rule_kind: FallRuleKind::Raw,
            explain: vec![Explain::new(
                "flight-not-airborne",
                format!("{:?} is not airborne", vertical.flight),
            )],
        });
    }
    if let Some(link) = &combatant.mount {
        if state.combatants.iter().any(|mount| {
            mount.name.eq_ignore_ascii_case(&link.mount_name)
                && !mount.dormant
                && !mount.is_dead()
                && mount.hp > 0
                && matches!(
                    mount.vertical_state().flight,
                    FlightState::Flying | FlightState::Hovering
                )
        }) {
            return Ok(FlightCheck {
                edition: rules.edition,
                falls: false,
                reason: None,
                rule_kind: FallRuleKind::Raw,
                explain: vec![Explain::new("mounted", "supported by the mount")],
            });
        }
    }
    let capability = effective_flight_capability(state, index);
    let fly_speed_ft = effective_fly_speed(state, index);
    let conditions = FlightConditions {
        knocked_down: has_flag(state, index, ConditionFlag::StandUpHalfSpeed),
        incapacitated: has_flag(state, index, ConditionFlag::Incapacitated),
        speed_zero: has_flag(state, index, ConditionFlag::SpeedZero),
        fly_speed_zero: fly_speed_ft <= 0,
        // No engine flag expresses "otherwise deprived of movement"; a DM
        // ruling or P5 trigger can set it through the lower-level seam.
        deprived_of_movement: false,
    };
    let subject = FlightSubject {
        fly_speed_ft,
        hover: capability.can_hover(),
        held_aloft_by_magic: false,
        conditions,
    };
    Ok(crate::space::flight_fall_trigger(&subject, rules))
}

pub(super) fn fall_start(
    state: &EncounterState,
    index: usize,
    map: &FallMap,
) -> Result<((i32, i32), i32)> {
    let combatant = &state.combatants[index];
    if let Some(pose) = combatant.pose {
        return Ok(((pose.cell.x, pose.cell.y), pose.cell.z));
    }
    let (x, y) = combatant
        .position_ref()
        .cell_coords()
        .ok_or_else(|| anyhow!("combatant `{}` has no grid position", combatant.name))?;
    let floor = map
        .floor_at(x, y)
        .ok_or_else(|| anyhow!("combatant `{}` is not on a fall column", combatant.name))?;
    let altitude = combatant.vertical_state().altitude_ft;
    Ok(((x, y), floor.saturating_add(altitude)))
}

/// Resolve a fall from the combatant's current pose/elevation without applying
/// damage. This is the read-only half of the P4 interface.
pub fn resolve_fall(state: &EncounterState, who: &str) -> Result<Option<FallResolution>> {
    let index = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    let Some(map) = fall_map_for_state(state)? else {
        return Ok(None);
    };
    let rules = FlightRules::try_for_ruleset(Some(&state.content.ruleset))
        .map_err(|error| anyhow!(error.to_string()))?;
    let combatant = &state.combatants[index];
    let ((x, y), start_elevation_ft) = fall_start(state, index, &map)?;
    let height = HeightProfile::default()
        .resolve(combatant.creature.size(), None)
        .map_err(|error| anyhow!(error.to_string()))?;
    let start = SpatialPose {
        cell: CellPos {
            x,
            y,
            z: start_elevation_ft,
        },
        footprint: combatant.spatial_footprint(),
        facing: combatant.pose.and_then(|pose| pose.facing),
    };
    let resolution = FallResolver::new(&map, rules)
        .resolve_from(&start, height, FallCause::Unspecified)
        .map_err(|error| anyhow!(error.to_string()))?;
    Ok(Some(resolution))
}

pub(super) fn landing_condition_id(state: &EncounterState) -> Option<String> {
    state
        .content
        .conditions
        .iter()
        .find(|(_, definition)| definition.flags.contains(&ConditionFlag::StandUpHalfSpeed))
        .map(|(id, _)| id.to_string())
}

/// Check totals supplied by the caller/CLI. P5 rolls the actual checks; P4
/// only applies them so the RAW/house-rule split stays explicit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FallOptions {
    pub landing_check_total: Option<i32>,
    pub liquid_landing_total: Option<i32>,
}

/// What the engine did with one fall.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallReport {
    pub resolution: FallResolution,
    pub damage_rolled: i32,
    pub damage_taken: i32,
    pub landing: LandingOutcome,
    pub damage_halved_by_liquid: bool,
    pub landing_applied: bool,
}

/// Resolve and apply a fall: damage, landing condition, and vertical state.
/// The horizontal cell is unchanged for a vertical drop; forced movement that
/// changes cells must be wired by P5.
pub fn apply_fall(
    state: &mut EncounterState,
    who: &str,
    options: &FallOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<Option<FallReport>> {
    let Some(resolution) = resolve_fall(state, who)? else {
        return Ok(None);
    };
    let index = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    let old_pos = state.combatants[index].position();
    let old_z_ft = state.combatants[index]
        .pose
        .map(|pose| pose.cell.z)
        .unwrap_or_else(|| state.combatants[index].vertical_state().altitude_ft);
    // Mark the fall before damage/landing conditions are applied. A nested
    // condition (Prone) must not re-trigger the flight check.
    let mut falling = state.combatants[index].vertical_state();
    falling.flight = FlightState::Falling;
    falling
        .validate()
        .map_err(|error| anyhow!(error.to_string()))?;
    state.combatants[index].mount = None;
    state.combatants[index].vertical = Some(falling);
    let name = state.combatants[index].name.clone();
    log.log(format_args!(
        "{name} falls {} ft ({})",
        resolution.fall_distance_ft,
        resolution.damage.expression()
    ));
    // Resolve the content id before touching HP so a missing landing condition
    // is an early error, never a partially applied fall.
    let flat_condition_id = if resolution.raw_flat_on_damage {
        Some(
            landing_condition_id(state)
                .ok_or_else(|| anyhow!("content has no condition carrying the stand-up flag"))?,
        )
    } else {
        None
    };
    let mut damage_rolled = 0;
    let mut damage_taken = 0;
    let mut damage_halved_by_liquid = false;
    let safe_fall_conds: Vec<String> = state.combatants[index]
        .conditions
        .iter()
        .filter(|active| {
            state
                .content
                .conditions
                .get(&active.condition)
                .is_some_and(|def| def.movement.negate_fall_damage)
        })
        .map(|active| active.condition.clone())
        .collect();
    if !safe_fall_conds.is_empty() {
        log.log(format_args!(
            "{name} descends slowly and lands safely (0 fall damage)"
        ));
        for cond_id in &safe_fall_conds {
            remove_condition_from(state, index, cond_id, "landed safely", log);
        }
    } else if !resolution.damage.is_zero() {
        let expression = resolution.damage.expression();
        let parsed = expression
            .parse::<DiceExpr>()
            .with_context(|| format!("invalid fall damage expression `{expression}`"))?;
        let mut record = parsed.roll(rng);
        if resolution.liquid_halves_damage(options.liquid_landing_total) {
            record.total /= 2;
            record.text = format!("{} halved by liquid landing", record.text);
            damage_halved_by_liquid = true;
        }
        damage_rolled = record.total;
        damage_taken = apply_damage_rolls(
            state,
            index,
            index,
            vec![(record, resolution.damage.damage_type.to_string())],
            &[],
            false,
            rng,
            log,
        )?;
    }
    let landing = resolution.landing_outcome(damage_taken, options.landing_check_total);
    let landing_applied = if landing.condition == LandingCondition::LandedFlat {
        let condition_id = flat_condition_id
            .as_deref()
            .ok_or_else(|| anyhow!("content has no condition carrying the stand-up flag"))?;
        add_condition(
            state,
            who,
            condition_id,
            &AddConditionOptions::default(),
            rng,
            log,
        )?;
        state.combatants[index]
            .conditions
            .iter()
            .any(|active| active.condition.eq_ignore_ascii_case(condition_id))
    } else {
        false
    };
    let mut vertical = state.combatants[index].vertical_state();
    vertical.flight = FlightState::Grounded;
    vertical.altitude_ft = 0;
    vertical.fall_distance_ft = resolution.fall_distance_ft;
    vertical
        .validate()
        .map_err(|error| anyhow!(error.to_string()))?;
    state.combatants[index].vertical = Some(vertical);
    let footprint = state.combatants[index].spatial_footprint();
    let facing = state.combatants[index].pose.and_then(|pose| pose.facing);
    match state.combatants[index].pose.as_mut() {
        Some(pose) => pose.cell = resolution.landing.cell,
        None => {
            state.combatants[index].pose = Some(SpatialPose {
                cell: resolution.landing.cell,
                footprint,
                facing,
            });
        }
    }
    if let Some(Position::Cell { x, y }) = state.combatants[index].pos.as_mut() {
        *x = resolution.landing.cell.x;
        *y = resolution.landing.cell.y;
    }
    state.sync_riders(index);
    let new_pos = state.combatants[index].position();
    let new_z_ft = resolution.landing.cell.z;
    zones::fire_move(
        state, index, &old_pos, old_z_ft, &new_pos, new_z_ft, 0, None, rng, log,
    )?;
    Ok(Some(FallReport {
        resolution,
        damage_rolled,
        damage_taken,
        landing,
        damage_halved_by_liquid,
        landing_applied,
    }))
}

pub(super) fn roll_fall_check(
    state: &mut EncounterState,
    index: usize,
    ability: FallAbility,
    skill: &str,
    dc: i32,
    label: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> i32 {
    let ability_name = match ability {
        FallAbility::Strength => AbilityName::Str,
        FallAbility::Dexterity => AbilityName::Dex,
    };
    let base = state.combatants[index].skill_bonus(skill);
    let (mode, bonuses, advantages, disadvantages) =
        check_modifiers(state, index, Some(ability_name), skill, rng);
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
    log.log(format_args!(
        "{name} {skill} check: {} vs DC {dc} {} ({label})",
        result.text(),
        if result.total >= dc { "PASS" } else { "FAIL" }
    ));
    result.total
}

/// P5: the CLI rolls the R-09 landing check and the 2024 liquid-landing
/// reaction, then hands the totals to the P4 application path.
pub fn fall_with_checks(
    state: &mut EncounterState,
    who: &str,
    options: FallOptions,
    liquid_ability: FallAbility,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<Option<FallReport>> {
    let Some(resolution) = resolve_fall(state, who)? else {
        return Ok(None);
    };
    let index = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    let landing_check_total = match options.landing_check_total {
        Some(total) => Some(total),
        None => resolution.landing_check.as_ref().map(|check| {
            roll_fall_check(
                state,
                index,
                check.check.ability,
                check.check.skill.as_str(),
                check.check.dc,
                "R-09 house rule",
                rng,
                log,
            )
        }),
    };
    let liquid_landing_total = match options.liquid_landing_total {
        Some(total) => Some(total),
        None => resolution.liquid_landing.as_ref().map(|liquid| {
            let (ability, skill) = match liquid_ability {
                FallAbility::Strength => (FallAbility::Strength, "athletics"),
                FallAbility::Dexterity => (FallAbility::Dexterity, "acrobatics"),
            };
            let dc = liquid
                .checks
                .iter()
                .map(|check| check.dc)
                .max()
                .unwrap_or(15);
            roll_fall_check(
                state,
                index,
                ability,
                skill,
                dc,
                "2024 liquid landing reaction",
                rng,
                log,
            )
        }),
    };
    apply_fall(
        state,
        who,
        &FallOptions {
            landing_check_total,
            liquid_landing_total,
        },
        rng,
        log,
    )
}

/// P5: explicit take-off / altitude change. Horizontal movement stays in
/// `move_to_at`; this command owns the vertical axis and ceiling stops.
pub fn fly(
    state: &mut EncounterState,
    who: &str,
    altitude_ft: i32,
    log: &mut dyn LogSink,
) -> Result<()> {
    if altitude_ft < 0 {
        bail!("altitude must not be negative");
    }
    let index = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_mobile_actor(state, index)?;
    if state.combatants[index].mount.is_some() {
        bail!("change altitude on the mount or dismount first");
    }
    let scene = state
        .scene
        .as_deref()
        .ok_or_else(|| anyhow!("this state has no scene"))?
        .clone();
    if scene.mode != SceneMode::Grid {
        bail!("fly needs a grid scene");
    }
    let map = build_fall_map(state)?;
    let pose = state.combatants[index]
        .spatial_pose()
        .ok_or_else(|| anyhow!("`{}` has no spatial pose", state.combatants[index].name))?;
    let floor = map
        .floor_at(pose.cell.x, pose.cell.y)
        .ok_or_else(|| anyhow!("`{}` is not on a fall column", state.combatants[index].name))?;
    let current = state.combatants[index].vertical_state();
    let capability = effective_flight_capability(state, index);
    let name = state.combatants[index].name.clone();
    let height = HeightProfile::default()
        .resolve(state.combatants[index].creature.size(), None)
        .map_err(|error| anyhow!(error.to_string()))?;
    let rules = FlightRules::try_for_ruleset(Some(&state.content.ruleset))
        .map_err(|error| anyhow!(error.to_string()))?;
    let airborne = matches!(current.flight, FlightState::Flying | FlightState::Hovering);
    // A grounded creature may already stand on a platform or terrain volume.
    let current_surface = pose.cell.z.max(floor);
    let start = SpatialPose {
        cell: CellPos {
            x: pose.cell.x,
            y: pose.cell.y,
            z: current_surface,
        },
        ..pose
    };
    if altitude_ft == 0 {
        let landing_z = if airborne {
            FallResolver::new(&map, rules)
                .vertical_move(&start, floor, height, &capability, current.flight)
                .map_err(|error| anyhow!(error.to_string()))?
                .allowed_elevation_ft
        } else {
            current_surface
        };
        let mut vertical = current;
        vertical.flight = FlightState::Grounded;
        vertical.altitude_ft = 0;
        vertical
            .validate()
            .map_err(|error| anyhow!(error.to_string()))?;
        state.combatants[index].vertical = Some(vertical);
        state.combatants[index].pose = Some(SpatialPose {
            cell: CellPos {
                x: pose.cell.x,
                y: pose.cell.y,
                z: landing_z,
            },
            ..pose
        });
        state.sync_riders(index);
        log.log(format_args!("{name} lands at {landing_z} ft"));
        return Ok(());
    }
    let action = if airborne {
        crate::space::FlightAction::Fly
    } else {
        crate::space::FlightAction::TakeOff
    };
    let next_flight =
        crate::space::transition_flight(current.flight, action, &capability, current.altitude_ft)
            .map_err(|error| anyhow!(error.to_string()))?;
    // An airborne creature's command altitude is above the map floor; a
    // ground take-off starts from the surface it stands on.
    let base = if airborne { floor } else { current_surface };
    let target = base.saturating_add(altitude_ft);
    let movement = FallResolver::new(&map, rules)
        .vertical_move(&start, target, height, &capability, next_flight)
        .map_err(|error| anyhow!(error.to_string()))?;
    if movement.blocked {
        if let Some(ceiling) = &movement.ceiling {
            log.log(format_args!(
                "{name} stops below ceiling `{}` at {} ft",
                ceiling.surface_id, movement.allowed_elevation_ft
            ));
        } else {
            log.log(format_args!(
                "{name} is stopped at {} ft",
                movement.allowed_elevation_ft
            ));
        }
    }
    let reference = if airborne { floor } else { current_surface };
    let mut vertical = current;
    vertical.flight = next_flight;
    vertical.altitude_ft = (movement.allowed_elevation_ft - reference).max(0);
    vertical
        .validate()
        .map_err(|error| anyhow!(error.to_string()))?;
    state.combatants[index].vertical = Some(vertical);
    state.combatants[index].pose = Some(SpatialPose {
        cell: CellPos {
            x: pose.cell.x,
            y: pose.cell.y,
            z: movement.allowed_elevation_ft,
        },
        ..pose
    });
    state.sync_riders(index);
    log.log(format_args!(
        "{name} flies to {} ft above the floor ({} ft absolute)",
        vertical.altitude_ft, movement.allowed_elevation_ft
    ));
    Ok(())
}

/// P5: a condition that removes flight support drops the creature immediately.
/// The return value is `Ok(())` even when the fall cannot be resolved (for
/// example a zone scene with no metric column); the log explains the limit so
/// gameplay is never silently changed.
pub(super) fn maybe_fall_after_condition(
    state: &mut EncounterState,
    index: usize,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if !spatial_flight_enabled(state) {
        return Ok(());
    }
    let vertical = state.combatants[index].vertical_state();
    if !matches!(vertical.flight, FlightState::Flying | FlightState::Hovering) {
        return Ok(());
    }
    let name = state.combatants[index].name.clone();
    let check = flight_check(state, &name)?;
    if !check.falls {
        return Ok(());
    }
    log.log(format_args!(
        "{name} loses flight support ({}, {})",
        check
            .reason
            .map(|reason| reason.as_str().to_string())
            .unwrap_or_else(|| "unstated".to_string()),
        check.edition
    ));
    // Resolve before mutating flight state. A zone scene (or a state with no
    // fall map) must fail explicitly and leave the creature Flying, never in a
    // half-applied Falling state. `apply_fall` marks Falling itself before it
    // applies the landing condition, so nested Prone cannot re-trigger here.
    fall_with_checks(
        state,
        &name,
        FallOptions::default(),
        FallAbility::Dexterity,
        rng,
        log,
    )
    .map_err(|error| {
        anyhow!("`{name}` lost flight support but the fall could not be resolved: {error}")
    })?;
    Ok(())
}

/// `interact <who> <object> [--option N]`.
pub fn interact(
    state: &mut EncounterState,
    who: &str,
    object_query: &str,
    option: Option<usize>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let actor = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, actor)?;
    let scene = state
        .scene
        .clone()
        .ok_or_else(|| anyhow!("this state has no scene"))?;
    let needle = object_query.trim().to_ascii_lowercase();
    let matches: Vec<&crate::content::schema::SceneObject> = scene
        .objects
        .iter()
        .filter(|object| {
            object.id.eq_ignore_ascii_case(&needle)
                || object
                    .name
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(&needle))
        })
        .collect();
    let objects = if matches.is_empty() {
        scene
            .objects
            .iter()
            .filter(|object| {
                object.id.to_ascii_lowercase().starts_with(&needle)
                    || object
                        .name
                        .as_deref()
                        .is_some_and(|name| name.to_ascii_lowercase().starts_with(&needle))
            })
            .collect::<Vec<_>>()
    } else {
        matches
    };
    let object = match objects.as_slice() {
        [object] => (*object).clone(),
        [] => bail!(
            "no scene object matches `{object_query}` (objects: {})",
            scene
                .objects
                .iter()
                .map(|object| object.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => bail!(
            "scene object `{object_query}` is ambiguous; matches: {}",
            objects
                .iter()
                .map(|object| object.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    if spatial_query_enabled(state)
        && state
            .space()
            .is_some_and(|space| space.mode() == SceneMode::Grid)
    {
        let actor_zone = state
            .space()
            .and_then(|space| space.zone_of(&state.combatants[actor].position()));
        if actor_zone.as_deref() != Some(object.zone.as_str()) {
            bail!(
                "`{}` is not in reach of scene object `{}` (object zone `{}`)",
                state.combatants[actor].name,
                object.id,
                object.zone
            );
        }
    }
    let actor_name = state.combatants[actor].name.clone();
    log.log(format_args!(
        "{actor_name} interacts with {}",
        object.name.as_deref().unwrap_or(&object.id)
    ));
    if let Some(manual) = &object.manual {
        log.log(format_args!("MANUAL: {manual}"));
    }
    let Some(interact) = object.interact.clone() else {
        if object.manual.is_some() {
            return Ok(());
        }
        bail!("scene object `{}` has no interaction", object.id);
    };
    let context = EffectContext {
        actor,
        target: Some(actor),
        source: None,
        attack: None,
        option,
        crit: false,
        damage_dealt: 0,
        damage_scale: 1.0,
        has_advantage: false,
        has_disadvantage: false,
        dc_override: None,
    };
    run_interaction(state, &context, &interact, option, rng, log)
}

pub(super) fn run_interaction(
    state: &mut EncounterState,
    context: &EffectContext,
    interact: &crate::content::schema::Interact,
    option: Option<usize>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if let Some(options) = &interact.options {
        if options.is_empty() {
            bail!("interaction has an empty options list");
        }
        let index = match option {
            Some(option) if option >= 1 && option <= options.len() => option - 1,
            Some(option) => bail!(
                "option {option} is out of range; choose 1-{}: {}",
                options.len(),
                describe_interact_options(options)
            ),
            None if options.len() == 1 => 0,
            None => bail!(
                "this interaction requires --option N (1-{}): {}",
                options.len(),
                describe_interact_options(options)
            ),
        };
        let option = &options[index];
        if let Some(effects) = &option.effects {
            apply_effects(state, context, effects, rng, log)?;
        }
        if let Some(check) = &option.check {
            let success = roll_check_spec(state, context.actor, check, rng, log)?;
            let effects = if success {
                &option.on_success
            } else {
                &option.on_fail
            };
            if let Some(effects) = effects {
                apply_effects(state, context, effects, rng, log)?;
            }
        } else {
            let effects = option.on_success.as_ref().or(option.on_fail.as_ref());
            if let Some(effects) = effects {
                apply_effects(state, context, effects, rng, log)?;
            }
        }
        return Ok(());
    }
    if let Some(effects) = &interact.effects {
        apply_effects(state, context, effects, rng, log)?;
    }
    if let Some(check) = &interact.check {
        let success = roll_check_spec(state, context.actor, check, rng, log)?;
        let effects = if success {
            &interact.on_success
        } else {
            &interact.on_fail
        };
        if let Some(effects) = effects {
            apply_effects(state, context, effects, rng, log)?;
        }
    }
    Ok(())
}

pub(super) fn describe_interact_options(
    options: &[crate::content::schema::InteractOption],
) -> String {
    options
        .iter()
        .enumerate()
        .map(|(index, option)| format!("{}: {}", index + 1, option.name))
        .collect::<Vec<_>>()
        .join("; ")
}

pub(super) fn roll_check_spec(
    state: &mut EncounterState,
    who: usize,
    check: &crate::content::schema::CheckSpec,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<bool> {
    let (label, base, ability) = if let Some(skill) = &check.skill {
        (
            skill.clone(),
            state.combatants[who].skill_bonus(skill),
            check.ability.or_else(|| ability_from_text(skill)),
        )
    } else if let Some(ability) = check.ability {
        (
            ability.as_str().to_string(),
            state.combatants[who].creature.ability_modifier(ability),
            Some(ability),
        )
    } else {
        bail!("interaction check needs `skill` or `ability`");
    };
    let (mode, bonuses, advantages, disadvantages) =
        check_modifiers(state, who, ability, &label, rng);
    let result = roll_d20(
        state,
        who,
        base,
        mode,
        bonuses,
        advantages,
        disadvantages,
        rng,
    );
    let name = state.combatants[who].name.clone();
    let success = result.total >= check.dc;
    log.log(format_args!(
        "{name} {label} check: {} vs DC {} {}",
        result.text(),
        check.dc,
        if success { "PASS" } else { "FAIL" }
    ));
    Ok(success)
}

/// Compact text description of the scene (no map drawing).
pub fn scene_text(state: &EncounterState) -> Vec<String> {
    let Some(scene) = state.scene.as_ref() else {
        return vec!["(this state has no scene)".to_string()];
    };
    let mut lines = Vec::new();
    let light = scene
        .light
        .map(|light| format!("{light:?}").to_ascii_lowercase())
        .unwrap_or_else(|| "bright".to_string());
    lines.push(format!(
        "Scene {} ({:?}) light {light}",
        scene.display_name(),
        scene.mode
    ));
    if state.space().is_some() {
        if scene.grid.is_some() {
            let map = crate::space::GridMap::parse(scene);
            if let Some(map) = map {
                lines.push(format!(
                    "Grid {} ft per cell, {}x{} cells",
                    map.cell, map.width, map.height
                ));
                for zone in map.zone_ids() {
                    let cells = map
                        .cells_in_zone(&zone)
                        .into_iter()
                        .map(|(x, y)| format!("({x},{y})"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    lines.push(format!("  grid zone {zone}: {cells}"));
                }
                if let Some(grid) = scene.grid.as_ref() {
                    if !grid.zones.is_empty() {
                        let mapped = grid
                            .zones
                            .iter()
                            .map(|(zone, character)| format!("{zone}={character}"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        lines.push(format!("  grid zone chars: {mapped}"));
                    }
                }
            }
        } else {
            for zone in &scene.zones {
                let cover = match zone.cover {
                    Cover::None => "none",
                    Cover::Half => "half",
                    Cover::ThreeQuarters => "three-quarters",
                    Cover::Total => "total",
                };
                let zone_light = zone
                    .light
                    .map(|light| format!("{light:?}").to_ascii_lowercase())
                    .unwrap_or_else(|| "scene".to_string());
                lines.push(format!(
                    "  zone {}: cover {cover}, elevation {}, light {zone_light}",
                    zone.id,
                    zone.elevation.unwrap_or(0)
                ));
            }
        }
        if !scene.edges.is_empty() {
            for edge in &scene.edges {
                let mut flags = Vec::new();
                if edge.difficult {
                    flags.push("difficult".to_string());
                }
                if edge.one_way {
                    flags.push("one-way".to_string());
                }
                if let Some(climb) = &edge.climb {
                    flags.push(format!("climb {} DC {}", climb.skill, climb.dc));
                }
                if let Some(door) = &edge.door {
                    flags.push(if door.locked {
                        "locked door".to_string()
                    } else {
                        "door".to_string()
                    });
                }
                let suffix = if flags.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", flags.join(", "))
                };
                lines.push(format!(
                    "  edge {} <-> {} {} ft{suffix}",
                    edge.a, edge.b, edge.distance
                ));
            }
        }
        for object in &scene.objects {
            let interaction = match &object.interact {
                None => "manual".to_string(),
                Some(interact) => match &interact.options {
                    Some(options) => format!("{} option(s)", options.len()),
                    None => "direct".to_string(),
                },
            };
            lines.push(format!(
                "  object {} in {} ({}), interact: {interaction}",
                object.id,
                object.zone,
                object.name.as_deref().unwrap_or(&object.id)
            ));
        }
        for (index, trigger) in scene.triggers.iter().enumerate() {
            let key = EncounterState::trigger_key(index, trigger);
            let mut zones = Vec::new();
            if let Some(zone) = &trigger.zone {
                zones.push(zone.clone());
            }
            zones.extend(trigger.zones.clone());
            let fired = state
                .triggers
                .get(&key)
                .map(|runtime| runtime.fired)
                .unwrap_or(false);
            let side = trigger
                .side
                .as_ref()
                .map(|side| format!(" side {}", side.as_str()))
                .unwrap_or_default();
            lines.push(format!(
                "  trigger {} on {:?} zone {}{} once={} {}{}",
                key,
                trigger.on,
                zones.join(","),
                side,
                trigger.once,
                if state.trigger_enabled(&key) {
                    "enabled"
                } else {
                    "disabled"
                },
                if fired { " fired" } else { "" }
            ));
        }
        lines.push("Positions:".to_string());
        for index in status_order(state) {
            let combatant = &state.combatants[index];
            let where_text = match combatant.cell() {
                Some([x, y]) => format!("({x},{y}) [{}]", combatant.zone),
                None => combatant.zone.clone(),
            };
            lines.push(format!(
                "  {} {} {} HP at {where_text}",
                combatant.name,
                combatant.side.as_str(),
                combatant.hp
            ));
        }
    } else {
        lines.push("  (no usable space for this scene)".to_string());
    }
    lines
}

pub fn activate(
    state: &mut EncounterState,
    query: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let matches = state.find_activatable(query);
    if matches.is_empty() {
        bail!("no dormant creature matches `{query}`");
    }
    for index in matches {
        if !state.combatants[index].dormant {
            log.log(format_args!(
                "{} is already active",
                state.combatants[index].name
            ));
            continue;
        }
        let roll = D20Roll::roll(
            state.combatants[index].creature.init_bonus(),
            RollMode::Normal,
            rng,
        );
        state.combatants[index].dormant = false;
        state.combatants[index].initiative_total = Some(roll.total);
        log.log(format_args!(
            "{} activates: {}",
            state.combatants[index].name,
            roll.text()
        ));
        insert_into_initiative(state, index);
    }
    // Activation can reorder initiative but never adds combatants today; keep
    // the name lookup in sync if that changes.
    state.refresh_name_index();
    log_outcome(state, log);
    Ok(())
}

pub(super) fn insert_into_initiative(state: &mut EncounterState, index: usize) {
    if state.initiative.is_empty() {
        state.initiative.push(index);
        return;
    }
    let total = state.combatants[index].initiative_total.unwrap_or(0);
    let position = state
        .initiative
        .iter()
        .position(|candidate| {
            let other = state.combatants[*candidate].initiative_total.unwrap_or(0);
            total > other
        })
        .unwrap_or(state.initiative.len());
    state.initiative.insert(position, index);
    if position <= state.turn && !state.initiative.is_empty() {
        state.turn = state.turn.saturating_add(1);
    }
    if state.turn >= state.initiative.len() {
        state.turn = state.initiative.len().saturating_sub(1);
    }
}

/// CLI `deathsave`.
pub fn death_save(
    state: &mut EncounterState,
    who: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let index = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    death_save_at(state, index, rng, log)
}

pub(super) fn death_save_at(
    state: &mut EncounterState,
    index: usize,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let name = state.combatants[index].name.clone();
    if !state.combatants[index].makes_death_saves() {
        bail!("`{name}` is not a player character or party companion");
    }
    if state.combatants[index].is_dead() {
        bail!("`{name}` is already dead");
    }
    if state.combatants[index].hp > 0 {
        bail!("`{name}` is not dying");
    }
    if state.combatants[index].death_saves.stable {
        log.log(format_args!("{name} is stable"));
        return Ok(());
    }
    let mut context = PredicateContext::for_owner(index);
    context.target = Some(index);
    let mut has_advantage = false;
    let mut has_disadvantage = exhaustion_attack_save_disadvantage(state, index);
    let mut adv_sources = Vec::new();
    let mut dis_sources = Vec::new();
    if has_disadvantage {
        dis_sources.push("exhaustion".to_string());
    }
    let mut bonuses = Vec::new();
    for collected in collect_modifiers(state, index, ModifierApplies::DeathSave, &context, None) {
        match collected.modifier.effect {
            ModifierEffect::Advantage => {
                has_advantage = true;
                adv_sources.push(collected.label);
            }
            ModifierEffect::Disadvantage => {
                has_disadvantage = true;
                dis_sources.push(collected.label);
            }
            ModifierEffect::Bonus | ModifierEffect::Penalty => {
                if let Some(value) = &collected.modifier.value {
                    let expr_context = score_context(&state.combatants[index]);
                    let (_, expression) = evaluate_value(&expr_context, value)?;
                    let mut record = expression.roll(rng);
                    if collected.modifier.effect == ModifierEffect::Penalty {
                        record = negate_roll_record(record);
                    }
                    bonuses.push(BonusTerm {
                        label: collected.label,
                        record,
                    });
                }
            }
            _ => {}
        }
    }
    finish_collected_modifiers(
        state,
        index,
        ModifierApplies::DeathSave,
        &context,
        None,
        log,
    );
    let mode = match (has_advantage, has_disadvantage) {
        (true, false) => RollMode::Advantage,
        (false, true) => RollMode::Disadvantage,
        _ => RollMode::Normal,
    };
    let roll = roll_d20(
        state,
        index,
        0,
        mode,
        bonuses,
        adv_sources,
        dis_sources,
        rng,
    );
    log.log(format_args!("{name} death save: {}", roll.text()));
    if roll.nat20 {
        state.combatants[index].hp = 1;
        state.combatants[index].death_saves = DeathSaves::default();
        revive_from_zero(state, index, log);
        log.log(format_args!("{name} regains 1 HP"));
        return Ok(());
    }
    if roll.nat1 {
        state.combatants[index].death_saves.failures = state.combatants[index]
            .death_saves
            .failures
            .saturating_add(2);
        log.log(format_args!(
            "{name} critical failure (2 death save failures)"
        ));
    } else if roll.total >= 10 {
        state.combatants[index].death_saves.successes = state.combatants[index]
            .death_saves
            .successes
            .saturating_add(1);
        log.log(format_args!("{name} succeeds on the death save"));
    } else {
        state.combatants[index].death_saves.failures = state.combatants[index]
            .death_saves
            .failures
            .saturating_add(1);
        log.log(format_args!("{name} fails the death save"));
    }
    if state.combatants[index].death_saves.failures >= 3 {
        state.combatants[index].death_saves.dead = true;
        state.combatants[index].dead = true;
        on_death(state, index, log);
        log.log(format_args!("{name} dies"));
    } else if state.combatants[index].death_saves.successes >= 3 {
        state.combatants[index].death_saves.stable = true;
        state.combatants[index].death_saves.successes = 0;
        state.combatants[index].death_saves.failures = 0;
        log.log(format_args!("{name} is stable"));
    }
    Ok(())
}

/// CLI `rest short|long`.
///
/// `all` means every living party-side combatant; enemies and the dead never
/// rest. A short rest can spend `hit_dice` Hit Dice (die + Con each, min 0).
/// A long rest restores HP and resources and ends the creature's concentration.
/// Use `rest_with_options` to confirm food and water for 2014 exhaustion recovery.
pub fn rest(
    state: &mut EncounterState,
    kind: RestKind,
    who: Option<&str>,
    hit_dice: Option<u32>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    rest_with_options(
        state,
        kind,
        who,
        RestOptions {
            hit_dice,
            ..Default::default()
        },
        rng,
        log,
    )
}

pub fn rest_with_options(
    state: &mut EncounterState,
    kind: RestKind,
    who: Option<&str>,
    options: RestOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let RestOptions {
        hit_dice,
        food_and_water,
    } = options;
    let all = match who {
        Some(name) => name.eq_ignore_ascii_case("all"),
        None => true,
    };
    let targets: Vec<usize> = if all {
        (0..state.combatants.len())
            .filter(|&i| state.combatants[i].side.as_str() == "party")
            .collect()
    } else {
        vec![state
            .find_index(who.unwrap_or_default())
            .map_err(|error| anyhow!(error.to_string()))?]
    };
    if hit_dice.is_some() && kind == RestKind::Long {
        bail!("--hd is only for short rests");
    }
    if food_and_water && kind == RestKind::Short {
        bail!("--food-and-water is only for long rests");
    }
    // Rests clear only the edition's prone condition; other unlimited
    // conditions stay for the DM. Missing configuration is a no-op.
    let prone_condition = state
        .content
        .rules
        .combat_actions
        .as_ref()
        .and_then(|actions| actions.shove.as_ref())
        .and_then(|shove| shove.prone_condition.clone());
    for index in targets {
        let name = state.combatants[index].name.clone();
        if state.combatants[index].is_dead() {
            log.log(format_args!("{name} is dead and cannot rest"));
            continue;
        }
        if let Some(prone_id) = &prone_condition {
            let before = state.combatants[index].conditions.len();
            state.combatants[index]
                .conditions
                .retain(|condition| !condition.condition.eq_ignore_ascii_case(prone_id));
            if state.combatants[index].conditions.len() != before {
                log.log(format_args!("{name} is no longer {prone_id}"));
            }
        }
        match kind {
            RestKind::Short => {
                for (id, resource) in state.combatants[index].resources.iter_mut() {
                    if id == "hit-dice" {
                        continue;
                    }
                    if resource.recharge == Recharge::Short {
                        resource.current = resource.max;
                    } else if let Some(regain) = resource.short_rest_regain {
                        resource.restore(regain);
                    }
                }
                log.log(format_args!("{name} takes a short rest"));
                if let Some(n) = hit_dice.filter(|n| *n > 0) {
                    spend_hit_dice(state, index, n, rng, log)?;
                }
            }
            RestKind::Long => {
                if state.concentration.contains_key(&name) {
                    break_concentration(state, index, log);
                }
                let level = state.combatants[index].exhaustion_level;
                if level > 0 && state.content.ruleset == "2014" && !food_and_water {
                    log.log(format_args!(
                        "{name} keeps exhaustion level {level} (2014 long rest requires food and water)"
                    ));
                } else if level > 0 {
                    let reduction = state
                        .content
                        .rules
                        .exhaustion
                        .as_ref()
                        .map(|rules| rules.long_rest_reduction())
                        .unwrap_or(1);
                    let next = level.saturating_sub(reduction);
                    set_exhaustion_level(state, index, next, "long rest", log)?;
                }
                if state.combatants[index].max_hp_reduction > 0 {
                    state.combatants[index].max_hp_reduction = 0;
                    log.log(format_args!("{name}'s HP maximum is restored"));
                }
                let max_hp = effective_max_hp(state, index);
                let combatant = &mut state.combatants[index];
                for (id, resource) in combatant.resources.iter_mut() {
                    resource.restore_after_long_rest(id, &state.content.ruleset);
                }
                combatant.hp = max_hp;
                combatant.temp_hp = 0;
                combatant.death_saves = DeathSaves::default();
                let dying = state
                    .content
                    .rules
                    .dying_conditions
                    .clone()
                    .unwrap_or_default();
                state.combatants[index].conditions.retain(|condition| {
                    !dying
                        .iter()
                        .any(|id| id.eq_ignore_ascii_case(&condition.condition))
                });
                log.log(format_args!("{name} takes a long rest"));
            }
        }
    }
    log_outcome(state, log);
    Ok(())
}

/// Hit-die size of a combatant's `hit-dice` pool, if it has one.
pub fn hit_die_size(combatant: &CombatantState) -> Option<u32> {
    combatant.creature.resources.as_ref().and_then(|defs| {
        let def = defs.get("hit-dice")?;
        def.die.filter(|d| *d >= 2).or_else(|| {
            let notes = def.notes.as_deref()?;
            let at = notes.find('d')?;
            let digits: String = notes[at + 1..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            digits.parse().ok().filter(|d| *d >= 2)
        })
    })
}

pub(super) fn spend_hit_dice(
    state: &mut EncounterState,
    index: usize,
    count: u32,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let name = state.combatants[index].name.clone();
    let die = hit_die_size(&state.combatants[index])
        .ok_or_else(|| anyhow!("`{name}` has no hit-dice resource with a die size"))?;
    let available = state.combatants[index]
        .resources
        .get("hit-dice")
        .map_or(0, |r| r.current.max(0) as u32);
    if count > available {
        bail!("`{name}` has only {available} Hit Dice left");
    }
    let con = state.combatants[index].ability_modifier(AbilityName::Con);
    let mut total = 0;
    for _ in 0..count {
        let roll = rng.roll_die(die) as i32;
        let gain = (roll + con).max(0);
        log.log(format_args!(
            "{name} spends a Hit Die: d{die} {roll} {con:+} = {gain}"
        ));
        total += gain;
    }
    let max_hp = effective_max_hp(state, index);
    let combatant = &mut state.combatants[index];
    if let Some(r) = combatant.resources.get_mut("hit-dice") {
        r.current -= count as i32;
    }
    let before = combatant.hp;
    combatant.hp = (combatant.hp + total).min(max_hp);
    if before <= 0 && combatant.hp > 0 {
        combatant.death_saves = DeathSaves::default();
    }
    log.log(format_args!(
        "{name} regains {} HP ({}/{})",
        combatant.hp - before,
        combatant.hp,
        combatant.max_hp
    ));
    Ok(())
}
