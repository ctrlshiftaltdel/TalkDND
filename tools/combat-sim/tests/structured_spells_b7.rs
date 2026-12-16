//! Wave B7 structured spells & everyday combat buff/debuff tests:
//! - `false-life`: `Effect::TempHp`, upcast scaling (2014 `1d4+4` vs 2024 `2d4+4`, +5/slot),
//!   and D&D non-stacking temporary HP rule (`max(current, rolled)`).
//! - `ray-of-frost`: `ray-of-frost-slowed` -10 ft speed reduction & start-of-source-next-turn expiry.
//! - `chill-touch`: `ModifierEffect::Immunity` on `ModifierApplies::HealingReceived` blocking
//!   both spell heals and direct `engine::heal` (including preventing revival from 0 HP), plus
//!   2014 (`start_of_source_next_turn`) vs 2024 (`end_of_source_next_turn`) duration.
//! - `bane`: `ModifierEffect::Penalty` applying `-1d4` to attack rolls and saving throws.
//! - `divine-favor`: condition `on_hit` trigger dealing `+1d4` radiant on weapon hits, crit
//!   doubling to `2d4`, skipping spell attacks, and 2014 concentration vs 2024 non-concentration.

use combat_sim::content::schema::{Ability, AbilityName, Creature, Encounter, Scene};
use combat_sim::content::{self, ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::{seeded_rng, DiceRng};
use combat_sim::engine::{self, AttackOptions, UseOptions};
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
    ContentSource::new("synthetic-b7", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic B7 content should deserialize")
}

fn manifest(ruleset: &str) -> &'static str {
    match ruleset {
        "2014" => RULES_2014,
        "2024" => RULES_2024,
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

fn build_state(ruleset: &str) -> EncounterState {
    let mut registry = load(ruleset);
    let scene: Scene = from_value(json!({
        "id": "b7-grid",
        "name": "B7 Arena",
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

    let caster: Creature = from_value(json!({
        "id": "b7-caster",
        "name": "Aria",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 14,
        "hp": 40,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 3,
        "abilities": {"str": 16, "dex": 12, "con": 14, "int": 18, "wis": 16, "cha": 14},
        "spellcasting": {"ability": "int", "dc": 15, "attack": 7},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"},
            "spell-slot-2": {"max": 3, "recharge": "long"},
            "spell-slot-3": {"max": 2, "recharge": "long"}
        },
        "attacks": [
            {
                "id": "longsword",
                "name": "Longsword",
                "to_hit": 6,
                "kind": "melee",
                "reach": 5,
                "damage": [{"dice": "1d8+3", "type": "slashing"}]
            }
        ],
        "actions": [
            {"ref": "false-life"},
            {"ref": "ray-of-frost"},
            {"ref": "chill-touch"},
            {"ref": "bane"},
            {"ref": "divine-favor"},
            {"ref": "cure-wounds"},
            {"ref": "bless"},
            {"ref": "fire-bolt"},
            {"ref": "sacred-flame"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let target: Creature = from_value(json!({
        "id": "b7-target",
        "name": "Ogre",
        "kind": "npc",
        "side": "enemy",
        "ac": 12,
        "hp": 60,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "abilities": {"str": 16, "dex": 10, "con": 14, "int": 8, "wis": 14, "cha": 8},
        "spellcasting": {"ability": "wis", "dc": 12, "attack": 4},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"}
        },
        "attacks": [
            {
                "id": "greatclub",
                "name": "Greatclub",
                "to_hit": 5,
                "kind": "melee",
                "reach": 5,
                "damage": [{"dice": "2d8+3", "type": "bludgeoning"}]
            }
        ],
        "actions": [
            {"ref": "cure-wounds"}
        ]
    }));
    registry
        .creatures
        .insert(target.id.clone(), target, source());

    let encounter: Encounter = from_value(json!({
        "id": "b7-enc",
        "name": "B7 Encounter",
        "scene": "b7-grid",
        "members": [
            {"creature": "b7-caster", "name": "Aria", "pos": [5, 5]},
            {"creature": "b7-target", "name": "Ogre", "pos": [6, 5]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b7-enc".to_string(),
            party_zone: Some("floor".to_string()),
            party: Vec::new(),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("create B7 state");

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

fn advance_to(state: &mut EncounterState, target_name: &str) {
    let mut rng = FixedRng(10);
    let mut log = Vec::new();
    for _ in 0..8 {
        engine::next_turn(state, &mut rng, &mut log).expect("advance turn");
        if state.current().map(|c| c.name.as_str()) == Some(target_name) {
            return;
        }
    }
    panic!("did not reach {target_name}'s turn");
}

#[test]
fn b7_false_life_base_upcast_and_non_stacking_both_editions() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let aria = idx(&state, "Aria");

        // 1. Level-1 cast with FixedRng(3):
        // 2014 = 1d4+4 -> 3+4 = 7
        // 2024 = 2d4+4 -> 3+3+4 = 10
        let expected_l1 = if ruleset == "2014" { 7 } else { 10 };
        let mut rng = FixedRng(3);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Aria",
            "false-life",
            &UseOptions {
                material: Some("drop of alcohol".into()),
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("cast false-life at level 1");
        assert_eq!(
            state.combatants[aria].temp_hp, expected_l1,
            "{ruleset}: L1 false-life temp_hp"
        );
        assert!(
            log.iter()
                .any(|line| line.contains(&format!("gains {expected_l1} temporary HP"))),
            "{ruleset}: expected gain log, got {log:?}"
        );

        // Advance to Aria's next turn (respects 2024 one-spell-slot-per-turn rule).
        advance_to(&mut state, "Aria");

        // 2. Upcast at slot level 3 with FixedRng(3):
        // 2014 = 1d4+14 -> 17; 2024 = 2d4+14 -> 20 (replaces lower temp HP).
        let expected_l3 = if ruleset == "2014" { 17 } else { 20 };
        let mut rng = FixedRng(3);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Aria",
            "false-life",
            &UseOptions {
                slot_level: Some(3),
                material: Some("drop of alcohol".into()),
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("upcast false-life at level 3");
        assert_eq!(
            state.combatants[aria].temp_hp, expected_l3,
            "{ruleset}: L3 upcast false-life should replace lower temp HP"
        );
        assert!(
            log.iter().any(|line| line.contains("replaced")),
            "{ruleset}: expected replaced log, got {log:?}"
        );

        // 3. Cast again at level 1 with FixedRng(1) -> 5 (2014) or 6 (2024):
        // Non-stacking rule must keep the higher existing temp HP (17 / 20).
        advance_to(&mut state, "Aria");
        let mut rng = FixedRng(1);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Aria",
            "false-life",
            &UseOptions {
                material: Some("drop of alcohol".into()),
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("recast false-life with lower roll");
        assert_eq!(
            state.combatants[aria].temp_hp, expected_l3,
            "{ruleset}: lower temp HP roll must keep existing higher temp HP"
        );
        assert!(
            log.iter().any(|line| line.contains("keeps")),
            "{ruleset}: expected keeps log, got {log:?}"
        );
    }
}

#[test]
fn b7_temp_hp_check_rejects_invalid_dice_expression() {
    let mut registry = load("2024");
    let bad: Ability = from_value(json!({
        "id": "bad-temp-hp",
        "name": "Bad Temp HP",
        "activation": "action",
        "target": {"type": "self"},
        "effects": [{"temp_hp": {"dice": "1d4+??", "to": "self"}}]
    }));
    registry.abilities.insert(bad.id.clone(), bad, source());
    let report = content::check(&registry);
    let errors: Vec<_> = report.errors().collect();
    assert!(
        errors.iter().any(|e| e.message.contains("temp_hp dice")),
        "expected temp_hp dice validation error, got {errors:?}"
    );
}

#[test]
fn b7_ray_of_frost_reduces_speed_by_10_until_start_of_source_next_turn() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let ogre = idx(&state, "Ogre");
        // Place Ogre at 15 ft (3 cells away) so ranged spell attack has no melee-hostile disadvantage.
        state.combatants[ogre].set_cell(8, 5, "floor".to_string());

        // Cast ray-of-frost with FixedRng(15) -> hits AC 12.
        let mut rng = FixedRng(15);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Aria",
            "ray-of-frost",
            &UseOptions {
                targets: vec!["Ogre".into()],
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("cast ray-of-frost");

        assert!(
            state.combatants[ogre].has_condition(&state.content, "ray-of-frost-slowed"),
            "{ruleset}: Ogre should have ray-of-frost-slowed"
        );

        // Advance to Ogre's turn: speed_left should be 20 (30 - 10)!
        let mut rng = FixedRng(10);
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("advance to Ogre");
        assert_eq!(state.current().map(|c| c.name.as_str()), Some("Ogre"));
        assert_eq!(
            state.combatants[ogre].speed_left, 20,
            "{ruleset}: Ogre speed_left should drop from 30 to 20 on its turn"
        );

        // Advance to start of Aria's next turn: slowed condition expires!
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("advance back to Aria");
        assert_eq!(state.current().map(|c| c.name.as_str()), Some("Aria"));
        assert!(
            !state.combatants[ogre].has_condition(&state.content, "ray-of-frost-slowed"),
            "{ruleset}: ray-of-frost-slowed should expire at start of Aria's next turn"
        );

        // Advance to Ogre's next turn: speed_left is restored to 30!
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("advance to Ogre again");
        assert_eq!(
            state.combatants[ogre].speed_left, 30,
            "{ruleset}: Ogre speed_left should return to 30 after expiry"
        );
    }
}

#[test]
fn b7_chill_touch_blocks_healing_and_respects_edition_duration() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let ogre = idx(&state, "Ogre");
        // In 2014 chill-touch is ranged (120 ft); in 2024 it is melee (5 ft).
        if ruleset == "2014" {
            state.combatants[ogre].set_cell(8, 5, "floor".to_string());
        }

        // Cast chill-touch and hit Ogre.
        let mut rng = FixedRng(15);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Aria",
            "chill-touch",
            &UseOptions {
                targets: vec!["Ogre".into()],
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("cast chill-touch");
        assert!(
            state.combatants[ogre].has_condition(&state.content, "chill-touch-no-heal"),
            "{ruleset}: Ogre should have chill-touch-no-heal"
        );

        // Verify spell heal (Ogre casting cure-wounds on self while wounded) is blocked!
        let ogre_hp_damaged = state.combatants[ogre].hp;
        let mut rng = FixedRng(4);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Ogre",
            "cure-wounds",
            &UseOptions {
                targets: vec!["Ogre".into()],
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("Ogre casts cure-wounds on self while chill-touched");
        assert_eq!(
            state.combatants[ogre].hp, ogre_hp_damaged,
            "{ruleset}: spell heal must be blocked while chill-touch-no-heal is active"
        );
        assert!(
            log.iter().any(|l| l.contains("Ogre cannot regain HP")),
            "{ruleset}: expected cannot regain HP log on spell heal, got {log:?}"
        );

        // Drop Ogre to 0 HP (knocked out) and verify direct engine::heal is blocked
        // and does NOT revive from 0 HP.
        state.combatants[ogre].hp = 0;
        state.combatants[ogre].knocked_out = true;
        let mut rng = FixedRng(4);
        let mut log = Vec::new();
        engine::heal(&mut state, "Ogre", "2d8+4", None, &mut rng, &mut log)
            .expect("direct heal on chill-touched target");
        assert_eq!(
            state.combatants[ogre].hp, 0,
            "{ruleset}: direct heal must be blocked while chill-touch-no-heal is active"
        );
        assert!(
            state.combatants[ogre].knocked_out,
            "{ruleset}: blocked direct heal must not revive from 0 HP"
        );
        assert!(
            log.iter().any(|l| l.contains("Ogre cannot regain HP")),
            "{ruleset}: expected cannot regain HP log on direct heal, got {log:?}"
        );

        // Restore Ogre to 20 HP and check expiry timing across turns.
        state.combatants[ogre].hp = 20;
        state.combatants[ogre].knocked_out = false;
        let mut rng = FixedRng(10);
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("advance to Ogre");
        assert!(
            state.combatants[ogre].has_condition(&state.content, "chill-touch-no-heal"),
            "{ruleset}: still active on Ogre's turn"
        );

        engine::next_turn(&mut state, &mut rng, &mut log).expect("advance to Aria's next turn");
        assert_eq!(state.current().map(|c| c.name.as_str()), Some("Aria"));
        if ruleset == "2014" {
            assert!(
                !state.combatants[ogre].has_condition(&state.content, "chill-touch-no-heal"),
                "2014: chill-touch-no-heal must expire at start of Aria's next turn"
            );
            let mut heal_rng = FixedRng(4);
            let mut heal_log = Vec::new();
            engine::heal(
                &mut state,
                "Ogre",
                "1d8",
                None,
                &mut heal_rng,
                &mut heal_log,
            )
            .expect("heal after 2014 expiry");
            assert_eq!(state.combatants[ogre].hp, 24);
        } else {
            assert!(
                state.combatants[ogre].has_condition(&state.content, "chill-touch-no-heal"),
                "2024: chill-touch-no-heal must remain active during Aria's next turn"
            );
            // Advance past end of Aria's next turn -> now expires!
            engine::next_turn(&mut state, &mut rng, &mut log)
                .expect("advance past Aria's next turn");
            assert!(
                !state.combatants[ogre].has_condition(&state.content, "chill-touch-no-heal"),
                "2024: chill-touch-no-heal must expire at end of Aria's next turn"
            );
            let mut heal_rng = FixedRng(4);
            let mut heal_log = Vec::new();
            engine::heal(
                &mut state,
                "Ogre",
                "1d8",
                None,
                &mut heal_rng,
                &mut heal_log,
            )
            .expect("heal after 2024 expiry");
            assert_eq!(state.combatants[ogre].hp, 24);
        }
    }
}

#[test]
fn b7_bane_applies_minus_1d4_penalty_to_attacks_and_saves() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let aria = idx(&state, "Aria");
        let ogre = idx(&state, "Ogre");

        let baseline_fail_chance =
            engine::save_fail_chance(&state, ogre, AbilityName::Dex, 15, false, Some(aria));

        // Cast bane on Ogre; FixedRng(5) -> CHA save 5 - 1 = 4 vs DC 15 FAIL.
        let mut rng = FixedRng(5);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Aria",
            "bane",
            &UseOptions {
                targets: vec!["Ogre".into()],
                material: Some("drop of blood".into()),
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("cast bane");
        assert!(
            state.combatants[ogre].has_condition(&state.content, "baned"),
            "{ruleset}: Ogre should be baned"
        );

        // Save fail chance forecast should increase because of the -1d4 penalty.
        let baned_fail_chance =
            engine::save_fail_chance(&state, ogre, AbilityName::Dex, 15, false, Some(aria));
        assert!(
            baned_fail_chance > baseline_fail_chance,
            "{ruleset}: baned save_fail_chance ({baned_fail_chance}) should exceed baseline ({baseline_fail_chance})"
        );

        // 1. Save roll: Sacred Flame (DEX save DC 15). Ogre has +0 DEX save.
        // Roll sequence: first roll is 1d4 penalty (3), second is d20 (16) -> 16 + 0 - 3 = 13 < 15 FAIL!
        // (Without baned, 16 >= 15 would have passed.)
        state.combatants[aria].action_used = false;
        let hp_before = state.combatants[ogre].hp;
        let mut rng = SeqRng::new(&[3, 16, 4, 4]);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Aria",
            "sacred-flame",
            &UseOptions {
                targets: vec!["Ogre".into()],
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("cast sacred-flame against baned Ogre");
        assert!(
            state.combatants[ogre].hp < hp_before,
            "{ruleset}: baned Ogre should fail DC 15 DEX save on d20=16 with -3 penalty; log={log:?}"
        );
        assert!(
            log.iter().any(|l| l.contains("-1d4(3)[baned]")),
            "{ruleset}: save log should display negative penalty term, got {log:?}"
        );

        // 2. Attack roll: Ogre attacks Aria (AC 14) with Greatclub (+5 to hit).
        // Roll sequence: first roll is 1d4 penalty (3), second is d20 (10) -> 10 + 5 - 3 = 12 < 14 MISS!
        // (Without baned, 10 + 5 = 15 >= 14 would have hit.)
        let aria_hp_before = state.combatants[aria].hp;
        let mut rng = SeqRng::new(&[3, 10]);
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Ogre",
            "Aria",
            "greatclub",
            &AttackOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("baned Ogre attacks Aria");
        assert_eq!(
            state.combatants[aria].hp, aria_hp_before,
            "{ruleset}: baned Ogre should miss AC 14 on d20=10 (+5 - 3 = 12); log={log:?}"
        );
        assert!(
            log.iter().any(|l| l.contains("-1d4(3)[baned]")),
            "{ruleset}: attack log should display negative penalty term, got {log:?}"
        );
    }
}

#[test]
fn b7_divine_favor_weapon_hit_crit_spell_exclusion_and_edition_concentration() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let aria = idx(&state, "Aria");
        let ogre = idx(&state, "Ogre");

        // Cast divine-favor (bonus action).
        let mut rng = FixedRng(10);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Aria",
            "divine-favor",
            &UseOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("cast divine-favor");

        assert!(
            state.combatants[aria].has_condition(&state.content, "divine-favor"),
            "{ruleset}: Aria should have divine-favor condition"
        );
        if ruleset == "2014" {
            assert!(
                state.concentration.contains_key("Aria"),
                "2014: divine-favor must require concentration"
            );
        } else {
            assert!(
                !state.concentration.contains_key("Aria"),
                "2024: divine-favor must NOT require concentration"
            );
        }

        // 1. Normal weapon hit: Longsword (1d8+3 slashing) + Divine Favor (1d4 radiant).
        // SeqRng: d20=15 (hit), 1d8=5 -> 8 slashing, 1d4=3 -> 3 radiant; total 11 damage.
        let hp_before = state.combatants[ogre].hp;
        let mut rng = SeqRng::new(&[15, 5, 3]);
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Aria",
            "Ogre",
            "longsword",
            &AttackOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("normal longsword hit with divine-favor");
        assert_eq!(
            hp_before - state.combatants[ogre].hp,
            11,
            "{ruleset}: expected 8 slashing + 3 radiant = 11 damage; log={log:?}"
        );
        assert!(
            log.iter().any(|l| l.contains("radiant")),
            "{ruleset}: expected radiant damage log, got {log:?}"
        );

        // 2. Critical weapon hit (nat 20): Longsword (2d8+3 slashing) + Divine Favor (2d4 radiant).
        // SeqRng: d20=20 (crit), 2d8=[4,4]+3=11 slashing, 2d4=[3,3]=6 radiant; total 17 damage.
        state.combatants[aria].action_used = false;
        let hp_before = state.combatants[ogre].hp;
        let mut rng = SeqRng::new(&[20, 4, 4, 3, 3]);
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Aria",
            "Ogre",
            "longsword",
            &AttackOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("crit longsword hit with divine-favor");
        assert_eq!(
            hp_before - state.combatants[ogre].hp,
            17,
            "{ruleset}: expected 11 slashing + 6 radiant (crit doubled) = 17 damage; log={log:?}"
        );

        // 3. Spell attack (fire-bolt): must NOT trigger divine-favor (no radiant damage).
        state.combatants[ogre].set_cell(8, 5, "floor".to_string());
        state.combatants[aria].action_used = false;
        let hp_before = state.combatants[ogre].hp;
        // Level 5 caster -> fire-bolt deals 2d10 fire. SeqRng: d20=15, 2d10=[5,5]=10 fire.
        let mut rng = SeqRng::new(&[15, 5, 5]);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Aria",
            "fire-bolt",
            &UseOptions {
                targets: vec!["Ogre".into()],
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("cast fire-bolt with divine-favor active");
        assert_eq!(
            hp_before - state.combatants[ogre].hp,
            10,
            "{ruleset}: spell attack must NOT trigger divine-favor radiant damage; log={log:?}"
        );
        assert!(
            !log.iter().any(|l| l.contains("radiant")),
            "{ruleset}: fire-bolt must not log radiant damage, got {log:?}"
        );

        // 4. Edition concentration check: advance to Aria's next turn, then cast Bless (concentration).
        // Drops divine-favor in 2014 but keeps divine-favor in 2024!
        advance_to(&mut state, "Aria");
        let mut rng = FixedRng(10);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Aria",
            "bless",
            &UseOptions {
                targets: vec!["Aria".into()],
                material: Some("holy water".into()),
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("cast bless while divine-favor active");
        if ruleset == "2014" {
            assert!(
                !state.combatants[aria].has_condition(&state.content, "divine-favor"),
                "2014: casting another concentration spell must end divine-favor"
            );
        } else {
            assert!(
                state.combatants[aria].has_condition(&state.content, "divine-favor"),
                "2024: non-concentration divine-favor must survive casting Bless"
            );
        }
    }
}
