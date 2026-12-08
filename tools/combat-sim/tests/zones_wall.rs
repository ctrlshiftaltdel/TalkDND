//! B2a-4c: wall placement, `--ring` / `--side` / `--facing`, and the
//! `on_turn_end_side` trigger (`docs/SPELLCASTING.md` §11.1.5, §11.3, §11.4;
//! Z-53–Z-57).
//!
//! Synthetic content only.

use std::collections::BTreeSet;

use combat_sim::content::check::check;
use combat_sim::content::schema::{
    Ability, ConditionDef, Creature, Encounter, Rules, Scene, ZoneSide,
};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, MoveTarget, UseOptions, ZoneCastOptions};
use combat_sim::space::{CellPos, Facing, Footprint, Position, SpatialPose};
use combat_sim::state::{EncounterState, NewEncounter, ZoneGeometry, ZoneOrigin};
use serde_json::{json, Value};

fn source() -> ContentSource {
    ContentSource::new("synthetic-zones-wall", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic wall zone content should deserialize")
}

fn spell_block(level: u8, upcast: Option<(u32, &str)>) -> Value {
    let mut block = json!({
        "level": level,
        "school": "conjuration",
        "casting_time": {"amount": 1, "unit": "action"},
        "components": {"verbal": true}
    });
    if let Some((slot, dice)) = upcast {
        block["upcast"] = json!({"text": "higher slot", "dice_by_level": {slot.to_string(): dice}});
    }
    block
}

fn damage(dice: &str) -> Value {
    json!({"damage": {"dice": dice, "type": "fire"}})
}

fn save(dice: &str) -> Value {
    json!({"save": {"ability": "dex", "dc": "{spell_dc}", "half": true,
                    "on_fail": [{"damage": {"dice": dice, "type": "fire"}}]}})
}

fn wall_abilities() -> Vec<Value> {
    vec![
        // Z-53 / Z-54 / Z-55: placement probes through `on_appear`.
        json!({
            "id": "test-wall-appear",
            "name": "Test Wall Appear",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-4", "amount": 1},
            "slot_level": 4,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "line", "radius": 60},
            "concentration": false,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "line", "radius": 60},
                "height_ft": 20,
                "triggers": {"on_appear": [damage("1d1")]}
            },
            "spell": spell_block(4, None)
        }),
        // Z-56: a straight wall whose damage depends on the selected side.
        json!({
            "id": "test-wall-side",
            "name": "Test Wall Side",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-4", "amount": 1},
            "slot_level": 4,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "line", "radius": 60},
            "concentration": false,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "line", "radius": 60},
                "height_ft": 20,
                "triggers": {
                    "on_turn_end_side": {"within_ft": 10, "effects": [damage("1d1")]}
                }
            },
            "spell": spell_block(4, None)
        }),
        // Z-55 / Z-56: data `ring: true` means the zone is always a ring.
        json!({
            "id": "test-ring-side",
            "name": "Test Ring Side",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-4", "amount": 1},
            "slot_level": 4,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "line", "radius": 20},
            "concentration": false,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "line", "radius": 20},
                "ring": true,
                "height_ft": 20,
                "triggers": {
                    "on_turn_end_side": {"within_ft": 10, "effects": [damage("1d1")]}
                }
            },
            "spell": spell_block(4, None)
        }),
        // Z-55 / Z-56: a ring that carries its own diameter (DEC-B2-24).
        json!({
            "id": "test-ring-diameter",
            "name": "Test Ring Diameter",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-4", "amount": 1},
            "slot_level": 4,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "line", "radius": 60},
            "concentration": false,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "line", "radius": 60},
                "ring_diameter_ft": 20,
                "height_ft": 20,
                "triggers": {"on_appear": [damage("1d1")]}
            },
            "spell": spell_block(4, None)
        }),
        // Z-57: three scalable main-damage instances.
        json!({
            "id": "test-wall-upcast",
            "name": "Test Wall Upcast",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-4", "amount": 1},
            "slot_level": 4,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "line", "radius": 60},
            "concentration": false,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "line", "radius": 60},
                "height_ft": 20,
                "triggers": {
                    "on_appear": [save("5d8")],
                    "on_enter": [save("5d8")],
                    "on_turn_end_side": {"within_ft": 10, "effects": [save("5d8")]}
                }
            },
            "spell": spell_block(4, Some((5, "6d8")))
        }),
        // R2: the chosen-side tick and per-foot tick are bare `Damage`.
        json!({
            "id": "test-wall-bare-upcast",
            "name": "Test Wall Bare Upcast",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-4", "amount": 1},
            "slot_level": 4,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "line", "radius": 60},
            "concentration": false,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {
                "area": {"shape": "line", "radius": 60},
                "height_ft": 20,
                "triggers": {
                    "on_appear": [save("5d8")],
                    "on_enter": [save("5d8")],
                    "on_move": {"per_feet": 5, "effects": [damage("5d8")]},
                    "on_turn_end_side": {"within_ft": 10, "effects": [damage("5d8")]}
                }
            },
            "spell": spell_block(4, Some((5, "6d8")))
        }),
        // Non-line zones for the negative paths.
        json!({
            "id": "test-sphere-field",
            "name": "Test Sphere Field",
            "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-4", "amount": 1},
            "slot_level": 4,
            "range": 60,
            "target": {"type": "zone"},
            "area": {"shape": "sphere", "radius": 10},
            "concentration": false,
            "duration": {"minutes": 1},
            "effects": [],
            "zone": {"area": {"shape": "sphere", "radius": 10}, "triggers": {}},
            "spell": spell_block(4, None)
        }),
    ]
}

fn probe(x: i32, y: i32) -> String {
    format!("P_{x:02}_{y:02}")
}

fn registry(members: Vec<Value>) -> ContentRegistry {
    let mut registry = ContentRegistry {
        ruleset: "5.5e-srd".into(),
        rules: Rules {
            concentration_condition: Some("concentrating".into()),
            ..Rules::default()
        },
        ..ContentRegistry::default()
    };

    let scene: Scene = from_value(json!({
        "id": "wall-grid",
        "name": "Wall Grid",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec![".".repeat(40); 40]
        }
    }));
    let scene_id = scene.id.clone();
    registry.scenes.insert(scene_id.clone(), scene, source());

    let concentrating: ConditionDef = from_value(json!({"id": "concentrating"}));
    registry
        .conditions
        .insert(concentrating.id.clone(), concentrating, source());

    let ids: Vec<String> = wall_abilities()
        .into_iter()
        .map(|value| {
            let ability: Ability = from_value(value);
            let id = ability.id.clone();
            registry.abilities.insert(id.clone(), ability, source());
            id
        })
        .collect();

    let caster_actions: Vec<Value> = ids.iter().map(|id| json!({"ref": id})).collect();
    let creatures = vec![
        json!({
            "id": "test-caster", "name": "Caster", "kind": "pc", "side": "party",
            "level": 9, "ac": 14, "hp": 60, "speed": {"walk": 30}, "init_bonus": 2, "prof": 4,
            "abilities": {"str": 10, "dex": 12, "con": 14, "int": 10, "wis": 16, "cha": 10},
            "spellcasting": {"ability": "wis", "dc": 15, "attack": 7},
            "resources": {
                "spell-slot-4": {"max": 6, "recharge": "long"},
                "spell-slot-5": {"max": 2, "recharge": "long"}
            },
            "actions": caster_actions
        }),
        json!({
            "id": "test-probe", "name": "Probe", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 200, "speed": {"walk": 30}, "init_bonus": 0,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
    ];
    for value in creatures {
        let creature: Creature = from_value(value);
        registry
            .creatures
            .insert(creature.id.clone(), creature, source());
    }

    let encounter: Encounter = from_value(json!({
        "id": "wall-fight",
        "name": "Wall Fight",
        "scene": scene_id,
        "party_zone": "floor",
        "members": members
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    registry
}

fn wall_state(caster: (i32, i32), probes: &[(i32, i32)]) -> EncounterState {
    let mut members = vec![json!({
        "creature": "test-caster",
        "name": "Caster",
        "pos": [caster.0, caster.1]
    })];
    for &(x, y) in probes {
        members.push(json!({
            "creature": "test-probe",
            "name": probe(x, y),
            "pos": [x, y]
        }));
    }
    let content = registry(members);
    let mut state = EncounterState::from_encounter(
        content,
        &NewEncounter {
            encounter: "wall-fight".into(),
            party: Vec::new(),
            party_zone: Some("floor".into()),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .unwrap();
    state.initiative = (0..state.combatants.len()).collect();
    state.round = 1;
    state.turn = 0;
    for combatant in &mut state.combatants {
        combatant.pose = match combatant.position() {
            Position::Cell { x, y } => Some(SpatialPose {
                cell: CellPos { x, y, z: 0 },
                footprint: Footprint::ONE,
                facing: None,
            }),
            Position::Zone { .. } => None,
        };
    }
    state
}

fn cast(
    state: &mut EncounterState,
    ability: &str,
    center: &str,
    slot: Option<i32>,
    zone: ZoneCastOptions,
) -> anyhow::Result<Vec<String>> {
    let mut rng = seeded_rng(11);
    let mut log = Vec::new();
    engine::use_ability(
        state,
        "Caster",
        ability,
        &UseOptions {
            targets: vec![center.to_string()],
            slot_level: slot,
            zone,
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )?;
    Ok(log)
}

fn hit_names(log: &[String]) -> BTreeSet<String> {
    log.iter()
        .filter(|line| line.contains("damage"))
        .filter_map(|line| line.split_whitespace().next())
        .filter(|word| word.starts_with("P_"))
        .map(str::to_string)
        .collect()
}

/// End one turn for every combatant currently in the encounter.
fn run_turns(state: &mut EncounterState, turns: usize) -> Vec<String> {
    let mut rng = seeded_rng(23);
    let mut log = Vec::new();
    for _ in 0..turns {
        engine::next_turn(state, &mut rng, &mut log).unwrap();
    }
    log
}

fn fixed_origin(state: &EncounterState) -> (Position, Option<Facing>) {
    match &state.zones[0].origin {
        ZoneOrigin::Fixed { position, facing } => (position.clone(), *facing),
        ZoneOrigin::Caster { .. } => panic!("wall zones have a fixed origin"),
    }
}

fn slot_current(state: &EncounterState, index: usize, resource: &str) -> i32 {
    state.combatants[index]
        .resources
        .get(resource)
        .map(|resource| resource.current)
        .unwrap_or(0)
}

fn check_ability_value(value: Value) -> (usize, String) {
    let mut registry = ContentRegistry {
        rules: from_value(json!({})),
        ..ContentRegistry::default()
    };
    let ability: Ability = from_value(value);
    registry
        .abilities
        .insert(ability.id.clone(), ability, source());
    let report = check(&registry);
    let errors = report.errors().count();
    let text = report
        .issues
        .iter()
        .map(|issue| format!("{:?}: {}", issue.severity, issue.message))
        .collect::<Vec<_>>()
        .join("\n");
    (errors, text)
}

// ---------------------------------------------------------------------------
// Z-53: default straight-wall placement.
// ---------------------------------------------------------------------------

#[test]
fn z53_default_straight_wall_is_centred_and_perpendicular_to_the_caster() {
    // Caster north of the target: the default near-side normal points north, so
    // the wall runs east-west through the centre point.
    let candidates: Vec<(i32, i32)> = (8..=21)
        .flat_map(|x| (8..=12).map(move |y| (x, y)))
        .collect();
    let mut state = wall_state((14, 2), &candidates);
    let log = cast(
        &mut state,
        "test-wall-appear",
        "14,10",
        None,
        ZoneCastOptions::default(),
    )
    .expect("straight wall casts");

    let (origin, facing) = fixed_origin(&state);
    assert_eq!(origin, Position::Cell { x: 14, y: 10 });
    assert_eq!(facing, Some(Facing::North), "default near normal -> caster");

    let expected: BTreeSet<String> = (9..=20).map(|x| probe(x, 10)).collect();
    assert_eq!(
        hit_names(&log),
        expected,
        "wall covers ceil(60/5) cells through the centre"
    );

    // The old radial wall started one cell south of the centre and ran south.
    let old_radial = probe(14, 11);
    assert!(
        !hit_names(&log).contains(&old_radial),
        "the new placement must differ from the old radial wall: {log:?}"
    );
    assert!(
        hit_names(&log).contains(&probe(14, 10)),
        "centre cell is inside"
    );
}

// ---------------------------------------------------------------------------
// Z-54: `--facing`.
// ---------------------------------------------------------------------------

#[test]
fn z54_facing_rotates_the_wall_axis_and_bad_shapes_fail_cleanly() {
    let candidates: Vec<(i32, i32)> = (12..=16)
        .flat_map(|x| (3..=18).map(move |y| (x, y)))
        .collect();
    let mut state = wall_state((14, 2), &candidates);
    let log = cast(
        &mut state,
        "test-wall-appear",
        "14,10",
        None,
        ZoneCastOptions {
            facing: Some(Facing::East),
            ..ZoneCastOptions::default()
        },
    )
    .expect("explicit facing casts");

    let (_, facing) = fixed_origin(&state);
    assert_eq!(facing, Some(Facing::East));
    let expected: BTreeSet<String> = (5..=16).map(|y| probe(14, y)).collect();
    assert_eq!(
        hit_names(&log),
        expected,
        "east near normal puts the wall on the y axis"
    );

    // A non-line zone rejects `--facing` before the slot is paid.
    let mut sphere = wall_state((14, 2), &[]);
    let caster = sphere.find_index("Caster").unwrap();
    let before = slot_current(&sphere, caster, "spell-slot-4");
    let error = cast(
        &mut sphere,
        "test-sphere-field",
        "14,10",
        None,
        ZoneCastOptions {
            facing: Some(Facing::East),
            ..ZoneCastOptions::default()
        },
    )
    .expect_err("--facing on a sphere must fail");
    assert!(error.to_string().contains("line"), "{error}");
    assert!(sphere.zones.is_empty());
    assert_eq!(slot_current(&sphere, caster, "spell-slot-4"), before);
}

// ---------------------------------------------------------------------------
// Z-55: `--ring` and data `ring: true`.
// ---------------------------------------------------------------------------

#[test]
fn z55_ring_option_and_ring_data_place_a_ring_wall() {
    let candidates = [(14, 10), (14, 5), (14, 4), (14, 3)];
    let mut state = wall_state((14, 2), &candidates);
    let log = cast(
        &mut state,
        "test-wall-appear",
        "14,10",
        None,
        ZoneCastOptions {
            ring: true,
            ..ZoneCastOptions::default()
        },
    )
    .expect("--ring casts");
    match state.zones[0].geometry {
        ZoneGeometry::Wall {
            ring, length_ft, ..
        } => {
            assert!(ring);
            assert_eq!(
                length_ft, 60,
                "without ring_diameter_ft the ring keeps the historical length_ft diameter"
            );
        }
        ZoneGeometry::Area { .. } => panic!("line shape must become a wall"),
    }
    let hits = hit_names(&log);
    assert!(
        !hits.contains(&probe(14, 10)),
        "the ring leaves its centre empty"
    );
    assert!(
        hits.contains(&probe(14, 5)),
        "25 ft is inside the 30 ft ring band"
    );
    assert!(hits.contains(&probe(14, 4)), "30 ft is the outer ring");
    assert!(!hits.contains(&probe(14, 3)), "35 ft is outside the ring");

    // A data ring diameter overrides the straight length when --ring is used.
    let ring_probes = [(14, 10), (14, 9), (14, 8), (14, 7)];
    let mut sized = wall_state((14, 2), &ring_probes);
    let log = cast(
        &mut sized,
        "test-ring-diameter",
        "14,10",
        None,
        ZoneCastOptions {
            ring: true,
            ..ZoneCastOptions::default()
        },
    )
    .expect("--ring with ring_diameter_ft casts");
    match sized.zones[0].geometry {
        ZoneGeometry::Wall {
            ring, length_ft, ..
        } => {
            assert!(ring);
            assert_eq!(length_ft, 20, "ring_diameter_ft is the ring diameter");
        }
        ZoneGeometry::Area { .. } => panic!("line shape must become a wall"),
    }
    let hits = hit_names(&log);
    assert!(!hits.contains(&probe(14, 10)), "the 20 ft ring is hollow");
    assert!(hits.contains(&probe(14, 9)), "5 ft is the inner ring");
    assert!(hits.contains(&probe(14, 8)), "10 ft is the outer ring");
    assert!(!hits.contains(&probe(14, 7)), "15 ft is outside");

    // Without --ring the same data is a 60 ft straight wall.
    let mut straight = wall_state((14, 2), &[]);
    cast(
        &mut straight,
        "test-ring-diameter",
        "14,10",
        None,
        ZoneCastOptions::default(),
    )
    .expect("straight cast");
    match straight.zones[0].geometry {
        ZoneGeometry::Wall {
            ring, length_ft, ..
        } => {
            assert!(!ring);
            assert_eq!(length_ft, 60, "a straight wall uses area.radius");
        }
        ZoneGeometry::Area { .. } => panic!("line shape must become a wall"),
    }

    // Data `ring: true` needs no option.
    let mut forced = wall_state((14, 2), &candidates);
    cast(
        &mut forced,
        "test-ring-side",
        "14,10",
        None,
        ZoneCastOptions {
            side: Some(ZoneSide::Near),
            ..ZoneCastOptions::default()
        },
    )
    .expect("data ring casts");
    match forced.zones[0].geometry {
        ZoneGeometry::Wall { ring, .. } => assert!(ring, "data ring: true is always a ring"),
        ZoneGeometry::Area { .. } => panic!("line shape must become a wall"),
    }

    // A non-line zone rejects `--ring` with zero side effects.
    let mut sphere = wall_state((14, 2), &[]);
    let caster = sphere.find_index("Caster").unwrap();
    let before = slot_current(&sphere, caster, "spell-slot-4");
    let error = cast(
        &mut sphere,
        "test-sphere-field",
        "14,10",
        None,
        ZoneCastOptions {
            ring: true,
            ..ZoneCastOptions::default()
        },
    )
    .expect_err("--ring on a sphere must fail");
    assert!(error.to_string().contains("line"), "{error}");
    assert!(sphere.zones.is_empty());
    assert_eq!(slot_current(&sphere, caster, "spell-slot-4"), before);
}

// ---------------------------------------------------------------------------
// Z-56: `--side` and `on_turn_end_side`.
// ---------------------------------------------------------------------------

#[test]
fn z56_side_band_settles_only_the_selected_side_and_wall() {
    // Straight wall through (14,10) running east-west; near is north.
    let probes = [(14, 8), (14, 12), (14, 7), (14, 10)];
    let mut near = wall_state((14, 2), &probes);
    cast(
        &mut near,
        "test-wall-side",
        "14,10",
        None,
        ZoneCastOptions {
            side: Some(ZoneSide::Near),
            ..ZoneCastOptions::default()
        },
    )
    .expect("near side casts");
    let log = run_turns(&mut near, 5);
    let hit = hit_names(&log);
    assert!(
        hit.contains(&probe(14, 8)),
        "near side within 10 ft: {log:?}"
    );
    assert!(hit.contains(&probe(14, 10)), "inside the wall: {log:?}");
    assert!(
        !hit.contains(&probe(14, 12)),
        "far side is untouched: {log:?}"
    );
    assert!(!hit.contains(&probe(14, 7)), "beyond 10 ft: {log:?}");

    let mut far = wall_state((14, 2), &probes);
    cast(
        &mut far,
        "test-wall-side",
        "14,10",
        None,
        ZoneCastOptions {
            side: Some(ZoneSide::Far),
            ..ZoneCastOptions::default()
        },
    )
    .expect("far side casts");
    let log = run_turns(&mut far, 5);
    let hit = hit_names(&log);
    assert!(
        hit.contains(&probe(14, 12)),
        "far side within 10 ft: {log:?}"
    );
    assert!(hit.contains(&probe(14, 10)), "inside the wall: {log:?}");
    assert!(
        !hit.contains(&probe(14, 8)),
        "near side is untouched: {log:?}"
    );

    // Ring: near is the inside, far is the outside.
    let ring_probes = [(14, 10), (14, 12), (14, 14)];
    let mut ring_near = wall_state((14, 2), &ring_probes);
    cast(
        &mut ring_near,
        "test-ring-side",
        "14,10",
        None,
        ZoneCastOptions {
            side: Some(ZoneSide::Near),
            ..ZoneCastOptions::default()
        },
    )
    .expect("ring near casts");
    let log = run_turns(&mut ring_near, 4);
    let hit = hit_names(&log);
    assert!(hit.contains(&probe(14, 10)), "ring near is inside: {log:?}");
    assert!(hit.contains(&probe(14, 12)), "ring wall itself: {log:?}");
    assert!(
        !hit.contains(&probe(14, 14)),
        "ring far is outside: {log:?}"
    );

    let mut ring_far = wall_state((14, 2), &ring_probes);
    cast(
        &mut ring_far,
        "test-ring-side",
        "14,10",
        None,
        ZoneCastOptions {
            side: Some(ZoneSide::Far),
            ..ZoneCastOptions::default()
        },
    )
    .expect("ring far casts");
    let log = run_turns(&mut ring_far, 4);
    let hit = hit_names(&log);
    assert!(hit.contains(&probe(14, 14)), "ring far is outside: {log:?}");
    assert!(hit.contains(&probe(14, 12)), "ring wall itself: {log:?}");
    assert!(
        !hit.contains(&probe(14, 10)),
        "ring near is untouched: {log:?}"
    );
}

#[test]
fn z56_missing_side_fails_before_the_slot_and_content_check_rejects_bad_bands() {
    let mut state = wall_state((14, 2), &[]);
    let caster = state.find_index("Caster").unwrap();
    let before = slot_current(&state, caster, "spell-slot-4");
    let error = cast(
        &mut state,
        "test-wall-side",
        "14,10",
        None,
        ZoneCastOptions::default(),
    )
    .expect_err("a side trigger without a side must fail");
    assert!(error.to_string().contains("--side"), "{error}");
    assert!(state.zones.is_empty());
    assert_eq!(slot_current(&state, caster, "spell-slot-4"), before);

    let base = json!({
        "id": "test-bad-side",
        "name": "Test Bad Side",
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": "spell-slot-4", "amount": 1},
        "slot_level": 4,
        "range": 60,
        "target": {"type": "zone"},
        "area": {"shape": "line", "radius": 60},
        "concentration": false,
        "duration": {"minutes": 1},
        "effects": [],
        "zone": {
            "area": {"shape": "line", "radius": 60},
            "height_ft": 20,
            "triggers": {"on_turn_end_side": {"within_ft": 10, "effects": []}}
        },
        "spell": {"level": 4, "school": "conjuration",
                  "casting_time": {"amount": 1, "unit": "action"},
                  "components": {"verbal": true}}
    });

    let mut non_line = base.clone();
    non_line["area"] = json!({"shape": "sphere", "radius": 10});
    non_line["zone"]["area"] = json!({"shape": "sphere", "radius": 10});
    non_line["zone"]
        .as_object_mut()
        .unwrap()
        .remove("height_ft");
    let (errors, text) = check_ability_value(non_line);
    assert!(
        errors > 0 && text.contains("on_turn_end_side"),
        "non-line side trigger: {text}"
    );

    let mut zero = base.clone();
    zero["zone"]["triggers"]["on_turn_end_side"]["within_ft"] = json!(0);
    let (errors, text) = check_ability_value(zero);
    assert!(
        errors > 0 && text.contains("positive multiple of 5"),
        "{text}"
    );

    let mut odd = base;
    odd["zone"]["triggers"]["on_turn_end_side"]["within_ft"] = json!(7);
    let (errors, text) = check_ability_value(odd);
    assert!(
        errors > 0 && text.contains("positive multiple of 5"),
        "{text}"
    );

    // ring_diameter_ft is line-only and a positive multiple of 5.
    let ring_base = json!({
        "id": "test-bad-ring-diameter",
        "name": "Test Bad Ring Diameter",
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": "spell-slot-4", "amount": 1},
        "slot_level": 4,
        "range": 60,
        "target": {"type": "zone"},
        "area": {"shape": "line", "radius": 60},
        "concentration": false,
        "duration": {"minutes": 1},
        "effects": [],
        "zone": {
            "area": {"shape": "line", "radius": 60},
            "ring_diameter_ft": 20,
            "height_ft": 20,
            "triggers": {}
        },
        "spell": {"level": 4, "school": "conjuration",
                  "casting_time": {"amount": 1, "unit": "action"},
                  "components": {"verbal": true}}
    });
    let (errors, text) = check_ability_value(ring_base.clone());
    assert_eq!(errors, 0, "valid ring diameter: {text}");

    let mut sphere_diameter = ring_base.clone();
    sphere_diameter["area"] = json!({"shape": "sphere", "radius": 10});
    sphere_diameter["zone"]["area"] = json!({"shape": "sphere", "radius": 10});
    sphere_diameter["zone"]
        .as_object_mut()
        .unwrap()
        .remove("height_ft");
    let (errors, text) = check_ability_value(sphere_diameter);
    assert!(
        errors > 0 && text.contains("ring_diameter_ft"),
        "non-line ring diameter: {text}"
    );

    let mut zero_diameter = ring_base.clone();
    zero_diameter["zone"]["ring_diameter_ft"] = json!(0);
    let (errors, text) = check_ability_value(zero_diameter);
    assert!(
        errors > 0 && text.contains("positive multiple of 5"),
        "{text}"
    );

    let mut odd_diameter = ring_base;
    odd_diameter["zone"]["ring_diameter_ft"] = json!(7);
    let (errors, text) = check_ability_value(odd_diameter);
    assert!(
        errors > 0 && text.contains("positive multiple of 5"),
        "{text}"
    );
}

// ---------------------------------------------------------------------------
// Z-57: upcasting replaces all three main-damage instances.
// ---------------------------------------------------------------------------

#[test]
fn z57_upcast_replaces_appear_enter_and_side_dice() {
    let mut state = wall_state((14, 2), &[(14, 10), (14, 8)]);
    let log = cast(
        &mut state,
        "test-wall-upcast",
        "14,10",
        Some(5),
        ZoneCastOptions {
            side: Some(ZoneSide::Near),
            ..ZoneCastOptions::default()
        },
    )
    .expect("upcast wall casts");
    assert_eq!(state.zones[0].cast_level, Some(5));
    assert!(
        log.iter().any(|line| line.contains("6d8")),
        "on_appear scales to 6d8: {log:?}"
    );

    // Walking into the wall fires `on_enter` at the upcast dice.
    let mut rng = seeded_rng(31);
    let mut move_log = Vec::new();
    engine::move_to(
        &mut state,
        &probe(14, 8),
        &MoveTarget::Cell(15, 10),
        false,
        &mut rng,
        &mut move_log,
    )
    .unwrap();
    assert!(
        move_log.iter().any(|line| line.contains("6d8")),
        "on_enter scales to 6d8: {move_log:?}"
    );

    // End the mover's turn inside the wall: `on_turn_end_side` scales too.
    let mut turn_log = Vec::new();
    for _ in 0..4 {
        engine::next_turn(&mut state, &mut rng, &mut turn_log).unwrap();
    }
    assert!(
        turn_log.iter().any(|line| line.contains("6d8")),
        "on_turn_end_side scales to 6d8: {turn_log:?}"
    );

    // R2: a bare `Damage` on the side and per-foot triggers also scales.
    let mut bare = wall_state((14, 2), &[(14, 10), (14, 8)]);
    let log = cast(
        &mut bare,
        "test-wall-bare-upcast",
        "14,10",
        Some(5),
        ZoneCastOptions {
            side: Some(ZoneSide::Near),
            ..ZoneCastOptions::default()
        },
    )
    .expect("bare-damage upcast wall casts");
    assert!(
        log.iter().any(|line| line.contains("6d8")),
        "bare on_appear save scales to 6d8: {log:?}"
    );
    let mut rng = seeded_rng(33);
    let mut move_log = Vec::new();
    engine::move_to(
        &mut bare,
        &probe(14, 8),
        &MoveTarget::Cell(15, 10),
        false,
        &mut rng,
        &mut move_log,
    )
    .unwrap();
    assert!(
        move_log.iter().any(|line| line.contains("6d8")),
        "bare on_enter save scales to 6d8: {move_log:?}"
    );
    let mut step_log = Vec::new();
    engine::move_to(
        &mut bare,
        &probe(14, 8),
        &MoveTarget::Cell(16, 10),
        false,
        &mut rng,
        &mut step_log,
    )
    .unwrap();
    assert!(
        step_log.iter().any(|line| line.contains("6d8")),
        "bare on_move Damage scales to 6d8: {step_log:?}"
    );
    let mut turn_log = Vec::new();
    for _ in 0..4 {
        engine::next_turn(&mut bare, &mut rng, &mut turn_log).unwrap();
    }
    assert!(
        turn_log.iter().any(|line| line.contains("6d8")),
        "bare on_turn_end_side Damage scales to 6d8: {turn_log:?}"
    );
}
