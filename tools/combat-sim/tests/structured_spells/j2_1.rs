//! Phase J2.1 integration tests: final structured combat spells wave.
//!
//! Covers dual-edition (2014 & 2024) `fog-cloud`, `flaming-sphere`,
//! `hideous-laughter`, `blink`, `remove-curse`, `daylight`, `true-strike`,
//! and 2024-only SRD 5.2.1 `chromatic-orb`, `dissonant-whispers`,
//! `sorcerous-burst`, `starry-wisp`.

use std::path::PathBuf;

use combat_sim::content::schema::{Creature, Encounter, Scene};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::DiceRng;
use combat_sim::engine::{self, UseOptions};
use combat_sim::state::{EncounterState, NewEncounter};

const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);

const EDITIONS: [&str; 2] = ["2014", "2024"];

struct FixedRng(u32);

impl DiceRng for FixedRng {
    fn roll_die(&mut self, sides: u32) -> u32 {
        self.0.clamp(1, sides.max(1))
    }
}

struct SeqRng {
    rolls: Vec<u32>,
    idx: usize,
}

impl SeqRng {
    fn new(rolls: &[u32]) -> Self {
        Self {
            rolls: rolls.to_vec(),
            idx: 0,
        }
    }
}

impl DiceRng for SeqRng {
    fn roll_die(&mut self, sides: u32) -> u32 {
        let v = self
            .rolls
            .get(self.idx)
            .copied()
            .unwrap_or_else(|| *self.rolls.last().unwrap_or(&1));
        self.idx += 1;
        v.clamp(1, sides.max(1))
    }
}

fn load_edition(ruleset: &str) -> ContentRegistry {
    let manifest = if ruleset == "2014" {
        RULES_2014
    } else {
        RULES_2024
    };
    super::common::load_manifest(manifest)
}

fn source() -> ContentSource {
    ContentSource {
        path: PathBuf::from("test-j2-1.yaml"),
        line: None,
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
    serde_json::from_value(value).expect("valid test fixture")
}

fn build_state(ruleset: &str) -> EncounterState {
    let mut registry = load_edition(ruleset);

    let scene: Scene = parse(serde_json::json!({
        "id": "j2-arena",
        "name": "J2.1 Arena",
        "mode": "grid",
        "light": "bright",
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": [
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "...................."
            ]
        },
        "zones": [{"id": "arena", "name": "Arena"}]
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    let mut actions = vec![
        serde_json::json!({"ref": "fog-cloud"}),
        serde_json::json!({"ref": "flaming-sphere"}),
        serde_json::json!({"ref": "hideous-laughter"}),
        serde_json::json!({"ref": "blink"}),
        serde_json::json!({"ref": "remove-curse"}),
        serde_json::json!({"ref": "daylight"}),
        serde_json::json!({"ref": "true-strike"}),
        serde_json::json!({"ref": "darkness"}),
        serde_json::json!({"ref": "bestow-curse"}),
    ];
    if ruleset == "2024" {
        actions.extend([
            serde_json::json!({"ref": "chromatic-orb"}),
            serde_json::json!({"ref": "dissonant-whispers"}),
            serde_json::json!({"ref": "sorcerous-burst"}),
            serde_json::json!({"ref": "starry-wisp"}),
        ]);
    }

    let caster: Creature = parse(serde_json::json!({
        "id": "j2-caster",
        "name": "Lyra",
        "side": "party",
        "level": 5,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "prof": 3,
        "spellcasting": {"ability": "int"},
        "abilities": {"str": 10, "dex": 14, "con": 14, "int": 18, "wis": 14, "cha": 16},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"},
            "spell-slot-2": {"max": 4, "recharge": "long"},
            "spell-slot-3": {"max": 4, "recharge": "long"},
            "spell-slot-4": {"max": 4, "recharge": "long"},
            "spell-slot-5": {"max": 4, "recharge": "long"}
        },
        "actions": actions
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let ally: Creature = parse(serde_json::json!({
        "id": "j2-ally",
        "name": "Bram",
        "side": "party",
        "ac": 16,
        "hp": 50,
        "speed": {"walk": 30},
        "abilities": {"str": 16, "dex": 12, "con": 14, "int": 10, "wis": 12, "cha": 10}
    }));
    registry.creatures.insert(ally.id.clone(), ally, source());

    let enemy_a: Creature = parse(serde_json::json!({
        "id": "j2-orc-a",
        "name": "OrcA",
        "side": "enemy",
        "ac": 13,
        "hp": 50,
        "speed": {"walk": 30},
        "abilities": {"str": 14, "dex": 12, "con": 14, "int": 8, "wis": 10, "cha": 8}
    }));
    registry
        .creatures
        .insert(enemy_a.id.clone(), enemy_a, source());

    let enemy_b: Creature = parse(serde_json::json!({
        "id": "j2-orc-b",
        "name": "OrcB",
        "side": "enemy",
        "ac": 13,
        "hp": 50,
        "speed": {"walk": 30},
        "abilities": {"str": 14, "dex": 12, "con": 14, "int": 8, "wis": 10, "cha": 8}
    }));
    registry
        .creatures
        .insert(enemy_b.id.clone(), enemy_b, source());

    let encounter: Encounter = parse(serde_json::json!({
        "id": "j2-fight",
        "name": "J2.1 Fight",
        "scene": "j2-arena",
        "members": [
            {"creature": "j2-caster", "name": "Lyra", "pos": [2, 3]},
            {"creature": "j2-ally", "name": "Bram", "pos": [3, 3]},
            {"creature": "j2-orc-a", "name": "OrcA", "pos": [5, 3]},
            {"creature": "j2-orc-b", "name": "OrcB", "pos": [7, 3]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "j2-fight".to_string(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("J2.1 encounter builds");
    state.round = 1;
    state.initiative = (0..state.combatants.len()).collect();
    state.turn = 0;
    state
}

fn idx(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn has_cond(state: &EncounterState, name: &str, cond: &str) -> bool {
    let i = idx(state, name);
    state.combatants[i].has_condition(&state.content, cond)
}

#[allow(clippy::too_many_arguments)]
fn cast(
    state: &mut EncounterState,
    who: &str,
    ability: &str,
    targets: &[&str],
    slot: Option<i32>,
    option: Option<usize>,
    materials_ok: bool,
    rng: &mut dyn DiceRng,
) -> anyhow::Result<Vec<String>> {
    let mut log = Vec::new();
    let opts = UseOptions {
        targets: targets.iter().map(|t| (*t).to_string()).collect(),
        slot_level: slot,
        option,
        material: materials_ok.then(|| "a diamond worth 50+ GP".to_string()),
        no_reactions: true,
        ..UseOptions::default()
    };
    engine::use_ability(state, who, ability, &opts, rng, &mut log)?;
    Ok(log)
}

fn reset_turn(state: &mut EncounterState, name: &str) {
    let i = idx(state, name);
    state.combatants[i].action_used = false;
    state.combatants[i].bonus_action_used = false;
    state.combatants[i].once_used.clear();
    state.combatants[i].speed_left = 30;
}

// 1. Fog Cloud: upcast +20 ft radius per slot above 1.
#[test]
fn j2_1_fog_cloud_upcast_radius_scales_in_zone() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        cast(
            &mut state,
            "Lyra",
            "fog-cloud",
            &["5,3"],
            Some(3),
            None,
            false,
            &mut FixedRng(1),
        )
        .expect("Fog Cloud slot 3 casts");
        let zone = state
            .zones
            .iter()
            .find(|z| z.ability == "fog-cloud")
            .expect("fog-cloud zone created");
        // Base 20 ft + 2 slots * 20 ft = 60 ft!
        let combat_sim::state::ZoneGeometry::Area { size_ft, .. } = zone.geometry else {
            panic!("{ruleset}: fog-cloud must be an Area zone");
        };
        assert_eq!(size_ft, 60, "{ruleset}: slot 3 Fog Cloud = 60 ft");
    }
}

// 2. Flaming Sphere: upcast 3d6 fire + Bonus Action zone move rams OrcA.
#[test]
fn j2_1_flaming_sphere_upcast_and_bonus_move_ram() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let orca = idx(&state, "OrcA");
        // Cast Flaming Sphere at slot 3 (3d6 fire) at (3,3) (10 ft away from OrcA at (5,3)).
        cast(
            &mut state,
            "Lyra",
            "flaming-sphere",
            &["3,3"],
            Some(3),
            None,
            false,
            &mut FixedRng(1),
        )
        .expect("Flaming Sphere slot 3 casts");
        let zone_id = state
            .zones
            .iter()
            .find(|z| z.ability == "flaming-sphere")
            .expect("flaming-sphere zone exists")
            .id
            .clone();

        // Next round Bonus Action: move sphere into OrcA's square (5,3) -> triggers on_enter (3d6 fire, DEX save fails on 2).
        state.round = 2;
        reset_turn(&mut state, "Lyra");
        let hp_before = state.combatants[orca].hp;
        let plan = engine::plan_move_zone(&state, &zone_id, "5,3")
            .expect("plan Flaming Sphere move into OrcA");
        let mut log = Vec::new();
        engine::apply_move_zone(&mut state, &plan, &mut SeqRng::new(&[2, 4, 4, 4]), &mut log)
            .expect("Flaming Sphere moves into OrcA");
        assert_eq!(
            state.combatants[orca].hp,
            hp_before - 12,
            "{ruleset}: slot 3 Flaming Sphere ram deals 3d6 (12) fire: {}",
            log.join("\n")
        );
    }
}

// 3. Hideous Laughter: prone + incapacitated; 2024 upcasts +1 target/slot, 2014 rejects multi-target.
#[test]
fn j2_1_hideous_laughter_2014_vs_2024_upcast_targets() {
    // 2014: single target works; 2 targets at slot 2 fails closed.
    {
        let mut state = build_state("2014");
        let err = cast(
            &mut state,
            "Lyra",
            "hideous-laughter",
            &["OrcA", "OrcB"],
            Some(2),
            None,
            false,
            &mut FixedRng(2),
        )
        .expect_err("2014 Hideous Laughter does not scale targets with slot");
        assert!(
            !err.to_string().is_empty(),
            "2014 multi-target must fail closed"
        );
        assert!(!state.combatants[idx(&state, "Lyra")].action_used);

        cast(
            &mut state,
            "Lyra",
            "hideous-laughter",
            &["OrcA"],
            None,
            None,
            false,
            &mut FixedRng(2),
        )
        .expect("2014 Hideous Laughter single target");
        assert!(has_cond(&state, "OrcA", "hideous-laughter"));
        assert!(has_cond(&state, "OrcA", "prone"));
        assert!(has_cond(&state, "OrcA", "incapacitated"));
    }

    // 2024: slot 2 hits both OrcA and OrcB.
    {
        let mut state = build_state("2024");
        cast(
            &mut state,
            "Lyra",
            "hideous-laughter",
            &["OrcA", "OrcB"],
            Some(2),
            None,
            false,
            &mut FixedRng(2),
        )
        .expect("2024 Hideous Laughter slot 2 hits 2 targets");
        assert!(has_cond(&state, "OrcA", "hideous-laughter"));
        assert!(has_cond(&state, "OrcB", "hideous-laughter"));
    }
}

// 4. Blink: non-concentration, emits edition-accurate end-of-turn reminder (d20 vs d6).
#[test]
fn j2_1_blink_condition_and_end_of_turn_reminder() {
    for (ruleset, expected_cond, expected_die) in [
        ("2014", "blinking-2014", "1d20"),
        ("2024", "blinking-2024", "1d6"),
    ] {
        let mut state = build_state(ruleset);
        cast(
            &mut state,
            "Lyra",
            "blink",
            &[],
            None,
            None,
            false,
            &mut FixedRng(1),
        )
        .expect("Blink casts");
        assert!(!has_cond(&state, "Lyra", "concentrating"));
        assert!(has_cond(&state, "Lyra", expected_cond));

        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut FixedRng(10), &mut log).expect("end turn");
        let joined = log.join("\n");
        assert!(
            joined.contains(expected_die),
            "{ruleset}: Blink end-of-turn reminder mentions {expected_die}: {joined}"
        );
    }
}

// 5. Remove Curse: clears bestow-curse-* conditions on touched target.
#[test]
fn j2_1_remove_curse_clears_bestow_curse() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        // Apply bestow-curse-attack to Bram.
        let mut log = Vec::new();
        engine::add_condition(
            &mut state,
            "Bram",
            "bestow-curse-attack",
            &engine::AddConditionOptions::default(),
            &mut FixedRng(1),
            &mut log,
        )
        .expect("curse Bram");
        assert!(has_cond(&state, "Bram", "bestow-curse-attack"));

        cast(
            &mut state,
            "Lyra",
            "remove-curse",
            &["Bram"],
            None,
            None,
            false,
            &mut FixedRng(1),
        )
        .expect("Remove Curse casts");
        assert!(
            !has_cond(&state, "Bram", "bestow-curse-attack"),
            "{ruleset}: Remove Curse clears bestow-curse-attack"
        );
    }
}

#[test]
fn j2_1_remove_curse_clears_bestow_curse_option4_rider() {
    for ruleset in EDITIONS {
        let mut registry = load_edition(ruleset);
        let scene: Scene = parse(serde_json::json!({
            "id": "j2-curse-arena",
            "name": "J2 Curse Arena",
            "mode": "grid",
            "light": "bright",
            "grid": {
                "cell": 5,
                "legend": {".": {}},
                "rows": [
                    "..........",
                    "..........",
                    ".........."
                ]
            },
            "zones": [{"id": "arena", "name": "Arena"}]
        }));
        registry.scenes.insert(scene.id.clone(), scene, source());

        let warlock: Creature = parse(serde_json::json!({
            "id": "j2-warlock",
            "name": "Malakor",
            "side": "enemy",
            "level": 5,
            "ac": 13,
            "hp": 50,
            "speed": {"walk": 30},
            "prof": 3,
            "spellcasting": {"ability": "cha"},
            "abilities": {"str": 10, "dex": 12, "con": 12, "int": 10, "wis": 10, "cha": 18},
            "resources": {
                "spell-slot-3": {"max": 2, "recharge": "long"}
            },
            "attacks": [
                {"id": "dagger", "name": "Dagger", "kind": "melee", "reach": 5, "to_hit": 10, "damage": [{"dice": "1d4", "type": "piercing"}]}
            ],
            "actions": [
                {"ref": "bestow-curse"}
            ]
        }));
        registry
            .creatures
            .insert(warlock.id.clone(), warlock, source());

        let cleric: Creature = parse(serde_json::json!({
            "id": "j2-cleric",
            "name": "Sera",
            "side": "party",
            "level": 5,
            "ac": 16,
            "hp": 50,
            "speed": {"walk": 30},
            "prof": 3,
            "spellcasting": {"ability": "wis"},
            "abilities": {"str": 12, "dex": 10, "con": 14, "int": 10, "wis": 18, "cha": 12},
            "resources": {
                "spell-slot-3": {"max": 2, "recharge": "long"}
            },
            "actions": [
                {"ref": "remove-curse"}
            ]
        }));
        registry
            .creatures
            .insert(cleric.id.clone(), cleric, source());

        let fighter: Creature = parse(serde_json::json!({
            "id": "j2-fighter",
            "name": "Bram",
            "side": "party",
            "ac": 10,
            "hp": 80,
            "speed": {"walk": 30},
            "abilities": {"str": 16, "dex": 10, "con": 14, "int": 10, "wis": 10, "cha": 10}
        }));
        registry
            .creatures
            .insert(fighter.id.clone(), fighter, source());

        let encounter: Encounter = parse(serde_json::json!({
            "id": "j2-curse-fight",
            "name": "J2 Curse Fight",
            "scene": "j2-curse-arena",
            "members": [
                {"creature": "j2-warlock", "name": "Malakor", "pos": [2, 1]},
                {"creature": "j2-fighter", "name": "Bram", "pos": [3, 1]},
                {"creature": "j2-cleric", "name": "Sera", "pos": [4, 1]}
            ]
        }));
        registry
            .encounters
            .insert(encounter.id.clone(), encounter, source());

        let mut state = EncounterState::from_encounter(
            registry,
            &NewEncounter {
                encounter: "j2-curse-fight".to_string(),
                party: Vec::new(),
                party_zone: None,
                adds: Vec::new(),
                in_lair: false,
            },
        )
        .expect("curse encounter builds");
        state.round = 1;
        state.initiative = (0..state.combatants.len()).collect();
        state.turn = 0;

        // Malakor casts Bestow Curse --option 4 on Bram (Bram fails WIS save).
        cast(
            &mut state,
            "Malakor",
            "bestow-curse",
            &["Bram"],
            None,
            Some(4),
            false,
            &mut FixedRng(2),
        )
        .expect("Bestow Curse option 4 casts");
        assert!(has_cond(&state, "Bram", "bestow-curse-necrotic"));
        assert!(has_cond(&state, "Malakor", "bestow-curse-rider"));

        // Sera casts Remove Curse on Bram -> must clear BOTH bestow-curse-necrotic AND Malakor's bestow-curse-rider.
        cast(
            &mut state,
            "Sera",
            "remove-curse",
            &["Bram"],
            None,
            None,
            false,
            &mut FixedRng(1),
        )
        .expect("Remove Curse casts on Bram");
        assert!(
            !has_cond(&state, "Bram", "bestow-curse-necrotic"),
            "{ruleset}: Remove Curse clears bestow-curse-necrotic on Bram"
        );
        assert!(
            !has_cond(&state, "Malakor", "bestow-curse-rider"),
            "{ruleset}: Remove Curse must also clear Malakor's linked bestow-curse-rider"
        );

        // Follow-up dagger hit by Malakor on Bram must deal ONLY weapon damage (3 piercing), no +1d8 necrotic!
        reset_turn(&mut state, "Malakor");
        let bram_hp_before = state.combatants[idx(&state, "Bram")].hp;
        let mut atk_log = Vec::new();
        engine::attack(
            &mut state,
            "Malakor",
            "Bram",
            "dagger",
            &engine::AttackOptions::default(),
            &mut SeqRng::new(&[10, 3, 6]),
            &mut atk_log,
        )
        .expect("Malakor dagger attacks Bram");
        assert_eq!(
            state.combatants[idx(&state, "Bram")].hp,
            bram_hp_before - 3,
            "{ruleset}: uncursed Bram should not take extra +1d8 necrotic damage: {}",
            atk_log.join("\n")
        );
    }
}

// 6. Daylight: dispels overlapping magical darkness <= level 3, leaves level 4+ intact.
#[test]
fn j2_1_daylight_dispels_magical_darkness_up_to_level_3_only() {
    for ruleset in EDITIONS {
        // Case A: Darkness cast at slot 2 -> dispelled by overlapping Daylight.
        {
            let mut state = build_state(ruleset);
            cast(
                &mut state,
                "Lyra",
                "darkness",
                &["5,3"],
                Some(2),
                None,
                false,
                &mut FixedRng(1),
            )
            .expect("Darkness L2 casts");
            assert_eq!(state.zones.len(), 1);

            reset_turn(&mut state, "Lyra");
            let log = cast(
                &mut state,
                "Lyra",
                "daylight",
                &["5,3"],
                Some(3),
                None,
                false,
                &mut FixedRng(1),
            )
            .expect("Daylight casts");
            assert!(
                !state.zones.iter().any(|z| z.ability == "darkness"),
                "{ruleset}: Daylight must dispel overlapping L2 Darkness: {}",
                log.join("\n")
            );
            assert!(state.zones.iter().any(|z| z.ability == "daylight"));
        }

        // Case B: Darkness upcast at slot 4 -> NOT dispelled by Daylight!
        {
            let mut state = build_state(ruleset);
            cast(
                &mut state,
                "Lyra",
                "darkness",
                &["5,3"],
                Some(4),
                None,
                false,
                &mut FixedRng(1),
            )
            .expect("Darkness L4 casts");
            reset_turn(&mut state, "Lyra");
            cast(
                &mut state,
                "Lyra",
                "daylight",
                &["5,3"],
                Some(3),
                None,
                false,
                &mut FixedRng(1),
            )
            .expect("Daylight casts");
            assert!(
                state.zones.iter().any(|z| z.ability == "darkness"),
                "{ruleset}: Daylight must NOT dispel L4 Darkness"
            );
        }
    }
}

// 7. True Strike: 2014 concentration advantage vs 2024 radiant attack cantrip scaling.
#[test]
fn j2_1_true_strike_2014_advantage_vs_2024_radiant_cantrip() {
    // 2014: concentration + true-strike-2014 condition.
    {
        let mut state = build_state("2014");
        cast(
            &mut state,
            "Lyra",
            "true-strike",
            &["OrcA"],
            None,
            None,
            false,
            &mut FixedRng(1),
        )
        .expect("2014 True Strike casts");
        assert!(has_cond(&state, "Lyra", "concentrating"));
        assert!(has_cond(&state, "Lyra", "true-strike-2014"));
    }

    // 2024: level 5 Lyra adjacent to OrcA casts True Strike (non-concentration) -> attack roll +7 hits AC 13, deals 2d6(4+5)+INT(4)=13 radiant!
    {
        let mut state = build_state("2024");
        let lyra = idx(&state, "Lyra");
        state.combatants[lyra].set_cell(4, 3, "arena");
        let orca = idx(&state, "OrcA");
        let hp_before = state.combatants[orca].hp;
        let log = cast(
            &mut state,
            "Lyra",
            "true-strike",
            &["OrcA"],
            None,
            None,
            false,
            &mut SeqRng::new(&[10, 4, 5]),
        )
        .expect("2024 True Strike hits");
        assert!(!has_cond(&state, "Lyra", "concentrating"));
        assert_eq!(
            state.combatants[orca].hp,
            hp_before - 13,
            "2024 L5 True Strike deals 2d6(4+5)+INT(4)=13 radiant: {}",
            log.join("\n")
        );
    }
}

// 8. 2024-only SRD 5.2.1 combat spells: chromatic-orb, dissonant-whispers, sorcerous-burst, starry-wisp.
#[test]
fn j2_1_2024_only_srd_combat_spells() {
    let mut state = build_state("2024");
    let orca = idx(&state, "OrcA");

    // Chromatic Orb: fails closed without --materials-ok (50 GP diamond), zero slot/action spend!
    let slot2_before = state.combatants[idx(&state, "Lyra")].resources["spell-slot-2"].current;
    let err = cast(
        &mut state,
        "Lyra",
        "chromatic-orb",
        &["OrcA"],
        Some(2),
        Some(1),
        false,
        &mut FixedRng(5),
    )
    .expect_err("Chromatic Orb requires 50 GP diamond");
    assert!(err.to_string().contains("50"), "{err}");
    assert!(!state.combatants[idx(&state, "Lyra")].action_used);
    assert_eq!(
        state.combatants[idx(&state, "Lyra")].resources["spell-slot-2"].current,
        slot2_before
    );

    // Chromatic Orb at slot 2 with --materials-ok and --option 3 (Fire) -> 4d8 fire!
    let hp_before = state.combatants[orca].hp;
    let log = cast(
        &mut state,
        "Lyra",
        "chromatic-orb",
        &["OrcA"],
        Some(2),
        Some(3),
        true,
        &mut SeqRng::new(&[12, 5, 5, 5, 5]),
    )
    .expect("Chromatic Orb slot 2 hits");
    assert_eq!(
        state.combatants[orca].hp,
        hp_before - 20,
        "Chromatic Orb slot 2 deals 4d8 (20) fire: {}",
        log.join("\n")
    );

    // Dissonant Whispers at slot 2: 4d6 psychic on failed WIS save.
    reset_turn(&mut state, "Lyra");
    let hp_mid = state.combatants[orca].hp;
    let log = cast(
        &mut state,
        "Lyra",
        "dissonant-whispers",
        &["OrcA"],
        Some(2),
        None,
        false,
        &mut SeqRng::new(&[2, 3, 3, 3, 3]),
    )
    .expect("Dissonant Whispers casts");
    assert_eq!(
        state.combatants[orca].hp,
        hp_mid - 12,
        "Dissonant Whispers slot 2 deals 4d6 (12) psychic: {}",
        log.join("\n")
    );

    // Sorcerous Burst (level 5 cantrip scaling -> 2d8) with --option 4 (Lightning).
    reset_turn(&mut state, "Lyra");
    let hp_mid2 = state.combatants[orca].hp;
    let log = cast(
        &mut state,
        "Lyra",
        "sorcerous-burst",
        &["OrcA"],
        None,
        Some(4),
        false,
        &mut SeqRng::new(&[12, 6, 4]),
    )
    .expect("Sorcerous Burst hits");
    assert_eq!(
        state.combatants[orca].hp,
        hp_mid2 - 10,
        "L5 Sorcerous Burst deals 2d8 (10) lightning: {}",
        log.join("\n")
    );

    // Starry Wisp (level 5 cantrip scaling -> 2d8 radiant + starry-wisp-lit condition).
    reset_turn(&mut state, "Lyra");
    let hp_mid3 = state.combatants[orca].hp;
    let log = cast(
        &mut state,
        "Lyra",
        "starry-wisp",
        &["OrcA"],
        None,
        None,
        false,
        &mut SeqRng::new(&[12, 5, 3]),
    )
    .expect("Starry Wisp hits");
    assert_eq!(
        state.combatants[orca].hp,
        hp_mid3 - 8,
        "L5 Starry Wisp deals 2d8 (8) radiant: {}",
        log.join("\n")
    );
    assert!(has_cond(&state, "OrcA", "starry-wisp-lit"));
}
