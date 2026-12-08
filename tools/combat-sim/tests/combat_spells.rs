//! v1.6 T4 spell-cast settlement tests (TASK-0126 / Issue #248).
//!
//! Synthetic content only: generic names, no campaign data and no book text.
//! Every scenario drives the one spell executor through `engine::use_ability`
//! (CLI cast/use both route here), covering slot payment, upcast tables,
//! cantrip scaling, pact slots, Mystic Arcanum, material declarations and
//! long casting times. Abilities without spell metadata assert the old
//! behavior stays byte-identical.

use std::collections::VecDeque;

use combat_sim::content::schema::{Ability, Creature, Encounter, Scene};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::DiceRng;
use combat_sim::engine::{self, ReadyOptions, UseOptions};
use combat_sim::state::{AddSpec, EncounterState, NewEncounter, ReadyResponse, ReadyTrigger};
use serde_json::{json, Value};

fn source() -> ContentSource {
    ContentSource::new("synthetic-t4-spells", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic spell content should deserialize")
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

fn registry() -> ContentRegistry {
    let mut registry = ContentRegistry {
        ruleset: "2024".to_string(),
        ..ContentRegistry::default()
    };
    let scene: Scene = from_value(json!({
        "id": "arena",
        "name": "Spell Arena",
        "mode": "zones",
        "zones": [{"id": "alpha"}, {"id": "beta"}],
        "edges": [{"a": "alpha", "b": "beta", "distance": 10}]
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());
    for ability in spell_abilities() {
        insert_ability(&mut registry, ability);
    }
    for creature in spell_creatures() {
        insert_creature(&mut registry, creature);
    }
    let encounter: Encounter = from_value(json!({
        "id": "spell-fight",
        "name": "Spell Fight",
        "scene": "arena",
        "party_zone": "alpha",
        "members": [{"creature": "brute-b", "zone": "beta"}]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    registry
}

fn enemy_target() -> Value {
    json!({"type": "creature", "side": "enemy", "count": 1})
}

fn self_target() -> Value {
    json!({"type": "self"})
}

fn ally_target() -> Value {
    json!({"type": "creature", "side": "ally", "count": 1})
}

fn attack_damage(dice: &str, damage_type: &str) -> Value {
    json!({"attack": {
        "to_hit": 5,
        "kind": "ranged",
        "damage": [{"dice": dice, "type": damage_type}]
    }})
}

fn spell_abilities() -> Vec<Value> {
    vec![
        // 1st-level attack spell with an upcast table (2/3/5; 4 is missing on
        // purpose so the fail-closed path can be tested with --slot 4).
        json!({
            "id": "test-bolt", "name": "Test Bolt", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "range": 60,
            "target": enemy_target(),
            "effects": [attack_damage("1d6", "fire")],
            "spell": {
                "level": 1, "school": "evocation",
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true, "somatic": true},
                "ritual": false,
                "upcast": {
                    "text": "higher",
                    "dice_by_level": {"2": "2d6", "3": "3d6", "5": "5d6"}
                }
            }
        }),
        // 3rd-level save spell; the on-fail damage is the main dice.
        json!({
            "id": "test-blast", "name": "Test Blast", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-3", "amount": 1},
            "slot_level": 3,
            "range": 60,
            "target": enemy_target(),
            "effects": [{"save": {
                "ability": "dex", "dc": 12, "half": true,
                "on_fail": [{"damage": {"dice": "1d6", "type": "fire"}}]
            }}],
            "spell": {
                "level": 3,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true},
                "upcast": {
                    "text": "higher",
                    "dice_by_level": {"4": "2d6", "5": "3d6"}
                }
            }
        }),
        // 1st-level heal spell.
        json!({
            "id": "test-mend", "name": "Test Mend", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "range": 60,
            "target": ally_target(),
            "effects": [{"heal": {"dice": "1d4+1"}}],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true},
                "upcast": {"text": "higher", "dice_by_level": {"2": "3d4+1"}}
            }
        }),
        // 1st-level attack spell without an upcast spec.
        json!({
            "id": "test-mark", "name": "Test Mark", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "range": 60,
            "target": enemy_target(),
            "effects": [attack_damage("1d6", "force")],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true},
            }
        }),
        // Damage cantrip with character-level growth.
        json!({
            "id": "test-spark", "name": "Test Spark", "tags": ["spell", "cantrip"],
            "activation": "action",
            "range": 60,
            "target": enemy_target(),
            "effects": [attack_damage("1d6", "fire")],
            "spell": {
                "level": 0,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true, "somatic": true},
                "cantrip_scaling": {
                    "text": "growth",
                    "dice_by_character_level": {"5": "2d6", "11": "3d6", "17": "4d6"}
                }
            }
        }),
        // Damage cantrip without a scaling table.
        json!({
            "id": "plain-spark", "name": "Plain Spark", "tags": ["spell", "cantrip"],
            "activation": "action",
            "range": 60,
            "target": enemy_target(),
            "effects": [attack_damage("1d6", "fire")],
            "spell": {
                "level": 0,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true},
            }
        }),
        // Long casting times (D-11: fail closed inside combat).
        json!({
            "id": "slow-ritual", "name": "Slow Ritual", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "target": self_target(),
            "effects": [{"note": "long ritual"}],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "minute"},
                "components": {"verbal": true},
            }
        }),
        json!({
            "id": "hour-ward", "name": "Hour Ward", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "target": self_target(),
            "effects": [{"note": "hour cast"}],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "hour"},
                "components": {"verbal": true},
            }
        }),
        // Bonus-action casting time stays a normal cast.
        json!({
            "id": "quick-word", "name": "Quick Word", "tags": ["spell"],
            "activation": "bonus",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "target": self_target(),
            "effects": [{"note": "quick"}],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "bonus_action"},
                "components": {"verbal": true},
            }
        }),
        // Material components: costly, consumed, cheap.
        json!({
            "id": "gem-cast", "name": "Gem Cast", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "target": self_target(),
            "effects": [{"note": "gem"}],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {
                    "verbal": true,
                    "material": {"text": "a diamond worth 50 gp", "cost_gp": 50},
                },
            }
        }),
        json!({
            "id": "dust-cast", "name": "Dust Cast", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "target": self_target(),
            "effects": [{"note": "dust"}],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {
                    "verbal": true,
                    "material": {"text": "powdered iron", "consumed": true},
                },
            }
        }),
        json!({
            "id": "free-cast", "name": "Free Cast", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "target": self_target(),
            "effects": [{"note": "fleece"}],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {
                    "verbal": true,
                    "material": {"text": "a bit of fleece"},
                },
            }
        }),
        // Concentration spell for the upcast concentration check.
        json!({
            "id": "test-hold", "name": "Test Hold", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "concentration": true,
            "target": self_target(),
            "effects": [{"note": "hold"}],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true},
            }
        }),
        // Old-style ability without spell metadata: legacy behavior.
        json!({
            "id": "no-meta-bolt", "name": "No Meta Bolt",
            "activation": "action",
            "cost": {"resource": "spell-slot-2", "amount": 1},
            "slot_level": 2,
            "range": 60,
            "target": enemy_target(),
            "effects": [attack_damage("1d8", "force")],
        }),
        // Pact spell: the base ability charges spell-slot-1; the warlock
        // sheet ref overrides it to spell-slot-5 (the T3 spells sync shape).
        json!({
            "id": "pact-bolt", "name": "Pact Bolt", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "range": 60,
            "target": enemy_target(),
            "effects": [attack_damage("1d6", "force")],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true},
                "upcast": {"text": "higher", "dice_by_level": {"2": "2d6", "5": "4d6"}}
            }
        }),
        // Mystic Arcanum spell: base ability charges spell-slot-6; the ref
        // override charges arcanum-6. The upcast table must stay unused.
        json!({
            "id": "arcanum-word", "name": "Arcanum Word", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-6", "amount": 1},
            "slot_level": 6,
            "range": 60,
            "target": enemy_target(),
            "effects": [attack_damage("1d6", "necrotic")],
            "spell": {
                "level": 6,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true},
                "upcast": {"text": "arcanum never adds dice", "dice_by_level": {"6": "5d6"}}
            }
        }),
        // Upcast table but note-only effects: the dice have no main
        // damage/heal to land on, so the cast must fail closed before the
        // action, slot or concentration are touched.
        json!({
            "id": "note-veil", "name": "Note Veil", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "concentration": true,
            "target": self_target(),
            "effects": [{"note": "a veil of pure text"}],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true},
                "upcast": {"text": "higher", "dice_by_level": {"2": "2d6"}}
            }
        }),
    ]
}

fn spell_creatures() -> Vec<Value> {
    vec![
        json!({
            "id": "caster-x", "name": "Caster X", "kind": "pc", "side": "party",
            "level": 5,
            "ac": 12, "hp": 30, "speed": {"walk": 30}, "init_bonus": 5, "prof": 2,
            "abilities": {"str": 8, "dex": 12, "con": 14, "int": 16, "wis": 10, "cha": 10},
            "resources": {
                "spell-slot-1": {"max": 4, "recharge": "long"},
                "spell-slot-2": {"max": 3, "recharge": "long"},
                "spell-slot-3": {"max": 2, "recharge": "long"},
                "spell-slot-5": {"max": 1, "recharge": "long"},
            },
            "actions": [
                {"ref": "test-bolt"}, {"ref": "test-blast"}, {"ref": "test-mend"},
                {"ref": "test-mark"}, {"ref": "test-spark"}, {"ref": "plain-spark"},
                {"ref": "slow-ritual"}, {"ref": "hour-ward"}, {"ref": "quick-word"},
                {"ref": "gem-cast"}, {"ref": "dust-cast"}, {"ref": "free-cast"},
                {"ref": "test-hold"}, {"ref": "no-meta-bolt"},
                {"ref": "note-veil"},
            ],
        }),
        json!({
            "id": "low-caster", "name": "Low Caster", "kind": "pc", "side": "party",
            "level": 3,
            "ac": 12, "hp": 30, "speed": {"walk": 30}, "init_bonus": 5, "prof": 2,
            "abilities": {"str": 8, "dex": 12, "con": 14, "int": 16, "wis": 10, "cha": 10},
            "actions": [{"ref": "test-spark"}, {"ref": "plain-spark"}],
        }),
        json!({
            "id": "warlock-x", "name": "Pact Caster", "kind": "pc", "side": "party",
            "level": 5,
            "ac": 12, "hp": 30, "speed": {"walk": 30}, "init_bonus": 5, "prof": 2,
            "abilities": {"str": 8, "dex": 12, "con": 14, "int": 10, "wis": 10, "cha": 16},
            "resources": {
                "spell-slot-5": {"max": 2, "recharge": "short"},
                "arcanum-6": {"max": 1, "recharge": "long"},
            },
            "actions": [
                {"ref": "pact-bolt", "cost": {"resource": "spell-slot-5", "amount": 1}},
                {"ref": "arcanum-word", "cost": {"resource": "arcanum-6", "amount": 1}},
            ],
        }),
        json!({
            "id": "ally-a", "name": "Ally A", "kind": "pc", "side": "party",
            "ac": 14, "hp": 40, "speed": {"walk": 30}, "init_bonus": 0, "prof": 2,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10},
        }),
        json!({
            "id": "brute-b", "name": "Brute B", "kind": "monster", "side": "enemy",
            "ac": 10, "hp": 100, "speed": {"walk": 30}, "init_bonus": 0, "prof": 2,
            "abilities": {"str": 16, "dex": 10, "con": 14, "int": 8, "wis": 10, "cha": 8},
        }),
    ]
}

fn encounter_state(party: &[&str]) -> EncounterState {
    let options = NewEncounter {
        encounter: "spell-fight".to_string(),
        party: party.iter().map(|name| name.to_string()).collect(),
        party_zone: None,
        adds: Vec::<AddSpec>::new(),
        in_lair: false,
    };
    EncounterState::from_encounter(registry(), &options)
        .expect("spell fixture encounter should build")
}

#[derive(Debug, Default)]
struct ScriptedRng {
    values: VecDeque<u32>,
}

impl ScriptedRng {
    fn new(values: &[u32]) -> Self {
        Self {
            values: values.iter().copied().collect(),
        }
    }
}

impl DiceRng for ScriptedRng {
    fn roll_die(&mut self, sides: u32) -> u32 {
        self.values
            .pop_front()
            .unwrap_or_else(|| panic!("scripted RNG ran out while rolling d{sides}"))
    }
}

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn resource(state: &EncounterState, name: &str, id: &str) -> i32 {
    state.combatants[index(state, name)]
        .resource(id)
        .unwrap_or_else(|| panic!("missing resource {id}"))
        .current
}

fn cast_options(
    target: &str,
    slot: Option<i32>,
    material: Option<&str>,
    ignore_components: bool,
) -> UseOptions {
    UseOptions {
        targets: vec![target.to_string()],
        slot_level: slot,
        material: material.map(|text| text.to_string()),
        ignore_components,
        ..UseOptions::default()
    }
}

#[test]
fn upcast_spends_the_requested_slot_and_replaces_attack_dice() {
    let mut state = encounter_state(&["caster-x"]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster X",
        "test-bolt",
        &cast_options("Brute B", Some(2), None, false),
        &mut ScriptedRng::new(&[15, 4, 5]),
        &mut log,
    )
    .unwrap();
    assert_eq!(
        resource(&state, "Caster X", "spell-slot-1"),
        4,
        "base slot untouched"
    );
    assert_eq!(
        resource(&state, "Caster X", "spell-slot-2"),
        2,
        "slot 2 paid"
    );
    assert!(
        log.iter()
            .any(|line| line.contains("spends 1 spell-slot-2")),
        "{log:?}"
    );
    assert!(log.iter().any(|line| line.contains("2d6(4,5)")), "{log:?}");
    assert!(!log.iter().any(|line| line.contains("1d6(")), "{log:?}");
    assert_eq!(
        state.combatants[index(&state, "Brute B")].hp,
        100 - 9,
        "upcast dice deal the damage"
    );
    // The slot context follows the cast: the effect source carries level 2.
    assert!(
        !log.iter().any(|line| line.contains("UPCAST NOT MODELED")),
        "{log:?}"
    );
}

#[test]
fn upcast_replaces_save_damage_dice() {
    let mut state = encounter_state(&["caster-x"]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster X",
        "test-blast",
        &cast_options("Brute B", Some(5), None, false),
        &mut ScriptedRng::new(&[2, 3, 4, 5]),
        &mut log,
    )
    .unwrap();
    assert_eq!(
        resource(&state, "Caster X", "spell-slot-5"),
        0,
        "slot 5 paid"
    );
    assert_eq!(
        resource(&state, "Caster X", "spell-slot-3"),
        2,
        "base slot untouched"
    );
    assert!(
        log.iter().any(|line| line.contains("3d6(3,4,5)")),
        "{log:?}"
    );
    assert_eq!(state.combatants[index(&state, "Brute B")].hp, 100 - 12);
}

#[test]
fn upcast_replaces_heal_dice() {
    let mut state = encounter_state(&["caster-x", "ally-a"]);
    let mut log = Vec::new();
    engine::damage(
        &mut state,
        "Ally A",
        "20",
        None,
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    engine::use_ability(
        &mut state,
        "Caster X",
        "test-mend",
        &cast_options("Ally A", Some(2), None, false),
        &mut ScriptedRng::new(&[3, 4, 1]),
        &mut log,
    )
    .unwrap();
    assert_eq!(
        resource(&state, "Caster X", "spell-slot-2"),
        2,
        "slot 2 paid"
    );
    assert_eq!(
        resource(&state, "Caster X", "spell-slot-1"),
        4,
        "base slot untouched"
    );
    assert!(log.iter().any(|line| line.contains("3d4")), "{log:?}");
    assert_eq!(
        state.combatants[index(&state, "Ally A")].hp,
        20 + (3 + 4 + 1 + 1)
    );
}

#[test]
fn upcast_without_table_entry_fails_closed() {
    let mut state = encounter_state(&["caster-x"]);
    let mut log = Vec::new();
    let error = engine::use_ability(
        &mut state,
        "Caster X",
        "test-blast",
        &cast_options("Brute B", Some(6), None, false),
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("no upcast entry for slot level 6"),
        "{error}"
    );
    // Fail closed: nothing was spent and the target is unharmed.
    assert_eq!(resource(&state, "Caster X", "spell-slot-3"), 2);
    assert_eq!(state.combatants[index(&state, "Brute B")].hp, 100);
}

#[test]
fn upcast_without_main_damage_or_heal_fails_before_spending() {
    // The spell has an upcast table but note-only effects, so the dice have
    // no main damage/heal to land on. The failure must happen in the plan
    // phase: action, slot and concentration all stay untouched (round-1
    // review fix; note-veil is concentration so the old order would have
    // started concentration before bailing).
    let mut state = encounter_state(&["caster-x"]);
    let mut log = Vec::new();
    let error = engine::use_ability(
        &mut state,
        "Caster X",
        "note-veil",
        &cast_options("Caster X", Some(2), None, false),
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("no main damage or heal effect to scale"),
        "{error}"
    );
    assert!(
        !state.combatants[index(&state, "Caster X")].action_used,
        "the action was not spent"
    );
    assert_eq!(
        resource(&state, "Caster X", "spell-slot-1"),
        4,
        "base slot untouched"
    );
    assert_eq!(
        resource(&state, "Caster X", "spell-slot-2"),
        3,
        "no slot spent"
    );
    assert!(
        !state.concentration.contains_key("Caster X"),
        "concentration untouched"
    );
    assert!(
        !log.iter().any(|line| line.contains("MANUAL")),
        "no manual note: {log:?}"
    );
    assert!(
        !log.iter().any(|line| line.contains("uses Note Veil")),
        "no effect settlement: {log:?}"
    );
}

#[test]
fn slot_below_base_level_is_rejected() {
    let mut state = encounter_state(&["caster-x"]);
    let mut log = Vec::new();
    let error = engine::use_ability(
        &mut state,
        "Caster X",
        "test-blast",
        &cast_options("Brute B", Some(2), None, false),
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("below the base level 3"),
        "{error}"
    );
    assert_eq!(resource(&state, "Caster X", "spell-slot-2"), 3);
}

#[test]
fn slot_above_nine_is_rejected() {
    let mut state = encounter_state(&["caster-x"]);
    let error = engine::use_ability(
        &mut state,
        "Caster X",
        "test-bolt",
        &cast_options("Brute B", Some(10), None, false),
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("exceeds the highest spell slot level"),
        "{error}"
    );
}

#[test]
fn cast_without_upcast_spec_allows_base_effects_and_logs() {
    let mut state = encounter_state(&["caster-x"]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster X",
        "test-mark",
        &cast_options("Brute B", Some(2), None, false),
        &mut ScriptedRng::new(&[15, 3]),
        &mut log,
    )
    .unwrap();
    assert_eq!(resource(&state, "Caster X", "spell-slot-2"), 2);
    assert!(
        log.iter().any(|line| line.contains("UPCAST NOT MODELED")),
        "{log:?}"
    );
    assert!(log.iter().any(|line| line.contains("1d6(3)")), "{log:?}");
}

#[test]
fn cantrips_reject_spell_slots() {
    let mut state = encounter_state(&["caster-x"]);
    let error = engine::use_ability(
        &mut state,
        "Caster X",
        "test-spark",
        &cast_options("Brute B", Some(2), None, false),
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("cantrip and cannot be cast with a spell slot"),
        "{error}"
    );
}

#[test]
fn cantrip_scaling_picks_the_highest_character_level_key() {
    // Level 5 caster: table key 5 applies.
    let mut state = encounter_state(&["caster-x"]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster X",
        "test-spark",
        &cast_options("Brute B", None, None, false),
        &mut ScriptedRng::new(&[15, 4, 5]),
        &mut log,
    )
    .unwrap();
    assert!(log.iter().any(|line| line.contains("2d6(4,5)")), "{log:?}");
    assert_eq!(state.combatants[index(&state, "Brute B")].hp, 100 - 9);

    // Level 3 caster: below the first key, so the base dice stay.
    let mut state = encounter_state(&["low-caster"]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Low Caster",
        "test-spark",
        &cast_options("Brute B", None, None, false),
        &mut ScriptedRng::new(&[15, 3]),
        &mut log,
    )
    .unwrap();
    assert!(log.iter().any(|line| line.contains("1d6(3)")), "{log:?}");
}

#[test]
fn cantrip_without_scaling_table_uses_base_dice() {
    let mut state = encounter_state(&["caster-x"]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster X",
        "plain-spark",
        &cast_options("Brute B", None, None, false),
        &mut ScriptedRng::new(&[15, 3]),
        &mut log,
    )
    .unwrap();
    assert!(log.iter().any(|line| line.contains("1d6(3)")), "{log:?}");
}

#[test]
fn pact_cast_pays_the_override_slot_and_casts_at_the_pact_ring() {
    let mut state = encounter_state(&["warlock-x"]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Pact Caster",
        "pact-bolt",
        &cast_options("Brute B", None, None, false),
        &mut ScriptedRng::new(&[15, 1, 2, 3, 4]),
        &mut log,
    )
    .unwrap();
    assert_eq!(
        resource(&state, "Pact Caster", "spell-slot-5"),
        1,
        "the pact slot is charged"
    );
    assert!(
        log.iter()
            .any(|line| line.contains("spends 1 spell-slot-5")),
        "{log:?}"
    );
    // The dice table is picked at the pact ring (5), not the base ring (1).
    assert!(
        log.iter().any(|line| line.contains("4d6(1,2,3,4)")),
        "{log:?}"
    );
    assert!(!log.iter().any(|line| line.contains("1d6(")), "{log:?}");
}

#[test]
fn pact_cast_rejects_slot_override() {
    let mut state = encounter_state(&["warlock-x"]);
    let error = engine::use_ability(
        &mut state,
        "Pact Caster",
        "pact-bolt",
        &cast_options("Brute B", Some(2), None, false),
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("pact magic slots and can only be cast at slot level 5"),
        "{error}"
    );
    assert_eq!(
        resource(&state, "Pact Caster", "spell-slot-5"),
        2,
        "nothing spent"
    );
}

#[test]
fn arcanum_consumes_the_arcanum_resource_without_slots_or_dice() {
    let mut state = encounter_state(&["warlock-x"]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Pact Caster",
        "arcanum-word",
        &cast_options("Brute B", None, None, false),
        &mut ScriptedRng::new(&[15, 3]),
        &mut log,
    )
    .unwrap();
    assert_eq!(
        resource(&state, "Pact Caster", "arcanum-6"),
        0,
        "arcanum spent"
    );
    assert!(
        log.iter().any(|line| line.contains("spends 1 arcanum-6")),
        "{log:?}"
    );
    // Mystic Arcanum never adds dice, even though the table has a ring-6 entry.
    assert!(log.iter().any(|line| line.contains("1d6(3)")), "{log:?}");
    assert!(!log.iter().any(|line| line.contains("5d6(")), "{log:?}");
}

#[test]
fn arcanum_rejects_slot_override() {
    let mut state = encounter_state(&["warlock-x"]);
    let error = engine::use_ability(
        &mut state,
        "Pact Caster",
        "arcanum-word",
        &cast_options("Brute B", Some(6), None, false),
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Mystic Arcanum spell and consumes arcanum-6"),
        "{error}"
    );
    assert_eq!(
        resource(&state, "Pact Caster", "arcanum-6"),
        1,
        "nothing spent"
    );
}

#[test]
fn costly_material_requires_a_declaration() {
    let mut state = encounter_state(&["caster-x"]);
    let error = engine::use_ability(
        &mut state,
        "Caster X",
        "gem-cast",
        &cast_options("Caster X", None, None, false),
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("needs a material component that costs 50 gp"),
        "{error}"
    );
    assert_eq!(
        resource(&state, "Caster X", "spell-slot-1"),
        4,
        "nothing spent"
    );

    // A non-empty declaration lets the cast through and is logged verbatim.
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster X",
        "gem-cast",
        &cast_options("Caster X", None, Some("a diamond worth 50 gp"), false),
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert_eq!(resource(&state, "Caster X", "spell-slot-1"), 3);
    assert!(
        log.iter()
            .any(|line| line.contains("MATERIAL DECLARED: a diamond worth 50 gp")),
        "{log:?}"
    );

    // An empty declaration is not a declaration.
    let error = engine::use_ability(
        &mut state,
        "Caster X",
        "gem-cast",
        &cast_options("Caster X", None, Some("   "), false),
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("needs a material component"),
        "{error}"
    );
}

#[test]
fn consumed_material_requires_a_declaration_and_logs_consumption() {
    let mut state = encounter_state(&["caster-x"]);
    let error = engine::use_ability(
        &mut state,
        "Caster X",
        "dust-cast",
        &cast_options("Caster X", None, None, false),
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("needs a material component that is consumed"),
        "{error}"
    );

    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster X",
        "dust-cast",
        &cast_options("Caster X", None, Some("powdered iron"), false),
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(
        log.iter()
            .any(|line| line.contains("MATERIAL CONSUMED: powdered iron")),
        "{log:?}"
    );
    assert!(
        log.iter()
            .any(|line| line.contains("MATERIAL DECLARED: powdered iron")),
        "{log:?}"
    );
}

#[test]
fn ignore_components_overrides_the_declaration_and_logs() {
    let mut state = encounter_state(&["caster-x"]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster X",
        "gem-cast",
        &cast_options("Caster X", None, None, true),
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert_eq!(
        resource(&state, "Caster X", "spell-slot-1"),
        3,
        "the cast succeeds"
    );
    assert!(
        log.iter().any(|line| line.contains("COMPONENTS IGNORED")),
        "{log:?}"
    );
}

#[test]
fn cheap_material_needs_no_declaration() {
    let mut state = encounter_state(&["caster-x"]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster X",
        "free-cast",
        &cast_options("Caster X", None, None, false),
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert_eq!(resource(&state, "Caster X", "spell-slot-1"), 3);
    assert!(
        !log.iter().any(|line| line.contains("COMPONENTS IGNORED")),
        "{log:?}"
    );
    assert!(
        !log.iter().any(|line| line.contains("MATERIAL CONSUMED")),
        "{log:?}"
    );
}

#[test]
fn minute_and_hour_casting_times_require_the_long_casting_flow() {
    for ability in ["slow-ritual", "hour-ward"] {
        let mut state = encounter_state(&["caster-x"]);
        let error = engine::use_ability(
            &mut state,
            "Caster X",
            ability,
            &cast_options("Caster X", None, None, false),
            &mut ScriptedRng::new(&[]),
            &mut Vec::new(),
        )
        .unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("cannot be completed within a combat round"),
            "{message}"
        );
        assert!(
            message.contains("use talkdnd time casting"),
            "the error points to the long casting flow: {message}"
        );
        assert_eq!(
            resource(&state, "Caster X", "spell-slot-1"),
            4,
            "nothing spent for {ability}"
        );
    }
}

#[test]
fn spell_turn_limits_follow_the_edition_and_survive_reload() {
    for (edition, rule) in [("2014", "one-action cantrip"), ("2024", "one spell slot")] {
        for first in ["quick-word", "test-hold"] {
            let mut state = encounter_state(&["caster-x"]);
            std::sync::Arc::make_mut(&mut state.content).ruleset = edition.into();
            let caster = index(&state, "Caster X");
            let brute = index(&state, "Brute B");
            let mut rng = ScriptedRng::default();
            engine::init(
                &mut state,
                &[(caster, 20), (brute, 10)],
                &mut rng,
                &mut Vec::new(),
            )
            .unwrap();
            let options = cast_options("Caster X", None, None, false);
            engine::use_ability(
                &mut state,
                "Caster X",
                first,
                &options,
                &mut rng,
                &mut Vec::new(),
            )
            .unwrap();
            let saved = serde_json::to_vec(&state).unwrap();
            let mut reloaded: EncounterState = serde_json::from_slice(&saved).unwrap();
            reloaded.rebuild_caches();
            let other = if first == "quick-word" {
                "test-hold"
            } else {
                "quick-word"
            };
            let error = engine::use_ability(
                &mut reloaded,
                "Caster X",
                other,
                &options,
                &mut rng,
                &mut Vec::new(),
            )
            .unwrap_err();
            assert!(error.to_string().contains(rule), "{error}");
            assert_eq!(
                serde_json::to_value(&reloaded).unwrap(),
                serde_json::to_value(&state).unwrap()
            );
            assert_eq!(resource(&reloaded, "Caster X", "spell-slot-1"), 3);

            if first == "quick-word" {
                let error = engine::ready(
                    &mut reloaded,
                    "Caster X",
                    &ReadyOptions {
                        description: "When the fight moves".into(),
                        trigger: ReadyTrigger::Manual,
                        response: ReadyResponse::Ability {
                            ability: "test-hold".into(),
                            target: None,
                        },
                    },
                    &mut Vec::new(),
                )
                .unwrap_err();
                assert!(error.to_string().contains(rule), "{error}");
                engine::use_ability(
                    &mut reloaded,
                    "Caster X",
                    "no-meta-bolt",
                    &cast_options("Brute B", None, None, false),
                    &mut rng,
                    &mut Vec::new(),
                )
                .expect_err("a legacy slotted spell still counts");
                engine::use_ability(
                    &mut reloaded,
                    "Caster X",
                    "test-spark",
                    &cast_options("Brute B", None, None, false),
                    &mut ScriptedRng::new(&[15, 2, 3]),
                    &mut Vec::new(),
                )
                .unwrap();
                assert_eq!(resource(&reloaded, "Caster X", "spell-slot-1"), 3);
            }
            engine::next_turn(&mut reloaded, &mut rng, &mut Vec::new()).unwrap();
            engine::next_turn(&mut reloaded, &mut rng, &mut Vec::new()).unwrap();
            engine::use_ability(
                &mut reloaded,
                "Caster X",
                other,
                &options,
                &mut rng,
                &mut Vec::new(),
            )
            .unwrap();
            assert_eq!(resource(&reloaded, "Caster X", "spell-slot-1"), 2);
        }
    }
}

#[test]
fn using_a_slot_on_another_creatures_turn_resets_when_that_turn_ends() {
    let mut state = encounter_state(&["caster-x", "ally-a"]);
    let caster = index(&state, "Caster X");
    let ally = index(&state, "Ally A");
    let brute = index(&state, "Brute B");
    let mut rng = ScriptedRng::default();
    let mut log = Vec::new();
    engine::init(
        &mut state,
        &[(caster, 10), (ally, 20), (brute, 30)],
        &mut rng,
        &mut log,
    )
    .unwrap();
    engine::spend_spell_slot(&mut state, "Caster X", 1, &mut log).unwrap();
    assert!(engine::spend_spell_slot(&mut state, "Caster X", 2, &mut log).is_err());
    assert_eq!(resource(&state, "Caster X", "spell-slot-2"), 3);
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    assert_eq!(state.current_index(), Some(ally));
    engine::spend_spell_slot(&mut state, "Caster X", 2, &mut log).unwrap();
    assert_eq!(resource(&state, "Caster X", "spell-slot-2"), 2);
}

#[test]
fn bonus_action_casting_time_is_unchanged() {
    let mut state = encounter_state(&["caster-x"]);
    engine::use_ability(
        &mut state,
        "Caster X",
        "quick-word",
        &cast_options("Caster X", None, None, false),
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(resource(&state, "Caster X", "spell-slot-1"), 3);
}

#[test]
fn abilities_without_spell_metadata_are_unchanged() {
    // --slot keeps the legacy meaning: context only, base cost charged.
    let mut state = encounter_state(&["caster-x"]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster X",
        "no-meta-bolt",
        &cast_options("Brute B", Some(5), None, false),
        &mut ScriptedRng::new(&[15, 6]),
        &mut log,
    )
    .unwrap();
    assert_eq!(
        resource(&state, "Caster X", "spell-slot-2"),
        2,
        "the base cost resource is charged, not slot 5"
    );
    assert!(log.iter().any(|line| line.contains("1d8(6)")), "{log:?}");
    assert!(
        !log.iter().any(|line| line.contains("UPCAST NOT MODELED")),
        "legacy abilities never hit the spell checks: {log:?}"
    );

    // A slot below the stored ring is also accepted (no spell validation).
    let mut state = encounter_state(&["caster-x"]);
    engine::use_ability(
        &mut state,
        "Caster X",
        "no-meta-bolt",
        &cast_options("Brute B", Some(1), None, false),
        &mut ScriptedRng::new(&[15, 6]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(resource(&state, "Caster X", "spell-slot-2"), 2);

    // The new flags are inert for legacy abilities.
    let mut state = encounter_state(&["caster-x"]);
    engine::use_ability(
        &mut state,
        "Caster X",
        "no-meta-bolt",
        &cast_options("Brute B", None, Some("anything"), true),
        &mut ScriptedRng::new(&[15, 6]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(resource(&state, "Caster X", "spell-slot-2"), 2);
}

#[test]
fn upcast_concentration_spell_still_starts_concentration() {
    let mut state = encounter_state(&["caster-x"]);
    engine::use_ability(
        &mut state,
        "Caster X",
        "test-hold",
        &cast_options("Caster X", Some(3), None, false),
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(
        state.concentration.contains_key("Caster X"),
        "concentration starts on an upcast cast"
    );
    assert_eq!(
        resource(&state, "Caster X", "spell-slot-3"),
        1,
        "slot 3 paid"
    );
}

#[test]
fn ready_setup_pays_the_ref_override_for_spell_abilities() {
    // Ready is prepaid and must keep working for spell abilities whose sheet
    // ref overrides the cost (the pact-caster shape).
    let mut state = encounter_state(&["warlock-x"]);
    let options = ReadyOptions {
        trigger: ReadyTrigger::Manual,
        description: "hold the bolt".to_string(),
        response: ReadyResponse::Ability {
            ability: "pact-bolt".to_string(),
            target: Some("Brute B".to_string()),
        },
    };
    engine::ready(&mut state, "Pact Caster", &options, &mut Vec::new()).unwrap();
    assert_eq!(
        resource(&state, "Pact Caster", "spell-slot-5"),
        1,
        "ready setup pays the overridden pact cost"
    );
}

// ---------------------------------------------------------------------------
// Counterspell (CS-1..CS-4, docs/SPELLCASTING.md §9)
// ---------------------------------------------------------------------------

fn counterspell_ability_2014() -> Value {
    json!({
        "id": "counterspell",
        "name": "Counterspell",
        "tags": ["spell", "abjuration"],
        "activation": "reaction",
        "cost": {"resource": "spell-slot-3", "amount": 1},
        "slot_level": 3,
        "range": 60,
        "target": {"type": "self"},
        "triggers": [{
            "on": "on_spell_cast",
            "reaction": true,
            "when": {"attacker_within": 60},
            "effects": [{
                "interrupt_spell": {
                    "auto_max_level": 3,
                    "scale_with_slot": true,
                    "check": {"ability": "spellcasting", "dc_base": 10, "plus_source_level": true},
                    "cancel": {"refund_slot": false, "waste_action": true}
                }
            }]
        }],
        "spell": {
            "level": 3,
            "school": "abjuration",
            "casting_time": {"amount": 1, "unit": "reaction"},
            "components": {"verbal": false, "somatic": true},
            "ritual": false,
            "classes": ["wizard"],
            "range_text": "60 feet",
            "duration_text": "Instantaneous"
        }
    })
}

fn counterspell_ability_2024() -> Value {
    json!({
        "id": "counterspell",
        "name": "Counterspell",
        "tags": ["spell", "abjuration"],
        "activation": "reaction",
        "cost": {"resource": "spell-slot-3", "amount": 1},
        "slot_level": 3,
        "range": 60,
        "target": {"type": "self"},
        "triggers": [{
            "on": "on_spell_cast",
            "reaction": true,
            "when": {"all": [{"attacker_within": 60}, {"source_has_any_component": true}]},
            "effects": [{
                "interrupt_spell": {
                    "auto_max_level": null,
                    "scale_with_slot": false,
                    "save": {"ability": "con", "dc": "{spell_dc}"},
                    "cancel": {"refund_slot": true, "waste_action": true, "clear_turn_marker": true}
                }
            }]
        }],
        "spell": {
            "level": 3,
            "school": "abjuration",
            "casting_time": {"amount": 1, "unit": "reaction"},
            "components": {"verbal": false, "somatic": true},
            "ritual": false,
            "classes": ["wizard"],
            "range_text": "60 feet",
            "duration_text": "Instantaneous"
        }
    })
}

fn counterspell_registry(ruleset: &str) -> ContentRegistry {
    let mut reg = registry();
    reg.ruleset = ruleset.to_string();
    insert_ability(
        &mut reg,
        if ruleset == "2014" {
            counterspell_ability_2014()
        } else {
            counterspell_ability_2024()
        },
    );
    insert_ability(
        &mut reg,
        json!({
            "id": "blast-3", "name": "Blast 3", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-3", "amount": 1},
            "slot_level": 3, "range": 60,
            "target": enemy_target(),
            "effects": [attack_damage("6d6", "fire")],
            "spell": {
                "level": 3, "school": "evocation",
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true, "somatic": true},
                "ritual": false, "classes": ["wizard"],
                "range_text": "60 feet", "duration_text": "Instantaneous"
            }
        }),
    );
    insert_ability(
        &mut reg,
        json!({
            "id": "blast-5", "name": "Blast 5", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-5", "amount": 1},
            "slot_level": 5, "range": 60,
            "target": enemy_target(),
            "effects": [attack_damage("8d6", "fire")],
            "spell": {
                "level": 5, "school": "evocation",
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true, "somatic": true},
                "ritual": false, "classes": ["wizard"],
                "range_text": "60 feet", "duration_text": "Instantaneous"
            }
        }),
    );
    insert_ability(
        &mut reg,
        json!({
            "id": "silent-bolt", "name": "Silent Bolt", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-3", "amount": 1},
            "slot_level": 3, "range": 60,
            "target": enemy_target(),
            "effects": [attack_damage("4d6", "force")],
            "spell": {
                "level": 3, "school": "evocation",
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": false, "somatic": false},
                "ritual": false, "classes": ["wizard"],
                "range_text": "60 feet", "duration_text": "Instantaneous"
            }
        }),
    );
    insert_creature(
        &mut reg,
        json!({
            "id": "npc-caster", "name": "NPC Caster", "kind": "monster", "side": "enemy",
            "hp": 40, "ac": 12,
            "abilities": {"str": 10, "dex": 12, "con": 10, "int": 16, "wis": 10, "cha": 10},
            "spellcasting": {"ability": "int", "dc": 14, "attack": 6},
            "resources": {
                "spell-slot-3": {"max": 2, "recharge": "long"},
                "spell-slot-4": {"max": 1, "recharge": "long"},
                "spell-slot-5": {"max": 1, "recharge": "long"}
            },
            "actions": [
                {"ref": "blast-3"},
                {"ref": "blast-5"},
                {"ref": "silent-bolt"}
            ]
        }),
    );
    insert_creature(
        &mut reg,
        json!({
            "id": "npc-counterer", "name": "NPC Counterer", "kind": "monster", "side": "party",
            "hp": 40, "ac": 12,
            "abilities": {"str": 10, "dex": 12, "con": 12, "int": 18, "wis": 10, "cha": 10},
            "spellcasting": {"ability": "int", "dc": 15, "attack": 7},
            "resources": {
                "spell-slot-3": {"max": 2, "recharge": "long"},
                "spell-slot-4": {"max": 1, "recharge": "long"}
            },
            "actions": [
                {"ref": "counterspell"},
                {"ref": "blast-3"}
            ]
        }),
    );
    let cs_enc: Encounter = from_value(json!({
        "id": "cs-fight",
        "name": "Counterspell Fight",
        "scene": "arena",
        "party_zone": "alpha",
        "members": [{"creature": "npc-caster", "zone": "beta"}]
    }));
    reg.encounters.insert(cs_enc.id.clone(), cs_enc, source());
    reg
}

fn counterspell_state(ruleset: &str, party: &[&str], _foes: &[(&str, &str)]) -> EncounterState {
    let reg = counterspell_registry(ruleset);
    let mut state = EncounterState::from_encounter(
        reg,
        &NewEncounter {
            encounter: "cs-fight".to_string(),
            party_zone: Some("alpha".to_string()),
            party: party.iter().map(|id| (*id).to_string()).collect(),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("counterspell state");
    let overrides: Vec<(usize, i32)> = (0..state.combatants.len())
        .map(|i| (i, 20 - i as i32))
        .collect();
    engine::init(
        &mut state,
        &overrides,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    state
}

#[test]
fn counterspell_2014_auto_check_upcast_and_componentless() {
    // S-1: 2014 3rd-level spell countered automatically by 3rd-level slot; both slots spent, 0 damage.
    let mut state = counterspell_state("2014", &["npc-counterer"], &[("npc-caster", "beta")]);
    let mut logs = Vec::new();
    engine::use_ability(
        &mut state,
        "NPC Caster",
        "blast-3",
        &cast_options("NPC Counterer", None, None, false),
        &mut ScriptedRng::new(&[]),
        &mut logs,
    )
    .unwrap();
    let counterer = state.find_index("NPC Counterer").unwrap();
    assert!(
        logs.iter()
            .any(|l| l.contains("COUNTERSPELL: NPC Counterer counters Blast 3")),
        "{logs:?}"
    );
    assert_eq!(state.combatants[counterer].hp, 40, "no damage dealt");
    assert_eq!(
        resource(&state, "NPC Caster", "spell-slot-3"),
        1,
        "2014 caster still spends slot"
    );
    assert_eq!(
        resource(&state, "NPC Counterer", "spell-slot-3"),
        1,
        "counterer spends slot"
    );

    // S-2 & S-3: 2014 5th-level spell triggers INT check DC 15 (10 + 5).
    // Counterer INT mod +4: roll 11 -> 15 success; roll 10 -> 14 failure.
    let mut state = counterspell_state("2014", &["npc-counterer"], &[("npc-caster", "beta")]);
    let counterer = state.find_index("NPC Counterer").unwrap();
    let mut logs = Vec::new();
    engine::use_ability(
        &mut state,
        "NPC Caster",
        "blast-5",
        &cast_options("NPC Counterer", None, None, false),
        &mut ScriptedRng::new(&[11]),
        &mut logs,
    )
    .unwrap();
    assert!(
        logs.iter()
            .any(|l| l
                .contains("COUNTERSPELL CHECK: NPC Counterer d20 11 + 4 = 15 vs DC 15 success")),
        "{logs:?}"
    );
    assert_eq!(state.combatants[counterer].hp, 40);

    let mut state = counterspell_state("2014", &["npc-counterer"], &[("npc-caster", "beta")]);
    let counterer = state.find_index("NPC Counterer").unwrap();
    let mut logs = Vec::new();
    engine::use_ability(
        &mut state,
        "NPC Caster",
        "blast-5",
        &cast_options("NPC Counterer", None, None, false),
        &mut ScriptedRng::new(&[10, 18, 3, 3, 3, 3, 3, 3, 3, 3]),
        &mut logs,
    )
    .unwrap();
    assert!(
        logs.iter()
            .any(|l| l
                .contains("COUNTERSPELL CHECK: NPC Counterer d20 10 + 4 = 14 vs DC 15 failure")),
        "{logs:?}"
    );
    assert!(
        logs.iter()
            .any(|l| l.contains("COUNTERSPELL FAILED: Blast 5 resolves")),
        "{logs:?}"
    );
    assert!(
        state.combatants[counterer].hp < 40,
        "failed counterspell lets spell hit"
    );

    // S-5: 2014 counters component-less spell.
    let mut state = counterspell_state("2014", &["npc-counterer"], &[("npc-caster", "beta")]);
    let mut logs = Vec::new();
    engine::use_ability(
        &mut state,
        "NPC Caster",
        "silent-bolt",
        &cast_options("NPC Counterer", None, None, false),
        &mut ScriptedRng::new(&[]),
        &mut logs,
    )
    .unwrap();
    assert!(
        logs.iter()
            .any(|l| l.contains("COUNTERSPELL: NPC Counterer counters Silent Bolt")),
        "{logs:?}"
    );
}

#[test]
fn counterspell_2024_save_refund_turn_marker_and_componentless() {
    // S-6: 2024 caster CON save fails (roll 5 + 0 = 5 vs DC 15) -> spell canceled, slot refunded, turn marker cleared!
    let mut state = counterspell_state("2024", &["npc-counterer"], &[("npc-caster", "beta")]);
    let caster = state.find_index("NPC Caster").unwrap();
    let mut logs = Vec::new();
    engine::use_ability(
        &mut state,
        "NPC Caster",
        "blast-3",
        &cast_options("NPC Counterer", None, None, false),
        &mut ScriptedRng::new(&[5]),
        &mut logs,
    )
    .unwrap();
    assert!(
        logs.iter()
            .any(|l| l.contains("COUNTERSPELL SAVE: NPC Caster CON 5 + 0 = 5 vs DC 15 failure")),
        "{logs:?}"
    );
    assert!(
        logs.iter()
            .any(|l| l.contains("SLOT REFUNDED: spell-slot-3")),
        "{logs:?}"
    );
    assert_eq!(
        resource(&state, "NPC Caster", "spell-slot-3"),
        2,
        "2024 caster keeps slot"
    );
    assert_eq!(
        resource(&state, "NPC Counterer", "spell-slot-3"),
        1,
        "counterer spends slot"
    );
    assert!(
        !state.combatants[caster]
            .once_used
            .contains_key("spell_slot_turn"),
        "turn marker cleared (DEC-F)"
    );

    // S-7: 2024 caster CON save succeeds (roll 15 vs DC 15) -> spell resolves, no refund.
    let mut state = counterspell_state("2024", &["npc-counterer"], &[("npc-caster", "beta")]);
    let counterer = state.find_index("NPC Counterer").unwrap();
    let mut logs = Vec::new();
    engine::use_ability(
        &mut state,
        "NPC Caster",
        "blast-3",
        &cast_options("NPC Counterer", None, None, false),
        &mut ScriptedRng::new(&[15, 18, 3, 3, 3, 3, 3, 3]),
        &mut logs,
    )
    .unwrap();
    assert!(
        logs.iter()
            .any(|l| l.contains("COUNTERSPELL SAVE: NPC Caster CON 15 + 0 = 15 vs DC 15 success")),
        "{logs:?}"
    );
    assert!(
        logs.iter()
            .any(|l| l.contains("COUNTERSPELL FAILED: Blast 3 resolves")),
        "{logs:?}"
    );
    assert!(
        !logs.iter().any(|l| l.contains("SLOT REFUNDED")),
        "{logs:?}"
    );
    assert!(state.combatants[counterer].hp < 40);

    // S-8: 2024 ignores component-less spell.
    let mut state = counterspell_state("2024", &["npc-counterer"], &[("npc-caster", "beta")]);
    let mut logs = Vec::new();
    engine::use_ability(
        &mut state,
        "NPC Caster",
        "silent-bolt",
        &cast_options("NPC Counterer", None, None, false),
        &mut ScriptedRng::new(&[18, 3, 3, 3, 3]),
        &mut logs,
    )
    .unwrap();
    assert!(!logs.iter().any(|l| l.contains("COUNTERSPELL")), "{logs:?}");
    assert_eq!(
        resource(&state, "NPC Counterer", "spell-slot-3"),
        2,
        "no slot spent"
    );
}

#[test]
fn counterspell_refusals_and_ready_2024_refund() {
    // S-17: no reaction / out of range / no slot -> not triggered.
    let mut state = counterspell_state("2014", &["npc-counterer"], &[("npc-caster", "beta")]);
    let counterer = state.find_index("NPC Counterer").unwrap();
    state.combatants[counterer]
        .resources
        .get_mut("spell-slot-3")
        .unwrap()
        .current = 0;
    state.combatants[counterer]
        .resources
        .get_mut("spell-slot-4")
        .unwrap()
        .current = 0;
    let mut logs = Vec::new();
    engine::use_ability(
        &mut state,
        "NPC Caster",
        "blast-3",
        &cast_options("NPC Counterer", None, None, false),
        &mut ScriptedRng::new(&[18, 3, 3, 3, 3, 3, 3]),
        &mut logs,
    )
    .unwrap();
    assert!(
        !logs.iter().any(|l| l.contains("COUNTERSPELL")),
        "no >=3 slot: {logs:?}"
    );

    // S-15: Ready prepaid 2024 spell countered -> slot refunded (DEC-C = A).
    let mut state = counterspell_state("2024", &["npc-counterer"], &[("npc-caster", "beta")]);
    let options = ReadyOptions {
        trigger: ReadyTrigger::Manual,
        description: "blast when they move".to_string(),
        response: ReadyResponse::Ability {
            ability: "blast-3".to_string(),
            target: Some("NPC Counterer".to_string()),
        },
    };
    engine::ready(&mut state, "NPC Caster", &options, &mut Vec::new()).unwrap();
    assert_eq!(
        resource(&state, "NPC Caster", "spell-slot-3"),
        1,
        "prepaid at ready"
    );
    let mut logs = Vec::new();
    engine::trigger_ready(
        &mut state,
        "NPC Caster",
        None,
        &mut ScriptedRng::new(&[4]),
        &mut logs,
    )
    .unwrap();
    assert!(
        logs.iter()
            .any(|l| l.contains("COUNTERSPELL: NPC Counterer counters Blast 3")),
        "{logs:?}"
    );
    assert!(
        logs.iter()
            .any(|l| l.contains("SLOT REFUNDED: spell-slot-3")),
        "{logs:?}"
    );
    assert_eq!(
        resource(&state, "NPC Caster", "spell-slot-3"),
        2,
        "2024 ready countered refunds slot"
    );
}

#[test]
fn counterspell_content_check_rejects_all_invalid_configs() {
    // Verify the 7 content check rules from docs/SPELLCASTING.md §9.3.
    let cases: Vec<(&str, &str, Value)> = vec![
        (
            "outside_on_spell_cast",
            "2024",
            json!({
                "id": "bad-1", "name": "Bad 1", "activation": "reaction",
                "triggers": [{"on": "on_hit_taken", "reaction": true, "effects": [{"interrupt_spell": {"cancel": {"refund_slot": false}}}]}],
                "spell": {"level": 3, "school": "abjuration", "casting_time": {"amount": 1, "unit": "reaction"}, "components": {"somatic": true}}
            }),
        ),
        (
            "low_level",
            "2024",
            json!({
                "id": "bad-2", "name": "Bad 2", "activation": "reaction",
                "triggers": [{"on": "on_spell_cast", "reaction": true, "effects": [{"interrupt_spell": {"cancel": {"refund_slot": false}}}]}],
                "spell": {"level": 2, "school": "abjuration", "casting_time": {"amount": 1, "unit": "reaction"}, "components": {"somatic": true}}
            }),
        ),
        (
            "both_check_and_save",
            "2024",
            json!({
                "id": "bad-3", "name": "Bad 3", "activation": "reaction",
                "triggers": [{"on": "on_spell_cast", "reaction": true, "effects": [{"interrupt_spell": {
                    "check": {"ability": "spellcasting", "dc_base": 10},
                    "save": {"ability": "con", "dc": "{spell_dc}"},
                    "cancel": {"refund_slot": false}
                }}]}],
                "spell": {"level": 3, "school": "abjuration", "casting_time": {"amount": 1, "unit": "reaction"}, "components": {"somatic": true}}
            }),
        ),
        (
            "bad_check_ability",
            "2014",
            json!({
                "id": "bad-4", "name": "Bad 4", "activation": "reaction",
                "triggers": [{"on": "on_spell_cast", "reaction": true, "effects": [{"interrupt_spell": {
                    "check": {"ability": "luck", "plus_source_level": true},
                    "cancel": {"refund_slot": false}
                }}]}],
                "spell": {"level": 3, "school": "abjuration", "casting_time": {"amount": 1, "unit": "reaction"}, "components": {"somatic": true}}
            }),
        ),
        (
            "bad_save_dc",
            "2024",
            json!({
                "id": "bad-5", "name": "Bad 5", "activation": "reaction",
                "triggers": [{"on": "on_spell_cast", "reaction": true, "effects": [{"interrupt_spell": {
                    "save": {"ability": "con", "dc": "{unknown_var}"},
                    "cancel": {"refund_slot": false}
                }}]}],
                "spell": {"level": 3, "school": "abjuration", "casting_time": {"amount": 1, "unit": "reaction"}, "components": {"somatic": true}}
            }),
        ),
        (
            "half_refund",
            "2024",
            json!({
                "id": "bad-6", "name": "Bad 6", "activation": "reaction",
                "triggers": [{"on": "on_spell_cast", "reaction": true, "effects": [{"interrupt_spell": {
                    "cancel": {"refund_slot": true, "clear_turn_marker": false}
                }}]}],
                "spell": {"level": 3, "school": "abjuration", "casting_time": {"amount": 1, "unit": "reaction"}, "components": {"somatic": true}}
            }),
        ),
        (
            "component_pred_in_2014",
            "2014",
            json!({
                "id": "bad-7", "name": "Bad 7", "activation": "reaction",
                "triggers": [{"on": "on_spell_cast", "reaction": true, "when": {"source_has_any_component": true}, "effects": [{"interrupt_spell": {
                    "cancel": {"refund_slot": false}
                }}]}],
                "spell": {"level": 3, "school": "abjuration", "casting_time": {"amount": 1, "unit": "reaction"}, "components": {"somatic": true}}
            }),
        ),
    ];

    for (label, ruleset, ability_json) in cases {
        let mut reg = ContentRegistry {
            ruleset: ruleset.to_string(),
            ..ContentRegistry::default()
        };
        insert_ability(&mut reg, ability_json);
        let report = combat_sim::content::check(&reg);
        assert!(
            report.error_count() > 0,
            "case `{label}` must produce a content check error; got {:?}",
            report.issues
        );
    }
}

#[test]
fn batch1_two_edition_spell_settlement_differences() {
    fn real_caster_state(ruleset: &str, spell_id: &str, caster_level: u8) -> EncounterState {
        let manifest = if ruleset == "2014" {
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/rulesets/real-2014.yaml"
            )
        } else {
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/rulesets/real-2024.yaml"
            )
        };
        let mut reg = combat_sim::content::ContentSources {
            campaign: Some(manifest.into()),
            ..Default::default()
        }
        .load()
        .expect("load real ruleset");
        let scene: combat_sim::content::schema::Scene = from_value(json!({
            "id": "b1-arena",
            "name": "Batch 1 Arena",
            "zones": [
                {"id": "alpha", "name": "Alpha"},
            ]
        }));
        reg.scenes.insert(scene.id.clone(), scene, source());
        insert_creature(
            &mut reg,
            json!({
                "id": "b1-caster", "name": "Caster", "kind": "pc", "side": "party",
                "level": caster_level, "hp": 40, "ac": 14,
                "abilities": {"str": 10, "dex": 12, "con": 14, "int": 12, "wis": 16, "cha": 16},
                "spellcasting": {"ability": "wis", "attack": 5, "dc": 13},
                "resources": {
                    "spell-slot-1": {"max": 4, "recharge": "long"},
                    "spell-slot-2": {"max": 3, "recharge": "long"},
                    "spell-slot-3": {"max": 2, "recharge": "long"}
                },
                "actions": [{"ref": spell_id}]
            }),
        );
        insert_creature(
            &mut reg,
            json!({
                "id": "b1-ally", "name": "Ally", "kind": "pc", "side": "party",
                "hp": 40, "ac": 14,
                "abilities": {"str": 10, "dex": 12, "con": 14, "int": 10, "wis": 10, "cha": 10}
            }),
        );
        insert_creature(
            &mut reg,
            json!({
                "id": "b1-foe", "name": "Foe", "kind": "monster", "side": "enemy",
                "hp": 50, "ac": 12,
                "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
            }),
        );
        let enc: Encounter = from_value(json!({
            "id": "b1-fight",
            "name": "Batch 1 Fight",
            "scene": "b1-arena",
            "party_zone": "alpha",
            "members": [{"creature": "b1-foe", "zone": "alpha"}]
        }));
        reg.encounters.insert(enc.id.clone(), enc, source());

        let mut state = EncounterState::from_encounter(
            reg,
            &NewEncounter {
                encounter: "b1-fight".to_string(),
                party_zone: Some("alpha".to_string()),
                party: vec!["b1-caster".to_string(), "b1-ally".to_string()],
                adds: Vec::new(),
                in_lair: false,
            },
        )
        .expect("batch1 state");
        let ally = state.find_index("Ally").unwrap();
        state.combatants[ally].hp = 10;
        let overrides: Vec<(usize, i32)> = (0..state.combatants.len())
            .map(|i| (i, 20 - i as i32))
            .collect();
        engine::init(
            &mut state,
            &overrides,
            &mut ScriptedRng::new(&[]),
            &mut Vec::new(),
        )
        .unwrap();
        state
    }

    // Same real-rule caster on a legacy grid scene (no spatial overlay), so a
    // point-centred area can leave the caster outside its radius.
    fn real_caster_grid_state(ruleset: &str, spell_id: &str, caster_level: u8) -> EncounterState {
        let mut state = real_caster_state(ruleset, spell_id, caster_level);
        let scene: Scene = from_value(json!({
            "id": "b1-grid",
            "name": "Batch 1 Grid",
            "mode": "grid",
            "light": "bright",
            "grid": {"cell": 5, "legend": {".": {}}, "rows": ["........", "........", "........"]}
        }));
        state.scene = Some(std::sync::Arc::new(scene));
        let caster = state.find_index("Caster").unwrap();
        let ally = state.find_index("Ally").unwrap();
        let foe = state.find_index("Foe").unwrap();
        state.combatants[caster].set_cell(1, 1, "floor");
        state.combatants[ally].set_cell(1, 2, "floor");
        state.combatants[foe].set_cell(6, 1, "floor");
        state.rebuild_caches();
        state
    }

    // 1. Healing Word: 2014 heals 1d4+3 (roll 4 -> +7) vs 2024 heals 2d4+3 (rolls 4,4 -> +11).
    let mut s14 = real_caster_state("2014", "healing-word", 3);
    let ally14 = s14.find_index("Ally").unwrap();
    let mut logs = Vec::new();
    engine::use_ability(
        &mut s14,
        "Caster",
        "healing-word",
        &UseOptions {
            targets: vec!["Ally".to_string()],
            ..Default::default()
        },
        &mut ScriptedRng::new(&[4]),
        &mut logs,
    )
    .unwrap();
    assert_eq!(s14.combatants[ally14].hp, 17);

    let mut s24 = real_caster_state("2024", "healing-word", 3);
    let ally24 = s24.find_index("Ally").unwrap();
    let mut logs = Vec::new();
    engine::use_ability(
        &mut s24,
        "Caster",
        "healing-word",
        &UseOptions {
            targets: vec!["Ally".to_string()],
            ..Default::default()
        },
        &mut ScriptedRng::new(&[4, 4]),
        &mut logs,
    )
    .unwrap();
    assert_eq!(s24.combatants[ally24].hp, 21);

    // 2. Inflict Wounds: 2014 melee attack 3d10 vs 2024 CON save 2d10 half.
    let mut s14 = real_caster_state("2014", "inflict-wounds", 3);
    let foe14 = s14.find_index("Foe").unwrap();
    let mut logs = Vec::new();
    engine::use_ability(
        &mut s14,
        "Caster",
        "inflict-wounds",
        &UseOptions {
            targets: vec!["Foe".to_string()],
            ..Default::default()
        },
        &mut ScriptedRng::new(&[15, 5, 5, 5]), // hit 20 >= 12 AC, 3d10=15
        &mut logs,
    )
    .unwrap();
    assert_eq!(s14.combatants[foe14].hp, 35);

    let mut s24 = real_caster_state("2024", "inflict-wounds", 3);
    let foe24 = s24.find_index("Foe").unwrap();
    let mut logs = Vec::new();
    engine::use_ability(
        &mut s24,
        "Caster",
        "inflict-wounds",
        &UseOptions {
            targets: vec!["Foe".to_string()],
            ..Default::default()
        },
        &mut ScriptedRng::new(&[18, 6, 4]), // CON save 18 >= 13 PASS -> half of 10 = 5
        &mut logs,
    )
    .unwrap();
    assert_eq!(s24.combatants[foe24].hp, 45);

    // 3. Vicious Mockery: 2014 1d4 vs 2024 1d6 + applies vicious-mockery-dis.
    let mut s14 = real_caster_state("2014", "vicious-mockery", 1);
    let foe14 = s14.find_index("Foe").unwrap();
    let mut logs = Vec::new();
    engine::use_ability(
        &mut s14,
        "Caster",
        "vicious-mockery",
        &UseOptions {
            targets: vec!["Foe".to_string()],
            ..Default::default()
        },
        &mut ScriptedRng::new(&[5, 4]), // fail WIS save, 1d4=4
        &mut logs,
    )
    .unwrap();
    assert_eq!(s14.combatants[foe14].hp, 46);
    assert!(s14.combatants[foe14].has_condition(&s14.content, "vicious-mockery-dis"));

    let mut s24 = real_caster_state("2024", "vicious-mockery", 1);
    let foe24 = s24.find_index("Foe").unwrap();
    let mut logs = Vec::new();
    engine::use_ability(
        &mut s24,
        "Caster",
        "vicious-mockery",
        &UseOptions {
            targets: vec!["Foe".to_string()],
            ..Default::default()
        },
        &mut ScriptedRng::new(&[5, 6]), // fail WIS save, 1d6=6
        &mut logs,
    )
    .unwrap();
    assert_eq!(s24.combatants[foe24].hp, 44);
    assert!(s24.combatants[foe24].has_condition(&s24.content, "vicious-mockery-dis"));

    // 4. Shatter upcast at slot 3 -> 4d8 thunder. Shatter is a point-centred
    // area (SRD: "from a point of your choice within range"), so the foe is
    // the centre and the caster is outside its 10-ft radius.
    let mut s24 = real_caster_grid_state("2024", "shatter", 5);
    let caster24 = s24.find_index("Caster").unwrap();
    let foe24 = s24.find_index("Foe").unwrap();
    assert_eq!(s24.combatants[caster24].hp, 40);
    assert_eq!(s24.combatants[foe24].hp, 50);
    let mut logs = Vec::new();
    engine::use_ability(
        &mut s24,
        "Caster",
        "shatter",
        &UseOptions {
            slot_level: Some(3),
            targets: vec!["Foe".to_string()],
            ..Default::default()
        },
        &mut ScriptedRng::new(&[4, 4, 4, 4, 4]), // CON save fails, 4d8=16
        &mut logs,
    )
    .unwrap();
    assert_eq!(s24.combatants[caster24].hp, 40, "{logs:?}");
    assert_eq!(s24.combatants[foe24].hp, 34, "{logs:?}");
    assert!(logs.iter().any(|l| l.contains("4d8")), "{logs:?}");
    assert_eq!(
        s24.combatants[caster24].resources["spell-slot-3"].current,
        1
    );

    // 5. Hold Person: applies paralyzed + starts concentration.
    let mut s14 = real_caster_state("2014", "hold-person", 3);
    let foe14 = s14.find_index("Foe").unwrap();
    let caster14 = s14.find_index("Caster").unwrap();
    let mut logs = Vec::new();
    engine::use_ability(
        &mut s14,
        "Caster",
        "hold-person",
        &UseOptions {
            targets: vec!["Foe".to_string()],
            ..Default::default()
        },
        &mut ScriptedRng::new(&[5]), // fail WIS save
        &mut logs,
    )
    .unwrap();
    assert!(s14.combatants[foe14].has_condition(&s14.content, "paralyzed"));
    assert!(s14.combatants[caster14].has_condition(&s14.content, "concentrating"));
}
