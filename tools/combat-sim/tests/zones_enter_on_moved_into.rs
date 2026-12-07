//! B2a-4b: `enter_on_moved_into` controls whether an origin sweep counts as a
//! creature entering the zone (`docs/SPELLCASTING.md` §11.3, §11.4; Z-52).
//!
//! Synthetic content only. Engine-level so the test can drive `move_to` and
//! `plan/apply_move_zone` and observe the exact trigger sequence.

use combat_sim::content::schema::{Ability, ConditionDef, Creature, Encounter, Rules, Scene};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, MoveTarget, UseOptions};
use combat_sim::state::{EncounterState, NewEncounter};
use serde_json::{json, Value};

fn source() -> ContentSource {
    ContentSource::new("synthetic-zones-sweep", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic sweep content should deserialize")
}

fn spell_block(level: u8) -> Value {
    json!({
        "level": level,
        "school": "conjuration",
        "casting_time": {"amount": 1, "unit": "action"},
        "components": {"verbal": true}
    })
}

fn aura_ability(id: &str, enter_on_moved_into: bool) -> Value {
    let mut zone = json!({
        "area": {"shape": "emanation", "radius": 10},
        "follow_caster": true,
        "triggers": {
            "on_enter": [{"apply_condition": {"condition": "snared"}}],
            "on_turn_start": [{"apply_condition": {"condition": "snared"}}],
            "on_leave": [{"remove_condition": {"condition": "snared"}}]
        }
    });
    if enter_on_moved_into {
        zone["enter_on_moved_into"] = json!(true);
    }
    json!({
        "id": id,
        "name": id,
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": "spell-slot-2", "amount": 1},
        "slot_level": 2,
        "range": 0,
        "target": {"type": "self"},
        "area": {"shape": "emanation", "radius": 10},
        "concentration": false,
        "duration": {"minutes": 1},
        "effects": [],
        "zone": zone,
        "spell": spell_block(2)
    })
}

fn field_ability(id: &str, enter_on_moved_into: bool) -> Value {
    let mut zone = json!({
        "area": {"shape": "sphere", "radius": 5},
        "move": {"activation": "action", "max_ft": 60},
        "triggers": {
            "on_enter": [{"apply_condition": {"condition": "snared"}}],
            "on_leave": [{"remove_condition": {"condition": "snared"}}]
        }
    });
    if enter_on_moved_into {
        zone["enter_on_moved_into"] = json!(true);
    }
    json!({
        "id": id,
        "name": id,
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": "spell-slot-2", "amount": 1},
        "slot_level": 2,
        "range": 60,
        "target": {"type": "zone"},
        "area": {"shape": "sphere", "radius": 5},
        "concentration": false,
        "duration": {"minutes": 1},
        "effects": [],
        "zone": zone,
        "spell": spell_block(2)
    })
}

fn registry(caster: (i32, i32), foe: (i32, i32)) -> ContentRegistry {
    let mut registry = ContentRegistry {
        ruleset: "5.5e-srd".into(),
        rules: Rules::default(),
        ..ContentRegistry::default()
    };
    let scene: Scene = from_value(json!({
        "id": "sweep-grid",
        "name": "Sweep Grid",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec!["...................."; 20]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    for cond in [json!({"id": "snared"})] {
        let def: ConditionDef = from_value(cond);
        registry.conditions.insert(def.id.clone(), def, source());
    }
    for ability in [
        aura_ability("test-aura-default", false),
        aura_ability("test-aura-enter", true),
        field_ability("test-field-default", false),
        field_ability("test-field-enter", true),
    ] {
        let ability: Ability = from_value(ability);
        registry
            .abilities
            .insert(ability.id.clone(), ability, source());
    }
    for creature in [
        json!({
            "id": "caster", "name": "Caster", "kind": "pc", "side": "party",
            "level": 5, "ac": 14, "hp": 50, "speed": {"walk": 30}, "init_bonus": 2, "prof": 3,
            "abilities": {"str": 10, "dex": 12, "con": 14, "int": 10, "wis": 16, "cha": 10},
            "spellcasting": {"ability": "wis", "dc": 15, "attack": 7},
            "resources": {"spell-slot-2": {"max": 5, "recharge": "long"}},
            "actions": [
                {"ref": "test-aura-default"},
                {"ref": "test-aura-enter"},
                {"ref": "test-field-default"},
                {"ref": "test-field-enter"}
            ]
        }),
        json!({
            "id": "foe", "name": "Foe", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 100, "speed": {"walk": 30}, "init_bonus": 0,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
    ] {
        let creature: Creature = from_value(creature);
        registry
            .creatures
            .insert(creature.id.clone(), creature, source());
    }
    let encounter: Encounter = from_value(json!({
        "id": "sweep-fight",
        "name": "Sweep Fight",
        "scene": "sweep-grid",
        "party_zone": "floor",
        "members": [
            {"creature": "caster", "name": "Caster", "side": "party",
             "zone": "floor", "pos": [caster.0, caster.1]},
            {"creature": "foe", "name": "Foe", "side": "enemy",
             "zone": "floor", "pos": [foe.0, foe.1]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    registry
}

/// Caster at `caster`, Foe at `foe`; Caster's turn.
fn state(caster: (i32, i32), foe: (i32, i32)) -> EncounterState {
    let registry = registry(caster, foe);
    let options = NewEncounter {
        encounter: "sweep-fight".into(),
        party: Vec::new(),
        party_zone: Some("floor".into()),
        adds: Vec::new(),
    };
    let mut state = EncounterState::from_encounter(registry, &options).expect("state builds");
    assert_eq!(state.combatants.len(), 2, "two encounter members");
    state.initiative = vec![0, 1];
    state.round = 1;
    state.turn = 0;
    state
}

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn has(state: &EncounterState, name: &str, condition: &str) -> bool {
    state.combatants[index(state, name)]
        .conditions
        .iter()
        .any(|active| active.condition == condition)
}

fn set_ready(state: &mut EncounterState, name: &str) {
    let actor = index(state, name);
    state.combatants[actor].action_used = false;
    state.combatants[actor].bonus_action_used = false;
    state.combatants[actor].speed_left = 60;
}

fn cast(state: &mut EncounterState, ability: &str, center: Option<&str>) {
    let mut rng = seeded_rng(7);
    let mut log = Vec::new();
    let options = match center {
        Some(center) => UseOptions {
            targets: vec![center.to_string()],
            ..UseOptions::default()
        },
        None => UseOptions::default(),
    };
    engine::use_ability(state, "Caster", ability, &options, &mut rng, &mut log).expect("cast");
}

// ---------------------------------------------------------------------------
// Followed emanation sweep.
// ---------------------------------------------------------------------------

#[test]
fn z52_carried_emanation_default_does_not_fire_on_enter_when_swept() {
    let mut state = state((0, 5), (5, 5));
    cast(&mut state, "test-aura-default", None);
    set_ready(&mut state, "Caster");
    let mut rng = seeded_rng(11);
    let mut log = Vec::new();
    // Move within the 10 ft radius of the stationary Foe.
    engine::move_to(
        &mut state,
        "Caster",
        &MoveTarget::Cell(4, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(
        !has(&state, "Foe", "snared"),
        "the default data must not treat a sweep as entering: {log:?}"
    );

    // A creature that leaves the swept area still triggers `on_leave`.
    let foe = index(&state, "Foe");
    engine::add_condition(
        &mut state,
        "Foe",
        "snared",
        &engine::AddConditionOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(has(&state, "Foe", "snared"));
    set_ready(&mut state, "Caster");
    engine::move_to(
        &mut state,
        "Caster",
        &MoveTarget::Cell(0, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(
        !has(&state, "Foe", "snared"),
        "leaving the carried emanation clears the condition: {log:?}"
    );
    assert_eq!(state.combatants[foe].conditions.len(), 0, "{log:?}");
}

#[test]
fn z52_carried_emanation_enter_on_moved_into_fires_once_per_turn() {
    let mut state = state((0, 5), (5, 5));
    cast(&mut state, "test-aura-enter", None);
    set_ready(&mut state, "Caster");
    let mut rng = seeded_rng(13);
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Caster",
        &MoveTarget::Cell(4, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(
        has(&state, "Foe", "snared"),
        "enter_on_moved_into sweeps Foe in: {log:?}"
    );
    let applied = log
        .iter()
        .filter(|line| line.contains("Foe is now snared"))
        .count();
    assert_eq!(applied, 1, "{log:?}");

    // Move out and back in the same turn: `on_leave` clears the condition, but
    // the `fired` key stops `on_enter` from settling again this turn.
    set_ready(&mut state, "Caster");
    engine::move_to(
        &mut state,
        "Caster",
        &MoveTarget::Cell(0, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(!has(&state, "Foe", "snared"), "left the aura: {log:?}");
    set_ready(&mut state, "Caster");
    engine::move_to(
        &mut state,
        "Caster",
        &MoveTarget::Cell(4, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(
        !has(&state, "Foe", "snared"),
        "a second sweep in the same turn must not re-apply: {log:?}"
    );
    assert_eq!(
        log.iter()
            .filter(|line| line.contains("Foe is now snared"))
            .count(),
        1,
        "on_enter settled exactly once this turn: {log:?}"
    );
}

// ---------------------------------------------------------------------------
// `zone move` sweep.
// ---------------------------------------------------------------------------

fn move_zone(state: &mut EncounterState, ability: &str, destination: &str) -> Vec<String> {
    set_ready(state, "Caster");
    state.round += 1; // a later turn than `created_round`
    let id = state
        .zones
        .iter()
        .find(|zone| zone.ability == ability)
        .expect("zone")
        .id
        .clone();
    let plan = engine::plan_move_zone(state, &id, destination).expect("plan");
    let mut rng = seeded_rng(17);
    let mut log = Vec::new();
    engine::apply_move_zone(state, &plan, &mut rng, &mut log).expect("apply");
    log
}

#[test]
fn z52_zone_move_default_does_not_fire_on_enter_when_swept() {
    let mut state = state((0, 0), (5, 0));
    cast(&mut state, "test-field-default", Some("10,10"));
    let log = move_zone(&mut state, "test-field-default", "5,0");
    assert!(
        !has(&state, "Foe", "snared"),
        "the default data must not fire on_enter on `zone move`: {log:?}"
    );
    assert_eq!(
        state.combatants[0].action_used, true,
        "the move paid the action"
    );

    // A creature that leaves the moved zone still triggers `on_leave`.
    let mut rng = seeded_rng(19);
    let mut log = Vec::new();
    engine::add_condition(
        &mut state,
        "Foe",
        "snared",
        &engine::AddConditionOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    let log = move_zone(&mut state, "test-field-default", "10,10");
    assert!(
        !has(&state, "Foe", "snared"),
        "moving the zone away fires on_leave: {log:?}"
    );
}

#[test]
fn z52_zone_move_enter_on_moved_into_fires_on_enter() {
    let mut state = state((0, 0), (5, 0));
    cast(&mut state, "test-field-enter", Some("10,10"));
    let log = move_zone(&mut state, "test-field-enter", "5,0");
    assert!(
        has(&state, "Foe", "snared"),
        "enter_on_moved_into fires on_enter for `zone move`: {log:?}"
    );
    assert_eq!(
        log.iter()
            .filter(|line| line.contains("Foe is now snared"))
            .count(),
        1,
        "{log:?}"
    );
}
