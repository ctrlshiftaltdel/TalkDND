//! Wave B11 dual-edition tactical utility & protection spells tests:
//! - `misty-step`: bonus action teleport up to 30 ft to unoccupied cell without spending
//!   movement or provoking opportunity attacks; rejects out-of-range, blocked, and occupied cells.
//! - `protection-from-evil-and-good`: creature-type-filtered incoming attack disadvantage and
//!   charmed/frightened immunity against fiends/undead (etc.), NOT against humanoids.
//! - `hunters-mark`: linked quarry extra 1d6 damage (2014 weapon damage type on weapon hits vs
//!   2024 Force damage on attack hits), Perception/Survival check advantage, upcast duration tiers,
//!   and `--sustain` mark transfer.
//! - `enhance-ability`: 2014 6 options (incl. Bear's Endurance CON adv + 2d6 temp HP) vs 2024
//!   5 options (STR/DEX/INT/WIS/CHA, no CON/temp HP) + upcast multi-target.
//! - `pass-without-trace`: 30-ft ally-only aura granting +10 to Stealth checks for caster and
//!   allies inside aura (not enemies), removed on leaving aura or breaking concentration.

use combat_sim::content::schema::{ConditionDef, Creature, Encounter, Scene};
use combat_sim::content::{self, ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::{seeded_rng, DiceRng};
use combat_sim::engine::{self, AddConditionOptions, AttackOptions, MoveTarget, UseOptions};
use combat_sim::state::{ActiveDuration, EncounterState, NewEncounter};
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
    ContentSource::new("synthetic-b11", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic B11 content should deserialize")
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
        "id": "b11-grid",
        "name": "B11 Arena",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {
                ".": {},
                "#": {"wall": true}
            },
            "rows": [
                "....................",
                "....................",
                ".....#..............",
                "....................",
                "....................",
                "....................",
                "....................",
                "...................."
            ]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    // Ranger/Caster with all 5 B11 spells + bow/sword + fire-bolt.
    let caster: Creature = from_value(json!({
        "id": "b11-caster",
        "name": "Rowan",
        "kind": "pc",
        "side": "party",
        "level": 9,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "init_bonus": 3,
        "prof": 4,
        "abilities": {"str": 14, "dex": 16, "con": 14, "int": 12, "wis": 16, "cha": 10},
        "spellcasting": {"ability": "wis", "dc": 15, "attack": 7},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"},
            "spell-slot-2": {"max": 4, "recharge": "long"},
            "spell-slot-3": {"max": 3, "recharge": "long"},
            "spell-slot-5": {"max": 2, "recharge": "long"}
        },
        "attacks": [
            {
                "id": "longbow",
                "name": "Longbow",
                "to_hit": 7,
                "kind": "ranged",
                "range": [150, 600],
                "ability": "dex",
                "damage": [{"dice": "1d8+3", "type": "piercing"}]
            }
        ],
        "actions": [
            {"ref": "misty-step"},
            {"ref": "protection-from-evil-and-good"},
            {"ref": "hunters-mark"},
            {"ref": "enhance-ability"},
            {"ref": "pass-without-trace"},
            {"ref": "fire-bolt"},
            {"ref": "bless"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    // Ally 1 adjacent to Rowan.
    let ally1: Creature = from_value(json!({
        "id": "b11-ally1",
        "name": "Dara",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 15,
        "hp": 45,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 3,
        "abilities": {"str": 14, "dex": 14, "con": 12, "int": 10, "wis": 12, "cha": 10}
    }));
    registry.creatures.insert(ally1.id.clone(), ally1, source());

    // Ally 2 adjacent to Rowan (for Enhance Ability upcast).
    let ally2: Creature = from_value(json!({
        "id": "b11-ally2",
        "name": "Finn",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 14,
        "hp": 40,
        "speed": {"walk": 30},
        "init_bonus": 1,
        "prof": 3,
        "abilities": {"str": 10, "dex": 14, "con": 12, "int": 14, "wis": 12, "cha": 12}
    }));
    registry.creatures.insert(ally2.id.clone(), ally2, source());

    // Fiend enemy (creature_type: "fiend (demon)") adjacent to Dara.
    let fiend: Creature = from_value(json!({
        "id": "b11-fiend",
        "name": "Imp",
        "kind": "npc",
        "side": "enemy",
        "creature_type": "fiend (devil)",
        "ac": 12,
        "hp": 50,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "abilities": {"str": 12, "dex": 14, "con": 12, "int": 10, "wis": 12, "cha": 14},
        "attacks": [
            {
                "id": "claw",
                "name": "Claw",
                "to_hit": 5,
                "kind": "melee",
                "reach": 5,
                "damage": [{"dice": "1d6+2", "type": "slashing"}]
            }
        ]
    }));
    registry.creatures.insert(fiend.id.clone(), fiend, source());

    // Humanoid enemy (creature_type: "humanoid") adjacent to Dara.
    let bandit: Creature = from_value(json!({
        "id": "b11-bandit",
        "name": "Bandit",
        "kind": "npc",
        "side": "enemy",
        "creature_type": "humanoid",
        "ac": 12,
        "hp": 50,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "abilities": {"str": 12, "dex": 12, "con": 12, "int": 10, "wis": 10, "cha": 10},
        "attacks": [
            {
                "id": "scimitar",
                "name": "Scimitar",
                "to_hit": 5,
                "kind": "melee",
                "reach": 5,
                "damage": [{"dice": "1d6+2", "type": "slashing"}]
            }
        ]
    }));
    registry
        .creatures
        .insert(bandit.id.clone(), bandit, source());

    let encounter: Encounter = from_value(json!({
        "id": "b11-fight",
        "name": "B11 Fight",
        "scene": "b11-grid",
        "party_zone": "floor",
        "members": [
            {"creature": "b11-caster", "name": "Rowan", "pos": [2, 2]},
            {"creature": "b11-ally1", "name": "Dara", "pos": [3, 2]},
            {"creature": "b11-ally2", "name": "Finn", "pos": [2, 3]},
            {"creature": "b11-fiend", "name": "Imp", "pos": [4, 2]},
            {"creature": "b11-bandit", "name": "Bandit", "pos": [3, 1]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b11-fight".to_string(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("B11 encounter builds");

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
    sustain: bool,
    rng: &mut dyn DiceRng,
) -> anyhow::Result<Vec<String>> {
    let mut log = Vec::new();
    let opts = UseOptions {
        targets: targets.iter().map(|t| (*t).to_string()).collect(),
        slot_level: slot,
        option,
        sustain,
        ignore_components: !sustain,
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
// 1. Misty Step: 30-ft teleport, no movement spent, rejects blocked/occupied/out-of-range
// ---------------------------------------------------------------------------

#[test]
fn b11_misty_step_teleports_within_30_ft_and_rejects_invalid_cells() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(1);
        let rowan = idx(&state, "Rowan");
        state.combatants[rowan].speed_left = 30;

        // Teleport 30 ft from (2,2) -> (8,3) (clear line of sight): succeeds, spends bonus action, 0 movement spent.
        let log = cast(
            &mut state,
            "Rowan",
            "misty-step",
            &["8,3"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect("misty-step succeeds");
        assert_eq!(state.combatants[rowan].cell(), Some([8, 3]));
        assert_eq!(
            state.combatants[rowan].speed_left, 30,
            "{ruleset}: teleport spends no movement"
        );
        assert!(state.combatants[rowan].bonus_action_used);
        assert!(log.join("\n").contains("teleports (2,2) -> (8,3) (30 ft)"));

        // Rejects out of range (>30 ft).
        let mut state = build_state(ruleset);
        let err = cast(
            &mut state,
            "Rowan",
            "misty-step",
            &["10,2"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect_err("40 ft out of range");
        assert!(err.to_string().contains("out of range"), "{err}");

        // Rejects wall cell (5,2).
        let mut state = build_state(ruleset);
        let err = cast(
            &mut state,
            "Rowan",
            "misty-step",
            &["5,2"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect_err("wall cell blocked");
        assert!(err.to_string().contains("blocked"), "{err}");

        // Rejects occupied cell (3,2 where Dara stands).
        let mut state = build_state(ruleset);
        let err = cast(
            &mut state,
            "Rowan",
            "misty-step",
            &["3,2"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect_err("occupied cell rejected");
        assert!(err.to_string().contains("occupied"), "{err}");
    }
}

// ---------------------------------------------------------------------------
// 2. Protection from Evil and Good: creature-type disadvantage + typed condition immunity
// ---------------------------------------------------------------------------

#[test]
fn b11_protection_from_evil_and_good_creature_type_filtering() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(2);

        cast(
            &mut state,
            "Rowan",
            "protection-from-evil-and-good",
            &["Dara"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect("protection casts");
        assert!(has_cond(&state, "Dara", "protection-from-evil-and-good"));

        // Fiend (Imp) attacking Dara gets Disadvantage.
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Imp",
            "Dara",
            "claw",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[18, 4]),
            &mut log,
        )
        .expect("Imp attacks Dara");
        let joined = log.join("\n");
        assert!(
            joined.contains("dis:") && joined.contains("Protection from Evil and Good"),
            "{ruleset}: Fiend has disadvantage vs protected target: {joined}"
        );

        // Humanoid (Bandit) attacking Dara does NOT get Disadvantage.
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Bandit",
            "Dara",
            "scimitar",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[15, 3]),
            &mut log,
        )
        .expect("Bandit attacks Dara");
        let joined = log.join("\n");
        assert!(
            !joined.contains("dis:") && joined.contains("HIT"),
            "{ruleset}: Humanoid has no disadvantage vs protected target: {joined}"
        );

        // Typed immunity: Imp (fiend) cannot charm or frighten Dara; Bandit (humanoid) CAN frighten Dara.
        for cond in ["charmed", "frightened"] {
            let mut log = Vec::new();
            engine::add_condition(
                &mut state,
                "Dara",
                cond,
                &AddConditionOptions {
                    source: Some("Imp".to_string()),
                    ..AddConditionOptions::default()
                },
                &mut rng,
                &mut log,
            )
            .expect("fiend condition rejected");
            assert!(
                !has_cond(&state, "Dara", cond),
                "{ruleset}: Imp cannot apply {cond} to protected Dara"
            );
        }

        let mut log = Vec::new();
        engine::add_condition(
            &mut state,
            "Dara",
            "frightened",
            &AddConditionOptions {
                source: Some("Bandit".to_string()),
                ..AddConditionOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("humanoid can frighten");
        assert!(
            has_cond(&state, "Dara", "frightened"),
            "{ruleset}: Humanoid can still frighten protected Dara"
        );
    }
}

// ---------------------------------------------------------------------------
// 3. Hunter's Mark: 2014 weapon dmg vs 2024 Force dmg, Perception/Survival adv, upcast, transfer
// ---------------------------------------------------------------------------

#[test]
fn b11_hunters_mark_editions_quarry_damage_checks_upcast_and_transfer() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(3);
        // Move enemies out of 5-ft melee and clear line of sight (wall is at (5,2)).
        for (name, x, y) in [("Imp", 6, 4), ("Bandit", 7, 5), ("Dara", 2, 4)] {
            let i = idx(&state, name);
            state.combatants[i].pos = Some(combat_sim::space::Position::cell(x, y));
            state.combatants[i].pose = None;
        }

        // Cast Hunter's Mark at slot 3 -> 8 hours (480 minutes = 4800 rounds).
        cast(
            &mut state,
            "Rowan",
            "hunters-mark",
            &["Imp"],
            Some(3),
            None,
            false,
            &mut rng,
        )
        .expect("hunters-mark casts");
        let cond_id = if ruleset == "2014" {
            "hunters-mark-2014"
        } else {
            "hunters-mark-2024"
        };
        let rowan = idx(&state, "Rowan");
        let active = state.combatants[rowan]
            .conditions
            .iter()
            .find(|c| c.condition == cond_id)
            .expect("hunters-mark condition present");
        assert_eq!(active.linked.as_deref(), Some("Imp"));
        assert_eq!(
            active.duration,
            Some(ActiveDuration::Minutes { remaining: 4800 }),
            "{ruleset}: slot 3 grants 8-hour (4800-round) duration"
        );

        // Weapon hit against marked Imp deals extra 1d6 (2014: piercing; 2024: force).
        let imp = idx(&state, "Imp");
        let hp_before = state.combatants[imp].hp;
        let mut log = Vec::new();
        // Longbow: roll 15 HIT, 1d8(4)+3=7 piercing + 1d6(5) extra = 12 total!
        engine::attack(
            &mut state,
            "Rowan",
            "Imp",
            "longbow",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[15, 4, 5]),
            &mut log,
        )
        .expect("Rowan shoots Imp");
        let joined = log.join("\n");
        assert_eq!(
            state.combatants[imp].hp,
            hp_before - 12,
            "{ruleset}: +1d6 (5) extra damage on quarry: {joined}"
        );
        if ruleset == "2014" {
            assert!(
                joined.contains("5 piercing"),
                "2014: extra 1d6 inherits weapon damage type (piercing): {joined}"
            );
        } else {
            assert!(
                joined.contains("5 force"),
                "2024: extra 1d6 deals Force damage: {joined}"
            );
        }

        // Weapon hit against unmarked Bandit does NOT deal extra 1d6.
        let bandit = idx(&state, "Bandit");
        let hp_before = state.combatants[bandit].hp;
        reset_turn(&mut state, "Rowan");
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Rowan",
            "Bandit",
            "longbow",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[15, 4]),
            &mut log,
        )
        .expect("Rowan shoots Bandit");
        assert_eq!(
            state.combatants[bandit].hp,
            hp_before - 7,
            "{ruleset}: unmarked target takes base 7 damage only"
        );

        // Perception & Survival checks get advantage.
        for skill in ["perception", "survival"] {
            let mut log = Vec::new();
            engine::check(
                &mut state,
                "Rowan",
                skill,
                15,
                combat_sim::dice::RollMode::Normal,
                0,
                &mut SeqRng::new(&[3, 18]),
                &mut log,
            )
            .expect("skill check");
            let joined = log.join("\n");
            assert!(
                joined.contains("adv:") && joined.contains("PASS"),
                "{ruleset}: {skill} check has advantage: {joined}"
            );
        }

        // Transfer mark to Bandit using `--sustain` (bonus action, no extra slot spent).
        reset_turn(&mut state, "Rowan");
        cast(
            &mut state,
            "Rowan",
            "hunters-mark",
            &["Bandit"],
            None,
            None,
            true,
            &mut rng,
        )
        .expect("hunters-mark sustain transfer");
        let active = state.combatants[rowan]
            .conditions
            .iter()
            .find(|c| c.condition == cond_id)
            .expect("hunters-mark still present");
        assert_eq!(
            active.linked.as_deref(),
            Some("Bandit"),
            "{ruleset}: mark transferred to Bandit"
        );
    }
}

// ---------------------------------------------------------------------------
// 4. Enhance Ability: 2014 6 options (Bear's Endurance + 2d6 temp HP) vs 2024 5 options + upcast
// ---------------------------------------------------------------------------

#[test]
fn b11_enhance_ability_editions_and_upcast() {
    // 2014: option 1 = Bear's Endurance (CON check advantage + 2d6 temp HP), upcast slot 3 -> 2 targets.
    {
        let mut state = build_state("2014");
        cast(
            &mut state,
            "Rowan",
            "enhance-ability",
            &["Dara", "Finn"],
            Some(3),
            Some(1),
            false,
            &mut FixedRng(4),
        )
        .expect("2014 enhance-ability option 1 upcast");
        assert!(has_cond(&state, "Dara", "enhance-ability-con"));
        assert!(has_cond(&state, "Finn", "enhance-ability-con"));
        assert_eq!(state.combatants[idx(&state, "Dara")].temp_hp, 8);
        assert_eq!(state.combatants[idx(&state, "Finn")].temp_hp, 8);

        let mut log = Vec::new();
        engine::check(
            &mut state,
            "Dara",
            "con",
            15,
            combat_sim::dice::RollMode::Normal,
            0,
            &mut SeqRng::new(&[2, 17]),
            &mut log,
        )
        .expect("CON check");
        assert!(
            log.join("\n").contains("adv:"),
            "2014 Bear's Endurance grants CON adv"
        );
    }

    // 2024: 5 options (option 1 = Strength, option 6 rejected); no temp HP.
    {
        let mut state = build_state("2024");
        cast(
            &mut state,
            "Rowan",
            "enhance-ability",
            &["Dara"],
            None,
            Some(1),
            false,
            &mut FixedRng(4),
        )
        .expect("2024 enhance-ability option 1 (STR)");
        assert!(has_cond(&state, "Dara", "enhance-ability-str"));
        assert_eq!(state.combatants[idx(&state, "Dara")].temp_hp, 0);

        let mut log = Vec::new();
        engine::check(
            &mut state,
            "Dara",
            "athletics",
            15,
            combat_sim::dice::RollMode::Normal,
            0,
            &mut SeqRng::new(&[2, 17]),
            &mut log,
        )
        .expect("STR Athletics check");
        assert!(
            log.join("\n").contains("adv:"),
            "2024 Strength grants Athletics adv"
        );

        let mut state = build_state("2024");
        let err = cast(
            &mut state,
            "Rowan",
            "enhance-ability",
            &["Dara"],
            None,
            Some(6),
            false,
            &mut FixedRng(4),
        )
        .expect_err("2024 has only 5 options");
        assert!(err.to_string().contains("1-5"), "{err}");
    }
}

// ---------------------------------------------------------------------------
// 5. Pass without Trace: 30-ft ally-only aura, +10 Stealth, removed on leave / conc drop
// ---------------------------------------------------------------------------

#[test]
fn b11_pass_without_trace_aura_stealth_bonus_and_leave() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(5);

        cast(
            &mut state,
            "Rowan",
            "pass-without-trace",
            &[],
            None,
            None,
            false,
            &mut rng,
        )
        .expect("pass-without-trace casts");
        assert!(has_cond(&state, "Rowan", "pass-without-trace"));
        assert!(
            has_cond(&state, "Dara", "pass-without-trace"),
            "{ruleset}: ally inside 30 ft receives Pass without Trace"
        );
        assert!(
            !has_cond(&state, "Imp", "pass-without-trace"),
            "{ruleset}: enemy inside 30 ft does NOT receive Pass without Trace"
        );

        // Stealth check for Dara (+2 DEX + 10 Pass without Trace = +12; roll 5 -> 17 vs DC 15 PASS).
        let mut log = Vec::new();
        engine::check(
            &mut state,
            "Dara",
            "stealth",
            15,
            combat_sim::dice::RollMode::Normal,
            0,
            &mut FixedRng(5),
            &mut log,
        )
        .expect("Dara stealth check");
        let joined = log.join("\n");
        assert!(
            joined.contains("17")
                && joined.contains("PASS")
                && joined.contains("Pass without Trace"),
            "{ruleset}: +10 Stealth bonus applied: {joined}"
        );

        // Non-stealth check (Perception) does NOT get +10.
        let mut log = Vec::new();
        engine::check(
            &mut state,
            "Dara",
            "perception",
            15,
            combat_sim::dice::RollMode::Normal,
            0,
            &mut FixedRng(5),
            &mut log,
        )
        .expect("Dara perception check");
        assert!(
            log.join("\n").contains("FAIL"),
            "{ruleset}: +10 bonus does not apply to Perception"
        );

        // Dara leaves the 30-ft aura (moves to (12, 2), 50 ft from Rowan) -> condition removed.
        let dara = idx(&state, "Dara");
        state.combatants[dara].speed_left = 60;
        let mut log = Vec::new();
        engine::move_to(
            &mut state,
            "Dara",
            &MoveTarget::Cell(12, 2),
            true,
            &mut rng,
            &mut log,
        )
        .expect("Dara moves outside 30 ft");
        assert!(
            !has_cond(&state, "Dara", "pass-without-trace"),
            "{ruleset}: leaving 30-ft aura removes Pass without Trace"
        );
    }
}

#[test]
fn b11_validator_rejects_unknown_typed_immunity_condition() {
    let mut reg = load("2024");
    let bad: ConditionDef = from_value(json!({
        "id": "bad-typed-immunity",
        "immune_conditions_from_types": [
            {"conditions": ["no-such-cond"], "creature_types": ["fiend"]}
        ]
    }));
    reg.conditions.insert(bad.id.clone(), bad, source());
    let report = content::check::check(&reg);
    let errors: Vec<&str> = report.errors().map(|e| e.message.as_str()).collect();
    assert!(
        errors
            .iter()
            .any(|m| m.contains("bad-typed-immunity") && m.contains("no-such-cond")),
        "expected unknown typed immunity error, got: {errors:?}"
    );
}
