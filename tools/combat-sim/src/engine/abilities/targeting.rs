//! Area geometry, target filtering, and cast-option validation.

use super::*;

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

pub(in crate::engine) fn area_shape_label(shape: AreaShape) -> &'static str {
    match shape {
        AreaShape::Sphere => "sphere",
        AreaShape::Cone => "cone",
        AreaShape::Cube => "cube",
        AreaShape::Cylinder => "cylinder",
        AreaShape::Line => "line",
        AreaShape::Emanation => "emanation",
    }
}

pub(super) fn facing_label(facing: Facing) -> &'static str {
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
pub(in crate::engine) fn ensure_area_anchor_direction(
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
            Some(*index) != exclude
                && !combatant.dormant
                && !combatant.is_dead()
                && !is_untargetable(state, *index)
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
pub(in crate::engine) fn self_source_area_members(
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
pub(in crate::engine) fn zone_area_facing(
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

pub(in crate::engine) fn ability_ignores_cover(ability: &Ability) -> bool {
    ability.effects.iter().any(|effect| {
        matches!(
            effect,
            Effect::Save(save) if save.ignore_cover
        )
    })
}

pub(in crate::engine) fn target_matches_side(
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
pub(in crate::engine) fn area_targets(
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
        .filter(|(index, combatant)| {
            !combatant.dormant && !combatant.is_dead() && !is_untargetable(state, *index)
        })
        .filter(|(_, combatant)| positions.contains(&combatant.position()))
        .map(|(index, _)| index)
        .collect())
}

pub(in crate::engine) fn effective_attack_count(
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

pub(in crate::engine) fn extra_targets_for_cast(
    ability: &Ability,
    requested_slot: Option<i32>,
) -> u32 {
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

pub(in crate::engine) fn validate_choice_options(
    effects: &[Effect],
    option: Option<usize>,
) -> Result<()> {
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
pub(in crate::engine) fn validate_wall_cast_options(
    ability: &Ability,
    zone: &ZoneCastOptions,
) -> Result<()> {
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
pub(in crate::engine) fn resolve_exempt(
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
