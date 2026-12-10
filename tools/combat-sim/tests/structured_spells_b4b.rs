//! B4b structured L6-9 persistent zone and wall spells: Blade Barrier, Wall
//! of Ice, Wall of Thorns and Incendiary Cloud
//! (`docs/decisions/2026-12-10-batch-3-l6-9-spells-design.md` §5 rows
//! B4-15..B4-23 and B4-25, Issue #556).
//!
//! The content is the real `LetsPlay/Rules/combat` layer; the grid scene,
//! caster and probes are synthetic so every cell and side is known. These
//! spells reuse the persistent-zone kernel only: there is no engine change.

use std::fs;

use combat_sim::content::schema::{
    AbilityName, Creature, Effect, Encounter, Scene, SpellSchool, ZoneTag,
};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, MoveTarget, UseOptions, ZoneCastOptions};
use combat_sim::space::{
    AreaShape, CellPos, FlightState, Footprint, Position, SpatialPose, VerticalState,
};
use combat_sim::state::{EncounterState, NewEncounter, ZoneGeometry};
use serde_json::{json, Value};

const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);
const PACK_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2014/srd/srd-5.1-spells.pack.json"
);
const PACK_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2024/srd/srd-5.2.1-spells.pack.json"
);
const SRD_2014_OVERLAY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2014/srd/srd-spells.yaml"
);

const EDITIONS: [&str; 2] = ["2014", "2024"];
const B4B_SPELLS: [&str; 4] = [
    "blade-barrier",
    "wall-of-ice",
    "wall-of-thorns",
    "incendiary-cloud",
];

fn source() -> ContentSource {
    ContentSource::new("synthetic-b4b", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic B4b content should deserialize")
}

fn manifest(edition: &str) -> &'static str {
    match edition {
        "2014" => RULES_2014,
        "2024" => RULES_2024,
        other => panic!("unknown edition `{other}`"),
    }
}

fn pack_path(edition: &str) -> &'static str {
    match edition {
        "2014" => PACK_2014,
        "2024" => PACK_2024,
        other => panic!("unknown edition `{other}`"),
    }
}

fn load(edition: &str) -> ContentRegistry {
    ContentSources {
        campaign: Some(manifest(edition).into()),
        ..ContentSources::default()
    }
    .load()
    .unwrap_or_else(|error| panic!("{edition}: real ruleset should load: {error}"))
}

type ActorSpec<'a> = (&'a str, &'a str, [i32; 2], i32, i32, bool);

/// Caster with every L6-9 slot and all four B4b spells; `actors` are
/// `(name, side, pos, hp, walk speed, flying)`.
fn fight(edition: &str, caster_pos: [i32; 2], actors: &[ActorSpec<'_>]) -> EncounterState {
    let mut registry = load(edition);

    let scene: Scene = from_value(json!({
        "id": "b4b-arena",
        "name": "B4b Arena",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec![".".repeat(40); 40]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    let caster: Creature = from_value(json!({
        "id": "b4b-caster",
        "name": "Caster",
        "kind": "pc",
        "side": "party",
        "level": 17,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 6,
        "abilities": {"str": 10, "dex": 12, "con": 16, "int": 18, "wis": 12, "cha": 10},
        "spellcasting": {"ability": "int", "attack": 9, "dc": 16},
        "resources": {
            "spell-slot-6": {"max": 2, "recharge": "long"},
            "spell-slot-7": {"max": 2, "recharge": "long"},
            "spell-slot-8": {"max": 2, "recharge": "long"},
            "spell-slot-9": {"max": 2, "recharge": "long"}
        },
        "actions": [
            {"ref": "blade-barrier"},
            {"ref": "wall-of-ice"},
            {"ref": "wall-of-thorns"},
            {"ref": "incendiary-cloud"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let mut members = vec![json!({
        "creature": "b4b-caster",
        "name": "Caster",
        "pos": caster_pos
    })];
    for &(name, side, pos, hp, speed, flying) in actors {
        let id = format!("b4b-{}", name.to_ascii_lowercase().replace(' ', "-"));
        let speeds = if flying {
            json!({"walk": speed, "fly": speed.max(60)})
        } else {
            json!({"walk": speed})
        };
        let actor: Creature = from_value(json!({
            "id": id,
            "name": name,
            "kind": "monster",
            "side": side,
            "ac": 12,
            "hp": hp,
            "speed": speeds,
            "init_bonus": 0,
            "prof": 2,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }));
        registry.creatures.insert(actor.id.clone(), actor, source());
        members.push(json!({
            "creature": id,
            "name": name,
            "pos": pos
        }));
    }

    let encounter: Encounter = from_value(json!({
        "id": "b4b-fight",
        "name": "B4b Fight",
        "scene": "b4b-arena",
        "party_zone": "floor",
        "members": members
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b4b-fight".into(),
            party: Vec::new(),
            party_zone: Some("floor".into()),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("B4b encounter builds");
    state.initiative = (0..state.combatants.len()).collect();
    state.round = 1;
    state.turn = 0;
    for (i, combatant) in state.combatants.iter_mut().enumerate() {
        let flying = i > 0 && actors[i - 1].5;
        let z = if flying { 15 } else { 0 };
        combatant.pose = match combatant.position() {
            Position::Cell { x, y } => Some(SpatialPose {
                cell: CellPos { x, y, z },
                footprint: Footprint::ONE,
                facing: None,
            }),
            Position::Zone { .. } => None,
        };
        if flying {
            combatant.vertical = Some(VerticalState {
                flight: FlightState::Flying,
                altitude_ft: 15,
                fall_distance_ft: 0,
            });
        }
    }
    state
}

fn reset_caster(state: &mut EncounterState) {
    let caster = index(state, "Caster");
    state.combatants[caster].action_used = false;
    state.combatants[caster].bonus_action_used = false;
    state.combatants[caster].speed_left = 30;
}

fn cast(
    state: &mut EncounterState,
    ability: &str,
    target: &str,
    slot: Option<i32>,
    zone: ZoneCastOptions,
) -> anyhow::Result<Vec<String>> {
    reset_caster(state);
    let mut rng = seeded_rng(11);
    let mut log = Vec::new();
    engine::use_ability(
        state,
        "Caster",
        ability,
        &UseOptions {
            targets: vec![target.to_string()],
            slot_level: slot,
            zone,
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )?;
    Ok(log)
}

fn cast_at(
    state: &mut EncounterState,
    ability: &str,
    target: &str,
    slot: Option<i32>,
) -> anyhow::Result<Vec<String>> {
    cast(state, ability, target, slot, ZoneCastOptions::default())
}

fn move_to(state: &mut EncounterState, who: &str, x: i32, y: i32) -> anyhow::Result<Vec<String>> {
    let who_index = index(state, who);
    state.combatants[who_index].speed_left = 30;
    let mut rng = seeded_rng(13);
    let mut log = Vec::new();
    engine::move_to(
        state,
        who,
        &MoveTarget::Cell(x, y),
        true,
        &mut rng,
        &mut log,
    )?;
    Ok(log)
}

fn run_turns(state: &mut EncounterState, turns: usize) -> Vec<String> {
    let mut rng = seeded_rng(23);
    let mut log = Vec::new();
    for _ in 0..turns {
        engine::next_turn(state, &mut rng, &mut log).expect("next turn");
    }
    log
}

fn break_caster_concentration(state: &mut EncounterState) -> Vec<String> {
    let mut rng = seeded_rng(37);
    let mut log = Vec::new();
    engine::damage(state, "Caster", "100", None, false, &mut rng, &mut log)
        .expect("damage the caster");
    log
}

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn hp(state: &EncounterState, name: &str) -> i32 {
    state.combatants[index(state, name)].hp
}

/// Damage lines that start with `name takes `.
fn damage_lines<'a>(log: &'a [String], name: &str) -> Vec<&'a String> {
    let prefix = format!("{name} takes ");
    log.iter()
        .filter(|line| line.starts_with(&prefix))
        .collect()
}

/// Asserts exactly one damage line names `name` and carries `dice` and `kind`.
fn assert_damage(log: &[String], name: &str, dice: &str, kind: &str) {
    let lines = damage_lines(log, name);
    assert_eq!(lines.len(), 1, "{name}: expected one damage line: {log:?}");
    assert!(lines[0].contains(&format!("{dice}(")), "{name}: {lines:?}");
    assert!(lines[0].contains(kind), "{name}: {lines:?}");
}

fn save_lines<'a>(log: &'a [String], name: &str) -> Vec<&'a String> {
    let marker = format!("{name} DEX save");
    log.iter().filter(|line| line.contains(&marker)).collect()
}

fn wall_geometry(state: &EncounterState) -> (i32, i32, bool) {
    match state.zones[0].geometry {
        ZoneGeometry::Wall {
            length_ft,
            height_ft,
            ring,
        } => (length_ft, height_ft, ring),
        ZoneGeometry::Area { .. } => panic!("line shape must become a wall"),
    }
}

fn slot_current(state: &EncounterState, resource: &str) -> i32 {
    state.combatants[index(state, "Caster")]
        .resource(resource)
        .map(|resource| resource.current)
        .unwrap_or(0)
}

fn pack_manual(edition: &str, id: &str) -> String {
    let path = pack_path(edition);
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let pack: serde_json::Value = serde_json::from_str(&text).expect("pack json");
    pack["content"]["abilities"]
        .as_array()
        .expect("abilities array")
        .iter()
        .find(|a| a["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("{id} missing from {path}"))["manual"]
        .as_str()
        .expect("manual text")
        .to_string()
}

// ---------------------------------------------------------------------------
// B4-25: data layer (handwritten source, manual verbatim, placeholders gone)
// ---------------------------------------------------------------------------

#[test]
fn b4_25_data_resolves_from_the_handwritten_layer_and_matches_the_packs() {
    for edition in EDITIONS {
        let registry = load(edition);
        let expected_file = format!("{edition}/spells.yaml");
        for id in B4B_SPELLS {
            let entry = registry
                .abilities
                .get(id)
                .unwrap_or_else(|| panic!("{edition} missing `{id}`"));
            assert!(entry.todo.is_empty(), "{edition} `{id}`: todo");
            assert!(
                entry.spell.is_some(),
                "{edition} `{id}`: handwritten layer needs spell metadata"
            );
            assert!(entry.zone.is_some(), "{edition} `{id}`: needs a zone block");
            assert!(
                entry.effects.is_empty(),
                "{edition} `{id}`: zone-only spell"
            );
            assert_eq!(
                entry.manual.as_deref(),
                Some(pack_manual(edition, id).as_str()),
                "{edition} `{id}`: manual must be the pack text verbatim"
            );
            let source = registry
                .source_of(combat_sim::content::ItemKind::Ability, id)
                .unwrap_or_else(|| panic!("{edition} `{id}` source"));
            assert!(
                source.path.ends_with(&expected_file)
                    || source.path.ends_with(expected_file.replace('/', "\\")),
                "{edition} `{id}` should come from {expected_file}: {}",
                source.path.display()
            );
            let spell = entry.spell.as_ref().unwrap();
            assert_eq!(
                i32::from(spell.level),
                entry.slot_level.unwrap_or(0),
                "{edition} `{id}`: level agrees with slot_level"
            );
        }

        let blade = registry.abilities.get("blade-barrier").unwrap();
        let bz = blade.zone.as_ref().unwrap();
        assert_eq!(bz.area.shape, Some(AreaShape::Line));
        assert_eq!(bz.area.radius, 100);
        assert_eq!(bz.height_ft, Some(20));
        assert_eq!(bz.ring_diameter_ft, Some(60));
        assert!(bz.tags.contains(&ZoneTag::DifficultTerrain));
        let spell = blade.spell.as_ref().unwrap();
        assert_eq!(spell.school, Some(SpellSchool::Evocation));
        assert_eq!(spell.classes, vec!["cleric".to_string()]);
        assert!(spell.upcast.is_none(), "blade-barrier has no upcast table");
        if edition == "2014" {
            assert!(bz.triggers.on_appear.is_empty());
            assert!(!bz.triggers.on_enter.is_empty());
            assert!(!bz.triggers.on_turn_start.is_empty());
            assert!(bz.triggers.on_turn_end.is_empty());
            let [Effect::Save(save)] = bz.triggers.on_enter.as_slice() else {
                panic!("2014 blade-barrier on_enter should be one save");
            };
            assert_eq!(save.ability, AbilityName::Dex);
            assert!(save.half);
            let [Effect::Damage(damage)] = save.on_fail.as_slice() else {
                panic!("2014 blade-barrier should deal damage");
            };
            assert_eq!(damage.damage_type.as_str(), "slashing");
            assert_eq!(damage.dice.as_text(), "6d10");
        } else {
            assert!(!bz.triggers.on_appear.is_empty());
            assert!(!bz.triggers.on_enter.is_empty());
            assert!(!bz.triggers.on_turn_end.is_empty());
            assert!(bz.triggers.on_turn_start.is_empty());
            let [Effect::Save(save)] = bz.triggers.on_appear.as_slice() else {
                panic!("2024 blade-barrier on_appear should be one save");
            };
            assert_eq!(save.ability, AbilityName::Dex);
            assert!(save.half);
            let [Effect::Damage(damage)] = save.on_fail.as_slice() else {
                panic!("2024 blade-barrier should deal damage");
            };
            assert_eq!(damage.damage_type.as_str(), "force");
            assert_eq!(damage.dice.as_text(), "6d10");
        }

        let ice = registry.abilities.get("wall-of-ice").unwrap();
        let iz = ice.zone.as_ref().unwrap();
        assert_eq!(iz.area.shape, Some(AreaShape::Line));
        assert_eq!(iz.area.radius, 100);
        assert_eq!(iz.height_ft, Some(10));
        assert_eq!(iz.ring_diameter_ft, Some(20));
        assert!(iz.tags.contains(&ZoneTag::BlocksMovement));
        assert_eq!(
            ice.spell.as_ref().unwrap().classes,
            vec!["wizard".to_string()]
        );
        assert_eq!(
            ice.spell
                .as_ref()
                .unwrap()
                .upcast
                .as_ref()
                .unwrap()
                .dice_by_level
                .get(&8)
                .map(String::as_str),
            Some("14d6")
        );

        let thorns = registry.abilities.get("wall-of-thorns").unwrap();
        let tz = thorns.zone.as_ref().unwrap();
        assert_eq!(tz.area.shape, Some(AreaShape::Line));
        assert_eq!(tz.area.radius, 60);
        assert_eq!(tz.height_ft, Some(10));
        assert_eq!(tz.ring_diameter_ft, Some(20));
        assert!(tz.tags.contains(&ZoneTag::DifficultTerrain));
        assert!(tz.tags.contains(&ZoneTag::SpeedHalved));
        assert_eq!(
            thorns.spell.as_ref().unwrap().classes,
            vec!["druid".to_string()]
        );

        let cloud = registry.abilities.get("incendiary-cloud").unwrap();
        let cz = cloud.zone.as_ref().unwrap();
        assert_eq!(cz.area.shape, Some(AreaShape::Sphere));
        assert_eq!(cz.area.radius, 20);
        assert!(cz.tags.contains(&ZoneTag::HeavilyObscured));
        assert_eq!(cz.auto_move_away_ft, Some(10));
        assert_eq!(cz.enter_on_moved_into, edition == "2024");
        assert_eq!(
            cloud.spell.as_ref().unwrap().school,
            Some(SpellSchool::Conjuration)
        );
        assert!(cloud.spell.as_ref().unwrap().upcast.is_none());
        let expected_classes = if edition == "2014" {
            vec!["sorcerer".to_string(), "wizard".to_string()]
        } else {
            vec![
                "druid".to_string(),
                "sorcerer".to_string(),
                "wizard".to_string(),
            ]
        };
        assert_eq!(cloud.spell.as_ref().unwrap().classes, expected_classes);
    }

    let overlay = fs::read_to_string(SRD_2014_OVERLAY).expect("read 2014 srd-spells.yaml");
    for id in B4B_SPELLS {
        assert!(
            !overlay.contains(&format!("\n  id: {id}\n")),
            "2014/srd/srd-spells.yaml must not keep a `{id}` placeholder"
        );
    }
}

// ---------------------------------------------------------------------------
// B4-15: Blade Barrier trigger timings differ only in the data
// ---------------------------------------------------------------------------

#[test]
fn b4_15_blade_barrier_triggers_by_edition() {
    for edition in EDITIONS {
        // A creature in the wall when the spell appears.
        let mut appeared = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 10], 200, 30, false)],
        );
        let log = cast_at(&mut appeared, "blade-barrier", "14,10", None).expect("cast");
        if edition == "2014" {
            assert!(
                damage_lines(&log, "Foe").is_empty(),
                "2014 has no on_appear trigger: {log:?}"
            );
            assert_eq!(hp(&appeared, "Foe"), 200);
        } else {
            assert_damage(&log, "Foe", "6d10", "force");
            assert_eq!(save_lines(&log, "Foe").len(), 1, "DEX save: {log:?}");
        }

        // Entering the wall.
        let mut entered = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 8], 200, 30, false)],
        );
        cast_at(&mut entered, "blade-barrier", "14,10", None).expect("cast");
        let log = move_to(&mut entered, "Foe", 14, 10).expect("enter the wall");
        let kind = if edition == "2014" {
            "slashing"
        } else {
            "force"
        };
        assert_damage(&log, "Foe", "6d10", kind);
        assert_eq!(save_lines(&log, "Foe").len(), 1, "DEX save: {log:?}");

        // Turn-start (2014) and turn-end (2024) while inside.
        let mut inside = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 10], 200, 30, false)],
        );
        cast_at(&mut inside, "blade-barrier", "14,10", None).expect("cast");
        if edition == "2014" {
            let log = run_turns(&mut inside, 1);
            assert_damage(&log, "Foe", "6d10", "slashing");
        } else {
            let log = run_turns(&mut inside, 2);
            assert_damage(&log, "Foe", "6d10", "force");
        }
    }
}

// ---------------------------------------------------------------------------
// B4-16: 2024 once-per-turn and concentration end removes the wall
// ---------------------------------------------------------------------------

#[test]
fn b4_16_blade_barrier_once_per_turn_and_concentration_end() {
    // 2024: entering and ending the turn inside settle once, not twice.
    let mut state = fight(
        "2024",
        [14, 2],
        &[("Foe", "enemy", [14, 8], 200, 30, false)],
    );
    cast_at(&mut state, "blade-barrier", "14,10", None).expect("cast");
    let mut log = run_turns(&mut state, 1); // Foe's turn starts
    assert_eq!(
        damage_lines(&log, "Foe").len(),
        0,
        "no start trigger: {log:?}"
    );
    log.clear();
    log.extend(move_to(&mut state, "Foe", 14, 10).expect("enter the wall"));
    log.extend(run_turns(&mut state, 1)); // Foe's turn ends inside the wall
    assert_eq!(
        damage_lines(&log, "Foe").len(),
        1,
        "2024 settles the wall once per turn: {log:?}"
    );

    // Concentration end removes the zone in both editions.
    for edition in EDITIONS {
        let mut state = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 10], 200, 30, false)],
        );
        cast_at(&mut state, "blade-barrier", "14,10", None).expect("cast");
        assert_eq!(state.zones.len(), 1);
        let log = break_caster_concentration(&mut state);
        assert!(state.zones.is_empty(), "{edition}: zone must vanish");
        assert!(
            log.iter().any(
                |line| line.contains("ZONE EXPIRED:") && line.contains("(concentration ended)")
            ),
            "{edition}: expected concentration-end removal: {log:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// B4-17: Blade Barrier ring geometry and difficult terrain
// ---------------------------------------------------------------------------

#[test]
fn b4_17_blade_barrier_ring_and_difficult_terrain() {
    for edition in EDITIONS {
        let mut ring = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 16], 200, 30, false)],
        );
        cast(
            &mut ring,
            "blade-barrier",
            "14,10",
            None,
            ZoneCastOptions {
                ring: true,
                ..ZoneCastOptions::default()
            },
        )
        .unwrap_or_else(|error| panic!("{edition} blade-barrier --ring: {error}"));
        assert_eq!(wall_geometry(&ring), (60, 20, true), "{edition} ring");

        // A 5-ft step into the wall costs 10 ft (difficult terrain, no speed_halved).
        let mut straight = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 9], 200, 30, false)],
        );
        cast_at(&mut straight, "blade-barrier", "14,10", None).expect("cast");
        let log = move_to(&mut straight, "Foe", 14, 10).expect("step into the wall");
        assert_eq!(
            straight.combatants[index(&straight, "Foe")].speed_left,
            20,
            "{edition}: 5 ft in difficult terrain costs 10 ft: {log:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// B4-18: Wall of Ice appear damage, blocks movement, and slot 8 scaling
// ---------------------------------------------------------------------------

#[test]
fn b4_18_wall_of_ice_appear_blocks_movement_and_upcasts() {
    for edition in EDITIONS {
        // Appearance: DEX half 10d6 cold.
        let mut state = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 10], 200, 30, false)],
        );
        let log = cast_at(&mut state, "wall-of-ice", "14,10", None).expect("cast");
        assert_damage(&log, "Foe", "10d6", "cold");
        assert_eq!(save_lines(&log, "Foe").len(), 1, "DEX save: {log:?}");

        // Ground creatures cannot enter wall cells; flyers above 10 ft pass over.
        let mut walls = fight(
            edition,
            [14, 2],
            &[
                ("Walker", "enemy", [14, 8], 50, 30, false),
                ("Flyer", "enemy", [15, 8], 50, 30, true),
            ],
        );
        cast_at(&mut walls, "wall-of-ice", "14,10", None).expect("cast");
        let error = move_to(&mut walls, "Walker", 14, 10)
            .expect_err("a ground creature cannot enter the ice wall");
        assert!(
            error.to_string().contains("cannot move") || error.to_string().contains("blocked"),
            "{edition}: {error}"
        );
        let flyer = index(&walls, "Flyer");
        walls.combatants[flyer].speed_left = 60;
        let mut rng = seeded_rng(5);
        let mut fly_log = Vec::new();
        engine::move_to(
            &mut walls,
            "Flyer",
            &MoveTarget::Cell(15, 12),
            true,
            &mut rng,
            &mut fly_log,
        )
        .unwrap_or_else(|error| panic!("{edition} flyer should cross over: {error}"));
        assert_eq!(
            walls.combatants[index(&walls, "Flyer")].position(),
            Position::Cell { x: 15, y: 12 }
        );

        // Slot 8: the appear damage becomes 14d6.
        let mut upcast = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 10], 200, 30, false)],
        );
        let log = cast_at(&mut upcast, "wall-of-ice", "14,10", Some(8)).expect("cast at slot 8");
        assert_damage(&log, "Foe", "14d6", "cold");
        assert!(
            damage_lines(&log, "Foe")
                .iter()
                .all(|line| !line.contains("10d6(")),
            "{edition}: base dice must be replaced: {log:?}"
        );
        assert_eq!(slot_current(&upcast, "spell-slot-8"), 1);
    }
}

// ---------------------------------------------------------------------------
// B4-19: Wall of Ice material is free; concentration end removes it
// ---------------------------------------------------------------------------

#[test]
fn b4_19_wall_of_ice_material_is_free_and_concentration_end_removes_it() {
    for edition in EDITIONS {
        // No --material declaration is needed for the free quartz.
        let mut state = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 10], 200, 30, false)],
        );
        cast_at(&mut state, "wall-of-ice", "14,10", None).unwrap_or_else(|error| {
            panic!("{edition} free material must not be required: {error}")
        });
        assert_eq!(state.zones.len(), 1);

        // A declared material is still logged verbatim.
        let mut declared = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 10], 200, 30, false)],
        );
        reset_caster(&mut declared);
        let mut rng = seeded_rng(29);
        let mut log = Vec::new();
        engine::use_ability(
            &mut declared,
            "Caster",
            "wall-of-ice",
            &UseOptions {
                targets: vec!["14,10".to_string()],
                material: Some("quartz".to_string()),
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .unwrap_or_else(|error| panic!("{edition} declared material: {error}"));
        assert!(
            log.iter()
                .any(|line| line.contains("MATERIAL DECLARED: quartz")),
            "{edition}: declared material must be logged: {log:?}"
        );

        let log = break_caster_concentration(&mut state);
        assert!(state.zones.is_empty(), "{edition}: zone must vanish");
        assert!(
            log.iter().any(
                |line| line.contains("ZONE EXPIRED:") && line.contains("(concentration ended)")
            ),
            "{edition}: expected concentration-end removal: {log:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// B4-20: Wall of Thorns piercing/slashing triggers and upcast replacement
// ---------------------------------------------------------------------------

#[test]
fn b4_20_wall_of_thorns_damage_types_and_slot_seven_upcast() {
    for edition in EDITIONS {
        // Appear: piercing; enter and turn-end: slashing.
        let mut appear = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 10], 200, 30, false)],
        );
        let log = cast_at(&mut appear, "wall-of-thorns", "14,10", None).expect("cast");
        assert_damage(&log, "Foe", "7d8", "piercing");

        let mut enter = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 8], 200, 30, false)],
        );
        cast_at(&mut enter, "wall-of-thorns", "14,10", None).expect("cast");
        let log = move_to(&mut enter, "Foe", 14, 10).expect("enter the thorns");
        assert_damage(&log, "Foe", "7d8", "slashing");

        let mut ended = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 10], 200, 30, false)],
        );
        cast_at(&mut ended, "wall-of-thorns", "14,10", None).expect("cast");
        let log = run_turns(&mut ended, 2);
        assert_damage(&log, "Foe", "7d8", "slashing");

        // Slot 7: every 7d8 list becomes 8d8.
        let mut up_appear = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 10], 200, 30, false)],
        );
        let log = cast_at(&mut up_appear, "wall-of-thorns", "14,10", Some(7)).expect("slot 7");
        assert_damage(&log, "Foe", "8d8", "piercing");
        assert!(
            damage_lines(&log, "Foe")
                .iter()
                .all(|line| !line.contains("7d8(")),
            "{edition}: appear base dice must be replaced: {log:?}"
        );

        let mut up_enter = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 8], 200, 30, false)],
        );
        cast_at(&mut up_enter, "wall-of-thorns", "14,10", Some(7)).expect("slot 7");
        let log = move_to(&mut up_enter, "Foe", 14, 10).expect("enter the thorns");
        assert_damage(&log, "Foe", "8d8", "slashing");

        let mut up_end = fight(
            edition,
            [14, 2],
            &[("Foe", "enemy", [14, 10], 200, 30, false)],
        );
        cast_at(&mut up_end, "wall-of-thorns", "14,10", Some(7)).expect("slot 7");
        let log = run_turns(&mut up_end, 2);
        assert_damage(&log, "Foe", "8d8", "slashing");
    }
}

// ---------------------------------------------------------------------------
// B4-21: DEC-B4-12, a speed-30 creature spends its whole turn to enter one
// 5-ft wall cell (difficult terrain doubles the step cost and the zone halves
// the remaining speed on entry).
// ---------------------------------------------------------------------------

#[test]
fn b4_21_wall_of_thorns_costs_a_whole_turn_for_one_wall_cell() {
    for edition in EDITIONS {
        let mut state = fight(
            edition,
            [14, 2],
            &[("Walker", "enemy", [14, 8], 200, 30, false)],
        );
        cast_at(&mut state, "wall-of-thorns", "14,10", None).expect("cast");
        let walker = index(&state, "Walker");
        state.combatants[walker].speed_left = 30;

        // Approach the wall: one normal 5-ft step.
        let mut rng = seeded_rng(13);
        let mut log = Vec::new();
        engine::move_to(
            &mut state,
            "Walker",
            &MoveTarget::Cell(14, 9),
            true,
            &mut rng,
            &mut log,
        )
        .expect("approach step");
        assert_eq!(
            state.combatants[walker].speed_left, 25,
            "{edition}: the approach step costs 5 ft: {log:?}"
        );

        // The wall cell itself: difficult terrain (10 ft) plus the zone's
        // mid-turn speed halving (-15 ft) consume the whole turn.
        log.clear();
        engine::move_to(
            &mut state,
            "Walker",
            &MoveTarget::Cell(14, 10),
            true,
            &mut rng,
            &mut log,
        )
        .expect("enter the wall cell");
        assert_eq!(
            state.combatants[walker].position(),
            Position::Cell { x: 14, y: 10 },
            "{edition}: one wall cell entered: {log:?}"
        );
        assert_eq!(
            state.combatants[walker].speed_left, 0,
            "{edition}: the whole turn is spent on the wall cell: {log:?}"
        );
        assert!(
            log.iter().any(|line| line
                .contains("Walker enters a speed-halving zone (-15 ft remaining movement)")),
            "{edition}: expected the halving hook: {log:?}"
        );

        // With nothing left, the far side of the 5-ft wall is out of reach this turn.
        let error = engine::move_to(
            &mut state,
            "Walker",
            &MoveTarget::Cell(14, 11),
            true,
            &mut rng,
            &mut log,
        )
        .expect_err("the far side costs another 5 ft");
        assert!(
            error.to_string().contains("only 0 ft of movement remains"),
            "{edition}: {error}"
        );
        assert_eq!(
            state.combatants[walker].position(),
            Position::Cell { x: 14, y: 10 },
            "{edition}: still inside the wall cell: {log:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// B4-22: Incendiary Cloud triggers, drift and the sphere-only shape
// ---------------------------------------------------------------------------

#[test]
fn b4_22_incendiary_cloud_triggers_drift_and_shape_guard() {
    for edition in EDITIONS {
        // Appear / enter / turn-end: DEX half 10d8 fire.
        let mut appear = fight(
            edition,
            [2, 2],
            &[("Foe", "enemy", [10, 10], 200, 30, false)],
        );
        let log = cast_at(&mut appear, "incendiary-cloud", "10,10", None).expect("cast");
        assert_damage(&log, "Foe", "10d8", "fire");
        assert_eq!(save_lines(&log, "Foe").len(), 1, "DEX save: {log:?}");

        let mut enter = fight(
            edition,
            [2, 2],
            &[("Foe", "enemy", [10, 16], 200, 30, false)],
        );
        cast_at(&mut enter, "incendiary-cloud", "10,10", None).expect("cast");
        let log = move_to(&mut enter, "Foe", 10, 12).expect("enter the cloud");
        assert_damage(&log, "Foe", "10d8", "fire");

        let mut ended = fight(
            edition,
            [2, 2],
            &[("Foe", "enemy", [10, 10], 200, 30, false)],
        );
        cast_at(&mut ended, "incendiary-cloud", "10,10", None).expect("cast");
        let log = run_turns(&mut ended, 2);
        assert_damage(&log, "Foe", "10d8", "fire");

        // The cloud drifts 10 ft away from the caster at the caster's next turn.
        let mut drift = fight(
            edition,
            [2, 5],
            &[("Foe", "enemy", [30, 30], 200, 30, false)],
        );
        cast_at(&mut drift, "incendiary-cloud", "8,5", None).expect("cast");
        let log = run_turns(&mut drift, 2);
        assert!(
            log.iter()
                .any(|line| line.contains("ZONE MOVED:") && line.contains("(10,5) (10 ft)")),
            "{edition}: expected the 10-ft drift to (10,5): {log:?}"
        );

        // `--ring` is only valid on line zones.
        let mut ring = fight(
            edition,
            [2, 2],
            &[("Foe", "enemy", [10, 10], 200, 30, false)],
        );
        let error = cast(
            &mut ring,
            "incendiary-cloud",
            "10,10",
            None,
            ZoneCastOptions {
                ring: true,
                ..ZoneCastOptions::default()
            },
        )
        .expect_err("a sphere cannot become a ring wall");
        assert!(error.to_string().contains("line"), "{edition}: {error}");
        assert!(ring.zones.is_empty());

        // No 8th-level slot: refused with no zone and no slot spent.
        let mut no_slot = fight(
            edition,
            [2, 2],
            &[("Foe", "enemy", [10, 10], 200, 30, false)],
        );
        let caster = index(&no_slot, "Caster");
        no_slot.combatants[caster]
            .resource_mut("spell-slot-8")
            .expect("slot-8 resource")
            .current = 0;
        let error = cast_at(&mut no_slot, "incendiary-cloud", "10,10", None)
            .expect_err("no 8th-level slot is refused");
        assert!(
            error.to_string().contains("cannot afford 1 spell-slot-8"),
            "{edition}: {error}"
        );
        assert!(no_slot.zones.is_empty());
    }
}

// ---------------------------------------------------------------------------
// B4-23: 2024 counts the drift onto a creature as entering; 2014 does not.
// ---------------------------------------------------------------------------

#[test]
fn b4_23_incendiary_cloud_drift_onto_a_creature_enters_only_in_2024() {
    for edition in EDITIONS {
        // Caster at (2,5); the cloud starts at (8,5), outside the caster's own
        // 20-ft sphere, and drifts to (10,5) on the caster's next turn. The foe
        // at (14,5) is 20 ft from (10,5) (inside) and 30 ft from (8,5) (outside).
        let mut state = fight(
            edition,
            [2, 5],
            &[("Foe", "enemy", [14, 5], 200, 30, false)],
        );
        cast_at(&mut state, "incendiary-cloud", "8,5", None).expect("cast");
        assert_eq!(hp(&state, "Foe"), 200);

        let log = run_turns(&mut state, 2);
        assert!(
            log.iter()
                .any(|line| line.contains("ZONE MOVED:") && line.contains("(10,5) (10 ft)")),
            "{edition}: expected the drift line: {log:?}"
        );
        if edition == "2024" {
            assert!(
                hp(&state, "Foe") < 200,
                "2024: the drift onto the foe counts as entering: {log:?}"
            );
        } else {
            assert_eq!(
                hp(&state, "Foe"),
                200,
                "2014: the drift onto the foe does not count as entering"
            );
        }
    }
}
