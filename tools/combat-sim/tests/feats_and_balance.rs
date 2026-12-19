//! Phase L2.3 & L2.4 integration tests:
//! - L2.3: Top-15 dual-edition feats & generic engine primitives
//!   (`ModifierApplies::Initiative`, `ModifierEffect::IgnoreCover`,
//!   `ModifierApplies::DamageRoll` `Advantage`, flat `DamageTaken` penalty,
//!   concentration-tagged save advantage, 2014 vs 2024 GWM/Alert/HAM/Sharpshooter).
//! - L2.3 static check: negative test ensuring `ignore_cover` on non-`attack_roll`
//!   fails `content::check_registry`.
//! - L2.4: Dynamic encounter balance (`combat-sim balance` / `balance::evaluate_balance`)
//!   with fail-closed `--runs 0`, wounded `--from-party-state` comparison, and JSON fields.

use combat_sim::ai::AiStrategy;
use combat_sim::balance::{evaluate_balance, format_balance_report, BalanceRequest};
use combat_sim::content::schema::{Ability, Creature, Encounter, Scene};
use combat_sim::content::{check, ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, AttackOptions, UseOptions};
use combat_sim::party::{Member, PartyState};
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
    ContentSource::new("synthetic-l2-3", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic L2.3 content should deserialize")
}

fn build_state_with_rows(
    ruleset: &str,
    rows: Vec<String>,
    legend: Value,
    creatures: Vec<Value>,
    members: Vec<Value>,
) -> EncounterState {
    let mut registry = load(ruleset);
    let scene: Scene = from_value(json!({
        "id": "l23-grid",
        "name": "L2.3 Grid",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": legend,
            "rows": rows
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
        "id": "l23-fight",
        "name": "L2.3 Fight",
        "scene": "l23-grid",
        "party_zone": "floor",
        "members": members
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "l23-fight".into(),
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

fn build_open_state(ruleset: &str, creatures: Vec<Value>, members: Vec<Value>) -> EncounterState {
    build_state_with_rows(
        ruleset,
        vec![".".repeat(12); 12],
        json!({".": {}}),
        creatures,
        members,
    )
}

fn dummy_foe(id: &str, ac: i32, hp: i32) -> Value {
    json!({
        "id": id,
        "name": "Foe",
        "kind": "monster",
        "side": "enemy",
        "creature_type": "humanoid",
        "ac": ac,
        "hp": hp,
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
                "damage": [{"dice": "10", "type": "slashing"}]
            }
        ]
    })
}

#[test]
fn alert_initiative_bonus_differs_by_edition() {
    for (ruleset, expected_bonus) in [("2014", 5), ("2024", 4)] {
        let hero = json!({
            "id": "alert-hero",
            "name": "AlertHero",
            "kind": "pc",
            "side": "party",
            "level": 9,
            "ac": 15,
            "hp": 60,
            "speed": {"walk": 30},
            "init_bonus": 2,
            "prof": 4,
            "abilities": {"str": 10, "dex": 14, "con": 12, "int": 10, "wis": 10, "cha": 10},
            "features": [{"ref": "feat-alert"}]
        });
        let mut state = build_open_state(
            ruleset,
            vec![hero, dummy_foe("foe-a", 12, 40)],
            vec![
                json!({"creature": "alert-hero", "name": "AlertHero", "pos": [1, 1]}),
                json!({"creature": "foe-a", "name": "Foe", "pos": [3, 1]}),
            ],
        );
        state.initiative.clear();
        state.round = 0;
        let mut rng = seeded_rng(42);
        let mut log = Vec::new();
        engine::init(&mut state, &[], &mut rng, &mut log).expect("init succeeds");
        let expected_total_mod = 2 + expected_bonus;
        assert!(
            log.iter()
                .any(|l| l.contains("AlertHero") && l.contains(&format!("+{expected_total_mod}"))),
            "{ruleset}: expected +{expected_total_mod} initiative bonus in {log:?}"
        );
    }
}

#[test]
fn war_caster_grants_advantage_on_concentration_saves() {
    for ruleset in ["2014", "2024"] {
        let wizard = json!({
            "id": "wiz-wc",
            "name": "Wizard",
            "kind": "pc",
            "side": "party",
            "level": 5,
            "ac": 12,
            "hp": 40,
            "speed": {"walk": 30},
            "prof": 3,
            "abilities": {"str": 8, "dex": 12, "con": 14, "int": 18, "wis": 10, "cha": 10},
            "spellcasting": {"ability": "int", "attack": 7, "dc": 15},
            "resources": {"spell-slot-1": {"max": 2, "recharge": "long"}},
            "actions": [{"ref": "bless"}],
            "features": [{"ref": "feat-war-caster"}]
        });
        let mut state = build_open_state(
            ruleset,
            vec![wizard, dummy_foe("foe-a", 10, 40)],
            vec![
                json!({"creature": "wiz-wc", "name": "Wizard", "pos": [1, 1]}),
                json!({"creature": "foe-a", "name": "Foe", "pos": [2, 1]}),
            ],
        );
        let mut rng = seeded_rng(7);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Wizard",
            "bless",
            &UseOptions {
                targets: vec!["Wizard".to_string()],
                material: Some("Holy Symbol".to_string()),
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("cast bless");
        assert!(state.concentration.contains_key("Wizard"));

        log.clear();
        engine::damage(
            &mut state,
            "Wizard",
            "10",
            Some("slashing"),
            false,
            &mut rng,
            &mut log,
        )
        .expect("damage wizard");
        let joined = log.join("\n");
        assert!(
            joined.contains("adv: War Caster") || joined.contains("War Caster"),
            "{ruleset}: expected War Caster concentration advantage in:\n{joined}"
        );
    }
}

#[test]
fn heavy_armor_master_reduces_bps_damage_by_edition_amount() {
    for (ruleset, expected_reduction) in [("2014", 3), ("2024", 4)] {
        let knight = json!({
            "id": "ham-knight",
            "name": "Knight",
            "kind": "pc",
            "side": "party",
            "level": 9,
            "ac": 18,
            "hp": 80,
            "speed": {"walk": 30},
            "prof": 4,
            "abilities": {"str": 18, "dex": 10, "con": 14, "int": 10, "wis": 10, "cha": 10},
            "features": [{"ref": "feat-heavy-armor-master"}]
        });
        let mut state = build_open_state(
            ruleset,
            vec![knight],
            vec![json!({"creature": "ham-knight", "name": "Knight", "pos": [1, 1]})],
        );
        let mut rng = seeded_rng(11);
        let mut log = Vec::new();
        let ki = state.find_index("Knight").unwrap();

        engine::damage(
            &mut state,
            "Knight",
            "10",
            Some("slashing"),
            false,
            &mut rng,
            &mut log,
        )
        .expect("slashing damage");
        assert_eq!(
            state.combatants[ki].hp,
            80 - (10 - expected_reduction),
            "{ruleset}: expected {expected_reduction} reduction on 10 slashing: {log:?}"
        );

        let before_fire = state.combatants[ki].hp;
        engine::damage(
            &mut state,
            "Knight",
            "10",
            Some("fire"),
            false,
            &mut rng,
            &mut log,
        )
        .expect("fire damage");
        assert_eq!(
            state.combatants[ki].hp,
            before_fire - 10,
            "{ruleset}: fire damage should not be reduced"
        );
    }
}

#[test]
fn savage_attacker_rolls_weapon_damage_twice_once_per_turn() {
    for ruleset in ["2014", "2024"] {
        let brute = json!({
            "id": "savage-brute",
            "name": "Brute",
            "kind": "pc",
            "side": "party",
            "level": 5,
            "ac": 15,
            "hp": 50,
            "speed": {"walk": 30},
            "prof": 3,
            "abilities": {"str": 16, "dex": 12, "con": 14, "int": 10, "wis": 10, "cha": 10},
            "attacks": [{
                "id": "greataxe",
                "name": "Greataxe",
                "kind": "melee",
                "to_hit": "+20",
                "reach": 5,
                "damage": [{"dice": "1d12+3", "type": "slashing"}]
            }],
            "features": [{"ref": "feat-savage-attacker"}, {"ref": "extra-attack"}]
        });
        let mut state = build_open_state(
            ruleset,
            vec![brute, dummy_foe("foe-a", 10, 100)],
            vec![
                json!({"creature": "savage-brute", "name": "Brute", "pos": [1, 1]}),
                json!({"creature": "foe-a", "name": "Foe", "pos": [2, 1]}),
            ],
        );
        let mut rng = seeded_rng(19);
        let mut log = Vec::new();

        engine::attack_one(
            &mut state,
            "Brute",
            "Foe",
            "greataxe",
            &AttackOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("first attack");
        let first_log = log.join("\n");
        assert!(
            first_log.contains("Savage Attacker adv"),
            "{ruleset}: first attack should roll damage with advantage: {first_log}"
        );

        log.clear();
        engine::attack_one(
            &mut state,
            "Brute",
            "Foe",
            "greataxe",
            &AttackOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("second attack");
        let second_log = log.join("\n");
        assert!(
            !second_log.contains("Savage Attacker adv"),
            "{ruleset}: second attack same turn should not re-trigger Savage Attacker: {second_log}"
        );
    }
}

#[test]
fn sharpshooter_ignores_three_quarters_cover_but_not_total_cover() {
    for ruleset in ["2014", "2024"] {
        let archer = json!({
            "id": "ss-archer",
            "name": "Archer",
            "kind": "pc",
            "side": "party",
            "level": 5,
            "ac": 15,
            "hp": 40,
            "speed": {"walk": 30},
            "prof": 3,
            "abilities": {"str": 10, "dex": 18, "con": 12, "int": 10, "wis": 10, "cha": 10},
            "attacks": [{
                "id": "longbow",
                "name": "Longbow",
                "kind": "ranged",
                "to_hit": "+7",
                "range": [150, 600],
                "damage": [{"dice": "1d8+4", "type": "piercing"}]
            }],
            "features": [{"ref": "feat-sharpshooter"}]
        });
        let rows = vec![
            "......".to_string(),
            ".c....".to_string(),
            "......".to_string(),
            ".#....".to_string(),
            "......".to_string(),
        ];
        let legend = json!({
            ".": {},
            "c": {"cover": "three_quarters"},
            "#": {"wall": true}
        });
        let mut state = build_state_with_rows(
            ruleset,
            rows,
            legend,
            vec![
                archer,
                dummy_foe("foe-cover", 12, 40),
                dummy_foe("foe-wall", 12, 40),
            ],
            vec![
                json!({"creature": "ss-archer", "name": "Archer", "pos": [0, 1]}),
                json!({"creature": "foe-cover", "name": "CoverFoe", "pos": [2, 1]}),
                json!({"creature": "foe-wall", "name": "WallFoe", "pos": [2, 3]}),
            ],
        );
        let mut rng = seeded_rng(23);
        let mut log = Vec::new();

        engine::attack(
            &mut state,
            "Archer",
            "CoverFoe",
            "longbow",
            &AttackOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("attack through 3/4 cover");
        let joined = log.join("\n");
        assert!(
            !joined.contains("three-quarters cover") && !joined.contains("3/4 cover"),
            "{ruleset}: Sharpshooter should ignore 3/4 cover: {joined}"
        );
        assert!(
            joined.contains("AC 12"),
            "{ruleset}: target AC should stay 12 (no +5 cover): {joined}"
        );

        let ai = state.find_index("Archer").unwrap();
        state.combatants[ai].action_used = false;
        state.combatants[ai].pose = Some(SpatialPose {
            cell: CellPos { x: 0, y: 3, z: 0 },
            footprint: Footprint::ONE,
            facing: None,
        });
        state.combatants[ai].set_cell(0, 3, "floor");
        let err = engine::attack(
            &mut state,
            "Archer",
            "WallFoe",
            "longbow",
            &AttackOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect_err("total cover still blocks Sharpshooter");
        let msg = err.to_string().to_ascii_lowercase();
        assert!(
            msg.contains("cover") || msg.contains("line of sight"),
            "{ruleset}: expected total cover / line-of-sight block, got: {err}"
        );
    }
}

#[test]
fn gwm_2014_toggle_vs_2024_passive_prof_damage() {
    {
        let fighter = json!({
            "id": "gwm-14",
            "name": "Fighter14",
            "kind": "pc",
            "side": "party",
            "level": 5,
            "ac": 17,
            "hp": 50,
            "speed": {"walk": 30},
            "prof": 3,
            "abilities": {"str": 16, "dex": 10, "con": 14, "int": 10, "wis": 10, "cha": 10},
            "attacks": [{
                "id": "greatsword",
                "name": "Greatsword",
                "kind": "melee",
                "to_hit": "+15",
                "reach": 5,
                "properties": ["heavy", "two_handed"],
                "damage": [{"dice": "2d6+3", "type": "slashing"}]
            }],
            "actions": [{"ref": "feat-great-weapon-master"}]
        });
        let mut state = build_open_state(
            "2014",
            vec![fighter, dummy_foe("foe-a", 10, 100)],
            vec![
                json!({"creature": "gwm-14", "name": "Fighter14", "pos": [1, 1]}),
                json!({"creature": "foe-a", "name": "Foe", "pos": [2, 1]}),
            ],
        );
        let mut rng = seeded_rng(31);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Fighter14",
            "feat-great-weapon-master",
            &UseOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("activate 2014 GWM");
        let fi = state.find_index("Fighter14").unwrap();
        assert!(state.combatants[fi].has_condition(&state.content, "gwm-power-attack"));

        log.clear();
        engine::attack(
            &mut state,
            "Fighter14",
            "Foe",
            "greatsword",
            &AttackOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("attack with 2014 GWM");
        let joined = log.join("\n");
        assert!(
            joined.contains("-5") && joined.contains("+10"),
            "2014 GWM should apply -5 hit and +10 damage:\n{joined}"
        );
    }

    {
        let fighter = json!({
            "id": "gwm-24",
            "name": "Fighter24",
            "kind": "pc",
            "side": "party",
            "level": 9,
            "ac": 17,
            "hp": 80,
            "speed": {"walk": 30},
            "prof": 4,
            "abilities": {"str": 18, "dex": 10, "con": 14, "int": 10, "wis": 10, "cha": 10},
            "attacks": [{
                "id": "greatsword",
                "name": "Greatsword",
                "kind": "melee",
                "to_hit": "+15",
                "reach": 5,
                "properties": ["heavy", "two_handed"],
                "damage": [{"dice": "2d6+4", "type": "slashing"}]
            }],
            "features": [{"ref": "feat-great-weapon-master"}]
        });
        let mut state = build_open_state(
            "2024",
            vec![fighter, dummy_foe("foe-a", 10, 100)],
            vec![
                json!({"creature": "gwm-24", "name": "Fighter24", "pos": [1, 1]}),
                json!({"creature": "foe-a", "name": "Foe", "pos": [2, 1]}),
            ],
        );
        let mut rng = seeded_rng(31);
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Fighter24",
            "Foe",
            "greatsword",
            &AttackOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("attack with 2024 GWM");
        let joined = log.join("\n");
        assert!(
            joined.contains("+4") && !joined.contains("-5"),
            "2024 GWM should add +4 prof damage with no -5 penalty:\n{joined}"
        );
    }
}

#[test]
fn ignore_cover_on_non_attack_roll_fails_static_check() {
    let mut registry = load("2024");
    let bad: Ability = from_value(json!({
        "id": "bad-ignore-cover",
        "name": "Bad Ignore Cover",
        "activation": "passive",
        "modifiers": [{
            "applies": "save",
            "effect": "ignore_cover"
        }]
    }));
    registry.abilities.insert(bad.id.clone(), bad, source());
    let report = check(&registry);
    let errs: Vec<_> = report.errors().collect();
    assert!(
        errs.iter()
            .any(|e| e.message.contains("ignore_cover") && e.message.contains("attack_roll")),
        "expected static check error for ignore_cover on Save, got: {errs:?}"
    );
}

#[test]
fn balance_fails_closed_on_invalid_inputs_and_reflects_wounded_party_state() {
    let mut registry = load("2024");
    for (id, name) in [("hero-1", "Aria"), ("hero-2", "Bram")] {
        let hero: Creature = from_value(json!({
            "id": id,
            "name": name,
            "kind": "pc",
            "side": "party",
            "level": 3,
            "ac": 16,
            "hp": 32,
            "speed": {"walk": 30},
            "prof": 2,
            "abilities": {"str": 16, "dex": 12, "con": 14, "int": 10, "wis": 10, "cha": 10},
            "attacks": [{
                "id": "longsword",
                "name": "Longsword",
                "kind": "melee",
                "to_hit": "+5",
                "reach": 5,
                "damage": [{"dice": "1d8+3", "type": "slashing"}]
            }]
        }));
        registry.creatures.insert(hero.id.clone(), hero, source());
    }
    let foe: Creature = from_value(json!({
        "id": "bandit-test",
        "name": "Bandit",
        "kind": "monster",
        "side": "enemy",
        "creature_type": "humanoid",
        "cr": "1/2",
        "xp": 100,
        "ac": 13,
        "hp": 16,
        "speed": {"walk": 30},
        "prof": 2,
        "abilities": {"str": 12, "dex": 12, "con": 12, "int": 10, "wis": 10, "cha": 10},
        "attacks": [{
            "id": "scimitar",
            "name": "Scimitar",
            "kind": "melee",
            "to_hit": "+4",
            "reach": 5,
            "damage": [{"dice": "1d6+2", "type": "slashing"}]
        }]
    }));
    registry.creatures.insert(foe.id.clone(), foe, source());

    let lethal: Creature = from_value(json!({
        "id":"lethal-test", "name":"Executioner","kind":"monster","side":"enemy",
        "hp":40,"ac":16,"speed":{"walk":30},
        "attacks":[{"id":"axe","name":"Axe","kind":"melee","to_hit":"+15","reach":5,
        "damage":[{"dice":"1d6+70","type":"slashing"}]}]
    }));
    registry
        .creatures
        .insert(lethal.id.clone(), lethal, source());
    let zero_runs_err = evaluate_balance(
        &registry,
        &BalanceRequest {
            foes: vec!["bandit-test:2".to_string()],
            party: vec!["hero-1".to_string(), "hero-2".to_string()],
            party_state: None,
            runs: 0,
            max_rounds: 10,
            target_tier: None,
            distance: 20,
            light: "bright".to_string(),
            in_lair: false,
            ai_strategy: AiStrategy::LegacyHeuristic,
            threads: Some(1),
            seed: Some(99),
        },
    )
    .expect_err("--runs 0 must fail closed");
    assert!(zero_runs_err.to_string().contains("--runs"));

    let full_report = evaluate_balance(
        &registry,
        &BalanceRequest {
            foes: vec!["bandit-test:3".to_string()],
            party: vec!["hero-1".to_string(), "hero-2".to_string()],
            party_state: None,
            runs: 40,
            max_rounds: 12,
            target_tier: Some("moderate".to_string()),
            distance: 20,
            light: "bright".to_string(),
            in_lair: false,
            ai_strategy: AiStrategy::LegacyHeuristic,
            threads: Some(1),
            seed: Some(12345),
        },
    )
    .expect("full-HP balance succeeds");
    assert!(!full_report.from_party_state);
    assert_eq!(full_report.runs, 40);
    assert!(full_report.static_budget.is_some());
    assert!(!full_report.suggestions.is_empty());

    let json_val = serde_json::to_value(&full_report).expect("serialize balance report");
    for key in [
        "party_win_pct",
        "tpk_pct",
        "avg_rounds",
        "avg_party_hp_remaining_pct",
        "tpk_alert",
        "suggestions",
    ] {
        assert!(json_val.get(key).is_some(), "missing JSON key `{key}`");
    }
    let rendered = format_balance_report(&full_report);
    assert!(rendered.contains("Encounter Balance"));
    assert!(rendered.contains("Suggestions:"));

    let mut ps = PartyState::default();
    for (id, name) in [("hero-1", "Aria"), ("hero-2", "Bram")] {
        ps.members.insert(
            id.to_string(),
            Member {
                name: name.to_string(),
                hp: 6,
                max_hp: 32,
                ..Member::default()
            },
        );
    }
    let wounded_request = BalanceRequest {
        foes: vec!["bandit-test:3".to_string()],
        party: vec!["hero-1".to_string(), "hero-2".to_string()],
        party_state: Some(ps),
        runs: 40,
        max_rounds: 12,
        target_tier: Some("moderate".to_string()),
        distance: 20,
        light: "bright".to_string(),
        in_lair: false,
        ai_strategy: AiStrategy::LegacyHeuristic,
        threads: Some(1),
        seed: Some(12345),
    };
    let wounded_report =
        evaluate_balance(&registry, &wounded_request).expect("wounded balance succeeds");
    assert!(wounded_report.from_party_state);
    assert!(
        wounded_report.party_win_pct < full_report.party_win_pct
            || wounded_report.tpk_pct > full_report.tpk_pct,
        "wounded party (win={:.1}%, tpk={:.1}%) should perform worse than full HP (win={:.1}%, tpk={:.1}%)",
        wounded_report.party_win_pct,
        wounded_report.tpk_pct,
        full_report.party_win_pct,
        full_report.tpk_pct
    );
    assert!(wounded_report.enemy_win_pct >= 10.0);
    assert_eq!(wounded_report.tpk_pct, 0.0);
    assert!(!wounded_report.tpk_alert);
    assert!(
        matches!(wounded_report.risk_band.as_str(), "high" | "deadly"),
        "expected high/deadly risk band, got {}",
        wounded_report.risk_band
    );
    assert_eq!(wounded_report.suggestions[0].action, "remove");
    assert!(format_balance_report(&wounded_report).contains("[HIGH DEFEAT RISK]"));
    let lethal_report = evaluate_balance(
        &registry,
        &BalanceRequest {
            foes: vec!["lethal-test:3".into()],
            threads: Some(2),
            ..wounded_request
        },
    )
    .unwrap();
    assert!(lethal_report.tpk_alert && lethal_report.tpk_pct >= 10.0);
    assert!(lethal_report
        .party_members
        .iter()
        .all(|m| m.dead_pct >= lethal_report.tpk_pct));
}

#[test]
fn top_15_feats_present_in_both_editions() {
    let expected_2014 = [
        "feat-alert",
        "feat-tough",
        "feat-lucky",
        "feat-savage-attacker",
        "feat-tavern-brawler",
        "feat-war-caster",
        "feat-great-weapon-master",
        "feat-sharpshooter",
        "feat-sharpshooter-power-shot",
        "feat-sentinel",
        "feat-polearm-master",
        "feat-resilient",
        "feat-mobile",
        "feat-heavy-armor-master",
        "feat-spell-sniper",
    ];
    let r14 = load("2014");
    for id in expected_2014 {
        assert!(
            r14.abilities.get(id).is_some(),
            "2014 features.yaml missing `{id}`"
        );
    }

    let expected_2024 = [
        "feat-alert",
        "feat-tough",
        "feat-lucky",
        "feat-musician",
        "feat-savage-attacker",
        "feat-tavern-brawler",
        "feat-war-caster",
        "feat-great-weapon-master",
        "feat-sharpshooter",
        "feat-sentinel",
        "feat-polearm-master",
        "feat-resilient",
        "feat-speedy",
        "feat-heavy-armor-master",
        "feat-spell-sniper",
    ];
    let r24 = load("2024");
    for id in expected_2024 {
        assert!(
            r24.abilities.get(id).is_some(),
            "2024 features.yaml missing `{id}`"
        );
    }
}
