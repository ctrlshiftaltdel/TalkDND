//! Self-origin and point-origin area resolution.
//!
//! Synthetic content only: generic names, no campaign data and no book text.
//! These tests pin *who* an area hits, not just the data shape: a cone from the
//! caster must catch creatures in front and skip the caster and allies behind
//! him, and a point-centred sphere must catch creatures around that point.

use combat_sim::content::schema::{Ability, Creature, Encounter, Scene};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::DiceRng;
use combat_sim::engine::{self, ReadyOptions, UseOptions};
use combat_sim::state::{EncounterState, NewEncounter, ReadyResponse, ReadyTrigger, SpatialState};
use serde_json::{json, Value};

fn source() -> ContentSource {
    ContentSource::new("synthetic-area-spells", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic area content should deserialize")
}

fn insert_ability(registry: &mut ContentRegistry, value: Value) {
    let ability: Ability = from_value(value);
    let id = ability.id.clone();
    registry.abilities.insert(id, ability, source());
}

fn insert_creature(registry: &mut ContentRegistry, value: Value) {
    let creature: Creature = from_value(value);
    let id = creature.id.clone();
    registry.creatures.insert(id, creature, source());
}

fn save_damage(dice: &str) -> Value {
    json!({"save": {
        "ability": "dex", "dc": 20, "half": true,
        "on_fail": [{"damage": {"dice": dice, "type": "fire"}}]
    }})
}

fn spell_abilities() -> Vec<Value> {
    vec![
        json!({
            "id": "test-cone", "name": "Test Cone", "tags": ["spell"],
            "activation": "action", "range": 0,
            "target": {"type": "self"},
            "area": {"shape": "cone", "radius": 15},
            "effects": [save_damage("1d6")]
        }),
        json!({
            "id": "test-cube", "name": "Test Cube", "tags": ["spell"],
            "activation": "action", "range": 0,
            "target": {"type": "self"},
            "area": {"shape": "cube", "radius": 15},
            "effects": [save_damage("1d6")]
        }),
        json!({
            "id": "test-line", "name": "Test Line", "tags": ["spell"],
            "activation": "action", "range": 0,
            "target": {"type": "self"},
            "area": {"shape": "line", "radius": 100, "width_ft": 5},
            "effects": [save_damage("1d6")]
        }),
        json!({
            "id": "test-emanation", "name": "Test Emanation", "tags": ["spell"],
            "activation": "action", "range": 0,
            "target": {"type": "self"},
            "area": {"shape": "emanation", "radius": 10},
            "effects": [save_damage("1d6")]
        }),
        json!({
            "id": "test-burst", "name": "Test Burst", "tags": ["spell"],
            "activation": "action", "range": 60,
            "target": {"type": "self"},
            "area": {"shape": "sphere", "radius": 20},
            "effects": [save_damage("1d6")]
        }),
        json!({
            "id": "test-sphere", "name": "Test Sphere", "tags": ["spell"],
            "activation": "action", "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "sphere", "radius": 10},
            "effects": [save_damage("1d6")]
        }),
        json!({
            "id": "test-zone-cube", "name": "Test Zone Cube", "tags": ["spell"],
            "activation": "action", "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "cube", "radius": 15},
            "effects": [save_damage("1d6")]
        }),
        json!({
            "id": "test-note", "name": "Test Note", "tags": ["spell"],
            "activation": "action", "range": 0,
            "target": {"type": "self"},
            "area": {"shape": "emanation", "radius": 10},
            "effects": [{"note": "manual aura"}]
        }),
    ]
}

fn spell_creatures() -> Vec<Value> {
    vec![
        json!({
            "id": "area-caster", "name": "Caster", "kind": "pc", "side": "party",
            "hp": 40, "ac": 14,
            "abilities": {"str": 10, "dex": 12, "con": 14, "int": 12, "wis": 12, "cha": 12},
            "actions": [
                {"ref": "test-cone"}, {"ref": "test-cube"}, {"ref": "test-line"},
                {"ref": "test-emanation"}, {"ref": "test-burst"},
                {"ref": "test-sphere"}, {"ref": "test-zone-cube"}, {"ref": "test-note"}
            ]
        }),
        json!({
            "id": "area-ally", "name": "Ally", "kind": "pc", "side": "party",
            "hp": 40, "ac": 14,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
        json!({
            "id": "area-foe-a", "name": "Foe A", "kind": "monster", "side": "enemy",
            "hp": 50, "ac": 12,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
        json!({
            "id": "area-foe-b", "name": "Foe B", "kind": "monster", "side": "enemy",
            "hp": 50, "ac": 12,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
        json!({
            "id": "area-foe-c", "name": "Foe C", "kind": "monster", "side": "enemy",
            "hp": 50, "ac": 12,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
        json!({
            "id": "area-foe-d", "name": "Foe D", "kind": "monster", "side": "enemy",
            "hp": 50, "ac": 12,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
    ]
}

const GRID_ROWS: &[&str] = &[
    "........", "........", "........", "........", "........", "........",
];

fn grid_scene() -> Scene {
    from_value(json!({
        "id": "area-grid",
        "name": "Area Grid",
        "mode": "grid",
        "light": "bright",
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": GRID_ROWS
        }
    }))
}

fn zone_scene() -> Scene {
    from_value(json!({
        "id": "area-zones",
        "name": "Area Zones",
        "mode": "zones",
        "zones": [{"id": "alpha"}, {"id": "beta"}],
        "edges": [{"a": "alpha", "b": "beta", "distance": 10}]
    }))
}

fn registry(scene: Scene) -> ContentRegistry {
    let mut registry = ContentRegistry {
        ruleset: "2024".to_string(),
        ..ContentRegistry::default()
    };
    registry.scenes.insert(scene.id.clone(), scene, source());
    for ability in spell_abilities() {
        insert_ability(&mut registry, ability);
    }
    for creature in spell_creatures() {
        insert_creature(&mut registry, creature);
    }
    registry
}

fn build(scene: Scene, party_zone: &str, members_zone: &str) -> EncounterState {
    let scene_id = scene.id.clone();
    let mut registry = registry(scene);
    let encounter: Encounter = from_value(json!({
        "id": "area-fight",
        "name": "Area Fight",
        "scene": scene_id,
        "party_zone": party_zone,
        "members": [
            {"creature": "area-foe-a", "zone": members_zone},
            {"creature": "area-foe-b", "zone": members_zone},
            {"creature": "area-foe-c", "zone": members_zone},
            {"creature": "area-foe-d", "zone": members_zone}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "area-fight".to_string(),
            party_zone: Some(party_zone.to_string()),
            party: vec!["area-caster".to_string(), "area-ally".to_string()],
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("area fixture encounter should build")
}

fn grid_state() -> EncounterState {
    let mut state = build(grid_scene(), "floor", "floor");
    place(&mut state, "Caster", 1, 1);
    place(&mut state, "Ally", 1, 5);
    // Default park enemies far away; each test moves the ones it needs.
    place(&mut state, "Foe A", 6, 5);
    place(&mut state, "Foe B", 7, 5);
    place(&mut state, "Foe C", 6, 4);
    place(&mut state, "Foe D", 7, 4);
    state
}

/// Same grid but with the additive spatial state switched on, so areas use the
/// geometry kernel instead of the legacy radius.
fn spatial_grid_state() -> EncounterState {
    let mut state = grid_state();
    state.spatial = Some(SpatialState::default());
    state.rebuild_caches();
    state
}

fn place(state: &mut EncounterState, name: &str, x: i32, y: i32) {
    let index = state.find_index(name).expect("combatant exists");
    state.combatants[index].set_cell(x, y, "floor");
    state.rebuild_caches();
}

fn hp(state: &EncounterState, name: &str) -> i32 {
    let index = state.find_index(name).expect("combatant exists");
    state.combatants[index].hp
}

#[derive(Debug, Default)]
struct FailRng;

impl DiceRng for FailRng {
    fn roll_die(&mut self, _sides: u32) -> u32 {
        1
    }
}

fn cast(
    state: &mut EncounterState,
    ability: &str,
    targets: &[&str],
) -> Result<Vec<String>, String> {
    let mut logs = Vec::new();
    engine::use_ability(
        state,
        "Caster",
        ability,
        &UseOptions {
            targets: targets.iter().map(|target| target.to_string()).collect(),
            ..Default::default()
        },
        &mut FailRng,
        &mut logs,
    )
    .map_err(|error| error.to_string())?;
    Ok(logs)
}

#[test]
fn cone_hits_the_anchor_and_skips_the_caster_and_team() {
    let mut state = grid_state();
    place(&mut state, "Foe A", 4, 1); // 15 ft east: inside the cone
    place(&mut state, "Foe B", 1, 4); // 15 ft south: inside the radius, outside the cone
    place(&mut state, "Ally", 0, 1); // directly behind the caster
    let logs = cast(&mut state, "test-cone", &["Foe A"]).expect("cone resolves");
    assert!(hp(&state, "Foe A") < 50, "front foe is hit: {logs:?}");
    assert_eq!(
        hp(&state, "Foe B"),
        50,
        "side foe is outside the cone: {logs:?}"
    );
    assert_eq!(hp(&state, "Ally"), 40, "ally behind is not hit: {logs:?}");
    assert_eq!(
        hp(&state, "Caster"),
        40,
        "caster never hits himself: {logs:?}"
    );
    assert!(
        logs.iter()
            .any(|line| line.contains("cone 15 ft facing east")),
        "{logs:?}"
    );
    assert!(
        logs.iter().any(|line| line.contains("hits Foe A")),
        "{logs:?}"
    );
    assert!(
        logs.iter().any(|line| line.contains("caster is excluded")),
        "{logs:?}"
    );
}

#[test]
fn spatial_cone_hits_the_anchor_and_skips_the_caster() {
    let mut state = spatial_grid_state();
    place(&mut state, "Foe A", 4, 1);
    place(&mut state, "Foe B", 1, 4);
    place(&mut state, "Ally", 0, 1);
    let logs = cast(&mut state, "test-cone", &["Foe A"]).expect("spatial cone resolves");
    assert!(hp(&state, "Foe A") < 50, "front foe is hit: {logs:?}");
    assert_eq!(
        hp(&state, "Foe B"),
        50,
        "side foe is outside the cone: {logs:?}"
    );
    assert_eq!(hp(&state, "Ally"), 40, "ally behind is not hit: {logs:?}");
    assert_eq!(
        hp(&state, "Caster"),
        40,
        "caster never hits himself: {logs:?}"
    );
}

#[test]
fn cone_with_no_anchor_or_facing_reports_the_usage() {
    let mut state = grid_state();
    let error = cast(&mut state, "test-cone", &[]).expect_err("cone needs an aim anchor");
    assert!(error.contains("is a cone from the caster"), "{error}");
    assert!(error.contains("name a creature to aim at"), "{error}");
    assert!(error.contains("cast Caster test-cone"), "{error}");
    assert_eq!(hp(&state, "Caster"), 40);
    assert_eq!(hp(&state, "Foe A"), 50);
}

#[test]
fn usage_hint_quotes_a_caster_name_with_whitespace() {
    let mut state = grid_state();
    let caster = state.find_index("Caster").unwrap();
    state.combatants[caster].name = "Repro Caster".to_string();
    state.rebuild_caches();
    let mut logs = Vec::new();
    let error = engine::use_ability(
        &mut state,
        "Repro Caster",
        "test-cone",
        &UseOptions::default(),
        &mut FailRng,
        &mut logs,
    )
    .expect_err("cone needs an aim anchor");
    let error = error.to_string();
    assert!(
        error.contains("cast \"Repro Caster\" test-cone"),
        "the hint must quote the spaced caster name: {error}"
    );
    assert_eq!(hp(&state, "Repro Caster"), 40);
    assert_eq!(hp(&state, "Foe A"), 50);
}

#[test]
fn aim_anchor_in_the_casters_cell_reports_the_real_problem() {
    let mut state = grid_state();
    place(&mut state, "Foe A", 1, 1); // the caster's own cell
    let error = cast(&mut state, "test-cone", &["Foe A"]).expect_err("no direction to aim");
    assert!(
        error.contains("same cell as the caster"),
        "the anchor was named; the error must say why it gives no direction: {error}"
    );
    assert!(
        error.contains("name a creature in a different cell"),
        "{error}"
    );
    assert!(
        !error.contains("name a creature to aim at"),
        "the user did name an anchor: {error}"
    );
    assert_eq!(hp(&state, "Caster"), 40);
    assert_eq!(hp(&state, "Foe A"), 50);
}

#[test]
fn cube_hits_adjacent_cells_but_not_far_creatures() {
    let mut state = grid_state();
    place(&mut state, "Foe A", 2, 1); // in front
    place(&mut state, "Foe B", 1, 0); // beside, still inside the cube
    place(&mut state, "Foe C", 6, 1); // far east
    let logs = cast(&mut state, "test-cube", &["Foe A"]).expect("cube resolves");
    assert!(hp(&state, "Foe A") < 50, "front foe is hit: {logs:?}");
    assert!(hp(&state, "Foe B") < 50, "side foe is hit: {logs:?}");
    assert_eq!(hp(&state, "Foe C"), 50, "far foe is not hit: {logs:?}");
    assert_eq!(hp(&state, "Caster"), 40);
}

#[test]
fn line_hits_only_creatures_on_the_line() {
    let mut state = grid_state();
    place(&mut state, "Foe A", 4, 1);
    place(&mut state, "Foe B", 1, 3); // off the line
    let logs = cast(&mut state, "test-line", &["Foe A"]).expect("line resolves");
    assert!(hp(&state, "Foe A") < 50, "on-line foe is hit: {logs:?}");
    assert_eq!(hp(&state, "Foe B"), 50, "off-line foe is not hit: {logs:?}");
    assert_eq!(hp(&state, "Caster"), 40);
}

#[test]
fn zone_sphere_is_centred_on_the_named_creature() {
    let mut state = grid_state();
    place(&mut state, "Foe A", 5, 1); // centre
    place(&mut state, "Foe B", 5, 2); // adjacent
    place(&mut state, "Foe C", 7, 5); // far away
    let logs = cast(&mut state, "test-sphere", &["Foe A"]).expect("zone sphere resolves");
    assert!(hp(&state, "Foe A") < 50, "centre foe is hit: {logs:?}");
    assert!(hp(&state, "Foe B") < 50, "adjacent foe is hit: {logs:?}");
    assert_eq!(hp(&state, "Foe C"), 50, "far foe is not hit: {logs:?}");
    assert_eq!(hp(&state, "Caster"), 40, "caster is outside the sphere");
}

#[test]
fn emanation_excludes_its_origin() {
    let mut state = grid_state();
    place(&mut state, "Foe A", 2, 1);
    let logs = cast(&mut state, "test-emanation", &[]).expect("emanation resolves");
    assert!(hp(&state, "Foe A") < 50, "adjacent foe is hit: {logs:?}");
    assert_eq!(
        hp(&state, "Caster"),
        40,
        "emanation excludes its origin: {logs:?}"
    );
}

#[test]
fn note_only_self_area_keeps_the_plain_self_path() {
    let mut state = grid_state();
    place(&mut state, "Foe A", 2, 1);
    let logs = cast(&mut state, "test-note", &[]).expect("note ability resolves");
    assert_eq!(hp(&state, "Foe A"), 50, "note affects nobody: {logs:?}");
    assert_eq!(hp(&state, "Caster"), 40);
    assert!(
        logs.iter().any(|line| line.contains("manual aura")),
        "{logs:?}"
    );
    assert!(
        !logs.iter().any(|line| line.contains("caster is excluded")),
        "note-only self area is not resolved as an area: {logs:?}"
    );
}

#[test]
fn zone_scene_falls_back_to_the_radius_and_logs_it() {
    let mut state = build(zone_scene(), "alpha", "beta");
    let logs = cast(&mut state, "test-burst", &[]).expect("zone fallback resolves");
    assert!(
        hp(&state, "Foe A") < 50,
        "adjacent zone is inside 20 ft: {logs:?}"
    );
    assert_eq!(hp(&state, "Caster"), 40, "caster is excluded");
    assert!(
        logs.iter()
            .any(|line| line.contains("zone scene cannot express the sphere")),
        "{logs:?}"
    );
}

#[test]
fn zone_cube_defaults_to_the_caster_to_centre_direction() {
    let mut state = spatial_grid_state();
    place(&mut state, "Foe A", 2, 1); // centre, east of the caster
    place(&mut state, "Foe B", 2, 0); // beside the centre, still in the cube
    place(&mut state, "Foe C", 6, 1); // far east
    let logs = cast(&mut state, "test-zone-cube", &["Foe A"]).expect("zone cube resolves");
    assert!(hp(&state, "Foe A") < 50, "centre foe is hit: {logs:?}");
    assert!(hp(&state, "Foe B") < 50, "side foe is hit: {logs:?}");
    assert_eq!(hp(&state, "Foe C"), 50, "far foe is not hit: {logs:?}");
    assert_eq!(hp(&state, "Caster"), 40);
}

#[test]
fn planned_ability_entry_accepts_an_aim_anchor() {
    // The AI calls this entry with its chosen victim. It must not panic or
    // fail the turn when there is no stored facing.
    let mut state = grid_state();
    place(&mut state, "Foe A", 4, 1);
    let actor = state.find_index("Caster").unwrap();
    let resolved = state.combatants[actor]
        .find_owned_ability(&state.content, "test-cone")
        .expect("caster owns the cone");
    let foe = state.find_index("Foe A").unwrap();
    let mut logs = Vec::new();
    engine::use_planned_ability(
        &mut state,
        actor,
        &resolved,
        &[foe],
        None,
        None,
        None,
        &mut FailRng,
        &mut logs,
    )
    .expect("AI entry resolves a self-origin area");
    assert!(hp(&state, "Foe A") < 50, "{logs:?}");
    assert_eq!(hp(&state, "Caster"), 40, "{logs:?}");
}

#[test]
fn ready_release_of_a_self_origin_area_uses_the_aim_anchor() {
    let mut state = grid_state();
    place(&mut state, "Foe A", 4, 1);
    let options = ReadyOptions {
        trigger: ReadyTrigger::Manual,
        description: "blast the guard".to_string(),
        response: ReadyResponse::Ability {
            ability: "test-cone".to_string(),
            target: Some("Foe A".to_string()),
        },
    };
    engine::ready(&mut state, "Caster", &options, &mut Vec::new()).expect("ready succeeds");
    let mut logs = Vec::new();
    engine::trigger_ready(&mut state, "Caster", None, &mut FailRng, &mut logs)
        .expect("trigger succeeds");
    assert!(hp(&state, "Foe A") < 50, "readied cone hits: {logs:?}");
    assert_eq!(hp(&state, "Caster"), 40, "caster is excluded: {logs:?}");
}
