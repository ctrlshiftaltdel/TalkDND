//! B2a-2b: Zone lifecycle patch — unified removal (`zones::remove_zone`),
//! `on_leave` triggers, and trigger-failure tracing
//! (`docs/SPELLCASTING.md` §11.3, §11.4, §11.6, §11.8; Z-39, Z-40, Z-42).
//!
//! Synthetic content only.

use std::collections::BTreeMap;

use combat_sim::content::schema::{Ability, ConditionDef, Creature, Encounter, Rules, Scene};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, UseOptions};
use combat_sim::space::{AreaShape, CellPos, Footprint, Position, SpatialPose};
use combat_sim::state::{
    ActiveZone, ConcentrationState, EncounterState, NewEncounter, ZoneGeometry, ZoneOrigin,
};
use serde_json::{json, Value};

fn source() -> ContentSource {
    ContentSource::new("synthetic-zones-lifecycle", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic lifecycle zone content should deserialize")
}

fn spell_block(level: u8) -> Value {
    json!({
        "level": level,
        "school": "conjuration",
        "casting_time": {"amount": 1, "unit": "action"},
        "components": {"verbal": true}
    })
}

fn zone_ability(
    id: &str,
    slot: u8,
    area: Value,
    follow: bool,
    duration: Value,
    triggers: Value,
) -> Value {
    let mut zone = json!({
        "area": area,
        "follow_caster": follow,
        "triggers": triggers
    });
    if follow {
        zone["follow_caster"] = json!(true);
    }
    json!({
        "id": id,
        "name": id,
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": format!("spell-slot-{slot}"), "amount": 1},
        "slot_level": slot,
        "range": 60,
        "target": {"type": "zone"},
        "area": area,
        "concentration": false,
        "duration": duration,
        "effects": [],
        "zone": zone,
        "spell": spell_block(slot)
    })
}

fn abilities() -> Vec<Value> {
    vec![
        // Z-39: concentration zone that expires on its own.
        {
            let mut value = zone_ability(
                "test-aura-expire",
                3,
                json!({"shape": "emanation", "radius": 15}),
                true,
                json!({"rounds": 2}),
                json!({}),
            );
            value["target"] = json!({"type": "self"});
            value["concentration"] = json!(true);
            value
        },
        // Z-39: non-concentration zone used for the "does not touch concentration" and
        // sourceless-expiry legs.
        zone_ability(
            "test-snare-only",
            2,
            json!({"shape": "sphere", "radius": 10}),
            false,
            json!({"rounds": 1}),
            json!({}),
        ),
        // Z-40: fixed zone whose `on_leave` clears a condition.
        zone_ability(
            "test-leave-field",
            2,
            json!({"shape": "sphere", "radius": 5}),
            false,
            json!({"minutes": 10}),
            json!({"on_leave": [{"remove_condition": {"condition": "snared"}}]}),
        ),
        // Z-40: followed emanation whose `on_leave` clears a condition.
        {
            let mut value = zone_ability(
                "test-follow-leave",
                3,
                json!({"shape": "emanation", "radius": 10}),
                true,
                json!({"minutes": 10}),
                json!({"on_leave": [{"remove_condition": {"condition": "snared"}}]}),
            );
            value["target"] = json!({"type": "self"});
            value["concentration"] = json!(true);
            value
        },
        // Z-40: deterministic, unconditional `on_leave` for counting / ordering.
        zone_ability(
            "test-leave-note",
            2,
            json!({"shape": "sphere", "radius": 5}),
            false,
            json!({"minutes": 10}),
            json!({"on_leave": [{"note": "test leave"}]}),
        ),
        zone_ability(
            "test-enter-note",
            2,
            json!({"shape": "sphere", "radius": 5}),
            false,
            json!({"minutes": 10}),
            json!({"on_enter": [{"note": "test enter"}]}),
        ),
        // Z-42: `on_turn_start` settlement that fails deterministically.
        zone_ability(
            "test-aaa-bad-trigger",
            2,
            json!({"shape": "sphere", "radius": 5}),
            false,
            json!({"minutes": 10}),
            json!({"on_turn_start": [{"use": "test-missing-ability"}]}),
        ),
        zone_ability(
            "test-zzz-after-note",
            2,
            json!({"shape": "sphere", "radius": 5}),
            false,
            json!({"minutes": 10}),
            json!({"on_turn_start": [{"note": "test after"}]}),
        ),
        json!({
            "id": "test-shove-wave",
            "name": "Test Shove Wave",
            "activation": "action",
            "range": 30,
            "target": {"type": "creature", "count": 1},
            "effects": [{"forced_move": {"distance": 15, "direction": "away"}}]
        }),
    ]
}

fn members(caster: (i32, i32), runner: (i32, i32), far: (i32, i32)) -> Vec<Value> {
    vec![
        json!({"creature": "caster", "name": "Caster", "pos": [caster.0, caster.1]}),
        json!({"creature": "runner", "name": "Runner", "pos": [runner.0, runner.1]}),
        json!({"creature": "far-raider", "name": "FarRaider", "pos": [far.0, far.1]}),
    ]
}

fn build_registry(spatial: bool, members: Vec<Value>) -> ContentRegistry {
    let mut registry = ContentRegistry {
        ruleset: "5.5e-srd".into(),
        rules: Rules {
            concentration_condition: Some("concentrating".into()),
            ..Rules::default()
        },
        ..ContentRegistry::default()
    };

    let mut scene_json = json!({
        "id": "life-grid",
        "name": "Life Grid",
        "mode": "grid",
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec!["...................."; 20]
        }
    });
    if spatial {
        scene_json["cell_height_ft"] = json!(5);
    }
    let scene: Scene = from_value(scene_json);
    registry.scenes.insert(scene.id.clone(), scene, source());

    for cond in [json!({"id": "concentrating"}), json!({"id": "snared"})] {
        let def: ConditionDef = from_value(cond);
        registry.conditions.insert(def.id.clone(), def, source());
    }

    let refs: Vec<Value> = abilities()
        .iter()
        .map(|value| json!({"ref": value["id"].clone()}))
        .collect();
    for val in abilities() {
        let ability: Ability = from_value(val);
        registry
            .abilities
            .insert(ability.id.clone(), ability, source());
    }

    let creatures = vec![
        json!({
            "id": "caster", "name": "Caster", "kind": "pc", "side": "party",
            "level": 9, "ac": 14, "hp": 50, "speed": {"walk": 30}, "init_bonus": 2, "prof": 4,
            "abilities": {"str": 10, "dex": 12, "con": 14, "int": 10, "wis": 16, "cha": 10},
            "spellcasting": {"ability": "wis", "dc": 15, "attack": 7},
            "resources": {
                "spell-slot-2": {"max": 3, "recharge": "long"},
                "spell-slot-3": {"max": 3, "recharge": "long"}
            },
            "actions": refs
        }),
        json!({
            "id": "runner", "name": "Runner", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 120, "speed": {"walk": 60}, "init_bonus": 0,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
        json!({
            "id": "far-raider", "name": "FarRaider", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 120, "speed": {"walk": 30}, "init_bonus": -1,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
    ];
    for val in creatures {
        let creature: Creature = from_value(val);
        registry
            .creatures
            .insert(creature.id.clone(), creature, source());
    }

    let encounter: Encounter = from_value(json!({
        "id": "life-fight",
        "name": "Life Fight",
        "scene": "life-grid",
        "party_zone": "floor",
        "members": members
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    registry
}

fn new_state(spatial: bool, members: Vec<Value>) -> EncounterState {
    let registry = build_registry(spatial, members);
    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "life-fight".into(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("encounter initializes");
    state.initiative = vec![0, 1, 2];
    state.round = 1;
    state.turn = 0;
    state
}

fn default_state(spatial: bool) -> EncounterState {
    new_state(spatial, members((2, 5), (5, 5), (15, 5)))
}

fn cast_fixed(state: &mut EncounterState, ability: &str, target: &str) {
    state.combatants[0].action_used = false;
    let mut rng = seeded_rng(5);
    let mut log = Vec::new();
    engine::use_ability(
        state,
        "Caster",
        ability,
        &UseOptions {
            targets: vec![target.into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap_or_else(|error| panic!("cast {ability} failed: {error}"));
}

fn cast_self(state: &mut EncounterState, ability: &str) {
    state.combatants[0].action_used = false;
    let mut rng = seeded_rng(5);
    let mut log = Vec::new();
    engine::use_ability(
        state,
        "Caster",
        ability,
        &UseOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap_or_else(|error| panic!("cast {ability} failed: {error}"));
}

fn give(state: &mut EncounterState, index: usize, condition: &str) {
    let mut rng = seeded_rng(3);
    let mut log = Vec::new();
    engine::add_condition(
        state,
        &state.combatants[index].name.clone(),
        condition,
        &engine::AddConditionOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
}

fn has_condition(state: &EncounterState, index: usize, condition: &str) -> bool {
    state.combatants[index]
        .conditions
        .iter()
        .any(|held| held.condition.eq_ignore_ascii_case(condition))
}

fn line_index(log: &[String], needle: &str) -> Option<usize> {
    log.iter().position(|line| line.contains(needle))
}

// ---------------------------------------------------------------------------
// Z-39: concentration-zone duration expiry ends the caster's concentration.
// ---------------------------------------------------------------------------

#[test]
fn z39_concentration_zone_expiry_ends_concentration_and_condition() {
    let mut state = default_state(false);
    cast_self(&mut state, "test-aura-expire");
    assert_eq!(state.zones.len(), 1);
    assert_eq!(state.zones[0].remaining_rounds, Some(2));
    assert!(state.concentration.contains_key("Caster"));
    assert!(has_condition(&state, 0, "concentrating"));

    let mut rng = seeded_rng(9);
    let mut log = Vec::new();

    // Round 2: Caster's start decrements 2 -> 1; concentration survives.
    for _ in 0..3 {
        engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    }
    assert_eq!(state.zones[0].remaining_rounds, Some(1));
    assert!(state.concentration.contains_key("Caster"));
    assert!(has_condition(&state, 0, "concentrating"));
    assert!(!log.iter().any(|line| line.contains("ZONE EXPIRED")));
    assert!(!log.iter().any(|line| line.contains("concentration ends")));

    // Round 3: Caster's start expires the zone, then ends concentration.
    for _ in 0..2 {
        engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    }
    log.clear();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap();

    assert!(state.zones.is_empty(), "zone must expire: {log:?}");
    assert!(
        !state.concentration.contains_key("Caster"),
        "expired concentration zone must end concentration: {log:?}"
    );
    assert!(!has_condition(&state, 0, "concentrating"));
    let expired = line_index(
        &log,
        "ZONE EXPIRED: test-aura-expire-1 (test-aura-expire) (duration)",
    )
    .unwrap_or_else(|| panic!("missing ZONE EXPIRED line: {log:?}"));
    let ends = line_index(&log, "Caster's concentration ends")
        .unwrap_or_else(|| panic!("missing concentration-end line: {log:?}"));
    assert!(
        expired < ends,
        "ZONE EXPIRED must precede the concentration-end line: {log:?}"
    );
}

#[test]
fn z39_non_concentration_expiry_keeps_concentration_and_sourceless_expiry_is_safe() {
    let mut state = default_state(false);
    cast_self(&mut state, "test-follow-leave");
    cast_fixed(&mut state, "test-snare-only", "6,5");
    assert_eq!(state.zones.len(), 2);
    assert!(state.concentration.contains_key("Caster"));

    let mut rng = seeded_rng(13);
    let mut log = Vec::new();
    // One full round: Caster's next start expires the non-concentration zone.
    for _ in 0..3 {
        engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    }
    assert!(
        log.iter()
            .any(|line| line
                .contains("ZONE EXPIRED: test-snare-only-1 (test-snare-only) (duration)")),
        "non-concentration zone must expire with a duration reason: {log:?}"
    );
    assert!(
        state.concentration.contains_key("Caster"),
        "a non-concentration zone expiring must not end concentration"
    );
    assert!(has_condition(&state, 0, "concentrating"));
    assert_eq!(state.zones.len(), 1);
    assert_eq!(state.zones[0].ability, "test-follow-leave");

    // A sourceless zone expires on the round wrap without any error.
    state.zones.push(ActiveZone {
        id: "test-hazard-1".into(),
        ability: "test-snare-only".into(),
        source: None,
        cast_level: None,
        geometry: ZoneGeometry::Area {
            shape: AreaShape::Sphere,
            size_ft: 10,
            width_ft: None,
        },
        origin: ZoneOrigin::Fixed {
            position: Position::Cell { x: 10, y: 10 },
            facing: None,
        },
        follow_caster: false,
        tags: vec![],
        dc: Some(13),
        remaining_rounds: Some(1),
        concentration: false,
        fired: BTreeMap::new(),
        created_round: 1,
        side: None,
        anchored: true,
        immune: vec![],
        manual: None,
        damage_pool_remaining: None,
        charge_stacks: 0,
    });
    log.clear();
    for _ in 0..3 {
        engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    }
    assert!(
        !state.zones.iter().any(|zone| zone.id == "test-hazard-1"),
        "sourceless zone must expire on the round wrap: {log:?}"
    );
    assert!(log
        .iter()
        .any(|line| line.contains("ZONE EXPIRED: test-hazard-1")));
    assert!(!log.iter().any(|line| line.contains("ZONE TRIGGER ERROR")));
}

#[test]
fn z39_unanchored_zone_collapses_at_caster_next_turn() {
    let mut state = default_state(false);
    cast_fixed(&mut state, "test-leave-field", "5,5");
    state.zones[0].anchored = false;
    state.zones[0].remaining_rounds = Some(1);

    let mut rng = seeded_rng(17);
    let mut log = Vec::new();
    for _ in 0..3 {
        engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    }
    assert!(
        state.zones.is_empty(),
        "unanchored zone must collapse: {log:?}"
    );
    assert!(
        log.iter().any(|line| line.contains(
            "ZONE EXPIRED: test-leave-field-1 (test-leave-field) (collapsed: not anchored)"
        )),
        "missing collapsed reason: {log:?}"
    );
}

// ---------------------------------------------------------------------------
// Z-40: `on_leave` fires on every way out.
// ---------------------------------------------------------------------------

#[test]
fn z40_walk_out_clears_condition_on_spatial_and_legacy_grids() {
    for spatial in [true, false] {
        let mut state = default_state(spatial);
        cast_fixed(&mut state, "test-leave-field", "5,5");
        give(&mut state, 1, "snared");
        assert!(has_condition(&state, 1, "snared"));
        let mut rng = seeded_rng(21);
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner's turn
        state.combatants[1].speed_left = 60;
        log.clear();
        engine::move_to(
            &mut state,
            "Runner",
            &engine::MoveTarget::Cell(10, 5),
            false,
            &mut rng,
            &mut log,
        )
        .unwrap();
        assert!(
            !has_condition(&state, 1, "snared"),
            "walking out must clear the zone condition (spatial={spatial}): {log:?}"
        );
        assert!(log
            .iter()
            .any(|line| line.contains("Runner is no longer snared (removed by effect)")));
    }
}

#[test]
fn z40_forced_push_out_clears_condition() {
    let mut state = default_state(true);
    cast_fixed(&mut state, "test-leave-field", "5,5");
    give(&mut state, 1, "snared");
    state.combatants[0].pose = Some(SpatialPose {
        cell: CellPos { x: 2, y: 5, z: 0 },
        footprint: Footprint::ONE,
        facing: None,
    });
    state.combatants[0].set_cell(2, 5, "floor");
    state.combatants[1].pose = Some(SpatialPose {
        cell: CellPos { x: 5, y: 5, z: 0 },
        footprint: Footprint::ONE,
        facing: None,
    });
    state.combatants[1].set_cell(5, 5, "floor");
    state.combatants[0].action_used = false;

    let mut rng = seeded_rng(25);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-shove-wave",
        &UseOptions {
            targets: vec!["Runner".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(
        !has_condition(&state, 1, "snared"),
        "being pushed out must clear the zone condition: {log:?}"
    );
}

#[test]
fn z40_carried_emanation_clears_condition() {
    let mut state = new_state(true, members((5, 5), (6, 5), (15, 5)));
    cast_self(&mut state, "test-follow-leave");
    give(&mut state, 1, "snared");
    state.combatants[0].speed_left = 200;

    let mut rng = seeded_rng(29);
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Caster",
        &engine::MoveTarget::Cell(11, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(
        !has_condition(&state, 1, "snared"),
        "the carried emanation leaving Runner must clear the condition: {log:?}"
    );
}

#[test]
fn z40_zone_expiry_clears_condition_before_the_expiry_line() {
    let mut state = default_state(false);
    cast_fixed(&mut state, "test-leave-field", "5,5");
    give(&mut state, 1, "snared");
    state.zones[0].remaining_rounds = Some(1);

    let mut rng = seeded_rng(33);
    let mut log = Vec::new();
    for _ in 0..3 {
        engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    }
    assert!(state.zones.is_empty());
    assert!(
        !has_condition(&state, 1, "snared"),
        "zone expiry must fire on_leave for current members: {log:?}"
    );
    let cleared = line_index(&log, "Runner is no longer snared (removed by effect)")
        .unwrap_or_else(|| panic!("missing condition clearing: {log:?}"));
    let expired = line_index(&log, "ZONE EXPIRED: test-leave-field-1")
        .unwrap_or_else(|| panic!("missing expiry line: {log:?}"));
    assert!(
        cleared < expired,
        "on_leave settles before the removal line: {log:?}"
    );
}

#[test]
fn z40_concentration_break_clears_condition() {
    let mut state = new_state(false, members((2, 5), (5, 5), (15, 5)));
    cast_self(&mut state, "test-follow-leave");
    state.combatants[0].set_cell(5, 5, "floor");
    give(&mut state, 1, "snared");

    let mut rng = seeded_rng(37);
    let mut log = Vec::new();
    engine::damage(&mut state, "Caster", "100", None, false, &mut rng, &mut log).unwrap();
    assert!(
        !has_condition(&state, 1, "snared"),
        "concentration break must fire on_leave for members: {log:?}"
    );
    assert!(!state.zones.iter().any(|zone| zone.concentration));
    assert!(log.iter().any(|line| line
        .contains("ZONE EXPIRED: test-follow-leave-1 (test-follow-leave) (concentration ended)")));
}

#[test]
fn z40_stays_inactive_while_inside_and_fires_twice_per_turn() {
    let mut state = default_state(true);
    cast_fixed(&mut state, "test-leave-note", "5,5");
    let mut rng = seeded_rng(41);
    let mut log = Vec::new();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner's turn
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // FarRaider
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Caster
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner (round 2)
    assert!(
        !log.iter().any(|line| line.contains("MANUAL: test leave")),
        "a creature that stays inside must not trigger on_leave: {log:?}"
    );

    state.combatants[1].speed_left = 60;
    log.clear();
    engine::move_to(
        &mut state,
        "Runner",
        &engine::MoveTarget::Cell(8, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    engine::move_to(
        &mut state,
        "Runner",
        &engine::MoveTarget::Cell(5, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    engine::move_to(
        &mut state,
        "Runner",
        &engine::MoveTarget::Cell(8, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        log.iter()
            .filter(|line| line.contains("MANUAL: test leave"))
            .count(),
        2,
        "leaving twice in one turn must trigger twice (fired is not consulted): {log:?}"
    );
}

#[test]
fn z40_leave_precedes_same_step_on_enter() {
    // A diamond radius-5 sphere covers one cell out; place A at (5,5) and B at
    // (8,5) so (6,5) is only in A and (7,5) is only in B. A single step then
    // leaves A and enters B in the same `fire_move`.
    let mut state = new_state(true, members((2, 5), (6, 5), (15, 5)));
    cast_fixed(&mut state, "test-leave-note", "5,5");
    cast_fixed(&mut state, "test-enter-note", "8,5");
    assert_eq!(state.zones.len(), 2);

    let mut rng = seeded_rng(45);
    let mut log = Vec::new();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner's turn
    state.combatants[1].speed_left = 60;
    log.clear();
    engine::move_to(
        &mut state,
        "Runner",
        &engine::MoveTarget::Cell(7, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    let left = line_index(&log, "MANUAL: test leave")
        .unwrap_or_else(|| panic!("missing A on_leave: {log:?}"));
    let entered = line_index(&log, "MANUAL: test enter")
        .unwrap_or_else(|| panic!("missing B on_enter: {log:?}"));
    assert!(
        left < entered,
        "on_leave must settle before the same step's on_enter: {log:?}"
    );
}

// ---------------------------------------------------------------------------
// Z-42: trigger failures leave a trace without failing the command.
// ---------------------------------------------------------------------------

#[test]
fn z42_turn_start_trigger_error_is_logged_and_later_zones_stop() {
    let mut state = default_state(false);
    for (id, ability) in [
        ("test-000-bad", "test-aaa-bad-trigger"),
        ("test-999-after", "test-zzz-after-note"),
    ] {
        state.zones.push(ActiveZone {
            id: id.into(),
            ability: ability.into(),
            source: Some("Caster".into()),
            cast_level: None,
            geometry: ZoneGeometry::Area {
                shape: AreaShape::Sphere,
                size_ft: 5,
                width_ft: None,
            },
            origin: ZoneOrigin::Fixed {
                position: Position::Cell { x: 5, y: 5 },
                facing: None,
            },
            follow_caster: false,
            tags: vec![],
            dc: Some(15),
            remaining_rounds: Some(10),
            concentration: false,
            fired: BTreeMap::new(),
            created_round: 1,
            side: None,
            anchored: true,
            immune: vec![],
            manual: None,
            damage_pool_remaining: None,
            charge_stacks: 0,
        });
    }

    let mut rng = seeded_rng(49);
    let mut log = Vec::new();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner's turn starts
    assert!(
        log.iter().any(|line| line.contains("ZONE TRIGGER ERROR:")),
        "a failed on_turn_start must be logged: {log:?}"
    );
    assert!(
        !log.iter().any(|line| line.contains("MANUAL: test after")),
        "zones later in id order must not fire after an error: {log:?}"
    );
    assert_eq!(
        state.turn, 1,
        "the next command must still advance the turn"
    );
}

// Z-42 (also Z-39 removal): a bad geometry makes membership judgement fail, but
// the zone still expires. The trigger error is logged before `ZONE EXPIRED`.
#[test]
fn z42_bad_geometry_expiry_logs_error_and_still_removes() {
    let mut state = default_state(false);
    state.zones.push(ActiveZone {
        id: "test-bad-geom".into(),
        ability: "test-leave-field".into(),
        source: Some("Caster".into()),
        cast_level: None,
        geometry: ZoneGeometry::Area {
            shape: AreaShape::Cone,
            size_ft: 15,
            width_ft: None,
        },
        origin: ZoneOrigin::Fixed {
            position: Position::Cell { x: 5, y: 5 },
            facing: None,
        },
        follow_caster: false,
        tags: vec![],
        dc: Some(15),
        remaining_rounds: Some(1),
        concentration: false,
        fired: BTreeMap::new(),
        created_round: 1,
        side: None,
        anchored: true,
        immune: vec![],
        manual: None,
        damage_pool_remaining: None,
        charge_stacks: 0,
    });

    let mut rng = seeded_rng(53);
    let mut log = Vec::new();
    for _ in 0..3 {
        engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    }
    assert!(
        !state.zones.iter().any(|zone| zone.id == "test-bad-geom"),
        "a trigger error must not block removal: {log:?}"
    );
    let error = line_index(&log, "ZONE TRIGGER ERROR:")
        .unwrap_or_else(|| panic!("missing trigger error: {log:?}"));
    let expired = line_index(
        &log,
        "ZONE EXPIRED: test-bad-geom (test-leave-field) (duration)",
    )
    .unwrap_or_else(|| panic!("missing expiry line: {log:?}"));
    assert!(
        error < expired,
        "the trigger error must be logged before the expiry line: {log:?}"
    );

    // It does not come back on later rounds.
    for _ in 0..3 {
        engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    }
    assert!(!state.zones.iter().any(|zone| zone.id == "test-bad-geom"));
}

// Z-40: the legacy forced-move loop (`apply_forced_move`) is another
// `zones::fire_move` caller; being pushed out must clear the condition there too.
#[test]
fn z40_forced_push_out_clears_condition_on_legacy_grid() {
    let mut state = default_state(false);
    cast_fixed(&mut state, "test-leave-field", "5,5");
    give(&mut state, 1, "snared");
    assert!(has_condition(&state, 1, "snared"));
    state.combatants[0].action_used = false;

    let mut rng = seeded_rng(57);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-shove-wave",
        &UseOptions {
            targets: vec!["Runner".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(
        !has_condition(&state, 1, "snared"),
        "legacy forced move out of the zone must clear the condition: {log:?}"
    );
    assert_eq!(
        state.combatants[1].position(),
        Position::Cell { x: 8, y: 5 },
        "Runner must be pushed 15 ft east"
    );
}

// Z-42 (also Z-40): `end_concentration_zones` is another `on_leave` removal
// path; a membership judgement failure is logged but the zone is still removed.
#[test]
fn z42_concentration_break_with_bad_geometry_still_removes_zone() {
    let mut state = default_state(false);
    state.zones.push(ActiveZone {
        id: "test-bad-conc-geom".into(),
        ability: "test-leave-field".into(),
        source: Some("Caster".into()),
        cast_level: None,
        geometry: ZoneGeometry::Area {
            shape: AreaShape::Cone,
            size_ft: 15,
            width_ft: None,
        },
        origin: ZoneOrigin::Fixed {
            position: Position::Cell { x: 5, y: 5 },
            facing: None,
        },
        follow_caster: false,
        tags: vec![],
        dc: Some(15),
        remaining_rounds: Some(10),
        concentration: true,
        fired: BTreeMap::new(),
        created_round: 1,
        side: None,
        anchored: true,
        immune: vec![],
        manual: None,
        damage_pool_remaining: None,
        charge_stacks: 0,
    });
    state.concentration.insert(
        "Caster".into(),
        ConcentrationState {
            ability: Some("test-leave-field".into()),
            round: 1,
            cast_level: None,
            immune_targets: Vec::new(),
        },
    );

    let mut rng = seeded_rng(59);
    let mut log = Vec::new();
    engine::damage(&mut state, "Caster", "100", None, false, &mut rng, &mut log).unwrap();

    assert!(
        !state
            .zones
            .iter()
            .any(|zone| zone.id == "test-bad-conc-geom"),
        "a membership failure must not block concentration-zone removal: {log:?}"
    );
    let error = line_index(&log, "ZONE TRIGGER ERROR:")
        .unwrap_or_else(|| panic!("missing trigger error: {log:?}"));
    let expired = line_index(
        &log,
        "ZONE EXPIRED: test-bad-conc-geom (test-leave-field) (concentration ended)",
    )
    .unwrap_or_else(|| panic!("missing concentration-expiry line: {log:?}"));
    assert!(
        error < expired,
        "the trigger error must be logged before the expiry line: {log:?}"
    );
    assert!(!state.concentration.contains_key("Caster"));
}
