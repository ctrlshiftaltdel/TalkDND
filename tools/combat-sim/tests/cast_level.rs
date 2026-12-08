//! B1-1: additive `cast_level` recording.
//!
//! Synthetic content only. These tests pin the storage contract from
//! `docs/SPELLCASTING.md` §10.2: the effective slot level of the cast that
//! created a condition (or began concentration) is stored on the condition and
//! on `ConcentrationState`, and legacy states without the field load as
//! `None` and round-trip byte-identically.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::content::schema::{Ability, ConditionDef, Creature, Encounter, Rules, Scene};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::DiceRng;
use combat_sim::engine;
use combat_sim::long_cast::{
    CastProgress, CastRecipe, CastStatus, EncounterCast, EncounterCasting,
};
use combat_sim::state::{AddSpec, EncounterState, NewEncounter, ReadyResponse, ReadyTrigger};
use serde_json::{json, Value};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn source() -> ContentSource {
    ContentSource::new("synthetic-cast-level", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic cast-level content should deserialize")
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

fn insert_condition(registry: &mut ContentRegistry, value: Value) {
    let condition: ConditionDef = from_value(value);
    let id = condition.id.clone();
    registry.conditions.insert(id, condition, source());
}

fn probe_abilities() -> Vec<Value> {
    vec![
        // Base probe: concentration spell, no upcast table, condition only.
        json!({
            "id": "focus-probe", "name": "Focus Probe", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "concentration": true,
            "target": {"type": "creature", "side": "enemy", "count": 1},
            "effects": [{"apply_condition": {"condition": "probe-cond"}}],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true}
            }
        }),
        // Upcast probe: concentration spell with a main attack die so the
        // upcast table has something to replace.
        json!({
            "id": "upcast-probe", "name": "Upcast Probe", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "concentration": true,
            "range": 60,
            "target": {"type": "creature", "side": "enemy", "count": 1},
            "effects": [
                {"attack": {"to_hit": 5, "kind": "ranged", "damage": [{"dice": "1d6", "type": "force"}]}},
                {"apply_condition": {"condition": "probe-cond"}}
            ],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true},
                "upcast": {"text": "higher", "dice_by_level": {"2": "2d6", "3": "3d6"}}
            }
        }),
        // Refresh probe: same non-concentration spell cast twice, so the
        // condition is replaced in place instead of being torn down with
        // concentration.
        json!({
            "id": "refresh-probe", "name": "Refresh Probe", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "range": 60,
            "target": {"type": "creature", "side": "enemy", "count": 1},
            "effects": [
                {"attack": {"to_hit": 5, "kind": "ranged", "damage": [{"dice": "1d6", "type": "force"}]}},
                {"apply_condition": {"condition": "probe-cond"}}
            ],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true},
                "upcast": {"text": "higher", "dice_by_level": {"2": "2d6", "3": "3d6"}}
            }
        }),
        // Cantrip: level 0, no slot, no cast_level.
        json!({
            "id": "mote-probe", "name": "Mote Probe", "tags": ["spell", "cantrip"],
            "activation": "action",
            "target": {"type": "creature", "side": "enemy", "count": 1},
            "effects": [{"apply_condition": {"condition": "probe-cond"}}],
            "spell": {
                "level": 0,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true}
            }
        }),
        // Non-spell ability with no slot.
        json!({
            "id": "plain-probe", "name": "Plain Probe",
            "activation": "action",
            "target": {"type": "creature", "side": "enemy", "count": 1},
            "effects": [{"apply_condition": {"condition": "probe-cond"}}]
        }),
        // Negative case: a zero slot level is not a real ring and stays None.
        json!({
            "id": "zero-probe", "name": "Zero Probe",
            "activation": "action",
            "slot_level": 0,
            "target": {"type": "creature", "side": "enemy", "count": 1},
            "effects": [{"apply_condition": {"condition": "probe-cond"}}]
        }),
        // Long casting probe: the recipe derives its slot level from the
        // spell-slot-2 cost resource (2), which differs from ability.slot_level
        // (1), exactly like a pact-slot override.
        json!({
            "id": "slow-probe", "name": "Slow Probe", "tags": ["spell"],
            "activation": "action",
            "cost": {"resource": "spell-slot-2", "amount": 1},
            "slot_level": 1,
            "concentration": true,
            "target": {"type": "self"},
            "effects": [{"apply_condition": {"condition": "probe-cond", "to": "self"}}],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "minute"},
                "components": {"verbal": true}
            }
        }),
    ]
}

fn probe_creatures() -> Vec<Value> {
    vec![
        json!({
            "id": "prober-x", "name": "Prober X", "kind": "pc", "side": "party",
            "level": 5,
            "ac": 12, "hp": 30, "speed": {"walk": 30}, "init_bonus": 5, "prof": 2,
            "abilities": {"str": 8, "dex": 12, "con": 14, "int": 16, "wis": 10, "cha": 10},
            "resources": {
                "spell-slot-1": {"max": 4, "recharge": "long"},
                "spell-slot-2": {"max": 3, "recharge": "long"},
                "spell-slot-3": {"max": 2, "recharge": "long"}
            },
            "actions": [
                {"ref": "focus-probe"}, {"ref": "upcast-probe"},
                {"ref": "refresh-probe"}, {"ref": "mote-probe"},
                {"ref": "plain-probe"}, {"ref": "zero-probe"},
                {"ref": "slow-probe"}
            ]
        }),
        json!({
            "id": "brute-y", "name": "Brute Y", "kind": "monster", "side": "enemy",
            "ac": 10, "hp": 100, "speed": {"walk": 30}, "init_bonus": 0, "prof": 2,
            "abilities": {"str": 16, "dex": 10, "con": 14, "int": 8, "wis": 10, "cha": 8}
        }),
    ]
}

fn registry() -> ContentRegistry {
    let mut registry = ContentRegistry {
        ruleset: "2024".to_string(),
        rules: Rules {
            concentration_condition: Some("probe-focus".to_string()),
            ..Rules::default()
        },
        ..ContentRegistry::default()
    };
    let scene: Scene = from_value(json!({
        "id": "probe-arena",
        "name": "Probe Arena",
        "mode": "zones",
        "zones": [{"id": "alpha"}, {"id": "beta"}],
        "edges": [{"a": "alpha", "b": "beta", "distance": 10}]
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());
    insert_condition(&mut registry, json!({"id": "probe-focus"}));
    insert_condition(&mut registry, json!({"id": "probe-cond"}));
    for ability in probe_abilities() {
        insert_ability(&mut registry, ability);
    }
    for creature in probe_creatures() {
        insert_creature(&mut registry, creature);
    }
    let encounter: Encounter = from_value(json!({
        "id": "probe-fight",
        "name": "Probe Fight",
        "scene": "probe-arena",
        "party_zone": "alpha",
        "members": [{"creature": "brute-y", "zone": "beta"}]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    registry
}

fn encounter_state(party: &[&str]) -> EncounterState {
    let options = NewEncounter {
        encounter: "probe-fight".to_string(),
        party: party.iter().map(|name| name.to_string()).collect(),
        party_zone: None,
        adds: Vec::<AddSpec>::new(),
        in_lair: false,
    };
    EncounterState::from_encounter(registry(), &options)
        .expect("probe fixture encounter should build")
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

fn condition_cast_level(state: &EncounterState, who: &str, condition: &str) -> Option<u32> {
    state.combatants[index(state, who)]
        .conditions
        .iter()
        .find(|active| active.condition == condition)
        .unwrap_or_else(|| panic!("{who} has no {condition} condition"))
        .cast_level
}

fn concentration_cast_level(state: &EncounterState, who: &str) -> Option<u32> {
    state
        .concentration
        .get(who)
        .unwrap_or_else(|| panic!("{who} is not concentrating"))
        .cast_level
}

fn cast(
    state: &mut EncounterState,
    who: &str,
    ability: &str,
    target: &str,
    slot: Option<i32>,
    rng: &mut dyn DiceRng,
) {
    let options = engine::UseOptions {
        targets: vec![target.to_string()],
        slot_level: slot,
        ..engine::UseOptions::default()
    };
    engine::use_ability(
        state,
        who,
        ability,
        &options,
        rng,
        &mut Vec::<String>::new(),
    )
    .expect("cast should succeed");
}

#[test]
fn base_cast_records_the_ability_slot_level_everywhere() {
    let mut state = encounter_state(&["prober-x"]);
    cast(
        &mut state,
        "Prober X",
        "focus-probe",
        "Brute Y",
        None,
        &mut ScriptedRng::new(&[]),
    );
    assert_eq!(
        condition_cast_level(&state, "Brute Y", "probe-cond"),
        Some(1)
    );
    assert_eq!(concentration_cast_level(&state, "Prober X"), Some(1));
    assert_eq!(
        condition_cast_level(&state, "Prober X", "probe-focus"),
        Some(1),
        "the concentration condition carries the same level"
    );
}

#[test]
fn slot_upcast_records_the_requested_ring_and_concentration() {
    let mut state = encounter_state(&["prober-x"]);
    cast(
        &mut state,
        "Prober X",
        "upcast-probe",
        "Brute Y",
        Some(2),
        &mut ScriptedRng::new(&[15, 3, 4]),
    );
    assert_eq!(
        condition_cast_level(&state, "Brute Y", "probe-cond"),
        Some(2)
    );
    assert_eq!(concentration_cast_level(&state, "Prober X"), Some(2));
    assert_eq!(
        condition_cast_level(&state, "Prober X", "probe-focus"),
        Some(2)
    );
}

#[test]
fn refreshing_the_same_condition_updates_cast_level() {
    let mut state = encounter_state(&["prober-x"]);
    cast(
        &mut state,
        "Prober X",
        "refresh-probe",
        "Brute Y",
        Some(2),
        &mut ScriptedRng::new(&[15, 3, 4]),
    );
    assert_eq!(
        condition_cast_level(&state, "Brute Y", "probe-cond"),
        Some(2)
    );
    // A later turn: the action is available again.
    let caster = index(&state, "Prober X");
    state.combatants[caster].action_used = false;
    cast(
        &mut state,
        "Prober X",
        "refresh-probe",
        "Brute Y",
        Some(3),
        &mut ScriptedRng::new(&[15, 3, 4, 5]),
    );
    assert_eq!(
        condition_cast_level(&state, "Brute Y", "probe-cond"),
        Some(3),
        "the refresh keeps the latest cast's ring"
    );
}

#[test]
fn ready_prepay_and_trigger_record_the_prepaid_ring() {
    let mut state = encounter_state(&["prober-x"]);
    let options = engine::ReadyOptions {
        trigger: ReadyTrigger::Manual,
        description: "release the probe".to_string(),
        response: ReadyResponse::Ability {
            ability: "focus-probe".to_string(),
            target: Some("Brute Y".to_string()),
        },
    };
    engine::ready(&mut state, "Prober X", &options, &mut Vec::<String>::new())
        .expect("ready should succeed");
    assert_eq!(
        concentration_cast_level(&state, "Prober X"),
        Some(1),
        "the prepaid concentration records the slot at Ready setup"
    );
    engine::trigger_ready(
        &mut state,
        "Prober X",
        Some("Brute Y"),
        &mut ScriptedRng::new(&[]),
        &mut Vec::<String>::new(),
    )
    .expect("trigger should succeed");
    assert_eq!(
        condition_cast_level(&state, "Brute Y", "probe-cond"),
        Some(1)
    );
    assert_eq!(concentration_cast_level(&state, "Prober X"), Some(1));
}

#[test]
fn long_cast_completion_records_the_recipe_slot_level() {
    let mut state = encounter_state(&["prober-x"]);
    let caster = index(&state, "Prober X");
    let brute = index(&state, "Brute Y");
    state.initiative = vec![caster, brute];
    state.turn = 0;
    state.round = 1;
    let ability = state.combatants[caster]
        .find_owned_ability(&state.content, "slow-probe")
        .expect("slow probe is owned")
        .ability;
    let recipe =
        CastRecipe::from_ability("prober-x", &state.content.ruleset, &ability, None).unwrap();
    assert_eq!(
        recipe.slot_level,
        Some(2),
        "the recipe takes the slot from the cost resource, not ability.slot_level"
    );
    let required = recipe.required_seconds;
    let casting = EncounterCasting {
        handoff_id: "probe-handoff".to_string(),
        start_round: 1,
        casts: BTreeMap::from([(
            "probe-cast".to_string(),
            EncounterCast {
                progress: CastProgress {
                    recipe,
                    elapsed_seconds: required,
                    status: CastStatus::Casting,
                },
                last_action_round: None,
            },
        )]),
    };
    engine::attach_long_casts(&mut state, casting, &mut Vec::<String>::new())
        .expect("attach should succeed");
    assert_eq!(concentration_cast_level(&state, "Prober X"), Some(2));
    engine::finish_long_cast(&mut state, "probe-cast", true, &mut Vec::<String>::new())
        .expect("finish should succeed");
    assert_eq!(
        concentration_cast_level(&state, "Prober X"),
        Some(2),
        "completion uses CastRecipe.slot_level"
    );
    assert_eq!(
        condition_cast_level(&state, "Prober X", "probe-focus"),
        Some(2)
    );
}

#[test]
fn cantrip_and_non_spell_abilities_leave_cast_level_none() {
    // Cantrip: spell level 0, no slot.
    let mut state = encounter_state(&["prober-x"]);
    cast(
        &mut state,
        "Prober X",
        "mote-probe",
        "Brute Y",
        None,
        &mut ScriptedRng::new(&[]),
    );
    assert_eq!(condition_cast_level(&state, "Brute Y", "probe-cond"), None);

    // Non-spell ability without a slot.
    let mut state = encounter_state(&["prober-x"]);
    cast(
        &mut state,
        "Prober X",
        "plain-probe",
        "Brute Y",
        None,
        &mut ScriptedRng::new(&[]),
    );
    assert_eq!(condition_cast_level(&state, "Brute Y", "probe-cond"), None);

    // Negative: slot_level 0 is not a positive ring.
    let mut state = encounter_state(&["prober-x"]);
    cast(
        &mut state,
        "Prober X",
        "zero-probe",
        "Brute Y",
        None,
        &mut ScriptedRng::new(&[]),
    );
    assert_eq!(condition_cast_level(&state, "Brute Y", "probe-cond"), None);

    let value = serde_json::to_value(&state).expect("serialize state");
    let brute = value["combatants"]
        .as_array()
        .expect("combatants array")
        .iter()
        .find(|combatant| combatant["name"] == "Brute Y")
        .expect("Brute Y in state");
    let condition = brute["conditions"]
        .as_array()
        .expect("conditions array")
        .iter()
        .find(|condition| condition["condition"] == "probe-cond")
        .expect("probe condition in state");
    assert!(
        condition.get("cast_level").is_none(),
        "None must not serialize the additive key: {condition}"
    );
}

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "combat-sim-cast-level-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_json(path: &Path, text: &str) {
    fs::write(path, text).expect("write state file");
}

#[test]
fn legacy_state_without_cast_level_loads_as_none_and_saves_byte_identically() {
    let dir = TmpDir::new("legacy");
    let mut state = encounter_state(&["prober-x"]);
    cast(
        &mut state,
        "Prober X",
        "focus-probe",
        "Brute Y",
        None,
        &mut ScriptedRng::new(&[]),
    );
    assert_eq!(concentration_cast_level(&state, "Prober X"), Some(1));

    // Simulate the pre-B1-1 bytes: same state with the additive field absent.
    let mut legacy = state.clone();
    for combatant in &mut legacy.combatants {
        for condition in &mut combatant.conditions {
            condition.cast_level = None;
        }
    }
    for focus in legacy.concentration.values_mut() {
        focus.cast_level = None;
    }
    let legacy_text = serde_json::to_string_pretty(&legacy).unwrap();
    assert!(
        !legacy_text.contains("cast_level"),
        "the legacy fixture must not contain the additive key"
    );

    let old_path = dir.path("old.state.json");
    write_json(&old_path, &legacy_text);
    let loaded = EncounterState::load(&old_path).expect("legacy state loads");
    assert_eq!(condition_cast_level(&loaded, "Brute Y", "probe-cond"), None);
    assert_eq!(concentration_cast_level(&loaded, "Prober X"), None);

    let saved_path = dir.path("saved.state.json");
    loaded.save(&saved_path).expect("legacy state saves");
    assert_eq!(
        fs::read(&old_path).unwrap(),
        fs::read(&saved_path).unwrap(),
        "a state without cast_level must save byte-identically"
    );
}

#[test]
fn state_with_cast_level_round_trips() {
    let dir = TmpDir::new("round-trip");
    let mut state = encounter_state(&["prober-x"]);
    cast(
        &mut state,
        "Prober X",
        "focus-probe",
        "Brute Y",
        None,
        &mut ScriptedRng::new(&[]),
    );
    let text = serde_json::to_string_pretty(&state).unwrap();
    assert!(text.contains("cast_level"), "Some must serialize the key");

    let path = dir.path("some.state.json");
    write_json(&path, &text);
    let loaded = EncounterState::load(&path).expect("state with cast_level loads");
    assert_eq!(
        condition_cast_level(&loaded, "Brute Y", "probe-cond"),
        Some(1)
    );
    assert_eq!(concentration_cast_level(&loaded, "Prober X"), Some(1));

    let saved_path = dir.path("resaved.state.json");
    loaded.save(&saved_path).expect("state saves");
    assert_eq!(fs::read(&path).unwrap(), fs::read(&saved_path).unwrap());
}
