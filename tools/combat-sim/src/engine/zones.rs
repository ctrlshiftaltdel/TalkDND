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
    exempt: &[String],
    unanchored: bool,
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
    // DEC-B2-17: an unanchored zone collapses at the start of the caster's
    // next turn, overriding the declared duration.
    let remaining_rounds = if unanchored {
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
        side: zone_spec.side,
        anchored: !unanchored,
        immune: exempt.to_vec(),
        manual: ability.manual.clone(),
    };

    state.zones.push(zone);
    if unanchored {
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
    // DEC-B2-18: collect first, then remove. `remove_zone` may change
    // `state.zones` through `break_concentration`.
    for (id, reason) in expired {
        if let Err(error) = remove_zone(state, &id, &reason, log) {
            log.log(format_args!("ZONE TRIGGER ERROR: {error}"));
        }
    }
}

/// Decrements `remaining_rounds` for sourceless zones (or zones whose caster is
/// absent/dead/dormant) when the round advances.
pub(super) fn expire_sourceless_zones(state: &mut EncounterState, log: &mut dyn LogSink) {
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
    // DEC-B2-18: collect first, then remove (see `expire_caster_zones`).
    for (id, reason) in expired {
        if let Err(error) = remove_zone(state, &id, &reason, log) {
            log.log(format_args!("ZONE TRIGGER ERROR: {error}"));
        }
    }
}

/// Removes all concentration zones belonging to `caster_name`.
pub(super) fn end_concentration_zones(
    state: &mut EncounterState,
    caster_name: &str,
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
        let Some(zone) = state.zones.iter().find(|zone| zone.id == id).cloned() else {
            continue;
        };
        if zone_has_on_leave(state, &zone) {
            match zone_members_by_id(state, &id, log) {
                Ok(members) => {
                    for member in members {
                        if let Err(error) = fire_on_leave(state, &zone, member, log) {
                            log.log(format_args!("ZONE TRIGGER ERROR: {error}"));
                        }
                    }
                }
                Err(error) => log.log(format_args!("ZONE TRIGGER ERROR: {error}")),
            }
        }
        let Some(index) = state.zones.iter().position(|zone| zone.id == id) else {
            continue;
        };
        let removed = state.zones.remove(index);
        log.log(format_args!(
            "ZONE EXPIRED: {} ({}) (concentration ended)",
            removed.id, removed.ability
        ));
    }
}

/// DEC-B2-18: unified removal entry. Fires `on_leave` for current members,
/// removes the zone, writes `ZONE EXPIRED: {id} ({ability}) ({reason})`, and
/// ends the source's concentration when this zone backed it.
pub fn remove_zone(
    state: &mut EncounterState,
    id: &str,
    reason: &str,
    log: &mut dyn LogSink,
) -> Result<bool> {
    let Some(zone) = state.zones.iter().find(|zone| zone.id == id).cloned() else {
        return Ok(false);
    };
    // Membership judgement or a member's `on_leave` can fail; a trigger error is
    // logged and never blocks the removal (matching `end_concentration_zones`).
    if zone_has_on_leave(state, &zone) {
        match zone_members_by_id(state, id, log) {
            Ok(members) => {
                for member in members {
                    if let Err(error) = fire_on_leave(state, &zone, member, log) {
                        log.log(format_args!("ZONE TRIGGER ERROR: {error}"));
                    }
                }
            }
            Err(error) => log.log(format_args!("ZONE TRIGGER ERROR: {error}")),
        }
    }
    let Some(index) = state.zones.iter().position(|zone| zone.id == id) else {
        return Ok(false);
    };
    let removed = state.zones.remove(index);
    log.log(format_args!(
        "ZONE EXPIRED: {} ({}) ({reason})",
        removed.id, removed.ability
    ));
    if removed.concentration {
        if let Some(source_name) = removed.source.clone() {
            if let Ok(source_idx) = state.find_index(&source_name) {
                let caster_name = state.combatants[source_idx].name.clone();
                let focus = state
                    .concentration
                    .get(&caster_name)
                    .and_then(|focus| focus.ability.as_deref());
                if focus == Some(removed.ability.as_str()) {
                    concentration::break_concentration(state, source_idx, log);
                }
            }
        }
    }
    Ok(true)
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
    Ok(EscapePlan {
        zone_id: zone.id.clone(),
        zone_ability: zone.ability.clone(),
        creature_index,
        creature_name: creature,
        activation: escape.activation,
        condition: escape.condition,
        skill: escape.skill,
        escape_ability: escape.ability,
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
        if is_immune(zone, name) || !zone_is_harmful(state, zone) {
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
    let origin_z_ft = origin_pose.cell.z;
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
                let body_z_ft = body.pose.cell.z;
                if body_z_ft < origin_z_ft || body_z_ft >= origin_z_ft + height_ft {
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
                .map(|body| body.pose.cell.z)
                .unwrap_or(0);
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
            apply_effects(state, &context, &scaled, rng, log)?;
        }
        // DEC-B2-15: a creature swept out of the zone leaves it. `on_leave` is
        // not bound by `fired`, and it is not gated on `enter_on_moved_into`.
        if was_in && !now_in {
            fire_on_leave(state, zone, other, log)?;
        }
    }
    Ok(())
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
        if is_immune(&zone, &mover_name) {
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
            apply_effects(state, &context, &scaled, rng, log)?;
        }

        // F2: a lethal/displacing `on_enter` expires `was_in` / `now_in` and
        // the whole step (including later zones and the speed section).
        if move_subject_lost(state, mover, new_pos) {
            return Ok(());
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
                        apply_effects(state, &context, &scaled, rng, log)?;
                        // S-b: a lethal tick (or one that moves the subject)
                        // ends the remaining per-foot settlements. The unused
                        // remainder stays in the accumulator.
                        if move_subject_lost(state, mover, new_pos) {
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
        ZoneGeometry::Wall {
            length_ft, ring, ..
        } => {
            let cell_size_ft = 5;
            if *ring {
                let radius_ft = (length_ft / 2).max(cell_size_ft);
                let min_r = (radius_ft - cell_size_ft).max(0);
                let max_r = radius_ft;
                let max_cells = max_r / cell_size_ft + 1;
                let mut cells = BTreeSet::new();
                for dy in -max_cells..=max_cells {
                    for dx in -max_cells..=max_cells {
                        let dist = dx.abs().max(dy.abs()) * cell_size_ft;
                        if dist >= min_r && dist <= max_r {
                            cells.insert((origin_pose.cell.x + dx, origin_pose.cell.y + dy));
                        }
                    }
                }
                return Ok(cells);
            }
            let spec = AreaSpecV1 {
                shape: AreaShape::Line,
                size_ft: *length_ft,
                width_ft: Some(cell_size_ft),
            };
            let area = crate::space::area_cells(&spec, &origin_pose, &profile)
                .map_err(|error| anyhow!("zone grid wall: {error}"))?;
            Ok(area.cells.iter().map(|cell| (cell.x, cell.y)).collect())
        }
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
            ring,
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
            let cell_size_ft = 5;
            let origin_pose = spatial_pose_for_position(state, &origin_pos, origin_creature)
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
            if *ring {
                let radius_ft = (length_ft / 2).max(cell_size_ft);
                let min_r = (radius_ft - cell_size_ft).max(0);
                let max_r = radius_ft;
                let dx = (*x - origin_pose.cell.x).abs() * cell_size_ft;
                let dy = (*y - origin_pose.cell.y).abs() * cell_size_ft;
                let dist = dx.max(dy);
                return Ok(dist >= min_r && dist <= max_r);
            }
            let mut pose = origin_pose;
            if origin_facing.is_some() {
                pose.facing = origin_facing;
            }
            let profile = state.effective_spatial_profile();
            let spec = AreaSpecV1 {
                shape: AreaShape::Line,
                size_ft: *length_ft,
                width_ft: Some(cell_size_ft),
            };
            let area = crate::space::area_cells(&spec, &pose, &profile)
                .map_err(|error| anyhow!("wall line: {error}"))?;
            Ok(area.cells.iter().any(|cell| cell.x == *x && cell.y == *y))
        }
    }
}
