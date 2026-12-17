//! Wave B13 integration tests: dual-edition (2014 SRD 5.1 & 2024 SRD 5.2.1)
//! mobility, stabilization, and combat buff spells:
//! `expeditious-retreat`, `jump`, `spare-the-dying`, `enlarge-reduce`, `mirror-image`.

use std::path::PathBuf;

use combat_sim::content::schema::{Creature, Encounter, Scene, Size};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::{seeded_rng, DiceRng, RollMode};
use combat_sim::engine::{self, AddConditionOptions, AttackOptions, UseOptions};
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
    ContentSources {
        campaign: Some(manifest.into()),
        ..ContentSources::default()
    }
    .load()
    .expect("edition rules load")
}

fn source() -> ContentSource {
    ContentSource {
        path: PathBuf::from("test-b13.yaml"),
        line: None,
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
    serde_json::from_value(value).expect("valid test fixture")
}

fn build_state(ruleset: &str) -> EncounterState {
    let mut registry = load_edition(ruleset);

    let scene: Scene = parse(serde_json::json!({
        "id": "b13-arena",
        "name": "B13 Arena",
        "mode": "grid",
        "light": "bright",
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": [
                "..................",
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

    // Primary caster with all 5 Wave B13 spells (DEX 14 -> +2 -> Mirror Image dup AC 12).
    let caster: Creature = parse(serde_json::json!({
        "id": "b13-caster",
        "name": "Rowan",
        "side": "party",
        "level": 1,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "prof": 3,
        "spellcasting": {"ability": "wis"},
        "abilities": {"str": 10, "dex": 14, "con": 14, "int": 14, "wis": 18, "cha": 12},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"},
            "spell-slot-2": {"max": 4, "recharge": "long"}
        },
        "actions": [
            {"ref": "expeditious-retreat"},
            {"ref": "jump"},
            {"ref": "spare-the-dying"},
            {"ref": "enlarge-reduce"},
            {"ref": "mirror-image"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let ally1: Creature = parse(serde_json::json!({
        "id": "b13-ally1",
        "name": "Dara",
        "side": "party",
        "ac": 15,
        "hp": 50,
        "speed": {"walk": 30},
        "prof": 2,
        "abilities": {"str": 14, "dex": 12, "con": 14, "int": 10, "wis": 12, "cha": 10},
        "attacks": [
            {"id": "longsword", "name": "Longsword", "kind": "melee", "to_hit": 5, "reach": 5, "damage": [{"dice": "1d8+2", "type": "slashing"}]}
        ]
    }));
    registry.creatures.insert(ally1.id.clone(), ally1, source());

    let ally2: Creature = parse(serde_json::json!({
        "id": "b13-ally2",
        "name": "Finn",
        "side": "party",
        "ac": 14,
        "hp": 50,
        "speed": {"walk": 30},
        "prof": 2,
        "abilities": {"str": 10, "dex": 14, "con": 12, "int": 10, "wis": 10, "cha": 10}
    }));
    registry.creatures.insert(ally2.id.clone(), ally2, source());

    let undead: Creature = parse(serde_json::json!({
        "id": "b13-undead",
        "name": "Zombie",
        "side": "party",
        "creature_type": "undead",
        "ac": 10,
        "hp": 30,
        "speed": {"walk": 20},
        "abilities": {"str": 12, "dex": 6, "con": 14, "int": 3, "wis": 6, "cha": 5}
    }));
    registry
        .creatures
        .insert(undead.id.clone(), undead, source());

    let bandit: Creature = parse(serde_json::json!({
        "id": "b13-bandit",
        "name": "Bandit",
        "side": "enemy",
        "ac": 12,
        "hp": 50,
        "speed": {"walk": 30},
        "abilities": {"str": 12, "dex": 12, "con": 10, "int": 10, "wis": 10, "cha": 10},
        "attacks": [
            {"id": "dagger", "name": "Dagger", "kind": "melee", "to_hit": 4, "reach": 5, "damage": [{"dice": "1d4", "type": "piercing"}]}
        ]
    }));
    registry
        .creatures
        .insert(bandit.id.clone(), bandit, source());

    let truesight_foe: Creature = parse(serde_json::json!({
        "id": "b13-seer",
        "name": "Seer",
        "side": "enemy",
        "ac": 13,
        "hp": 50,
        "speed": {"walk": 30},
        "senses": "truesight 30 ft.",
        "abilities": {"str": 12, "dex": 12, "con": 12, "int": 12, "wis": 14, "cha": 10},
        "attacks": [
            {"id": "claw", "name": "Claw", "kind": "melee", "to_hit": 5, "reach": 5, "damage": [{"dice": "1d6+2", "type": "slashing"}]}
        ]
    }));
    registry
        .creatures
        .insert(truesight_foe.id.clone(), truesight_foe, source());

    let encounter: Encounter = parse(serde_json::json!({
        "id": "b13-fight",
        "name": "B13 Test Fight",
        "scene": "b13-arena",
        "members": [
            {"creature": "b13-caster", "name": "Rowan", "pos": [2, 2]},
            {"creature": "b13-ally1", "name": "Dara", "pos": [3, 2]},
            {"creature": "b13-ally2", "name": "Finn", "pos": [2, 3]},
            {"creature": "b13-undead", "name": "Zombie", "pos": [1, 2]},
            {"creature": "b13-bandit", "name": "Bandit", "pos": [2, 1]},
            {"creature": "b13-seer", "name": "Seer", "pos": [3, 1]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b13-fight".to_string(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("B13 encounter builds");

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

// ---------------------------------------------------------------------------
// 1. Expeditious Retreat: immediate Dash on cast + Bonus Action --sustain Dash
// ---------------------------------------------------------------------------

#[test]
fn b13_expeditious_retreat_immediate_dash_and_bonus_sustain() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(1);
        let rowan = idx(&state, "Rowan");
        state.combatants[rowan].speed_left = 30;
        let slot1_before = state.combatants[rowan].resources["spell-slot-1"].current;

        cast(
            &mut state,
            "Rowan",
            "expeditious-retreat",
            &[],
            None,
            None,
            false,
            &mut rng,
        )
        .expect("expeditious-retreat casts");

        assert!(state.combatants[rowan].bonus_action_used);
        assert!(has_cond(&state, "Rowan", "expeditious-retreat"));
        assert_eq!(
            state.combatants[rowan].speed_left, 60,
            "{ruleset}: immediate Dash doubles speed_left from 30 -> 60"
        );
        assert_eq!(
            state.combatants[rowan].resources["spell-slot-1"].current,
            slot1_before - 1
        );

        // Next turn: --sustain takes Dash as Bonus Action with zero slot spend.
        reset_turn(&mut state, "Rowan");
        cast(
            &mut state,
            "Rowan",
            "expeditious-retreat",
            &[],
            None,
            None,
            true,
            &mut rng,
        )
        .expect("expeditious-retreat sustain Dash");
        assert!(state.combatants[rowan].bonus_action_used);
        assert_eq!(
            state.combatants[rowan].speed_left, 60,
            "{ruleset}: sustained Dash adds +30 speed_left"
        );
        assert_eq!(
            state.combatants[rowan].resources["spell-slot-1"].current,
            slot1_before - 1,
            "{ruleset}: sustain spends zero extra spell slots"
        );
    }
}

// ---------------------------------------------------------------------------
// 2. Jump: 2014 Action (single target) vs 2024 Bonus Action (+1 target upcast)
// ---------------------------------------------------------------------------

#[test]
fn b13_jump_2014_action_vs_2024_bonus_and_upcast() {
    // 2014: Action, single target, applies jump-2014, non-concentration.
    {
        let mut state = build_state("2014");
        let mut rng = seeded_rng(2);
        cast(
            &mut state,
            "Rowan",
            "jump",
            &["Dara"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect("2014 Jump casts");
        let rowan = idx(&state, "Rowan");
        assert!(state.combatants[rowan].action_used);
        assert!(!state.combatants[rowan].bonus_action_used);
        assert!(!has_cond(&state, "Rowan", "concentrating"));
        assert!(has_cond(&state, "Dara", "jump-2014"));
    }

    // 2024: Bonus Action, upcast slot 2 -> 2 targets (Dara & Finn), applies jump-2024.
    {
        let mut state = build_state("2024");
        let mut rng = seeded_rng(2);
        cast(
            &mut state,
            "Rowan",
            "jump",
            &["Dara", "Finn"],
            Some(2),
            None,
            false,
            &mut rng,
        )
        .expect("2024 Jump upcast casts");
        let rowan = idx(&state, "Rowan");
        assert!(state.combatants[rowan].bonus_action_used);
        assert!(!state.combatants[rowan].action_used);
        assert!(!has_cond(&state, "Rowan", "concentrating"));
        assert!(has_cond(&state, "Dara", "jump-2024"));
        assert!(has_cond(&state, "Finn", "jump-2024"));
    }
}

// ---------------------------------------------------------------------------
// 3. Spare the Dying: 2014 Touch + undead exclusion vs 2024 15-ft + cantrip range scaling
// ---------------------------------------------------------------------------

#[test]
fn b13_spare_the_dying_editions_exclusions_and_cantrip_range() {
    // 2014: Touch (5 ft) stabilizes living 0-HP ally; fails at 15 ft; no effect on Undead.
    {
        let mut state = build_state("2014");
        let mut rng = seeded_rng(3);
        let dara = idx(&state, "Dara");
        state.combatants[dara].hp = 0;
        state.combatants[dara].death_saves.stable = false;

        cast(
            &mut state,
            "Rowan",
            "spare-the-dying",
            &["Dara"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect("2014 Spare the Dying stabilizes Dara at 5 ft");
        assert!(state.combatants[dara].death_saves.stable);

        // Undead at 5 ft is NOT stabilized in 2014.
        reset_turn(&mut state, "Rowan");
        let zombie = idx(&state, "Zombie");
        state.combatants[zombie].hp = 0;
        state.combatants[zombie].death_saves.stable = false;
        let log = cast(
            &mut state,
            "Rowan",
            "spare-the-dying",
            &["Zombie"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect("2014 Spare the Dying resolves no-op on undead");
        assert!(
            !state.combatants[zombie].death_saves.stable,
            "2014: no effect on undead: {}",
            log.join("\n")
        );

        // 15 ft is out of Touch range in 2014.
        reset_turn(&mut state, "Rowan");
        let finn = idx(&state, "Finn");
        state.combatants[finn].hp = 0;
        state.combatants[finn].pos = Some(combat_sim::space::Position::cell(5, 2)); // 15 ft from (2,2)
        state.combatants[finn].pose = None;
        let err = cast(
            &mut state,
            "Rowan",
            "spare-the-dying",
            &["Finn"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect_err("2014: 15 ft out of Touch range");
        assert!(err.to_string().contains("out of range"), "{err}");
    }

    // 2024: 15 ft at L1, scales to 30 ft at L5, and works on Undead.
    {
        let mut state = build_state("2024");
        let mut rng = seeded_rng(3);
        let rowan = idx(&state, "Rowan");
        let finn = idx(&state, "Finn");
        state.combatants[finn].hp = 0;
        state.combatants[finn].death_saves.stable = false;
        state.combatants[finn].pos = Some(combat_sim::space::Position::cell(5, 2)); // 15 ft
        state.combatants[finn].pose = None;

        cast(
            &mut state,
            "Rowan",
            "spare-the-dying",
            &["Finn"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect("2024: 15 ft works at L1");
        assert!(state.combatants[finn].death_saves.stable);

        // At 30 ft: rejected at L1, succeeds at L5!
        reset_turn(&mut state, "Rowan");
        state.combatants[finn].death_saves.stable = false;
        state.combatants[finn].pos = Some(combat_sim::space::Position::cell(8, 2)); // 30 ft
        let err = cast(
            &mut state,
            "Rowan",
            "spare-the-dying",
            &["Finn"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect_err("2024 L1: 30 ft out of 15-ft range");
        assert!(err.to_string().contains("out of range"), "{err}");

        reset_turn(&mut state, "Rowan");
        std::sync::Arc::make_mut(&mut state.combatants[rowan].creature).level = Some(5);
        cast(
            &mut state,
            "Rowan",
            "spare-the-dying",
            &["Finn"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect("2024 L5: 30 ft succeeds via cantrip range scaling");
        assert!(state.combatants[finn].death_saves.stable);

        // 2024 has no undead exclusion.
        reset_turn(&mut state, "Rowan");
        let zombie = idx(&state, "Zombie");
        state.combatants[zombie].hp = 0;
        state.combatants[zombie].death_saves.stable = false;
        cast(
            &mut state,
            "Rowan",
            "spare-the-dying",
            &["Zombie"],
            None,
            None,
            false,
            &mut rng,
        )
        .expect("2024: stabilizes undead");
        assert!(state.combatants[zombie].death_saves.stable);
    }
}

// ---------------------------------------------------------------------------
// 4. Enlarge/Reduce: size +/-1, STR check/save adv/disadv, +1d4 / -1d4 (min 1)
// ---------------------------------------------------------------------------

#[test]
fn b13_enlarge_reduce_size_str_modifiers_and_damage_clamp() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let dara = idx(&state, "Dara");
        let bandit = idx(&state, "Bandit");

        // Enlarge willing ally Dara (--option 1, --voluntary-fail).
        cast(
            &mut state,
            "Rowan",
            "enlarge-reduce",
            &["Dara"],
            None,
            Some(1),
            false,
            &mut FixedRng(1),
        )
        .expect("Enlarge casts on willing Dara");
        assert_eq!(
            state.combatants[dara].effective_size(&state.content),
            Size::Large,
            "{ruleset}: Enlarge shifts Medium -> Large"
        );

        // STR check gets Advantage.
        let mut log = Vec::new();
        engine::check(
            &mut state,
            "Dara",
            "athletics",
            15,
            RollMode::Normal,
            0,
            &mut SeqRng::new(&[2, 17]),
            &mut log,
        )
        .expect("Athletics check");
        assert!(log.join("\n").contains("adv:"), "{ruleset}: STR check adv");

        // Enlarged Longsword hit: roll 15 (hit), base 1d8(4)+2=6 + 1d4(3) = 9 slashing!
        state.turn = dara;
        let hp_before = state.combatants[bandit].hp;
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Dara",
            "Bandit",
            "longsword",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[15, 4, 3]),
            &mut log,
        )
        .expect("Enlarged Dara attacks Bandit");
        assert_eq!(
            state.combatants[bandit].hp,
            hp_before - 9,
            "{ruleset}: Enlarge adds +1d4 (3) damage: {}",
            log.join("\n")
        );

        // Reduce unwilling Bandit (--option 2; Bandit rolls 2 on CON save -> FAIL).
        let rowan = idx(&state, "Rowan");
        state.turn = rowan;
        reset_turn(&mut state, "Rowan");
        cast(
            &mut state,
            "Rowan",
            "enlarge-reduce",
            &["Bandit"],
            None,
            Some(2),
            false,
            &mut FixedRng(2),
        )
        .expect("Reduce casts on Bandit");
        assert_eq!(
            state.combatants[bandit].effective_size(&state.content),
            Size::Small,
            "{ruleset}: Reduce shifts Medium -> Small"
        );

        // Reduced Bandit's STR save gets Disadvantage.
        let mut log = Vec::new();
        engine::save(
            &mut state,
            "Bandit",
            "str",
            15,
            RollMode::Normal,
            &mut SeqRng::new(&[18, 3]),
            &mut log,
        )
        .expect("Bandit STR save");
        assert!(
            log.join("\n").contains("dis:"),
            "{ruleset}: STR save disadv"
        );

        // Reduced Dagger hit: roll 15 (hit), base 1d4(2) - 1d4(4) -> clamped to minimum 1 damage!
        state.turn = bandit;
        let dara_hp = state.combatants[dara].hp;
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Bandit",
            "Dara",
            "dagger",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[15, 2, 4]),
            &mut log,
        )
        .expect("Reduced Bandit attacks Dara");
        assert_eq!(
            state.combatants[dara].hp,
            dara_hp - 1,
            "{ruleset}: Reduce -1d4 clamps damage to min 1: {}",
            log.join("\n")
        );
    }
}

// ---------------------------------------------------------------------------
// 5. Mirror Image: 2014 d20 redirect + dup AC vs 2024 on-hit d6 + sense immunity
// ---------------------------------------------------------------------------

#[test]
fn b13_mirror_image_2014_d20_vs_2024_d6_and_sense_immunity() {
    // 2014: PreRollD20 (6/8/11) vs duplicate AC 10 + DEX (+2) = 12.
    {
        let mut state = build_state("2014");
        let rowan = idx(&state, "Rowan");
        let bandit = idx(&state, "Bandit");
        let seer = idx(&state, "Seer");

        cast(
            &mut state,
            "Rowan",
            "mirror-image",
            &[],
            None,
            None,
            false,
            &mut FixedRng(1),
        )
        .expect("2014 Mirror Image casts");
        assert_eq!(
            state.combatants[rowan]
                .conditions
                .iter()
                .find(|c| c.condition == "mirror-image-2014")
                .and_then(|c| c.charges),
            Some(3)
        );

        // Attack 1: attack d20=8 (+4=12 >= dup AC 12), redirect d20=6 (>= 6 with 3 dupes) -> destroys 1 dup, 0 dmg to Rowan.
        state.turn = bandit;
        let hp_before = state.combatants[rowan].hp;
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Bandit",
            "Rowan",
            "dagger",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[8, 6]),
            &mut log,
        )
        .expect("Bandit attack 1");
        assert_eq!(state.combatants[rowan].hp, hp_before, "Rowan unharmed");
        assert_eq!(
            state.combatants[rowan]
                .conditions
                .iter()
                .find(|c| c.condition == "mirror-image-2014")
                .and_then(|c| c.charges),
            Some(2),
            "1 duplicate destroyed: {}",
            log.join("\n")
        );

        // Attack 2: attack d20=5 (+4=9 < dup AC 12), redirect d20=8 (>= 8 with 2 dupes) -> misses dup, dup intact (still 2).
        reset_turn(&mut state, "Bandit");
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Bandit",
            "Rowan",
            "dagger",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[5, 8]),
            &mut log,
        )
        .expect("Bandit attack 2");
        assert_eq!(state.combatants[rowan].hp, hp_before);
        assert_eq!(
            state.combatants[rowan]
                .conditions
                .iter()
                .find(|c| c.condition == "mirror-image-2014")
                .and_then(|c| c.charges),
            Some(2),
            "missed duplicate stays intact: {}",
            log.join("\n")
        );

        // Truesight attacker (Seer) ignores Mirror Image completely and hits Rowan!
        state.turn = seer;
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Seer",
            "Rowan",
            "claw",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[15, 4]),
            &mut log,
        )
        .expect("Seer with truesight attacks Rowan");
        assert_eq!(
            state.combatants[rowan].hp,
            hp_before - 6,
            "truesight bypasses Mirror Image: {}",
            log.join("\n")
        );
    }

    // 2024: OnHitD6 (roll 1d6 per remaining duplicate; any >= 3 redirects & destroys 1).
    {
        let mut state = build_state("2024");
        let rowan = idx(&state, "Rowan");
        let bandit = idx(&state, "Bandit");

        cast(
            &mut state,
            "Rowan",
            "mirror-image",
            &[],
            None,
            None,
            false,
            &mut FixedRng(1),
        )
        .expect("2024 Mirror Image casts");

        // Hit Rowan (d20=15 +4=19 >= AC 14), 3d6 rolls [1, 2, 4] -> >= 3 -> redirects & destroys 1 dup, 0 dmg to Rowan.
        state.turn = bandit;
        let hp_before = state.combatants[rowan].hp;
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Bandit",
            "Rowan",
            "dagger",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[15, 1, 2, 4]),
            &mut log,
        )
        .expect("2024 attack 1 redirected");
        assert_eq!(state.combatants[rowan].hp, hp_before);
        assert_eq!(
            state.combatants[rowan]
                .conditions
                .iter()
                .find(|c| c.condition == "mirror-image-2024")
                .and_then(|c| c.charges),
            Some(2),
            "2024: 1 duplicate destroyed on 3+: {}",
            log.join("\n")
        );

        // Hit Rowan (d20=15), 2d6 rolls [1, 2] -> none >= 3 -> hits Rowan for 1d4(3) damage!
        reset_turn(&mut state, "Bandit");
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Bandit",
            "Rowan",
            "dagger",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[15, 1, 2, 3]),
            &mut log,
        )
        .expect("2024 attack 2 hits real Rowan");
        assert_eq!(
            state.combatants[rowan].hp,
            hp_before - 3,
            "2024: no 3+ on d6s means Rowan takes damage: {}",
            log.join("\n")
        );

        // Blinded attacker ignores Mirror Image (auto-bypasses duplicates).
        let mut log = Vec::new();
        engine::add_condition(
            &mut state,
            "Bandit",
            "blinded",
            &AddConditionOptions::default(),
            &mut FixedRng(1),
            &mut log,
        )
        .expect("blind Bandit");
        reset_turn(&mut state, "Bandit");
        let hp_mid = state.combatants[rowan].hp;
        let mut log = Vec::new();
        // Blinded has disadvantage -> roll [15, 15] -> hit, bypasses mirror image -> 1d4(4) dmg!
        engine::attack(
            &mut state,
            "Bandit",
            "Rowan",
            "dagger",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[15, 15, 4]),
            &mut log,
        )
        .expect("blinded Bandit bypasses Mirror Image");
        assert_eq!(
            state.combatants[rowan].hp,
            hp_mid - 4,
            "2024: blinded attacker bypasses Mirror Image: {}",
            log.join("\n")
        );
    }
}
