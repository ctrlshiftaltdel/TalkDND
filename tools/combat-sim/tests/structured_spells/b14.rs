//! Wave B14 integration tests: dual-edition (2014 SRD 5.1 & 2024 SRD 5.2.1)
//! wards, mobility, banishment, and spell-barrier spells:
//! `feather-fall`, `spider-climb`, `warding-bond`, `banishment`, `globe-of-invulnerability`.

use std::path::PathBuf;

use combat_sim::content::schema::{Creature, Encounter, Scene};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::{seeded_rng, DiceRng};
use combat_sim::engine::{self, FallOptions, MoveTarget, UseOptions};
use combat_sim::space::{CellPos, FlightState, SpatialPose, VerticalState};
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
        path: PathBuf::from("test-b14.yaml"),
        line: None,
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
    serde_json::from_value(value).expect("valid test fixture")
}

fn build_state(ruleset: &str) -> EncounterState {
    let mut registry = load_edition(ruleset);

    // 20x8 grid with a 10-ft elevated platform at (4, 2) for Spider Climb testing.
    let scene: Scene = parse(serde_json::json!({
        "id": "b14-arena",
        "name": "B14 Arena",
        "mode": "grid",
        "cell_height_ft": 60,
        "light": "bright",
        "grid": {
            "cell": 5,
            "legend": {
                ".": {},
                "^": {"elevation": 5}
            },
            "rows": [
                "....................",
                "....................",
                "....^...............",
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

    // Primary caster with all 5 Wave B14 spells + Magic Missile + Fireball + slots 1-7.
    let caster: Creature = parse(serde_json::json!({
        "id": "b14-caster",
        "name": "Rowan",
        "side": "party",
        "level": 13,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "prof": 5,
        "spellcasting": {"ability": "wis"},
        "abilities": {"str": 10, "dex": 14, "con": 14, "int": 14, "wis": 18, "cha": 12},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"},
            "spell-slot-2": {"max": 4, "recharge": "long"},
            "spell-slot-3": {"max": 4, "recharge": "long"},
            "spell-slot-4": {"max": 4, "recharge": "long"},
            "spell-slot-5": {"max": 4, "recharge": "long"},
            "spell-slot-6": {"max": 4, "recharge": "long"},
            "spell-slot-7": {"max": 2, "recharge": "long"}
        },
        "actions": [
            {"ref": "feather-fall"},
            {"ref": "spider-climb"},
            {"ref": "warding-bond"},
            {"ref": "banishment"},
            {"ref": "globe-of-invulnerability"},
            {"ref": "magic-missile"},
            {"ref": "fireball"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let ally1: Creature = parse(serde_json::json!({
        "id": "b14-ally1",
        "name": "Dara",
        "side": "party",
        "ac": 15,
        "hp": 60,
        "speed": {"walk": 30},
        "prof": 3,
        "abilities": {"str": 14, "dex": 12, "con": 14, "int": 10, "wis": 12, "cha": 10}
    }));
    registry.creatures.insert(ally1.id.clone(), ally1, source());

    let ally2: Creature = parse(serde_json::json!({
        "id": "b14-ally2",
        "name": "Finn",
        "side": "party",
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "prof": 3,
        "abilities": {"str": 10, "dex": 14, "con": 12, "int": 10, "wis": 10, "cha": 10}
    }));
    registry.creatures.insert(ally2.id.clone(), ally2, source());

    let bandit: Creature = parse(serde_json::json!({
        "id": "b14-bandit",
        "name": "Bandit",
        "side": "enemy",
        "ac": 12,
        "hp": 50,
        "speed": {"walk": 30},
        "abilities": {"str": 12, "dex": 12, "con": 10, "int": 10, "wis": 10, "cha": 8}
    }));
    registry
        .creatures
        .insert(bandit.id.clone(), bandit, source());

    let enemy_mage: Creature = parse(serde_json::json!({
        "id": "b14-mage",
        "name": "Mage",
        "side": "enemy",
        "level": 13,
        "ac": 12,
        "hp": 60,
        "speed": {"walk": 30},
        "prof": 5,
        "spellcasting": {"ability": "int"},
        "abilities": {"str": 8, "dex": 12, "con": 12, "int": 18, "wis": 12, "cha": 8},
        "resources": {
            "spell-slot-3": {"max": 4, "recharge": "long"},
            "spell-slot-6": {"max": 4, "recharge": "long"}
        },
        "actions": [
            {"ref": "fireball"},
            {"ref": "disintegrate"}
        ]
    }));
    registry
        .creatures
        .insert(enemy_mage.id.clone(), enemy_mage, source());

    let encounter: Encounter = parse(serde_json::json!({
        "id": "b14-fight",
        "name": "B14 Test Fight",
        "scene": "b14-arena",
        "members": [
            {"creature": "b14-caster", "name": "Rowan", "pos": [2, 2]},
            {"creature": "b14-ally1", "name": "Dara", "pos": [3, 2]},
            {"creature": "b14-ally2", "name": "Finn", "pos": [2, 3]},
            {"creature": "b14-bandit", "name": "Bandit", "pos": [5, 2]},
            {"creature": "b14-mage", "name": "Mage", "pos": [10, 2]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b14-fight".to_string(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("B14 encounter builds");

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
    material: Option<&str>,
    rng: &mut dyn DiceRng,
) -> anyhow::Result<Vec<String>> {
    let mut log = Vec::new();
    let opts = UseOptions {
        targets: targets.iter().map(|t| (*t).to_string()).collect(),
        slot_level: slot,
        material: material.map(ToString::to_string),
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
    state.combatants[i].reaction_round = None;
    state.combatants[i].once_used.clear();
    state.combatants[i].speed_left = 30;
}

// ---------------------------------------------------------------------------
// 1. Feather Fall: Reaction up to 5 targets; negates fall damage & prone, ends on landing
// ---------------------------------------------------------------------------

#[test]
fn b14_feather_fall_reaction_multi_target_and_safe_landing() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let rowan = idx(&state, "Rowan");
        let dara = idx(&state, "Dara");

        cast(
            &mut state,
            "Rowan",
            "feather-fall",
            &["Dara", "Finn"],
            None,
            None,
            &mut FixedRng(4),
        )
        .expect("Feather Fall casts as reaction");
        assert!(state.combatants[rowan].reaction_round.is_some());
        assert!(has_cond(&state, "Dara", "feather-fall"));
        assert!(has_cond(&state, "Finn", "feather-fall"));

        // Place Dara 30 ft aloft and resolve a fall -> 0 damage, no prone, condition ends!
        state.combatants[dara].vertical = Some(VerticalState {
            flight: FlightState::Flying,
            altitude_ft: 30,
            fall_distance_ft: 0,
        });
        state.combatants[dara].pose = Some(SpatialPose {
            cell: CellPos { x: 3, y: 2, z: 30 },
            footprint: state.combatants[dara].spatial_footprint(),
            facing: None,
        });
        let hp_before = state.combatants[dara].hp;
        let mut log = Vec::new();
        let report = engine::apply_fall(
            &mut state,
            "Dara",
            &FallOptions::default(),
            &mut FixedRng(6),
            &mut log,
        )
        .expect("fall resolves")
        .expect("fall report");
        assert_eq!(report.damage_taken, 0, "{ruleset}: 0 fall damage");
        assert_eq!(state.combatants[dara].hp, hp_before);
        assert!(
            !has_cond(&state, "Dara", "prone"),
            "{ruleset}: lands on feet (no prone)"
        );
        assert!(
            !has_cond(&state, "Dara", "feather-fall"),
            "{ruleset}: feather-fall ends on landing"
        );
    }
}

// ---------------------------------------------------------------------------
// 2. Spider Climb: grants climb speed = walk speed & hands-free climb; 2024 upcast +1 target
// ---------------------------------------------------------------------------

#[test]
fn b14_spider_climb_climb_speed_and_2024_upcast() {
    // 2014: zone scene with a 10-ft sheer cliff (DC 25 climb). Spider Climb skips
    // the Athletics check and pays 0 extra climb movement (10 ft instead of 20 ft).
    {
        let mut registry = load_edition("2014");
        let cliff_scene: Scene = parse(serde_json::json!({
            "id": "b14-cliff",
            "name": "Cliff",
            "mode": "zones",
            "zones": [
                {"id": "base", "name": "Base", "elevation": 0},
                {"id": "ledge", "name": "Ledge", "elevation": 10}
            ],
            "edges": [
                {"a": "base", "b": "ledge", "distance": 10, "climb": {"skill": "athletics", "dc": 25}}
            ]
        }));
        registry
            .scenes
            .insert(cliff_scene.id.clone(), cliff_scene, source());
        let caster: Creature = parse(serde_json::json!({
            "id": "sc-caster",
            "name": "Rowan",
            "side": "party",
            "ac": 14,
            "hp": 40,
            "speed": {"walk": 30},
            "spellcasting": {"ability": "int"},
            "abilities": {"str": 10, "dex": 12, "con": 12, "int": 16, "wis": 10, "cha": 10},
            "resources": {"spell-slot-2": {"max": 2, "recharge": "long"}},
            "actions": [{"ref": "spider-climb"}]
        }));
        registry
            .creatures
            .insert(caster.id.clone(), caster, source());
        let climber: Creature = parse(serde_json::json!({
            "id": "sc-climber",
            "name": "Dara",
            "side": "party",
            "ac": 14,
            "hp": 40,
            "speed": {"walk": 30},
            "abilities": {"str": 10, "dex": 12, "con": 12, "int": 10, "wis": 10, "cha": 10}
        }));
        registry
            .creatures
            .insert(climber.id.clone(), climber, source());
        let enc: Encounter = parse(serde_json::json!({
            "id": "sc-fight",
            "name": "Cliff Climb",
            "scene": "b14-cliff",
            "members": [
                {"creature": "sc-caster", "name": "Rowan", "zone": "base"},
                {"creature": "sc-climber", "name": "Dara", "zone": "base"}
            ]
        }));
        registry.encounters.insert(enc.id.clone(), enc, source());
        let mut state = EncounterState::from_encounter(
            registry,
            &NewEncounter {
                encounter: "sc-fight".to_string(),
                party: Vec::new(),
                party_zone: None,
                adds: Vec::new(),
                in_lair: false,
            },
        )
        .expect("cliff encounter builds");
        state.round = 1;
        state.initiative = vec![0, 1];
        state.turn = 0;

        cast(
            &mut state,
            "Rowan",
            "spider-climb",
            &["Dara"],
            None,
            None,
            &mut FixedRng(1),
        )
        .expect("2014 Spider Climb casts");
        assert!(has_cond(&state, "Dara", "spider-climb"));

        let dara = idx(&state, "Dara");
        state.turn = dara;
        state.combatants[dara].speed_left = 30;
        let mut log = Vec::new();
        engine::move_to(
            &mut state,
            "Dara",
            &MoveTarget::Zone("ledge".to_string()),
            true,
            &mut FixedRng(1),
            &mut log,
        )
        .expect("Dara climbs sheer DC 25 cliff hands-free with Spider Climb");
        assert_eq!(state.combatants[dara].zone, "ledge");
        assert_eq!(
            state.combatants[dara].speed_left,
            20,
            "Spider Climb pays 10 ft (0 extra climb penalty): {}",
            log.join("\n")
        );
    }

    // 2024: upcast at slot 3 -> 2 targets (Dara and Finn).
    {
        let mut state = build_state("2024");
        let mut rng = seeded_rng(2);
        cast(
            &mut state,
            "Rowan",
            "spider-climb",
            &["Dara", "Finn"],
            Some(3),
            None,
            &mut rng,
        )
        .expect("2024 Spider Climb upcast casts on 2 targets");
        assert!(has_cond(&state, "Dara", "spider-climb"));
        assert!(has_cond(&state, "Finn", "spider-climb"));
    }
}

// ---------------------------------------------------------------------------
// 3. Warding Bond: +1 AC/save, Resistance, shared damage, >60 ft break, recast, 0-HP end
// ---------------------------------------------------------------------------

#[test]
fn b14_warding_bond_resistance_shared_damage_and_end_triggers() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(3);
        let rowan = idx(&state, "Rowan");
        let dara = idx(&state, "Dara");

        cast(
            &mut state,
            "Rowan",
            "warding-bond",
            &["Dara"],
            None,
            Some("pair of 50 gp platinum rings"),
            &mut rng,
        )
        .expect("Warding Bond casts with 50 gp rings");
        assert!(!has_cond(&state, "Rowan", "concentrating"));
        assert!(has_cond(&state, "Dara", "warding-bond"));

        // Dara takes 20 slashing -> resisted to 10; Rowan takes 10 shared damage!
        let dara_hp = state.combatants[dara].hp;
        let rowan_hp = state.combatants[rowan].hp;
        let mut log = Vec::new();
        engine::damage(
            &mut state,
            "Dara",
            "20",
            Some("slashing"),
            false,
            &mut rng,
            &mut log,
        )
        .expect("Dara takes 20 slashing");
        assert_eq!(
            state.combatants[dara].hp,
            dara_hp - 10,
            "{ruleset}: Warding Bond grants resistance to all damage"
        );
        assert_eq!(
            state.combatants[rowan].hp,
            rowan_hp - 10,
            "{ruleset}: caster takes equal shared damage: {}",
            log.join("\n")
        );

        // Separating > 60 ft ends Warding Bond!
        state.turn = dara;
        state.combatants[dara].speed_left = 80;
        let mut log = Vec::new();
        engine::move_to(
            &mut state,
            "Dara",
            &MoveTarget::Cell(16, 2), // 70 ft from Rowan at (2,2)
            true,
            &mut rng,
            &mut log,
        )
        .expect("Dara moves 70 ft away");
        assert!(
            !has_cond(&state, "Dara", "warding-bond"),
            "{ruleset}: bond ends when separated > 60 ft: {}",
            log.join("\n")
        );

        // Recast on Finn, then drop Rowan to 0 HP -> bond ends on Finn!
        state.turn = rowan;
        reset_turn(&mut state, "Rowan");
        cast(
            &mut state,
            "Rowan",
            "warding-bond",
            &["Finn"],
            None,
            Some("pair of 50 gp platinum rings"),
            &mut rng,
        )
        .expect("Warding Bond casts on Finn");
        assert!(has_cond(&state, "Finn", "warding-bond"));

        let mut log = Vec::new();
        engine::damage(
            &mut state,
            "Rowan",
            "100",
            Some("force"),
            false,
            &mut rng,
            &mut log,
        )
        .expect("Rowan drops to 0 HP");
        assert_eq!(state.combatants[rowan].hp, 0);
        assert!(
            !has_cond(&state, "Finn", "warding-bond"),
            "{ruleset}: bond ends when caster drops to 0 HP: {}",
            log.join("\n")
        );
    }
}

// ---------------------------------------------------------------------------
// 4. Banishment: 2014 60 ft vs 2024 30 ft, untargetable, upcast, conc drop
// ---------------------------------------------------------------------------

#[test]
fn b14_banishment_editions_range_untargetable_upcast_and_conc_drop() {
    // 2014: 60-ft range works on Mage at 40 ft; upcast slot 5 banishes both Bandit & Mage.
    {
        let mut state = build_state("2014");
        cast(
            &mut state,
            "Rowan",
            "banishment",
            &["Bandit", "Mage"],
            Some(5),
            None,
            &mut FixedRng(2),
        )
        .expect("2014 Banishment slot 5 hits 2 targets up to 60 ft");
        assert!(has_cond(&state, "Bandit", "banished"));
        assert!(has_cond(&state, "Bandit", "incapacitated"));
        assert!(has_cond(&state, "Mage", "banished"));

        // Direct targeting of banished Bandit fails (untargetable).
        reset_turn(&mut state, "Rowan");
        let err = cast(
            &mut state,
            "Rowan",
            "magic-missile",
            &["Bandit"],
            None,
            None,
            &mut FixedRng(3),
        )
        .expect_err("banished target cannot be targeted");
        assert!(err.to_string().contains("untargetable"), "{err}");

        // AoE Fireball overlapping Bandit's cell skips banished Bandit!
        let bandit = idx(&state, "Bandit");
        let bandit_hp = state.combatants[bandit].hp;
        reset_turn(&mut state, "Rowan");
        cast(
            &mut state,
            "Rowan",
            "fireball",
            &["5,2"],
            None,
            None,
            &mut FixedRng(4),
        )
        .expect("Fireball resolves");
        assert_eq!(
            state.combatants[bandit].hp, bandit_hp,
            "banished creature is unaffected by battlefield AoE"
        );

        // Dropping concentration returns Bandit to the battlefield (targetable again).
        let mut log = Vec::new();
        engine::remove_condition(&mut state, "Rowan", "concentrating", &mut log)
            .expect("drop concentration");
        assert!(!has_cond(&state, "Bandit", "banished"));
        reset_turn(&mut state, "Rowan");
        cast(
            &mut state,
            "Rowan",
            "magic-missile",
            &["Bandit"],
            None,
            None,
            &mut FixedRng(3),
        )
        .expect("Bandit is targetable again after Banishment ends");
    }

    // 2024: 30-ft range rejects Mage at 40 ft (pos [10,2] vs Rowan [2,2]) and succeeds on Bandit at 15 ft.
    {
        let mut state = build_state("2024");
        let err = cast(
            &mut state,
            "Rowan",
            "banishment",
            &["Mage"],
            None,
            None,
            &mut FixedRng(2),
        )
        .expect_err("2024 Banishment rejects 40 ft (> 30 ft)");
        assert!(err.to_string().contains("out of range"), "{err}");

        reset_turn(&mut state, "Rowan");
        cast(
            &mut state,
            "Rowan",
            "banishment",
            &["Bandit"],
            None,
            None,
            &mut FixedRng(2),
        )
        .expect("2024 Banishment succeeds at 15 ft");
        assert!(has_cond(&state, "Bandit", "banished"));
    }
}

// ---------------------------------------------------------------------------
// 5. Globe of Invulnerability: blocks <= L5 from outside, allows L6, upcast L7 blocks L6
// ---------------------------------------------------------------------------

#[test]
fn b14_globe_of_invulnerability_barrier_and_upcast_threshold() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let rowan = idx(&state, "Rowan");
        let dara = idx(&state, "Dara");
        let bandit = idx(&state, "Bandit");
        let mage = idx(&state, "Mage");

        // Rowan casts Globe of Invulnerability at slot 6 (10-ft sphere around (2,2)).
        cast(
            &mut state,
            "Rowan",
            "globe-of-invulnerability",
            &[],
            None,
            None,
            &mut FixedRng(3),
        )
        .expect("Globe casts at slot 6");

        // Outside Mage casts Fireball (base L3, even upcast to slot 6!) at (3,2).
        // Rowan (2,2) & Dara (3,2) are inside the 10-ft Globe -> blocked (0 damage).
        // Bandit (5,2) is 15 ft from (2,2) (outside Globe, inside 20-ft Fireball) -> takes damage!
        state.turn = mage;
        let rowan_hp = state.combatants[rowan].hp;
        let dara_hp = state.combatants[dara].hp;
        let bandit_hp = state.combatants[bandit].hp;
        let log = cast(
            &mut state,
            "Mage",
            "fireball",
            &["3,2"],
            Some(6),
            None,
            &mut FixedRng(3),
        )
        .expect("Fireball resolves");
        assert_eq!(
            state.combatants[rowan].hp,
            rowan_hp,
            "{ruleset}: Rowan inside Globe is unaffected by Fireball: {}",
            log.join("\n")
        );
        assert_eq!(
            state.combatants[dara].hp, dara_hp,
            "{ruleset}: Dara inside Globe is unaffected by Fireball"
        );
        assert!(
            state.combatants[bandit].hp < bandit_hp,
            "{ruleset}: Bandit outside Globe still takes Fireball damage"
        );

        // Outside Mage casts Disintegrate (L6) -> penetrates slot-6 Globe (blocks <= 5)!
        reset_turn(&mut state, "Mage");
        let log = cast(
            &mut state,
            "Mage",
            "disintegrate",
            &["Rowan"],
            None,
            None,
            &mut FixedRng(1),
        )
        .expect("Disintegrate resolves");
        assert!(
            state.combatants[rowan].hp < rowan_hp,
            "{ruleset}: L6 Disintegrate penetrates slot-6 Globe: {}",
            log.join("\n")
        );

        // Now upcast Globe of Invulnerability at slot 7 (blocks <= 6) -> Disintegrate is BLOCKED!
        state.turn = rowan;
        reset_turn(&mut state, "Rowan");
        state.combatants[rowan].hp = 60;
        cast(
            &mut state,
            "Rowan",
            "globe-of-invulnerability",
            &[],
            Some(7),
            None,
            &mut FixedRng(3),
        )
        .expect("Globe upcasts at slot 7");

        state.turn = mage;
        reset_turn(&mut state, "Mage");
        let log = cast(
            &mut state,
            "Mage",
            "disintegrate",
            &["Rowan"],
            None,
            None,
            &mut FixedRng(1),
        )
        .expect("Disintegrate resolves against slot-7 Globe");
        assert_eq!(
            state.combatants[rowan].hp,
            60,
            "{ruleset}: slot-7 Globe blocks L6 Disintegrate: {}",
            log.join("\n")
        );

        // Rowan (inside the Globe) casting Magic Missile (L1) at Mage (outside) is NOT blocked!
        state.turn = rowan;
        reset_turn(&mut state, "Rowan");
        let mage_hp = state.combatants[mage].hp;
        cast(
            &mut state,
            "Rowan",
            "magic-missile",
            &["Mage"],
            None,
            None,
            &mut FixedRng(3),
        )
        .expect("spell cast from inside Globe hits outside target");
        assert!(
            state.combatants[mage].hp < mage_hp,
            "{ruleset}: caster inside Globe can still cast out"
        );
    }
}

// ---------------------------------------------------------------------------
// 6. Phase J0.3: Warding Bond shared damage triggers Death Ward & 3D distance check
// ---------------------------------------------------------------------------

#[test]
fn j0_3_warding_bond_shared_damage_triggers_death_ward_and_3d_distance_breaks_bond() {
    for ruleset in EDITIONS {
        // Part A: Caster with Death Ward taking lethal shared damage drops to 1 HP and consumes Death Ward.
        {
            let mut state = build_state(ruleset);
            let mut rng = seeded_rng(31);
            let rowan = idx(&state, "Rowan");
            let dara = idx(&state, "Dara");

            cast(
                &mut state,
                "Rowan",
                "warding-bond",
                &["Dara"],
                None,
                Some("pair of 50 gp platinum rings"),
                &mut rng,
            )
            .expect("Warding Bond casts");
            let mut log = Vec::new();
            engine::add_condition(
                &mut state,
                "Rowan",
                "death-ward",
                &engine::AddConditionOptions::default(),
                &mut rng,
                &mut log,
            )
            .expect("apply death-ward to Rowan");
            assert!(has_cond(&state, "Rowan", "death-ward"));

            state.combatants[rowan].hp = 5;
            state.combatants[dara].hp = 60;

            // Dara takes 30 slashing -> resisted to 15; Rowan takes 15 shared damage ->
            // Death Ward clamps Rowan to 1 HP and is consumed!
            let mut log = Vec::new();
            engine::damage(
                &mut state,
                "Dara",
                "30",
                Some("slashing"),
                false,
                &mut rng,
                &mut log,
            )
            .expect("Dara takes 30 slashing");
            assert_eq!(state.combatants[dara].hp, 45);
            assert_eq!(
                state.combatants[rowan].hp,
                1,
                "{ruleset}: Death Ward must catch lethal Warding Bond shared damage: {}",
                log.join("\n")
            );
            assert!(
                !has_cond(&state, "Rowan", "death-ward"),
                "{ruleset}: Death Ward should be consumed"
            );
            assert!(
                has_cond(&state, "Dara", "warding-bond"),
                "{ruleset}: Warding Bond survives because Rowan stayed at 1 HP"
            );
        }

        // Part B: Vertical separation > 60 ft (same horizontal cell) breaks Warding Bond via 3D distance.
        {
            let mut state = build_state(ruleset);
            let mut rng = seeded_rng(32);
            let rowan = idx(&state, "Rowan");
            let dara = idx(&state, "Dara");

            cast(
                &mut state,
                "Rowan",
                "warding-bond",
                &["Dara"],
                None,
                Some("pair of 50 gp platinum rings"),
                &mut rng,
            )
            .expect("Warding Bond casts");
            assert!(has_cond(&state, "Dara", "warding-bond"));

            // Place Rowan at (2, 2, z=0) and Dara directly above at (2, 2, z=70) (70 ft > 60 ft).
            state.combatants[rowan].pose = Some(SpatialPose {
                cell: CellPos { x: 2, y: 2, z: 0 },
                footprint: state.combatants[rowan].spatial_footprint(),
                facing: None,
            });
            state.combatants[dara].pos = state.combatants[rowan].pos.clone();
            state.combatants[dara].vertical = Some(VerticalState {
                flight: FlightState::Flying,
                altitude_ft: 70,
                fall_distance_ft: 0,
            });
            state.combatants[dara].pose = Some(SpatialPose {
                cell: CellPos { x: 2, y: 2, z: 70 },
                footprint: state.combatants[dara].spatial_footprint(),
                facing: None,
            });

            // Triggering damage on Dara checks 3D distance before sharing and breaks the bond.
            let rowan_hp = state.combatants[rowan].hp;
            let mut log = Vec::new();
            engine::damage(
                &mut state,
                "Dara",
                "10",
                Some("slashing"),
                false,
                &mut rng,
                &mut log,
            )
            .expect("Dara takes damage while 70 ft above Rowan");
            assert_eq!(
                state.combatants[rowan].hp,
                rowan_hp,
                "{ruleset}: 70 ft vertical separation must not share damage: {}",
                log.join("\n")
            );
            assert!(
                !has_cond(&state, "Dara", "warding-bond"),
                "{ruleset}: Warding Bond must break when 3D distance exceeds 60 ft: {}",
                log.join("\n")
            );
        }
    }
}
