use super::*;

// ---------------------------------------------------------------------------
// Status helpers
// ---------------------------------------------------------------------------

/// Armour class including active condition modifiers (but no cover bonus).
pub fn armor_class(state: &EncounterState, index: usize) -> i32 {
    effective_ac(state, index, None, &AttackFacts::default())
        .map(|(ac, _)| ac)
        .unwrap_or_else(|_| state.combatants[index].creature.ac())
}

pub fn status_lines(state: &EncounterState) -> Vec<String> {
    status_lines_for_view(state, false)
}

pub fn status_lines_for_view(state: &EncounterState, player_view: bool) -> Vec<String> {
    let mut lines = Vec::new();
    match state.current() {
        Some(combatant) => lines.push(format!("Round {} - {}'s turn", state.round, combatant.name)),
        None => lines.push(format!("Round {} - initiative not rolled", state.round)),
    }
    for index in status_order(state) {
        lines.push(combatant_status_line(
            state,
            index,
            state.current_index() == Some(index),
            player_view,
        ));
    }
    lines.extend(
        super::zone_status(state)
            .iter()
            .map(super::zone_status_line),
    );
    lines
}

pub fn status_order(state: &EncounterState) -> Vec<usize> {
    let mut order = Vec::new();
    for &index in &state.initiative {
        if index < state.combatants.len() && !order.contains(&index) {
            order.push(index);
        }
    }
    for index in 0..state.combatants.len() {
        if !order.contains(&index) {
            order.push(index);
        }
    }
    order
}

pub(super) fn combatant_status_line(
    state: &EncounterState,
    index: usize,
    current: bool,
    player_view: bool,
) -> String {
    let combatant = &state.combatants[index];
    let marker = if current { "> " } else { "  " };
    let initiative = combatant
        .initiative_total
        .map_or_else(|| "-".to_string(), |total| total.to_string());
    let max_hp = effective_max_hp(state, index);
    let hp = if combatant.temp_hp > 0 {
        format!("{}/{} (+{})", combatant.hp, max_hp, combatant.temp_hp)
    } else {
        format!("{}/{}", combatant.hp, max_hp)
    };
    // 0 HP has a visible consequence; do not make the `saves:` column the only
    // clue (monsters there show `-`). A non-lethal knockout is unconscious and
    // stable, not dead, so it keeps the `stable` word and never shows `dead`.
    let vital = if combatant.is_dead() {
        " dead"
    } else if combatant.hp <= 0 && combatant.knocked_out {
        " stable"
    } else if combatant.hp <= 0 && !combatant.makes_death_saves() {
        " dead"
    } else if combatant.is_dying() {
        " dying"
    } else if combatant.makes_death_saves() && combatant.hp <= 0 {
        " stable"
    } else {
        ""
    };
    let exhaustion_id = exhaustion_condition_id(state);
    let conditions = if combatant.conditions.is_empty() {
        "none".to_string()
    } else {
        combatant
            .conditions
            .iter()
            .map(|condition| {
                if condition.condition.eq_ignore_ascii_case(exhaustion_id) {
                    return format!(
                        "{}(level {})",
                        condition.condition, combatant.exhaustion_level
                    );
                }
                match &condition.duration {
                    Some(duration) => format!("{}({})", condition.condition, duration.describe()),
                    None => condition.condition.clone(),
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let resource_parts: Vec<String> = combatant
        .resources
        .iter()
        .filter_map(|(name, resource)| {
            if name == LEGENDARY_RESISTANCE_RESOURCE {
                if player_view {
                    None
                } else {
                    Some(format!("LR: {}/{}", resource.current, resource.max))
                }
            } else if name == LEGENDARY_ACTIONS_RESOURCE {
                if player_view {
                    None
                } else {
                    Some(format!("LA: {}/{}", resource.current, resource.max))
                }
            } else {
                Some(format!("{name} {}/{}", resource.current, resource.max))
            }
        })
        .collect();
    let resources = if resource_parts.is_empty() {
        "none".to_string()
    } else {
        resource_parts.join(", ")
    };
    let saves = if !combatant.makes_death_saves() {
        "-".to_string()
    } else if combatant.death_saves.dead {
        "dead".to_string()
    } else if combatant.death_saves.stable {
        "stable".to_string()
    } else {
        format!(
            "{}S/{}F",
            combatant.death_saves.successes, combatant.death_saves.failures
        )
    };
    let dormant = if combatant.dormant { " DORMANT" } else { "" };
    let concentration = if state.concentration.contains_key(&combatant.name) {
        " CONCENTRATING"
    } else {
        ""
    };
    let vertical = combatant.vertical_state();
    let location = match combatant.cell() {
        Some([x, y]) if vertical.flight != FlightState::Grounded || vertical.altitude_ft != 0 => {
            format!(
                "{} ({x},{y}) @ {} ft {:?}",
                combatant.zone, vertical.altitude_ft, vertical.flight
            )
        }
        Some([x, y]) => format!("{} ({x},{y})", combatant.zone),
        None => combatant.zone.clone(),
    };
    let ready = combatant
        .ready
        .as_ref()
        .map(|ready| {
            format!(
                " | ready: {} ({} trigger)",
                ready.description,
                ready.trigger.as_str()
            )
        })
        .unwrap_or_default();
    let vision = match vision_profile(state, index).visibility {
        Visibility::HeavilyObscured => " | heavily obscured",
        Visibility::LightlyObscured => " | lightly obscured",
        Visibility::Clear | Visibility::Blocked => "",
    };
    let unseen = if combatant_is_hidden(state, index) {
        " | unseen"
    } else {
        ""
    };
    format!(
        "{marker}{initiative} {} {} HP {hp}{vital} AC {} {}{dormant}{concentration} | conditions: {conditions} | resources: {resources} | saves: {saves}{ready}{vision}{unseen}",
        combatant.name,
        combatant.side.as_str(),
        armor_class(state, index),
        location
    )
}
