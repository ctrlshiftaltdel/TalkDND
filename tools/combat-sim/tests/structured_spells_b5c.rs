//! Wave B5c structured spells & engine hardening tests:
//! - `bless` / `bane` upcast extra targets + uniqueness
//! - `hold-person` `save_ends`, upcast extra targets, and 2014 vs 2024 30-ft spread
//! - `vampiric-touch` `--sustain` preserving upcast dice
//! - `call-lightning` initial cast, upcast, `--sustain`, and concentration break
//! - `TargetSpec.max_target_spread_ft` `content::check` validation

use std::fs;

use combat_sim::content::schema::{Creature, Encounter, Scene};
use combat_sim::content::{self, ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::{seeded_rng, DiceRng};
use combat_sim::engine::{self, UseOptions};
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
const PACK_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2014/srd/srd-5.1-spells.pack.json"
);
const PACK_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2024/srd/srd-5.2.1-spells.pack.json"
);

const EDITIONS: [&str; 2] = ["2014", "2024"];

#[derive(Debug)]
struct FixedRng(u32);

impl DiceRng for FixedRng {
    fn roll_die(&mut self, _sides: u32) -> u32 {
        self.0
    }
}

#[derive(Debug)]
struct SeqRng {
    rolls: Vec<u32>,
    cursor: usize,
}

impl SeqRng {
    fn new(rolls: &[u32]) -> Self {
        Self {
            rolls: rolls.to_vec(),
            cursor: 0,
        }
    }
}

impl DiceRng for SeqRng {
    fn roll_die(&mut self, _sides: u32) -> u32 {
        let value = self
            .rolls
            .get(self.cursor)
            .copied()
            .unwrap_or_else(|| *self.rolls.last().unwrap_or(&1));
        self.cursor += 1;
        value
    }
}

fn source() -> ContentSource {
    ContentSource::new("synthetic-b5c", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic B5c content should deserialize")
}

fn manifest(ruleset: &str) -> &'static str {
    match ruleset {
        "2014" => RULES_2014,
        "2024" => RULES_2024,
        other => panic!("unknown ruleset `{other}`"),
    }
}

fn pack_path(ruleset: &str) -> &'static str {
    match ruleset {
        "2014" => PACK_2014,
        "2024" => PACK_2024,
        other => panic!("unknown ruleset `{other}`"),
    }
}

fn load(ruleset: &str) -> ContentRegistry {
    ContentSources {
        campaign: Some(manifest(ruleset).into()),
        ..ContentSources::default()
    }
    .load()
    .unwrap_or_else(|e| panic!("{ruleset}: load failed: {e}"))
}

fn pack_manual(ruleset: &str, id: &str) -> String {
    let path = pack_path(ruleset);
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let pack: Value = serde_json::from_str(&text).expect("pack json");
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

fn build_state(ruleset: &str) -> EncounterState {
    let mut registry = load(ruleset);
    let scene: Scene = from_value(json!({
        "id": "b5c-grid",
        "name": "B5c Grid",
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
        "id": "b5c-caster",
        "name": "Caster",
        "kind": "pc",
        "side": "party",
        "level": 9,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 4,
        "abilities": {"str": 10, "dex": 12, "con": 14, "int": 16, "wis": 16, "cha": 12},
        "spellcasting": {"ability": "wis", "attack": 7, "dc": 15},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"},
            "spell-slot-2": {"max": 3, "recharge": "long"},
            "spell-slot-3": {"max": 3, "recharge": "long"},
            "spell-slot-4": {"max": 3, "recharge": "long"},
            "spell-slot-5": {"max": 2, "recharge": "long"}
        },
        "actions": [
            {"ref": "bless"},
            {"ref": "bane"},
            {"ref": "command"},
            {"ref": "hold-person"},
            {"ref": "vampiric-touch"},
            {"ref": "call-lightning"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let ally: Creature = from_value(json!({
        "id": "b5c-ally",
        "name": "Ally",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 14,
        "hp": 40,
        "speed": {"walk": 30},
        "init_bonus": 1,
        "prof": 3,
        "abilities": {"str": 10, "dex": 12, "con": 12, "int": 10, "wis": 10, "cha": 10}
    }));
    registry.creatures.insert(ally.id.clone(), ally, source());

    let foe: Creature = from_value(json!({
        "id": "b5c-foe",
        "name": "Foe",
        "kind": "npc",
        "side": "enemy",
        "ac": 10,
        "hp": 120,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
    }));
    registry.creatures.insert(foe.id.clone(), foe, source());

    let encounter: Encounter = from_value(json!({
        "id": "b5c-enc",
        "name": "B5c Encounter",
        "scene": "b5c-grid",
        "members": [
            {"creature": "b5c-caster", "name": "Caster", "pos": [10, 10]},
            {"creature": "b5c-ally", "name": "Ally1", "pos": [11, 10]},
            {"creature": "b5c-ally", "name": "Ally2", "pos": [12, 10]},
            {"creature": "b5c-ally", "name": "Ally3", "pos": [13, 10]},
            {"creature": "b5c-ally", "name": "Ally4", "pos": [14, 10]},
            {"creature": "b5c-foe", "name": "Foe1", "pos": [10, 11]},
            {"creature": "b5c-foe", "name": "Foe2", "pos": [11, 11]},
            {"creature": "b5c-foe", "name": "Foe3", "pos": [12, 11]},
            {"creature": "b5c-foe", "name": "Foe4", "pos": [13, 11]},
            {"creature": "b5c-foe", "name": "Foe5", "pos": [14, 11]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b5c-enc".to_string(),
            party_zone: Some("floor".to_string()),
            party: Vec::new(),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("create state");

    let overrides: Vec<(usize, i32)> = (0..state.combatants.len())
        .map(|i| (i, 30 - i as i32))
        .collect();
    let mut logs = Vec::new();
    engine::init(&mut state, &overrides, &mut seeded_rng(1), &mut logs).expect("init");
    state
}

fn idx(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect(name)
}

#[test]
fn b5c_01_bless_and_bane_upcast_extra_targets_and_uniqueness() {
    for ruleset in EDITIONS {
        // Bless: slot 1 allows 3, rejects 4.
        let mut s = build_state(ruleset);
        let mut logs = Vec::new();
        let err = engine::use_ability(
            &mut s,
            "Caster",
            "bless",
            &UseOptions {
                targets: vec![
                    "Caster".into(),
                    "Ally1".into(),
                    "Ally2".into(),
                    "Ally3".into(),
                ],
                material: Some("holy symbol".into()),
                ..Default::default()
            },
            &mut FixedRng(10),
            &mut logs,
        )
        .expect_err("slot-1 bless rejects 4 targets");
        assert!(err.to_string().contains("at most 3 creature"), "{err}");

        // Bless at slot 2 allows 4 distinct targets, rejects duplicate, rejects 5.
        let err = engine::use_ability(
            &mut s,
            "Caster",
            "bless",
            &UseOptions {
                targets: vec![
                    "Caster".into(),
                    "Ally1".into(),
                    "Ally1".into(),
                    "Ally2".into(),
                ],
                slot_level: Some(2),
                material: Some("holy symbol".into()),
                ..Default::default()
            },
            &mut FixedRng(10),
            &mut logs,
        )
        .expect_err("bless rejects duplicate target");
        assert!(err.to_string().contains("more than once"), "{err}");

        engine::use_ability(
            &mut s,
            "Caster",
            "bless",
            &UseOptions {
                targets: vec![
                    "Caster".into(),
                    "Ally1".into(),
                    "Ally2".into(),
                    "Ally3".into(),
                ],
                slot_level: Some(2),
                material: Some("holy symbol".into()),
                ..Default::default()
            },
            &mut FixedRng(10),
            &mut logs,
        )
        .expect("slot-2 bless succeeds on 4 distinct targets");
        for name in ["Caster", "Ally1", "Ally2", "Ally3"] {
            assert!(
                s.combatants[idx(&s, name)].has_condition(&s.content, "blessed"),
                "{ruleset}: {name} should be blessed"
            );
        }

        // Bane at slot 2 allows 4 distinct foes, rejects 5.
        let mut s2 = build_state(ruleset);
        let err = engine::use_ability(
            &mut s2,
            "Caster",
            "bane",
            &UseOptions {
                targets: vec![
                    "Foe1".into(),
                    "Foe2".into(),
                    "Foe3".into(),
                    "Foe4".into(),
                    "Foe5".into(),
                ],
                slot_level: Some(2),
                ..Default::default()
            },
            &mut FixedRng(5),
            &mut logs,
        )
        .expect_err("slot-2 bane rejects 5 targets");
        assert!(err.to_string().contains("at most 4 creature"), "{err}");

        engine::use_ability(
            &mut s2,
            "Caster",
            "bane",
            &UseOptions {
                targets: vec!["Foe1".into(), "Foe2".into(), "Foe3".into(), "Foe4".into()],
                slot_level: Some(2),
                ..Default::default()
            },
            &mut FixedRng(5),
            &mut logs,
        )
        .expect("slot-2 bane succeeds on 4 foes");
        for name in ["Foe1", "Foe2", "Foe3", "Foe4"] {
            assert!(
                s2.combatants[idx(&s2, name)].has_condition(&s2.content, "baned"),
                "{ruleset}: {name} should be baned"
            );
        }
    }
}

#[test]
fn b5c_02_hold_person_save_ends_upcast_and_2014_vs_2024_spread() {
    for ruleset in EDITIONS {
        // 1) save_ends at end_of_turn clears paralyzed.
        let mut s = build_state(ruleset);
        let mut logs = Vec::new();
        engine::use_ability(
            &mut s,
            "Caster",
            "hold-person",
            &UseOptions {
                targets: vec!["Foe1".into()],
                ..Default::default()
            },
            &mut FixedRng(5),
            &mut logs,
        )
        .expect("hold-person resolves");
        assert!(s.combatants[idx(&s, "Foe1")].has_condition(&s.content, "paralyzed"));
        let foe1_idx = idx(&s, "Foe1");
        while s.current_index() != Some(foe1_idx) {
            engine::next_turn(&mut s, &mut FixedRng(1), &mut logs).unwrap();
        }
        engine::next_turn(&mut s, &mut FixedRng(18), &mut logs).unwrap();
        assert!(
            !s.combatants[foe1_idx].has_condition(&s.content, "paralyzed"),
            "{ruleset}: hold-person save_ends must clear paralyzed"
        );

        // 2) Upcast slot 3: Foe1 at [5, 10] (25 ft west of Caster [10, 10]),
        //    Foe2 at [15, 10] (25 ft east of Caster [10, 10]) -> both <= 60 ft from Caster,
        //    but 50 ft apart (> 30 ft)!
        let mut s2 = build_state(ruleset);
        let f1 = idx(&s2, "Foe1");
        let f2 = idx(&s2, "Foe2");
        s2.combatants[f1].set_cell(5, 10, "floor");
        s2.combatants[f2].set_cell(15, 10, "floor");
        s2.rebuild_caches();
        let res = engine::use_ability(
            &mut s2,
            "Caster",
            "hold-person",
            &UseOptions {
                targets: vec!["Foe1".into(), "Foe2".into()],
                slot_level: Some(3),
                ..Default::default()
            },
            &mut FixedRng(5),
            &mut logs,
        );
        if ruleset == "2014" {
            let err = res.expect_err("2014 hold-person rejects >30 ft spread");
            assert!(err.to_string().contains("too far apart"), "{err}");
        } else {
            res.expect("2024 hold-person allows >30 ft spread within 60-ft range");
            assert!(s2.combatants[f1].has_condition(&s2.content, "paralyzed"));
            assert!(s2.combatants[f2].has_condition(&s2.content, "paralyzed"));
        }

        // 3) Target 2 beyond 60-ft caster range must still be rejected in BOTH editions,
        //    even if within 30 ft of Target 1 (max_target_spread_ft does NOT skip caster range).
        let mut s3 = build_state(ruleset);
        let f1 = idx(&s3, "Foe1");
        let f2 = idx(&s3, "Foe2");
        s3.combatants[f1].set_cell(22, 10, "floor"); // 60 ft from [10,10]
        s3.combatants[f2].set_cell(23, 10, "floor"); // 65 ft from [10,10], 5 ft from Foe1
        s3.rebuild_caches();
        let err = engine::use_ability(
            &mut s3,
            "Caster",
            "hold-person",
            &UseOptions {
                targets: vec!["Foe1".into(), "Foe2".into()],
                slot_level: Some(3),
                ..Default::default()
            },
            &mut FixedRng(5),
            &mut logs,
        )
        .expect_err("out-of-caster-range target 2 must be rejected");
        assert!(err.to_string().contains("out of range"), "{ruleset}: {err}");
    }
}

#[test]
fn b5c_03_vampiric_touch_sustain_keeps_upcast_dice() {
    for ruleset in EDITIONS {
        let mut s = build_state(ruleset);
        let caster_idx = idx(&s, "Caster");
        let foe_idx = idx(&s, "Foe1");
        s.combatants[caster_idx].hp = 20;
        let mut logs = Vec::new();

        // Cast at slot 5 (5d6 necrotic): d20=15 (hit AC 10) + 5d6 of 4s = 20 damage, heal 10.
        engine::use_ability(
            &mut s,
            "Caster",
            "vampiric-touch",
            &UseOptions {
                targets: vec!["Foe1".into()],
                slot_level: Some(5),
                ..Default::default()
            },
            &mut SeqRng::new(&[15, 4, 4, 4, 4, 4]),
            &mut logs,
        )
        .expect("slot-5 vampiric-touch resolves");
        assert_eq!(s.combatants[foe_idx].hp, 100, "{ruleset}: 120 - 20");
        assert_eq!(s.combatants[caster_idx].hp, 30, "{ruleset}: 20 + 10");
        assert_eq!(
            s.combatants[caster_idx].resources["spell-slot-5"].current,
            1
        );

        // Advance to Caster's next turn.
        engine::next_turn(&mut s, &mut FixedRng(10), &mut logs).unwrap();
        while s.current_index() != Some(caster_idx) {
            engine::next_turn(&mut s, &mut FixedRng(10), &mut logs).unwrap();
        }

        // Sustain on turn 2: must deal 5d6 (5*4=20), NOT 3d6 (12), and spend zero slots.
        engine::use_ability(
            &mut s,
            "Caster",
            "vampiric-touch",
            &UseOptions {
                targets: vec!["Foe1".into()],
                sustain: true,
                ..Default::default()
            },
            &mut SeqRng::new(&[15, 4, 4, 4, 4, 4]),
            &mut logs,
        )
        .expect("vampiric-touch --sustain resolves");
        assert_eq!(
            s.combatants[foe_idx].hp, 80,
            "{ruleset}: sustain must deal 5d6 (20) -> 80"
        );
        assert_eq!(s.combatants[caster_idx].hp, 40, "{ruleset}: 30 + 10");
        assert_eq!(
            s.combatants[caster_idx].resources["spell-slot-5"].current,
            1
        );
    }
}

#[test]
fn b5c_04_call_lightning_initial_upcast_and_sustain_both_editions() {
    for ruleset in EDITIONS {
        let registry = load(ruleset);
        let ability = registry
            .abilities
            .get("call-lightning")
            .expect("call-lightning");
        assert_eq!(
            ability.manual.as_deref(),
            Some(pack_manual(ruleset, "call-lightning").as_str()),
            "{ruleset}: manual must match tracked SRD pack"
        );

        let mut s = build_state(ruleset);
        let caster_idx = idx(&s, "Caster");
        let f1 = idx(&s, "Foe1");
        let f2 = idx(&s, "Foe2");
        let f5 = idx(&s, "Foe5");
        // Place foes 20 ft south of Caster [10, 10] so the 5-ft bolt does not hit Caster.
        s.combatants[f1].set_cell(10, 14, "floor");
        s.combatants[f2].set_cell(11, 14, "floor");
        s.combatants[f5].set_cell(14, 14, "floor");
        s.rebuild_caches();
        let mut logs = Vec::new();

        // Cast at slot 5 (5d10) centered on Foe1 [10, 11]; Foe5 [14, 11] is 20 ft away (outside 5-ft radius).
        // Foe1 and Foe2 fail DEX save (5), 5d10 of 4s = 20 damage.
        engine::use_ability(
            &mut s,
            "Caster",
            "call-lightning",
            &UseOptions {
                targets: vec!["Foe1".into()],
                slot_level: Some(5),
                ..Default::default()
            },
            &mut FixedRng(4),
            &mut logs,
        )
        .expect("call-lightning slot 5 resolves");
        assert_eq!(s.combatants[f1].hp, 100, "{ruleset}: Foe1 took 5d10 (20)");
        assert_eq!(
            s.combatants[f5].hp, 120,
            "{ruleset}: Foe5 outside 5-ft bolt"
        );
        assert_eq!(
            s.combatants[caster_idx].resources["spell-slot-5"].current,
            1
        );

        // Advance back to Caster's next turn.
        engine::next_turn(&mut s, &mut FixedRng(10), &mut logs).unwrap();
        while s.current_index() != Some(caster_idx) {
            engine::next_turn(&mut s, &mut FixedRng(10), &mut logs).unwrap();
        }

        // Sustain at a new point (Foe5) with 4s -> 5d10 (20) without spending slot.
        engine::use_ability(
            &mut s,
            "Caster",
            "call-lightning",
            &UseOptions {
                targets: vec!["Foe5".into()],
                sustain: true,
                ..Default::default()
            },
            &mut FixedRng(4),
            &mut logs,
        )
        .expect("call-lightning --sustain resolves");
        assert_eq!(
            s.combatants[f5].hp, 100,
            "{ruleset}: sustain bolt must deal 5d10 (20)"
        );
        assert_eq!(
            s.combatants[caster_idx].resources["spell-slot-5"].current,
            1
        );

        // Casting another concentration spell (`bless`) breaks `call-lightning` concentration;
        // subsequent `--sustain` must fail.
        engine::next_turn(&mut s, &mut FixedRng(10), &mut logs).unwrap();
        while s.current_index() != Some(caster_idx) {
            engine::next_turn(&mut s, &mut FixedRng(10), &mut logs).unwrap();
        }
        engine::use_ability(
            &mut s,
            "Caster",
            "bless",
            &UseOptions {
                targets: vec!["Caster".into()],
                material: Some("holy symbol".into()),
                ..Default::default()
            },
            &mut FixedRng(10),
            &mut logs,
        )
        .expect("bless replaces concentration");
        engine::next_turn(&mut s, &mut FixedRng(10), &mut logs).unwrap();
        while s.current_index() != Some(caster_idx) {
            engine::next_turn(&mut s, &mut FixedRng(10), &mut logs).unwrap();
        }
        let err = engine::use_ability(
            &mut s,
            "Caster",
            "call-lightning",
            &UseOptions {
                targets: vec!["Foe5".into()],
                sustain: true,
                ..Default::default()
            },
            &mut FixedRng(5),
            &mut logs,
        )
        .expect_err("broken concentration rejects --sustain");
        assert!(err.to_string().contains("not concentrating"), "{err}");
    }
}

#[test]
fn b5c_05_max_target_spread_ft_content_check_validation() {
    let mut registry = load("2014");
    let invalid_zero = serde_json::from_value(json!({
        "id": "test-spread-zero",
        "name": "Test Spread Zero",
        "activation": "action",
        "range": 60,
        "target": {"type": "creature", "side": "enemy", "count": 2, "max_target_spread_ft": 0},
        "effects": [{"note": "x"}]
    }))
    .unwrap();
    registry.abilities.insert(
        "test-spread-zero".into(),
        invalid_zero,
        ContentSource::new("synthetic-check", None),
    );

    let invalid_zone = serde_json::from_value(json!({
        "id": "test-spread-zone",
        "name": "Test Spread Zone",
        "activation": "action",
        "range": 60,
        "target": {"type": "zone", "max_target_spread_ft": 30},
        "area": {"shape": "sphere", "radius": 10},
        "effects": [{"note": "x"}]
    }))
    .unwrap();
    registry.abilities.insert(
        "test-spread-zone".into(),
        invalid_zone,
        ContentSource::new("synthetic-check", None),
    );

    let invalid_single = serde_json::from_value(json!({
        "id": "test-spread-single",
        "name": "Test Spread Single",
        "activation": "action",
        "range": 60,
        "target": {"type": "creature", "side": "enemy", "count": 1, "max_target_spread_ft": 30},
        "effects": [{"note": "x"}]
    }))
    .unwrap();
    registry.abilities.insert(
        "test-spread-single".into(),
        invalid_single,
        ContentSource::new("synthetic-check", None),
    );

    let report = content::check(&registry);
    let messages: Vec<String> = report.errors().map(|e| e.message.clone()).collect();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("test-spread-zero") && m.contains("must be positive")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("test-spread-zone") && m.contains("target.type = creature")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("test-spread-single") && m.contains("extra_targets_per_level")),
        "{messages:?}"
    );
}

#[test]
fn b5c_06_command_upcast_extra_targets_and_edition_spread() {
    for ruleset in EDITIONS {
        // Slot 1 allows 1 foe, rejects 2.
        let mut s = build_state(ruleset);
        let mut logs = Vec::new();
        let err = engine::use_ability(
            &mut s,
            "Caster",
            "command",
            &UseOptions {
                targets: vec!["Foe1".into(), "Foe2".into()],
                ..Default::default()
            },
            &mut FixedRng(5),
            &mut logs,
        )
        .expect_err("slot-1 command rejects 2 targets");
        assert!(err.to_string().contains("at most 1 creature"), "{err}");

        // Slot 2 rejects duplicate target and rejects 3 targets, succeeds on 2 within 30 ft.
        let err = engine::use_ability(
            &mut s,
            "Caster",
            "command",
            &UseOptions {
                targets: vec!["Foe1".into(), "Foe1".into()],
                slot_level: Some(2),
                ..Default::default()
            },
            &mut FixedRng(5),
            &mut logs,
        )
        .expect_err("command rejects duplicate target");
        assert!(err.to_string().contains("more than once"), "{err}");

        let err = engine::use_ability(
            &mut s,
            "Caster",
            "command",
            &UseOptions {
                targets: vec!["Foe1".into(), "Foe2".into(), "Foe3".into()],
                slot_level: Some(2),
                ..Default::default()
            },
            &mut FixedRng(5),
            &mut logs,
        )
        .expect_err("slot-2 command rejects 3 targets");
        assert!(err.to_string().contains("at most 2 creature"), "{err}");

        engine::use_ability(
            &mut s,
            "Caster",
            "command",
            &UseOptions {
                targets: vec!["Foe1".into(), "Foe2".into()],
                slot_level: Some(2),
                ..Default::default()
            },
            &mut FixedRng(5),
            &mut logs,
        )
        .expect("slot-2 command succeeds on 2 nearby targets");

        // Foe1 at [5, 10] (25 ft west of Caster [10, 10]) and Foe2 at [15, 10] (25 ft east):
        // both <= 60 ft from Caster, 50 ft apart (> 30 ft).
        let mut s2 = build_state(ruleset);
        let f1 = idx(&s2, "Foe1");
        let f2 = idx(&s2, "Foe2");
        s2.combatants[f1].set_cell(5, 10, "floor");
        s2.combatants[f2].set_cell(15, 10, "floor");
        s2.rebuild_caches();
        let res = engine::use_ability(
            &mut s2,
            "Caster",
            "command",
            &UseOptions {
                targets: vec!["Foe1".into(), "Foe2".into()],
                slot_level: Some(2),
                ..Default::default()
            },
            &mut FixedRng(5),
            &mut logs,
        );
        if ruleset == "2014" {
            let err = res.expect_err("2014 command rejects >30 ft spread");
            assert!(err.to_string().contains("too far apart"), "{err}");
        } else {
            res.expect("2024 command allows >30 ft spread within 60-ft range");
        }
    }
}
