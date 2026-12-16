//! Wave B6 contract tests (`magic-missile` upcast, `scorching-ray`, `eldritch-blast`,
//! `acid-arrow`, `shocking-grasp` start-of-target-next-turn expiry, and `spells.yaml`
//! deduplication) across 2014 (SRD 5.1) and 2024 (SRD 5.2.1).

use std::collections::{BTreeSet, VecDeque};
use std::fs;

use combat_sim::content::{
    self,
    schema::{Ability, Creature, DurationUntil, Encounter, Scene},
    ContentRegistry, ContentSource, ContentSources, Severity,
};
use combat_sim::dice::DiceRng;
use combat_sim::engine::{self, UseOptions};
use combat_sim::state::{ActiveDuration, EncounterState, NewEncounter};
use serde_json::json;

const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);

#[derive(Debug, Default)]
struct ScriptedRng {
    rolls: VecDeque<u32>,
    fallback: u32,
}

impl ScriptedRng {
    fn with_rolls(rolls: &[u32], fallback: u32) -> Self {
        Self {
            rolls: rolls.iter().copied().collect(),
            fallback,
        }
    }
}

impl DiceRng for ScriptedRng {
    fn roll_die(&mut self, _sides: u32) -> u32 {
        self.rolls.pop_front().unwrap_or(self.fallback)
    }
}

fn source() -> ContentSource {
    ContentSource::new("synthetic-b6", None)
}

fn load_edition(manifest: &str) -> ContentRegistry {
    ContentSources {
        campaign: Some(manifest.into()),
        ..ContentSources::default()
    }
    .load()
    .expect("edition registry loads")
}

fn make_caster(id: &str, name: &str, level: i32, actions: &[&str]) -> Creature {
    serde_json::from_value(json!({
        "id": id,
        "name": name,
        "kind": "pc",
        "side": "party",
        "level": level,
        "hp": 120,
        "ac": 15,
        "abilities": {"str": 10, "dex": 14, "con": 14, "int": 18, "wis": 14, "cha": 18},
        "spellcasting": {"ability": "int", "attack": 8, "dc": 16},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"},
            "spell-slot-2": {"max": 3, "recharge": "long"},
            "spell-slot-3": {"max": 3, "recharge": "long"},
            "spell-slot-4": {"max": 2, "recharge": "long"},
            "spell-slot-5": {"max": 2, "recharge": "long"}
        },
        "actions": actions.iter().map(|a| json!({"ref": a})).collect::<Vec<_>>()
    }))
    .expect("caster creature")
}

fn make_enemy(id: &str, name: &str, hp: i32, ac: i32, reactions: &[&str]) -> Creature {
    serde_json::from_value(json!({
        "id": id,
        "name": name,
        "kind": "monster",
        "side": "enemy",
        "hp": hp,
        "ac": ac,
        "abilities": {"str": 10, "dex": 12, "con": 12, "int": 12, "wis": 10, "cha": 10},
        "resources": {
            "spell-slot-1": {"max": 2, "recharge": "long"}
        },
        "actions": reactions.iter().map(|r| json!({"ref": r})).collect::<Vec<_>>()
    }))
    .expect("enemy creature")
}

fn build_state(
    manifest: &str,
    caster: Creature,
    enemies: Vec<(Creature, i32, i32)>,
) -> EncounterState {
    let mut registry = load_edition(manifest);
    let rows: Vec<String> = (0..12).map(|_| ".".repeat(30)).collect();
    let scene: Scene = serde_json::from_value(json!({
        "id": "b6-arena",
        "name": "B6 Arena",
        "mode": "grid",
        "light": "bright",
        "zones": [{"id": "floor"}],
        "grid": {"cell": 5, "legend": {".": {}}, "rows": rows}
    }))
    .expect("scene");
    registry.scenes.insert(scene.id.clone(), scene, source());

    let caster_id = caster.id.clone();
    let caster_name = caster.display_name().to_string();
    registry
        .creatures
        .insert(caster_id.clone(), caster, source());

    let mut members = Vec::new();
    let mut enemy_positions = Vec::new();
    for (enemy, x, y) in enemies {
        let id = enemy.id.clone();
        let name = enemy.display_name().to_string();
        registry.creatures.insert(id.clone(), enemy, source());
        members.push(json!({"creature": id, "zone": "floor"}));
        enemy_positions.push((name, x, y));
    }

    let encounter: Encounter = serde_json::from_value(json!({
        "id": "b6-test",
        "name": "B6 Test",
        "scene": "b6-arena",
        "party_zone": "floor",
        "members": members
    }))
    .expect("encounter");
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b6-test".to_string(),
            party_zone: Some("floor".to_string()),
            party: vec![caster_id],
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("state");

    let caster_idx = state.find_index(&caster_name).unwrap();
    state.combatants[caster_idx].set_cell(2, 2, "floor");
    let mut overrides = vec![(caster_idx, 30)];
    for (i, (name, x, y)) in enemy_positions.iter().enumerate() {
        let idx = state.find_index(name).unwrap();
        state.combatants[idx].set_cell(*x, *y, "floor");
        overrides.push((idx, 20 - i as i32));
    }
    state.rebuild_caches();

    let mut rng = ScriptedRng::with_rolls(&[], 10);
    let mut log = Vec::new();
    engine::init(&mut state, &overrides, &mut rng, &mut log).expect("init");
    state
}

fn combatant_hp(state: &EncounterState, name: &str) -> i32 {
    let idx = state.find_index(name).expect("combatant");
    state.combatants[idx].hp
}

fn combatant_slot(state: &EncounterState, name: &str, slot: &str) -> i32 {
    let idx = state.find_index(name).expect("combatant");
    state.combatants[idx]
        .resources
        .get(slot)
        .map(|r| r.current)
        .unwrap_or(0)
}

fn reset_action(state: &mut EncounterState, name: &str) {
    let mut rng = ScriptedRng::with_rolls(&[], 10);
    let mut log = Vec::new();
    let total = state.combatants.len().max(1);
    for _ in 0..=total {
        engine::next_turn(state, &mut rng, &mut log).expect("next_turn");
        if state.current_mut().is_some_and(|c| c.name == name) {
            return;
        }
    }
    panic!("could not advance turn back to {name}");
}

#[test]
fn b6_01_magic_missile_base_and_upcast_single_and_split() {
    for (edition, manifest) in [("2014", RULES_2014), ("2024", RULES_2024)] {
        let mut state = build_state(
            manifest,
            make_caster("wiz", "Wizard", 5, &["magic-missile"]),
            vec![
                (make_enemy("orc-a", "Orc A", 100, 13, &[]), 6, 2),
                (make_enemy("orc-b", "Orc B", 100, 13, &[]), 6, 4),
            ],
        );

        // Invalid target count (2 targets on base 3-dart cast) fails closed with no slot spent.
        let mut rng = ScriptedRng::with_rolls(&[], 3);
        let mut log = Vec::new();
        let err = engine::use_ability(
            &mut state,
            "Wizard",
            "magic-missile",
            &UseOptions {
                targets: vec!["Orc A".into(), "Orc B".into()],
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect_err("2 targets for 3 darts must fail");
        assert!(
            err.to_string().contains("3 entries"),
            "{edition}: unexpected err: {err}"
        );
        assert_eq!(combatant_slot(&state, "Wizard", "spell-slot-1"), 4);

        // Base slot 1: 3 darts to single target (each 3+1 = 4 -> 12 damage).
        let mut rng = ScriptedRng::with_rolls(&[3, 3, 3], 1);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Wizard",
            "magic-missile",
            &UseOptions {
                targets: vec!["Orc A".into()],
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("base magic missile");
        assert_eq!(combatant_hp(&state, "Orc A"), 88, "{edition}: 3 darts = 12");
        assert_eq!(combatant_slot(&state, "Wizard", "spell-slot-1"), 3);

        reset_action(&mut state, "Wizard");

        // Upcast slot 3: 5 darts to single target (each 2+1 = 3 -> 15 damage).
        let mut rng = ScriptedRng::with_rolls(&[2, 2, 2, 2, 2], 1);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Wizard",
            "magic-missile",
            &UseOptions {
                targets: vec!["Orc A".into()],
                slot_level: Some(3),
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("upcast slot 3 single target");
        assert_eq!(combatant_hp(&state, "Orc A"), 73, "{edition}: 5 darts = 15");
        assert_eq!(combatant_slot(&state, "Wizard", "spell-slot-3"), 2);

        reset_action(&mut state, "Wizard");

        // Invalid target count (4 targets on slot 3 5-dart cast) fails closed.
        let mut rng = ScriptedRng::with_rolls(&[], 2);
        let mut log = Vec::new();
        let err = engine::use_ability(
            &mut state,
            "Wizard",
            "magic-missile",
            &UseOptions {
                targets: vec![
                    "Orc A".into(),
                    "Orc A".into(),
                    "Orc B".into(),
                    "Orc B".into(),
                ],
                slot_level: Some(3),
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect_err("4 targets for 5 darts must fail");
        assert!(
            err.to_string().contains("5 entries"),
            "{edition}: unexpected err: {err}"
        );
        assert_eq!(combatant_slot(&state, "Wizard", "spell-slot-3"), 2);

        // Upcast slot 3 split: 2 darts on Orc A, 3 darts on Orc B (each 4+1 = 5).
        let mut rng = ScriptedRng::with_rolls(&[4, 4, 4, 4, 4], 1);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Wizard",
            "magic-missile",
            &UseOptions {
                targets: vec![
                    "Orc A".into(),
                    "Orc A".into(),
                    "Orc B".into(),
                    "Orc B".into(),
                    "Orc B".into(),
                ],
                slot_level: Some(3),
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("upcast slot 3 split");
        assert_eq!(combatant_hp(&state, "Orc A"), 63, "{edition}: 2 darts = 10");
        assert_eq!(combatant_hp(&state, "Orc B"), 85, "{edition}: 3 darts = 15");

        // Pact Magic slot override (spell-slot-3 on magic-missile) fires 5 darts without --slot.
        let pact_caster: Creature = serde_json::from_value(json!({
            "id": "lock",
            "name": "Warlock",
            "kind": "pc",
            "side": "party",
            "level": 5,
            "hp": 60,
            "ac": 14,
            "abilities": {"str": 10, "dex": 14, "con": 14, "int": 10, "wis": 10, "cha": 18},
            "spellcasting": {"ability": "cha", "attack": 7, "dc": 15},
            "resources": {
                "spell-slot-3": {"max": 2, "recharge": "short"}
            },
            "actions": [
                {"ref": "magic-missile", "cost": {"resource": "spell-slot-3", "amount": 1}}
            ]
        }))
        .expect("pact caster");
        let mut pact_state = build_state(
            manifest,
            pact_caster,
            vec![(make_enemy("ogre", "Ogre", 100, 11, &[]), 6, 2)],
        );
        let mut rng = ScriptedRng::with_rolls(&[3, 3, 3, 3, 3], 1);
        let mut log = Vec::new();
        engine::use_ability(
            &mut pact_state,
            "Warlock",
            "magic-missile",
            &UseOptions {
                targets: vec!["Ogre".into()],
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("pact magic missile");
        assert_eq!(
            combatant_hp(&pact_state, "Ogre"),
            80,
            "{edition}: pact slot 3 = 5 darts x 4 = 20 damage"
        );
    }
}

#[test]
fn b6_02_magic_missile_upcast_shield_reaction_once_per_unique_target() {
    for (edition, manifest) in [("2014", RULES_2014), ("2024", RULES_2024)] {
        let mut state = build_state(
            manifest,
            make_caster("wiz", "Wizard", 5, &["magic-missile"]),
            vec![
                (make_enemy("mage", "Enemy Mage", 50, 12, &["shield"]), 6, 2),
                (make_enemy("guard", "Guard", 50, 14, &[]), 6, 4),
            ],
        );

        let mut rng = ScriptedRng::with_rolls(&[4, 4, 4, 4, 4], 4);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Wizard",
            "magic-missile",
            &UseOptions {
                targets: vec![
                    "Enemy Mage".into(),
                    "Enemy Mage".into(),
                    "Guard".into(),
                    "Guard".into(),
                    "Guard".into(),
                ],
                slot_level: Some(3),
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("upcast magic missile vs shield");

        // Enemy Mage auto-uses Shield once, negating both darts aimed at it.
        assert_eq!(
            combatant_hp(&state, "Enemy Mage"),
            50,
            "{edition}: Shield blocks all darts on Enemy Mage"
        );
        assert_eq!(
            combatant_slot(&state, "Enemy Mage", "spell-slot-1"),
            1,
            "{edition}: Shield spent once"
        );
        // Guard still takes its 3 darts (3 * (4+1) = 15).
        assert_eq!(
            combatant_hp(&state, "Guard"),
            35,
            "{edition}: Guard takes 3 darts"
        );
    }
}

#[test]
fn b6_03_scorching_ray_base_upcast_split_invalid_and_mid_salvo_death() {
    for (edition, manifest) in [("2014", RULES_2014), ("2024", RULES_2024)] {
        let mut state = build_state(
            manifest,
            make_caster("wiz", "Wizard", 7, &["scorching-ray"]),
            vec![
                (make_enemy("orc-a", "Orc A", 100, 15, &[]), 6, 2),
                (make_enemy("orc-b", "Orc B", 100, 15, &[]), 6, 4),
                (make_enemy("gob", "Goblin", 5, 10, &[]), 6, 6),
            ],
        );

        // Invalid target count (2 targets on base 3-ray cast) fails closed.
        let mut rng = ScriptedRng::with_rolls(&[], 15);
        let mut log = Vec::new();
        let err = engine::use_ability(
            &mut state,
            "Wizard",
            "scorching-ray",
            &UseOptions {
                targets: vec!["Orc A".into(), "Orc B".into()],
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect_err("2 targets on 3-ray cast must fail");
        assert!(err.to_string().contains("3 entries"), "{edition}: {err}");
        assert_eq!(combatant_slot(&state, "Wizard", "spell-slot-2"), 3);

        // Base slot 2 -> 3 rays against Orc A:
        // Ray 1: d20=10 (+8=18 >= 15 hit), 2d6 = 3+4 = 7
        // Ray 2: d20=2 (+8=10 < 15 miss)
        // Ray 3: d20=12 (+8=20 >= 15 hit), 2d6 = 5+5 = 10
        let mut rng = ScriptedRng::with_rolls(&[10, 3, 4, 2, 12, 5, 5], 1);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Wizard",
            "scorching-ray",
            &UseOptions {
                targets: vec!["Orc A".into()],
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("base scorching ray");
        assert_eq!(combatant_hp(&state, "Orc A"), 83, "{edition}: 7+10=17");
        assert_eq!(combatant_slot(&state, "Wizard", "spell-slot-2"), 2);

        reset_action(&mut state, "Wizard");

        // Upcast slot 4 -> 5 rays split across [Goblin, Goblin, Orc A, Orc B, Orc B]:
        // Ray 1 hits Goblin (d20=15, 2d6=4+4=8 -> kills 5 HP Goblin!)
        // Ray 2 targets dead Goblin -> skipped cleanly with log
        // Ray 3 hits Orc A (d20=15, 2d6=3+3=6)
        // Ray 4 hits Orc B (d20=15, 2d6=2+3=5)
        // Ray 5 hits Orc B (d20=15, 2d6=4+2=6)
        let mut rng = ScriptedRng::with_rolls(&[15, 4, 4, 15, 3, 3, 15, 2, 3, 15, 4, 2], 1);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Wizard",
            "scorching-ray",
            &UseOptions {
                targets: vec![
                    "Goblin".into(),
                    "Goblin".into(),
                    "Orc A".into(),
                    "Orc B".into(),
                    "Orc B".into(),
                ],
                slot_level: Some(4),
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("upcast scorching ray with mid-salvo death");
        assert_eq!(combatant_hp(&state, "Goblin"), 0);
        assert_eq!(combatant_hp(&state, "Orc A"), 77, "{edition}: 83-6=77");
        assert_eq!(combatant_hp(&state, "Orc B"), 89, "{edition}: 100-5-6=89");
        assert!(
            log.iter().any(|l| l.contains("is already down")),
            "{edition}: expected mid-salvo death log, got: {log:?}"
        );
    }
}

#[test]
fn b6_04_eldritch_blast_cantrip_scaling_levels_1_5_11_17_and_split() {
    for (edition, manifest) in [("2014", RULES_2014), ("2024", RULES_2024)] {
        for (level, expected_beams) in [(1, 1usize), (5, 2), (11, 3), (17, 4)] {
            let mut state = build_state(
                manifest,
                make_caster("lock", "Warlock", level, &["eldritch-blast"]),
                vec![
                    (make_enemy("dummy-a", "Dummy A", 200, 12, &[]), 6, 2),
                    (make_enemy("dummy-b", "Dummy B", 200, 12, &[]), 6, 4),
                ],
            );

            // Single target receives all `expected_beams` attacks (each d20=15 hit, 1d10=6).
            let mut rolls = Vec::new();
            for _ in 0..expected_beams {
                rolls.push(15);
                rolls.push(6);
            }
            let mut rng = ScriptedRng::with_rolls(&rolls, 1);
            let mut log = Vec::new();
            engine::use_ability(
                &mut state,
                "Warlock",
                "eldritch-blast",
                &UseOptions {
                    targets: vec!["Dummy A".into()],
                    ..Default::default()
                },
                &mut rng,
                &mut log,
            )
            .expect("single-target eldritch blast");
            assert_eq!(
                combatant_hp(&state, "Dummy A"),
                200 - (expected_beams as i32 * 6),
                "{edition} level {level}: expected {expected_beams} beams"
            );

            // Split targets: pass exact beam count (1 on Dummy A, rest on Dummy B) when > 1.
            if expected_beams > 1 {
                reset_action(&mut state, "Warlock");
                let mut split_targets = vec!["Dummy A".to_string()];
                split_targets.resize(expected_beams, "Dummy B".to_string());
                let mut rng = ScriptedRng::with_rolls(&rolls, 1);
                let mut log = Vec::new();
                engine::use_ability(
                    &mut state,
                    "Warlock",
                    "eldritch-blast",
                    &UseOptions {
                        targets: split_targets,
                        ..Default::default()
                    },
                    &mut rng,
                    &mut log,
                )
                .expect("split eldritch blast");
                assert_eq!(
                    combatant_hp(&state, "Dummy B"),
                    200 - ((expected_beams as i32 - 1) * 6),
                    "{edition} level {level}: split beams on Dummy B"
                );
            }

            // Invalid target count (expected_beams + 1) fails closed.
            reset_action(&mut state, "Warlock");
            let too_many = vec!["Dummy A".to_string(); expected_beams + 1];
            let mut rng = ScriptedRng::with_rolls(&[], 15);
            let mut log = Vec::new();
            assert!(
                engine::use_ability(
                    &mut state,
                    "Warlock",
                    "eldritch-blast",
                    &UseOptions {
                        targets: too_many,
                        ..Default::default()
                    },
                    &mut rng,
                    &mut log,
                )
                .is_err(),
                "{edition} level {level}: {} targets must fail",
                expected_beams + 1
            );
            let lock_idx = state.find_index("Warlock").unwrap();
            assert!(!state.combatants[lock_idx].action_used);
        }
    }
}

#[test]
fn b6_05_acid_arrow_hit_delayed_tick_upcast_and_miss_half() {
    for (edition, manifest) in [("2014", RULES_2014), ("2024", RULES_2024)] {
        // --- Base slot 2 hit + delayed 2d4 tick at end of target's next turn ---
        let mut state = build_state(
            manifest,
            make_caster("wiz", "Wizard", 7, &["acid-arrow"]),
            vec![(make_enemy("ogre", "Ogre", 100, 15, &[]), 6, 2)],
        );
        // Hit: d20=12 (+8=20 >= 15), 4d4 = [3, 3, 3, 3] = 12
        let mut rng = ScriptedRng::with_rolls(&[12, 3, 3, 3, 3], 2);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Wizard",
            "acid-arrow",
            &UseOptions {
                targets: vec!["Ogre".into()],
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("acid arrow hit");
        assert_eq!(combatant_hp(&state, "Ogre"), 88, "{edition}: 4d4=12");
        let ogre_idx = state.find_index("Ogre").unwrap();
        let burning = state.combatants[ogre_idx]
            .conditions
            .iter()
            .find(|c| c.condition == "acid-arrow-burning")
            .expect("acid-arrow-burning applied");
        assert_eq!(burning.cast_level, Some(2));

        // End Wizard's turn -> start Ogre's turn (no tick yet).
        let mut rng = ScriptedRng::with_rolls(&[], 1);
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("advance to Ogre");
        assert_eq!(combatant_hp(&state, "Ogre"), 88);

        // End Ogre's turn -> delayed 2d4 = [4, 3] = 7 acid damage, then expires.
        let mut rng = ScriptedRng::with_rolls(&[4, 3], 1);
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("end Ogre turn");
        assert_eq!(combatant_hp(&state, "Ogre"), 81, "{edition}: 88-7=81");
        assert!(
            state.combatants[ogre_idx]
                .conditions
                .iter()
                .all(|c| c.condition != "acid-arrow-burning"),
            "{edition}: acid-arrow-burning must expire at end of Ogre's turn"
        );

        // --- Upcast slot 4 hit (6d4 initial + 4d4 delayed) ---
        let mut rng = ScriptedRng::with_rolls(&[12, 2, 2, 2, 2, 2, 2], 1);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Wizard",
            "acid-arrow",
            &UseOptions {
                targets: vec!["Ogre".into()],
                slot_level: Some(4),
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("upcast slot 4 acid arrow hit");
        assert_eq!(combatant_hp(&state, "Ogre"), 69, "{edition}: 81-12=69");
        let mut rng = ScriptedRng::with_rolls(&[], 1);
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("advance to Ogre");
        let mut rng = ScriptedRng::with_rolls(&[3, 3, 3, 3], 1);
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("end Ogre turn (slot 4 tick)");
        assert_eq!(combatant_hp(&state, "Ogre"), 57, "{edition}: 69-12=57");

        // --- Base slot 2 miss: half initial damage (floor(11/2) = 5), no burning condition ---
        // d20=2 (+8=10 < 15 miss), 4d4 = [3, 3, 3, 2] = 11 -> half = 5
        let mut rng = ScriptedRng::with_rolls(&[2, 3, 3, 3, 2], 1);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Wizard",
            "acid-arrow",
            &UseOptions {
                targets: vec!["Ogre".into()],
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("acid arrow miss");
        assert_eq!(combatant_hp(&state, "Ogre"), 52, "{edition}: 57-5=52");
        assert!(
            state.combatants[ogre_idx]
                .conditions
                .iter()
                .all(|c| c.condition != "acid-arrow-burning"),
            "{edition}: miss must not apply acid-arrow-burning"
        );
    }
}

#[test]
fn b6_06_shocking_grasp_start_of_target_next_turn_expiry() {
    for (edition, manifest) in [("2014", RULES_2014), ("2024", RULES_2024)] {
        let mut state = build_state(
            manifest,
            make_caster("wiz", "Wizard", 1, &["shocking-grasp"]),
            vec![(make_enemy("orc", "Orc", 30, 12, &[]), 3, 2)],
        );

        let mut rng = ScriptedRng::with_rolls(&[15, 5], 1);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Wizard",
            "shocking-grasp",
            &UseOptions {
                targets: vec!["Orc".into()],
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("shocking grasp hit");

        let orc_idx = state.find_index("Orc").unwrap();
        let cond = state.combatants[orc_idx]
            .conditions
            .iter()
            .find(|c| c.condition == "no-opportunity-attacks")
            .expect("no-opportunity-attacks applied");
        assert!(
            matches!(
                cond.duration,
                Some(ActiveDuration::Until {
                    until: DurationUntil::StartOfTargetNextTurn,
                    ..
                })
            ),
            "{edition}: expected StartOfTargetNextTurn, got {:?}",
            cond.duration
        );

        // Advancing from Wizard's turn to the START of Orc's turn expires it immediately!
        let mut rng = ScriptedRng::with_rolls(&[], 1);
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("advance to Orc start");
        assert!(
            state.combatants[orc_idx]
                .conditions
                .iter()
                .all(|c| c.condition != "no-opportunity-attacks"),
            "{edition}: no-opportunity-attacks must expire at start of Orc's next turn"
        );
    }
}

#[test]
fn b6_07_yaml_deduplication_and_zero_todos_and_content_check() {
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();

    for edition in ["2014", "2024"] {
        let path = repo_root
            .join("LetsPlay/Rules/combat")
            .join(edition)
            .join("spells.yaml");
        let text = fs::read_to_string(&path).expect("read spells.yaml");
        let mut seen = BTreeSet::new();
        for line in text.lines() {
            if let Some(id) = line.strip_prefix("  - id: ") {
                let id = id.trim();
                assert!(
                    seen.insert(id.to_string()),
                    "{edition}/spells.yaml contains duplicate spell id `{id}`"
                );
            }
        }
    }

    for (edition, manifest) in [("2014", RULES_2014), ("2024", RULES_2024)] {
        let registry = load_edition(manifest);
        let report = content::check(&registry);
        let errors: Vec<_> = report
            .issues
            .iter()
            .filter(|issue| issue.severity == Severity::Error)
            .collect();
        assert!(
            errors.is_empty(),
            "{edition} content::check errors: {errors:#?}"
        );
        for spell_id in [
            "magic-missile",
            "scorching-ray",
            "eldritch-blast",
            "acid-arrow",
            "shocking-grasp",
        ] {
            let ability = registry
                .abilities
                .get(spell_id)
                .unwrap_or_else(|| panic!("{edition}: missing {spell_id}"));
            assert!(
                ability.todo.is_empty(),
                "{edition} `{spell_id}` still has todo: {:?}",
                ability.todo
            );
        }
    }

    // Negative validation checks for split_repeated_attack & cantrip_scaling.attacks_by_character_level.
    let mut registry = load_edition(RULES_2024);
    let bad_both_tables: Ability = serde_json::from_value(json!({
        "id": "bad-both-tables",
        "activation": "action",
        "range": 60,
        "target": {"type": "creature", "side": "enemy", "count": 1, "split_repeated_attack": true},
        "effects": [{"attack": {"to_hit": "{spell_attack}", "kind": "ranged", "damage": [{"dice": "1d10", "type": "force"}]}}],
        "spell": {
            "level": 0,
            "cantrip_scaling": {
                "dice_by_character_level": {"5": "2d10", "11": "3d10", "17": "4d10"},
                "attacks_by_character_level": {"5": 2, "11": 3, "17": 4}
            }
        }
    }))
    .expect("bad_both_tables");
    let bad_no_split: Ability = serde_json::from_value(json!({
        "id": "bad-no-split",
        "activation": "action",
        "range": 60,
        "target": {"type": "creature", "side": "enemy", "count": 1},
        "effects": [{"attack": {"to_hit": "{spell_attack}", "kind": "ranged", "damage": [{"dice": "1d10", "type": "force"}]}}],
        "spell": {
            "level": 0,
            "cantrip_scaling": {
                "attacks_by_character_level": {"5": 2, "11": 3, "17": 4}
            }
        }
    }))
    .expect("bad_no_split");
    registry
        .abilities
        .insert(bad_both_tables.id.clone(), bad_both_tables, source());
    registry
        .abilities
        .insert(bad_no_split.id.clone(), bad_no_split, source());

    let report = content::check(&registry);
    let messages: Vec<String> = report
        .issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .map(|i| i.message.clone())
        .collect();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("bad-both-tables") && m.contains("cannot set both")),
        "expected error for both scaling tables, got: {messages:#?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("bad-no-split") && m.contains("split_repeated_attack")),
        "expected error for missing split_repeated_attack, got: {messages:#?}"
    );
}
