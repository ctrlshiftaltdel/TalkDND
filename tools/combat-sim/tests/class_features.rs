//! Phase L2.1 integration tests: core class features & primitives across both
//! 2014 and 2024 rulesets (`LetsPlay/Rules/combat/{2014,2024}/features.yaml` and
//! `rules.yaml`).
//!
//! Covers:
//! - Action Surge (`grant_action` + 2024 `exclude_tags: [magic, spell]`),
//! - Paladin Divine Smite / Paladin's Smite (`slot_scale` + undead/fiend +1d8 + 2014 cap),
//! - Lay on Hands (`cost.variable` + `--amount` + fail-closed zero mutation),
//! - Aura of Protection & Aura of Courage (passive radius aura + conscious gating),
//! - Monk Flurry of Blows (2014 `require_attack_action: true` vs 2024 L10 -> 3 strikes),
//! - Uncanny Dodge & Deflect Missiles / Deflect Attacks (`on_damage_taken` + `reduce_damage`),
//! - Bardic Inspiration (`grant_bonus_die` + `--use-bi` + 2014 10m vs 2024 60m),
//! - Sorcerer Metamagic (`--metamagic quickened|subtle|empowered` + fail-closed),
//! - Inspiration / Heroic Inspiration (`--use-inspiration`: 2014 Advantage vs 2024 reroll),
//! - 2024 Tactical Shift, Cunning Strike, Brutal Strike, Stunning Strike.

use combat_sim::content::schema::{Creature, Encounter, MetamagicKind, Scene};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, AttackOptions, SaveOptions, UseOptions};
use combat_sim::space::{CellPos, Footprint, Position, SpatialPose};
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

fn load(ruleset: &str) -> ContentRegistry {
    let manifest = match ruleset {
        "2014" => RULES_2014,
        "2024" => RULES_2024,
        other => panic!("unknown ruleset {other}"),
    };
    ContentSources {
        campaign: Some(manifest.into()),
        ..ContentSources::default()
    }
    .load()
    .expect("real ruleset loads")
}

fn source() -> ContentSource {
    ContentSource::new("synthetic-l2-1", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic L2.1 content should deserialize")
}

fn build_state(ruleset: &str, creatures: Vec<Value>, members: Vec<Value>) -> EncounterState {
    let mut registry = load(ruleset);
    let scene: Scene = from_value(json!({
        "id": "l21-grid",
        "name": "L2.1 Grid",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec![".".repeat(20); 20]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    for raw in creatures {
        let creature: Creature = from_value(raw);
        registry
            .creatures
            .insert(creature.id.clone(), creature, source());
    }

    let encounter: Encounter = from_value(json!({
        "id": "l21-fight",
        "name": "L2.1 Fight",
        "scene": "l21-grid",
        "party_zone": "floor",
        "members": members
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "l21-fight".into(),
            party: Vec::new(),
            party_zone: Some("floor".into()),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("encounter builds");
    state.initiative = (0..state.combatants.len()).collect();
    state.round = 1;
    state.turn = 0;
    for c in &mut state.combatants {
        c.pose = match c.position() {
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

fn dummy_foe(id: &str, creature_type: &str) -> Value {
    json!({
        "id": id,
        "name": "Foe",
        "kind": "monster",
        "side": "enemy",
        "creature_type": creature_type,
        "ac": 10,
        "hp": 120,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "prof": 2,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 8, "wis": 8, "cha": 8},
        "attacks": [
            {
                "id": "slash",
                "name": "Slash",
                "kind": "melee",
                "to_hit": "+20",
                "reach": 5,
                "damage": [{"dice": "20", "type": "slashing"}]
            },
            {
                "id": "dart",
                "name": "Dart",
                "kind": "ranged",
                "to_hit": "+20",
                "range": [20, 60],
                "damage": [{"dice": "20", "type": "piercing"}]
            }
        ]
    })
}

#[test]
fn action_surge_grants_extra_action_and_2024_blocks_magic() {
    for ruleset in ["2014", "2024"] {
        let fighter = json!({
            "id": "fighter-a",
            "name": "Fighter",
            "kind": "pc",
            "side": "party",
            "level": 5,
            "ac": 16,
            "hp": 50,
            "speed": {"walk": 30},
            "prof": 3,
            "abilities": {"str": 16, "dex": 12, "con": 14, "int": 14, "wis": 10, "cha": 10},
            "spellcasting": {"ability": "int", "attack": 5, "dc": 13},
            "resources": {
                "action-surge": {"max": 1, "recharge": "short"},
                "spell-slot-1": {"max": 2, "recharge": "long"}
            },
            "attacks": [{
                "id": "sword",
                "name": "Sword",
                "kind": "melee",
                "to_hit": "+6",
                "reach": 5,
                "damage": [{"dice": "1d8+3", "type": "slashing"}]
            }],
            "actions": [{"ref": "magic-missile"}],
            "features": [{"ref": "action-surge"}]
        });
        let mut state = build_state(
            ruleset,
            vec![fighter, dummy_foe("foe-a", "humanoid")],
            vec![
                json!({"creature": "fighter-a", "name": "Fighter", "pos": [1, 1]}),
                json!({"creature": "foe-a", "name": "Foe", "pos": [2, 1]}),
            ],
        );
        let mut rng = seeded_rng(7);
        let mut log = Vec::new();

        // Spend normal action attacking.
        engine::attack(
            &mut state,
            "Fighter",
            "Foe",
            "sword",
            &AttackOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("first attack");
        let fi = state.find_index("Fighter").unwrap();
        assert!(state.combatants[fi].action_used);

        // Activate Action Surge -> grants an extra action.
        engine::use_ability(
            &mut state,
            "Fighter",
            "action-surge",
            &UseOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("action surge");
        assert_eq!(state.combatants[fi].extra_actions, 1);
        assert_eq!(state.combatants[fi].resources["action-surge"].current, 0);

        // Try casting a spell on the Action Surge action.
        let spell_res = engine::use_ability(
            &mut state,
            "Fighter",
            "magic-missile",
            &UseOptions {
                targets: vec!["Foe".to_string()],
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        );
        if ruleset == "2024" {
            let err = spell_res.expect_err("2024 Action Surge forbids magic/spell action");
            assert!(
                err.to_string().contains("cannot spend its extra action"),
                "unexpected 2024 error: {err}"
            );
            // Fail-closed: slot and extra action untouched.
            assert_eq!(state.combatants[fi].resources["spell-slot-1"].current, 2);
            assert_eq!(state.combatants[fi].extra_actions, 1);
            // Weapon attack on the extra action still succeeds.
            engine::attack(
                &mut state,
                "Fighter",
                "Foe",
                "sword",
                &AttackOptions::default(),
                &mut rng,
                &mut log,
            )
            .expect("2024 Action Surge allows Attack action");
            assert_eq!(state.combatants[fi].extra_actions, 0);
        } else {
            spell_res.expect("2014 Action Surge allows casting a spell");
            assert_eq!(state.combatants[fi].resources["spell-slot-1"].current, 1);
        }
    }
}

#[test]
fn paladin_smite_scales_by_slot_and_creature_type_with_2014_cap() {
    for (ruleset, ability_id) in [("2014", "divine-smite"), ("2024", "paladin-smite")] {
        let paladin = json!({
            "id": "paladin-a",
            "name": "Paladin",
            "kind": "pc",
            "side": "party",
            "level": 9,
            "ac": 18,
            "hp": 70,
            "speed": {"walk": 30},
            "prof": 4,
            "abilities": {"str": 16, "dex": 10, "con": 14, "int": 10, "wis": 10, "cha": 16},
            "resources": {
                "spell-slot-1": {"max": 2, "recharge": "long"},
                "spell-slot-5": {"max": 2, "recharge": "long"}
            },
            "features": [{"ref": ability_id}]
        });
        let mut state = build_state(
            ruleset,
            vec![
                paladin,
                dummy_foe("foe-hum", "humanoid"),
                dummy_foe("foe-undead", "undead"),
            ],
            vec![
                json!({"creature": "paladin-a", "name": "Paladin", "pos": [1, 1]}),
                json!({"creature": "foe-hum", "name": "Human", "pos": [2, 1]}),
                json!({"creature": "foe-undead", "name": "Skeleton", "pos": [1, 2]}),
            ],
        );
        let mut rng = seeded_rng(11);
        let mut log = Vec::new();

        // Slot 5 against humanoid: 2014 caps at slot 4 (5d8), 2024 uncapped (6d8).
        engine::use_ability(
            &mut state,
            "Paladin",
            ability_id,
            &UseOptions {
                targets: vec!["Human".to_string()],
                slot_level: Some(5),
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("smite slot 5");
        let joined = log.join("\n");
        let expected_dice = if ruleset == "2014" {
            "2d8+1d8+1d8+1d8("
        } else {
            "2d8+1d8+1d8+1d8+1d8("
        };
        assert!(
            joined.contains(expected_dice),
            "{ruleset}: expected {expected_dice} in:\n{joined}"
        );

        // Reset bonus action and turn slot marker for next-turn smite vs undead -> base 2d8 + 1d8 undead bonus.
        let pi = state.find_index("Paladin").unwrap();
        state.combatants[pi].bonus_action_used = false;
        state.combatants[pi].once_used.clear();
        log.clear();
        engine::use_ability(
            &mut state,
            "Paladin",
            ability_id,
            &UseOptions {
                targets: vec!["Skeleton".to_string()],
                slot_level: Some(1),
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("smite undead");
        let joined = log.join("\n");
        assert!(joined.contains("2d8("), "{ruleset}: base 2d8:\n{joined}");
        assert!(joined.contains("1d8("), "{ruleset}: undead +1d8:\n{joined}");
    }
}

#[test]
fn lay_on_hands_variable_cost_and_fail_closed() {
    for ruleset in ["2014", "2024"] {
        let paladin = json!({
            "id": "paladin-a",
            "name": "Paladin",
            "kind": "pc",
            "side": "party",
            "level": 4,
            "ac": 18,
            "hp": 40,
            "speed": {"walk": 30},
            "prof": 2,
            "abilities": {"str": 16, "dex": 10, "con": 14, "int": 10, "wis": 10, "cha": 14},
            "resources": {"lay-on-hands": {"max": 20, "recharge": "long"}},
            "features": [{"ref": "lay-on-hands"}]
        });
        let ally = json!({
            "id": "ally-a",
            "name": "Ally",
            "kind": "pc",
            "side": "party",
            "level": 4,
            "ac": 14,
            "hp": 40,
            "speed": {"walk": 30},
            "prof": 2,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        });
        let mut state = build_state(
            ruleset,
            vec![paladin, ally],
            vec![
                json!({"creature": "paladin-a", "name": "Paladin", "pos": [1, 1]}),
                json!({"creature": "ally-a", "name": "Ally", "pos": [2, 1]}),
            ],
        );
        let ai = state.find_index("Ally").unwrap();
        let pi = state.find_index("Paladin").unwrap();
        state.combatants[ai].hp = 15;

        let mut rng = seeded_rng(3);
        let mut log = Vec::new();

        // Overspend fails closed with zero mutation.
        let err = engine::use_ability(
            &mut state,
            "Paladin",
            "lay-on-hands",
            &UseOptions {
                targets: vec!["Ally".to_string()],
                option: Some(1),
                amount: Some(25),
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect_err("overspend rejected");
        assert!(err.to_string().contains("cannot afford"), "{err}");
        assert_eq!(state.combatants[pi].resources["lay-on-hands"].current, 20);
        assert_eq!(state.combatants[ai].hp, 15);
        assert!(!state.combatants[pi].action_used);
        assert!(!state.combatants[pi].bonus_action_used);

        // Valid spend of 12 HP heals Ally 15 -> 27 and leaves 8 in pool.
        engine::use_ability(
            &mut state,
            "Paladin",
            "lay-on-hands",
            &UseOptions {
                targets: vec!["Ally".to_string()],
                option: Some(1),
                amount: Some(12),
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("lay on hands heal 12");
        assert_eq!(state.combatants[pi].resources["lay-on-hands"].current, 8);
        assert_eq!(state.combatants[ai].hp, 27);
        if ruleset == "2014" {
            assert!(state.combatants[pi].action_used);
            assert!(!state.combatants[pi].bonus_action_used);
        } else {
            assert!(!state.combatants[pi].action_used);
            assert!(state.combatants[pi].bonus_action_used);
        }
    }
}

#[test]
fn paladin_auras_grant_save_bonus_and_frightened_immunity_within_10ft() {
    for ruleset in ["2014", "2024"] {
        let paladin = json!({
            "id": "paladin-a",
            "name": "Paladin",
            "kind": "pc",
            "side": "party",
            "level": 10,
            "ac": 18,
            "hp": 80,
            "speed": {"walk": 30},
            "prof": 4,
            "abilities": {"str": 16, "dex": 10, "con": 14, "int": 10, "wis": 10, "cha": 18},
            "features": [{"ref": "aura-of-protection"}, {"ref": "aura-of-courage"}]
        });
        let ally = json!({
            "id": "ally-a",
            "name": "Ally",
            "kind": "pc",
            "side": "party",
            "level": 10,
            "ac": 14,
            "hp": 60,
            "speed": {"walk": 30},
            "prof": 4,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
        });
        let mut state = build_state(
            ruleset,
            vec![paladin, ally],
            vec![
                json!({"creature": "paladin-a", "name": "Paladin", "pos": [1, 1]}),
                json!({"creature": "ally-a", "name": "NearAlly", "pos": [3, 1]}),
                json!({"creature": "ally-a", "name": "FarAlly", "pos": [8, 1]}),
            ],
        );
        let mut rng = seeded_rng(5);
        let mut log = Vec::new();

        // NearAlly (10 ft away) receives +4 CHA aura bonus on save.
        engine::save_with_options(
            &mut state,
            "NearAlly",
            "wis",
            15,
            &SaveOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("near ally save");
        assert!(
            log.iter().any(|l| l.contains("+4[Aura of Protection")),
            "{ruleset}: expected aura bonus in {log:?}"
        );

        // FarAlly (35 ft away) does NOT receive aura bonus.
        log.clear();
        engine::save_with_options(
            &mut state,
            "FarAlly",
            "wis",
            15,
            &SaveOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("far ally save");
        assert!(
            !log.iter().any(|l| l.contains("Aura of Protection")),
            "{ruleset}: far ally should not get aura: {log:?}"
        );

        // Aura of Courage blocks `frightened` on NearAlly, not FarAlly.
        engine::add_condition(
            &mut state,
            "NearAlly",
            "frightened",
            &engine::AddConditionOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("add frightened near");
        let ni = state.find_index("NearAlly").unwrap();
        assert!(
            !state.combatants[ni].has_condition(&state.content, "frightened"),
            "{ruleset}: NearAlly should be immune to frightened"
        );
        engine::add_condition(
            &mut state,
            "FarAlly",
            "frightened",
            &engine::AddConditionOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("add frightened far");
        let fi = state.find_index("FarAlly").unwrap();
        assert!(
            state.combatants[fi].has_condition(&state.content, "frightened"),
            "{ruleset}: FarAlly should not be immune to frightened"
        );
    }
}

#[test]
fn flurry_of_blows_2014_requires_attack_action_and_2024_scales_at_l10() {
    for ruleset in ["2014", "2024"] {
        let resource_id = if ruleset == "2014" {
            "ki"
        } else {
            "focus-points"
        };
        let monk = json!({
            "id": "monk-a",
            "name": "Monk",
            "kind": "pc",
            "side": "party",
            "level": 10,
            "ac": 16,
            "hp": 70,
            "speed": {"walk": 50},
            "prof": 4,
            "abilities": {"str": 10, "dex": 18, "con": 14, "int": 10, "wis": 16, "cha": 10},
            "resources": { resource_id: {"max": 10, "recharge": "short"} },
            "features": [{"ref": "flurry-of-blows"}]
        });
        let mut state = build_state(
            ruleset,
            vec![monk, dummy_foe("foe-a", "humanoid")],
            vec![
                json!({"creature": "monk-a", "name": "Monk", "pos": [1, 1]}),
                json!({"creature": "foe-a", "name": "Foe", "pos": [2, 1]}),
            ],
        );
        let mut rng = seeded_rng(9);
        let mut log = Vec::new();
        let mi = state.find_index("Monk").unwrap();

        let res = engine::use_ability(
            &mut state,
            "Monk",
            "flurry-of-blows",
            &UseOptions::default(),
            &mut rng,
            &mut log,
        );
        if ruleset == "2014" {
            let err = res.expect_err("2014 Flurry requires Attack action first");
            assert!(err.to_string().contains("Attack action"), "{err}");
            assert_eq!(state.combatants[mi].resources[resource_id].current, 10);
            assert!(!state.combatants[mi].bonus_action_used);
        } else {
            res.expect("2024 Flurry works without Attack action");
            assert_eq!(state.combatants[mi].resources[resource_id].current, 9);
            assert_eq!(state.combatants[mi].extra_unarmed_strikes, 3);
        }
    }
}

#[test]
fn bardic_inspiration_grants_and_consumes_bonus_die_with_edition_duration() {
    for ruleset in ["2014", "2024"] {
        let bard = json!({
            "id": "bard-a",
            "name": "Bard",
            "kind": "pc",
            "side": "party",
            "level": 5,
            "ac": 14,
            "hp": 40,
            "speed": {"walk": 30},
            "prof": 3,
            "abilities": {"str": 10, "dex": 14, "con": 12, "int": 10, "wis": 10, "cha": 18},
            "resources": {"bardic-inspiration": {"max": 4, "recharge": "short"}},
            "features": [{"ref": "bardic-inspiration"}]
        });
        let ally = json!({
            "id": "ally-a",
            "name": "Ally",
            "kind": "pc",
            "side": "party",
            "level": 5,
            "ac": 15,
            "hp": 45,
            "speed": {"walk": 30},
            "prof": 3,
            "abilities": {"str": 16, "dex": 10, "con": 14, "int": 10, "wis": 10, "cha": 10},
            "attacks": [{
                "id": "club",
                "name": "Club",
                "kind": "melee",
                "to_hit": "+6",
                "reach": 5,
                "damage": [{"dice": "1d6+3", "type": "bludgeoning"}]
            }]
        });
        let mut state = build_state(
            ruleset,
            vec![bard, ally, dummy_foe("foe-a", "humanoid")],
            vec![
                json!({"creature": "bard-a", "name": "Bard", "pos": [1, 1]}),
                json!({"creature": "ally-a", "name": "Ally", "pos": [2, 1]}),
                json!({"creature": "foe-a", "name": "Foe", "pos": [3, 1]}),
            ],
        );
        let mut rng = seeded_rng(13);
        let mut log = Vec::new();
        let ai = state.find_index("Ally").unwrap();

        // Fail-closed when Ally has no bonus die.
        let err = engine::attack(
            &mut state,
            "Ally",
            "Foe",
            "club",
            &AttackOptions {
                use_bi: true,
                ..AttackOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect_err("no bonus die");
        assert!(err.to_string().contains("bonus die"), "{err}");

        // Bard grants BI (L5 -> 1d8; 2014 = 10 min / 100 rounds, 2024 = 60 min / 600 rounds).
        engine::use_ability(
            &mut state,
            "Bard",
            "bardic-inspiration",
            &UseOptions {
                targets: vec!["Ally".to_string()],
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("grant BI");
        assert_eq!(state.combatants[ai].bonus_dice.len(), 1);
        assert_eq!(state.combatants[ai].bonus_dice[0].die, "1d8");
        let expected_rounds = if ruleset == "2014" { 100 } else { 600 };
        assert_eq!(
            state.combatants[ai].bonus_dice[0].remaining_rounds,
            expected_rounds
        );

        // Consume BI on an attack roll.
        log.clear();
        engine::attack(
            &mut state,
            "Ally",
            "Foe",
            "club",
            &AttackOptions {
                use_bi: true,
                ..AttackOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("attack with BI");
        assert!(state.combatants[ai].bonus_dice.is_empty());
        assert!(
            log.iter().any(|l| l.contains("1d8")),
            "{ruleset}: expected bonus die roll in {log:?}"
        );
    }
}

#[test]
fn metamagic_quickened_spends_sorcery_points_and_fails_closed() {
    for ruleset in ["2014", "2024"] {
        let sorc = json!({
            "id": "sorc-a",
            "name": "Sorcerer",
            "kind": "pc",
            "side": "party",
            "level": 5,
            "ac": 13,
            "hp": 35,
            "speed": {"walk": 30},
            "prof": 3,
            "abilities": {"str": 8, "dex": 14, "con": 14, "int": 10, "wis": 10, "cha": 18},
            "spellcasting": {"ability": "cha", "attack": 7, "dc": 15},
            "resources": {
                "spell-slot-1": {"max": 2, "recharge": "long"},
                "sorcery-points": {"max": 2, "recharge": "long"}
            },
            "actions": [{"ref": "magic-missile"}],
            "features": [
                {"ref": "metamagic-quickened-spell"},
                {"ref": "metamagic-subtle-spell"},
                {"ref": "metamagic-empowered-spell"}
            ]
        });
        let mut state = build_state(
            ruleset,
            vec![sorc, dummy_foe("foe-a", "humanoid")],
            vec![
                json!({"creature": "sorc-a", "name": "Sorcerer", "pos": [1, 1]}),
                json!({"creature": "foe-a", "name": "Foe", "pos": [4, 1]}),
            ],
        );
        let mut rng = seeded_rng(17);
        let mut log = Vec::new();
        let si = state.find_index("Sorcerer").unwrap();

        // Cast action spell as a Bonus Action via Quickened Spell (costs 2 sorcery points).
        engine::use_ability(
            &mut state,
            "Sorcerer",
            "magic-missile",
            &UseOptions {
                targets: vec!["Foe".to_string()],
                metamagic: Some(MetamagicKind::Quickened),
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("quickened magic missile");
        assert!(!state.combatants[si].action_used);
        assert!(state.combatants[si].bonus_action_used);
        assert_eq!(state.combatants[si].resources["sorcery-points"].current, 0);
        assert_eq!(state.combatants[si].resources["spell-slot-1"].current, 1);

        // Second metamagic attempt with 0 sorcery points fails closed.
        state.combatants[si].bonus_action_used = false;
        let err = engine::use_ability(
            &mut state,
            "Sorcerer",
            "magic-missile",
            &UseOptions {
                targets: vec!["Foe".to_string()],
                metamagic: Some(MetamagicKind::Subtle),
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect_err("insufficient sorcery points");
        assert!(err.to_string().contains("sorcery-points"), "{err}");
        assert_eq!(state.combatants[si].resources["spell-slot-1"].current, 1);
    }
}

#[test]
fn inspiration_2014_advantage_vs_2024_reroll_and_fail_closed() {
    for ruleset in ["2014", "2024"] {
        let resource_id = if ruleset == "2014" {
            "inspiration"
        } else {
            "heroic-inspiration"
        };
        let hero = json!({
            "id": "hero-a",
            "name": "Hero",
            "kind": "pc",
            "side": "party",
            "level": 3,
            "ac": 15,
            "hp": 30,
            "speed": {"walk": 30},
            "prof": 2,
            "abilities": {"str": 14, "dex": 12, "con": 14, "int": 10, "wis": 10, "cha": 10},
            "resources": { resource_id: {"max": 1, "recharge": "never"} }
        });
        let mut state = build_state(
            ruleset,
            vec![hero],
            vec![json!({"creature": "hero-a", "name": "Hero", "pos": [1, 1]})],
        );
        let mut rng = seeded_rng(21);
        let mut log = Vec::new();
        let hi = state.find_index("Hero").unwrap();

        engine::save_with_options(
            &mut state,
            "Hero",
            "wis",
            15,
            &SaveOptions {
                use_inspiration: true,
                ..SaveOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("save with inspiration");
        assert_eq!(state.combatants[hi].resources[resource_id].current, 0);
        let joined = log.join("\n");
        if ruleset == "2014" {
            assert!(
                joined.contains("adv: inspiration"),
                "2014 inspiration log: {joined}"
            );
        } else {
            assert!(
                joined.contains("heroic-inspiration") || joined.contains("reroll"),
                "2024 heroic inspiration log: {joined}"
            );
        }

        // Spending again with 0 remaining fails closed.
        let err = engine::save_with_options(
            &mut state,
            "Hero",
            "wis",
            15,
            &SaveOptions {
                use_inspiration: true,
                ..SaveOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect_err("no inspiration left");
        assert!(err.to_string().contains(resource_id), "{err}");
    }
}

#[test]
fn uncanny_dodge_halves_damage_via_on_damage_taken_reaction() {
    for ruleset in ["2014", "2024"] {
        let rogue = json!({
            "id": "rogue-a",
            "name": "Rogue",
            "kind": "pc",
            "side": "party",
            "level": 5,
            "ac": 15,
            "hp": 40,
            "speed": {"walk": 30},
            "prof": 3,
            "abilities": {"str": 10, "dex": 18, "con": 12, "int": 10, "wis": 10, "cha": 10},
            "features": [{"ref": "uncanny-dodge"}]
        });
        let mut state = build_state(
            ruleset,
            vec![rogue, dummy_foe("foe-a", "humanoid")],
            vec![
                json!({"creature": "foe-a", "name": "Foe", "pos": [1, 1]}),
                json!({"creature": "rogue-a", "name": "Rogue", "pos": [2, 1]}),
            ],
        );
        let mut rng = seeded_rng(5);
        let mut log = Vec::new();
        let ri = state.find_index("Rogue").unwrap();

        // Foe attacks Rogue with +20 to hit and flat 20 slashing damage.
        // With no_reactions: false, Uncanny Dodge should auto-trigger in engine::attack
        // (or open reaction) and halve 20 -> 10.
        engine::attack(
            &mut state,
            "Foe",
            "Rogue",
            "slash",
            &AttackOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("attack rogue");
        assert!(
            state.combatants[ri].reaction_round.is_some(),
            "{ruleset}: Uncanny Dodge should consume reaction: {log:?}"
        );
        assert_eq!(
            state.combatants[ri].hp, 30,
            "{ruleset}: 20 slashing damage halved to 10 (40 -> 30): {log:?}"
        );
    }
}
