//! B2a-4a: `cast --exempt` resolves named creatures into `ActiveZone.immune`
//! (`docs/SPELLCASTING.md` §11.3, §11.5; Z-25, Z-43).
//!
//! Synthetic content only. Validation runs before slot/action payment, so a
//! bad `--exempt` leaves the whole state untouched.

use combat_sim::content::schema::{Ability, ConditionDef, Creature, Encounter, Rules, Scene};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, UseOptions, ZoneCastOptions};
use combat_sim::state::{EncounterState, NewEncounter};
use serde_json::{json, Value};

fn source() -> ContentSource {
    ContentSource::new("synthetic-zones-exempt", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic exempt content should deserialize")
}

fn spell_block(level: u8) -> Value {
    json!({
        "level": level,
        "school": "conjuration",
        "casting_time": {"amount": 1, "unit": "action"},
        "components": {"verbal": true}
    })
}

/// Emulation of `test-aura` with an `on_appear` save.
fn exempt_field(id: &str) -> Value {
    let save_damage = json!({
        "save": {
            "ability": "wis",
            "dc": "{spell_dc}",
            "half": true,
            "on_fail": [{"damage": {"dice": "3d8", "type": "radiant"}}]
        }
    });
    json!({
        "id": id,
        "name": id,
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": "spell-slot-1", "amount": 1},
        "slot_level": 1,
        "range": 0,
        "target": {"type": "self"},
        "area": {"shape": "emanation", "radius": 15},
        "concentration": false,
        "duration": {"minutes": 1},
        "effects": [],
        "zone": {
            "area": {"shape": "emanation", "radius": 15},
            "follow_caster": true,
            "triggers": {"on_appear": [save_damage]}
        },
        "spell": spell_block(1)
    })
}

/// A zoned ability whose `effects` settle instantly, to prove `--exempt` never
/// touches the instantaneous path.
fn exempt_instant(id: &str) -> Value {
    json!({
        "id": id,
        "name": id,
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": "spell-slot-1", "amount": 1},
        "slot_level": 1,
        "range": 30,
        "target": {"type": "creature", "count": 1},
        "effects": [{"damage": {"dice": "2d6", "type": "acid"}}],
        "concentration": false,
        "duration": {"minutes": 1},
        "zone": {
            "area": {"shape": "sphere", "radius": 5},
            "triggers": {}
        },
        "spell": spell_block(1)
    })
}

fn plain_strike(id: &str) -> Value {
    json!({
        "id": id,
        "name": id,
        "activation": "action",
        "range": 30,
        "target": {"type": "creature", "count": 1},
        "effects": [{"damage": {"dice": "1d4", "type": "bludgeoning"}}]
    })
}

fn build_registry() -> ContentRegistry {
    let mut registry = ContentRegistry {
        ruleset: "5e-srd".into(),
        rules: Rules {
            concentration_condition: Some("concentrating".into()),
            ..Rules::default()
        },
        ..ContentRegistry::default()
    };

    let scene: Scene = from_value(json!({
        "id": "exempt-grid",
        "name": "Exempt Grid",
        "mode": "grid",
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec!["...................."; 20]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    let def: ConditionDef = from_value(json!({"id": "concentrating"}));
    registry.conditions.insert(def.id.clone(), def, source());

    for value in [
        exempt_field("test-exempt-field"),
        exempt_instant("test-exempt-instant"),
        plain_strike("test-plain-strike"),
    ] {
        let ability: Ability = from_value(value);
        registry
            .abilities
            .insert(ability.id.clone(), ability, source());
    }

    for value in [
        json!({
            "id": "caster", "name": "Caster", "kind": "pc", "side": "party",
            "level": 5, "ac": 14, "hp": 40, "speed": {"walk": 30}, "init_bonus": 2, "prof": 3,
            "abilities": {"str": 10, "dex": 12, "con": 14, "int": 10, "wis": 16, "cha": 10},
            "spellcasting": {"ability": "wis", "dc": 15, "attack": 7},
            "resources": {"spell-slot-1": {"max": 3, "recharge": "long"}},
            "actions": [
                {"ref": "test-exempt-field"},
                {"ref": "test-exempt-instant"},
                {"ref": "test-plain-strike"}
            ]
        }),
        json!({
            "id": "warden", "name": "Warden", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 120, "speed": {"walk": 30}, "init_bonus": 0,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
        json!({
            "id": "brute", "name": "Brute", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 120, "speed": {"walk": 30}, "init_bonus": -1,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
        json!({
            "id": "scout", "name": "Scout", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 120, "speed": {"walk": 30}, "init_bonus": -2,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
        json!({
            "id": "guard-1", "name": "Guard 1", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 120, "speed": {"walk": 30}, "init_bonus": -3,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
        json!({
            "id": "guard-2", "name": "Guard 2", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 120, "speed": {"walk": 30}, "init_bonus": -4,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        }),
    ] {
        let creature: Creature = from_value(value);
        registry
            .creatures
            .insert(creature.id.clone(), creature, source());
    }

    let encounter: Encounter = from_value(json!({
        "id": "exempt-fight",
        "name": "Exempt Fight",
        "scene": "exempt-grid",
        "party_zone": "floor",
        "members": [
            {"creature": "caster", "name": "Caster", "pos": [5, 5]},
            {"creature": "warden", "name": "Warden", "pos": [6, 5]},
            {"creature": "brute", "name": "Brute", "pos": [7, 5]},
            {"creature": "scout", "name": "Scout", "pos": [18, 5]},
            {"creature": "guard-1", "name": "Guard 1", "pos": [18, 6]},
            {"creature": "guard-2", "name": "Guard 2", "pos": [18, 7]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    registry
}

fn new_state() -> EncounterState {
    let mut state = EncounterState::from_encounter(
        build_registry(),
        &NewEncounter {
            encounter: "exempt-fight".into(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("encounter initializes");
    state.initiative = vec![0, 1, 2, 3, 4, 5];
    state.round = 1;
    state.turn = 0;
    state
}

fn options(exempt: &[&str], targets: &[&str]) -> UseOptions {
    UseOptions {
        targets: targets.iter().map(|name| name.to_string()).collect(),
        zone: ZoneCastOptions {
            exempt: exempt.iter().map(|name| name.to_string()).collect(),
            unanchored: false,
            ring: false,
            side: None,
            facing: None,
        },
        ..UseOptions::default()
    }
}

fn hp(state: &EncounterState, name: &str) -> i32 {
    state.combatants[state.find_index(name).expect(name)].hp
}

#[test]
fn z43_exempt_requires_a_zone_ability_and_pays_nothing() {
    let mut state = new_state();
    let before = state.clone();
    let mut log = Vec::new();
    let error = engine::use_ability(
        &mut state,
        "Caster",
        "test-plain-strike",
        &options(&["Warden"], &["Warden"]),
        &mut seeded_rng(3),
        &mut log,
    )
    .expect_err("an ability without a zone cannot take --exempt");
    assert!(error.to_string().contains("no persistent zone"), "{error}");
    assert_eq!(state, before, "slot, action and log are unchanged");
    assert!(log.is_empty(), "{log:?}");
}

#[test]
fn z43_exempt_unknown_creature_fails_before_payment() {
    let mut state = new_state();
    let before = state.clone();
    let mut log = Vec::new();
    let error = engine::use_ability(
        &mut state,
        "Caster",
        "test-exempt-field",
        &options(&["Nobody"], &[]),
        &mut seeded_rng(3),
        &mut log,
    )
    .expect_err("an unknown --exempt name is refused");
    assert!(error.to_string().contains("Nobody"), "{error}");
    assert_eq!(state, before, "slot, action and log are unchanged");
}

#[test]
fn z43_exempt_ambiguous_name_keeps_the_lookup_candidates() {
    let mut state = new_state();
    let before = state.clone();
    let mut log = Vec::new();
    let error = engine::use_ability(
        &mut state,
        "Caster",
        "test-exempt-field",
        &options(&["Guard"], &[]),
        &mut seeded_rng(3),
        &mut log,
    )
    .expect_err("an ambiguous --exempt prefix is refused");
    let text = error.to_string();
    assert!(
        text.contains("Guard 1") && text.contains("Guard 2"),
        "the refusal lists the candidates: {text}"
    );
    assert!(text.contains("ambiguous"), "{text}");
    assert_eq!(state, before, "slot, action and log are unchanged");
    assert!(log.is_empty(), "{log:?}");
}

#[test]
fn z43_exempt_dedupes_to_canonical_names() {
    let mut state = new_state();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-exempt-field",
        &options(&["Warden", "warden", "Brute"], &[]),
        &mut seeded_rng(5),
        &mut Vec::new(),
    )
    .expect("cast succeeds");
    assert_eq!(state.zones.len(), 1);
    assert_eq!(
        state.zones[0].immune,
        vec!["Warden".to_string(), "Brute".to_string()],
        "duplicates collapse on the canonical combatant name"
    );
}

#[test]
fn z43_exempt_does_not_change_instantaneous_effects() {
    let mut state = new_state();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-exempt-instant",
        &options(&["Warden"], &["Warden"]),
        &mut seeded_rng(9),
        &mut Vec::new(),
    )
    .expect("cast succeeds");
    assert!(
        hp(&state, "Warden") < 120,
        "the instantaneous damage still lands on an exempt creature"
    );
    assert_eq!(state.zones[0].immune, vec!["Warden".to_string()]);
}

#[test]
fn z25_exempt_creature_in_the_zone_takes_no_save_or_damage() {
    let mut state = new_state();
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "test-exempt-field",
        &options(&["Warden"], &[]),
        &mut seeded_rng(7),
        &mut log,
    )
    .expect("cast succeeds");

    assert_eq!(hp(&state, "Warden"), 120, "exempt creature is untouched");
    assert!(
        hp(&state, "Brute") < 120,
        "a non-exempt creature inside the zone still rolls the save"
    );
    assert!(
        !log.iter().any(|line| line.contains("Warden")),
        "the log never mentions the exempt creature: {log:?}"
    );
    assert!(
        log.iter().any(|line| line.contains("Brute")),
        "the non-exempt creature is logged: {log:?}"
    );
}
