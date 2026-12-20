//! Phase L3.3: Shapechange (`FormOverlay`), concentration-linked template summons,
//! mounted combat, dynamic attached light sources, underwater combat helpers,
//! 2024 free weapon swap, and optional encumbrance (`OptionalRule::Encumbrance`).
//!
//! Strictly data-driven and campaign-agnostic (zero hardcoded campaign/condition names).

use super::*;
use crate::content::schema::{AbilityName, Creature, Light};
use crate::state::{
    AttachedLight, ConcentrationState, DismissedCombatant, FormMode, FormOverlay, MountLink,
};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Shapechange (`FormOverlay`: Wild Shape / Polymorph)
// ---------------------------------------------------------------------------

/// Applies a creature form overlay to `who`.
///
/// - 2014: replaces creature stats and HP pool with the target form; dropping to
///   0 HP automatically reverts and carries overflow damage to base HP.
/// - 2024: keeps base HP/max HP and concentration; swaps physical attacks/speeds
///   and grants form HP (or `temp_hp_override`) as temporary HP.
pub fn apply_form(
    state: &mut EncounterState,
    who: &str,
    creature_id: &str,
    mode: FormMode,
    temp_hp_override: Option<i32>,
    log: &mut dyn LogSink,
) -> Result<()> {
    let idx = state.find_index(who).map_err(|e| anyhow!(e.to_string()))?;
    if state.combatants[idx].is_dead() {
        bail!(
            "{} is dead and cannot transform",
            state.combatants[idx].name
        );
    }
    if state.combatants[idx].form.is_some() {
        bail!(
            "{} is already in an active form; revert first before applying a new form",
            state.combatants[idx].name
        );
    }
    let form_template = state
        .content
        .creatures
        .get(creature_id)
        .cloned()
        .ok_or_else(|| anyhow!("unknown creature `{creature_id}` in content registry"))?;

    let edition = state.content.ruleset.clone();
    let keep_base_hp = edition == "2024";
    let base_creature = Arc::clone(&state.combatants[idx].creature);
    let base_hp = state.combatants[idx].hp;
    let base_max_hp = state.combatants[idx].max_hp;
    let form_hp = form_template.max_hp().max(1);

    let mut merged = form_template.clone();
    merged.id = base_creature.id.clone();
    merged.name = base_creature.name.clone();
    merged.kind = base_creature.kind;
    if keep_base_hp {
        // 2024 Wild Shape / Polymorph preserves mental scores, proficiencies & class features.
        merged.features = base_creature.features.clone();
        merged.resources = base_creature.resources.clone();
        merged.spellcasting = base_creature.spellcasting.clone();
    }

    state.combatants[idx].form = Some(FormOverlay {
        mode,
        form_id: creature_id.to_string(),
        edition: edition.clone(),
        base_creature,
        base_hp,
        base_max_hp,
        keep_base_hp,
    });
    state.combatants[idx].creature = Arc::new(merged);
    state.combatants[idx].speed_left = form_template.speed().walk.max(0);

    let name = state.combatants[idx].name.clone();
    if keep_base_hp {
        let granted = temp_hp_override.unwrap_or(form_hp).max(0);
        if granted > state.combatants[idx].temp_hp {
            state.combatants[idx].temp_hp = granted;
        }
        if log.enabled() {
            log.log(format_args!(
                "FORM APPLIED: {name} transforms into `{creature_id}` ({mode:?}, 2024: base HP {base_hp}/{base_max_hp} kept, +{granted} temp HP)"
            ));
        }
    } else {
        state.combatants[idx].max_hp = form_hp;
        state.combatants[idx].hp = form_hp;
        if log.enabled() {
            log.log(format_args!(
                "FORM APPLIED: {name} transforms into `{creature_id}` ({mode:?}, 2014: form HP {form_hp}/{form_hp}, base HP {base_hp}/{base_max_hp} stored)"
            ));
        }
    }
    Ok(())
}

/// Reverts an active [`FormOverlay`] back to the base creature.
pub fn revert_form(
    state: &mut EncounterState,
    who: &str,
    reason: &str,
    log: &mut dyn LogSink,
) -> Result<()> {
    let idx = state.find_index(who).map_err(|e| anyhow!(e.to_string()))?;
    if state.combatants[idx].form.is_none() {
        bail!(
            "{} has no active form overlay to revert",
            state.combatants[idx].name
        );
    }
    revert_form_index(state, idx, 0, reason, log);
    Ok(())
}

/// Internal revert helper called by `damage.rs` and `revert_form`.
/// Returns `true` if a 2014 form absorbed the drop and left the base form at `> 0` HP.
pub(super) fn revert_form_index(
    state: &mut EncounterState,
    idx: usize,
    overflow_damage: i32,
    reason: &str,
    log: &mut dyn LogSink,
) -> bool {
    let Some(overlay) = state.combatants[idx].form.take() else {
        return false;
    };
    let name = state.combatants[idx].name.clone();
    state.combatants[idx].creature = overlay.base_creature;
    if overlay.keep_base_hp {
        // 2024: base HP was already tracked directly.
        if log.enabled() {
            log.log(format_args!(
                "FORM REVERTED: {name} leaves `{}` ({reason}; HP {}/{})",
                overlay.form_id, state.combatants[idx].hp, state.combatants[idx].max_hp
            ));
        }
        state.combatants[idx].hp > 0
    } else {
        state.combatants[idx].max_hp = overlay.base_max_hp;
        let overflow = overflow_damage.max(0);
        let next_hp = (overlay.base_hp - overflow).max(0);
        state.combatants[idx].hp = next_hp;
        if log.enabled() {
            if overflow > 0 {
                log.log(format_args!(
                    "FORM REVERTED: {name} leaves `{}` ({reason}; {overflow} overflow damage -> base HP {next_hp}/{})",
                    overlay.form_id, overlay.base_max_hp
                ));
            } else {
                log.log(format_args!(
                    "FORM REVERTED: {name} leaves `{}` ({reason}; base HP {next_hp}/{})",
                    overlay.form_id, overlay.base_max_hp
                ));
            }
        }
        next_hp > 0
    }
}

// ---------------------------------------------------------------------------
// Concentration-linked template summons (`combat-sim summon`)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub fn summon_creature(
    state: &mut EncounterState,
    caster_name: &str,
    creature_id: &str,
    alias: Option<&str>,
    cast_level: Option<u32>,
    duration_rounds: Option<u32>,
    concentration_ability: Option<&str>,
    zone_override: Option<&str>,
    cell_override: Option<[i32; 2]>,
    log: &mut dyn LogSink,
) -> Result<String> {
    let caster_idx = state
        .find_index(caster_name)
        .map_err(|e| anyhow!(e.to_string()))?;
    if state.combatants[caster_idx].is_dead() || state.combatants[caster_idx].hp <= 0 {
        bail!(
            "{} cannot summon while at 0 HP or dead",
            state.combatants[caster_idx].name
        );
    }
    let template = state
        .content
        .creatures
        .get(creature_id)
        .cloned()
        .ok_or_else(|| anyhow!("unknown summon creature `{creature_id}` in content registry"))?;

    let mut scaled: Creature = template;
    if let Some(level) = cast_level {
        // Template scaling: +10 HP per level above 2 and +1 AC per 2 levels above 2.
        let extra_levels = level.saturating_sub(2) as i32;
        if extra_levels > 0 {
            if let Some(hp) = scaled.hp.as_mut() {
                *hp = hp.saturating_add(extra_levels * 10);
            }
            if let Some(ac) = scaled.ac.as_mut() {
                *ac = ac.saturating_add(extra_levels / 2);
            }
        }
    }

    let base_label = alias
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| scaled.display_name());
    let mut name = base_label.to_string();
    let mut seq = 2u32;
    while state
        .combatants
        .iter()
        .any(|c| c.name.eq_ignore_ascii_case(&name))
    {
        name = format!("{base_label} {seq}");
        seq += 1;
    }

    let caster_canonical = state.combatants[caster_idx].name.clone();
    let caster_side = state.combatants[caster_idx].side.clone();
    if zone_override.is_some() && cell_override.is_some() {
        bail!("choose either --cell or --zone");
    }
    let (zone, pos) = if let Some([x, y]) = cell_override {
        let space = state
            .space()
            .ok_or_else(|| anyhow!("--cell requires a grid"))?;
        if space.mode() != SceneMode::Grid {
            bail!("--cell requires a grid");
        }
        let occupied: BTreeSet<_> = spatial_bodies(state)
            .into_iter()
            .flat_map(|(_, body)| body.cells())
            .map(|cell| (cell.x, cell.y))
            .collect();
        let footprint = Footprint::for_size(scaled.size());
        for dy in 0..footprint.depth as i32 {
            for dx in 0..footprint.width as i32 {
                let (cx, cy) = (x.saturating_add(dx), y.saturating_add(dy));
                if !space.contains(&Position::cell(cx, cy)) || occupied.contains(&(cx, cy)) {
                    bail!("invalid or occupied summon cell ({cx},{cy})");
                }
            }
        }
        (format!("({x},{y})"), Position::Cell { x, y })
    } else if let Some(z) = zone_override {
        if !state
            .space()
            .is_some_and(|s| s.mode() == SceneMode::Zones && s.has_zone(z))
        {
            bail!("unknown summon zone or non-zone scene: {z}");
        }
        (
            z.to_string(),
            Position::Zone {
                zone: z.to_string(),
            },
        )
    } else {
        (
            state.combatants[caster_idx].zone.clone(),
            state.combatants[caster_idx].position(),
        )
    };

    let linked_conc = concentration_ability.map(str::to_string).or_else(|| {
        state
            .concentration
            .get(&caster_canonical)
            .and_then(|c| c.ability.clone())
    });

    if let Some(ability_id) = concentration_ability {
        // Register concentration on the caster if an explicit concentration ability was supplied.
        let existing_same = state
            .concentration
            .get(&caster_canonical)
            .and_then(|c| c.ability.as_deref())
            .is_some_and(|a| a.eq_ignore_ascii_case(ability_id));
        if !existing_same {
            break_concentration(state, caster_idx, log);
            state.concentration.insert(
                caster_canonical.clone(),
                ConcentrationState {
                    ability: Some(ability_id.to_string()),
                    round: state.round,
                    cast_level,
                    immune_targets: Vec::new(),
                },
            );
        }
    }

    let max_hp = scaled.max_hp().max(1);
    let walk = scaled.speed().walk.max(0);
    let carried_weight_lb = scaled.carried_weight_lb;
    let summon_state = CombatantState {
        creature: Arc::new(scaled),
        name: name.clone(),
        side: caster_side,
        max_hp,
        max_hp_reduction: 0,
        hp: max_hp,
        temp_hp: 0,
        zone,
        pos: Some(pos),
        pose: None,
        vertical: None,
        footprint: None,
        conditions: Vec::new(),
        exhaustion_level: 0,
        resources: BTreeMap::new(),
        death_saves: DeathSaves::default(),
        action_used: false,
        bonus_action_used: false,
        reaction_round: None,
        speed_left: walk,
        once_used: BTreeMap::new(),
        ai: None,
        initiative_total: state.combatants[caster_idx].initiative_total,
        dormant: false,
        opening_used: false,
        dead: false,
        knocked_out: false,
        ready: None,
        legendary_after_turn_token: None,
        extra_actions: 0,
        extra_action_exclude_tags: Vec::new(),
        extra_unarmed_strikes: 0,
        bonus_dice: Vec::new(),
        form: None,
        summoner_id: Some(caster_canonical.clone()),
        linked_concentration: linked_conc.clone(),
        summon_remaining_rounds: duration_rounds,
        mount: None,
        light_source: None,
        weapon_swapped: false,
        active_weapon: None,
        carried_weight_lb,
    };

    let new_idx = state.combatants.len();
    state.combatants.push(summon_state);
    if !state.initiative.is_empty() {
        if let Some(pos_in_init) = state.initiative.iter().position(|&i| i == caster_idx) {
            state.initiative.insert(pos_in_init + 1, new_idx);
            if pos_in_init < state.turn {
                state.turn += 1;
            }
        } else {
            state.initiative.push(new_idx);
        }
    }
    state.rebuild_caches();

    if log.enabled() {
        let conc_note = linked_conc
            .as_deref()
            .map(|a| format!(", concentration: {a}"))
            .unwrap_or_default();
        let dur_note = duration_rounds
            .map(|r| format!(", duration: {r}r"))
            .unwrap_or_default();
        log.log(format_args!(
            "SUMMONED: {caster_canonical} conjures `{name}` (HP {max_hp}{conc_note}{dur_note})"
        ));
    }
    Ok(name)
}

/// Removes all summons belonging to `caster_name` (optionally filtered by
/// `ability_filter`), compacting `combatants` and remapping `initiative` & `turn`.
pub(super) fn dismiss_summons_for(
    state: &mut EncounterState,
    caster_name: &str,
    ability_filter: Option<&str>,
    reason: &str,
    log: &mut dyn LogSink,
) -> usize {
    let mut remove_indices: Vec<usize> = Vec::new();
    for (idx, c) in state.combatants.iter().enumerate() {
        let matches_caster = c
            .summoner_id
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(caster_name));
        if !matches_caster {
            continue;
        }
        let matches_ability = match ability_filter {
            Some(ab) => c
                .linked_concentration
                .as_deref()
                .is_some_and(|linked| linked.eq_ignore_ascii_case(ab)),
            None => true,
        };
        if matches_ability {
            remove_indices.push(idx);
        }
    }
    if remove_indices.is_empty() {
        return 0;
    }
    remove_combatant_indices(state, &remove_indices, reason, log)
}

/// Decrements `summon_remaining_rounds` for summons belonging to `ended_combatant`
/// and dismisses any that reach 0.
pub(super) fn tick_summon_durations(
    state: &mut EncounterState,
    ended_idx: usize,
    log: &mut dyn LogSink,
) {
    let Some(caster_name) = state.combatants.get(ended_idx).map(|c| c.name.clone()) else {
        return;
    };
    let mut expired = Vec::new();
    for (idx, c) in state.combatants.iter_mut().enumerate() {
        if c.summoner_id
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(&caster_name))
        {
            if let Some(rem) = c.summon_remaining_rounds.as_mut() {
                if *rem <= 1 {
                    *rem = 0;
                    expired.push(idx);
                } else {
                    *rem -= 1;
                }
            }
        }
    }
    if !expired.is_empty() {
        remove_combatant_indices(state, &expired, "summon duration expired", log);
    }
}

fn remove_combatant_indices(
    state: &mut EncounterState,
    remove_indices: &[usize],
    reason: &str,
    log: &mut dyn LogSink,
) -> usize {
    let remove_set: std::collections::BTreeSet<usize> = remove_indices.iter().copied().collect();
    let removed_names: Vec<String> = remove_set
        .iter()
        .filter_map(|&i| state.combatants.get(i).map(|c| c.name.clone()))
        .collect();
    if removed_names.is_empty() {
        return 0;
    }

    let mut old_to_new: Vec<Option<usize>> = vec![None; state.combatants.len()];
    let mut new_combatants = Vec::with_capacity(state.combatants.len() - remove_set.len());
    for (old_idx, c) in state.combatants.drain(..).enumerate() {
        if !remove_set.contains(&old_idx) {
            let next_idx = new_combatants.len();
            old_to_new[old_idx] = Some(next_idx);
            new_combatants.push(c);
        } else if !state
            .removed_combatants
            .iter()
            .any(|existing| existing.name == c.name)
        {
            state.removed_combatants.push(DismissedCombatant {
                name: c.name,
                creature: c.creature,
            });
        }
    }
    state.combatants = new_combatants;
    let old_turn = state.turn;
    let mut new_init = Vec::with_capacity(state.initiative.len());
    let mut new_turn = 0usize;
    for (pos, &old_idx) in state.initiative.iter().enumerate() {
        if let Some(mapped) = old_to_new.get(old_idx).copied().flatten() {
            if pos < old_turn {
                new_turn += 1;
            }
            new_init.push(mapped);
        }
    }
    state.initiative = new_init;
    if state.initiative.is_empty() {
        state.turn = 0;
    } else {
        state.turn = new_turn.min(state.initiative.len() - 1);
    }
    for name in &removed_names {
        state.concentration.remove(name);
        if log.enabled() {
            log.log(format_args!("SUMMON DISMISSED: {name} ({reason})"));
        }
    }
    state.rebuild_caches();
    for index in 0..state.combatants.len() {
        let rider = &mut state.combatants[index];
        if rider.mount.as_ref().is_some_and(|link| {
            removed_names
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&link.mount_name))
        }) {
            rider.mount = None;
            let name = rider.name.clone();
            // Recheck the rider's own flight after reindexing. Dismissal has
            // no dice stream, so keep the origin for the existing fall command.
            if flight_check(state, &name).is_ok_and(|check| check.falls) {
                if let Some(vertical) = &mut state.combatants[index].vertical {
                    vertical.flight = FlightState::Falling;
                    log.log(format_args!("{name} loses mount support; resolve fall"));
                }
            }
        }
    }
    removed_names.len()
}

// ---------------------------------------------------------------------------
// Mounted combat (`combat-sim mount` / `dismount`)
// ---------------------------------------------------------------------------

pub fn mount_creature(
    state: &mut EncounterState,
    rider_name: &str,
    mount_name: &str,
    independent: bool,
    log: &mut dyn LogSink,
) -> Result<()> {
    let rider_idx = state
        .find_index(rider_name)
        .map_err(|e| anyhow!(e.to_string()))?;
    let mount_idx = state
        .find_index(mount_name)
        .map_err(|e| anyhow!(e.to_string()))?;
    if rider_idx == mount_idx {
        bail!("a combatant cannot mount itself");
    }
    if state.combatants[rider_idx].is_dead() || state.combatants[mount_idx].is_dead() {
        bail!("cannot mount when rider or mount is dead");
    }
    if state.combatants[rider_idx].mount.is_some() {
        bail!("{} is already mounted", state.combatants[rider_idx].name);
    }
    let rider = &state.combatants[rider_idx];
    let mount = &state.combatants[mount_idx];
    if rider.side != mount.side || rider.hp <= 0 || mount.hp <= 0 {
        bail!("mounting requires a willing ally and both creatures above 0 HP");
    }
    if mount.mount.is_some()
        || state.combatants.iter().any(|c| {
            c.mount.as_ref().is_some_and(|link| {
                link.mount_name.eq_ignore_ascii_case(&mount.name)
                    || link.mount_name.eq_ignore_ascii_case(&rider.name)
            })
        })
    {
        bail!("mount already in use");
    }
    let mount_pos = mount.position();
    let rider_pos = rider.position();
    let space = state
        .space()
        .ok_or_else(|| anyhow!("mounting requires a scene"))?;
    let cover = spatial_cover_result(state, rider_idx, mount_idx)
        .map(|result| result.degree)
        .unwrap_or_else(|| space.cover(&rider_pos, &mount_pos));
    if !spatial_can_reach(state, rider_idx, mount_idx, 5)
        .unwrap_or_else(|| space.can_reach(&rider_pos, &mount_pos, 5))
        || cover == Cover::Total
    {
        bail!("mount must be reachable within 5 feet");
    }
    let mount_canonical = state.combatants[mount_idx].name.clone();
    let rider_canonical = state.combatants[rider_idx].name.clone();

    state.combatants[rider_idx].mount = Some(MountLink {
        mount_name: mount_canonical.clone(),
        controlled: !independent,
    });
    state.sync_riders(mount_idx);

    if log.enabled() {
        let mode = if independent {
            "independent"
        } else {
            "controlled (shared position; Dash/Disengage/Dodge only)"
        };
        log.log(format_args!(
            "MOUNTED: {rider_canonical} mounts {mount_canonical} ({mode})"
        ));
    }
    Ok(())
}

pub fn dismount_creature(
    state: &mut EncounterState,
    rider_name: &str,
    forced: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let rider_idx = state
        .find_index(rider_name)
        .map_err(|e| anyhow!(e.to_string()))?;
    let Some(link) = state.combatants[rider_idx].mount.take() else {
        bail!("{} is not mounted", state.combatants[rider_idx].name);
    };
    let rider_canonical = state.combatants[rider_idx].name.clone();
    if forced {
        let dex_bonus = state.combatants[rider_idx].save_bonus(AbilityName::Dex);
        let roll = roll_d20(
            state,
            rider_idx,
            dex_bonus,
            RollMode::Normal,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            rng,
        );
        if roll.total < 10 {
            if let Some(cond_id) = state
                .content
                .rules
                .combat_actions
                .as_ref()
                .and_then(|a| a.shove.as_ref())
                .and_then(|s| s.prone_condition.clone())
            {
                let _ = apply_condition_internal(
                    state,
                    rider_idx,
                    &cond_id,
                    None,
                    None,
                    None,
                    None,
                    None,
                    Vec::new(),
                    None,
                    None,
                    false,
                    rng,
                    log,
                );
            }
            if log.enabled() {
                log.log(format_args!(
                    "DISMOUNTED (forced): {rider_canonical} dismounts {} and fails DEX DC 10 ({})",
                    link.mount_name,
                    roll.text()
                ));
            }
        } else if log.enabled() {
            log.log(format_args!(
                "DISMOUNTED (forced): {rider_canonical} dismounts {} and passes DEX DC 10 ({}) landing on feet",
                link.mount_name,
                roll.text()
            ));
        }
    } else if log.enabled() {
        log.log(format_args!(
            "DISMOUNTED: {rider_canonical} dismounts {}",
            link.mount_name
        ));
    }
    // The mount no longer supports the rider. Use the normal flight rules
    // (including natural flight and hover) before allowing further movement.
    maybe_fall_after_condition(state, rider_idx, rng, log)?;
    Ok(())
}

/// A forced move or teleport targets one creature. A moved mount carries
/// its riders, but a displaced rider cannot drag the mount or keep its lift.
pub(super) fn after_displacement(
    state: &mut EncounterState,
    index: usize,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    if state.combatants[index].mount.take().is_some() {
        maybe_fall_after_condition(state, index, rng, log)?;
    } else {
        state.sync_riders(index);
    }
    Ok(())
}

/// Horizontal movement initiated by a controlled rider moves the mount;
/// the mount remains authoritative for altitude and flight.
pub(super) fn sync_mounted_position(state: &mut EncounterState, moved_idx: usize) {
    let moved = &state.combatants[moved_idx];
    let controlled = moved
        .mount
        .as_ref()
        .filter(|link| link.controlled)
        .and_then(|link| {
            state
                .combatants
                .iter()
                .position(|c| c.name.eq_ignore_ascii_case(&link.mount_name))
        });
    if let Some(mount) = controlled {
        let pos = moved.pos.clone();
        let zone = moved.zone.clone();
        let cell = moved.pose.map(|p| p.cell);
        let target = &mut state.combatants[mount];
        target.pos = pos;
        target.zone = zone;
        if let (Some(pose), Some(cell)) = (&mut target.pose, cell) {
            pose.cell = cell;
        }
        state.sync_riders(mount);
    } else {
        state.sync_riders(moved_idx);
    }
}

// ---------------------------------------------------------------------------
// Dynamic attached light sources (`combat-sim light`)
// ---------------------------------------------------------------------------

pub fn set_light_source(
    state: &mut EncounterState,
    who: &str,
    bright_ft: i32,
    dim_ft: i32,
    label: Option<&str>,
    off: bool,
    log: &mut dyn LogSink,
) -> Result<()> {
    let idx = state.find_index(who).map_err(|e| anyhow!(e.to_string()))?;
    let name = state.combatants[idx].name.clone();
    if off {
        state.combatants[idx].light_source = None;
        if log.enabled() {
            log.log(format_args!("LIGHT OFF: {name} extinguishes carried light"));
        }
        return Ok(());
    }
    if bright_ft < 0 || dim_ft < 0 || (bright_ft == 0 && dim_ft == 0) {
        bail!("light source requires non-negative bright/dim radii with at least one > 0");
    }
    let tag = label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("light")
        .to_string();
    state.combatants[idx].light_source = Some(AttachedLight {
        label: tag.clone(),
        bright_ft,
        dim_ft,
    });
    if log.enabled() {
        log.log(format_args!(
            "LIGHT ON: {name} carries `{tag}` ({bright_ft} ft bright / +{dim_ft} ft dim)"
        ));
    }
    Ok(())
}

/// Computes effective illumination at `at`, combining static scene light with
/// all active combatant-carried [`AttachedLight`] sources.
pub fn effective_light_at(state: &EncounterState, at: &Position) -> Light {
    let Some(space) = state.space() else {
        return Light::Bright;
    };
    let mut best = space.light_at(at);
    if best == Light::Bright {
        return best;
    }
    for c in &state.combatants {
        if c.is_dead() || c.dormant {
            continue;
        }
        let Some(light) = &c.light_source else {
            continue;
        };
        let carrier_pos = c.position_ref();
        let Some(dist) = space.distance(carrier_pos.as_ref(), at) else {
            continue;
        };
        if dist <= light.bright_ft {
            return Light::Bright;
        }
        if dist <= light.bright_ft.saturating_add(light.dim_ft) {
            best = Light::Dim;
        }
    }
    best
}

// ---------------------------------------------------------------------------
// 2024 Free Weapon Swap (`combat-sim swap`)
// ---------------------------------------------------------------------------

pub fn swap_weapon(
    state: &mut EncounterState,
    who: &str,
    weapon_query: &str,
    log: &mut dyn LogSink,
) -> Result<()> {
    let idx = state.find_index(who).map_err(|e| anyhow!(e.to_string()))?;
    if state.combatants[idx].is_dead() {
        bail!(
            "{} is dead and cannot swap weapons",
            state.combatants[idx].name
        );
    }
    let weapon_id = state.combatants[idx].find_attack(weapon_query)?.id.clone();
    if state.combatants[idx].weapon_swapped {
        bail!(
            "{} already used their free weapon swap for this {}",
            state.combatants[idx].name,
            if state.content.ruleset == "2024" {
                "attack"
            } else {
                "turn"
            }
        );
    }
    state.combatants[idx].weapon_swapped = true;
    state.combatants[idx].active_weapon = Some(weapon_id.clone());
    let name = state.combatants[idx].name.clone();
    if log.enabled() {
        log.log(format_args!(
            "WEAPON SWAPPED: {name} switches active weapon to `{weapon_id}` ({})",
            if state.content.ruleset == "2024" {
                "2024 free draw/stow per attack"
            } else {
                "2014 free object interaction"
            }
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Underwater combat & optional Encumbrance helpers
// ---------------------------------------------------------------------------

pub fn has_swim_speed(combatant: &CombatantState) -> bool {
    combatant.creature.speed().swim > 0
        || combatant
            .tags()
            .iter()
            .any(|t| t.eq_ignore_ascii_case("aquatic") || t.eq_ignore_ascii_case("amphibious"))
}

/// Returns `true` when an underwater attack suffers disadvantage:
/// attacker has no swim speed and the weapon is not an underwater-exempt weapon.
pub(super) fn underwater_attack_disadvantage(
    state: &EncounterState,
    attacker: usize,
    profile: &AttackProfile,
    is_melee: bool,
) -> bool {
    if !state.is_underwater() || has_swim_speed(&state.combatants[attacker]) {
        return false;
    }
    if profile.tags.iter().any(|t| t.eq_ignore_ascii_case("spell")) {
        return false;
    }
    let id = profile.name.to_ascii_lowercase();
    let is_piercing = profile
        .damage
        .iter()
        .any(|d| d.damage_type.as_str().eq_ignore_ascii_case("piercing"));
    if is_melee {
        let exempt = ["dagger", "javelin", "shortsword", "spear", "trident"]
            .iter()
            .any(|w| id.contains(w));
        !(exempt || (is_piercing && id.contains("bite")))
    } else {
        let exempt = ["crossbow", "net", "javelin", "spear", "trident", "dart"]
            .iter()
            .any(|w| id.contains(w));
        !exempt
    }
}

/// Optional Encumbrance rule (`STR * 15` lbs max carry capacity; off by default).
/// Variant encumbrance applies strictly above 5 and 10 pounds per STR point.
pub fn encumbrance_speed_penalty(state: &EncounterState, idx: usize) -> i32 {
    if !state.encounter_options.encumbrance {
        return 0;
    }
    let Some(weight) = state.combatants[idx].carried_weight_lb else {
        return 0;
    };
    let str_score = state.combatants[idx]
        .creature
        .abilities
        .as_ref()
        .and_then(|a| a.get("str"))
        .copied()
        .unwrap_or(10) as f64;
    if weight > str_score * 10.0 {
        20
    } else if weight > str_score * 5.0 {
        10
    } else {
        0
    }
}

pub(super) fn heavy_encumbrance(
    state: &EncounterState,
    idx: usize,
    ability: Option<AbilityName>,
) -> bool {
    matches!(
        ability,
        Some(AbilityName::Str | AbilityName::Dex | AbilityName::Con)
    ) && encumbrance_speed_penalty(state, idx) == 20
}
