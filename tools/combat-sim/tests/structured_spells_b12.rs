//! Wave B12 integration tests: dual-edition (2014 SRD 5.1 & 2024 SRD 5.2.1)
//! restoration, spatial-zone, flight, and teleportation spells:
//! `lesser-restoration`, `darkness`, `silence`, `fly`, `dimension-door`.

use std::path::PathBuf;

use combat_sim::content::schema::{Ability, Creature, Encounter, Scene};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::{seeded_rng, DiceRng};
use combat_sim::engine::{self, AddConditionOptions, MoveTarget, UseOptions, Visibility};
use combat_sim::space::FlightState;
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
    ContentSources {
        campaign: Some(manifest.into()),
        ..ContentSources::default()
    }
    .load()
    .expect("edition rules load")
}

fn source() -> ContentSource {
    ContentSource {
        path: PathBuf::from("test-b12.yaml"),
        line: None,
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
    serde_json::from_value(value).expect("valid test fixture")
}

fn build_state(ruleset: &str) -> EncounterState {
    let mut registry = load_edition(ruleset);

    // Somatic-only (non-verbal) test spell to verify Silence only blocks Verbal spells.
    let somatic_ping: Ability = parse(serde_json::json!({
        "id": "somatic-ping",
        "name": "Somatic Ping",
        "tags": ["spell", "illusion"],
        "activation": "action",
        "cost": {"resource": "spell-slot-1", "amount": 1},
        "slot_level": 1,
        "range": 60,
        "target": {"type": "self"},
        "effects": [{"note": "silent gesture succeeds"}],
        "spell": {
            "level": 1,
            "school": "illusion",
            "casting_time": {"amount": 1, "unit": "action"},
            "components": {"verbal": false, "somatic": true},
            "ritual": false,
            "classes": ["wizard"],
            "range_text": "Self",
            "duration_text": "Instantaneous"
        }
    }));
    registry
        .abilities
        .insert(somatic_ping.id.clone(), somatic_ping, source());

    // 18x10 grid with a solid wall at (5, 2) for line-of-sight / blind-teleport tests.
    let scene: Scene = parse(serde_json::json!({
        "id": "b12-arena",
        "name": "B12 Arena",
        "mode": "grid",
        "cell_height_ft": 60,
        "light": "bright",
        "grid": {
            "cell": 5,
            "legend": {
                ".": {},
                "#": {"wall": true}
            },
            "rows": [
                "..................",
                "..................",
                ".....#............",
                "..................",
                "..................",
                "..................",
                "..................",
                "..................",
                "..................",
                ".................."
            ]
        },
        "zones": [{"id": "arena", "name": "Arena"}]
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    // Primary caster with all Wave B12 spells + Misty Step + slots 1-5.
    let caster: Creature = parse(serde_json::json!({
        "id": "b12-caster",
        "name": "Rowan",
        "side": "party",
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "prof": 3,
        "spellcasting": {"ability": "wis"},
        "abilities": {"str": 10, "dex": 14, "con": 14, "int": 14, "wis": 18, "cha": 12},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"},
            "spell-slot-2": {"max": 4, "recharge": "long"},
            "spell-slot-3": {"max": 4, "recharge": "long"},
            "spell-slot-4": {"max": 4, "recharge": "long"},
            "spell-slot-5": {"max": 2, "recharge": "long"}
        },
        "actions": [
            {"ref": "lesser-restoration"},
            {"ref": "darkness"},
            {"ref": "silence"},
            {"ref": "fly"},
            {"ref": "dimension-door"},
            {"ref": "misty-step"},
            {"ref": "somatic-ping"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let ally1: Creature = parse(serde_json::json!({
        "id": "b12-ally1",
        "name": "Dara",
        "side": "party",
        "ac": 15,
        "hp": 60,
        "speed": {"walk": 30},
        "prof": 2,
        "abilities": {"str": 14, "dex": 14, "con": 14, "int": 10, "wis": 12, "cha": 10}
    }));
    registry.creatures.insert(ally1.id.clone(), ally1, source());

    let ally2: Creature = parse(serde_json::json!({
        "id": "b12-ally2",
        "name": "Finn",
        "side": "party",
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "prof": 2,
        "abilities": {"str": 12, "dex": 14, "con": 14, "int": 12, "wis": 12, "cha": 10}
    }));
    registry.creatures.insert(ally2.id.clone(), ally2, source());

    // Observers with distinct senses for Darkness testing.
    let darkvision_obs: Creature = parse(serde_json::json!({
        "id": "b12-darkvision",
        "name": "Elf",
        "side": "party",
        "ac": 13,
        "hp": 30,
        "speed": {"walk": 30},
        "senses": "darkvision 60 ft.",
        "abilities": {"str": 10, "dex": 14, "con": 10, "int": 10, "wis": 12, "cha": 10}
    }));
    registry
        .creatures
        .insert(darkvision_obs.id.clone(), darkvision_obs, source());

    let blindsight_obs: Creature = parse(serde_json::json!({
        "id": "b12-blindsight",
        "name": "Bat",
        "side": "party",
        "ac": 13,
        "hp": 30,
        "speed": {"walk": 30},
        "senses": "blindsight 60 ft.",
        "abilities": {"str": 10, "dex": 14, "con": 10, "int": 10, "wis": 12, "cha": 10}
    }));
    registry
        .creatures
        .insert(blindsight_obs.id.clone(), blindsight_obs, source());

    let truesight_obs: Creature = parse(serde_json::json!({
        "id": "b12-truesight",
        "name": "Solar",
        "side": "party",
        "ac": 15,
        "hp": 50,
        "speed": {"walk": 30},
        "senses": "truesight 60 ft.",
        "abilities": {"str": 10, "dex": 14, "con": 10, "int": 10, "wis": 12, "cha": 10}
    }));
    registry
        .creatures
        .insert(truesight_obs.id.clone(), truesight_obs, source());

    // Enemy mage with verbal (Misty Step) and somatic-only (Somatic Ping) spells.
    let enemy_mage: Creature = parse(serde_json::json!({
        "id": "b12-mage",
        "name": "Mage",
        "side": "enemy",
        "ac": 12,
        "hp": 50,
        "speed": {"walk": 30},
        "prof": 3,
        "spellcasting": {"ability": "int"},
        "abilities": {"str": 10, "dex": 12, "con": 12, "int": 16, "wis": 12, "cha": 10},
        "resources": {
            "spell-slot-1": {"max": 3, "recharge": "long"},
            "spell-slot-2": {"max": 3, "recharge": "long"}
        },
        "actions": [
            {"ref": "misty-step"},
            {"ref": "somatic-ping"}
        ]
    }));
    registry
        .creatures
        .insert(enemy_mage.id.clone(), enemy_mage, source());

    let encounter: Encounter = parse(serde_json::json!({
        "id": "b12-fight",
        "name": "B12 Test Fight",
        "scene": "b12-arena",
        "members": [
            {"creature": "b12-caster", "name": "Rowan", "pos": [2, 2]},
            {"creature": "b12-ally1", "name": "Dara", "pos": [2, 3]},
            {"creature": "b12-ally2", "name": "Finn", "pos": [3, 2]},
            {"creature": "b12-darkvision", "name": "Elf", "pos": [2, 6]},
            {"creature": "b12-blindsight", "name": "Bat", "pos": [2, 7]},
            {"creature": "b12-truesight", "name": "Solar", "pos": [2, 8]},
            {"creature": "b12-mage", "name": "Mage", "pos": [8, 6]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b12-fight".to_string(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("B12 encounter builds");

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
    ignore_components: bool,
    rng: &mut dyn DiceRng,
) -> anyhow::Result<Vec<String>> {
    let mut log = Vec::new();
    let opts = UseOptions {
        targets: targets.iter().map(|t| (*t).to_string()).collect(),
        slot_level: slot,
        option,
        ignore_components,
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
}

// ---------------------------------------------------------------------------
// 1. Lesser Restoration: 2014 Action (5 opts incl. disease) vs 2024 Bonus (4 opts)
// ---------------------------------------------------------------------------

#[test]
fn b12_lesser_restoration_editions_and_condition_removal() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(1);

        // Apply poisoned to Dara and cure with --option 4.
        let mut log = Vec::new();
        engine::add_condition(
            &mut state,
            "Dara",
            "poisoned",
            &AddConditionOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("apply poisoned");
        assert!(has_cond(&state, "Dara", "poisoned"));

        cast(
            &mut state,
            "Rowan",
            "lesser-restoration",
            &["Dara"],
            None,
            Some(4),
            false,
            &mut rng,
        )
        .expect("lesser-restoration cures poisoned");
        assert!(
            !has_cond(&state, "Dara", "poisoned"),
            "{ruleset}: poisoned removed"
        );
        let rowan = idx(&state, "Rowan");
        if ruleset == "2014" {
            assert!(state.combatants[rowan].action_used, "2014 spends Action");
            assert!(
                !state.combatants[rowan].bonus_action_used,
                "2014 does not spend Bonus Action"
            );
        } else {
            assert!(
                state.combatants[rowan].bonus_action_used,
                "2024 spends Bonus Action"
            );
            assert!(
                !state.combatants[rowan].action_used,
                "2024 does not spend Action"
            );
        }

        // Option 5: valid in 2014 (disease note), rejected in 2024.
        reset_turn(&mut state, "Rowan");
        let res = cast(
            &mut state,
            "Rowan",
            "lesser-restoration",
            &["Dara"],
            None,
            Some(5),
            false,
            &mut rng,
        );
        if ruleset == "2014" {
            let out = res.expect("2014 supports option 5 (disease)").join("\n");
            assert!(out.contains("disease"), "2014 option 5 logs disease: {out}");
        } else {
            let err = res.expect_err("2024 rejects option 5");
            assert!(err.to_string().contains("1-4"), "{err}");
        }
    }
}

// ---------------------------------------------------------------------------
// 2. Darkness: blocks normal vision & darkvision; blindsight & truesight see through
// ---------------------------------------------------------------------------

#[test]
fn b12_darkness_blocks_darkvision_allows_blindsight_and_truesight() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(2);

        // Cast Darkness centered on Mage at (8, 6).
        cast(
            &mut state,
            "Rowan",
            "darkness",
            &["8,6"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect("darkness casts");
        assert_eq!(state.zones.len(), 1);

        let mage = idx(&state, "Mage");
        let dara = idx(&state, "Dara"); // normal vision
        let elf = idx(&state, "Elf"); // darkvision 60 ft (30 ft away)
        let bat = idx(&state, "Bat"); // blindsight 60 ft (30 ft away)
        let solar = idx(&state, "Solar"); // truesight 60 ft (30 ft away)

        assert_eq!(
            engine::can_see(&state, dara, mage).visibility,
            Visibility::HeavilyObscured,
            "{ruleset}: normal vision blocked by magical darkness"
        );
        assert_eq!(
            engine::can_see(&state, elf, mage).visibility,
            Visibility::HeavilyObscured,
            "{ruleset}: ordinary darkvision cannot see through magical darkness"
        );
        assert_eq!(
            engine::can_see(&state, bat, mage).visibility,
            Visibility::Clear,
            "{ruleset}: blindsight sees through magical darkness"
        );
        assert_eq!(
            engine::can_see(&state, solar, mage).visibility,
            Visibility::Clear,
            "{ruleset}: truesight sees through magical darkness"
        );

        // Dropping concentration clears magical darkness and restores sight.
        let mut log = Vec::new();
        engine::remove_condition(&mut state, "Rowan", "concentrating", &mut log)
            .expect("drop concentration");
        assert!(state.zones.is_empty());
        assert_eq!(
            engine::can_see(&state, elf, mage).visibility,
            Visibility::Clear,
            "{ruleset}: sight restored after Darkness ends"
        );
    }
}

// ---------------------------------------------------------------------------
// 3. Silence: deafened, thunder immunity, blocks verbal spells (0 slot spend), allows S-only
// ---------------------------------------------------------------------------

#[test]
fn b12_silence_deafened_thunder_immunity_and_verbal_spell_block() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(3);

        // Cast Silence centered on Mage at (8, 6).
        cast(
            &mut state,
            "Rowan",
            "silence",
            &["8,6"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect("silence casts");

        assert!(
            has_cond(&state, "Mage", "silenced"),
            "{ruleset}: Mage is silenced"
        );
        assert!(
            has_cond(&state, "Mage", "deafened"),
            "{ruleset}: silenced implies deafened"
        );

        // Thunder damage is negated by Immunity.
        let mage = idx(&state, "Mage");
        let hp_before = state.combatants[mage].hp;
        let mut log = Vec::new();
        engine::damage(
            &mut state,
            "Mage",
            "15",
            Some("thunder"),
            false,
            &mut rng,
            &mut log,
        )
        .expect("thunder damage resolves");
        assert_eq!(
            state.combatants[mage].hp, hp_before,
            "{ruleset}: silenced creature is immune to thunder damage"
        );

        // Verbal spell (Misty Step) fails closed with zero slot/action spend.
        state.turn = mage;
        let slot2_before = state.combatants[mage]
            .resources
            .get("spell-slot-2")
            .expect("slot 2")
            .current;
        let err = cast(
            &mut state,
            "Mage",
            "misty-step",
            &["9,6"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect_err("verbal spell must be blocked inside Silence");
        assert!(
            err.to_string().contains("verbal") && err.to_string().contains("silenced"),
            "{ruleset}: clear silence error: {err}"
        );
        assert_eq!(
            state.combatants[mage]
                .resources
                .get("spell-slot-2")
                .expect("slot 2")
                .current,
            slot2_before,
            "{ruleset}: blocked verbal spell spends zero spell slots"
        );
        assert!(
            !state.combatants[mage].bonus_action_used,
            "{ruleset}: blocked verbal spell spends zero bonus action"
        );

        // Somatic-only spell (no verbal component) still succeeds inside Silence.
        cast(
            &mut state,
            "Mage",
            "somatic-ping",
            &[],
            None,
            None,
            false,
            &mut rng,
        )
        .expect("somatic-only spell succeeds inside Silence");

        // Moving outside the 20-ft sphere removes silenced & deafened.
        state.combatants[mage].speed_left = 60;
        let mut log = Vec::new();
        engine::move_to(
            &mut state,
            "Mage",
            &MoveTarget::Cell(15, 6),
            true,
            &mut rng,
            &mut log,
        )
        .expect("Mage leaves Silence sphere");
        assert!(
            !has_cond(&state, "Mage", "silenced") && !has_cond(&state, "Mage", "deafened"),
            "{ruleset}: leaving Silence clears silenced and deafened"
        );

        // Verbal spell now succeeds outside Silence (on Mage's next turn).
        reset_turn(&mut state, "Mage");
        cast(
            &mut state,
            "Mage",
            "misty-step",
            &["16,6"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect("verbal spell succeeds after leaving Silence");
    }
}

// ---------------------------------------------------------------------------
// 4. Fly: 60-ft fly speed, 2014 no-hover vs 2024 hover, upcast, fall on conc drop
// ---------------------------------------------------------------------------

#[test]
fn b12_fly_speed_hover_upcast_and_concentration_drop_fall() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(4);

        // Upcast Fly at slot 4 -> 2 targets (Dara and Finn).
        cast(
            &mut state,
            "Rowan",
            "fly",
            &["Dara", "Finn"],
            Some(4),
            None,
            false,
            &mut rng,
        )
        .expect("upcast Fly casts on 2 targets");

        let fly_cond = if ruleset == "2014" {
            "flying-spell"
        } else {
            "flying-spell-hover"
        };
        assert!(has_cond(&state, "Dara", fly_cond));
        assert!(has_cond(&state, "Finn", fly_cond));

        // Dara takes off to 30 ft altitude!
        let dara = idx(&state, "Dara");
        state.turn = dara;
        let mut log = Vec::new();
        engine::fly(&mut state, "Dara", 30, &mut log).expect("Dara flies to 30 ft");
        assert_eq!(state.combatants[dara].vertical_state().altitude_ft, 30);
        assert!(matches!(
            state.combatants[dara].vertical_state().flight,
            FlightState::Flying | FlightState::Hovering
        ));

        // Knocking Dara prone while aloft: 2014 falls immediately (no hover), 2024 stays aloft (hover).
        let mut log = Vec::new();
        engine::add_condition(
            &mut state,
            "Dara",
            "prone",
            &AddConditionOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("add prone");
        if ruleset == "2014" {
            assert_eq!(
                state.combatants[dara].vertical_state().altitude_ft,
                0,
                "2014 Fly has no hover so prone causes immediate fall: {}",
                log.join("\n")
            );
        } else {
            assert_eq!(
                state.combatants[dara].vertical_state().altitude_ft,
                30,
                "2024 Fly grants hover so prone keeps Dara aloft: {}",
                log.join("\n")
            );
            let check = engine::flight_check(&state, "Dara").expect("flight check");
            assert!(!check.falls, "2024 Fly grants hover so prone does not fall");
        }

        // Remove prone and keep Finn aloft at 30 ft, then drop Rowan's concentration -> Finn falls!
        let finn = idx(&state, "Finn");
        state.turn = finn;
        let mut log = Vec::new();
        engine::fly(&mut state, "Finn", 30, &mut log).expect("Finn flies to 30 ft");
        let finn_hp_before = state.combatants[finn].hp;

        let mut log = Vec::new();
        engine::remove_condition(&mut state, "Rowan", "concentrating", &mut log)
            .expect("Rowan drops concentration on Fly");
        let joined = log.join("\n");
        assert!(!has_cond(&state, "Finn", fly_cond));
        assert_eq!(
            state.combatants[finn].vertical_state().altitude_ft,
            0,
            "{ruleset}: Finn falls to ground when Fly ends: {joined}"
        );
        assert!(
            state.combatants[finn].hp < finn_hp_before,
            "{ruleset}: Finn takes falling damage from 30 ft drop: {joined}"
        );
    }
}

// ---------------------------------------------------------------------------
// 5. Dimension Door: 500-ft blind teleport past wall + 4d6 Force mishap on occupied/blocked
// ---------------------------------------------------------------------------

#[test]
fn b12_dimension_door_blind_teleport_and_mishap_damage() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let rowan = idx(&state, "Rowan");

        // Wall is at (5, 2), blocking line of sight from Rowan (2, 2) to (6, 2) and (14, 2).
        // Misty Step (require_sight: true) cannot teleport to (6, 2) behind the wall.
        let err = cast(
            &mut state,
            "Rowan",
            "misty-step",
            &["6,2"],
            None,
            None,
            false,
            &mut FixedRng(3),
        )
        .expect_err("Misty Step requires sight past wall");
        assert!(err.to_string().contains("line of sight"), "{err}");

        // Dimension Door (require_sight: false, 500 ft) teleports Rowan past the wall to (14, 2) (60 ft).
        reset_turn(&mut state, "Rowan");
        cast(
            &mut state,
            "Rowan",
            "dimension-door",
            &["14,2"],
            None,
            None,
            false,
            &mut FixedRng(3),
        )
        .expect("Dimension Door teleports blindly past wall");
        assert_eq!(state.combatants[rowan].cell(), Some([14, 2]));

        // Dimension Door into an occupied space (Dara at (2, 3)) deals 4d6 Force mishap damage and aborts!
        reset_turn(&mut state, "Rowan");
        let hp_before = state.combatants[rowan].hp;
        let slot4_before = state.combatants[rowan]
            .resources
            .get("spell-slot-4")
            .expect("slot 4")
            .current;
        let log = cast(
            &mut state,
            "Rowan",
            "dimension-door",
            &["2,3"],
            None,
            None,
            false,
            &mut FixedRng(4),
        )
        .expect("Dimension Door mishap resolves without error");
        let joined = log.join("\n");
        assert_eq!(
            state.combatants[rowan].cell(),
            Some([14, 2]),
            "{ruleset}: caster stays at origin on mishap: {joined}"
        );
        assert_eq!(
            state.combatants[rowan].hp,
            hp_before - 16,
            "{ruleset}: 4d6 (4*4=16) force mishap damage dealt: {joined}"
        );
        assert!(
            joined.contains("force"),
            "{ruleset}: force mishap logged: {joined}"
        );
        assert_eq!(
            state.combatants[rowan]
                .resources
                .get("spell-slot-4")
                .expect("slot 4")
                .current,
            slot4_before - 1,
            "{ruleset}: L4 slot still consumed on mishap"
        );
    }
}
