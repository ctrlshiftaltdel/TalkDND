use combat_sim::content::schema::{
    AbilityName, Creature, Effect, Encounter, Scene, SpellSchool, ZoneTag,
};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, MoveTarget, UseOptions, ZoneCastOptions};
use combat_sim::space::{
    AreaShape, CellPos, FlightState, Footprint, Position, SpatialPose, VerticalState,
};
use combat_sim::state::{EncounterState, NewEncounter};
use serde_json::{json, Value};

const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);

fn source() -> ContentSource {
    ContentSource::new("synthetic-b3d", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic B3d content should deserialize")
}

fn load_real_edition(edition: &str) -> ContentRegistry {
    let manifest = match edition {
        "2014" => RULES_2014,
        "2024" => RULES_2024,
        other => panic!("unknown edition `{other}`"),
    };
    ContentSources {
        campaign: Some(manifest.into()),
        ..ContentSources::default()
    }
    .load()
    .unwrap_or_else(|e| panic!("real {edition} content should load: {e:#}"))
}

type ActorSpec<'a> = (&'a str, &'a str, [i32; 2], i32, bool);

fn build_grid_encounter(
    edition: &str,
    caster_pos: [i32; 2],
    actors: &[ActorSpec<'_>], // (name, side, pos, hp, flying)
) -> EncounterState {
    let mut registry = load_real_edition(edition);

    let scene: Scene = from_value(json!({
        "id": "b3d-arena",
        "name": "B3d Arena",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec![".".repeat(30); 24]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    let caster: Creature = from_value(json!({
        "id": "b3d-caster",
        "name": "Caster",
        "kind": "pc",
        "side": "party",
        "level": 9,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "prof": 4,
        "abilities": {"str": 10, "dex": 12, "con": 14, "int": 18, "wis": 18, "cha": 12},
        "spellcasting": {"ability": "int", "attack": 8, "dc": 16},
        "resources": {
            "spell-slot-3": {"max": 3, "recharge": "long"},
            "spell-slot-4": {"max": 3, "recharge": "long"},
            "spell-slot-5": {"max": 4, "recharge": "long"}
        },
        "actions": [
            {"ref": "plant-growth"},
            {"ref": "wind-wall"},
            {"ref": "wall-of-force"},
            {"ref": "wall-of-stone"},
            {"ref": "antilife-shell"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let mut members = vec![json!({
        "creature": "b3d-caster",
        "name": "Caster",
        "pos": caster_pos
    })];
    for &(name, side, pos, hp, flying) in actors {
        let id = format!("b3d-{}", name.to_ascii_lowercase());
        let speed = if flying {
            json!({"walk": 30, "fly": 60})
        } else {
            json!({"walk": 60})
        };
        let actor: Creature = from_value(json!({
            "id": id,
            "name": name,
            "kind": "monster",
            "side": side,
            "ac": 12,
            "hp": hp,
            "speed": speed,
            "abilities": {"str": 6, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }));
        registry.creatures.insert(actor.id.clone(), actor, source());
        members.push(json!({
            "creature": id,
            "name": name,
            "pos": pos
        }));
    }

    let encounter: Encounter = from_value(json!({
        "id": "b3d-fight",
        "name": "B3d Fight",
        "scene": "b3d-arena",
        "party_zone": "floor",
        "members": members
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b3d-fight".into(),
            party: Vec::new(),
            party_zone: Some("floor".into()),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("build B3d encounter");
    state.initiative = (0..state.combatants.len()).collect();
    state.round = 1;
    state.turn = 0;
    for (i, combatant) in state.combatants.iter_mut().enumerate() {
        let is_flying = i > 0 && actors[i - 1].4;
        let z = if is_flying { 15 } else { 0 };
        combatant.pose = match combatant.position() {
            Position::Cell { x, y } => Some(SpatialPose {
                cell: CellPos { x, y, z },
                footprint: Footprint::ONE,
                facing: None,
            }),
            Position::Zone { .. } => None,
        };
        if is_flying {
            combatant.vertical = Some(VerticalState {
                flight: FlightState::Flying,
                altitude_ft: 15,
                fall_distance_ft: 0,
            });
        }
    }
    state
}

#[test]
fn b3d_data_shape_and_edition_differences() {
    for edition in ["2014", "2024"] {
        let reg = load_real_edition(edition);
        for id in [
            "plant-growth",
            "wind-wall",
            "wall-of-force",
            "wall-of-stone",
            "antilife-shell",
        ] {
            let ability = reg
                .abilities
                .get(id)
                .unwrap_or_else(|| panic!("{edition} missing {id}"));
            assert!(ability.spell.is_some(), "{edition} {id} needs spell block");
            assert!(ability.zone.is_some(), "{edition} {id} needs zone block");
            assert!(ability.manual.is_some(), "{edition} {id} needs manual");
            assert!(ability.effects.is_empty(), "{edition} {id} zone-only");
        }

        let pg = reg.abilities.get("plant-growth").unwrap();
        assert!(!pg.concentration);
        let pgz = pg.zone.as_ref().unwrap();
        assert_eq!(pgz.area.shape, Some(AreaShape::Sphere));
        assert_eq!(pgz.area.radius, 100);
        assert!(pgz.tags.contains(&ZoneTag::DifficultTerrain));

        let ww = reg.abilities.get("wind-wall").unwrap();
        assert!(ww.concentration);
        let wwz = ww.zone.as_ref().unwrap();
        assert_eq!(wwz.area.shape, Some(AreaShape::Line));
        assert_eq!(wwz.area.radius, 50);
        assert_eq!(wwz.height_ft, Some(15));
        let [Effect::Save(save)] = wwz.triggers.on_appear.as_slice() else {
            panic!("{edition} wind-wall on_appear should be a single save");
        };
        assert_eq!(save.ability, AbilityName::Str);
        assert!(save.half);
        let [Effect::Damage(dmg)] = save.on_fail.as_slice() else {
            panic!("{edition} wind-wall save should deal damage");
        };
        assert_eq!(
            dmg.dice.as_text(),
            if edition == "2014" { "3d8" } else { "4d8" }
        );

        for wall_id in ["wall-of-force", "wall-of-stone"] {
            let w = reg.abilities.get(wall_id).unwrap();
            assert!(w.concentration);
            let wz = w.zone.as_ref().unwrap();
            assert_eq!(wz.area.shape, Some(AreaShape::Line));
            assert_eq!(wz.area.radius, 100);
            assert_eq!(wz.height_ft, Some(10));
            assert_eq!(wz.ring_diameter_ft, Some(20));
            assert!(wz.tags.contains(&ZoneTag::BlocksMovement));
        }

        let shell = reg.abilities.get("antilife-shell").unwrap();
        assert!(shell.concentration);
        assert_eq!(
            shell.spell.as_ref().unwrap().school,
            Some(SpellSchool::Abjuration)
        );
        let sz = shell.zone.as_ref().unwrap();
        assert!(sz.follow_caster);
        assert!(sz.tags.contains(&ZoneTag::BlocksMovement));
        assert_eq!(sz.area.radius, 10);
        assert_eq!(
            sz.area.shape,
            Some(if edition == "2014" {
                AreaShape::Sphere
            } else {
                AreaShape::Emanation
            })
        );
    }
}

#[test]
fn wall_of_force_and_stone_block_ground_movement_but_flyers_pass_over() {
    for wall_id in ["wall-of-force", "wall-of-stone"] {
        for edition in ["2014", "2024"] {
            // Caster at (14, 2); straight wall centred at (14, 10) runs east-west along y=10
            // for 100 ft (20 cells, x=5..=24), height 10 ft.
            // Walker at (14, 8) tries to cross to (14, 12) -> blocked (must detour or fail budget).
            // Flyer at (14, 8, z=15) flies straight over 10-ft wall to (14, 12).
            let mut state = build_grid_encounter(
                edition,
                [14, 2],
                &[
                    ("Walker", "enemy", [14, 8], 50, false),
                    ("Flyer", "enemy", [15, 8], 50, true),
                ],
            );
            let mut rng = seeded_rng(42);
            let mut log = Vec::new();
            engine::use_ability(
                &mut state,
                "Caster",
                wall_id,
                &UseOptions {
                    targets: vec!["14,10".to_string()],
                    ..UseOptions::default()
                },
                &mut rng,
                &mut log,
            )
            .unwrap_or_else(|e| panic!("{edition} {wall_id} cast failed: {e}"));
            assert_eq!(state.zones.len(), 1);

            // Walker cannot step onto wall cell (14, 10).
            state.combatants[1].speed_left = 30;
            let err = engine::move_to(
                &mut state,
                "Walker",
                &MoveTarget::Cell(14, 10),
                true,
                &mut rng,
                &mut log,
            )
            .expect_err("walker must be blocked from entering wall cell");
            assert!(
                err.to_string().contains("cannot move") || err.to_string().contains("blocked"),
                "{edition} {wall_id} unexpected error: {err}"
            );

            // Flyer at 15 ft altitude passes cleanly over the 10-ft wall to (15, 12).
            state.combatants[2].speed_left = 60;
            engine::move_to(
                &mut state,
                "Flyer",
                &MoveTarget::Cell(15, 12),
                true,
                &mut rng,
                &mut log,
            )
            .unwrap_or_else(|e| panic!("{edition} {wall_id} flyer should pass over: {e}"));
            assert_eq!(
                state.combatants[2].position(),
                Position::Cell { x: 15, y: 12 }
            );
        }
    }
}

#[test]
fn wall_of_force_ring_traps_ground_creature_inside() {
    // Ring centred at (14, 10) with diameter 20 ft -> ring perimeter blocks escape.
    let mut state = build_grid_encounter(
        "2024",
        [14, 0],
        &[("Trapped", "enemy", [14, 10], 50, false)],
    );
    let mut rng = seeded_rng(9);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "wall-of-force",
        &UseOptions {
            targets: vec!["14,10".to_string()],
            zone: ZoneCastOptions {
                ring: true,
                ..ZoneCastOptions::default()
            },
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("cast wall-of-force --ring");

    state.combatants[1].speed_left = 60;
    let err = engine::move_to(
        &mut state,
        "Trapped",
        &MoveTarget::Cell(14, 16),
        true,
        &mut rng,
        &mut log,
    )
    .expect_err("ring wall should block ground escape");
    assert!(
        err.to_string().contains("cannot move"),
        "unexpected ring block error: {err}"
    );
}

#[test]
fn antilife_shell_blocks_enemies_but_caster_moves_freely() {
    for edition in ["2014", "2024"] {
        let mut state = build_grid_encounter(
            edition,
            [10, 10],
            &[("Enemy", "enemy", [15, 10], 50, false)],
        );
        let mut rng = seeded_rng(17);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Caster",
            "antilife-shell",
            &UseOptions::default(),
            &mut rng,
            &mut log,
        )
        .unwrap_or_else(|e| panic!("{edition} antilife-shell cast failed: {e}"));
        assert_eq!(state.zones.len(), 1);

        // Enemy at (15, 10) tries to step into (12, 10), which is within 10 ft of caster at (10, 10).
        state.combatants[1].speed_left = 30;
        let err = engine::move_to(
            &mut state,
            "Enemy",
            &MoveTarget::Cell(12, 10),
            true,
            &mut rng,
            &mut log,
        )
        .expect_err("enemy must not enter antilife-shell");
        assert!(
            err.to_string().contains("cannot move"),
            "{edition} unexpected shell error: {err}"
        );

        // Caster moves freely despite BlocksMovement tag on own follow_caster zone.
        state.combatants[0].speed_left = 30;
        engine::move_to(
            &mut state,
            "Caster",
            &MoveTarget::Cell(8, 10),
            true,
            &mut rng,
            &mut log,
        )
        .unwrap_or_else(|e| panic!("{edition} caster must move freely with antilife-shell: {e}"));
        assert_eq!(
            state.combatants[0].position(),
            Position::Cell { x: 8, y: 10 }
        );
    }
}

#[test]
fn wind_wall_on_appear_deals_edition_damage_only_to_creatures_in_line() {
    for (edition, expected_dice) in [("2014", "3d8"), ("2024", "4d8")] {
        let mut state = build_grid_encounter(
            edition,
            [14, 2],
            &[
                ("InLine", "enemy", [14, 10], 80, false),
                ("Outside", "enemy", [14, 13], 80, false),
            ],
        );
        let mut rng = seeded_rng(5);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Caster",
            "wind-wall",
            &UseOptions {
                targets: vec!["14,10".to_string()],
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .unwrap_or_else(|e| panic!("{edition} wind-wall cast failed: {e}"));

        assert!(
            state.combatants[1].hp < 80,
            "{edition} InLine should take wind-wall damage: {log:?}"
        );
        assert_eq!(
            state.combatants[2].hp, 80,
            "{edition} Outside should be untouched: {log:?}"
        );
        assert!(
            log.iter().any(|l| l.contains(expected_dice)),
            "{edition} expected {expected_dice} in log: {log:?}"
        );
    }
}

#[test]
fn plant_growth_creates_non_concentration_difficult_terrain_zone() {
    for edition in ["2014", "2024"] {
        let mut state =
            build_grid_encounter(edition, [2, 2], &[("Walker", "enemy", [10, 10], 50, false)]);
        let mut rng = seeded_rng(3);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Caster",
            "plant-growth",
            &UseOptions {
                targets: vec!["10,10".to_string()],
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .unwrap_or_else(|e| panic!("{edition} plant-growth cast failed: {e}"));

        assert_eq!(state.zones.len(), 1);
        assert!(
            state.concentration.is_empty(),
            "{edition} plant-growth must not require concentration"
        );

        // Moving 1 cell (5 ft) inside difficult terrain costs 10 ft of movement.
        state.combatants[1].speed_left = 30;
        engine::move_to(
            &mut state,
            "Walker",
            &MoveTarget::Cell(11, 10),
            true,
            &mut rng,
            &mut log,
        )
        .expect("walker moves in plant-growth");
        assert_eq!(
            state.combatants[1].speed_left, 20,
            "{edition} 5-ft step in plant-growth should cost 10 ft"
        );
    }
}
