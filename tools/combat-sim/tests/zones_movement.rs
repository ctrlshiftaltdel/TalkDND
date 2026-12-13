//! B2a-3: Persistent zone movement hooks, difficult terrain, speed halved,
//! fall landing, and wall height (`docs/SPELLCASTING.md` §11.4, §11.6, §11.7).
//!
//! Synthetic content only.

use combat_sim::content::schema::{
    Ability, ConditionDef, Creature, Encounter, Rules, Scene, ZoneTag,
};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, FallOptions, MoveTarget, UseOptions};
use combat_sim::space::{
    AreaShape, CellPos, Facing, FlightState, Footprint, Position, SpatialPose, VerticalState,
};
use combat_sim::state::{ActiveZone, EncounterState, NewEncounter, ZoneGeometry, ZoneOrigin};
use serde_json::{json, Value};

fn source() -> ContentSource {
    ContentSource::new("synthetic-zones-movement", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic movement zone content should deserialize")
}

fn spell_block(level: u8) -> Value {
    json!({
        "level": level,
        "school": "conjuration",
        "casting_time": {"amount": 1, "unit": "action"},
        "components": {"verbal": true}
    })
}

fn build_registry(scene_val: Value, members: Vec<Value>) -> ContentRegistry {
    let mut registry = ContentRegistry {
        ruleset: "5.5e-srd".into(),
        rules: Rules {
            concentration_condition: Some("concentrating".into()),
            ..Rules::default()
        },
        ..ContentRegistry::default()
    };

    let scene: Scene = from_value(scene_val);
    let scene_id = scene.id.clone();
    registry.scenes.insert(scene_id.clone(), scene, source());

    for cond in [
        json!({"id": "concentrating"}),
        json!({"id": "prone", "flags": ["stand_up_half_speed"]}),
        json!({"id": "slowed", "flags": ["speed_halved"]}),
        json!({"id": "zeroed", "flags": ["speed_zero"]}),
    ] {
        let def: ConditionDef = from_value(cond);
        registry.conditions.insert(def.id.clone(), def, source());
    }

    let abilities = vec![
        json!({
            "id": "test-enter-zone",
            "name": "Test Enter Zone",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-2", "amount": 1},
            "slot_level": 2,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "sphere", "radius": 10},
            "concentration": true,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "sphere", "radius": 10},
                "triggers": {
                    "on_enter": [{
                        "save": {
                            "ability": "dex",
                            "dc": "{spell_dc}",
                            "on_fail": [{"damage": {"dice": "2d6", "type": "fire"}}]
                        }
                    }]
                }
            },
            "spell": spell_block(2)
        }),
        json!({
            "id": "test-follow-aura",
            "name": "Test Follow Aura",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-3", "amount": 1},
            "slot_level": 3,
            "range": 0,
            "target": {"type": "self"},
            "area": {"shape": "emanation", "radius": 10},
            "concentration": true,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "emanation", "radius": 10},
                "follow_caster": true,
                "enter_on_moved_into": true,
                "tags": ["speed_halved"],
                "triggers": {
                    "on_enter": [{
                        "save": {
                            "ability": "wis",
                            "dc": "{spell_dc}",
                            "half": true,
                            "on_fail": [{"damage": {"dice": "3d8", "type": "radiant"}}]
                        }
                    }],
                    "on_turn_start": [{
                        "save": {
                            "ability": "wis",
                            "dc": "{spell_dc}",
                            "half": true,
                            "on_fail": [{"damage": {"dice": "3d8", "type": "radiant"}}]
                        }
                    }]
                }
            },
            "spell": spell_block(3)
        }),
        json!({
            "id": "test-thorns",
            "name": "Test Thorns",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-2", "amount": 1},
            "slot_level": 2,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "sphere", "radius": 15},
            "concentration": true,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "sphere", "radius": 15},
                "tags": ["difficult_terrain"],
                "triggers": {
                    "on_move": {
                        "per_feet": 5,
                        "effects": [{"damage": {"dice": "2d4", "type": "piercing"}}]
                    }
                }
            },
            "spell": spell_block(2)
        }),
        json!({
            "id": "test-cube-zone",
            "name": "Test Cube Zone",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-2", "amount": 1},
            "slot_level": 2,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "cube", "radius": 10},
            "concentration": false,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "cube", "radius": 10},
                "triggers": {
                    "on_appear": [{
                        "save": {
                            "ability": "dex",
                            "dc": "{spell_dc}",
                            "on_fail": [{"damage": {"dice": "1d6", "type": "acid"}}]
                        }
                    }]
                }
            },
            "spell": spell_block(2)
        }),
        json!({
            "id": "test-wall",
            "name": "Test Wall",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-4", "amount": 1},
            "slot_level": 4,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "line", "radius": 30},
            "concentration": true,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "line", "radius": 30},
                "height_ft": 20,
                "triggers": {
                    "on_turn_end": [{
                        "damage": {"dice": "2d8", "type": "fire"}
                    }]
                }
            },
            "spell": spell_block(4)
        }),
        json!({
            "id": "test-shove-wave",
            "name": "Test Shove Wave",
            "activation": "action",
            "range": 30,
            "target": {"type": "creature", "count": 1},
            "effects": [{"forced_move": {"distance": 15, "direction": "away"}}]
        }),
        json!({
            "id": "test-grasping-field",
            "name": "Test Grasping Field",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-2", "amount": 1},
            "slot_level": 2,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "sphere", "radius": 10},
            "concentration": false,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "sphere", "radius": 10},
                "tags": ["difficult_terrain"],
                "triggers": {
                    "on_enter": [{
                        "save": {
                            "ability": "dex",
                            "dc": "{spell_dc}",
                            "on_fail": [{"damage": {"dice": "2d6", "type": "fire"}}]
                        }
                    }],
                    "on_move": {
                        "per_feet": 5,
                        "effects": [{"damage": {"dice": "2d4", "type": "piercing"}}]
                    }
                }
            },
            "spell": spell_block(2)
        }),
        json!({
            "id": "test-slow-field",
            "name": "Test Slow Field",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-2", "amount": 1},
            "slot_level": 2,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "sphere", "radius": 20},
            "concentration": false,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "sphere", "radius": 20},
                "tags": ["speed_halved"]
            },
            "spell": spell_block(2)
        }),
        json!({
            "id": "test-grasp-zero",
            "name": "Test Grasp Zero",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-2", "amount": 1},
            "slot_level": 2,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "sphere", "radius": 10},
            "concentration": false,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "sphere", "radius": 10},
                "triggers": {
                    "on_enter": [{
                        "apply_condition": {"condition": "zeroed", "to": "target"}
                    }]
                }
            },
            "spell": spell_block(2)
        }),
        json!({
            "id": "test-orb-zone",
            "name": "Test Orb Zone",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-2", "amount": 1},
            "slot_level": 2,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "sphere", "radius": 10},
            "concentration": false,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "sphere", "radius": 10},
                "triggers": {
                    "on_enter": [{
                        "save": {
                            "ability": "dex",
                            "dc": "{spell_dc}",
                            "on_fail": [{"damage": {"dice": "1d6", "type": "fire"}}]
                        }
                    }],
                    "on_turn_start": [{
                        "save": {
                            "ability": "wis",
                            "dc": "{spell_dc}",
                            "on_fail": [{"damage": {"dice": "1d6", "type": "radiant"}}]
                        }
                    }]
                }
            },
            "spell": spell_block(2)
        }),
        json!({
            "id": "test-lethal-grasp",
            "name": "Test Lethal Grasp",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-2", "amount": 1},
            "slot_level": 2,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "sphere", "radius": 10},
            "concentration": false,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "sphere", "radius": 10},
                "triggers": {
                    "on_enter": [{"damage": {"dice": "4d6", "type": "fire"}}],
                    "on_move": {
                        "per_feet": 5,
                        "effects": [{"damage": {"dice": "2d4", "type": "piercing"}}]
                    }
                }
            },
            "spell": spell_block(2)
        }),
        json!({
            "id": "test-death-field",
            "name": "Test Death Field",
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
            "zone": {
                "area": {"shape": "sphere", "radius": 5},
                "triggers": {
                    "on_enter": [{"damage": {"dice": "4d6", "type": "fire"}}]
                }
            },
            "spell": spell_block(2)
        }),
    ];
    for val in abilities {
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
                "spell-slot-3": {"max": 3, "recharge": "long"},
                "spell-slot-4": {"max": 2, "recharge": "long"}
            },
            "actions": [
                {"ref": "test-enter-zone"},
                {"ref": "test-follow-aura"},
                {"ref": "test-thorns"},
                {"ref": "test-cube-zone"},
                {"ref": "test-wall"},
                {"ref": "test-shove-wave"},
                {"ref": "test-grasping-field"},
                {"ref": "test-slow-field"},
                {"ref": "test-grasp-zero"},
                {"ref": "test-orb-zone"},
                {"ref": "test-lethal-grasp"},
                {"ref": "test-death-field"}
            ]
        }),
        json!({
            "id": "runner", "name": "Runner", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 120, "speed": {"walk": 60, "fly": 60}, "init_bonus": 0,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
        json!({
            "id": "bystander", "name": "Bystander", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 120, "speed": {"walk": 30}, "init_bonus": -1,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
        json!({
            "id": "giant", "name": "Giant", "kind": "monster", "side": "enemy",
            "size": "huge", "ac": 12, "hp": 200, "speed": {"walk": 30}, "init_bonus": -2,
            "abilities": {"str": 18, "dex": 8, "con": 16, "int": 8, "wis": 10, "cha": 8}
        }),
    ];
    for val in creatures {
        let creature: Creature = from_value(val);
        registry
            .creatures
            .insert(creature.id.clone(), creature, source());
    }

    let encounter: Encounter = from_value(json!({
        "id": "move-fight",
        "name": "Move Fight",
        "scene": scene_id,
        "party_zone": "floor",
        "members": members
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    registry
}

fn state_from_scene(scene: Value, members: Vec<Value>) -> EncounterState {
    state_from_scene_party(scene, members, None)
}

fn state_from_scene_party(
    scene: Value,
    members: Vec<Value>,
    party_zone: Option<&str>,
) -> EncounterState {
    let registry = build_registry(scene, members);
    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "move-fight".into(),
            party: Vec::new(),
            party_zone: party_zone.map(str::to_string),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .unwrap();
    state.initiative = (0..state.combatants.len()).collect();
    state.round = 1;
    state.turn = 0;
    state
}

fn grid_state(members: Vec<Value>) -> EncounterState {
    let scene = json!({
        "id": "move-grid",
        "name": "Move Grid",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec!["...................."; 20]
        }
    });
    state_from_scene(scene, members)
}

/// A grid scene with no `cell_height_ft` and no spatial state: the legacy
/// 2D grid path (`move_to_at` and the legacy `zone_members_by_id` branch).
fn legacy_grid_state(members: Vec<Value>) -> EncounterState {
    let scene = json!({
        "id": "move-grid",
        "name": "Move Grid",
        "mode": "grid",
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec!["...................."; 20]
        }
    });
    state_from_scene(scene, members)
}

/// A one-cell-wide corridor along row 5 so a path cannot walk around a zone.
fn corridor_scene(with_cell_height: bool) -> Value {
    let mut rows = vec!["####################".to_string(); 11];
    rows[5] = "#..................#".to_string();
    let mut scene = json!({
        "id": "move-grid",
        "name": "Move Grid",
        "mode": "grid",
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}, "#": {"wall": true}},
            "rows": rows
        }
    });
    if with_cell_height {
        scene["cell_height_ft"] = json!(5);
    }
    scene
}

#[allow(clippy::too_many_arguments)]
fn push_fixed_zone(
    state: &mut EncounterState,
    id: &str,
    ability: &str,
    shape: AreaShape,
    size_ft: i32,
    origin: Position,
    tags: Vec<ZoneTag>,
) {
    state.zones.push(ActiveZone {
        id: id.into(),
        ability: ability.into(),
        source: Some("Caster".into()),
        cast_level: None,
        geometry: ZoneGeometry::Area {
            shape,
            size_ft,
            width_ft: None,
        },
        origin: ZoneOrigin::Fixed {
            position: origin,
            facing: None,
        },
        follow_caster: false,
        tags,
        dc: Some(15),
        remaining_rounds: Some(10),
        concentration: false,
        fired: Default::default(),
        created_round: 1,
        side: None,
        anchored: true,
        immune: vec![],
        manual: None,
        damage_pool_remaining: None,
        charge_stacks: 0,
    });
}

#[test]
fn z2_on_enter_fires_once_per_turn_on_reentry() {
    let mut state = grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [2, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [10, 5]}),
    ]);
    let mut rng = seeded_rng(10);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-enter-zone",
        &UseOptions {
            targets: vec!["7,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();

    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner's turn
    log.clear();

    // Move into zone (8,5), then out to (11,5), then back in to (8,5) on same turn
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(8, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(11, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(8, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();

    let enter_saves = log
        .iter()
        .filter(|l| l.contains("Runner DEX save:"))
        .count();
    assert_eq!(
        enter_saves, 1,
        "on_enter must fire once per (round, turn): {log:?}"
    );

    // A later turn is a fresh `fired` key: leaving and re-entering triggers again.
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Caster (round 2)
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner (round 2)
    log.clear();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(11, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(8, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner DEX save:"))
            .count(),
        1,
        "a new turn must re-arm on_enter: {log:?}"
    );
}

#[test]
fn z2_legacy_grid_on_enter_rearms_next_turn() {
    let mut state = legacy_grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [2, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [10, 5]}),
    ]);
    let mut rng = seeded_rng(11);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-enter-zone",
        &UseOptions {
            targets: vec!["7,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();

    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner's turn
    log.clear();

    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(8, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(11, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(8, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner DEX save:"))
            .count(),
        1,
        "legacy grid: on_enter must fire once per (round, turn): {log:?}"
    );

    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Caster (round 2)
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner (round 2)
    log.clear();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(11, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(8, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner DEX save:"))
            .count(),
        1,
        "legacy grid: a new turn must re-arm on_enter: {log:?}"
    );
    assert!(
        state.combatants[1].pose.is_none(),
        "the legacy path must not synthesize a stored pose"
    );
}

#[test]
fn z12_legacy_grid_difficult_terrain_doubles_cost_and_logs() {
    let mut state = legacy_grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [2, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [4, 5]}),
    ]);
    let mut rng = seeded_rng(31);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-thorns",
        &UseOptions {
            targets: vec!["7,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();

    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner
    let before_left = state.combatants[1].speed_left;
    log.clear();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(7, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        before_left - state.combatants[1].speed_left,
        30,
        "legacy 3 cells (15 ft) in difficult terrain must cost 30 ft: {log:?}"
    );
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("moves through difficult terrain (+5 ft)"))
            .count(),
        3,
        "legacy grid must log the per-step difficult terrain surcharge: {log:?}"
    );
}

#[test]
fn z12_legacy_overlapping_scene_and_zone_difficult_terrain_costs_once() {
    let scene = json!({
        "id": "move-grid",
        "name": "Move Grid",
        "mode": "grid",
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}, "#": {"wall": true}, "x": {"difficult": true}},
            "rows": [
                "########",
                "#..x...#",
                "########",
                "#.######",
                "########"
            ]
        }
    });
    let mut state = state_from_scene(
        scene,
        vec![
            json!({"creature": "caster", "name": "Caster", "pos": [1, 3]}),
            json!({"creature": "runner", "name": "Runner", "pos": [1, 1]}),
        ],
    );
    // Sphere radius 5 at (3,1) covers (2,1), (3,1), (4,1); (3,1) is also a
    // scene-difficult cell. The corridor forces the path through it.
    push_fixed_zone(
        &mut state,
        "thorns-1",
        "test-thorns",
        AreaShape::Sphere,
        5,
        Position::cell(3, 1),
        vec![ZoneTag::DifficultTerrain],
    );
    let mut rng = seeded_rng(32);
    let mut log = Vec::new();
    let before_left = state.combatants[1].speed_left;
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(4, 1),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        before_left - state.combatants[1].speed_left,
        30,
        "overlapping scene+zone difficult terrain must cost 10 ft once, not 15: {log:?}"
    );
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("moves through difficult terrain"))
            .count(),
        2,
        "only the two zone-only cells add a surcharge: {log:?}"
    );
}

#[test]
fn z15_zone_graph_sphere_on_enter_and_per_edge_on_move() {
    let scene = json!({
        "id": "zone-graph",
        "name": "Zone Graph",
        "mode": "zones",
        "zones": [{"id": "center"}, {"id": "near"}, {"id": "far"}],
        "edges": [
            {"a": "center", "b": "near", "distance": 15},
            {"a": "near", "b": "far", "distance": 15}
        ]
    });
    let mut state = state_from_scene_party(
        scene,
        vec![
            json!({"creature": "caster", "name": "Caster", "zone": "center"}),
            json!({"creature": "runner", "name": "Runner", "zone": "far"}),
        ],
        Some("center"),
    );
    // Sphere at `center` with a 15 ft radius includes `center` and `near`.
    push_fixed_zone(
        &mut state,
        "grasp-1",
        "test-grasping-field",
        AreaShape::Sphere,
        15,
        Position::zone("center"),
        vec![ZoneTag::DifficultTerrain],
    );
    let mut rng = seeded_rng(51);
    let mut log = Vec::new();
    let before_left = state.combatants[1].speed_left;
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Zone("near".into()),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        before_left - state.combatants[1].speed_left,
        30,
        "the 15 ft edge plus zone difficult terrain must cost 30 ft: {log:?}"
    );
    assert!(
        log.iter()
            .any(|l| l.contains("moves through difficult terrain (+15 ft)")),
        "zone graph difficult terrain must log the edge surcharge: {log:?}"
    );
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner DEX save:"))
            .count(),
        1,
        "moving from outside the radius into `near` must fire on_enter once: {log:?}"
    );
    assert_eq!(
        log.iter().filter(|l| l.contains("piercing (")).count(),
        3,
        "on_move must settle against the 15 ft edge distance, not the doubled cost: {log:?}"
    );
}

#[test]
fn z5_followed_emanation_sweeps_new_creatures() {
    let mut state = grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [2, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [7, 5]}),
        json!({"creature": "bystander", "name": "Bystander", "pos": [1, 5]}),
    ]);
    let mut rng = seeded_rng(20);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-follow-aura",
        &UseOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    log.clear();

    // Caster moves east to (6,5): sweeps Runner into emanation, leaves Bystander outside
    engine::move_to(
        &mut state,
        "Caster",
        &MoveTarget::Cell(6, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner WIS save:"))
            .count(),
        1,
        "newly swept Runner should trigger on_enter: {log:?}"
    );

    // Bystander's turn starts outside the moved aura -> must not trigger on_turn_start
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner
    log.clear();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Bystander
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Bystander WIS save:"))
            .count(),
        0,
        "Bystander left outside moved emanation must not trigger"
    );
}

#[test]
fn z12_difficult_terrain_doubles_cost_for_ground_not_flyers() {
    let mut state = grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [2, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [4, 5]}),
    ]);
    let mut rng = seeded_rng(30);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-thorns",
        &UseOptions {
            targets: vec!["7,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();

    // Grounded Runner moves 3 cells (15 ft) across difficult thorns -> 30 ft movement spent
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    let before_left = state.combatants[1].speed_left;
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(7, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        before_left - state.combatants[1].speed_left,
        30,
        "3 cells (15 ft) in difficult terrain zone must cost 30 ft"
    );

    // Flying Runner at 10 ft altitude moves 3 cells -> normal 15 ft cost
    state.combatants[1].vertical = Some(VerticalState {
        flight: FlightState::Flying,
        altitude_ft: 10,
        fall_distance_ft: 0,
    });
    state.combatants[1].pose = Some(SpatialPose {
        cell: CellPos { x: 7, y: 5, z: 10 },
        footprint: Footprint::ONE,
        facing: None,
    });
    let fly_before = state.combatants[1].speed_left;
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(10, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        fly_before - state.combatants[1].speed_left,
        15,
        "flying creature must ignore ground difficult terrain zone"
    );
}

#[test]
fn z13_z26_speed_halved_start_of_turn_mid_turn_and_condition_dedup() {
    let mut state = grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [5, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [6, 5]}),
        json!({"creature": "bystander", "name": "Bystander", "pos": [12, 5]}),
    ]);
    let mut rng = seeded_rng(40);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-follow-aura",
        &UseOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();

    // Z-13: Runner starts turn inside SpeedHalved zone -> speed 60 becomes 30
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    assert_eq!(state.combatants[1].speed_left, 30);

    // Condition + zone halving combines to a single halving (still 30, not 15)
    engine::add_condition(
        &mut state,
        "Runner",
        "slowed",
        &engine::AddConditionOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Bystander
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Caster
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner again
    assert_eq!(
        state.combatants[1].speed_left, 30,
        "condition + zone halving must halve only once"
    );

    // Z-26: Move Runner outside first (reset speed_left = 60, remove condition) and move in & out
    state.combatants[1].conditions.clear();
    state.combatants[1].set_cell(10, 5, "floor");
    state.combatants[1].speed_left = 60;
    log.clear();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(7, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    // 3 cells (15 ft) moved, entered SpeedHalved (-30) => 60 - 15 - 30 = 15
    assert_eq!(
        state.combatants[1].speed_left, 15,
        "mid-turn entry: {log:?}"
    );
    assert!(log.iter().any(|l| l.contains("-30 ft remaining movement")));

    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(10, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    // 3 cells (15 ft) moved, left SpeedHalved (+30) => 15 - 15 + 30 = 30
    assert_eq!(state.combatants[1].speed_left, 30, "mid-turn exit: {log:?}");
    assert!(log.iter().any(|l| l.contains("+30 ft remaining movement")));
}

#[test]
fn z15_zone_only_scene_approximates_radius_and_logs() {
    let scene = json!({
        "id": "zone-graph",
        "name": "Zone Graph",
        "mode": "zones",
        "zones": [{"id": "alpha"}, {"id": "beta"}],
        "edges": [{"a": "alpha", "b": "beta", "distance": 15}]
    });
    let registry = build_registry(
        scene,
        vec![
            json!({"creature": "caster", "name": "Caster", "zone": "alpha"}),
            json!({"creature": "runner", "name": "Runner", "zone": "alpha"}),
        ],
    );
    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "move-fight".into(),
            party: Vec::new(),
            party_zone: Some("alpha".into()),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .unwrap();
    state.initiative = vec![0, 1];
    state.round = 1;
    state.turn = 0;

    let mut rng = seeded_rng(50);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-follow-aura",
        &UseOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    log.clear();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner turn start in alpha
    assert!(
        log.iter()
            .any(|l| l.contains("a zone scene cannot express")),
        "expected zone-scene fallback log: {log:?}"
    );
    assert!(log.iter().any(|l| l.contains("Runner WIS save:")));
}

#[test]
fn z16_legacy_grid_cube_uses_synthetic_pose() {
    // No `cell_height_ft`, no pose, no vertical state: this is the legacy grid
    // path, so `zone_members_by_id` synthesizes a one-cell pose from the cell.
    let mut state = legacy_grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [2, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [7, 5]}),
        json!({"creature": "bystander", "name": "Bystander", "pos": [15, 15]}),
    ]);
    let mut rng = seeded_rng(60);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-cube-zone",
        &UseOptions {
            targets: vec!["7,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(log.iter().any(|l| l.contains("Runner DEX save:")));
    assert!(!log.iter().any(|l| l.contains("Bystander DEX save:")));
}

#[test]
fn z22_on_move_per_5ft_and_forced_move() {
    let mut state = grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [2, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [5, 5]}),
    ]);
    let mut rng = seeded_rng(70);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-thorns",
        &UseOptions {
            targets: vec!["7,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();

    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner
    let hp_before = state.combatants[1].hp;
    log.clear();
    // Move 3 cells (15 ft displacement, 30 ft movement cost) inside thorns -> 3x 2d4 piercing
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(8, 5),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    let ticks = log.iter().filter(|l| l.contains("piercing (")).count();
    assert_eq!(
        ticks, 3,
        "15 ft displacement must trigger on_move exactly 3 times: {log:?}"
    );
    assert!(state.combatants[1].hp < hp_before);

    // Forced move 15 ft away by Caster (spatial_forced_move)
    state.combatants[1].pose = Some(SpatialPose {
        cell: CellPos { x: 6, y: 5, z: 0 },
        footprint: Footprint::ONE,
        facing: None,
    });
    state.combatants[1].set_cell(6, 5, "floor");
    state.combatants[0].pose = Some(SpatialPose {
        cell: CellPos { x: 2, y: 5, z: 0 },
        footprint: Footprint::ONE,
        facing: None,
    });
    state.combatants[0].action_used = false;
    log.clear();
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
        log.iter().any(|l| l.contains("piercing (")),
        "forced move through thorns must trigger on_move: {log:?}"
    );
}

#[test]
fn z27_fall_landing_triggers_on_enter_not_on_move() {
    let mut state = grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [2, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [8, 5]}),
    ]);
    // Place Runner flying at 30 ft above (7,5)
    state.combatants[1].vertical = Some(VerticalState {
        flight: FlightState::Flying,
        altitude_ft: 30,
        fall_distance_ft: 0,
    });
    state.combatants[1].pose = Some(SpatialPose {
        cell: CellPos { x: 7, y: 5, z: 30 },
        footprint: Footprint::ONE,
        facing: None,
    });

    let mut rng = seeded_rng(80);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-enter-zone",
        &UseOptions {
            targets: vec!["7,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();
    log.clear();

    // Changing altitude without changing cells must not fire on_enter.
    engine::fly(&mut state, "Runner", 45, &mut log).unwrap();
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner DEX save:"))
            .count(),
        0,
        "changing altitude must not trigger on_enter: {log:?}"
    );
    log.clear();

    // Fall 30 ft into ground zone -> triggers on_enter once
    engine::apply_fall(
        &mut state,
        "Runner",
        &FallOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner DEX save:"))
            .count(),
        1,
        "fall landing inside zone must trigger on_enter once: {log:?}"
    );

    // Taking off from inside the zone is a vertical move of the same cell and
    // must not fire on_enter either.
    log.clear();
    engine::fly(&mut state, "Runner", 20, &mut log).unwrap();
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner DEX save:"))
            .count(),
        0,
        "take-off must not trigger on_enter: {log:?}"
    );
}

#[test]
fn z28_wall_height_excludes_high_flyer() {
    let mut state = grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [2, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [7, 4]}),
    ]);
    let mut rng = seeded_rng(90);
    let mut log = Vec::new();

    // Manually place a straight 20-ft-high wall centred at (7,5) with its
    // near-side normal facing east: the wall runs north-south through (7,5)
    // (DEC-B2-23), so (7,4) is inside it.
    state.zones.push(combat_sim::state::ActiveZone {
        id: "test-wall-1".into(),
        ability: "test-wall".into(),
        source: Some("Caster".into()),
        cast_level: Some(4),
        geometry: ZoneGeometry::Wall {
            length_ft: 30,
            height_ft: 20,
            ring: false,
        },
        origin: ZoneOrigin::Fixed {
            position: combat_sim::space::Position::Cell { x: 7, y: 5 },
            facing: Some(Facing::East),
        },
        follow_caster: false,
        tags: vec![],
        dc: Some(15),
        remaining_rounds: Some(10),
        concentration: true,
        fired: Default::default(),
        created_round: 1,
        side: None,
        anchored: true,
        immune: vec![],
        manual: None,
        damage_pool_remaining: None,
        charge_stacks: 0,
    });

    // Runner flying at 15 ft (< 20 ft wall height) -> takes fire damage on turn end
    state.combatants[1].vertical = Some(VerticalState {
        flight: FlightState::Flying,
        altitude_ft: 15,
        fall_distance_ft: 0,
    });
    state.combatants[1].pose = Some(SpatialPose {
        cell: CellPos { x: 7, y: 4, z: 15 },
        footprint: Footprint::ONE,
        facing: None,
    });
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner start
    log.clear();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner end
    assert!(
        log.iter().any(|l| l.contains("fire (")),
        "flyer at 15 ft (< 20 ft wall) must take wall damage: {log:?}"
    );

    // Runner flying at 25 ft (>= 20 ft wall height) -> safe above wall
    state.combatants[1].vertical = Some(VerticalState {
        flight: FlightState::Flying,
        altitude_ft: 25,
        fall_distance_ft: 0,
    });
    state.combatants[1].pose = Some(SpatialPose {
        cell: CellPos { x: 7, y: 4, z: 25 },
        footprint: Footprint::ONE,
        facing: None,
    });
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Caster
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner start
    log.clear();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner end
    assert!(
        !log.iter().any(|l| l.contains("fire (")),
        "flyer at 25 ft (>= 20 ft wall) must not take wall damage: {log:?}"
    );
}

#[test]
fn z22_legacy_forced_move_fires_zone_hooks() {
    let mut state = legacy_grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [3, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [4, 5]}),
    ]);
    push_fixed_zone(
        &mut state,
        "grasp-1",
        "test-grasping-field",
        AreaShape::Sphere,
        10,
        Position::cell(7, 5),
        vec![],
    );
    let mut rng = seeded_rng(71);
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
    assert_eq!(state.combatants[1].position(), Position::cell(7, 5));
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner DEX save:"))
            .count(),
        1,
        "legacy grid forced move must fire on_enter: {log:?}"
    );
    assert_eq!(
        log.iter().filter(|l| l.contains("piercing (")).count(),
        3,
        "legacy grid forced move over 15 ft must settle on_move per 5 ft: {log:?}"
    );
    assert!(
        state.combatants[1].pose.is_none(),
        "the legacy forced-move loop must not synthesize a stored pose"
    );
}

#[test]
fn z22_zone_graph_forced_move_fires_zone_hooks() {
    let scene = json!({
        "id": "zone-graph",
        "name": "Zone Graph",
        "mode": "zones",
        "zones": [{"id": "a"}, {"id": "b"}, {"id": "c"}],
        "edges": [
            {"a": "a", "b": "b", "distance": 10},
            {"a": "b", "b": "c", "distance": 10}
        ]
    });
    let mut state = state_from_scene_party(
        scene,
        vec![
            json!({"creature": "caster", "name": "Caster", "zone": "a"}),
            json!({"creature": "runner", "name": "Runner", "zone": "b"}),
        ],
        Some("a"),
    );
    push_fixed_zone(
        &mut state,
        "grasp-1",
        "test-grasping-field",
        AreaShape::Sphere,
        5,
        Position::zone("c"),
        vec![],
    );
    let mut rng = seeded_rng(72);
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
    assert_eq!(state.combatants[1].position(), Position::zone("c"));
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner DEX save:"))
            .count(),
        1,
        "zone graph forced move must fire on_enter: {log:?}"
    );
    assert_eq!(
        log.iter().filter(|l| l.contains("piercing (")).count(),
        2,
        "zone graph forced move over a 10 ft edge must settle on_move twice: {log:?}"
    );
}

#[test]
fn z26_spatial_stops_when_zone_slowdown_exhausts_budget() {
    let mut state = state_from_scene(
        corridor_scene(true),
        vec![
            json!({"creature": "caster", "name": "Caster", "pos": [1, 5]}),
            json!({"creature": "runner", "name": "Runner", "pos": [2, 5]}),
        ],
    );
    let mut rng = seeded_rng(73);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-slow-field",
        &UseOptions {
            targets: vec!["10,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner
    assert_eq!(state.combatants[1].speed_left, 60);
    log.clear();
    // Enter the 20 ft-radius field after 20 ft (-30), then 10 ft are left: two
    // more steps reach (8,5); a third step cannot be paid.
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(14, 5),
        true,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(state.combatants[1].position(), Position::cell(8, 5));
    assert_eq!(
        state.combatants[1].speed_left, 0,
        "zone slowdown must stop at the last affordable cell, never negative: {log:?}"
    );
    assert!(
        log.iter()
            .any(|l| l.contains("stops at (8,5) after a zone reduced")),
        "expected a budget-stop log line: {log:?}"
    );
}

#[test]
fn z34_spatial_speed_zero_stops_at_first_entering_cell() {
    let mut state = state_from_scene(
        corridor_scene(true),
        vec![
            json!({"creature": "caster", "name": "Caster", "pos": [1, 5]}),
            json!({"creature": "runner", "name": "Runner", "pos": [2, 5]}),
        ],
    );
    let mut rng = seeded_rng(74);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-grasp-zero",
        &UseOptions {
            targets: vec!["10,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner
    log.clear();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(14, 5),
        true,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(state.combatants[1].position(), Position::cell(8, 5));
    assert!(
        state.combatants[1]
            .conditions
            .iter()
            .any(|active| active.condition == "zeroed"),
        "the entering cell must apply the speed-zero condition"
    );
    assert!(
        log.iter().any(|l| l.contains("can no longer move")),
        "expected an early-stop log line: {log:?}"
    );
}

#[test]
fn z34_legacy_speed_zero_stops_at_first_entering_cell() {
    let mut state = state_from_scene(
        corridor_scene(false),
        vec![
            json!({"creature": "caster", "name": "Caster", "pos": [1, 5]}),
            json!({"creature": "runner", "name": "Runner", "pos": [2, 5]}),
        ],
    );
    let mut rng = seeded_rng(75);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-grasp-zero",
        &UseOptions {
            targets: vec!["10,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner
    log.clear();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(14, 5),
        true,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(state.combatants[1].position(), Position::cell(8, 5));
    assert!(
        state.combatants[1]
            .conditions
            .iter()
            .any(|active| active.condition == "zeroed"),
        "the legacy entering cell must apply the speed-zero condition"
    );
    assert!(
        log.iter().any(|l| l.contains("can no longer move")),
        "expected an early-stop log line: {log:?}"
    );
    assert!(
        state.combatants[1].pose.is_none(),
        "the legacy path must not synthesize a stored pose"
    );
}

#[test]
fn z2_huge_body_entering_sphere_fires_on_enter() {
    let mut state = grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [1, 5]}),
        json!({"creature": "giant", "name": "Giant", "pos": [2, 5]}),
    ]);
    let mut rng = seeded_rng(76);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-enter-zone",
        &UseOptions {
            targets: vec!["10,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();
    log.clear();
    // Anchor stays outside the 10 ft sphere, but the 3x3 body reaches into it
    // only at (6,5).
    engine::move_to(
        &mut state,
        "Giant",
        &MoveTarget::Cell(6, 5),
        true,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(state.combatants[1].position(), Position::cell(6, 5));
    assert_eq!(
        log.iter().filter(|l| l.contains("Giant DEX save:")).count(),
        1,
        "a huge body overlapping the sphere must fire on_enter once: {log:?}"
    );
}

#[test]
fn z3_b3_hovering_flyer_membership_is_consistent() {
    let mut state = grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [1, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [10, 5]}),
    ]);
    state.combatants[1].vertical = Some(VerticalState {
        flight: FlightState::Hovering,
        altitude_ft: 4,
        fall_distance_ft: 0,
    });
    state.combatants[1].pose = Some(SpatialPose {
        cell: CellPos { x: 10, y: 5, z: 4 },
        footprint: Footprint::ONE,
        facing: None,
    });
    let mut rng = seeded_rng(77);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-orb-zone",
        &UseOptions {
            targets: vec!["10,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();
    log.clear();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner WIS save:"))
            .count(),
        1,
        "the turn hook must see the hovering flyer inside the sphere: {log:?}"
    );
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner DEX save:"))
            .count(),
        0,
        "no on_enter yet"
    );

    // Land during a different turn key so `fired` cannot mask an on_enter.
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Caster (round 2)
    log.clear();
    engine::apply_fall(
        &mut state,
        "Runner",
        &FallOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner DEX save:"))
            .count(),
        0,
        "landing must treat the flyer as already inside and not fire on_enter: {log:?}"
    );
}

#[test]
fn z22_spatial_forced_move_stops_after_lethal_on_enter() {
    let mut state = grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [3, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [4, 5]}),
    ]);
    state.combatants[1].hp = 1;
    push_fixed_zone(
        &mut state,
        "death-1",
        "test-death-field",
        AreaShape::Sphere,
        5,
        Position::cell(7, 5),
        vec![],
    );
    let mut rng = seeded_rng(78);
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
    assert_eq!(
        state.combatants[1].position(),
        Position::cell(6, 5),
        "the push must stop on the cell where the lethal on_enter fired: {log:?}"
    );
    assert!(
        state.combatants[1].is_dead() || state.combatants[1].hp <= 0,
        "the lethal area hook must leave the target at 0 HP"
    );
}

#[test]
fn z22_on_move_stops_after_lethal_tick_in_zone_graph() {
    let scene = json!({
        "id": "zone-graph",
        "name": "Zone Graph",
        "mode": "zones",
        "zones": [{"id": "a"}, {"id": "b"}],
        "edges": [{"a": "a", "b": "b", "distance": 15}]
    });
    let mut state = state_from_scene_party(
        scene,
        vec![
            json!({"creature": "caster", "name": "Caster", "zone": "a"}),
            json!({"creature": "runner", "name": "Runner", "zone": "a"}),
        ],
        Some("a"),
    );
    push_fixed_zone(
        &mut state,
        "thorns-1",
        "test-thorns",
        AreaShape::Sphere,
        15,
        Position::zone("a"),
        vec![ZoneTag::DifficultTerrain],
    );
    state.combatants[1].hp = 1;
    let mut rng = seeded_rng(79);
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Zone("b".into()),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        log.iter().filter(|l| l.contains("piercing (")).count(),
        1,
        "a 15 ft edge must stop settling on_move after the lethal first tick: {log:?}"
    );
    assert!(
        state.combatants[1].is_dead() || state.combatants[1].hp <= 0,
        "the target must be at 0 HP"
    );
}

#[test]
fn z34_pre_move_speed_zero_is_rejected_without_side_effects() {
    for (label, with_height) in [("legacy", false), ("spatial", true)] {
        let mut state = state_from_scene(
            corridor_scene(with_height),
            vec![
                json!({"creature": "caster", "name": "Caster", "pos": [1, 5]}),
                json!({"creature": "runner", "name": "Runner", "pos": [2, 5]}),
            ],
        );
        let mut rng = seeded_rng(105);
        let mut log = Vec::new();
        engine::add_condition(
            &mut state,
            "Runner",
            "zeroed",
            &engine::AddConditionOptions::default(),
            &mut rng,
            &mut log,
        )
        .unwrap();
        engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner turn
        let before_position = state.combatants[1].position();
        let before_left = state.combatants[1].speed_left;
        log.clear();
        let error = engine::move_to(
            &mut state,
            "Runner",
            &MoveTarget::Cell(9, 5),
            true,
            &mut rng,
            &mut log,
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("cannot move"),
            "{label}: expected a cannot-move error, got {error}"
        );
        assert_eq!(
            state.combatants[1].position(),
            before_position,
            "{label}: a rejected move must not change position"
        );
        assert_eq!(
            state.combatants[1].speed_left, before_left,
            "{label}: a rejected move must not spend movement"
        );
        assert!(
            !log.iter().any(|l| l.contains("moves")),
            "{label}: a rejected move must not log movement: {log:?}"
        );
    }
}

#[test]
fn z22_lethal_on_enter_does_not_settle_on_move() {
    for (label, with_height) in [("legacy", false), ("spatial", true)] {
        let mut state = state_from_scene(
            corridor_scene(with_height),
            vec![
                json!({"creature": "caster", "name": "Caster", "pos": [1, 5]}),
                json!({"creature": "runner", "name": "Runner", "pos": [2, 5]}),
            ],
        );
        push_fixed_zone(
            &mut state,
            "lethal-1",
            "test-lethal-grasp",
            AreaShape::Sphere,
            10,
            Position::cell(10, 5),
            vec![],
        );
        state.combatants[1].hp = 1;
        let mut rng = seeded_rng(106);
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner turn
        log.clear();
        engine::move_to(
            &mut state,
            "Runner",
            &MoveTarget::Cell(12, 5),
            true,
            &mut rng,
            &mut log,
        )
        .unwrap();
        assert_eq!(
            state.combatants[1].position(),
            Position::cell(8, 5),
            "{label}: the mover must stop on the entering cell: {log:?}"
        );
        assert!(
            state.combatants[1].is_dead() || state.combatants[1].hp <= 0,
            "{label}: the lethal on_enter must leave the mover at 0 HP"
        );
        assert_eq!(
            log.iter().filter(|l| l.contains("piercing (")).count(),
            0,
            "{label}: a lethal on_enter must not settle on_move in the same step: {log:?}"
        );
    }
}

#[test]
fn z3_b3_hover_at_ten_feet_over_sphere_center_membership() {
    let scene = json!({
        "id": "move-grid",
        "name": "Move Grid",
        "mode": "grid",
        "cell_height_ft": 15,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec!["...................."; 20]
        }
    });
    let mut state = state_from_scene(
        scene,
        vec![
            json!({"creature": "caster", "name": "Caster", "pos": [1, 5]}),
            json!({"creature": "runner", "name": "Runner", "pos": [10, 5]}),
        ],
    );
    state.combatants[1].vertical = Some(VerticalState {
        flight: FlightState::Hovering,
        altitude_ft: 10,
        fall_distance_ft: 0,
    });
    state.combatants[1].pose = Some(SpatialPose {
        cell: CellPos { x: 10, y: 5, z: 10 },
        footprint: Footprint::ONE,
        facing: None,
    });
    let mut rng = seeded_rng(107);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-orb-zone",
        &UseOptions {
            targets: vec!["10,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();
    log.clear();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Runner
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner WIS save:"))
            .count(),
        1,
        "the turn hook must see the flyer at z=10 inside the sphere: {log:?}"
    );
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner DEX save:"))
            .count(),
        0,
        "no on_enter yet"
    );

    // Land during a different turn key so `fired` cannot mask an on_enter.
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Caster (round 2)
    log.clear();
    engine::apply_fall(
        &mut state,
        "Runner",
        &FallOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        log.iter()
            .filter(|l| l.contains("Runner DEX save:"))
            .count(),
        0,
        "landing from z=10 must treat the flyer as already inside: {log:?}"
    );
}
