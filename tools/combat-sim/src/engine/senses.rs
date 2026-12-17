use super::*;
use crate::content::schema::ZoneTag;

/// Ranges parsed from the free-form `Creature.senses` text, in feet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedSenses {
    pub darkvision: Option<i32>,
    pub blindsight: Option<i32>,
    pub tremorsense: Option<i32>,
    pub truesight: Option<i32>,
    pub passive_perception: Option<i32>,
}

/// How well an observer can see a target after senses, light and obscurement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Clear,
    LightlyObscured,
    HeavilyObscured,
    Blocked,
}

/// Structured result of [`can_see`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanSee {
    pub visibility: Visibility,
    pub reason: String,
    pub source: String,
    pub light: Light,
    pub obscurement: Obscurement,
    pub distance_ft: Option<i32>,
}

impl CanSee {
    fn blocked(reason: impl Into<String>, source: impl Into<String>) -> Self {
        Self {
            visibility: Visibility::Blocked,
            reason: reason.into(),
            source: source.into(),
            light: Light::Bright,
            obscurement: Obscurement::None,
            distance_ft: None,
        }
    }
}

/// Vision facts shown by `status --json` for one combatant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisionProfile {
    pub light: Light,
    pub effective_light: Light,
    pub obscurement: Obscurement,
    /// Visibility at the combatant's own position for a regular observer.
    pub visibility: Visibility,
    pub senses: ParsedSenses,
}

/// Parses darkvision / blindsight / tremorsense / truesight ranges and passive
/// perception from the existing free-form senses string. Invalid or absent
/// values become `None`; the raw string stays on the creature.
pub fn parse_senses(raw: Option<&str>) -> ParsedSenses {
    let Some(raw) = raw else {
        return ParsedSenses::default();
    };
    let mut senses = ParsedSenses::default();
    for part in raw.split([';', ',']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let part = part
            .strip_prefix("Senses ")
            .or_else(|| part.strip_prefix("senses "))
            .unwrap_or(part);
        let lower = part.to_ascii_lowercase();
        if let Some(value) = lower
            .strip_prefix("darkvision")
            .and_then(parse_leading_range)
        {
            senses.darkvision = Some(senses.darkvision.unwrap_or(0).max(value));
        }
        if let Some(value) = lower
            .strip_prefix("blindsight")
            .and_then(parse_leading_range)
        {
            senses.blindsight = Some(senses.blindsight.unwrap_or(0).max(value));
        }
        if let Some(value) = lower
            .strip_prefix("tremorsense")
            .and_then(parse_leading_range)
        {
            senses.tremorsense = Some(senses.tremorsense.unwrap_or(0).max(value));
        }
        if let Some(value) = lower
            .strip_prefix("truesight")
            .and_then(parse_leading_range)
        {
            senses.truesight = Some(senses.truesight.unwrap_or(0).max(value));
        }
        if let Some(value) = lower
            .strip_prefix("passive perception")
            .and_then(parse_leading_range)
        {
            senses.passive_perception = Some(senses.passive_perception.unwrap_or(0).max(value));
        }
    }
    senses
}

pub(super) fn parse_leading_range(text: &str) -> Option<i32> {
    let mut chars = text.trim_start().chars();
    let first = chars.next()?;
    if !first.is_ascii_digit() {
        return None;
    }
    let mut value = first.to_digit(10)? as i32;
    for ch in chars {
        let Some(digit) = ch.to_digit(10) else {
            break;
        };
        value = value.saturating_mul(10).saturating_add(digit as i32);
    }
    (value > 0).then_some(value)
}

/// Obscurement at a position. Grid scenes use the scene-level value; zone
/// scenes prefer the zone's value and fall back to the scene value. Active
/// zones tagged `LightlyObscured` / `HeavilyObscured` that cover the position
/// are layered on top with the heavier value winning (B2a-5, DEC-B2-12).
pub fn obscurement_at(state: &EncounterState, at: &Position) -> Obscurement {
    obscurement_at_inner(state, at, true)
}

fn obscurement_at_inner(
    state: &EncounterState,
    at: &Position,
    include_magical_darkness: bool,
) -> Obscurement {
    let Some(scene) = state.scene.as_deref() else {
        return Obscurement::None;
    };
    let base = if scene.mode == SceneMode::Grid {
        scene.obscured.unwrap_or_default()
    } else {
        state
            .space()
            .and_then(|space| space.zone_of(at))
            .and_then(|id| scene.zones.iter().find(|zone| zone.id == id))
            .and_then(|zone| zone.obscured)
            .or(scene.obscured)
            .unwrap_or_default()
    };
    state.zones.iter().fold(base, |current, zone| {
        let tagged = if zone.tags.contains(&ZoneTag::HeavilyObscured)
            || (include_magical_darkness && zone.tags.contains(&ZoneTag::MagicalDarkness))
        {
            Some(Obscurement::Heavy)
        } else if zone.tags.contains(&ZoneTag::LightlyObscured) {
            Some(Obscurement::Light)
        } else {
            None
        };
        match tagged {
            // No-subject membership matches `position_is_zone_difficult`
            // (B2a-5): anchor cell plus the existing geometry, never a second
            // copy of it.
            Some(tagged)
                if super::zones::position_in_zone_with_origin(state, zone, at, 0, None, None)
                    .unwrap_or(false) =>
            {
                heavier_obscurement(current, tagged)
            }
            _ => current,
        }
    })
}

/// Orders obscurement `None < Light < Heavy` and returns the heavier value.
fn heavier_obscurement(a: Obscurement, b: Obscurement) -> Obscurement {
    fn rank(value: Obscurement) -> u8 {
        match value {
            Obscurement::None => 0,
            Obscurement::Light => 1,
            Obscurement::Heavy => 2,
        }
    }
    if rank(a) >= rank(b) {
        a
    } else {
        b
    }
}

/// Only heavy obscurement at the observer's own position reaches outward.
fn observer_heavy_obscurement_only(value: Obscurement) -> Obscurement {
    match value {
        Obscurement::Heavy => Obscurement::Heavy,
        _ => Obscurement::None,
    }
}

/// Light and obscurement at a combatant's own position, with the senses it can
/// use. This is informational; [`can_see`] is the rules query.
pub fn vision_profile(state: &EncounterState, index: usize) -> VisionProfile {
    let combatant = &state.combatants[index];
    let position = combatant.position();
    let light = state
        .space()
        .map(|space| space.light_at(&position))
        .unwrap_or(Light::Bright);
    let senses = parse_senses(combatant.creature.senses.as_deref());
    let obscurement = obscurement_at_inner(state, &position, senses.truesight.is_none());
    let effective_light = if senses.truesight.is_some() {
        Light::Bright
    } else if senses.darkvision.is_some() {
        darkvision_light(light)
    } else {
        light
    };
    VisionProfile {
        light,
        effective_light,
        obscurement,
        visibility: combine_visibility(effective_light, obscurement),
        senses,
    }
}

/// Whether `observer` can see `target` through light, obscurement, cover and
/// the observer's senses. The raw senses string is parsed on every call; this
/// is a rules query, not persisted state.
pub fn can_see(state: &EncounterState, observer: usize, target: usize) -> CanSee {
    if observer >= state.combatants.len() || target >= state.combatants.len() {
        return CanSee::blocked("unknown combatant", "none");
    }
    if observer == target {
        return CanSee {
            visibility: Visibility::Clear,
            reason: "self".to_string(),
            source: "self".to_string(),
            light: Light::Bright,
            obscurement: Obscurement::None,
            distance_ft: Some(0),
        };
    }
    if state.scene.is_none() {
        return CanSee::blocked("no scene", "none");
    }
    let Some(space) = state.space() else {
        return CanSee::blocked("no valid scene space", "none");
    };
    let observer_position = state.combatants[observer].position_ref();
    let target_position = state.combatants[target].position_ref();
    let (observer_position, target_position) =
        (observer_position.as_ref(), target_position.as_ref());
    let Some(distance) = space.distance(observer_position, target_position) else {
        return CanSee::blocked("no path between the combatants", "none");
    };
    let light = space.light_at(target_position);
    // B2a-5: heavy obscurement around the observer blocks normal vision
    // outward too. Light obscurement only affects creatures inside it, so it
    // does not carry over to what the observer sees outside.
    let obscurement = heavier_obscurement(
        observer_heavy_obscurement_only(obscurement_at(state, observer_position)),
        obscurement_at(state, target_position),
    );
    let senses = parse_senses(state.combatants[observer].creature.senses.as_deref());
    let target_hidden = has_condition_named(state, target, "hidden");
    let target_invisible = has_condition_named(state, target, "invisible");
    let total_cover = space.cover(observer_position, target_position) == Cover::Total;

    if target_hidden && !sense_defeats_hidden(state, target, &senses, distance) {
        return blocked_with("hidden", "normal vision", light, obscurement, distance);
    }
    if target_invisible && !sense_defeats_invisible(state, target, &senses, distance) {
        return blocked_with("invisible", "normal vision", light, obscurement, distance);
    }

    if senses_in_range(senses.blindsight, distance) {
        if total_cover {
            return blocked_with(
                "total cover",
                format!("blindsight {} ft.", senses.blindsight.unwrap_or(0)),
                light,
                obscurement,
                distance,
            );
        }
        return CanSee {
            visibility: Visibility::Clear,
            reason: "blindsight".to_string(),
            source: format!("blindsight {} ft.", senses.blindsight.unwrap_or(0)),
            light,
            obscurement,
            distance_ft: Some(distance),
        };
    }

    if state.content.ruleset == "2014"
        && senses_in_range(senses.tremorsense, distance)
        && is_ground_contact(state, target)
        && !is_incorporeal(state, target)
    {
        return CanSee {
            visibility: Visibility::Clear,
            reason: "tremorsense".to_string(),
            source: format!("tremorsense {} ft.", senses.tremorsense.unwrap_or(0)),
            light,
            obscurement,
            distance_ft: Some(distance),
        };
    }

    if senses_in_range(senses.truesight, distance) {
        if total_cover {
            return blocked_with(
                "total cover",
                format!("truesight {} ft.", senses.truesight.unwrap_or(0)),
                light,
                obscurement,
                distance,
            );
        }
        let truesight_obscurement = heavier_obscurement(
            observer_heavy_obscurement_only(obscurement_at_inner(state, observer_position, false)),
            obscurement_at_inner(state, target_position, false),
        );
        let visibility = combine_visibility(Light::Bright, truesight_obscurement);
        return CanSee {
            visibility,
            reason: visibility_reason(Light::Bright, truesight_obscurement, true),
            source: format!("truesight {} ft.", senses.truesight.unwrap_or(0)),
            light,
            obscurement: truesight_obscurement,
            distance_ft: Some(distance),
        };
    }

    if total_cover {
        return blocked_with("total cover", "normal vision", light, obscurement, distance);
    }

    let darkvision = senses_in_range(senses.darkvision, distance);
    let effective_light = if darkvision {
        darkvision_light(light)
    } else {
        light
    };
    let visibility = combine_visibility(effective_light, obscurement);
    let source = if darkvision {
        format!("darkvision {} ft.", senses.darkvision.unwrap_or(0))
    } else {
        "normal vision".to_string()
    };
    CanSee {
        visibility,
        reason: visibility_reason(effective_light, obscurement, darkvision),
        source,
        light,
        obscurement,
        distance_ft: Some(distance),
    }
}

pub(super) fn visibility_penalty(state: &EncounterState, observer: usize, target: usize) -> bool {
    visibility_penalty_from(&can_see(state, observer, target))
}

pub(super) fn visibility_penalty_from(view: &CanSee) -> bool {
    // Total cover already drives the attack's legality and AC; it must not be
    // counted a second time as "cannot see the target" disadvantage.
    view.visibility == Visibility::HeavilyObscured
        || (view.visibility == Visibility::Blocked && view.reason != "total cover")
}

pub(super) fn blocked_with(
    reason: impl Into<String>,
    source: impl Into<String>,
    light: Light,
    obscurement: Obscurement,
    distance: i32,
) -> CanSee {
    CanSee {
        visibility: Visibility::Blocked,
        reason: reason.into(),
        source: source.into(),
        light,
        obscurement,
        distance_ft: Some(distance),
    }
}

pub(super) fn senses_in_range(range: Option<i32>, distance: i32) -> bool {
    range.is_some_and(|range| range > 0 && distance <= range)
}

pub(super) fn darkvision_light(light: Light) -> Light {
    match light {
        Light::Bright | Light::Dim => Light::Bright,
        Light::Dark => Light::Dim,
    }
}

pub(super) fn combine_visibility(light: Light, obscurement: Obscurement) -> Visibility {
    let light = match light {
        Light::Bright => Visibility::Clear,
        Light::Dim => Visibility::LightlyObscured,
        Light::Dark => Visibility::HeavilyObscured,
    };
    let obscured = match obscurement {
        Obscurement::None => Visibility::Clear,
        Obscurement::Light => Visibility::LightlyObscured,
        Obscurement::Heavy => Visibility::HeavilyObscured,
    };
    light.max(obscured)
}

pub(super) fn visibility_reason(
    light: Light,
    obscurement: Obscurement,
    darkvision: bool,
) -> String {
    let light = match light {
        Light::Bright => "bright light",
        Light::Dim => "dim light",
        Light::Dark => "darkness",
    };
    let obscured = match obscurement {
        Obscurement::None => "",
        Obscurement::Light => "lightly obscured",
        Obscurement::Heavy => "heavily obscured",
    };
    match (obscured.is_empty(), darkvision) {
        (true, true) => format!("{light} (darkvision)"),
        (true, false) => light.to_string(),
        (false, true) => format!("{obscured} ({light}, darkvision)"),
        (false, false) => format!("{obscured} ({light})"),
    }
}

pub(super) fn has_condition_named(state: &EncounterState, index: usize, condition: &str) -> bool {
    state.combatants[index]
        .conditions
        .iter()
        .any(|active| active.condition.eq_ignore_ascii_case(condition))
}

pub(super) fn is_ground_contact(state: &EncounterState, index: usize) -> bool {
    let vertical = state.combatants[index].vertical_state();
    vertical.altitude_ft == 0 && vertical.flight == FlightState::Grounded
}

pub(super) fn is_incorporeal(state: &EncounterState, index: usize) -> bool {
    state.combatants[index]
        .creature
        .tags
        .as_ref()
        .is_some_and(|tags| {
            tags.iter()
                .any(|tag| tag.eq_ignore_ascii_case("incorporeal"))
        })
}

/// Locates a creature by vibrations on the modeled floor. On a grid the
/// surface is the same floor level, and zone scenes only establish a shared
/// surface within a zone. This query grants neither sight nor a clear path.
pub fn locates_by_tremorsense(state: &EncounterState, observer: usize, target: usize) -> bool {
    let (Some(observer_creature), Some(target_creature)) =
        (state.combatants.get(observer), state.combatants.get(target))
    else {
        return false;
    };
    let senses = parse_senses(observer_creature.creature.senses.as_deref());
    if observer == target
        || senses.tremorsense.is_none()
        || !is_ground_contact(state, observer)
        || !is_ground_contact(state, target)
        || is_incorporeal(state, target)
    {
        return false;
    }
    let Some(space) = state.space() else {
        return false;
    };
    let (from, to) = (
        observer_creature.position_ref(),
        target_creature.position_ref(),
    );
    if !space
        .distance(from.as_ref(), to.as_ref())
        .is_some_and(|distance| senses_in_range(senses.tremorsense, distance))
    {
        return false;
    }
    match space {
        SpaceView::Zones(_) => observer_creature.zone == target_creature.zone,
        SpaceView::Grid(grid) => {
            let floor = |combatant: &CombatantState| {
                let [x, y] = combatant.cell()?;
                let floor = grid.map().cell_at(x, y)?.elevation.unwrap_or_default();
                combatant
                    .pose
                    .as_ref()
                    .is_none_or(|pose| pose.cell.z == floor)
                    .then_some(floor)
            };
            matches!((floor(observer_creature), floor(target_creature)), (Some(a), Some(b)) if a == b)
        }
    }
}

pub(super) fn sense_defeats_hidden(
    state: &EncounterState,
    target: usize,
    senses: &ParsedSenses,
    distance: i32,
) -> bool {
    senses_in_range(senses.blindsight, distance)
        || (state.content.ruleset == "2014"
            && senses_in_range(senses.tremorsense, distance)
            && is_ground_contact(state, target)
            && !is_incorporeal(state, target))
}

pub(super) fn sense_defeats_invisible(
    state: &EncounterState,
    target: usize,
    senses: &ParsedSenses,
    distance: i32,
) -> bool {
    sense_defeats_hidden(state, target, senses, distance)
        || senses_in_range(senses.truesight, distance)
}

/// Whether a hidden/invisible condition's own attack modifiers still apply.
/// A sense that defeats the condition replaces those data-driven modifiers, so
/// truesight/blindsight/tremorsense do not double-count `hidden`/`invisible`.
pub(super) fn visibility_condition_ignored(
    state: &EncounterState,
    owner: usize,
    observer: usize,
    collected: &CollectedModifier,
) -> bool {
    let Some(condition) = collected.origin_condition.as_deref() else {
        return false;
    };
    if owner == observer {
        return false;
    }
    let Some(distance) = sense_distance(state, observer, owner) else {
        return false;
    };
    let senses = parse_senses(state.combatants[observer].creature.senses.as_deref());
    if condition.eq_ignore_ascii_case("hidden") {
        return sense_defeats_hidden(state, owner, &senses, distance);
    }
    if condition.eq_ignore_ascii_case("invisible") {
        return sense_defeats_invisible(state, owner, &senses, distance);
    }
    false
}

pub(super) fn sense_distance(
    state: &EncounterState,
    observer: usize,
    target: usize,
) -> Option<i32> {
    let space = state.space()?;
    let observer_position = state.combatants[observer].position_ref();
    let target_position = state.combatants[target].position_ref();
    space.distance(observer_position.as_ref(), target_position.as_ref())
}
