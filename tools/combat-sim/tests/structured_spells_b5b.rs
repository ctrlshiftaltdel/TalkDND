//! Batch 3 B5b contract tests (`chain-lightning`, `delayed-blast-fireball`,
//! `sunbeam`, `eyebite`) across 2014 (SRD 5.1) and 2024 (SRD 5.2.1).

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::content::{
    self,
    schema::{Creature, Encounter, Scene},
    ContentRegistry, ContentSource, ContentSources,
};
use combat_sim::dice::{seeded_rng, DiceRng};
use combat_sim::engine::{self, UseOptions};
use combat_sim::state::{EncounterState, NewEncounter};
use serde_json::json;

const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);

static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("talkdnd-b5b-{prefix}-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).expect("create scratch dir");
        Self { path }
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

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
    ContentSource::new("synthetic-b5b", None)
}

fn load_edition(manifest: &str) -> ContentRegistry {
    ContentSources {
        campaign: Some(manifest.into()),
        ..ContentSources::default()
    }
    .load()
    .expect("edition registry loads")
}

fn make_caster(id: &str, name: &str, actions: &[&str]) -> Creature {
    serde_json::from_value(json!({
        "id": id,
        "name": name,
        "kind": "pc",
        "side": "party",
        "level": 17,
        "hp": 120,
        "ac": 15,
        "abilities": {"str": 10, "dex": 14, "con": 14, "int": 18, "wis": 14, "cha": 14},
        "spellcasting": {"ability": "int", "attack": 10, "dc": 18},
        "resources": {
            "spell-slot-6": {"max": 2, "recharge": "long"},
            "spell-slot-7": {"max": 2, "recharge": "long"},
            "spell-slot-8": {"max": 1, "recharge": "long"},
            "spell-slot-9": {"max": 1, "recharge": "long"}
        },
        "actions": actions.iter().map(|a| json!({"ref": a})).collect::<Vec<_>>()
    }))
    .expect("caster creature")
}

fn make_foe(id: &str, name: &str, hp: i32) -> Creature {
    serde_json::from_value(json!({
        "id": id,
        "name": name,
        "kind": "monster",
        "side": "enemy",
        "hp": hp,
        "ac": 12,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
    }))
    .expect("foe creature")
}

fn build_grid_encounter(
    manifest: &str,
    caster_actions: &[&str],
    foe_specs: &[(&str, &str, i32, i32, i32)],
) -> EncounterState {
    let mut registry = load_edition(manifest);
    let rows: Vec<String> = (0..10).map(|_| ".".repeat(45)).collect();
    let scene: Scene = serde_json::from_value(json!({
        "id": "b5b-grid",
        "name": "B5b Grid",
        "mode": "grid",
        "light": "bright",
        "zones": [{"id": "floor"}],
        "grid": {"cell": 5, "legend": {".": {}}, "rows": rows}
    }))
    .expect("grid scene");
    registry.scenes.insert(scene.id.clone(), scene, source());

    let caster = make_caster("b5b-caster", "Caster", caster_actions);
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let mut members = Vec::new();
    for (id, name, hp, _, _) in foe_specs {
        let foe = make_foe(id, name, *hp);
        registry.creatures.insert(foe.id.clone(), foe, source());
        members.push(json!({"creature": id, "zone": "floor"}));
    }

    let encounter: Encounter = serde_json::from_value(json!({
        "id": "b5b-fight",
        "name": "B5b Fight",
        "scene": "b5b-grid",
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
            encounter: "b5b-fight".to_string(),
            party_zone: Some("floor".to_string()),
            party: vec!["b5b-caster".to_string()],
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("state");

    let caster_idx = state.find_index("Caster").unwrap();
    state.combatants[caster_idx].set_cell(0, 5, "floor");
    for (_, name, _, x, y) in foe_specs {
        let idx = state.find_index(name).unwrap();
        state.combatants[idx].set_cell(*x, *y, "floor");
    }
    state.rebuild_caches();

    // Deterministic initiative: Caster goes first, then foes in order.
    let mut overrides: Vec<(usize, i32)> = vec![(caster_idx, 30)];
    for (i, (_, name, _, _, _)) in foe_specs.iter().enumerate() {
        let idx = state.find_index(name).unwrap();
        overrides.push((idx, 20 - i as i32));
    }
    let mut logs = Vec::new();
    engine::init(&mut state, &overrides, &mut seeded_rng(1), &mut logs).expect("init");
    state
}

#[test]
fn b5b_01_chain_lightning_leaps_30ft_from_primary_and_rejects_duplicates_or_far_secondary() {
    for (manifest, label) in [(RULES_2014, "2014"), (RULES_2024, "2024")] {
        // Caster at (0,5). Primary at (30,5) = 150 ft (max range).
        // Sec1 at (35,5) = 25 ft from primary (175 ft from caster! > 150 ft, still valid!).
        // Sec2 at (30,8) = 15 ft from primary.
        // Sec3 at (26,5) = 20 ft from primary.
        // Far at (37,5) = 35 ft from primary (> 30 ft secondary range).
        let mut state = build_grid_encounter(
            manifest,
            &["chain-lightning"],
            &[
                ("foe-p", "Primary", 100, 30, 5),
                ("foe-1", "Sec1", 100, 35, 5),
                ("foe-2", "Sec2", 100, 30, 8),
                ("foe-3", "Sec3", 100, 26, 5),
                ("foe-far", "Far", 100, 37, 5),
            ],
        );

        // Negative 1: duplicate target rejected before spending action/slot.
        let mut logs = Vec::new();
        let err = engine::use_ability(
            &mut state,
            "Caster",
            "chain-lightning",
            &UseOptions {
                targets: vec!["Primary".into(), "Sec1".into(), "Primary".into()],
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[], 1),
            &mut logs,
        )
        .expect_err("duplicate target must fail");
        assert!(err.to_string().contains("more than once"), "{label}: {err}");
        let caster = state.find_index("Caster").unwrap();
        assert!(!state.combatants[caster].action_used);
        assert_eq!(
            state.combatants[caster].resources["spell-slot-6"].current,
            2
        );

        // Negative 2: secondary target > 30 ft from primary rejected before spending action/slot.
        let err = engine::use_ability(
            &mut state,
            "Caster",
            "chain-lightning",
            &UseOptions {
                targets: vec!["Primary".into(), "Far".into()],
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[], 1),
            &mut logs,
        )
        .expect_err("secondary > 30 ft must fail");
        assert!(
            err.to_string().contains("secondary range"),
            "{label}: {err}"
        );
        assert!(!state.combatants[caster].action_used);
        assert_eq!(
            state.combatants[caster].resources["spell-slot-6"].current,
            2
        );

        // Negative 3: > 4 targets at base slot 6 rejected before spending action/slot.
        let err = engine::use_ability(
            &mut state,
            "Caster",
            "chain-lightning",
            &UseOptions {
                targets: vec![
                    "Primary".into(),
                    "Sec1".into(),
                    "Sec2".into(),
                    "Sec3".into(),
                    "Far".into(),
                ],
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[], 1),
            &mut logs,
        )
        .expect_err("5 targets at slot 6 must fail");
        assert!(err.to_string().contains("at most 4"), "{label}: {err}");
        assert!(!state.combatants[caster].action_used);
        assert_eq!(
            state.combatants[caster].resources["spell-slot-6"].current,
            2
        );

        // Positive: Primary + 3 secondaries (including Sec1 at 175 ft from caster).
        // Primary fails save (d20=1 -> 10d8 @ 2 = 20 dmg), Sec1 passes save (d20=20 -> half of 10d8 @ 2 = 10 dmg),
        // Sec2/Sec3 fail (20 dmg each).
        let mut rolls = vec![1];
        rolls.extend(std::iter::repeat_n(2, 10));
        rolls.push(20);
        rolls.extend(std::iter::repeat_n(2, 10));
        rolls.push(1);
        rolls.extend(std::iter::repeat_n(2, 10));
        rolls.push(1);
        rolls.extend(std::iter::repeat_n(2, 10));
        let mut rng = ScriptedRng::with_rolls(&rolls, 1);
        engine::use_ability(
            &mut state,
            "Caster",
            "chain-lightning",
            &UseOptions {
                targets: vec![
                    "Primary".into(),
                    "Sec1".into(),
                    "Sec2".into(),
                    "Sec3".into(),
                ],
                ..Default::default()
            },
            &mut rng,
            &mut logs,
        )
        .expect("chain lightning succeeds");
        assert_eq!(
            state.combatants[state.find_index("Primary").unwrap()].hp,
            80
        );
        assert_eq!(state.combatants[state.find_index("Sec1").unwrap()].hp, 90);
        assert_eq!(state.combatants[state.find_index("Sec2").unwrap()].hp, 80);
        assert_eq!(state.combatants[state.find_index("Sec3").unwrap()].hp, 80);
        assert_eq!(state.combatants[state.find_index("Far").unwrap()].hp, 100);
        assert_eq!(
            state.combatants[caster].resources["spell-slot-6"].current,
            1
        );
    }
}

#[test]
fn b5b_02_chain_lightning_upcast_adds_extra_targets_without_changing_dice() {
    for (manifest, label) in [(RULES_2014, "2014"), (RULES_2024, "2024")] {
        let mut state = build_grid_encounter(
            manifest,
            &["chain-lightning"],
            &[
                ("foe-p", "Primary", 100, 10, 5),
                ("foe-1", "S1", 100, 11, 5),
                ("foe-2", "S2", 100, 12, 5),
                ("foe-3", "S3", 100, 13, 5),
                ("foe-4", "S4", 100, 14, 5),
                ("foe-5", "S5", 100, 15, 5),
                ("foe-6", "S6", 100, 9, 5),
                ("foe-7", "S7", 100, 8, 5),
            ],
        );

        let mut logs = Vec::new();
        // --slot 7 -> 5 targets allowed, 10d8 unchanged.
        let mut rng = ScriptedRng::with_rolls(&[], 1);
        engine::use_ability(
            &mut state,
            "Caster",
            "chain-lightning",
            &UseOptions {
                slot_level: Some(7),
                targets: vec![
                    "Primary".into(),
                    "S1".into(),
                    "S2".into(),
                    "S3".into(),
                    "S4".into(),
                ],
                ..Default::default()
            },
            &mut rng,
            &mut logs,
        )
        .unwrap_or_else(|e| panic!("{label} slot 7 failed: {e}"));
        for name in ["Primary", "S1", "S2", "S3", "S4"] {
            assert_eq!(
                state.combatants[state.find_index(name).unwrap()].hp,
                90,
                "{label}: {name} should take 10d8 @ 1 = 10 dmg"
            );
        }
        let caster = state.find_index("Caster").unwrap();
        assert_eq!(
            state.combatants[caster].resources["spell-slot-7"].current,
            1
        );

        // Advance to Caster's next turn: --slot 9 allows 7 targets, rejects 8.
        for _ in 0..9 {
            engine::next_turn(&mut state, &mut seeded_rng(1), &mut logs).expect("next turn");
        }
        let err = engine::use_ability(
            &mut state,
            "Caster",
            "chain-lightning",
            &UseOptions {
                slot_level: Some(9),
                targets: vec![
                    "Primary".into(),
                    "S1".into(),
                    "S2".into(),
                    "S3".into(),
                    "S4".into(),
                    "S5".into(),
                    "S6".into(),
                    "S7".into(),
                ],
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[], 1),
            &mut logs,
        )
        .expect_err("8 targets at slot 9 must fail");
        assert!(err.to_string().contains("at most 7"), "{label}: {err}");
        assert_eq!(
            state.combatants[caster].resources["spell-slot-9"].current,
            1
        );

        engine::use_ability(
            &mut state,
            "Caster",
            "chain-lightning",
            &UseOptions {
                slot_level: Some(9),
                targets: vec![
                    "Primary".into(),
                    "S1".into(),
                    "S2".into(),
                    "S3".into(),
                    "S4".into(),
                    "S5".into(),
                    "S6".into(),
                ],
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[], 1),
            &mut logs,
        )
        .unwrap_or_else(|e| panic!("{label} slot 9 7 targets failed: {e}"));
        assert_eq!(
            state.combatants[caster].resources["spell-slot-9"].current,
            0
        );
        assert_eq!(state.combatants[state.find_index("S6").unwrap()].hp, 90);
        assert_eq!(state.combatants[state.find_index("S7").unwrap()].hp, 100);
    }
}

#[test]
fn b5b_03_delayed_blast_fireball_charges_and_detonates_once_on_remove() {
    for (manifest, label) in [(RULES_2014, "2014"), (RULES_2024, "2024")] {
        let mut state = build_grid_encounter(
            manifest,
            &["delayed-blast-fireball"],
            &[("foe-a", "Target", 200, 10, 5)],
        );
        let mut logs = Vec::new();
        engine::use_ability(
            &mut state,
            "Caster",
            "delayed-blast-fireball",
            &UseOptions {
                targets: vec!["Target".into()],
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[], 1),
            &mut logs,
        )
        .expect("cast delayed blast fireball");

        let target_idx = state.find_index("Target").unwrap();
        assert_eq!(
            state.combatants[target_idx].hp, 200,
            "{label}: no initial dmg"
        );
        assert!(state.concentration.contains_key("Caster"));
        let zones = engine::zone_status(&state);
        assert_eq!(zones.len(), 1);
        assert_eq!(zones[0].charge_stacks, 0);
        let zone_id = zones[0].id.clone();

        // Advance through 2 full rounds (Caster's turn ends twice -> +2 charges).
        for _ in 0..4 {
            engine::next_turn(&mut state, &mut seeded_rng(2), &mut logs).expect("next turn");
        }
        let zones = engine::zone_status(&state);
        assert_eq!(
            zones[0].charge_stacks, 2,
            "{label}: expected 2 charge stacks"
        );
        assert!(engine::zone_status_line(&zones[0]).contains("(+2 charges)"));
        assert_eq!(state.combatants[target_idx].hp, 200);

        // Detonate via remove_zone_with_rng: 12d6 + 2d6 = 14d6; with die=2, failed save => 28 dmg.
        let mut rng = ScriptedRng::with_rolls(&[1], 2);
        let removed =
            engine::remove_zone_with_rng(&mut state, &zone_id, "detonated", &mut rng, &mut logs)
                .expect("remove zone");
        assert!(removed);
        assert_eq!(
            state.combatants[target_idx].hp, 172,
            "{label}: 14d6 @ 2 = 28 dmg"
        );
        assert!(
            !state.concentration.contains_key("Caster"),
            "{label}: concentration ends"
        );
        assert!(
            state.zones.is_empty(),
            "{label}: zone removed, no double detonation"
        );
    }
}

#[test]
fn b5b_04_delayed_blast_fireball_detonates_on_conc_break_and_expiry_and_upcasts() {
    for (manifest, label) in [(RULES_2014, "2014"), (RULES_2024, "2024")] {
        // Part A: concentration break + --slot 9 (14d6 base + 1 stack = 15d6).
        let mut state = build_grid_encounter(
            manifest,
            &["delayed-blast-fireball"],
            &[("foe-a", "Target", 200, 10, 5)],
        );
        let mut logs = Vec::new();
        engine::use_ability(
            &mut state,
            "Caster",
            "delayed-blast-fireball",
            &UseOptions {
                slot_level: Some(9),
                targets: vec!["Target".into()],
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[], 1),
            &mut logs,
        )
        .expect("cast slot 9");
        // End Caster's turn once -> 1 charge stack (15d6).
        engine::next_turn(&mut state, &mut seeded_rng(1), &mut logs).expect("end caster turn");
        assert_eq!(engine::zone_status(&state)[0].charge_stacks, 1);

        // Deal 10 damage to Caster and force concentration fail (d20 = 1), then Target fails save (d20 = 1) with d6 = 2 -> 30 dmg.
        let mut conc_rng = ScriptedRng::with_rolls(&[1, 1], 2);
        engine::damage(
            &mut state,
            "Caster",
            "10",
            Some("bludgeoning"),
            false,
            &mut conc_rng,
            &mut logs,
        )
        .expect("damage breaks conc");
        assert!(
            !state.concentration.contains_key("Caster"),
            "{label}: conc broken"
        );
        assert!(
            state.zones.is_empty(),
            "{label}: zone detonated on conc break"
        );
        assert_eq!(
            state.combatants[state.find_index("Target").unwrap()].hp,
            170,
            "{label}: 15d6 @ 2 = 30 dmg"
        );

        // Part B: 1-minute duration expiry (10 rounds -> 10 charges -> 12d6+10d6 = 22d6).
        let mut state = build_grid_encounter(
            manifest,
            &["delayed-blast-fireball"],
            &[("foe-a", "Target", 200, 10, 5)],
        );
        engine::use_ability(
            &mut state,
            "Caster",
            "delayed-blast-fireball",
            &UseOptions {
                targets: vec!["Target".into()],
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[], 1),
            &mut logs,
        )
        .expect("cast slot 7");
        // 10 rounds * 2 turns/round = 20 next_turn calls; deterministic rng(1) rolls 1s => Target fails save, 22d6 @ 1 = 22 dmg.
        for _ in 0..20 {
            engine::next_turn(&mut state, &mut ScriptedRng::with_rolls(&[], 1), &mut logs)
                .expect("advance turn");
        }
        assert!(state.zones.is_empty(), "{label}: 1-minute zone expired");
        assert!(!state.concentration.contains_key("Caster"));
        assert_eq!(
            state.combatants[state.find_index("Target").unwrap()].hp,
            178,
            "{label}: 22d6 @ 1 = 22 dmg"
        );
    }
}

#[test]
fn b5b_05_sunbeam_sustains_new_line_without_slot_or_counterspell() {
    for (manifest, label) in [(RULES_2014, "2014"), (RULES_2024, "2024")] {
        // Caster at (0,5). Foe1 east at (5,5); Foe2 north at (0,2).
        let mut state = build_grid_encounter(
            manifest,
            &["sunbeam"],
            &[
                ("foe-1", "EastFoe", 100, 5, 5),
                ("foe-2", "NorthFoe", 100, 0, 2),
            ],
        );
        let caster = state.find_index("Caster").unwrap();
        let mut logs = Vec::new();

        // Negative: --sustain before concentrating fails closed without spending action.
        let err = engine::use_ability(
            &mut state,
            "Caster",
            "sunbeam",
            &UseOptions {
                targets: vec!["EastFoe".into()],
                sustain: true,
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[], 1),
            &mut logs,
        )
        .expect_err("sustain without concentration must fail");
        assert!(
            err.to_string().contains("not concentrating"),
            "{label}: {err}"
        );
        assert!(!state.combatants[caster].action_used);

        // Turn 1: initial cast aimed at EastFoe (CON save fail: 6d8 @ 2 = 12 dmg + blinded).
        engine::use_ability(
            &mut state,
            "Caster",
            "sunbeam",
            &UseOptions {
                targets: vec!["EastFoe".into()],
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[1], 2),
            &mut logs,
        )
        .expect("initial sunbeam cast");
        let east_idx = state.find_index("EastFoe").unwrap();
        let north_idx = state.find_index("NorthFoe").unwrap();
        assert_eq!(state.combatants[east_idx].hp, 88);
        assert!(state.combatants[east_idx].has_condition(&state.content, "blinded"));
        assert_eq!(state.combatants[north_idx].hp, 100);
        assert_eq!(
            state.combatants[caster].resources["spell-slot-6"].current,
            1
        );

        // Negative: --sustain + --slot rejected.
        state.combatants[caster].action_used = false;
        let err = engine::use_ability(
            &mut state,
            "Caster",
            "sunbeam",
            &UseOptions {
                targets: vec!["NorthFoe".into()],
                slot_level: Some(7),
                sustain: true,
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[], 1),
            &mut logs,
        )
        .expect_err("sustain + slot must fail");
        assert!(err.to_string().contains("--sustain"), "{label}: {err}");

        // Advance to Caster's next turn (blinded on EastFoe expires at start of Caster's turn).
        for _ in 0..3 {
            engine::next_turn(&mut state, &mut seeded_rng(1), &mut logs)
                .expect("advance to round 2");
        }
        assert!(!state.combatants[east_idx].has_condition(&state.content, "blinded"));

        // Turn 2: sustain aimed at NorthFoe -> spends Action, 0 slots spent.
        engine::use_ability(
            &mut state,
            "Caster",
            "sunbeam",
            &UseOptions {
                targets: vec!["NorthFoe".into()],
                sustain: true,
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[1], 2),
            &mut logs,
        )
        .expect("sustain sunbeam");
        assert!(state.combatants[caster].action_used);
        assert_eq!(
            state.combatants[caster].resources["spell-slot-6"].current,
            1
        );
        assert_eq!(state.combatants[north_idx].hp, 88);
        assert!(state.combatants[north_idx].has_condition(&state.content, "blinded"));
    }
}

#[test]
fn b5b_06_eyebite_options_and_edition_sickened_differences() {
    for (manifest, label, is_2014) in [(RULES_2014, "2014", true), (RULES_2024, "2024", false)] {
        let mut state = build_grid_encounter(
            manifest,
            &["eyebite"],
            &[
                ("foe-1", "Foe1", 100, 4, 5),
                ("foe-2", "Foe2", 100, 5, 5),
                ("foe-3", "Foe3", 100, 6, 5),
            ],
        );
        let caster = state.find_index("Caster").unwrap();
        let mut logs = Vec::new();

        // Negative: missing --option fails closed before spending action or slot.
        let err = engine::use_ability(
            &mut state,
            "Caster",
            "eyebite",
            &UseOptions {
                targets: vec!["Foe1".into()],
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[], 1),
            &mut logs,
        )
        .expect_err("eyebite without --option must fail");
        assert!(err.to_string().contains("--option"), "{label}: {err}");
        assert!(!state.combatants[caster].action_used);
        assert_eq!(
            state.combatants[caster].resources["spell-slot-6"].current,
            2
        );

        // Option 1: Asleep -> eyebite-asleep (unconscious), wakes on damage.
        engine::use_ability(
            &mut state,
            "Caster",
            "eyebite",
            &UseOptions {
                targets: vec!["Foe1".into()],
                option: Some(1),
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[1], 1),
            &mut logs,
        )
        .expect("eyebite option 1");
        let f1 = state.find_index("Foe1").unwrap();
        assert!(state.combatants[f1].has_condition(&state.content, "eyebite-asleep"));
        assert!(state.combatants[f1].has_condition(&state.content, "unconscious"));
        engine::damage(
            &mut state,
            "Foe1",
            "1",
            Some("bludgeoning"),
            false,
            &mut seeded_rng(1),
            &mut logs,
        )
        .expect("wake on damage");
        assert!(!state.combatants[f1].has_condition(&state.content, "eyebite-asleep"));

        // Option 2 via sustain: Panicked -> eyebite-panicked (frightened).
        state.combatants[caster].action_used = false;
        engine::use_ability(
            &mut state,
            "Caster",
            "eyebite",
            &UseOptions {
                targets: vec!["Foe2".into()],
                option: Some(2),
                sustain: true,
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[1], 1),
            &mut logs,
        )
        .expect("eyebite option 2");
        let f2 = state.find_index("Foe2").unwrap();
        assert!(state.combatants[f2].has_condition(&state.content, "eyebite-panicked"));
        assert!(state.combatants[f2].has_condition(&state.content, "frightened"));

        // Option 3 via sustain: 2014 eyebite-sickened (with save_ends) vs 2024 poisoned (no save_ends).
        state.combatants[caster].action_used = false;
        engine::use_ability(
            &mut state,
            "Caster",
            "eyebite",
            &UseOptions {
                targets: vec!["Foe3".into()],
                option: Some(3),
                sustain: true,
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[1], 1),
            &mut logs,
        )
        .expect("eyebite option 3");
        let f3 = state.find_index("Foe3").unwrap();
        if is_2014 {
            assert!(state.combatants[f3].has_condition(&state.content, "eyebite-sickened"));
            assert!(state.combatants[f3]
                .conditions
                .iter()
                .any(|c| c.condition == "eyebite-sickened" && c.save_ends.is_some()));
        } else {
            assert!(state.combatants[f3].has_condition(&state.content, "poisoned"));
            assert!(state.combatants[f3]
                .conditions
                .iter()
                .any(|c| c.condition == "poisoned" && c.save_ends.is_none()));
        }
    }
}

#[test]
fn b5b_07_eyebite_concentration_linking_and_save_success_immunity() {
    for (manifest, label) in [(RULES_2014, "2014"), (RULES_2024, "2024")] {
        let mut state = build_grid_encounter(
            manifest,
            &["eyebite"],
            &[("foe-1", "Foe1", 100, 4, 5), ("foe-2", "Foe2", 100, 5, 5)],
        );
        let caster = state.find_index("Caster").unwrap();
        let f1 = state.find_index("Foe1").unwrap();
        let f2 = state.find_index("Foe2").unwrap();
        let mut logs = Vec::new();

        // Turn 1: Foe1 fails save -> gets eyebite-panicked.
        engine::use_ability(
            &mut state,
            "Caster",
            "eyebite",
            &UseOptions {
                targets: vec!["Foe1".into()],
                option: Some(2),
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[1], 1),
            &mut logs,
        )
        .expect("turn 1 eyebite");
        assert!(state.combatants[f1].has_condition(&state.content, "eyebite-panicked"));

        // Turn 2: sustain against Foe2, Foe2 succeeds save (d20 = 20) -> recorded in immune_targets.
        state.combatants[caster].action_used = false;
        engine::use_ability(
            &mut state,
            "Caster",
            "eyebite",
            &UseOptions {
                targets: vec!["Foe2".into()],
                option: Some(1),
                sustain: true,
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[20], 20),
            &mut logs,
        )
        .expect("turn 2 eyebite save pass");
        assert!(!state.combatants[f2].has_condition(&state.content, "eyebite-asleep"));
        assert!(state.concentration["Caster"]
            .immune_targets
            .iter()
            .any(|t| t == "Foe2"));

        // Turn 3: sustaining against Foe2 again is rejected before spending action.
        state.combatants[caster].action_used = false;
        let err = engine::use_ability(
            &mut state,
            "Caster",
            "eyebite",
            &UseOptions {
                targets: vec!["Foe2".into()],
                option: Some(1),
                sustain: true,
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[1], 1),
            &mut logs,
        )
        .expect_err("immune target must be rejected on sustain");
        assert!(
            err.to_string().contains("already succeeded"),
            "{label}: {err}"
        );
        assert!(!state.combatants[caster].action_used);

        // Advance to Caster's next turn: fresh cast of eyebite resets immune_targets and breaks old concentration (clearing Foe1's condition).
        for _ in 0..3 {
            engine::next_turn(&mut state, &mut seeded_rng(1), &mut logs).expect("next turn");
        }
        engine::use_ability(
            &mut state,
            "Caster",
            "eyebite",
            &UseOptions {
                targets: vec!["Foe2".into()],
                option: Some(1),
                ..Default::default()
            },
            &mut ScriptedRng::with_rolls(&[1], 1),
            &mut logs,
        )
        .expect("fresh recast resets immunity");
        assert!(!state.combatants[f1].has_condition(&state.content, "eyebite-panicked"));
        assert!(state.combatants[f2].has_condition(&state.content, "eyebite-asleep"));
    }
}

#[test]
fn b5b_08_cli_sustain_zone_remove_and_legacy_state_compat() {
    let scratch = ScratchDir::new("cli");
    let state_path = scratch.path.join("enc.state.json");
    let state = build_grid_encounter(
        RULES_2024,
        &["sunbeam", "delayed-blast-fireball"],
        &[("foe-1", "Foe", 200, 5, 5)],
    );
    state.save(&state_path).expect("save state");

    let bin = env!("CARGO_BIN_EXE_combat-sim");
    let run = |args: &[&str]| {
        Command::new(bin)
            .arg("--state")
            .arg(&state_path)
            .arg("--seed")
            .arg("42")
            .args(args)
            .output()
            .expect("run combat-sim")
    };

    // Cast sunbeam, advance round, then `cast --sustain`.
    let out = run(&["cast", "Caster", "sunbeam", "Foe"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for _ in 0..2 {
        let out = run(&["next"]);
        assert!(out.status.success());
    }
    let out = run(&["cast", "Caster", "sunbeam", "Foe", "--sustain"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Caster sustains Sunbeam"), "{stdout}");

    // Cast delayed-blast-fireball, advance 1 round, then `zone remove`.
    for _ in 0..2 {
        assert!(run(&["next"]).status.success());
    }
    let out = run(&["cast", "Caster", "delayed-blast-fireball", "Foe"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for _ in 0..2 {
        assert!(run(&["next"]).status.success());
    }
    let out = run(&["zone", "list", "--json"]);
    assert!(out.status.success());
    let zones: serde_json::Value = serde_json::from_slice(&out.stdout).expect("zone list json");
    let zone_id = zones[0]["id"].as_str().expect("zone id");
    assert_eq!(zones[0]["charge_stacks"].as_u64(), Some(1));

    let out = run(&["zone", "remove", zone_id]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let loaded = EncounterState::load(&state_path).expect("reload");
    assert!(loaded.zones.is_empty());
    assert!(loaded.combatants[loaded.find_index("Foe").unwrap()].hp < 200);

    // Backward compatibility: legacy state JSON without `charge_stacks` or `immune_targets` still loads.
    let mut raw: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&state_path).expect("read state")).expect("json");
    raw["concentration"] = json!({
        "Caster": {
            "ability": "sunbeam",
            "round": 1
        }
    });
    let legacy_path = scratch.path.join("legacy.state.json");
    fs::write(&legacy_path, serde_json::to_string(&raw).unwrap()).unwrap();
    let legacy = EncounterState::load(&legacy_path).expect("legacy state loads");
    assert!(legacy.concentration["Caster"].immune_targets.is_empty());
}

#[test]
fn b5b_09_manual_matches_packs_content_check_clean_and_placeholders_removed() {
    let ids = [
        "chain-lightning",
        "delayed-blast-fireball",
        "sunbeam",
        "eyebite",
    ];
    for (manifest, pack_rel, label) in [
        (
            RULES_2014,
            "LetsPlay/Rules/combat/2014/srd/srd-5.1-spells.pack.json",
            "2014",
        ),
        (
            RULES_2024,
            "LetsPlay/Rules/combat/2024/srd/srd-5.2.1-spells.pack.json",
            "2024",
        ),
    ] {
        let registry = load_edition(manifest);
        let report = content::check(&registry);
        assert!(
            !report.has_errors(),
            "{label} content check errors: {:?}",
            report.issues
        );

        let pack_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(pack_rel);
        let pack: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&pack_path).expect("read pack"))
                .expect("parse pack");
        let abilities = pack["content"]["abilities"].as_array().expect("abilities");
        for id in ids {
            let pack_manual = abilities
                .iter()
                .find(|entry| entry["id"].as_str() == Some(id))
                .and_then(|entry| entry["manual"].as_str())
                .unwrap_or_else(|| panic!("{label} pack missing `{id}` manual"));
            let actual_manual = registry
                .abilities
                .get(id)
                .and_then(|ability| ability.manual.as_deref())
                .unwrap_or_else(|| panic!("{label} registry missing `{id}` manual"));
            assert_eq!(actual_manual, pack_manual, "{label} `{id}` manual mismatch");
        }
    }

    let srd_2014_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../LetsPlay/Rules/combat/2014/srd/srd-spells.yaml");
    let srd_2014 = fs::read_to_string(&srd_2014_path).expect("read 2014 srd-spells.yaml");
    for id in ids {
        assert!(
            !srd_2014.contains(&format!("  id: {id}\n")),
            "2014 srd-spells.yaml still contains legacy placeholder `{id}`"
        );
    }
}
