use super::*;
use crate::content::schema::{AreaSpec, RemoveConditionEffect, ZoneSide, ZoneSpec, ZoneTag};
use crate::state::{ActiveZone, ZoneGeometry, ZoneOrigin};

/// Read-only projection of one active zone (`docs/SPELLCASTING.md` §11.5).
///
/// Field order is the JSON contract shared by `status --json` and
/// `zone list --json`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ZoneStatus {
    pub id: String,
    pub ability: String,
    pub shape: String,
    pub size_ft: i32,
    pub ring: bool,
    pub origin: String,
    pub facing: Option<Facing>,
    pub remaining_rounds: Option<u32>,
    pub side: Option<ZoneSide>,
    pub tags: Vec<ZoneTag>,
    pub concentration: bool,
    pub manual: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub charge_stacks: u32,
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

/// Projects every active zone by `id` (ascending), the shared order of every
/// zone view (`status` text, `status --json`, `zone list`).
pub fn zone_status(state: &EncounterState) -> Vec<ZoneStatus> {
    let mut zones: Vec<&ActiveZone> = state.zones.iter().collect();
    zones.sort_by(|a, b| a.id.cmp(&b.id));
    zones.into_iter().map(project_zone).collect()
}

fn project_zone(zone: &ActiveZone) -> ZoneStatus {
    let (shape, size_ft, ring, facing_capable) = match &zone.geometry {
        ZoneGeometry::Area { shape, size_ft, .. } => (
            area_shape_label(*shape).to_string(),
            *size_ft,
            false,
            matches!(shape, AreaShape::Cone | AreaShape::Line | AreaShape::Cube),
        ),
        ZoneGeometry::Wall {
            length_ft, ring, ..
        } => ("line".to_string(), *length_ft, *ring, true),
    };
    let (origin, facing) = match &zone.origin {
        ZoneOrigin::Caster { name } => (name.clone(), None),
        ZoneOrigin::Fixed { position, facing } => {
            let origin = match position {
                Position::Cell { x, y } => format!("({x},{y})"),
                Position::Zone { zone } => zone.clone(),
            };
            (origin, facing.filter(|_| facing_capable))
        }
    };
    ZoneStatus {
        id: zone.id.clone(),
        ability: zone.ability.clone(),
        shape,
        size_ft,
        ring,
        origin,
        facing,
        remaining_rounds: zone.remaining_rounds,
        side: zone.side,
        tags: zone.tags.clone(),
        concentration: zone.concentration,
        manual: zone.manual.clone(),
        charge_stacks: zone.charge_stacks,
    }
}

/// One line of the zone view shared by `status` text and `zone list`.
pub fn zone_status_line(status: &ZoneStatus) -> String {
    let mut line = format!(
        "Zone {}: {} ({} {} ft) at {}",
        status.id, status.ability, status.shape, status.size_ft, status.origin
    );
    if let Some(facing) = status.facing {
        line.push_str(&format!(" facing {}", facing_label(facing)));
    }
    if let Some(rounds) = status.remaining_rounds {
        line.push_str(&format!(" — {rounds}r"));
    }
    if !status.tags.is_empty() {
        let tags = status
            .tags
            .iter()
            .map(|tag| zone_tag_label(*tag))
            .collect::<Vec<_>>()
            .join(", ");
        line.push_str(&format!(" [{tags}]"));
    }
    if let Some(side) = status.side {
        line.push_str(&format!(" side: {}", zone_side_label(side)));
    }
    if status.charge_stacks > 0 {
        line.push_str(&format!(" (+{} charges)", status.charge_stacks));
    }
    if let Some(manual) = &status.manual {
        // The text views are line-oriented (per-line masking and DC hiding),
        // so a multi-line manual clause is collapsed; JSON keeps it verbatim.
        let manual = manual.split_whitespace().collect::<Vec<_>>().join(" ");
        line.push_str(&format!(" | manual: {manual}"));
    }
    line
}

fn area_shape_label(shape: AreaShape) -> &'static str {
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

fn zone_side_label(side: ZoneSide) -> &'static str {
    match side {
        ZoneSide::Near => "near",
        ZoneSide::Far => "far",
    }
}

fn zone_tag_label(tag: ZoneTag) -> &'static str {
    match tag {
        ZoneTag::DifficultTerrain => "difficult terrain",
        ZoneTag::SpeedHalved => "speed halved",
        ZoneTag::LightlyObscured => "lightly obscured",
        ZoneTag::HeavilyObscured => "heavily obscured",
        ZoneTag::Opaque => "opaque",
        ZoneTag::BlocksMovement => "blocks movement",
    }
}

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
    zone_options: &ZoneCastOptions,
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
        // DEC-B2-24: `--ring` asks for the ring wall; data `ring: true` still
        // means the zone can only ever be a ring. A ring may carry its own
        // diameter; absent keeps the historical diameter = length_ft.
        let ring = zone_options.ring || zone_spec.ring;
        let length_ft = if ring {
            zone_spec.ring_diameter_ft.unwrap_or(zone_spec.area.radius)
        } else {
            zone_spec.area.radius
        };
        ZoneGeometry::Wall {
            length_ft,
            height_ft: zone_spec.height_ft.unwrap_or(20),
            ring,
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
        let facing = zone_options.facing.or_else(|| {
            if shape == AreaShape::Line {
                // DEC-B2-23: `Fixed.facing` on a wall is its near-side normal.
                // The default points from the wall centre back at the caster.
                wall_near_facing(state, actor, &center.position)
            } else {
                zone_area_facing(
                    state,
                    actor,
                    &center.position,
                    center.creature,
                    Some(&zone_spec.area),
                )
            }
        });
        ZoneOrigin::Fixed {
            position: center.position,
            facing,
        }
    };

    let dc = score_context(&state.combatants[actor]).spell_dc;
    // DEC-B2-17: an unanchored zone collapses at the start of the caster's
    // next turn, overriding the declared duration.
    let remaining_rounds = if zone_options.unanchored {
        Some(1)
    } else {
        ability
            .duration
            .as_ref()
            .and_then(|duration| duration.rounds.or_else(|| duration.minutes.map(|m| m * 10)))
    };

    let zone = ActiveZone {
        id: id.clone(),
        ability: ability.id.clone(),
        source: Some(caster_name.clone()),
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
        // DEC-B2-25: a cast-time `--side` overrides the data's side.
        side: zone_options.side.or(zone_spec.side),
        anchored: !zone_options.unanchored,
        immune: zone_options.exempt.clone(),
        manual: ability.manual.clone(),
        damage_pool_remaining: zone_spec.damage_pool,
        charge_stacks: 0,
    };

    state.zones.push(zone);
    if zone_options.unanchored {
        log.log(format_args!(
            "ZONE CREATED: {id} ({}) (unanchored: collapses at the start of {caster_name}'s next turn)",
            ability.id
        ));
    } else {
        log.log(format_args!("ZONE CREATED: {id} ({})", ability.id));
    }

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
            if apply_zone_effects_and_drain_pool(state, &id, &context, &scaled, rng, log)? {
                break;
            }
        }
    }

    Ok(())
}

/// Near-side normal of a straight wall: the direction from the wall centre
/// back towards the caster (DEC-B2-23).
fn wall_near_facing(state: &EncounterState, actor: usize, center: &Position) -> Option<Facing> {
    facing_towards_position(state, actor, center).map(|facing| match facing {
        Facing::North => Facing::South,
        Facing::East => Facing::West,
        Facing::South => Facing::North,
        Facing::West => Facing::East,
    })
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
pub(super) fn expire_caster_zones_with_rng(
    state: &mut EncounterState,
    actor: usize,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    let caster_name = state.combatants[actor].name.clone();
    let mut expired: Vec<(String, String)> = Vec::new();
    for zone in state.zones.iter_mut() {
        if zone.source.as_deref() == Some(caster_name.as_str()) {
            if let Some(remaining) = zone.remaining_rounds.as_mut() {
                if *remaining <= 1 {
                    expired.push((zone.id.clone(), expire_reason(zone)));
                    continue;
                }
                *remaining -= 1;
            }
        }
    }
    // DEC-B2-18: collect first, then remove. `remove_zone_with_rng` may change
    // `state.zones` through `break_concentration_with_rng`.
    for (id, reason) in expired {
        if let Err(error) = remove_zone_with_rng(state, &id, &reason, rng, log) {
            log.log(format_args!("ZONE TRIGGER ERROR: {error}"));
        }
    }
}

/// Automatically drifts fixed zones owned by `actor` that declare
/// `auto_move_away_ft` (e.g. Cloudkill 10 ft away at start of caster's turn,
/// DEC-B3-9). Sweeps `on_leave` and (when `enter_on_moved_into` is true)
/// `on_enter` across the old and new origins.
pub(super) fn auto_move_caster_zones(
    state: &mut EncounterState,
    actor: usize,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if state.combatants[actor].dormant || state.combatants[actor].is_dead() {
        return Ok(());
    }
    let caster_name = state.combatants[actor].name.clone();
    let caster_pos = state.combatants[actor].position();
    let mut zone_ids: Vec<String> = state
        .zones
        .iter()
        .filter(|zone| {
            zone.source.as_deref() == Some(caster_name.as_str()) && state.round > zone.created_round
        })
        .map(|zone| zone.id.clone())
        .collect();
    zone_ids.sort();

    for zone_id in zone_ids {
        let Some(zone_idx) = state.zones.iter().position(|zone| zone.id == zone_id) else {
            continue;
        };
        let zone = state.zones[zone_idx].clone();
        let Some(dist_ft) = state
            .content
            .abilities
            .get(&zone.ability)
            .and_then(|ability| ability.zone.as_ref())
            .and_then(|spec| spec.auto_move_away_ft)
        else {
            continue;
        };
        let ZoneOrigin::Fixed {
            position: Position::Cell { x, y },
            facing,
        } = zone.origin.clone()
        else {
            continue;
        };
        let (dx, dy) = match caster_pos {
            Position::Cell { x: cx, y: cy } => {
                let vx = (x - cx).signum();
                let vy = (y - cy).signum();
                if vx == 0 && vy == 0 {
                    match facing.unwrap_or(Facing::East) {
                        Facing::North => (0, -1),
                        Facing::East => (1, 0),
                        Facing::South => (0, 1),
                        Facing::West => (-1, 0),
                    }
                } else {
                    (vx, vy)
                }
            }
            Position::Zone { .. } => continue,
        };
        let steps = (dist_ft / 5).max(0);
        let mut cur_x = x;
        let mut cur_y = y;
        let mut moved_steps = 0;
        for _ in 0..steps {
            let nx = cur_x + dx;
            let ny = cur_y + dy;
            let blocked = state
                .space()
                .is_some_and(|space| !space.contains(&Position::Cell { x: nx, y: ny }));
            if blocked {
                break;
            }
            cur_x = nx;
            cur_y = ny;
            moved_steps += 1;
        }
        if moved_steps == 0 {
            continue;
        }
        let old_origin = Position::Cell { x, y };
        let new_origin = Position::Cell { x: cur_x, y: cur_y };
        let moved_ft = moved_steps * 5;
        state.zones[zone_idx].origin = ZoneOrigin::Fixed {
            position: new_origin.clone(),
            facing,
        };
        log.log(format_args!(
            "ZONE MOVED: {} ({}) to ({},{}) ({} ft)",
            zone.id, zone.ability, cur_x, cur_y, moved_ft
        ));
        let updated = state.zones[zone_idx].clone();
        sweep_zone_origin(
            state,
            &updated,
            actor,
            None,
            (&old_origin, 0),
            (&new_origin, 0),
            rng,
            log,
        )?;
    }
    Ok(())
}

/// Decrements `remaining_rounds` for sourceless zones (or zones whose caster is
/// absent/dead/dormant) when the round advances.
pub(super) fn expire_sourceless_zones_with_rng(
    state: &mut EncounterState,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    // Resolve source presence with `find_index` (exact or unique-prefix name)
    // before the mutable pass, so the matching semantics stay unchanged.
    let inactive: Vec<bool> = state
        .zones
        .iter()
        .map(|zone| {
            let caster_active = zone
                .source
                .as_deref()
                .and_then(|name| state.find_index(name).ok())
                .is_some_and(|idx| {
                    !state.combatants[idx].dormant && !state.combatants[idx].is_dead()
                });
            !caster_active
        })
        .collect();
    let mut expired: Vec<(String, String)> = Vec::new();
    for (zone, inactive) in state.zones.iter_mut().zip(inactive) {
        if inactive {
            if let Some(remaining) = zone.remaining_rounds.as_mut() {
                if *remaining <= 1 {
                    expired.push((zone.id.clone(), expire_reason(zone)));
                    continue;
                }
                *remaining -= 1;
            }
        }
    }
    // DEC-B2-18: collect first, then remove (see `expire_caster_zones_with_rng`).
    for (id, reason) in expired {
        if let Err(error) = remove_zone_with_rng(state, &id, &reason, rng, log) {
            log.log(format_args!("ZONE TRIGGER ERROR: {error}"));
        }
    }
}

/// Removes all concentration zones belonging to `caster_name`.
pub(super) fn end_concentration_zones_with_rng(
    state: &mut EncounterState,
    caster_name: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    // DEC-B2-15: fire `on_leave` for current members before each removal. This
    // function must not call `remove_zone`: it already runs inside
    // `break_concentration`, and the callback would recurse.
    let ids: Vec<String> = state
        .zones
        .iter()
        .filter(|zone| zone.concentration && zone.source.as_deref() == Some(caster_name))
        .map(|zone| zone.id.clone())
        .collect();
    for id in ids {
        let _ = teardown_zone(state, &id, "concentration ended", rng, log);
    }
}

/// DEC-B2-18: unified removal entry. Fires `on_leave` for current members,
/// removes the zone, writes `ZONE EXPIRED: {id} ({ability}) ({reason})`,
/// fires `on_end` (if any), and ends the source's concentration when this zone
/// backed it.
pub fn remove_zone(
    state: &mut EncounterState,
    id: &str,
    reason: &str,
    log: &mut dyn LogSink,
) -> Result<bool> {
    let mut rng = seeded_rng(0);
    remove_zone_with_rng(state, id, reason, &mut rng, log)
}

/// Same as [`remove_zone`], using the caller's RNG for `on_end` effects.
pub fn remove_zone_with_rng(
    state: &mut EncounterState,
    id: &str,
    reason: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<bool> {
    let Some(removed) = teardown_zone(state, id, reason, rng, log) else {
        return Ok(false);
    };
    if removed.concentration {
        if let Some(source_name) = removed.source.clone() {
            if let Ok(source_idx) = state.find_index(&source_name) {
                let caster_name = state.combatants[source_idx].name.clone();
                let focus = state
                    .concentration
                    .get(&caster_name)
                    .and_then(|focus| focus.ability.as_deref());
                if focus == Some(removed.ability.as_str()) {
                    concentration::break_concentration_with_rng(state, source_idx, rng, log);
                }
            }
        }
    }
    Ok(true)
}

fn teardown_zone(
    state: &mut EncounterState,
    id: &str,
    reason: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Option<ActiveZone> {
    let zone = state.zones.iter().find(|zone| zone.id == id)?.clone();
    let need_members = zone_has_on_leave(state, &zone) || zone_has_on_end(state, &zone);
    let members = if need_members {
        match zone_members_by_id(state, id, log) {
            Ok(members) => members,
            Err(error) => {
                log.log(format_args!("ZONE TRIGGER ERROR: {error}"));
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    if zone_has_on_leave(state, &zone) {
        for &member in &members {
            if let Err(error) = fire_on_leave(state, &zone, member, log) {
                log.log(format_args!("ZONE TRIGGER ERROR: {error}"));
            }
        }
    }
    let index = state.zones.iter().position(|zone| zone.id == id)?;
    let removed = state.zones.remove(index);
    log.log(format_args!(
        "ZONE EXPIRED: {} ({}) ({reason})",
        removed.id, removed.ability
    ));
    super::zones_end::fire_zone_on_end(state, &removed, &members, rng, log);
    Some(removed)
}

fn zone_has_on_end(state: &EncounterState, zone: &ActiveZone) -> bool {
    state
        .content
        .abilities
        .get(&zone.ability)
        .and_then(|ability| ability.zone.as_ref())
        .is_some_and(|spec| !spec.triggers.on_end.is_empty())
}

/// A validated `zone move` request: every turn-independent check passed,
/// nothing has been paid or changed yet (`docs/SPELLCASTING.md` §11.5, Z-46).
#[derive(Debug, Clone)]
pub struct MovePlan {
    pub zone_id: String,
    pub ability: String,
    pub source_index: usize,
    pub source_name: String,
    pub activation: Activation,
    pub destination: Position,
    pub destination_label: String,
    pub distance_ft: i32,
    pub old_origin: Position,
    pub old_z_ft: i32,
}

/// Resolves and validates a `zone move` without side effects. The caller then
/// applies the turn gate and calls [`apply_move_zone`] to pay and sweep.
pub fn plan_move_zone(
    state: &EncounterState,
    id: &str,
    destination_label: &str,
) -> Result<MovePlan> {
    let zone = state
        .zones
        .iter()
        .find(|zone| zone.id == id)
        .cloned()
        .ok_or_else(|| anyhow!("unknown zone `{id}`; run `zone list`"))?;
    // 1. A followed emanation moves with its source; `zone move` is for fixed zones.
    if zone.follow_caster {
        bail!("`{id}` follows its source; only fixed zones can be moved with `zone move`");
    }
    let ability = state
        .content
        .abilities
        .get(&zone.ability)
        .cloned()
        .filter(|ability| ability.zone.is_some())
        .ok_or_else(|| {
            anyhow!(
                "`{}` has no persistent zone definition; `{id}` cannot be moved",
                zone.ability
            )
        })?;
    // 2. The ability must declare how far and at what cost it moves.
    let movement = ability
        .zone
        .as_ref()
        .and_then(|spec| spec.movement.clone())
        .ok_or_else(|| {
            anyhow!(
                "`{}` has no `zone.move`; `{id}` cannot be moved",
                zone.ability
            )
        })?;
    // 3. The zone source performs the move and must be able to act.
    let source_name = zone
        .source
        .clone()
        .ok_or_else(|| anyhow!("`{id}` has no source to move it; use `zone remove` instead"))?;
    let source_index = state
        .find_index(&source_name)
        .map_err(|_| anyhow!("`{id}` has no source to move it; use `zone remove` instead"))?;
    ensure_can_act(state, source_index)?;
    let source = state.combatants[source_index].name.clone();
    // 4. DEC-B2-21: no move on the round the zone was created. `--force` never
    // waives this rule constraint.
    if state.round == zone.created_round {
        bail!("`{id}` was created this round; move it on a later turn of {source}");
    }
    // 5. The destination must exist, differ from the current origin, and be
    // within `max_ft`.
    let (old_origin, old_z_ft) = zone_origin_anchor(state, &zone)
        .ok_or_else(|| anyhow!("cannot locate the origin of `{id}`"))?;
    let center = resolve_area_center(state, destination_label)?;
    let destination = center.position;
    let label = destination_label.trim().to_string();
    if destination == old_origin {
        bail!("`{id}` is already at {label}");
    }
    let distance_ft = state
        .space()
        .and_then(|space| space.distance(&old_origin, &destination))
        .ok_or_else(|| {
            anyhow!("cannot measure the distance from `{id}` to {label} in this scene")
        })?;
    if distance_ft > movement.max_ft {
        bail!(
            "`{id}` can move at most {} ft; {label} is {distance_ft} ft away",
            movement.max_ft
        );
    }
    Ok(MovePlan {
        zone_id: zone.id.clone(),
        ability: zone.ability.clone(),
        source_index,
        source_name: source,
        activation: movement.activation,
        destination,
        destination_label: label,
        distance_ft,
        old_origin,
        old_z_ft,
    })
}

/// Pays `ZoneMove.activation`, moves the origin, logs the move and sweeps the
/// old/new origins. A failed payment leaves the state untouched.
pub fn apply_move_zone(
    state: &mut EncounterState,
    plan: &MovePlan,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let Some(index) = state.zones.iter().position(|zone| zone.id == plan.zone_id) else {
        bail!("unknown zone `{}`; run `zone list`", plan.zone_id);
    };
    // Pay first; `spend_action` refuses before mutating when the action or
    // bonus action is already spent, so the state stays byte-identical.
    spend_action(state, plan.source_index, plan.activation, log)?;
    let facing = match &state.zones[index].origin {
        ZoneOrigin::Fixed { facing, .. } => *facing,
        ZoneOrigin::Caster { .. } => None,
    };
    state.zones[index].origin = ZoneOrigin::Fixed {
        position: plan.destination.clone(),
        facing,
    };
    log.log(format_args!(
        "ZONE MOVED: {} ({}) to {} ({} ft)",
        plan.zone_id, plan.ability, plan.destination_label, plan.distance_ft
    ));
    let zone = state.zones[index].clone();
    sweep_zone_origin(
        state,
        &zone,
        plan.source_index,
        None,
        (&plan.old_origin, plan.old_z_ft),
        (&plan.destination, 0),
        rng,
        log,
    )
}

/// Current origin position and vertical offset of `zone`.
fn zone_origin_anchor(state: &EncounterState, zone: &ActiveZone) -> Option<(Position, i32)> {
    match &zone.origin {
        ZoneOrigin::Caster { name } => {
            let index = state.find_index(name).ok()?;
            Some((
                state.combatants[index].position(),
                combatant_z_ft(state, index),
            ))
        }
        ZoneOrigin::Fixed { position, .. } => Some((position.clone(), 0)),
    }
}

/// A validated `zone escape` request (DEC-B2-16). Nothing is paid or changed
/// until [`apply_escape_zone`] runs.
#[derive(Debug, Clone)]
pub struct EscapePlan {
    pub zone_id: String,
    pub zone_ability: String,
    pub creature_index: usize,
    pub creature_name: String,
    pub activation: Activation,
    pub condition: String,
    pub skill: Option<String>,
    pub escape_ability: Option<AbilityName>,
    pub dc: i32,
}

/// Resolves a `zone escape` request against its data without side effects.
/// `docs/SPELLCASTING.md` §11.5 fixes the validation order; the caller applies
/// the creature's turn gate between this plan and [`apply_escape_zone`].
pub fn plan_escape_zone(
    state: &EncounterState,
    id: &str,
    creature_name: &str,
) -> Result<EscapePlan> {
    let zone = state
        .zones
        .iter()
        .find(|zone| zone.id == id)
        .cloned()
        .ok_or_else(|| anyhow!("unknown zone `{id}`; run `zone list`"))?;
    let ability = state
        .content
        .abilities
        .get(&zone.ability)
        .cloned()
        .ok_or_else(|| {
            anyhow!(
                "`{}` is not in the loaded content; `{id}` cannot be escaped",
                zone.ability
            )
        })?;
    let escape = ability
        .zone
        .as_ref()
        .and_then(|spec| spec.escape.clone())
        .ok_or_else(|| {
            anyhow!(
                "`{}` has no `zone.escape`; `{id}` cannot be escaped",
                zone.ability
            )
        })?;
    let creature_index = state
        .find_index(creature_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    let creature = state.combatants[creature_index].name.clone();
    let has_condition = state.combatants[creature_index]
        .conditions
        .iter()
        .any(|active| active.condition.eq_ignore_ascii_case(&escape.condition));
    if !has_condition {
        bail!(
            "`{creature}` does not have {}; there is nothing to escape",
            escape.condition
        );
    }
    ensure_can_act(state, creature_index)?;
    let Some(dc) = zone.dc else {
        bail!("`{id}` has no DC recorded; `{creature}` cannot attempt an escape");
    };
    let chosen_ability = match (escape.ability, escape.alt_ability) {
        (Some(primary), Some(alt)) => {
            let primary_mod = state.combatants[creature_index].ability_modifier(primary);
            let alt_mod = state.combatants[creature_index].ability_modifier(alt);
            if alt_mod > primary_mod {
                Some(alt)
            } else {
                Some(primary)
            }
        }
        (primary, _) => primary,
    };
    Ok(EscapePlan {
        zone_id: zone.id.clone(),
        zone_ability: zone.ability.clone(),
        creature_index,
        creature_name: creature,
        activation: escape.activation,
        condition: escape.condition,
        skill: escape.skill,
        escape_ability: chosen_ability,
        dc,
    })
}

/// Pays `escape.activation` and settles the data-driven check. Success removes
/// `escape.condition`; a failure keeps it and still spends the action. Uses a
/// `RemoveCondition` effect through the shared `Check` pipeline, so the log
/// keeps the existing check format and `--seed` replays stay byte-identical.
pub fn apply_escape_zone(
    state: &mut EncounterState,
    plan: &EscapePlan,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    spend_action(state, plan.creature_index, plan.activation, log)?;
    let check = CheckEffect {
        skill: plan.skill.clone(),
        ability: plan.escape_ability,
        // A placeholder: `apply_check_effect` uses `dc_override` first.
        dc: ExprValue::Number(i64::from(plan.dc)),
        who: CheckWho::Actor,
        on_success: vec![Effect::RemoveCondition(RemoveConditionEffect {
            condition: plan.condition.clone(),
            from: TargetRef::Target,
        })],
        on_fail: Vec::new(),
    };
    let context = EffectContext {
        actor: plan.creature_index,
        target: Some(plan.creature_index),
        source: None,
        attack: None,
        option: None,
        crit: false,
        damage_dealt: 0,
        damage_scale: 1.0,
        has_advantage: false,
        has_disadvantage: false,
        dc_override: Some(plan.dc),
    };
    apply_effects(state, &context, &[Effect::Check(check)], rng, log)
}

fn expire_reason(zone: &ActiveZone) -> String {
    if zone.anchored {
        "duration".to_string()
    } else {
        "collapsed: not anchored".to_string()
    }
}

fn zone_has_on_leave(state: &EncounterState, zone: &ActiveZone) -> bool {
    state
        .content
        .abilities
        .get(&zone.ability)
        .and_then(|ability| ability.zone.as_ref())
        .is_some_and(|spec| !spec.triggers.on_leave.is_empty())
}

/// DEC-B2-15: fires `on_leave` for `member`. `on_leave` only accepts effects
/// that cannot roll dice (enforced by `content check`), so it settles against a
/// fixed stand-in rng and never writes `fired`.
pub(super) fn fire_on_leave(
    state: &mut EncounterState,
    zone: &ActiveZone,
    member: usize,
    log: &mut dyn LogSink,
) -> Result<()> {
    let Some(ability) = state.content.abilities.get(&zone.ability).cloned() else {
        return Ok(());
    };
    let Some(zone_spec) = ability.zone.as_ref() else {
        return Ok(());
    };
    if zone_spec.triggers.on_leave.is_empty() {
        return Ok(());
    }
    let scaled = scale_zone_effects(&ability, zone.cast_level, &zone_spec.triggers.on_leave);
    let actor = zone
        .source
        .as_deref()
        .and_then(|name| state.find_index(name).ok())
        .unwrap_or(member);
    let mut effect_source = EffectSource::from_ability(&ability, &BTreeMap::new());
    if let Some(level) = zone.cast_level {
        effect_source.slot_level = Some(level as i32);
    }
    let context = EffectContext {
        actor,
        target: Some(member),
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
    let mut rng = seeded_rng(0);
    apply_effects(state, &context, &scaled, &mut rng, log)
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
        || triggers
            .on_turn_end_side
            .as_ref()
            .is_some_and(|side| has_scalable_main_dice(&side.effects))
        || has_scalable_main_dice(&triggers.on_end)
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
                        break;
                    }
                }
                Effect::Save(save)
            }
            Effect::Heal(heal) if heal.dice.is_some() => {
                let mut heal = heal.clone();
                heal.dice = Some(ExprValue::Text(dice.to_string()));
                Effect::Heal(heal)
            }
            Effect::TempHp(temp_hp) => {
                let mut temp_hp = temp_hp.clone();
                temp_hp.dice = ExprValue::Text(dice.to_string());
                Effect::TempHp(temp_hp)
            }
            Effect::Damage(damage) => {
                let mut damage = damage.clone();
                damage.dice = ExprValue::Text(dice.to_string());
                Effect::Damage(damage)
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
        match phase {
            ZoneTurnPhase::Start => {
                if zone_spec.triggers.on_turn_start.is_empty() {
                    continue;
                }
                let members = zone_members_by_id(state, &zone_id, log)?;
                if members.contains(&actor) && mark_fired_if_new(state, &zone_id, actor) {
                    apply_zone_turn_effects(
                        state,
                        actor,
                        &zone,
                        &ability,
                        &zone_spec.triggers.on_turn_start,
                        rng,
                        log,
                    )?;
                }
            }
            ZoneTurnPhase::End => {
                // `on_turn_end_side` settles after the ordinary `on_turn_end`
                // (DEC-B2-25). Both share the same `fired` key (DEC-B2-26).
                if !zone_spec.triggers.on_turn_end.is_empty() {
                    let members = zone_members_by_id(state, &zone_id, log)?;
                    if members.contains(&actor) && mark_fired_if_new(state, &zone_id, actor) {
                        apply_zone_turn_effects(
                            state,
                            actor,
                            &zone,
                            &ability,
                            &zone_spec.triggers.on_turn_end,
                            rng,
                            log,
                        )?;
                    }
                }
                if let Some(side_trigger) = &zone_spec.triggers.on_turn_end_side {
                    if !side_trigger.effects.is_empty() {
                        let members = wall_side_band_members(state, &zone, side_trigger.within_ft)?;
                        if members.contains(&actor) && mark_fired_if_new(state, &zone_id, actor) {
                            apply_zone_turn_effects(
                                state,
                                actor,
                                &zone,
                                &ability,
                                &side_trigger.effects,
                                rng,
                                log,
                            )?;
                        }
                    }
                }
            }
        }
    }

    Ok(())
}

/// Applies one zone turn-trigger list to `actor`.
fn apply_zone_turn_effects(
    state: &mut EncounterState,
    actor: usize,
    zone: &ActiveZone,
    ability: &Ability,
    trigger_effects: &[Effect],
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let scaled = scale_zone_effects(ability, zone.cast_level, trigger_effects);
    let source_actor = zone
        .source
        .as_deref()
        .and_then(|name| state.find_index(name).ok())
        .unwrap_or(actor);
    let mut effect_source = EffectSource::from_ability(ability, &BTreeMap::new());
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
    let _ = apply_zone_effects_and_drain_pool(state, &zone.id, &context, &scaled, rng, log)?;
    Ok(())
}

/// Applies `effects` for `zone_id`, subtracts any HP lost by `context.target`
/// from `damage_pool_remaining`, and removes the zone when the pool reaches 0.
/// Returns `true` if the zone was removed due to pool exhaustion.
fn apply_zone_effects_and_drain_pool(
    state: &mut EncounterState,
    zone_id: &str,
    context: &EffectContext,
    effects: &[Effect],
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<bool> {
    let hp_before = context.target.map(|idx| state.combatants[idx].hp);
    apply_effects(state, context, effects, rng, log)?;
    let dealt = match (hp_before, context.target) {
        (Some(before), Some(idx)) => (before - state.combatants[idx].hp).max(0),
        _ => 0,
    };
    if dealt <= 0 {
        return Ok(false);
    }
    let exhausted = if let Some(zone) = state.zones.iter_mut().find(|z| z.id == zone_id) {
        if let Some(remaining) = zone.damage_pool_remaining.as_mut() {
            *remaining = (*remaining - dealt).max(0);
            *remaining == 0
        } else {
            false
        }
    } else {
        false
    };
    if exhausted {
        let _ = remove_zone(state, zone_id, "damage pool exhausted", log)?;
        return Ok(true);
    }
    Ok(false)
}

/// Whether `target_idx` is excluded because `zone` is `hostile_only` and
/// `target_idx` shares the same side as the zone's caster.
fn is_hostile_excluded(state: &EncounterState, zone: &ActiveZone, target_idx: usize) -> bool {
    let hostile_only = state
        .content
        .abilities
        .get(&zone.ability)
        .and_then(|ability| ability.zone.as_ref())
        .is_some_and(|spec| spec.hostile_only);
    if !hostile_only {
        return false;
    }
    let Some(source_name) = zone.source.as_deref() else {
        return false;
    };
    let Ok(source_idx) = state.find_index(source_name) else {
        return false;
    };
    state.combatants[source_idx].side == state.combatants[target_idx].side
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
        Effect::Heal(heal) => heal.dice.is_some(),
        Effect::TempHp(_) => true,
        // A bare top-level damage (e.g. Wall of Fire's chosen-side tick) is a
        // main instance too (Z-23).
        Effect::Damage(_) => true,
        _ => false,
    })
}

pub(super) fn scale_zone_effects(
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

/// Number of zones covering `position` that are harmful to `mover` (DEC-B2-19).
///
/// A zone is harmful when a trigger list carries `damage` / `save` /
/// `apply_condition` / `forced_move`, or when it is tagged `speed_halved` /
/// `difficult_terrain`. Zones `mover` is immune to do not count. Used only as a
/// tie-break by the AI; with no zones every position scores 0.
pub(crate) fn zone_threat_at(state: &EncounterState, position: &Position, mover: usize) -> u32 {
    let name = &state.combatants[mover].name;
    let z_ft = combatant_z_ft(state, mover);
    let mut threat = 0;
    for zone in &state.zones {
        if is_immune(zone, name)
            || is_hostile_excluded(state, zone, mover)
            || !zone_is_harmful(state, zone)
        {
            continue;
        }
        if position_in_zone_with_origin(state, zone, position, z_ft, Some(mover), None)
            .unwrap_or(false)
        {
            threat += 1;
        }
    }
    threat
}

fn zone_is_harmful(state: &EncounterState, zone: &ActiveZone) -> bool {
    if zone
        .tags
        .iter()
        .any(|tag| matches!(tag, ZoneTag::SpeedHalved | ZoneTag::DifficultTerrain))
    {
        return true;
    }
    let Some(spec) = state
        .content
        .abilities
        .get(&zone.ability)
        .and_then(|ability| ability.zone.as_ref())
    else {
        return false;
    };
    let harmful = |effects: &[Effect]| effects.iter().any(is_harmful_effect);
    harmful(&spec.triggers.on_appear)
        || harmful(&spec.triggers.on_enter)
        || spec
            .triggers
            .on_move
            .as_ref()
            .is_some_and(|on_move| harmful(&on_move.effects))
        || harmful(&spec.triggers.on_turn_start)
        || harmful(&spec.triggers.on_turn_end)
}

fn is_harmful_effect(effect: &Effect) -> bool {
    matches!(
        effect,
        Effect::Damage(_) | Effect::Save(_) | Effect::ApplyCondition(_) | Effect::ForcedMove(_)
    )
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
fn wall_cells(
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
fn sweep_zone_origin(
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
fn wall_side_band_members(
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
pub(super) fn fire_move(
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
pub(super) fn difficult_zone_cells(state: &EncounterState, grid: &GridMap) -> BTreeSet<(i32, i32)> {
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
pub(super) fn blocking_zone_cells(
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
pub(super) fn position_is_zone_difficult(state: &EncounterState, pos: &Position) -> bool {
    state.zones.iter().any(|zone| {
        zone.tags.contains(&ZoneTag::DifficultTerrain)
            && position_in_zone_with_origin(state, zone, pos, 0, None, None).unwrap_or(false)
    })
}

/// Whether combatant `index` is currently inside a non-immune `SpeedHalved` zone.
pub(super) fn in_speed_halved_zone(state: &EncounterState, index: usize) -> bool {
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

fn combatant_z_ft(state: &EncounterState, index: usize) -> i32 {
    state.combatants[index]
        .pose
        .map(|pose| pose.cell.z)
        .unwrap_or_else(|| state.combatants[index].vertical_state().altitude_ft)
}

fn zone_grid_cells(state: &EncounterState, zone: &ActiveZone) -> Result<BTreeSet<(i32, i32)>> {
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

pub(super) fn position_in_zone_with_origin(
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
