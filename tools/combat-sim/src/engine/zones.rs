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
        ZoneTag::MagicalDarkness => "magical darkness",
        ZoneTag::Silenced => "silenced",
        ZoneTag::BrightLight => "bright light",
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
    let base_level = ability
        .spell
        .as_ref()
        .map(|spell| u32::from(spell.level))
        .or_else(|| ability.slot_level.and_then(|l| u32::try_from(l).ok()))
        .unwrap_or(0);
    let extra_radius_ft = cast_level
        .and_then(|slot| slot.checked_sub(base_level))
        .filter(|&delta| delta > 0)
        .and_then(|delta| {
            ability
                .spell
                .as_ref()
                .and_then(|s| s.upcast.as_ref())
                .and_then(|u| u.extra_radius_ft_per_level)
                .map(|per| per.saturating_mul(delta as i32))
        })
        .unwrap_or(0);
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
            size_ft: zone_spec.area.radius.saturating_add(extra_radius_ft),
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

    let created_zone = zone.clone();
    state.zones.push(zone);
    if zone_options.unanchored {
        log.log(format_args!(
            "ZONE CREATED: {id} ({}) (unanchored: collapses at the start of {caster_name}'s next turn)",
            ability.id
        ));
    } else {
        log.log(format_args!("ZONE CREATED: {id} ({})", ability.id));
    }

    // BrightLight zones (e.g. Daylight) dispel overlapping MagicalDarkness zones
    // created by spells of 3rd level or lower.
    if created_zone.tags.contains(&ZoneTag::BrightLight) {
        let dispelled_ids: Vec<String> = state
            .zones
            .iter()
            .filter(|existing| {
                existing.id != id
                    && existing.tags.contains(&ZoneTag::MagicalDarkness)
                    && existing.cast_level.unwrap_or(2) <= 3
                    && geometry::zones_overlap(state, &created_zone, existing)
            })
            .map(|existing| existing.id.clone())
            .collect();
        for dark_id in dispelled_ids {
            remove_zone_with_rng(state, &dark_id, "dispelled by bright light", rng, log)?;
        }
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

mod geometry;
mod triggers;

pub(super) use geometry::{
    blocking_zone_cells, combatant_in_silenced_zone, difficult_zone_cells, fire_move,
    in_speed_halved_zone, position_in_zone_with_origin, position_is_zone_difficult,
    zone_grid_cells,
};
use geometry::{combatant_z_ft, sweep_zone_origin, wall_side_band_members, zone_members_by_id};
pub(crate) use geometry::{spell_blocked_by_barrier, teleport_blocked_cells};
pub(crate) use triggers::zone_threat_at;
pub use triggers::{
    apply_escape_zone, apply_move_zone, plan_escape_zone, plan_move_zone, EscapePlan, MovePlan,
};
use triggers::{
    apply_zone_effects_and_drain_pool, expire_reason, fire_turn_phase, is_hostile_excluded,
    is_immune, mark_fired_if_new, next_zone_id, zone_has_on_leave, ZoneTurnPhase,
};
pub(super) use triggers::{
    fire_on_leave, replace_all_main_dice, scale_zone_effects, zone_has_scalable_main_dice,
};
