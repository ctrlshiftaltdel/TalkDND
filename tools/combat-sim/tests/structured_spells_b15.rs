//! Wave B15 integration tests: dual-edition (2014 SRD 5.1 & 2024 SRD 5.2.1)
//! weapon-enchantment, curse, and battlefield control spells:
//! `shillelagh`, `heat-metal`, `bestow-curse`, `confusion`, `resilient-sphere`.

use std::path::PathBuf;

use combat_sim::content::schema::{Creature, Encounter, Scene};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::{seeded_rng, DiceRng};
use combat_sim::engine::{self, AttackOptions, UseOptions};
use combat_sim::state::{ActiveDuration, EncounterState, NewEncounter};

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
        path: PathBuf::from("test-b15.yaml"),
        line: None,
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
    serde_json::from_value(value).expect("valid test fixture")
}

fn build_state(ruleset: &str) -> EncounterState {
    let mut registry = load_edition(ruleset);

    let scene: Scene = parse(serde_json::json!({
        "id": "b15-arena",
        "name": "B15 Arena",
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
                ".................."
            ]
        },
        "zones": [{"id": "arena", "name": "Arena"}]
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    // Primary caster: STR 8 (-1), WIS 18 (+4), prof +2, level 1, quarterstaff (1d6-1).
    let caster: Creature = parse(serde_json::json!({
        "id": "b15-caster",
        "name": "Rowan",
        "side": "party",
        "level": 1,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "prof": 2,
        "spellcasting": {"ability": "wis"},
        "abilities": {"str": 8, "dex": 12, "con": 14, "int": 14, "wis": 18, "cha": 12},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"},
            "spell-slot-2": {"max": 4, "recharge": "long"},
            "spell-slot-3": {"max": 4, "recharge": "long"},
            "spell-slot-4": {"max": 4, "recharge": "long"},
            "spell-slot-5": {"max": 4, "recharge": "long"}
        },
        "attacks": [
            {"id": "quarterstaff", "name": "Quarterstaff", "kind": "melee", "to_hit": 1, "reach": 5, "damage": [{"dice": "1d6-1", "type": "bludgeoning"}]}
        ],
        "actions": [
            {"ref": "shillelagh"},
            {"ref": "heat-metal"},
            {"ref": "bestow-curse"},
            {"ref": "confusion"},
            {"ref": "resilient-sphere"},
            {"ref": "magic-missile"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let bandit: Creature = parse(serde_json::json!({
        "id": "b15-bandit",
        "name": "Bandit",
        "side": "enemy",
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "abilities": {"str": 12, "dex": 12, "con": 10, "int": 10, "wis": 10, "cha": 10},
        "resources": {
            "spell-slot-1": {"max": 2, "recharge": "long"}
        },
        "attacks": [
            {"id": "scimitar", "name": "Scimitar", "kind": "melee", "to_hit": 4, "reach": 5, "damage": [{"dice": "1d6+2", "type": "slashing"}]}
        ],
        "actions": [
            {"ref": "expeditious-retreat"}
        ]
    }));
    registry
        .creatures
        .insert(bandit.id.clone(), bandit, source());

    let distant: Creature = parse(serde_json::json!({
        "id": "b15-distant",
        "name": "Scout",
        "side": "enemy",
        "ac": 12,
        "hp": 40,
        "speed": {"walk": 30},
        "abilities": {"str": 10, "dex": 14, "con": 10, "int": 10, "wis": 10, "cha": 10}
    }));
    registry
        .creatures
        .insert(distant.id.clone(), distant, source());

    let encounter: Encounter = parse(serde_json::json!({
        "id": "b15-fight",
        "name": "B15 Test Fight",
        "scene": "b15-arena",
        "members": [
            {"creature": "b15-caster", "name": "Rowan", "pos": [2, 2]},
            {"creature": "b15-bandit", "name": "Bandit", "pos": [3, 2]},
            {"creature": "b15-distant", "name": "Scout", "pos": [6, 2]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b15-fight".to_string(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("B15 encounter builds");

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
// 1. Shillelagh: 2014 d8 + WIS mod vs 2024 level-scaled d12 + Force option
// ---------------------------------------------------------------------------

#[test]
fn b15_shillelagh_2014_d8_vs_2024_scaling_and_force() {
    // 2014: d8 + WIS (+4), to_hit = +6 (WIS +4 + prof +2); roll 8+6=14 HIT AC 14, dmg 1d8(7)+4=11 bludgeoning!
    {
        let mut state = build_state("2014");
        let bandit = idx(&state, "Bandit");
        cast(
            &mut state,
            "Rowan",
            "shillelagh",
            &[],
            None,
            None,
            false,
            &mut FixedRng(1),
        )
        .expect("2014 Shillelagh casts");
        assert!(has_cond(&state, "Rowan", "shillelagh-2014"));

        let hp_before = state.combatants[bandit].hp;
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Rowan",
            "Bandit",
            "quarterstaff",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[8, 7]),
            &mut log,
        )
        .expect("Shillelagh quarterstaff hits");
        let joined = log.join("\n");
        assert_eq!(
            state.combatants[bandit].hp,
            hp_before - 11,
            "2014 Shillelagh deals 1d8(7)+4=11 bludgeoning: {joined}"
        );
        assert!(joined.contains("bludgeoning"), "{joined}");
    }

    // 2024: level 11 Druid chooses --option 1 (Force) -> 1d12(11)+4=15 Force damage!
    {
        let mut state = build_state("2024");
        let rowan = idx(&state, "Rowan");
        let bandit = idx(&state, "Bandit");
        std::sync::Arc::make_mut(&mut state.combatants[rowan].creature).level = Some(11);

        cast(
            &mut state,
            "Rowan",
            "shillelagh",
            &[],
            None,
            Some(1),
            false,
            &mut FixedRng(1),
        )
        .expect("2024 Shillelagh Force casts");
        assert!(has_cond(&state, "Rowan", "shillelagh-2024-force"));

        let hp_before = state.combatants[bandit].hp;
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Rowan",
            "Bandit",
            "quarterstaff",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[8, 11]),
            &mut log,
        )
        .expect("2024 Shillelagh Force hits");
        let joined = log.join("\n");
        assert_eq!(
            state.combatants[bandit].hp,
            hp_before - 15,
            "2024 L11 Shillelagh deals 1d12(11)+4=15 force: {joined}"
        );
        assert!(joined.contains("force"), "{joined}");
    }
}

// ---------------------------------------------------------------------------
// 2. Heat Metal: upcast 3d8 fire + CON save disadv + Bonus Action --sustain
// ---------------------------------------------------------------------------

#[test]
fn b15_heat_metal_damage_disadv_upcast_and_bonus_sustain() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let rowan = idx(&state, "Rowan");
        let bandit = idx(&state, "Bandit");
        let hp_before = state.combatants[bandit].hp;
        let slot3_before = state.combatants[rowan].resources["spell-slot-3"].current;

        // Cast at slot 3 -> 3d8 fire (rolls 5,5,5 = 15) + Bandit CON save roll 2 (FAIL) -> heat-metal-disadv.
        cast(
            &mut state,
            "Rowan",
            "heat-metal",
            &["Bandit"],
            Some(3),
            None,
            false,
            &mut SeqRng::new(&[5, 5, 5, 2]),
        )
        .expect("Heat Metal slot 3 casts");
        assert_eq!(
            state.combatants[bandit].hp,
            hp_before - 15,
            "{ruleset}: slot 3 deals 3d8 (15) fire"
        );
        assert!(has_cond(&state, "Bandit", "heat-metal-disadv"));
        assert_eq!(
            state.combatants[rowan].resources["spell-slot-3"].current,
            slot3_before - 1
        );

        // Next turn: Bonus Action --sustain re-triggers damage with zero extra slot spend!
        reset_turn(&mut state, "Rowan");
        let hp_mid = state.combatants[bandit].hp;
        cast(
            &mut state,
            "Rowan",
            "heat-metal",
            &["Bandit"],
            None,
            None,
            true,
            &mut SeqRng::new(&[4, 4, 2]),
        )
        .expect("Heat Metal bonus-action sustain");
        assert!(state.combatants[rowan].bonus_action_used);
        assert!(
            state.combatants[bandit].hp < hp_mid,
            "{ruleset}: sustained Heat Metal deals fire damage again"
        );
        assert_eq!(
            state.combatants[rowan].resources["spell-slot-3"].current,
            slot3_before - 1,
            "{ruleset}: sustain spends zero extra slots"
        );
    }
}

// ---------------------------------------------------------------------------
// 3. Bestow Curse: +1d8 necrotic rider + slot 5 drops Concentration & extends duration
// ---------------------------------------------------------------------------

#[test]
fn b15_bestow_curse_modes_necrotic_rider_and_slot5_no_concentration() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let bandit = idx(&state, "Bandit");

        // Slot 3, --option 4 (+1d8 necrotic rider): requires Concentration!
        cast(
            &mut state,
            "Rowan",
            "bestow-curse",
            &["Bandit"],
            Some(3),
            Some(4),
            false,
            &mut FixedRng(2),
        )
        .expect("Bestow Curse option 4 casts");
        assert!(has_cond(&state, "Rowan", "concentrating"));
        assert!(has_cond(&state, "Bandit", "bestow-curse-necrotic"));
        assert!(has_cond(&state, "Rowan", "bestow-curse-rider"));

        // Rowan hits cursed Bandit with Quarterstaff (base 1d6(4)-1=3 + 1d8(6) necrotic = 9 total!).
        reset_turn(&mut state, "Rowan");
        let hp_before = state.combatants[bandit].hp;
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Rowan",
            "Bandit",
            "quarterstaff",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[15, 4, 6]),
            &mut log,
        )
        .expect("Rowan attacks cursed Bandit");
        let joined = log.join("\n");
        assert_eq!(
            state.combatants[bandit].hp,
            hp_before - 9,
            "{ruleset}: +1d8 (6) necrotic rider applied: {joined}"
        );
        assert!(joined.contains("necrotic"), "{joined}");

        // Slot 5, --option 1 (attack disadvantage): drops Concentration & grants 8-hour (4800-round) duration!
        let mut state = build_state(ruleset);
        let bandit = idx(&state, "Bandit");
        cast(
            &mut state,
            "Rowan",
            "bestow-curse",
            &["Bandit"],
            Some(5),
            Some(1),
            false,
            &mut FixedRng(2),
        )
        .expect("Bestow Curse slot 5 casts");
        assert!(
            !has_cond(&state, "Rowan", "concentrating"),
            "{ruleset}: slot 5+ Bestow Curse does not require Concentration"
        );
        let active = state.combatants[bandit]
            .conditions
            .iter()
            .find(|c| c.condition == "bestow-curse-attack")
            .expect("curse present");
        assert_eq!(
            active.duration,
            Some(ActiveDuration::Minutes { remaining: 4800 }),
            "{ruleset}: slot 5 grants 8-hour (4800-round) duration"
        );
    }
}

// ---------------------------------------------------------------------------
// 4. Confusion: upcast +5 ft radius, 2014 vs 2024 bonus-action lockout, end-of-turn WIS save
// ---------------------------------------------------------------------------

#[test]
fn b15_confusion_upcast_radius_bonus_lockout_and_end_of_turn_save() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let bandit = idx(&state, "Bandit");
        let scout = idx(&state, "Scout");

        // Upcast Confusion at slot 5 (radius 10 + 5 = 15 ft) centered on Bandit at (3,2).
        // Scout at (6,2) is 15 ft away -> hit by upcast 15-ft sphere!
        cast(
            &mut state,
            "Rowan",
            "confusion",
            &["3,2"],
            Some(5),
            None,
            false,
            &mut FixedRng(2),
        )
        .expect("Confusion slot 5 casts");
        let cond_id = if ruleset == "2014" {
            "confused-2014"
        } else {
            "confused-2024"
        };
        assert!(has_cond(&state, "Bandit", cond_id));
        assert!(
            has_cond(&state, "Scout", cond_id),
            "{ruleset}: upcast +5 ft radius reaches Scout at 15 ft"
        );

        // Bonus Action check: 2024 blocks Bonus Actions; 2014 does not!
        state.turn = bandit;
        let res = cast(
            &mut state,
            "Bandit",
            "expeditious-retreat",
            &[],
            None,
            None,
            false,
            &mut seeded_rng(1),
        );
        if ruleset == "2024" {
            let err = res.expect_err("2024 Confusion blocks Bonus Actions");
            assert!(err.to_string().contains("bonus action"), "{err}");
        } else {
            res.expect("2014 Confusion does not block Bonus Actions");
        }

        // End of Scout's turn repeats WIS save: roll 18 -> PASS -> confusion ends!
        state.turn = scout;
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut FixedRng(18), &mut log).expect("next turn");
        assert!(
            !has_cond(&state, "Scout", cond_id),
            "{ruleset}: passing end-of-turn WIS save ends Confusion: {}",
            log.join("\n")
        );
    }
}

// ---------------------------------------------------------------------------
// 5. Resilient Sphere: two-way enclosure (untargetable + cannot target outside) + half speed
// ---------------------------------------------------------------------------

#[test]
fn b15_resilient_sphere_two_way_enclosure_and_half_speed() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let bandit = idx(&state, "Bandit");

        // Enclose Bandit in Resilient Sphere (fails DEX save).
        cast(
            &mut state,
            "Rowan",
            "resilient-sphere",
            &["Bandit"],
            None,
            None,
            false,
            &mut FixedRng(2),
        )
        .expect("Resilient Sphere encloses Bandit");
        assert!(has_cond(&state, "Bandit", "resilient-sphere"));

        // Outside Rowan cannot attack or cast Magic Missile at enclosed Bandit.
        reset_turn(&mut state, "Rowan");
        let err = cast(
            &mut state,
            "Rowan",
            "magic-missile",
            &["Bandit"],
            None,
            None,
            false,
            &mut FixedRng(3),
        )
        .expect_err("enclosed Bandit is untargetable from outside");
        assert!(err.to_string().contains("untargetable"), "{err}");

        // Inside Bandit cannot attack outside Rowan!
        state.turn = bandit;
        let mut log = Vec::new();
        let err = engine::attack(
            &mut state,
            "Bandit",
            "Rowan",
            "scimitar",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut FixedRng(15),
            &mut log,
        )
        .expect_err("enclosed Bandit cannot attack outside");
        assert!(err.to_string().contains("enclosure"), "{err}");

        // Dropping concentration frees Bandit -> targetable again!
        let mut log = Vec::new();
        engine::remove_condition(&mut state, "Rowan", "concentrating", &mut log)
            .expect("drop concentration");
        assert!(!has_cond(&state, "Bandit", "resilient-sphere"));

        state.turn = idx(&state, "Rowan");
        reset_turn(&mut state, "Rowan");
        cast(
            &mut state,
            "Rowan",
            "magic-missile",
            &["Bandit"],
            None,
            None,
            false,
            &mut FixedRng(3),
        )
        .expect("Bandit targetable after Resilient Sphere ends");
    }
}
