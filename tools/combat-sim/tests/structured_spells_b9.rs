//! Wave B9 structured battlefield control & protection spells tests:
//! - `entangle`: 2014 (includes caster) vs 2024 (`exclude_caster: true`), difficult terrain,
//!   STR save -> `restrained`, and escape action.
//! - `grease`: non-concentration, difficult terrain, `on_appear` / `on_enter` / `on_turn_end`
//!   DEX save -> `prone`.
//! - `barkskin`: 2014 (action + concentration, AC floor 16) vs 2024 (bonus + non-concentration,
//!   AC floor 17), preserving higher existing AC, plus `ModifierEffect::Minimum` validation.
//! - `beacon-of-hope`: WIS save advantage, death save advantage (`ModifierApplies::DeathSave`),
//!   and maximized healing (`ModifierEffect::Maximize`) on both spell and direct healing.
//! - `death-ward`: lethal damage clamps to 1 HP and consumes condition (second lethal hit drops
//!   to 0 HP normally); `KillEffect` (Power Word Kill) is negated and consumes condition.

use combat_sim::content::schema::{ConditionDef, Creature, Encounter, Scene};
use combat_sim::content::{self, ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::{seeded_rng, DiceRng};
use combat_sim::engine::{self, AttackOptions, MoveTarget, UseOptions};
use combat_sim::space::{CellPos, Facing, Footprint, Position, SpatialPose};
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
    ContentSource::new("synthetic-b9", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic B9 content should deserialize")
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
        "id": "b9-grid",
        "name": "B9 Arena",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec![".".repeat(20); 12]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    // Caster: WIS 18 (+4 spell_mod, DC 15).
    let caster: Creature = from_value(json!({
        "id": "b9-caster",
        "name": "Lyra",
        "kind": "pc",
        "side": "party",
        "level": 9,
        "ac": 12,
        "hp": 50,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 3,
        "abilities": {"str": 10, "dex": 12, "con": 14, "int": 12, "wis": 18, "cha": 10},
        "spellcasting": {"ability": "wis", "dc": 15, "attack": 7},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"},
            "spell-slot-2": {"max": 3, "recharge": "long"},
            "spell-slot-3": {"max": 3, "recharge": "long"},
            "spell-slot-4": {"max": 3, "recharge": "long"}
        },
        "actions": [
            {"ref": "entangle"},
            {"ref": "grease"},
            {"ref": "barkskin"},
            {"ref": "beacon-of-hope"},
            {"ref": "death-ward"},
            {"ref": "cure-wounds"},
            {"ref": "bless"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    // Low-AC ally (AC 12, HP 30) for Barkskin / Beacon of Hope / Death Ward.
    let ally: Creature = from_value(json!({
        "id": "b9-ally",
        "name": "Tarin",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 12,
        "hp": 30,
        "speed": {"walk": 30},
        "init_bonus": 1,
        "prof": 3,
        "abilities": {"str": 14, "dex": 12, "con": 12, "int": 10, "wis": 10, "cha": 10}
    }));
    registry.creatures.insert(ally.id.clone(), ally, source());

    // High-AC ally (AC 19) to verify Barkskin preserves higher AC.
    let tank: Creature = from_value(json!({
        "id": "b9-tank",
        "name": "Vex",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 19,
        "hp": 50,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "prof": 3,
        "abilities": {"str": 16, "dex": 10, "con": 14, "int": 10, "wis": 10, "cha": 10}
    }));
    registry.creatures.insert(tank.id.clone(), tank, source());

    // Enemy 1: melee attacker + Hold Person (WIS save) + Power Word Kill (KillEffect).
    let foe: Creature = from_value(json!({
        "id": "b9-foe",
        "name": "Cultist",
        "kind": "npc",
        "side": "enemy",
        "ac": 12,
        "hp": 40,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "prof": 3,
        "abilities": {"str": 10, "dex": 10, "con": 12, "int": 12, "wis": 16, "cha": 10},
        "spellcasting": {"ability": "wis", "dc": 15, "attack": 6},
        "resources": {
            "spell-slot-2": {"max": 3, "recharge": "long"},
            "spell-slot-9": {"max": 2, "recharge": "long"}
        },
        "attacks": [
            {
                "id": "blade",
                "name": "Blade",
                "to_hit": 5,
                "kind": "melee",
                "reach": 5,
                "damage": [{"dice": "1d6+2", "type": "slashing"}]
            }
        ],
        "actions": [
            {"ref": "hold-person"},
            {"ref": "power-word-kill"}
        ]
    }));
    registry.creatures.insert(foe.id.clone(), foe, source());

    // Enemy 2: outside grease initially, will walk into grease.
    let walker: Creature = from_value(json!({
        "id": "b9-walker",
        "name": "Goblin",
        "kind": "npc",
        "side": "enemy",
        "ac": 12,
        "hp": 25,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
    }));
    registry
        .creatures
        .insert(walker.id.clone(), walker, source());

    let encounter: Encounter = from_value(json!({
        "id": "b9-fight",
        "name": "B9 Fight",
        "scene": "b9-grid",
        "party_zone": "floor",
        "members": [
            {"creature": "b9-caster", "name": "Lyra", "pos": [2, 2]},
            {"creature": "b9-ally", "name": "Tarin", "pos": [2, 3]},
            {"creature": "b9-tank", "name": "Vex", "pos": [1, 2]},
            {"creature": "b9-foe", "name": "Cultist", "pos": [3, 3]},
            {"creature": "b9-walker", "name": "Goblin", "pos": [8, 3]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b9-fight".to_string(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("B9 encounter builds");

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

fn cast(
    state: &mut EncounterState,
    who: &str,
    ability: &str,
    targets: &[&str],
    rng: &mut dyn DiceRng,
) -> anyhow::Result<Vec<String>> {
    let mut log = Vec::new();
    let opts = UseOptions {
        targets: targets.iter().map(|t| (*t).to_string()).collect(),
        ignore_components: true,
        no_reactions: true,
        ..UseOptions::default()
    };
    engine::use_ability(state, who, ability, &opts, rng, &mut log)?;
    Ok(log)
}

fn reset_turn_economy(state: &mut EncounterState, name: &str) {
    let i = idx(state, name);
    state.combatants[i].action_used = false;
    state.combatants[i].bonus_action_used = false;
    state.combatants[i].once_used.clear();
}

// ---------------------------------------------------------------------------
// 1. Entangle: 2014 vs 2024 exclude_caster, difficult terrain, restrained, escape
// ---------------------------------------------------------------------------

#[test]
fn b9_entangle_exclude_caster_difficult_terrain_and_escape() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);

        // Cast Entangle centered on Lyra at (2,2) facing East; both Lyra (2,2) and Cultist (3,3) are inside the 20-ft cube.
        let lyra = idx(&state, "Lyra");
        state.combatants[lyra].pose = Some(SpatialPose {
            cell: CellPos { x: 2, y: 2, z: 0 },
            footprint: Footprint::default(),
            facing: Some(Facing::East),
        });
        cast(&mut state, "Lyra", "entangle", &["Lyra"], &mut FixedRng(2)).expect("entangle casts");
        assert_eq!(state.zones.len(), 1, "{ruleset}: entangle zone created");
        assert!(
            state.zones[0]
                .tags
                .contains(&combat_sim::content::schema::ZoneTag::DifficultTerrain),
            "{ruleset}: entangle zone is difficult terrain"
        );
        assert!(
            has_cond(&state, "Cultist", "restrained"),
            "{ruleset}: Cultist fails STR save and is restrained"
        );
        if ruleset == "2014" {
            assert!(
                has_cond(&state, "Lyra", "restrained"),
                "2014: caster inside Entangle cube must save and is restrained on fail"
            );
        } else {
            assert!(
                !has_cond(&state, "Lyra", "restrained"),
                "2024: exclude_caster skips caster on Entangle on_appear"
            );
        }

        // Cultist takes the escape action (STR check vs DC 15): roll 18 succeeds and frees Cultist.
        let zone_id = state.zones[0].id.clone();
        let plan = engine::plan_escape_zone(&state, &zone_id, "Cultist").expect("escape plan");
        let mut log = Vec::new();
        engine::apply_escape_zone(&mut state, &plan, &mut FixedRng(18), &mut log)
            .expect("escape resolves");
        assert!(
            !has_cond(&state, "Cultist", "restrained"),
            "{ruleset}: successful STR check frees Cultist from Entangle"
        );
    }
}

// ---------------------------------------------------------------------------
// 2. Grease: non-concentration, difficult terrain, on_appear / on_enter / on_turn_end
// ---------------------------------------------------------------------------

#[test]
fn b9_grease_non_concentration_and_all_three_prone_triggers() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);

        // Hold concentration on Bless first to prove Grease does not break it.
        cast(&mut state, "Lyra", "bless", &["Tarin"], &mut FixedRng(10)).expect("bless casts");
        assert!(has_cond(&state, "Tarin", "blessed"));

        // Cast Grease centered on Cultist at (3,3) (10-ft cube covers cells around (3,3)).
        reset_turn_economy(&mut state, "Lyra");
        cast(&mut state, "Lyra", "grease", &["Cultist"], &mut FixedRng(2)).expect("grease casts");
        assert_eq!(state.zones.len(), 1, "{ruleset}: grease zone created");
        assert!(
            !state.zones[0].concentration,
            "{ruleset}: grease is non-concentration"
        );
        assert!(
            has_cond(&state, "Tarin", "blessed"),
            "{ruleset}: non-concentration grease preserves Bless"
        );
        assert!(
            has_cond(&state, "Cultist", "prone"),
            "{ruleset}: on_appear DEX save fail knocks Cultist prone"
        );

        // Remove prone from Cultist, then end Cultist's turn inside Grease -> on_turn_end knocks prone again.
        let mut log = Vec::new();
        engine::remove_condition(&mut state, "Cultist", "prone", &mut log).expect("clear prone");
        assert!(!has_cond(&state, "Cultist", "prone"));
        let cultist = idx(&state, "Cultist");
        state.turn = cultist;
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut FixedRng(2), &mut log).expect("end Cultist turn");
        assert!(
            has_cond(&state, "Cultist", "prone"),
            "{ruleset}: on_turn_end DEX save fail knocks Cultist prone"
        );

        // Goblin at (8,3) walks into Grease at (4,3) -> on_enter DEX save fail knocks Goblin prone.
        let goblin = idx(&state, "Goblin");
        state.combatants[goblin].pos = Some(Position::cell(5, 3));
        state.combatants[goblin].pose = None;
        state.combatants[goblin].speed_left = 30;
        let mut log = Vec::new();
        engine::move_to(
            &mut state,
            "Goblin",
            &MoveTarget::Cell(4, 3),
            true,
            &mut FixedRng(2),
            &mut log,
        )
        .expect("Goblin moves into Grease");
        assert!(
            has_cond(&state, "Goblin", "prone"),
            "{ruleset}: on_enter DEX save fail knocks Goblin prone"
        );
    }
}

// ---------------------------------------------------------------------------
// 3. Barkskin: 2014 AC 16 (action+conc) vs 2024 AC 17 (bonus+non-conc) + higher AC preserved
// ---------------------------------------------------------------------------

#[test]
fn b9_barkskin_ac_floor_editions_and_higher_ac_preserved() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(9);

        // Hold concentration on Bless first.
        cast(&mut state, "Lyra", "bless", &["Tarin"], &mut rng).expect("bless casts");
        assert!(has_cond(&state, "Tarin", "blessed"));

        reset_turn_economy(&mut state, "Lyra");
        cast(&mut state, "Lyra", "barkskin", &["Tarin"], &mut rng).expect("barkskin casts");

        let lyra = idx(&state, "Lyra");
        if ruleset == "2014" {
            assert!(
                state.combatants[lyra].action_used,
                "2014: barkskin uses action"
            );
            assert!(
                !has_cond(&state, "Tarin", "blessed"),
                "2014: barkskin concentration replaces Bless"
            );
            assert!(has_cond(&state, "Tarin", "barkskin-16"));
        } else {
            assert!(
                state.combatants[lyra].bonus_action_used,
                "2024: barkskin uses bonus action"
            );
            assert!(
                has_cond(&state, "Tarin", "blessed"),
                "2024: non-concentration barkskin preserves Bless"
            );
            assert!(has_cond(&state, "Tarin", "barkskin-17"));
        }

        // Cultist (+5 to hit) rolls 11 -> total 16:
        // - In 2014 (AC floor 16): 16 vs AC 16 HIT!
        // - In 2024 (AC floor 17): 16 vs AC 17 MISS!
        let mut log = Vec::new();
        let mut seq = SeqRng::new(&[11, 3]);
        engine::attack(
            &mut state,
            "Cultist",
            "Tarin",
            "blade",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut seq,
            &mut log,
        )
        .expect("Cultist attacks Barkskin Tarin");
        let joined = log.join("\n");
        if ruleset == "2014" {
            assert!(
                joined.contains("vs AC 12+4[Barkskin (AC 16)]=16 HIT"),
                "2014: AC raised 12 -> 16, roll 16 hits: {joined}"
            );
        } else {
            assert!(
                joined.contains("vs AC 12+5[Barkskin (AC 17)]=17 MISS"),
                "2024: AC raised 12 -> 17, roll 16 misses: {joined}"
            );
        }

        // Higher existing AC (Vex AC 19) is preserved unchanged (roll 13+5=18 vs AC 19 MISS).
        reset_turn_economy(&mut state, "Lyra");
        cast(&mut state, "Lyra", "barkskin", &["Vex"], &mut rng).expect("barkskin on Vex");
        let cultist = idx(&state, "Cultist");
        state.combatants[cultist].pos = Some(Position::cell(2, 2));
        state.combatants[cultist].pose = None;
        reset_turn_economy(&mut state, "Cultist");
        let mut log = Vec::new();
        let mut seq = SeqRng::new(&[13, 3]);
        engine::attack(
            &mut state,
            "Cultist",
            "Vex",
            "blade",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut seq,
            &mut log,
        )
        .expect("Cultist attacks Vex");
        let joined = log.join("\n");
        assert!(
            joined.contains("vs AC 19 MISS"),
            "{ruleset}: Barkskin does not lower or alter AC 19: {joined}"
        );
    }
}

#[test]
fn b9_validator_checks_minimum_modifier_rules() {
    let mut reg = load("2024");
    let bad_applies: ConditionDef = from_value(json!({
        "id": "bad-min-applies",
        "modifiers": [{"applies": "speed", "effect": "minimum", "value": 30}]
    }));
    let bad_missing_val: ConditionDef = from_value(json!({
        "id": "bad-min-no-val",
        "modifiers": [{"applies": "ac", "effect": "minimum"}]
    }));
    reg.conditions
        .insert(bad_applies.id.clone(), bad_applies, source());
    reg.conditions
        .insert(bad_missing_val.id.clone(), bad_missing_val, source());
    let report = content::check::check(&reg);
    let errors: Vec<&str> = report.errors().map(|e| e.message.as_str()).collect();
    assert!(
        errors
            .iter()
            .any(|m| m.contains("only supported with `applies: ac`")),
        "expected applies: ac error, got: {errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|m| m.contains("requires a numeric `value`")),
        "expected missing value error, got: {errors:?}"
    );
}

// ---------------------------------------------------------------------------
// 4. Beacon of Hope: WIS save advantage, death save advantage, maximized healing
// ---------------------------------------------------------------------------

#[test]
fn b9_beacon_of_hope_wis_save_death_save_and_maximized_healing() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(11);

        cast(&mut state, "Lyra", "beacon-of-hope", &["Tarin"], &mut rng)
            .expect("beacon-of-hope casts");
        assert!(has_cond(&state, "Tarin", "beacon-of-hope"));

        // 1) WIS save advantage: Cultist casts Hold Person on Tarin (rolls 3, 18 -> keeps 18 -> PASS).
        let log = cast(
            &mut state,
            "Cultist",
            "hold-person",
            &["Tarin"],
            &mut SeqRng::new(&[3, 18]),
        )
        .expect("hold-person resolves");
        let joined = log.join("\n");
        assert!(
            joined.contains("adv:") && joined.contains("Beacon of Hope") && joined.contains("PASS"),
            "{ruleset}: WIS save has advantage from Beacon of Hope: {joined}"
        );
        assert!(!has_cond(&state, "Tarin", "paralyzed"));

        // 2) Maximized spell healing: Cure Wounds (2014: 1d8+4 -> 12; 2024: 2d8+4 -> 20).
        let tarin = idx(&state, "Tarin");
        state.combatants[tarin].hp = 5;
        reset_turn_economy(&mut state, "Lyra");
        let log = cast(
            &mut state,
            "Lyra",
            "cure-wounds",
            &["Tarin"],
            &mut FixedRng(1), // would roll 1s if not maximized
        )
        .expect("cure-wounds casts");
        let joined = log.join("\n");
        let expected_heal = if ruleset == "2014" { 12 } else { 20 };
        assert_eq!(
            state.combatants[tarin].hp,
            5 + expected_heal,
            "{ruleset}: cure-wounds maximized ({expected_heal}): {joined}"
        );
        assert!(
            joined.contains("maximized[Beacon of Hope]"),
            "{ruleset}: log notes maximized healing: {joined}"
        );

        // 3) Maximized direct healing (`engine::heal` 2d6+2 -> 14 even with FixedRng(1)).
        state.combatants[tarin].hp = 10;
        let mut log = Vec::new();
        engine::heal(
            &mut state,
            "Tarin",
            "2d6+2",
            None,
            &mut FixedRng(1),
            &mut log,
        )
        .expect("direct heal resolves");
        assert_eq!(
            state.combatants[tarin].hp, 24,
            "{ruleset}: direct heal 2d6+2 maximized to 14: {:?}",
            log
        );

        // 4) Death save advantage: drop Tarin to 0 HP and roll death save (rolls 2, 15 -> keeps 15 -> success).
        state.combatants[tarin].hp = 0;
        let mut log = Vec::new();
        engine::death_save(&mut state, "Tarin", &mut SeqRng::new(&[2, 15]), &mut log)
            .expect("death save resolves");
        let joined = log.join("\n");
        assert!(
            joined.contains("adv:") && joined.contains("Beacon of Hope"),
            "{ruleset}: death save has advantage from Beacon of Hope: {joined}"
        );
        assert_eq!(state.combatants[tarin].death_saves.successes, 1);
    }
}

// ---------------------------------------------------------------------------
// 5. Death Ward: lethal damage -> 1 HP + consumed; KillEffect negated + consumed
// ---------------------------------------------------------------------------

#[test]
fn b9_death_ward_prevents_drop_to_zero_and_negates_kill_effect() {
    for ruleset in EDITIONS {
        // Part A: lethal damage clamps to 1 HP and consumes Death Ward; second lethal hit drops to 0.
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(13);

        cast(&mut state, "Lyra", "death-ward", &["Tarin"], &mut rng).expect("death-ward casts");
        assert!(has_cond(&state, "Tarin", "death-ward"));

        let tarin = idx(&state, "Tarin");
        let mut log = Vec::new();
        engine::damage(
            &mut state,
            "Tarin",
            "50",
            Some("slashing"),
            false,
            &mut rng,
            &mut log,
        )
        .expect("lethal damage resolves");
        let joined = log.join("\n");
        assert_eq!(
            state.combatants[tarin].hp, 1,
            "{ruleset}: Death Ward clamps lethal damage to 1 HP: {joined}"
        );
        assert!(
            !has_cond(&state, "Tarin", "death-ward"),
            "{ruleset}: Death Ward consumed on trigger"
        );
        assert!(
            !has_cond(&state, "Tarin", "unconscious"),
            "{ruleset}: target did not fall unconscious"
        );
        assert!(
            joined.contains("drops to 1 HP instead of 0 HP (Death Ward)"),
            "{ruleset}: clear Death Ward log: {joined}"
        );

        // Second lethal hit drops Tarin to 0 HP normally.
        let mut log = Vec::new();
        engine::damage(
            &mut state,
            "Tarin",
            "10",
            Some("slashing"),
            false,
            &mut rng,
            &mut log,
        )
        .expect("second lethal damage resolves");
        assert_eq!(
            state.combatants[tarin].hp, 0,
            "{ruleset}: second lethal hit drops to 0 HP"
        );

        // Part B: KillEffect (Power Word Kill on 30-HP Tarin) is negated and consumes Death Ward.
        let mut state = build_state(ruleset);
        cast(&mut state, "Lyra", "death-ward", &["Tarin"], &mut rng).expect("death-ward casts");
        let log = cast(
            &mut state,
            "Cultist",
            "power-word-kill",
            &["Tarin"],
            &mut rng,
        )
        .expect("power-word-kill casts");
        let joined = log.join("\n");
        let tarin = idx(&state, "Tarin");
        assert!(
            !state.combatants[tarin].is_dead(),
            "{ruleset}: Death Ward negates Power Word Kill: {joined}"
        );
        assert_eq!(
            state.combatants[tarin].hp, 30,
            "{ruleset}: HP untouched on negated KillEffect"
        );
        assert!(
            !has_cond(&state, "Tarin", "death-ward"),
            "{ruleset}: Death Ward consumed by KillEffect"
        );
        assert!(
            joined.contains("negates instant death (Death Ward)"),
            "{ruleset}: clear KillEffect negation log: {joined}"
        );
    }
}
