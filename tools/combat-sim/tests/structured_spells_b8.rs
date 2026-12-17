//! Wave B8 structured combat buffs & control spells tests:
//! - `blur`: `blurred` incoming-attack disadvantage, Blindsight/Truesight range-aware bypass,
//!   and concentration drop.
//! - `invisibility`: self & touch-ally casting, 2014 (`own_attack`/`own_spell`) vs 2024
//!   (`own_attack`/`own_spell`/`deals_damage`), and upcast multi-target.
//! - `longstrider`: +10 ft speed via `ModifierApplies::Speed`, non-concentration, and upcast
//!   multi-target.
//! - `blindness-deafness`: 2014 30 ft vs 2024 120 ft range, `--option 1` (`blinded`) /
//!   `--option 2` (`deafened`), `save_ends` CON at end of turn, and upcast multi-target.
//! - `heroism`: `ConditionDef.immune_conditions` (`frightened` immunity + validator check),
//!   start-of-turn Temp HP using the condition source's spellcasting ability modifier (min 0),
//!   concentration drop, and upcast multi-target.

use combat_sim::content::schema::{ConditionDef, Creature, Encounter, Scene};
use combat_sim::content::{self, ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::{seeded_rng, DiceRng};
use combat_sim::engine::{self, AddConditionOptions, AttackOptions, UseOptions};
use combat_sim::space::Position;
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
    ContentSource::new("synthetic-b8", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic B8 content should deserialize")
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
        "id": "b8-grid",
        "name": "B8 Arena",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec![".".repeat(30); 10]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    // Caster: INT 18 (+4 spell_mod, DC 15), adjacent to Ally1 and Ally2.
    let caster: Creature = from_value(json!({
        "id": "b8-caster",
        "name": "Aria",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 14,
        "hp": 40,
        "speed": {"walk": 30},
        "init_bonus": 4,
        "prof": 3,
        "abilities": {"str": 10, "dex": 14, "con": 14, "int": 18, "wis": 12, "cha": 12},
        "spellcasting": {"ability": "int", "dc": 15, "attack": 7},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"},
            "spell-slot-2": {"max": 4, "recharge": "long"},
            "spell-slot-3": {"max": 3, "recharge": "long"}
        },
        "attacks": [
            {
                "id": "dagger",
                "name": "Dagger",
                "to_hit": 5,
                "kind": "melee",
                "reach": 5,
                "damage": [{"dice": "1d4+2", "type": "piercing"}]
            }
        ],
        "actions": [
            {"ref": "blur"},
            {"ref": "invisibility"},
            {"ref": "longstrider"},
            {"ref": "blindness-deafness"},
            {"ref": "heroism"},
            {"ref": "bless"},
            {"ref": "fire-bolt"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    // Non-spellcaster ally with a non-spell damaging ability (for 2014 vs 2024 invisibility deals_damage test).
    let ally: Creature = from_value(json!({
        "id": "b8-ally",
        "name": "Bram",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 16,
        "hp": 50,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 3,
        "abilities": {"str": 16, "dex": 12, "con": 14, "int": 10, "wis": 10, "cha": 10},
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
            {
                "id": "acid-splash-vial",
                "name": "Acid Vial",
                "activation": "action",
                "range": 30,
                "target": {"type": "creature", "side": "enemy", "count": 1},
                "effects": [{"damage": {"dice": "1d6", "type": "acid"}}]
            }
        ]
    }));
    registry.creatures.insert(ally.id.clone(), ally, source());

    // Second ally for multi-target upcast checks.
    let ally2: Creature = from_value(json!({
        "id": "b8-ally2",
        "name": "Cora",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 14,
        "hp": 35,
        "speed": {"walk": 30},
        "init_bonus": 1,
        "prof": 3,
        "abilities": {"str": 10, "dex": 14, "con": 12, "int": 10, "wis": 12, "cha": 10}
    }));
    registry.creatures.insert(ally2.id.clone(), ally2, source());

    // Normal-vision melee/ranged foe at 5 ft.
    let foe_near: Creature = from_value(json!({
        "id": "b8-foe-near",
        "name": "Bandit",
        "kind": "npc",
        "side": "enemy",
        "ac": 12,
        "hp": 40,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "abilities": {"str": 14, "dex": 12, "con": 12, "int": 10, "wis": 10, "cha": 10},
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
        .insert(foe_near.id.clone(), foe_near, source());

    // Blindsight 10 ft. foe (can bypass Blur within 10 ft, NOT at 20 ft).
    let foe_blind: Creature = from_value(json!({
        "id": "b8-foe-blindsight",
        "name": "Grimlock",
        "kind": "npc",
        "side": "enemy",
        "ac": 12,
        "hp": 40,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "senses": "blindsight 10 ft., passive Perception 12",
        "abilities": {"str": 14, "dex": 12, "con": 12, "int": 10, "wis": 10, "cha": 10},
        "attacks": [
            {
                "id": "club",
                "name": "Club",
                "to_hit": 5,
                "kind": "melee",
                "reach": 5,
                "damage": [{"dice": "1d6+2", "type": "bludgeoning"}]
            },
            {
                "id": "dart",
                "name": "Dart",
                "to_hit": 5,
                "kind": "ranged",
                "range": [20, 60],
                "damage": [{"dice": "1d4+2", "type": "piercing"}]
            }
        ]
    }));
    registry
        .creatures
        .insert(foe_blind.id.clone(), foe_blind, source());

    // Truesight 60 ft. foe.
    let foe_true: Creature = from_value(json!({
        "id": "b8-foe-truesight",
        "name": "Planetar",
        "kind": "npc",
        "side": "enemy",
        "ac": 15,
        "hp": 60,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "senses": "truesight 60 ft., passive Perception 16",
        "abilities": {"str": 16, "dex": 12, "con": 14, "int": 12, "wis": 14, "cha": 14},
        "attacks": [
            {
                "id": "bow",
                "name": "Longbow",
                "to_hit": 6,
                "kind": "ranged",
                "range": [60, 120],
                "damage": [{"dice": "1d8+3", "type": "piercing"}]
            }
        ]
    }));
    registry
        .creatures
        .insert(foe_true.id.clone(), foe_true, source());

    // Far foe at 60 ft (out of 2014 Blindness/Deafness 30 ft, inside 2024 120 ft).
    let foe_far: Creature = from_value(json!({
        "id": "b8-foe-far",
        "name": "Archer",
        "kind": "npc",
        "side": "enemy",
        "ac": 12,
        "hp": 40,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "abilities": {"str": 10, "dex": 14, "con": 10, "int": 10, "wis": 10, "cha": 10}
    }));
    registry
        .creatures
        .insert(foe_far.id.clone(), foe_far, source());

    // Extra-far foe at 125 ft (out of range in both 2014 and 2024).
    let foe_very_far: Creature = from_value(json!({
        "id": "b8-foe-very-far",
        "name": "Scout",
        "kind": "npc",
        "side": "enemy",
        "ac": 12,
        "hp": 40,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "abilities": {"str": 10, "dex": 14, "con": 10, "int": 10, "wis": 10, "cha": 10}
    }));
    registry
        .creatures
        .insert(foe_very_far.id.clone(), foe_very_far, source());

    // Negative spell_mod caster (CHA 8 -> -1) for Heroism min-0 clamping check.
    let weak_caster: Creature = from_value(json!({
        "id": "b8-weak-caster",
        "name": "Dull",
        "kind": "pc",
        "side": "party",
        "level": 3,
        "ac": 12,
        "hp": 25,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "prof": 2,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 8},
        "spellcasting": {"ability": "cha", "dc": 9, "attack": 1},
        "resources": {
            "spell-slot-1": {"max": 2, "recharge": "long"}
        },
        "actions": [{"ref": "heroism"}]
    }));
    registry
        .creatures
        .insert(weak_caster.id.clone(), weak_caster, source());

    let encounter: Encounter = from_value(json!({
        "id": "b8-fight",
        "name": "B8 Fight",
        "scene": "b8-grid",
        "party_zone": "floor",
        "members": [
            {"creature": "b8-caster", "name": "Aria", "pos": [2, 2]},
            {"creature": "b8-ally", "name": "Bram", "pos": [2, 3]},
            {"creature": "b8-ally2", "name": "Cora", "pos": [1, 2]},
            {"creature": "b8-foe-near", "name": "Bandit", "pos": [3, 2]},
            {"creature": "b8-foe-blindsight", "name": "Grimlock", "pos": [3, 3]},
            {"creature": "b8-foe-truesight", "name": "Planetar", "pos": [8, 2]},
            {"creature": "b8-foe-far", "name": "Archer", "pos": [14, 2]},
            {"creature": "b8-foe-very-far", "name": "Scout", "pos": [27, 2]},
            {"creature": "b8-weak-caster", "name": "Dull", "pos": [2, 4]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b8-fight".to_string(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("B8 encounter builds");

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
    slot: Option<i32>,
    option: Option<usize>,
    rng: &mut dyn DiceRng,
) -> anyhow::Result<Vec<String>> {
    let mut log = Vec::new();
    let targets: Vec<String> = targets.iter().map(|t| (*t).to_string()).collect();
    let opts = UseOptions {
        targets,
        option,
        slot_level: slot,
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
// 1. Blur: incoming disadvantage + Blindsight/Truesight bypass + concentration drop
// ---------------------------------------------------------------------------

#[test]
fn b8_blur_disadvantage_senses_bypass_and_concentration_drop() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(1);

        cast(&mut state, "Aria", "blur", &[], None, None, &mut rng).expect("blur casts");
        assert!(has_cond(&state, "Aria", "blurred"), "{ruleset}: blurred");
        assert!(
            state.concentration.contains_key("Aria"),
            "{ruleset}: concentrating on blur"
        );

        // Normal-vision Bandit attacking Aria gets disadvantage (keeps lower of 18, 4 -> 4).
        let mut log = Vec::new();
        let mut seq = SeqRng::new(&[18, 4, 3]);
        engine::attack(
            &mut state,
            "Bandit",
            "Aria",
            "scimitar",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut seq,
            &mut log,
        )
        .expect("Bandit attacks Aria");
        let joined = log.join("\n");
        assert!(
            joined.contains("dis:") && joined.contains("Blurred"),
            "{ruleset}: normal vision attacker has disadvantage vs Blurred: {joined}"
        );
        assert!(
            joined.contains("MISS"),
            "{ruleset}: disadvantage keeps 4+5=9 vs AC 14: {joined}"
        );

        // Grimlock (blindsight 10 ft.) at 5 ft bypasses Blurred (single roll 15 -> HIT; Aria passes conc save 15).
        let mut log = Vec::new();
        let mut seq = SeqRng::new(&[15, 3, 15]);
        engine::attack(
            &mut state,
            "Grimlock",
            "Aria",
            "club",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut seq,
            &mut log,
        )
        .expect("Grimlock melee attacks Aria");
        let joined = log.join("\n");
        assert!(
            !joined.contains("dis:") && !joined.contains("Blurred"),
            "{ruleset}: Blindsight within range bypasses Blurred: {joined}"
        );
        assert!(
            joined.contains("HIT"),
            "{ruleset}: single roll hits: {joined}"
        );

        // Move Grimlock to 20 ft away (beyond blindsight 10 ft.); dart attack DOES suffer Blurred disadvantage.
        let grim = idx(&state, "Grimlock");
        state.combatants[grim].pos = Some(Position::cell(6, 2));
        state.combatants[grim].pose = None;
        reset_turn_economy(&mut state, "Grimlock");
        let mut log = Vec::new();
        let mut seq = SeqRng::new(&[17, 3, 2]);
        engine::attack(
            &mut state,
            "Grimlock",
            "Aria",
            "dart",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut seq,
            &mut log,
        )
        .expect("Grimlock dart attacks Aria from 20 ft");
        let joined = log.join("\n");
        assert!(
            joined.contains("dis:") && joined.contains("Blurred"),
            "{ruleset}: Blindsight out of range does NOT bypass Blurred: {joined}"
        );

        // Planetar (truesight 60 ft.) at 30 ft bypasses Blurred (single roll 14 -> HIT; Aria passes conc save 15).
        let mut log = Vec::new();
        let mut seq = SeqRng::new(&[14, 4, 15]);
        engine::attack(
            &mut state,
            "Planetar",
            "Aria",
            "bow",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut seq,
            &mut log,
        )
        .expect("Planetar attacks Aria with Truesight");
        let joined = log.join("\n");
        assert!(
            !joined.contains("dis:") && !joined.contains("Blurred"),
            "{ruleset}: Truesight within range bypasses Blurred: {joined}"
        );
        assert!(
            joined.contains("HIT"),
            "{ruleset}: Truesight hits: {joined}"
        );

        // Dropping concentration (casting Bless) removes Blurred and removes disadvantage.
        reset_turn_economy(&mut state, "Aria");
        cast(&mut state, "Aria", "bless", &["Bram"], None, None, &mut rng)
            .expect("bless replaces concentration");
        assert!(
            !has_cond(&state, "Aria", "blurred"),
            "{ruleset}: concentration drop removes blurred"
        );
        reset_turn_economy(&mut state, "Bandit");
        let mut log = Vec::new();
        let mut seq = SeqRng::new(&[15, 3]);
        engine::attack(
            &mut state,
            "Bandit",
            "Aria",
            "scimitar",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut seq,
            &mut log,
        )
        .expect("Bandit attacks unblurred Aria");
        let joined = log.join("\n");
        assert!(
            !joined.contains("dis:") && !joined.contains("Blurred"),
            "{ruleset}: no disadvantage after blur ends: {joined}"
        );
    }
}

// ---------------------------------------------------------------------------
// 2. Invisibility: self/ally, 2014 vs 2024 ends_on, upcast multi-target
// ---------------------------------------------------------------------------

#[test]
fn b8_invisibility_editions_self_ally_and_upcast() {
    for ruleset in EDITIONS {
        // Self-cast: stays invisible (OwnSpell from this cast must not strip it),
        // then casting another spell ends it.
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(2);
        cast(
            &mut state,
            "Aria",
            "invisibility",
            &["Aria"],
            None,
            None,
            &mut rng,
        )
        .expect("self invisibility casts");
        assert!(
            has_cond(&state, "Aria", "invisible"),
            "{ruleset}: self-cast invisibility persists"
        );
        reset_turn_economy(&mut state, "Aria");
        cast(
            &mut state,
            "Aria",
            "longstrider",
            &["Bram"],
            None,
            None,
            &mut rng,
        )
        .expect("casting another spell resolves");
        assert!(
            !has_cond(&state, "Aria", "invisible"),
            "{ruleset}: casting another spell ends invisibility"
        );

        // Ally-cast: ends on own_attack in both editions.
        let mut state = build_state(ruleset);
        cast(
            &mut state,
            "Aria",
            "invisibility",
            &["Bram"],
            None,
            None,
            &mut rng,
        )
        .expect("ally invisibility casts");
        assert!(
            has_cond(&state, "Bram", "invisible"),
            "{ruleset}: Bram invisible"
        );
        let mut log = Vec::new();
        let mut seq = SeqRng::new(&[15, 10, 4]);
        engine::attack(
            &mut state,
            "Bram",
            "Bandit",
            "longsword",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut seq,
            &mut log,
        )
        .expect("Bram attacks");
        assert!(
            !has_cond(&state, "Bram", "invisible"),
            "{ruleset}: own_attack ends invisibility"
        );

        // Edition split: dealing non-attack, non-spell damage (Acid Vial).
        // 2014: does NOT end invisibility; 2024: DOES end invisibility (`deals_damage`).
        let mut state = build_state(ruleset);
        cast(
            &mut state,
            "Aria",
            "invisibility",
            &["Bram"],
            None,
            None,
            &mut rng,
        )
        .expect("ally invisibility casts");
        cast(
            &mut state,
            "Bram",
            "acid-splash-vial",
            &["Bandit"],
            None,
            None,
            &mut FixedRng(4),
        )
        .expect("Bram uses non-spell damage ability");
        if ruleset == "2014" {
            assert!(
                has_cond(&state, "Bram", "invisible"),
                "2014: non-attack non-spell damage does not end invisibility"
            );
        } else {
            assert!(
                !has_cond(&state, "Bram", "invisible"),
                "2024: deals_damage ends invisibility"
            );
        }

        // Upcast with slot 3 -> 2 targets (Bram + Cora), both become invisible;
        // dropping concentration clears both.
        let mut state = build_state(ruleset);
        cast(
            &mut state,
            "Aria",
            "invisibility",
            &["Bram", "Cora"],
            Some(3),
            None,
            &mut rng,
        )
        .expect("upcast invisibility casts on 2 targets");
        assert!(
            has_cond(&state, "Bram", "invisible"),
            "{ruleset}: Bram invisible"
        );
        assert!(
            has_cond(&state, "Cora", "invisible"),
            "{ruleset}: Cora invisible"
        );

        reset_turn_economy(&mut state, "Aria");
        cast(&mut state, "Aria", "blur", &[], None, None, &mut rng)
            .expect("blur drops invisibility concentration");
        assert!(
            !has_cond(&state, "Bram", "invisible"),
            "{ruleset}: Bram cleared"
        );
        assert!(
            !has_cond(&state, "Cora", "invisible"),
            "{ruleset}: Cora cleared"
        );
    }
}

// ---------------------------------------------------------------------------
// 3. Longstrider: +10 ft speed, non-concentration, upcast multi-target
// ---------------------------------------------------------------------------

#[test]
fn b8_longstrider_speed_non_concentration_and_upcast() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(3);

        // Start concentration on Blur first to prove Longstrider does not break it.
        cast(&mut state, "Aria", "blur", &[], None, None, &mut rng).expect("blur casts");
        assert!(has_cond(&state, "Aria", "blurred"));

        let bram = idx(&state, "Bram");
        let cora = idx(&state, "Cora");

        // Upcast Longstrider at slot 2 -> 2 targets (Bram & Cora).
        reset_turn_economy(&mut state, "Aria");
        cast(
            &mut state,
            "Aria",
            "longstrider",
            &["Bram", "Cora"],
            Some(2),
            None,
            &mut rng,
        )
        .expect("upcast longstrider casts");

        assert!(
            has_cond(&state, "Bram", "longstrider"),
            "{ruleset}: Bram buffed"
        );
        assert!(
            has_cond(&state, "Cora", "longstrider"),
            "{ruleset}: Cora buffed"
        );

        // Advance to Bram's turn and Cora's turn: speed_left should be 40 (30 + 10) for both.
        state.turn = 0; // Aria -> Bram (1)
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("advance to Bram");
        assert_eq!(
            state.combatants[bram].speed_left, 40,
            "{ruleset}: Bram speed_left 30 -> 40"
        );
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("advance to Cora");
        assert_eq!(
            state.combatants[cora].speed_left, 40,
            "{ruleset}: Cora speed_left 30 -> 40"
        );
        assert!(
            has_cond(&state, "Aria", "blurred"),
            "{ruleset}: non-concentration longstrider preserves Blur"
        );
    }
}

// ---------------------------------------------------------------------------
// 4. Blindness/Deafness: 2014 30 ft vs 2024 120 ft, options 1/2, save_ends, upcast
// ---------------------------------------------------------------------------

#[test]
fn b8_blindness_deafness_range_options_save_ends_and_upcast() {
    for ruleset in EDITIONS {
        // Range difference: Archer is at 60 ft; Scout is at 125 ft.
        let mut state = build_state(ruleset);
        let far_res = cast(
            &mut state,
            "Aria",
            "blindness-deafness",
            &["Archer"],
            None,
            Some(1),
            &mut FixedRng(1),
        );
        if ruleset == "2014" {
            assert!(
                far_res.is_err(),
                "2014: 60 ft target must be out of 30 ft range"
            );
        } else {
            far_res.expect("2024: 60 ft target is within 120 ft range");
            assert!(has_cond(&state, "Archer", "blinded"));
        }

        let mut state = build_state(ruleset);
        let very_far_res = cast(
            &mut state,
            "Aria",
            "blindness-deafness",
            &["Scout"],
            None,
            Some(1),
            &mut FixedRng(1),
        );
        assert!(
            very_far_res.is_err(),
            "{ruleset}: 125 ft target is out of range"
        );

        // Option 1 (Blinded) + non-concentration + end-of-turn CON save_ends.
        let mut state = build_state(ruleset);
        cast(
            &mut state,
            "Aria",
            "blur",
            &[],
            None,
            None,
            &mut FixedRng(10),
        )
        .expect("blur casts");
        reset_turn_economy(&mut state, "Aria");
        cast(
            &mut state,
            "Aria",
            "blindness-deafness",
            &["Bandit"],
            None,
            Some(1),
            &mut FixedRng(2),
        )
        .expect("blindness-deafness option 1 casts");
        assert!(
            has_cond(&state, "Bandit", "blinded"),
            "{ruleset}: option 1 applies blinded"
        );
        assert!(
            has_cond(&state, "Aria", "blurred"),
            "{ruleset}: non-concentration preserves Blur"
        );

        // Advance to Bandit's turn, end Bandit's turn with failing CON save (2+1=3 < 15): stays blinded.
        let bandit = idx(&state, "Bandit");
        state.turn = bandit;
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut FixedRng(2), &mut log).expect("end Bandit turn (fail)");
        assert!(
            has_cond(&state, "Bandit", "blinded"),
            "{ruleset}: failed end-of-turn CON save keeps blinded"
        );

        // End Bandit's turn again with passing CON save (18+1=19 >= 15): clears blinded.
        state.turn = bandit;
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut FixedRng(18), &mut log).expect("end Bandit turn (pass)");
        assert!(
            !has_cond(&state, "Bandit", "blinded"),
            "{ruleset}: passed end-of-turn CON save removes blinded"
        );

        // Option 2 (Deafened) + upcast slot 3 targeting 2 enemies (Bandit & Grimlock).
        let mut state = build_state(ruleset);
        cast(
            &mut state,
            "Aria",
            "blindness-deafness",
            &["Bandit", "Grimlock"],
            Some(3),
            Some(2),
            &mut FixedRng(2),
        )
        .expect("upcast blindness-deafness option 2 casts");
        assert!(
            has_cond(&state, "Bandit", "deafened"),
            "{ruleset}: Bandit deafened"
        );
        assert!(
            has_cond(&state, "Grimlock", "deafened"),
            "{ruleset}: Grimlock deafened"
        );
    }
}

// ---------------------------------------------------------------------------
// 5. Heroism: frightened immunity, start-of-turn caster spell_mod Temp HP,
//    min-0 clamping, concentration drop, upcast multi-target, and validator check
// ---------------------------------------------------------------------------

#[test]
fn b8_heroism_frightened_immunity_start_of_turn_temp_hp_and_upcast() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(5);

        // Upcast Heroism at slot 2 -> 2 allies (Bram & Cora). Neither has spellcasting;
        // Aria has INT 18 (+4 spell_mod).
        cast(
            &mut state,
            "Aria",
            "heroism",
            &["Bram", "Cora"],
            Some(2),
            None,
            &mut rng,
        )
        .expect("upcast heroism casts");
        assert!(
            has_cond(&state, "Bram", "heroism"),
            "{ruleset}: Bram has heroism"
        );
        assert!(
            has_cond(&state, "Cora", "heroism"),
            "{ruleset}: Cora has heroism"
        );
        assert!(state.concentration.contains_key("Aria"));

        // Frightened immunity: applying frightened to Bram is rejected with clear log.
        let mut log = Vec::new();
        engine::add_condition(
            &mut state,
            "Bram",
            "frightened",
            &AddConditionOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("add_condition succeeds as no-op on immunity");
        assert!(
            !has_cond(&state, "Bram", "frightened"),
            "{ruleset}: heroism blocks frightened"
        );
        let joined = log.join("\n");
        assert!(
            joined.contains("Bram is immune to frightened (heroism)"),
            "{ruleset}: clear immunity log: {joined}"
        );

        // Start of Bram's turn grants Temp HP equal to Aria's spell_mod (+4).
        let bram = idx(&state, "Bram");
        assert_eq!(state.combatants[bram].temp_hp, 0);
        state.turn = 0; // Aria's turn -> next_turn advances to Bram (index 1).
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("advance to Bram's turn");
        assert_eq!(
            state.combatants[bram].temp_hp, 4,
            "{ruleset}: Bram gains +4 temp HP from Aria's spell_mod at start of turn: {:?}",
            log
        );

        // Non-stacking: if Bram already has 6 temp HP, next start-of-turn keeps 6.
        state.combatants[bram].temp_hp = 6;
        state.turn = 0;
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("advance to Bram's turn again");
        assert_eq!(
            state.combatants[bram].temp_hp, 6,
            "{ruleset}: higher temp HP is kept"
        );

        // Concentration drop removes heroism from both Bram & Cora, and frightened can now apply.
        reset_turn_economy(&mut state, "Aria");
        cast(&mut state, "Aria", "blur", &[], None, None, &mut rng)
            .expect("blur replaces concentration");
        assert!(
            !has_cond(&state, "Bram", "heroism"),
            "{ruleset}: Bram heroism cleared"
        );
        assert!(
            !has_cond(&state, "Cora", "heroism"),
            "{ruleset}: Cora heroism cleared"
        );

        let mut log = Vec::new();
        engine::add_condition(
            &mut state,
            "Bram",
            "frightened",
            &AddConditionOptions::default(),
            &mut rng,
            &mut log,
        )
        .expect("frightened now applies");
        assert!(
            has_cond(&state, "Bram", "frightened"),
            "{ruleset}: frightened applies after heroism ends"
        );

        // Negative spell_mod caster (Dull, CHA 8 -> -1) clamps Temp HP to 0.
        let mut state = build_state(ruleset);
        cast(
            &mut state,
            "Dull",
            "heroism",
            &["Bram"],
            None,
            None,
            &mut rng,
        )
        .expect("weak caster casts heroism");
        let bram = idx(&state, "Bram");
        state.turn = 0;
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("advance to Bram's turn");
        assert_eq!(
            state.combatants[bram].temp_hp, 0,
            "{ruleset}: negative spell_mod clamps Temp HP to 0"
        );
    }
}

#[test]
fn b8_validator_rejects_unknown_immune_condition_id() {
    let mut reg = load("2024");
    let bad: ConditionDef = from_value(json!({
        "id": "bad-immunity",
        "immune_conditions": ["not-a-real-condition"]
    }));
    reg.conditions.insert(bad.id.clone(), bad, source());
    let report = content::check::check(&reg);
    let errors: Vec<&str> = report.errors().map(|e| e.message.as_str()).collect();
    assert!(
        errors
            .iter()
            .any(|msg| msg.contains("bad-immunity") && msg.contains("not-a-real-condition")),
        "expected unknown immune_conditions error, got: {:?}",
        errors
    );
}
