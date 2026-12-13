//! B2a-2: Persistent zone creation, static triggers, expiry, concentration cleanup,
//! and frozen DC snapshot (`docs/SPELLCASTING.md` §11.3, §11.4, §11.6, §11.7).
//!
//! Synthetic content only.

use std::collections::BTreeMap;

use combat_sim::content::schema::{Ability, ConditionDef, Creature, Encounter, Rules, Scene};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, UseOptions};
use combat_sim::space::Position;
use combat_sim::state::{ActiveZone, EncounterState, NewEncounter, ZoneGeometry, ZoneOrigin};
use serde_json::{json, Value};

fn source() -> ContentSource {
    ContentSource::new("synthetic-zones-static", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic zone content should deserialize")
}

fn spell_block(level: u8, upcast_dice: Option<Vec<(u32, &str)>>) -> Value {
    let mut block = json!({
        "level": level,
        "school": "conjuration",
        "casting_time": {"amount": 1, "unit": "action"},
        "components": {"verbal": true}
    });
    if let Some(entries) = upcast_dice {
        let mut map = serde_json::Map::new();
        for (slot, dice) in entries {
            map.insert(slot.to_string(), json!(dice));
        }
        block["upcast"] = json!({
            "text": "Damage increases at higher slots.",
            "dice_by_level": map
        });
    }
    block
}

fn test_aura_ability(id: &str, on_appear: bool, on_turn_start: bool, on_turn_end: bool) -> Value {
    let save_damage = json!({
        "save": {
            "ability": "wis",
            "dc": "{spell_dc}",
            "half": true,
            "on_fail": [{"damage": {"dice": "3d8", "type": "radiant"}}]
        }
    });
    let mut triggers = serde_json::Map::new();
    if on_appear {
        triggers.insert("on_appear".into(), json!([save_damage]));
    }
    if on_turn_start {
        triggers.insert("on_turn_start".into(), json!([save_damage]));
    }
    if on_turn_end {
        triggers.insert("on_turn_end".into(), json!([save_damage]));
    }
    json!({
        "id": id,
        "name": id,
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": "spell-slot-3", "amount": 1},
        "slot_level": 3,
        "range": 0,
        "target": {"type": "self"},
        "area": {"shape": "emanation", "radius": 15},
        "concentration": true,
        "duration": {"minutes": 1},
        "effects": [],
        "zone": {
            "area": {"shape": "emanation", "radius": 15},
            "follow_caster": true,
            "triggers": triggers
        },
        "spell": spell_block(3, Some(vec![(4, "4d8"), (5, "5d8")]))
    })
}

fn test_multi_trigger_beam(
    id: &str,
    on_appear: bool,
    on_turn_start: bool,
    on_turn_end: bool,
) -> Value {
    let save_damage = json!({
        "save": {
            "ability": "con",
            "dc": "{spell_dc}",
            "half": true,
            "on_fail": [{"damage": {"dice": "4d8", "type": "radiant"}}]
        }
    });
    let mut triggers = serde_json::Map::new();
    if on_appear {
        triggers.insert("on_appear".into(), json!([save_damage]));
    }
    if on_turn_start {
        triggers.insert("on_turn_start".into(), json!([save_damage]));
    }
    if on_turn_end {
        triggers.insert("on_turn_end".into(), json!([save_damage]));
    }
    json!({
        "id": id,
        "name": id,
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": "spell-slot-3", "amount": 1},
        "slot_level": 3,
        "range": 60,
        "target": {"type": "zone"},
        "area": {"shape": "cylinder", "radius": 10, "width_ft": 40},
        "concentration": true,
        "duration": {"minutes": 1},
        "effects": [],
        "zone": {
            "area": {"shape": "cylinder", "radius": 10, "width_ft": 40},
            "follow_caster": false,
            "triggers": triggers
        },
        "spell": spell_block(3, Some(vec![(4, "4d8"), (5, "5d8")]))
    })
}

fn test_snare_zone_ability(id: &str) -> Value {
    json!({
        "id": id,
        "name": id,
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": "spell-slot-2", "amount": 1},
        "slot_level": 2,
        "range": 60,
        "target": {"type": "zone"},
        "area": {"shape": "sphere", "radius": 15},
        "concentration": false,
        "duration": {"minutes": 1},
        "effects": [],
        "zone": {
            "area": {"shape": "sphere", "radius": 15},
            "follow_caster": false,
            "triggers": {
                "on_appear": [{
                    "save": {
                        "ability": "dex",
                        "dc": "{spell_dc}",
                        "on_fail": [{
                            "apply_condition": {
                                "condition": "snared",
                                "to": "target",
                                "save_ends": {"ability": "dex", "dc": "{spell_dc}", "at": "end_of_turn"}
                            }
                        }]
                    }
                }],
                "on_turn_start": [{
                    "save": {
                        "ability": "dex",
                        "dc": "{spell_dc}",
                        "on_fail": [{"damage": {"dice": "1d4", "type": "acid"}}]
                    }
                }]
            }
        },
        "spell": spell_block(2, None)
    })
}

fn base_registry(ruleset: &str) -> ContentRegistry {
    let mut registry = ContentRegistry {
        ruleset: ruleset.to_string(),
        rules: Rules {
            concentration_condition: Some("concentrating".into()),
            ..Rules::default()
        },
        ..ContentRegistry::default()
    };
    let scene: Scene = from_value(json!({
        "id": "zone-grid",
        "name": "Zone Grid",
        "mode": "grid",
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec!["...................."; 20]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    for cond in ["concentrating", "snared"] {
        let def: ConditionDef = from_value(json!({"id": cond}));
        registry.conditions.insert(def.id.clone(), def, source());
    }

    for ability_val in [
        test_aura_ability("test-aura-appear", true, true, false),
        test_aura_ability("test-aura-2014", false, true, false),
        test_aura_ability("test-aura-2024", false, false, true),
        test_multi_trigger_beam("test-beam-2014", false, true, false),
        test_multi_trigger_beam("test-beam-2024", true, false, true),
        test_snare_zone_ability("test-snare"),
    ] {
        let ability: Ability = from_value(ability_val);
        registry
            .abilities
            .insert(ability.id.clone(), ability, source());
    }

    for creature_val in [
        json!({
            "id": "caster", "name": "Caster", "kind": "pc", "side": "party",
            "level": 9, "ac": 14, "hp": 45, "speed": {"walk": 30}, "init_bonus": 2, "prof": 4,
            "abilities": {"str": 10, "dex": 12, "con": 14, "int": 10, "wis": 16, "cha": 10},
            "spellcasting": {"ability": "wis", "dc": 15, "attack": 7},
            "resources": {
                "spell-slot-2": {"max": 3, "recharge": "long"},
                "spell-slot-3": {"max": 3, "recharge": "long"},
                "spell-slot-4": {"max": 2, "recharge": "long"},
                "spell-slot-5": {"max": 2, "recharge": "long"}
            },
            "actions": [
                {"ref": "test-aura-appear"},
                {"ref": "test-aura-2014"},
                {"ref": "test-aura-2024"},
                {"ref": "test-beam-2014"},
                {"ref": "test-beam-2024"},
                {"ref": "test-snare"}
            ]
        }),
        json!({
            "id": "raider", "name": "Raider", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 120, "speed": {"walk": 30}, "init_bonus": 0,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
        json!({
            "id": "far-raider", "name": "FarRaider", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 120, "speed": {"walk": 30}, "init_bonus": -1,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
    ] {
        let creature: Creature = from_value(creature_val);
        registry
            .creatures
            .insert(creature.id.clone(), creature, source());
    }

    let encounter: Encounter = from_value(json!({
        "id": "zone-fight",
        "name": "Zone Fight",
        "scene": "zone-grid",
        "party_zone": "floor",
        "members": [
            {"creature": "caster", "name": "Caster", "pos": [5, 5]},
            {"creature": "raider", "name": "Raider", "pos": [7, 5]},
            {"creature": "far-raider", "name": "FarRaider", "pos": [15, 5]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    registry
}

fn new_state(ruleset: &str) -> EncounterState {
    let registry = base_registry(ruleset);
    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "zone-fight".into(),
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

#[test]
fn z1_emanation_creation_and_on_appear() {
    for ruleset in ["5e-srd", "5.5e-srd"] {
        let mut state = new_state(ruleset);
        let mut rng = seeded_rng(11);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Caster",
            "test-aura-appear",
            &UseOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("cast succeeds");

        assert_eq!(state.zones.len(), 1);
        let zone = &state.zones[0];
        assert_eq!(zone.ability, "test-aura-appear");
        assert!(zone.follow_caster);
        assert_eq!(zone.dc, Some(15));
        assert_eq!(zone.remaining_rounds, Some(10));
        assert!(log.iter().any(|l| l.contains("ZONE CREATED")));
        assert!(
            log.iter().any(|l| l.contains("Raider WIS save:")),
            "Raider within 15 ft should roll on_appear save: {log:?}"
        );
        assert!(
            !log.iter().any(|l| l.contains("Caster WIS save:")),
            "Caster must be excluded from emanation"
        );
        assert!(
            !log.iter().any(|l| l.contains("FarRaider")),
            "FarRaider at 50 ft must not be affected"
        );
    }
}

#[test]
fn z3_z4_turn_start_and_turn_end_once_per_turn() {
    // 2014-style: on_turn_start only, no on_turn_end
    let mut state = new_state("5e-srd");
    let mut rng = seeded_rng(21);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-aura-2014",
        &UseOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    log.clear();

    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Raider's turn starts
    let start_saves = log
        .iter()
        .filter(|l| l.contains("Raider WIS save:"))
        .count();
    assert_eq!(start_saves, 1, "on_turn_start fires once: {log:?}");

    log.clear();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Raider ends turn -> FarRaider starts
    let end_saves = log
        .iter()
        .filter(|l| l.contains("Raider WIS save:"))
        .count();
    assert_eq!(end_saves, 0, "2014 aura has no on_turn_end: {log:?}");

    // 2024-style: on_turn_end only
    let mut state24 = new_state("5.5e-srd");
    let mut rng24 = seeded_rng(21);
    let mut log24 = Vec::new();
    engine::use_ability(
        &mut state24,
        "Caster",
        "test-aura-2024",
        &UseOptions::default(),
        &mut rng24,
        &mut log24,
    )
    .unwrap();
    log24.clear();

    engine::next_turn(&mut state24, &mut rng24, &mut log24).unwrap(); // Raider starts turn
    assert_eq!(
        log24
            .iter()
            .filter(|l| l.contains("Raider WIS save:"))
            .count(),
        0,
        "2024 aura has no on_turn_start"
    );
    engine::next_turn(&mut state24, &mut rng24, &mut log24).unwrap(); // Raider ends turn
    assert_eq!(
        log24
            .iter()
            .filter(|l| l.contains("Raider WIS save:"))
            .count(),
        1,
        "2024 aura fires on_turn_end once: {log24:?}"
    );
}

#[test]
fn z8_duration_expiry_on_caster_tenth_turn_and_sourceless_round_wrap() {
    let mut state = new_state("5.5e-srd");
    let mut rng = seeded_rng(31);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-aura-2014",
        &UseOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(state.zones[0].remaining_rounds, Some(10));

    // Advance 9 full rounds (each round has 3 turns -> 27 next_turns returns to Caster)
    for _ in 0..9 {
        for _ in 0..3 {
            engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
        }
        assert_eq!(
            state.zones.len(),
            1,
            "zone must persist before 10th start_turn"
        );
    }
    assert_eq!(state.zones[0].remaining_rounds, Some(1));

    // 10th round: advance to Caster's 10th turn start -> expires
    log.clear();
    for _ in 0..3 {
        engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    }
    assert!(
        state.zones.is_empty(),
        "zone must expire on caster's 10th start_turn"
    );
    assert!(
        log.iter()
            .any(|l| l.contains("ZONE EXPIRED: test-aura-2014-1")),
        "expected ZONE EXPIRED log: {log:?}"
    );

    // Sourceless zone expires on round wrap
    state.zones.push(ActiveZone {
        id: "hazard-1".into(),
        ability: "test-snare".into(),
        source: None,
        cast_level: None,
        geometry: ZoneGeometry::Area {
            shape: combat_sim::space::AreaShape::Sphere,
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
    assert!(state.zones.is_empty());
    assert!(log.iter().any(|l| l.contains("ZONE EXPIRED: hazard-1")));
}

#[test]
fn z9_z10_concentration_cleanup_and_zero_hp_death() {
    let mut state = new_state("5.5e-srd");
    let mut rng = seeded_rng(41);
    let mut log = Vec::new();

    // Cast non-concentration zone + concentration zone
    engine::use_ability(
        &mut state,
        "Caster",
        "test-snare",
        &UseOptions {
            targets: vec!["7,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();
    state.combatants[0].action_used = false;
    engine::use_ability(
        &mut state,
        "Caster",
        "test-aura-2014",
        &UseOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(state.zones.len(), 2);

    // Casting a second concentration zone replaces the first concentration zone (U-B2-7)
    state.combatants[0].action_used = false;
    engine::use_ability(
        &mut state,
        "Caster",
        "test-aura-2024",
        &UseOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        state.zones.iter().filter(|z| z.concentration).count(),
        1,
        "U-B2-7: at most one active concentration zone for caster"
    );
    assert_eq!(state.zones.len(), 2, "non-concentration zone remains");

    // Z-10: Caster drops to 0 HP -> concentration breaks -> concentration zone removed
    engine::damage(&mut state, "Caster", "100", None, false, &mut rng, &mut log).unwrap();
    assert_eq!(state.zones.len(), 1);
    assert!(!state.zones[0].concentration);
    assert_eq!(state.zones[0].ability, "test-snare");
}

#[test]
fn z11_dc_snapshot_frozen_across_save_and_save_ends() {
    let mut state = new_state("5.5e-srd");
    let mut rng = seeded_rng(1); // deterministic low roll so Raider fails DC 15 save
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-snare",
        &UseOptions {
            targets: vec!["7,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();

    assert_eq!(state.zones[0].dc, Some(15));
    // Mutate caster's spellcasting DC down to 9 after zone creation
    if let Some(sc) = std::sync::Arc::make_mut(&mut state.combatants[0].creature)
        .spellcasting
        .as_mut()
    {
        sc.dc = Some(9);
    }

    // If Raider failed initial save, check save_ends DC; otherwise check turn-start save DC
    if let Some(cond) = state.combatants[1]
        .conditions
        .iter()
        .find(|c| c.condition == "snared")
    {
        assert_eq!(
            cond.save_ends.as_ref().map(|s| s.dc),
            Some(15),
            "save_ends DC must use frozen zone DC"
        );
    }
    log.clear();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    assert!(
        log.iter().any(|l| l.contains("vs DC 15")),
        "zone save must still use frozen DC 15, not 9: {log:?}"
    );
}

#[test]
fn z20_seeded_replay_is_byte_identical() {
    let run = || {
        let mut state = new_state("5.5e-srd");
        let mut rng = seeded_rng(999);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Caster",
            "test-snare",
            &UseOptions {
                targets: vec!["7,5".into()],
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .unwrap();
        state.combatants[0].action_used = false;
        engine::use_ability(
            &mut state,
            "Caster",
            "test-aura-appear",
            &UseOptions::default(),
            &mut rng,
            &mut log,
        )
        .unwrap();
        for _ in 0..3 {
            engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
        }
        (log, serde_json::to_string(&state).unwrap())
    };
    let (log1, state1) = run();
    let (log2, state2) = run();
    assert_eq!(log1, log2);
    assert_eq!(state1, state2);
}

#[test]
fn z24_synthetic_edition_trigger_diff_and_multi_instance_upcast() {
    // 2024-style beam at 5th-level slot: on_appear AND on_turn_end must both scale to 5d8
    let mut state = new_state("5.5e-srd");
    let mut rng = seeded_rng(55);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-beam-2024",
        &UseOptions {
            slot_level: Some(5),
            targets: vec!["7,5".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(state.zones[0].cast_level, Some(5));
    assert!(
        log.iter().any(|l| l.contains("5d8")),
        "on_appear must scale to 5d8: {log:?}"
    );
    log.clear();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Raider start (no on_turn_start)
    assert!(!log.iter().any(|l| l.contains("Raider CON save:")));
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Raider end (on_turn_end scales to 5d8)
    assert!(
        log.iter().any(|l| l.contains("Raider CON save:")),
        "2024 beam must fire on_turn_end: {log:?}"
    );
    assert!(
        log.iter().any(|l| l.contains("5d8")),
        "on_turn_end must also scale to 5d8: {log:?}"
    );

    // 2014-style beam at 5th-level slot: no on_appear, fires on_turn_start at 5d8
    let mut state14 = new_state("5e-srd");
    let mut rng14 = seeded_rng(55);
    let mut log14 = Vec::new();
    engine::use_ability(
        &mut state14,
        "Caster",
        "test-beam-2014",
        &UseOptions {
            slot_level: Some(5),
            targets: vec!["7,5".into()],
            ..UseOptions::default()
        },
        &mut rng14,
        &mut log14,
    )
    .unwrap();
    assert!(!log14.iter().any(|l| l.contains("Raider CON save:")));
    log14.clear();
    engine::next_turn(&mut state14, &mut rng14, &mut log14).unwrap(); // Raider start
    assert!(log14.iter().any(|l| l.contains("Raider CON save:")));
    assert!(log14.iter().any(|l| l.contains("5d8")));
}

#[test]
fn z25_immune_creature_is_skipped() {
    let mut state = new_state("5.5e-srd");
    let mut rng = seeded_rng(77);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-aura-2014",
        &UseOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    state.zones[0].immune.push("Raider".into());
    log.clear();

    engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    assert!(
        !log.iter().any(|l| l.contains("Raider WIS save:")),
        "immune creature must not trigger zone save: {log:?}"
    );
}
