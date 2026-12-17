//! B1-2: `Effect::DispelMagic` grouping, checks and stable log lines.
//!
//! Synthetic content only. Every scenario drives the one ability executor
//! through `engine::use_ability` and pins the contract from
//! `docs/SPELLCASTING.md` §10: grouping by `(source, created_by, level)`, the
//! automatic ceiling, the ability check above it, and the frozen log lines.

use std::collections::VecDeque;

use combat_sim::content::schema::{Ability, ConditionDef, Creature, Encounter, Rules, Scene};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::{seeded_rng, DiceRng};
use combat_sim::engine::{self, ReadyOptions, UseOptions};
use combat_sim::state::{
    ActiveCondition, AddSpec, ConcentrationState, EncounterState, NewEncounter, ReadyResponse,
    ReadyTrigger,
};
use serde_json::{json, Value};

fn source() -> ContentSource {
    ContentSource::new("synthetic-dispel-magic", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic dispel content should deserialize")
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

fn insert_condition(registry: &mut ContentRegistry, id: &str) {
    let condition: ConditionDef = from_value(json!({ "id": id }));
    registry
        .conditions
        .insert(condition.id.clone(), condition, source());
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

// ---------------------------------------------------------------------------
// Synthetic content
// ---------------------------------------------------------------------------

fn spell_block(level: u8) -> Value {
    json!({
        "level": level,
        "school": "abjuration",
        "casting_time": {"amount": 1, "unit": "action"},
        "components": {"verbal": true}
    })
}

/// One `dispel_magic` ability at a fixed slot level.
fn dispel_ability(
    id: &str,
    name: &str,
    slot: u8,
    check_ability: &str,
    dc_base: i32,
    auto_max: u8,
    scale: bool,
) -> Value {
    json!({
        "id": id,
        "name": name,
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": format!("spell-slot-{slot}"), "amount": 1},
        "slot_level": slot,
        "target": {"type": "creature"},
        "effects": [{"dispel_magic": {
            "auto_max_level": auto_max,
            "scale_with_slot": scale,
            "check": {
                "ability": check_ability,
                "dc_base": dc_base,
                "plus_spell_level": true
            }
        }}],
        "spell": spell_block(slot)
    })
}

/// A spell that only exists so seeded conditions resolve to a `spell` ability.
fn bind_ability(id: &str, name: &str, level: u8, conditions: &[&str]) -> Value {
    let effects: Vec<Value> = conditions
        .iter()
        .map(|condition| json!({"apply_condition": {"condition": condition}}))
        .collect();
    let mut value = json!({
        "id": id,
        "name": name,
        "tags": ["spell"],
        "activation": "action",
        "target": {"type": "creature"},
        "effects": effects,
        "spell": spell_block(level)
    });
    if level > 0 {
        value["cost"] = json!({"resource": format!("spell-slot-{level}"), "amount": 1});
        value["slot_level"] = json!(level);
    }
    value
}

fn abilities() -> Vec<Value> {
    vec![
        // 3rd-level dispel: DC 10 + target spell level; ceiling 3.
        dispel_ability("disp-base", "Unweave", 3, "spellcasting", 10, 3, true),
        {
            let mut v = dispel_ability(
                "disp-upcast",
                "Dispel Upcast",
                3,
                "spellcasting",
                10,
                3,
                true,
            );
            v["spell"]["upcast"] = json!({"text": "Scales auto ceiling.", "dice_unchanged": true});
            v
        },
        // 5th-level dispel whose ceiling scales with the slot used.
        dispel_ability("disp-high", "Unweave High", 5, "spellcasting", 10, 3, true),
        // 5th-level dispel with a fixed ceiling (no slot scaling).
        dispel_ability(
            "disp-fixed",
            "Unweave Fixed",
            5,
            "spellcasting",
            10,
            3,
            false,
        ),
        // STR-based checks for the natural 1 / natural 20 cases.
        dispel_ability("disp-force", "Unweave Force", 3, "str", 5, 3, true),
        dispel_ability("disp-weak", "Unweave Weak", 3, "str", 14, 3, true),
        // Spells whose conditions are seeded directly.
        bind_ability("bind-mark", "Bind Mark", 2, &["mark"]),
        bind_ability("bind-shackle", "Bind Shackle", 3, &["shackle"]),
        bind_ability("bind-seal", "Bind Seal", 5, &["seal"]),
        bind_ability("twin-brand", "Twin Brand", 3, &["brand-one", "brand-two"]),
        bind_ability("aura-field", "Aura Field", 3, &["aura-touched"]),
        bind_ability("ward-field", "Ward Field", 3, &["ward-touched"]),
        bind_ability("curse-hex", "Curse Hex", 3, &["hex"]),
        bind_ability("mote-spark", "Mote Spark", 0, &["mote"]),
        json!({
            "id": "counterspell",
            "name": "Counter Spell",
            "tags": ["spell"],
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
                "components": {"verbal": false, "somatic": true}
            }
        }),
    ]
}

fn creatures() -> Vec<Value> {
    vec![
        json!({
            "id": "adept", "name": "Adept", "kind": "pc", "side": "party",
            "level": 9,
            "ac": 12, "hp": 40, "speed": {"walk": 30}, "init_bonus": 4, "prof": 4,
            "abilities": {"str": 8, "dex": 12, "con": 12, "int": 16, "wis": 10, "cha": 10},
            "spellcasting": {"ability": "int", "dc": 15, "attack": 7},
            "resources": {
                "spell-slot-2": {"max": 1, "recharge": "long"},
                "spell-slot-3": {"max": 3, "recharge": "long"},
                "spell-slot-4": {"max": 1, "recharge": "long"},
                "spell-slot-5": {"max": 2, "recharge": "long"},
                "spell-slot-9": {"max": 1, "recharge": "long"}
            },
            "actions": [
                {"ref": "disp-base"}, {"ref": "disp-upcast"}, {"ref": "disp-high"},
                {"ref": "disp-fixed"}
            ]
        }),
        json!({
            "id": "ally", "name": "Ally", "kind": "pc", "side": "party",
            "ac": 12, "hp": 30, "speed": {"walk": 30}
        }),
        json!({
            "id": "third", "name": "Third", "kind": "pc", "side": "party",
            "ac": 12, "hp": 30, "speed": {"walk": 30}
        }),
        json!({
            "id": "unsparked", "name": "Unsparked", "kind": "pc", "side": "party",
            "ac": 12, "hp": 30, "speed": {"walk": 30},
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10},
            "resources": {"spell-slot-3": {"max": 2, "recharge": "long"}},
            "actions": [{"ref": "disp-base"}]
        }),
        json!({
            "id": "strong-adept", "name": "Strong Adept", "kind": "pc", "side": "party",
            "ac": 12, "hp": 30, "speed": {"walk": 30},
            "abilities": {"str": 28, "dex": 10, "con": 12, "int": 10, "wis": 10, "cha": 10},
            "resources": {"spell-slot-3": {"max": 2, "recharge": "long"}},
            "actions": [{"ref": "disp-force"}]
        }),
        json!({
            "id": "weak-adept", "name": "Weak Adept", "kind": "pc", "side": "party",
            "ac": 12, "hp": 30, "speed": {"walk": 30},
            "abilities": {"str": 6, "dex": 10, "con": 12, "int": 10, "wis": 10, "cha": 10},
            "resources": {"spell-slot-3": {"max": 2, "recharge": "long"}},
            "actions": [{"ref": "disp-weak"}]
        }),
        json!({
            "id": "target", "name": "Target", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 60, "speed": {"walk": 30}
        }),
        json!({
            "id": "far-binder", "name": "Far Binder", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 40, "speed": {"walk": 30},
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 16, "wis": 10, "cha": 10},
            "spellcasting": {"ability": "int", "dc": 15, "attack": 7}
        }),
        json!({
            "id": "counterer", "name": "Counterer", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 40, "speed": {"walk": 30},
            "abilities": {"str": 10, "dex": 12, "con": 12, "int": 16, "wis": 10, "cha": 10},
            "spellcasting": {"ability": "int", "dc": 15, "attack": 7},
            "resources": {"spell-slot-3": {"max": 2, "recharge": "long"}},
            "actions": [{"ref": "counterspell"}]
        }),
    ]
}

fn registry(ruleset: &str, concentration_condition: Option<&str>) -> ContentRegistry {
    let mut registry = ContentRegistry {
        ruleset: ruleset.to_string(),
        rules: Rules {
            concentration_condition: concentration_condition.map(str::to_string),
            ..Rules::default()
        },
        ..ContentRegistry::default()
    };
    let scene: Scene = from_value(json!({
        "id": "dispel-arena",
        "name": "Dispel Arena",
        "mode": "zones",
        "zones": [{"id": "alpha"}, {"id": "beta"}],
        "edges": [{"a": "alpha", "b": "beta", "distance": 10}]
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());
    for condition in [
        "focus",
        "mark",
        "shackle",
        "seal",
        "brand-one",
        "brand-two",
        "aura-touched",
        "ward-touched",
        "hex",
        "mote",
        "plain",
    ] {
        insert_condition(&mut registry, condition);
    }
    for ability in abilities() {
        insert_ability(&mut registry, ability);
    }
    for creature in creatures() {
        insert_creature(&mut registry, creature);
    }
    let encounter: Encounter = from_value(json!({
        "id": "dispel-fight",
        "name": "Dispel Fight",
        "scene": "dispel-arena",
        "party_zone": "alpha",
        "members": [
            {"creature": "target", "zone": "beta"},
            {"creature": "far-binder", "zone": "beta"},
            {"creature": "counterer", "zone": "beta"}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    registry
}

fn state(ruleset: &str, concentration_condition: Option<&str>) -> EncounterState {
    let options = NewEncounter {
        encounter: "dispel-fight".to_string(),
        party: [
            "adept",
            "ally",
            "third",
            "unsparked",
            "strong-adept",
            "weak-adept",
        ]
        .iter()
        .map(|name| name.to_string())
        .collect(),
        party_zone: None,
        adds: Vec::<AddSpec>::new(),
        in_lair: false,
    };
    EncounterState::from_encounter(registry(ruleset, concentration_condition), &options)
        .expect("dispel fixture encounter should build")
}

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn add_condition(
    state: &mut EncounterState,
    who: &str,
    condition: &str,
    source_name: Option<&str>,
    created_by: Option<&str>,
    cast_level: Option<u32>,
    concentration: bool,
) {
    let index = index(state, who);
    state.combatants[index].conditions.push(ActiveCondition {
        condition: condition.to_string(),
        source: source_name.map(str::to_string),
        linked: None,
        duration: None,
        save_ends: None,
        ends_on: Vec::new(),
        created_by: created_by.map(str::to_string),
        cast_level,
        concentration,
        applied_round: 0,
        charges: None,
        notes: None,
    });
}

fn has_condition(state: &EncounterState, who: &str, condition: &str) -> bool {
    state.combatants[index(state, who)]
        .conditions
        .iter()
        .any(|active| active.condition == condition)
}

fn resource(state: &EncounterState, who: &str, id: &str) -> i32 {
    state.combatants[index(state, who)]
        .resources
        .get(id)
        .map(|resource| resource.current)
        .unwrap_or(-1)
}

fn cast(
    state: &mut EncounterState,
    who: &str,
    ability: &str,
    target: &str,
    rng: &mut dyn DiceRng,
    no_reactions: bool,
) -> Vec<String> {
    let mut logs = Vec::new();
    engine::use_ability(
        state,
        who,
        ability,
        &UseOptions {
            targets: vec![target.to_string()],
            no_reactions,
            ..UseOptions::default()
        },
        rng,
        &mut logs,
    )
    .expect("dispel cast should succeed");
    logs
}

fn assert_line(logs: &[String], expected: &str) {
    assert!(
        logs.iter().any(|line| line == expected),
        "missing log line `{expected}` in {logs:#?}"
    );
}

fn count_lines(logs: &[String], prefix: &str) -> usize {
    logs.iter().filter(|line| line.starts_with(prefix)).count()
}

/// The dispel still spends the caster's action and one slot.
fn assert_dispel_spent(state: &EncounterState, caster: &str, slot: &str, remaining: i32) {
    assert!(
        state.combatants[index(state, caster)].action_used,
        "{caster} should have spent the action"
    );
    assert_eq!(resource(state, caster, slot), remaining, "{caster} {slot}");
}

// ---------------------------------------------------------------------------
// Settlement
// ---------------------------------------------------------------------------

#[test]
fn d1_three_ring_spell_ends_automatically() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "shackle",
            Some("Far Binder"),
            Some("bind-shackle"),
            Some(3),
            false,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_line(&logs, "DISPEL: Adept ends Bind Shackle (level 3) on Target");
        assert!(!has_condition(&state, "Target", "shackle"), "{ruleset}");
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
        assert!(state.concentration.is_empty(), "{ruleset}");
        assert_eq!(count_lines(&logs, "DISPEL CHECK"), 0);
    }
}

#[test]
fn d2_high_ring_spell_check_succeeds() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "seal",
            Some("Far Binder"),
            Some("bind-seal"),
            Some(5),
            false,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[12]),
            true,
        );
        // INT 16 => +3; 12 + 3 = 15 vs DC 10 + 5.
        assert_line(
            &logs,
            "DISPEL CHECK: Adept d20 12 + 3 = 15 vs DC 15 success",
        );
        assert_line(&logs, "DISPEL: Adept ends Bind Seal (level 5) on Target");
        assert!(!has_condition(&state, "Target", "seal"), "{ruleset}");
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn d3_check_failure_keeps_spell_but_still_spends() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "seal",
            Some("Far Binder"),
            Some("bind-seal"),
            Some(5),
            false,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[10]),
            true,
        );
        assert_line(
            &logs,
            "DISPEL CHECK: Adept d20 10 + 3 = 13 vs DC 15 failure",
        );
        assert_line(
            &logs,
            "DISPEL FAILED: Bind Seal (level 5) remains on Target",
        );
        assert!(has_condition(&state, "Target", "seal"), "{ruleset}");
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn d5_two_ring_levels_end_in_stable_order_with_one_roll() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "mark",
            Some("Far Binder"),
            Some("bind-mark"),
            Some(2),
            false,
        );
        add_condition(
            &mut state,
            "Target",
            "seal",
            Some("Far Binder"),
            Some("bind-seal"),
            Some(5),
            false,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[12]),
            true,
        );
        assert_eq!(count_lines(&logs, "DISPEL CHECK"), 1, "{logs:#?}");
        let mark = logs
            .iter()
            .position(|line| line == "DISPEL: Adept ends Bind Mark (level 2) on Target")
            .expect("level 2 ends first");
        let check = logs
            .iter()
            .position(|line| line.starts_with("DISPEL CHECK:"))
            .expect("one check");
        let seal = logs
            .iter()
            .position(|line| line == "DISPEL: Adept ends Bind Seal (level 5) on Target")
            .expect("level 5 ends second");
        assert!(mark < check && check < seal, "{logs:#?}");
        assert!(!has_condition(&state, "Target", "mark"));
        assert!(!has_condition(&state, "Target", "seal"));
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn d6_targets_own_concentration_ends_for_every_beneficiary() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, Some("focus"));
        state.concentration.insert(
            "Target".to_string(),
            ConcentrationState {
                ability: Some("aura-field".to_string()),
                round: 1,
                cast_level: Some(3),
                immune_targets: Vec::new(),
            },
        );
        add_condition(
            &mut state,
            "Target",
            "focus",
            Some("Target"),
            Some("aura-field"),
            Some(3),
            true,
        );
        add_condition(
            &mut state,
            "Third",
            "aura-touched",
            Some("Target"),
            Some("aura-field"),
            Some(3),
            true,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_line(&logs, "DISPEL: Adept ends Aura Field (level 3) on Target");
        assert_line(
            &logs,
            "DISPEL CONCENTRATION: Target's concentration on Aura Field ends",
        );
        assert!(!state.concentration.contains_key("Target"), "{ruleset}");
        assert!(!has_condition(&state, "Target", "focus"));
        assert!(!has_condition(&state, "Third", "aura-touched"));
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
    }
}

#[test]
fn d7_beneficiary_keeps_other_casters_concentration() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        state.concentration.insert(
            "Far Binder".to_string(),
            ConcentrationState {
                ability: Some("ward-field".to_string()),
                round: 1,
                cast_level: Some(3),
                immune_targets: Vec::new(),
            },
        );
        add_condition(
            &mut state,
            "Target",
            "ward-touched",
            Some("Far Binder"),
            Some("ward-field"),
            Some(3),
            true,
        );
        add_condition(
            &mut state,
            "Third",
            "ward-touched",
            Some("Far Binder"),
            Some("ward-field"),
            Some(3),
            true,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_line(&logs, "DISPEL: Adept ends Ward Field (level 3) on Target");
        assert_eq!(count_lines(&logs, "DISPEL CONCENTRATION"), 0);
        assert!(!has_condition(&state, "Target", "ward-touched"));
        assert!(has_condition(&state, "Third", "ward-touched"), "{ruleset}");
        assert!(
            state.concentration.contains_key("Far Binder"),
            "beneficiary dispel must not end the caster's concentration ({ruleset})"
        );
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
    }
}

#[test]
fn d8_non_spell_condition_is_not_removed() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "shackle",
            Some("Far Binder"),
            Some("bind-shackle"),
            Some(3),
            false,
        );
        add_condition(&mut state, "Target", "plain", None, None, None, false);
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_line(&logs, "DISPEL: Adept ends Bind Shackle (level 3) on Target");
        assert!(!has_condition(&state, "Target", "shackle"));
        assert!(has_condition(&state, "Target", "plain"), "{ruleset}");
        assert!(!logs.iter().any(|line| line.contains("plain")), "{logs:#?}");
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn d9_cantrip_condition_is_level_zero() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "mote",
            Some("Adept"),
            Some("mote-spark"),
            None,
            false,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_line(&logs, "DISPEL: Adept ends Mote Spark (level 0) on Target");
        assert!(!has_condition(&state, "Target", "mote"), "{ruleset}");
        assert_eq!(count_lines(&logs, "DISPEL SKIP"), 0);
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn d10_no_dispellable_spell_still_spends() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_line(&logs, "DISPEL NONE: Target has no dispellable spell");
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn d11_missing_spellcasting_fails_before_spending() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "shackle",
            Some("Far Binder"),
            Some("bind-shackle"),
            Some(3),
            false,
        );
        let error = engine::use_ability(
            &mut state,
            "Unsparked",
            "disp-base",
            &UseOptions {
                targets: vec!["Target".to_string()],
                no_reactions: true,
                ..UseOptions::default()
            },
            &mut ScriptedRng::new(&[]),
            &mut Vec::<String>::new(),
        )
        .expect_err("a caster without spellcasting cannot dispel");
        assert!(
            format!("{error}").contains("has no spellcasting attribute"),
            "{error}"
        );
        assert_eq!(
            resource(&state, "Unsparked", "spell-slot-3"),
            2,
            "{ruleset}"
        );
        assert!(!state.combatants[index(&state, "Unsparked")].action_used);
        assert!(has_condition(&state, "Target", "shackle"), "{ruleset}");
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn d13_editions_emit_identical_logs() {
    fn run(ruleset: &str) -> Vec<String> {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "shackle",
            Some("Far Binder"),
            Some("bind-shackle"),
            Some(3),
            false,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
        assert!(state.concentration.is_empty(), "{ruleset}");
        logs
    }
    assert_eq!(run("2014"), run("2024"));
}

#[test]
fn d14_legacy_condition_without_cast_level_falls_back() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "shackle",
            Some("Far Binder"),
            Some("bind-shackle"),
            None,
            false,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_line(&logs, "DISPEL: Adept ends Bind Shackle (level 3) on Target");
        assert!(!has_condition(&state, "Target", "shackle"), "{ruleset}");
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn d18_running_the_same_command_twice() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "shackle",
            Some("Far Binder"),
            Some("bind-shackle"),
            Some(3),
            false,
        );
        let first = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_line(
            &first,
            "DISPEL: Adept ends Bind Shackle (level 3) on Target",
        );
        assert_eq!(resource(&state, "Adept", "spell-slot-3"), 2, "{ruleset}");
        assert!(state.concentration.is_empty(), "{ruleset}");

        // Next turn: the action is available again.
        let adept = index(&state, "Adept");
        state.combatants[adept].action_used = false;
        let second = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_line(&second, "DISPEL NONE: Target has no dispellable spell");
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 1);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn d19_counterspelled_dispel_has_no_effect() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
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
        add_condition(
            &mut state,
            "Target",
            "shackle",
            Some("Far Binder"),
            Some("bind-shackle"),
            Some(3),
            false,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            false,
        );
        assert!(
            logs.iter().any(|line| line.starts_with("COUNTERSPELL:")),
            "{logs:#?}"
        );
        assert_eq!(count_lines(&logs, "DISPEL"), 0, "{logs:#?}");
        assert!(has_condition(&state, "Target", "shackle"), "{ruleset}");
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn d20_two_conditions_from_one_cast_end_together() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "brand-one",
            Some("Far Binder"),
            Some("twin-brand"),
            Some(3),
            false,
        );
        add_condition(
            &mut state,
            "Target",
            "brand-two",
            Some("Far Binder"),
            Some("twin-brand"),
            Some(3),
            false,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_eq!(
            count_lines(&logs, "DISPEL: Adept ends Twin Brand (level 3) on Target"),
            1,
            "{logs:#?}"
        );
        assert!(!has_condition(&state, "Target", "brand-one"), "{ruleset}");
        assert!(!has_condition(&state, "Target", "brand-two"), "{ruleset}");
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn d21_party_target_can_be_any_side() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Ally",
            "hex",
            Some("Far Binder"),
            Some("curse-hex"),
            Some(3),
            false,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Ally",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_line(&logs, "DISPEL: Adept ends Curse Hex (level 3) on Ally");
        assert!(!has_condition(&state, "Ally", "hex"), "{ruleset}");
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn d22_long_casting_marker_is_not_dispellable() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        state.concentration.insert(
            "Target".to_string(),
            ConcentrationState {
                ability: Some("long-cast:alpha".to_string()),
                round: 1,
                cast_level: None,
                immune_targets: Vec::new(),
            },
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_line(&logs, "DISPEL NONE: Target has no dispellable spell");
        assert_eq!(count_lines(&logs, "DISPEL:"), 0, "{logs:#?}");
        let concentration = state
            .concentration
            .get("Target")
            .expect("long casting is untouched");
        assert_eq!(concentration.ability.as_deref(), Some("long-cast:alpha"));
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
    }
}

#[test]
fn d23_seeded_replay_is_byte_identical() {
    for ruleset in ["2014", "2024"] {
        let mut initial = state(ruleset, None);
        add_condition(
            &mut initial,
            "Target",
            "seal",
            Some("Far Binder"),
            Some("bind-seal"),
            Some(5),
            false,
        );
        let mut first = initial.clone();
        let first_logs = cast(
            &mut first,
            "Adept",
            "disp-base",
            "Target",
            &mut seeded_rng(7),
            true,
        );
        let mut second = initial.clone();
        let second_logs = cast(
            &mut second,
            "Adept",
            "disp-base",
            "Target",
            &mut seeded_rng(7),
            true,
        );
        assert_eq!(first_logs, second_logs, "{ruleset}");
        assert_eq!(
            serde_json::to_value(&first).unwrap(),
            serde_json::to_value(&second).unwrap(),
            "{ruleset}"
        );
        assert_dispel_spent(&first, "Adept", "spell-slot-3", 2);
        assert!(first.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn d24_concentration_without_focus_condition_is_still_dispellable() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        assert!(
            state.content.rules.concentration_condition.is_none(),
            "this scenario has no concentration condition"
        );
        state.concentration.insert(
            "Target".to_string(),
            ConcentrationState {
                ability: Some("aura-field".to_string()),
                round: 1,
                cast_level: Some(3),
                immune_targets: Vec::new(),
            },
        );
        add_condition(
            &mut state,
            "Third",
            "aura-touched",
            Some("Target"),
            Some("aura-field"),
            Some(3),
            true,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_line(&logs, "DISPEL: Adept ends Aura Field (level 3) on Target");
        assert_line(
            &logs,
            "DISPEL CONCENTRATION: Target's concentration on Aura Field ends",
        );
        assert!(!state.concentration.contains_key("Target"), "{ruleset}");
        assert!(!has_condition(&state, "Third", "aura-touched"), "{ruleset}");
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
    }
}

#[test]
fn ceiling_scales_with_the_slot_used() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "seal",
            Some("Far Binder"),
            Some("bind-seal"),
            Some(5),
            false,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-high",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_line(&logs, "DISPEL: Adept ends Bind Seal (level 5) on Target");
        assert_eq!(count_lines(&logs, "DISPEL CHECK"), 0, "{logs:#?}");
        assert!(!has_condition(&state, "Target", "seal"), "{ruleset}");
        assert_dispel_spent(&state, "Adept", "spell-slot-5", 1);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn fixed_ceiling_does_not_scale_with_the_slot_used() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "seal",
            Some("Far Binder"),
            Some("bind-seal"),
            Some(5),
            false,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-fixed",
            "Target",
            &mut ScriptedRng::new(&[12]),
            true,
        );
        assert_line(
            &logs,
            "DISPEL CHECK: Adept d20 12 + 3 = 15 vs DC 15 success",
        );
        assert_line(&logs, "DISPEL: Adept ends Bind Seal (level 5) on Target");
        assert_dispel_spent(&state, "Adept", "spell-slot-5", 1);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn natural_one_is_not_an_automatic_failure() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "seal",
            Some("Far Binder"),
            Some("bind-seal"),
            Some(5),
            false,
        );
        let logs = cast(
            &mut state,
            "Strong Adept",
            "disp-force",
            "Target",
            &mut ScriptedRng::new(&[1]),
            true,
        );
        assert_line(
            &logs,
            "DISPEL CHECK: Strong Adept d20 1 + 9 = 10 vs DC 10 success",
        );
        assert_line(
            &logs,
            "DISPEL: Strong Adept ends Bind Seal (level 5) on Target",
        );
        assert!(!has_condition(&state, "Target", "seal"), "{ruleset}");
        assert_dispel_spent(&state, "Strong Adept", "spell-slot-3", 1);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn natural_twenty_is_not_an_automatic_success() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "seal",
            Some("Far Binder"),
            Some("bind-seal"),
            Some(5),
            false,
        );
        let logs = cast(
            &mut state,
            "Weak Adept",
            "disp-weak",
            "Target",
            &mut ScriptedRng::new(&[20]),
            true,
        );
        assert_line(
            &logs,
            "DISPEL CHECK: Weak Adept d20 20 - 2 = 18 vs DC 19 failure",
        );
        assert_line(
            &logs,
            "DISPEL FAILED: Bind Seal (level 5) remains on Target",
        );
        assert!(has_condition(&state, "Target", "seal"), "{ruleset}");
        assert_dispel_spent(&state, "Weak Adept", "spell-slot-3", 1);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

// ---------------------------------------------------------------------------
// Ambiguity, cascades and Ready prepay
// ---------------------------------------------------------------------------

#[test]
fn unknown_source_is_skipped_and_kept() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "shackle",
            Some("Far Binder"),
            Some("bind-shackle"),
            Some(3),
            false,
        );
        add_condition(
            &mut state,
            "Target",
            "seal",
            None,
            Some("bind-seal"),
            Some(5),
            false,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[12]),
            true,
        );
        assert_line(&logs, "DISPEL: Adept ends Bind Shackle (level 3) on Target");
        assert_line(&logs, "DISPEL SKIP: seal (unknown source)");
        assert!(!has_condition(&state, "Target", "shackle"), "{ruleset}");
        assert!(
            has_condition(&state, "Target", "seal"),
            "the unknown-source condition must remain"
        );
        assert_eq!(count_lines(&logs, "DISPEL: Adept ends Bind Seal"), 0);
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn only_unknown_source_conditions_skip_then_none() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "shackle",
            None,
            Some("bind-shackle"),
            Some(3),
            false,
        );
        add_condition(
            &mut state,
            "Target",
            "seal",
            Some("Nobody"),
            Some("bind-seal"),
            Some(5),
            false,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        let first_skip = logs
            .iter()
            .position(|line| line == "DISPEL SKIP: seal (unknown source)")
            .expect("unknown source line");
        let second_skip = logs
            .iter()
            .position(|line| line == "DISPEL SKIP: shackle (unknown source)")
            .expect("second unknown source line");
        let none = logs
            .iter()
            .position(|line| line == "DISPEL NONE: Target has no dispellable spell")
            .expect("no dispellable spell line");
        assert!(first_skip < none && second_skip < none, "{logs:#?}");
        assert!(has_condition(&state, "Target", "shackle"), "{ruleset}");
        assert!(has_condition(&state, "Target", "seal"), "{ruleset}");
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

#[test]
fn later_item_removed_by_break_concentration_is_not_reported() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        state.concentration.insert(
            "Target".to_string(),
            ConcentrationState {
                ability: Some("aura-field".to_string()),
                round: 1,
                cast_level: Some(3),
                immune_targets: Vec::new(),
            },
        );
        // A: the target's own concentration spell (sorts first: aura-field).
        add_condition(
            &mut state,
            "Target",
            "focus",
            Some("Target"),
            Some("aura-field"),
            Some(3),
            true,
        );
        // B: another concentration condition sourced from the target itself.
        // `ward-field` sorts after `aura-field`, so A resolves first and
        // `break_concentration` removes B's condition.
        add_condition(
            &mut state,
            "Target",
            "ward-touched",
            Some("Target"),
            Some("ward-field"),
            Some(3),
            true,
        );
        let logs = cast(
            &mut state,
            "Adept",
            "disp-base",
            "Target",
            &mut ScriptedRng::new(&[]),
            true,
        );
        assert_line(&logs, "DISPEL: Adept ends Aura Field (level 3) on Target");
        assert_line(
            &logs,
            "DISPEL CONCENTRATION: Target's concentration on Aura Field ends",
        );
        assert_eq!(
            count_lines(&logs, "DISPEL: Adept ends Ward Field"),
            0,
            "{logs:#?}"
        );
        assert_eq!(count_lines(&logs, "DISPEL CHECK"), 0, "{logs:#?}");
        assert!(
            !has_condition(&state, "Target", "ward-touched"),
            "{ruleset}"
        );
        assert!(!state.concentration.contains_key("Target"), "{ruleset}");
        assert_dispel_spent(&state, "Adept", "spell-slot-3", 2);
    }
}

#[test]
fn ready_prepay_without_spellcasting_fails_and_spends_nothing() {
    for ruleset in ["2014", "2024"] {
        let mut state = state(ruleset, None);
        add_condition(
            &mut state,
            "Target",
            "shackle",
            Some("Far Binder"),
            Some("bind-shackle"),
            Some(3),
            false,
        );
        let error = engine::ready(
            &mut state,
            "Unsparked",
            &ReadyOptions {
                trigger: ReadyTrigger::Manual,
                description: "hold the dispel".to_string(),
                response: ReadyResponse::Ability {
                    ability: "disp-base".to_string(),
                    target: Some("Target".to_string()),
                },
            },
            &mut Vec::<String>::new(),
        )
        .expect_err("ready prepay must fail without a spellcasting attribute");
        assert!(
            format!("{error}").contains("has no spellcasting attribute"),
            "{error}"
        );
        assert!(!state.combatants[index(&state, "Unsparked")].action_used);
        assert_eq!(
            resource(&state, "Unsparked", "spell-slot-3"),
            2,
            "{ruleset}"
        );
        assert!(
            state.combatants[index(&state, "Unsparked")].ready.is_none(),
            "no Ready record may be stored ({ruleset})"
        );
        assert!(has_condition(&state, "Target", "shackle"), "{ruleset}");
        assert!(state.concentration.is_empty(), "{ruleset}");
    }
}

// ---------------------------------------------------------------------------
// Content check (6 of the 8 §10.3 rules; the dice rules belong to B1-4)
// ---------------------------------------------------------------------------

fn valid_dispel_ability() -> Value {
    dispel_ability("disp-base", "Unweave", 3, "spellcasting", 10, 3, true)
}

fn check_errors(ability: Value) -> (usize, String) {
    let mut registry = ContentRegistry {
        ruleset: "2024".to_string(),
        ..ContentRegistry::default()
    };
    insert_ability(&mut registry, ability);
    let report = combat_sim::content::check(&registry);
    let text = report
        .issues
        .iter()
        .map(|issue| issue.message.clone())
        .collect::<Vec<_>>()
        .join("\n");
    (report.error_count(), text)
}

#[test]
fn content_check_accepts_valid_dispel_magic() {
    let (errors, text) = check_errors(valid_dispel_ability());
    assert_eq!(errors, 0, "{text}");
}

#[test]
fn content_check_rejects_dispel_without_spell_block() {
    let mut ability = valid_dispel_ability();
    ability.as_object_mut().unwrap().remove("spell");
    let (errors, text) = check_errors(ability);
    assert!(errors > 0);
    assert!(
        text.contains("`dispel_magic` ability must have a `spell` metadata block"),
        "{text}"
    );
}

#[test]
fn content_check_rejects_non_creature_target() {
    let mut ability = valid_dispel_ability();
    ability["target"] = json!({"type": "self"});
    let (errors, text) = check_errors(ability);
    assert!(errors > 0);
    assert!(
        text.contains("`dispel_magic` only supports creature targets"),
        "{text}"
    );
}

#[test]
fn missing_dc_base_fails_deserialization() {
    let mut missing = valid_dispel_ability();
    missing["effects"][0]["dispel_magic"]["check"]
        .as_object_mut()
        .unwrap()
        .remove("dc_base");
    let error = serde_json::from_value::<Ability>(missing)
        .expect_err("dc_base is required and missing must fail closed");
    assert!(
        format!("{error}").contains("missing field `dc_base`"),
        "{error}"
    );
}

#[test]
fn content_check_rejects_non_positive_dc_base() {
    let mut zero = valid_dispel_ability();
    zero["effects"][0]["dispel_magic"]["check"]["dc_base"] = json!(0);
    let (errors, text) = check_errors(zero);
    assert!(errors > 0);
    assert!(
        text.contains("`dispel_magic.check.dc_base` must be a positive number"),
        "{text}"
    );

    let mut negative = valid_dispel_ability();
    negative["effects"][0]["dispel_magic"]["check"]["dc_base"] = json!(-1);
    let (errors, text) = check_errors(negative);
    assert!(errors > 0);
    assert!(
        text.contains("`dispel_magic.check.dc_base` must be a positive number"),
        "{text}"
    );
}

#[test]
fn content_check_rejects_unknown_check_ability() {
    let mut ability = valid_dispel_ability();
    ability["effects"][0]["dispel_magic"]["check"]["ability"] = json!("luck");
    let (errors, text) = check_errors(ability);
    assert!(errors > 0);
    assert!(
        text.contains("`dispel_magic.check.ability` must be `spellcasting` or an ability name"),
        "{text}"
    );
}

#[test]
fn content_check_rejects_constant_dc_without_spell_level() {
    let mut ability = valid_dispel_ability();
    ability["effects"][0]["dispel_magic"]["check"]["plus_spell_level"] = json!(false);
    let (errors, text) = check_errors(ability);
    assert!(errors > 0);
    assert!(
        text.contains("`dispel_magic.check.plus_spell_level` must be true"),
        "{text}"
    );
}

#[test]
fn content_check_rejects_zero_ceiling_without_scaling() {
    let mut ability = valid_dispel_ability();
    ability["effects"][0]["dispel_magic"]["auto_max_level"] = json!(0);
    ability["effects"][0]["dispel_magic"]["scale_with_slot"] = json!(false);
    let (errors, text) = check_errors(ability);
    assert!(errors > 0);
    assert!(text.contains("every spell would require a check"), "{text}");
}

#[test]
fn content_check_rejects_dice_unchanged_with_dice_by_level() {
    let mut ability = valid_dispel_ability();
    ability["spell"]["upcast"] = json!({
        "text": "Both set",
        "dice_unchanged": true,
        "dice_by_level": {"4": "1d6"}
    });
    let (errors, text) = check_errors(ability);
    assert!(errors > 0);
    assert!(
        text.contains("cannot set both dice_unchanged and dice_by_level"),
        "{text}"
    );
}

#[test]
fn content_check_rejects_upcast_dice_without_main_dice_effect() {
    let mut ability = valid_dispel_ability();
    ability["spell"]["upcast"] = json!({
        "text": "Missing main dice effect",
        "dice_by_level": {"4": "1d6"}
    });
    let (errors, text) = check_errors(ability);
    assert!(errors > 0);
    assert!(
        text.contains("requires a main Attack, Save-Damage, Heal, or TempHp effect"),
        "{text}"
    );
}

#[test]
fn d4_d15_d16_d18_dice_unchanged_upcast_and_replay() {
    use std::sync::Arc;

    for ruleset in ["2014", "2024"] {
        // D-4: slot 4 with dice_unchanged automatically dispels a level 4 spell without --confirm-manual.
        let mut s4 = state(ruleset, None);

        let mut lv4_val = bind_ability("hex-lv4", "Hex Level 4", 4, &["mark"]);
        lv4_val["slot_level"] = json!(4);
        let lv4_ab: Ability = from_value(lv4_val);
        Arc::make_mut(&mut s4.content)
            .abilities
            .insert("hex-lv4".into(), lv4_ab, source());

        add_condition(
            &mut s4,
            "Target",
            "mark",
            Some("Far Binder"),
            Some("hex-lv4"),
            Some(4),
            false,
        );
        let mut logs4 = Vec::new();
        engine::use_ability(
            &mut s4,
            "Adept",
            "disp-upcast",
            &UseOptions {
                targets: vec!["Target".into()],
                slot_level: Some(4),
                no_reactions: true,
                ..UseOptions::default()
            },
            &mut ScriptedRng::new(&[]),
            &mut logs4,
        )
        .expect("D-4 slot 4 upcast with dice_unchanged should succeed without --confirm-manual");
        assert_line(
            &logs4,
            "UPCAST: Dispel Upcast slot 4 (no dice; effects scale)",
        );
        assert_line(&logs4, "DISPEL: Adept ends Hex Level 4 (level 4) on Target");
        assert!(!has_condition(&s4, "Target", "mark"));
        assert_dispel_spent(&s4, "Adept", "spell-slot-4", 0);

        // D-15: --slot 2 below base level 3 refuses with zero spend.
        let mut s2 = state(ruleset, None);
        add_condition(
            &mut s2,
            "Target",
            "mark",
            Some("Far Binder"),
            Some("bind-seal"),
            Some(5),
            false,
        );
        let before2 = s2.clone();
        let mut logs2 = Vec::new();
        let err2 = engine::use_ability(
            &mut s2,
            "Adept",
            "disp-upcast",
            &UseOptions {
                targets: vec!["Target".into()],
                slot_level: Some(2),
                no_reactions: true,
                ..UseOptions::default()
            },
            &mut ScriptedRng::new(&[]),
            &mut logs2,
        )
        .unwrap_err();
        assert!(
            format!("{err2}").contains("below the base level 3"),
            "{err2}"
        );
        assert_eq!(s2, before2);

        // D-16: --slot 9 automatically dispels level 9 spell.
        let mut s9 = state(ruleset, None);
        let lv9_ab: Ability = from_value(bind_ability("apex-curse", "Apex Curse", 9, &["mark"]));
        Arc::make_mut(&mut s9.content)
            .abilities
            .insert("apex-curse".into(), lv9_ab, source());
        add_condition(
            &mut s9,
            "Target",
            "mark",
            Some("Far Binder"),
            Some("apex-curse"),
            Some(9),
            false,
        );
        let mut logs9 = Vec::new();
        engine::use_ability(
            &mut s9,
            "Adept",
            "disp-upcast",
            &UseOptions {
                targets: vec!["Target".into()],
                slot_level: Some(9),
                no_reactions: true,
                ..UseOptions::default()
            },
            &mut ScriptedRng::new(&[]),
            &mut logs9,
        )
        .expect("D-16 slot 9");
        assert_line(
            &logs9,
            "UPCAST: Dispel Upcast slot 9 (no dice; effects scale)",
        );
        assert_line(&logs9, "DISPEL: Adept ends Apex Curse (level 9) on Target");
        assert!(!has_condition(&s9, "Target", "mark"));

        // D-18: Casting twice in a row (2nd gets DISPEL NONE) + deterministic replay.
        let mut s_rep = state(ruleset, None);
        add_condition(
            &mut s_rep,
            "Target",
            "mark",
            Some("Far Binder"),
            Some("bind-mark"),
            Some(2),
            false,
        );
        let mut s_rep_clone = s_rep.clone();
        let mut rng_a = seeded_rng(42);
        let mut rng_b = seeded_rng(42);
        let logs_a1 = cast(&mut s_rep, "Adept", "disp-base", "Target", &mut rng_a, true);
        let logs_b1 = cast(
            &mut s_rep_clone,
            "Adept",
            "disp-base",
            "Target",
            &mut rng_b,
            true,
        );
        assert_eq!(logs_a1, logs_b1);
        assert_eq!(s_rep, s_rep_clone);

        let adept_idx = index(&s_rep, "Adept");
        s_rep.combatants[adept_idx].action_used = false;
        s_rep.combatants[adept_idx].once_used.clear();
        let logs_a2 = cast(&mut s_rep, "Adept", "disp-base", "Target", &mut rng_a, true);
        assert_line(&logs_a2, "DISPEL NONE: Target has no dispellable spell");
        assert_dispel_spent(&s_rep, "Adept", "spell-slot-3", 1);
    }
}
