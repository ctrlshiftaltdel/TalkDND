//! B2a-3: Persistent zone movement hooks, difficult terrain, speed halved,
//! fall landing, and wall height (`docs/SPELLCASTING.md` §11.4, §11.6, §11.7).
//!
//! Synthetic content only.

use combat_sim::content::schema::{Ability, ConditionDef, Creature, Encounter, Rules, Scene};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, FallOptions, MoveTarget, UseOptions};
use combat_sim::space::{CellPos, Facing, FlightState, Footprint, SpatialPose, VerticalState};
use combat_sim::state::{EncounterState, NewEncounter, ZoneGeometry, ZoneOrigin};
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
                {"ref": "test-shove-wave"}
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
    let registry = build_registry(scene, members);
    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "move-fight".into(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
        },
    )
    .unwrap();
    state.initiative = (0..state.combatants.len()).collect();
    state.round = 1;
    state.turn = 0;
    state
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
    let mut state = grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [2, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [7, 5]}),
        json!({"creature": "bystander", "name": "Bystander", "pos": [15, 15]}),
    ]);
    // Ensure no spatial pose is stored (legacy grid path)
    for c in &mut state.combatants {
        c.pose = None;
    }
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
}

#[test]
fn z28_wall_height_excludes_high_flyer() {
    let mut state = grid_state(vec![
        json!({"creature": "caster", "name": "Caster", "pos": [2, 5]}),
        json!({"creature": "runner", "name": "Runner", "pos": [8, 5]}),
    ]);
    let mut rng = seeded_rng(90);
    let mut log = Vec::new();

    // Manually place a straight 20-ft-high wall at (7,5) facing east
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
    });

    // Runner flying at 15 ft (< 20 ft wall height) -> takes fire damage on turn end
    state.combatants[1].vertical = Some(VerticalState {
        flight: FlightState::Flying,
        altitude_ft: 15,
        fall_distance_ft: 0,
    });
    state.combatants[1].pose = Some(SpatialPose {
        cell: CellPos { x: 8, y: 5, z: 15 },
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
        cell: CellPos { x: 8, y: 5, z: 25 },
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
