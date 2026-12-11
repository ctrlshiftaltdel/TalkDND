//! B5a structured L6-9 spells: Harm, Divine Word, Regenerate, Power Word Stun,
//! and Power Word Kill (Issue #562).
//!
//! Uses the real `LetsPlay/Rules/combat` 2014 and 2024 layers with synthetic
//! encounters so every HP threshold, save outcome, condition trigger, and
//! edition difference is exercised deterministically.

use std::fs;

use combat_sim::content::check::check;
use combat_sim::content::schema::{Ability, ConditionDef, Creature, Encounter, Scene};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, RestKind, UseOptions};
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
const PACK_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2014/srd/srd-5.1-spells.pack.json"
);
const PACK_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2024/srd/srd-5.2.1-spells.pack.json"
);
const SRD_2014_OVERLAY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2014/srd/srd-spells.yaml"
);

const EDITIONS: [&str; 2] = ["2014", "2024"];
const B5A_SPELLS: [&str; 5] = [
    "harm",
    "divine-word",
    "regenerate",
    "power-word-stun",
    "power-word-kill",
];

fn source() -> ContentSource {
    ContentSource::new("synthetic-b5a", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic B5a content should deserialize")
}

fn manifest(edition: &str) -> &'static str {
    match edition {
        "2014" => RULES_2014,
        "2024" => RULES_2024,
        other => panic!("unknown edition `{other}`"),
    }
}

fn pack_path(edition: &str) -> &'static str {
    match edition {
        "2014" => PACK_2014,
        "2024" => PACK_2024,
        other => panic!("unknown edition `{other}`"),
    }
}

fn load(edition: &str) -> ContentRegistry {
    ContentSources {
        campaign: Some(manifest(edition).into()),
        ..ContentSources::default()
    }
    .load()
    .unwrap_or_else(|error| panic!("{edition}: real ruleset should load: {error}"))
}

fn pack_manual(edition: &str, id: &str) -> String {
    let path = pack_path(edition);
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let pack: Value = serde_json::from_str(&text).expect("pack json");
    pack["content"]["abilities"]
        .as_array()
        .expect("abilities array")
        .iter()
        .find(|a| a["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("{id} missing from {path}"))["manual"]
        .as_str()
        .expect("manual text")
        .to_string()
}

struct ActorSpec<'a> {
    name: &'a str,
    kind: &'a str,
    side: &'a str,
    pos: [i32; 2],
    hp: i32,
    con: i32,
    cha: i32,
}

fn fight(edition: &str, dc: i32, actors: &[ActorSpec<'_>]) -> EncounterState {
    let mut registry = load(edition);

    let scene: Scene = from_value(json!({
        "id": "b5a-arena",
        "name": "B5a Arena",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec![".".repeat(20); 20]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    let caster: Creature = from_value(json!({
        "id": "b5a-caster",
        "name": "Caster",
        "kind": "pc",
        "side": "party",
        "level": 17,
        "ac": 16,
        "hp": 120,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 6,
        "abilities": {"str": 10, "dex": 12, "con": 14, "int": 18, "wis": 20, "cha": 16},
        "spellcasting": {"ability": "wis", "attack": 11, "dc": dc},
        "resources": {
            "spell-slot-6": {"max": 3, "recharge": "long"},
            "spell-slot-7": {"max": 3, "recharge": "long"},
            "spell-slot-8": {"max": 3, "recharge": "long"},
            "spell-slot-9": {"max": 3, "recharge": "long"}
        },
        "actions": [
            {"ref": "harm"},
            {"ref": "divine-word"},
            {"ref": "regenerate"},
            {"ref": "power-word-stun"},
            {"ref": "power-word-kill"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let mut members = vec![json!({
        "creature": "b5a-caster",
        "name": "Caster",
        "pos": [2, 2]
    })];

    for spec in actors {
        let id = format!("b5a-{}", spec.name.to_ascii_lowercase().replace(' ', "-"));
        let actor: Creature = from_value(json!({
            "id": id,
            "name": spec.name,
            "kind": spec.kind,
            "side": spec.side,
            "ac": 12,
            "hp": spec.hp,
            "speed": {"walk": 30},
            "init_bonus": 0,
            "prof": 2,
            "abilities": {
                "str": 10,
                "dex": 10,
                "con": spec.con,
                "int": 10,
                "wis": 10,
                "cha": spec.cha
            }
        }));
        registry.creatures.insert(actor.id.clone(), actor, source());
        members.push(json!({
            "creature": id,
            "name": spec.name,
            "pos": spec.pos
        }));
    }

    let encounter: Encounter = from_value(json!({
        "id": "b5a-fight",
        "name": "B5a Fight",
        "scene": "b5a-arena",
        "party_zone": "floor",
        "members": members
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b5a-fight".into(),
            party: Vec::new(),
            party_zone: Some("floor".into()),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("B5a encounter builds");
    state.initiative = (0..state.combatants.len()).collect();
    state.round = 1;
    state.turn = 0;
    state
}

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn has_cond(state: &EncounterState, name: &str, cond: &str) -> bool {
    state.combatants[index(state, name)].has_condition(&state.content, cond)
}

fn cast(state: &mut EncounterState, ability: &str, targets: &[&str]) -> Vec<String> {
    let caster = index(state, "Caster");
    state.combatants[caster].action_used = false;
    state.combatants[caster].bonus_action_used = false;
    let mut rng = seeded_rng(19);
    let mut log = Vec::new();
    engine::use_ability(
        state,
        "Caster",
        ability,
        &UseOptions {
            targets: targets.iter().map(|s| (*s).to_string()).collect(),
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap_or_else(|e| panic!("cast `{ability}` on {targets:?} failed: {e}"));
    log
}

fn next_turn(state: &mut EncounterState) -> Vec<String> {
    let mut rng = seeded_rng(29);
    let mut log = Vec::new();
    engine::next_turn(state, &mut rng, &mut log).expect("next turn");
    log
}

// ---------------------------------------------------------------------------
// B5a-01: Data layer verification
// ---------------------------------------------------------------------------

#[test]
fn b5a_01_data_resolves_from_the_handwritten_layer_and_matches_the_packs() {
    for edition in EDITIONS {
        let registry = load(edition);
        let expected_file = format!("{edition}/spells.yaml");
        for id in B5A_SPELLS {
            let entry = registry
                .abilities
                .get(id)
                .unwrap_or_else(|| panic!("{edition} missing `{id}`"));
            assert!(entry.todo.is_empty(), "{edition} `{id}`: unexpected todo");
            assert!(
                entry.spell.is_some(),
                "{edition} `{id}`: handwritten layer needs spell metadata"
            );
            assert_eq!(
                entry.manual.as_deref(),
                Some(pack_manual(edition, id).as_str()),
                "{edition} `{id}`: manual must match SRD pack verbatim"
            );
            let source = registry
                .source_of(combat_sim::content::ItemKind::Ability, id)
                .unwrap_or_else(|| panic!("{edition} `{id}` source"));
            assert!(
                source.path.ends_with(&expected_file)
                    || source.path.ends_with(expected_file.replace('/', "\\")),
                "{edition} `{id}` should come from {expected_file}: {}",
                source.path.display()
            );
        }
    }

    let overlay = fs::read_to_string(SRD_2014_OVERLAY).expect("read 2014 srd-spells.yaml");
    for id in B5A_SPELLS {
        assert!(
            !overlay.contains(&format!("\n  id: {id}\n")),
            "2014/srd/srd-spells.yaml must not keep a `{id}` placeholder"
        );
    }
}

// ---------------------------------------------------------------------------
// B5a-02: Harm — min_hp: 1 (2014) vs 0 HP (2024), reduce_max_hp only on fail,
//         and Long Rest clearing max_hp_reduction.
// ---------------------------------------------------------------------------

#[test]
fn b5a_02_harm_min_hp_and_max_hp_reduction_by_edition() {
    for edition in EDITIONS {
        // Guaranteed failed save (DC 30 vs CON 2 -> -4 mod): target has 20 HP.
        let mut fail_state = fight(
            edition,
            30,
            &[ActorSpec {
                name: "Foe",
                kind: "monster",
                side: "enemy",
                pos: [4, 2],
                hp: 20,
                con: 2,
                cha: 10,
            }],
        );
        let log = cast(&mut fail_state, "harm", &["Foe"]);
        let foe_idx = index(&fail_state, "Foe");
        let foe_hp = fail_state.combatants[foe_idx].hp;
        let foe_max_red = fail_state.combatants[foe_idx].max_hp_reduction;
        let foe_eff_max = (fail_state.combatants[foe_idx].max_hp - foe_max_red).max(1);
        if edition == "2014" {
            assert_eq!(foe_hp, 1, "2014 Harm cannot reduce HP below 1: {log:?}");
            assert!(
                !fail_state.combatants[foe_idx].is_dead(),
                "2014 Harm leaves target alive"
            );
            assert!(
                foe_max_red > 0,
                "2014 Harm reduces max HP on failed save: {log:?}"
            );
            assert_eq!(
                foe_eff_max, 1,
                "2014 Harm max HP reduction clamps effective max HP to min 1"
            );
        } else {
            assert_eq!(foe_hp, 0, "2024 Harm can reduce HP to 0: {log:?}");
            assert!(
                fail_state.combatants[foe_idx].is_dead(),
                "2024 Harm kills 0-HP monster"
            );
            assert!(
                foe_max_red > 0,
                "2024 Harm reduces max HP on failed save: {log:?}"
            );
            assert_eq!(
                foe_eff_max, 1,
                "2024 Harm max HP reduction clamps effective max HP to min 1"
            );
        }

        // Guaranteed successful save (DC 1 vs CON 30 -> +10 mod): half damage,
        // and NO max HP reduction in either edition.
        let mut save_state = fight(
            edition,
            1,
            &[ActorSpec {
                name: "Tank",
                kind: "monster",
                side: "enemy",
                pos: [4, 2],
                hp: 200,
                con: 30,
                cha: 10,
            }],
        );
        let log = cast(&mut save_state, "harm", &["Tank"]);
        let tank = &save_state.combatants[index(&save_state, "Tank")];
        assert!(
            tank.hp < 200,
            "{edition}: half damage should apply: {log:?}"
        );
        assert_eq!(
            tank.max_hp_reduction, 0,
            "{edition}: successful save must NOT reduce max HP: {log:?}"
        );

        // Long rest clears max_hp_reduction on surviving creature.
        let mut rest_state = fight(
            edition,
            30,
            &[ActorSpec {
                name: "Hero",
                kind: "pc",
                side: "enemy",
                pos: [4, 2],
                hp: 150,
                con: 2,
                cha: 10,
            }],
        );
        cast(&mut rest_state, "harm", &["Hero"]);
        let hero_idx = index(&rest_state, "Hero");
        assert!(rest_state.combatants[hero_idx].max_hp_reduction > 0);
        let mut rest_log = Vec::new();
        let mut rng = seeded_rng(7);
        engine::rest(
            &mut rest_state,
            RestKind::Long,
            Some("Hero"),
            None,
            &mut rng,
            &mut rest_log,
        )
        .expect("long rest");
        assert_eq!(
            rest_state.combatants[hero_idx].max_hp_reduction, 0,
            "{edition}: long rest restores max HP reduction"
        );
        assert_eq!(rest_state.combatants[hero_idx].hp, 150);
    }
}

// ---------------------------------------------------------------------------
// B5a-03: Power Word Stun — <=150 HP stunned + EOT CON save; >150 HP no-op
//         (2014) vs speed 0 until start of caster's next turn (2024).
// ---------------------------------------------------------------------------

#[test]
fn b5a_03_power_word_stun_threshold_and_edition_fallback() {
    for edition in EDITIONS {
        // At threshold (150 HP): stunned with end-of-turn CON save.
        let mut at_limit = fight(
            edition,
            18,
            &[ActorSpec {
                name: "Foe",
                kind: "monster",
                side: "enemy",
                pos: [4, 2],
                hp: 150,
                con: 30, // +10 mod -> passes EOT save easily
                cha: 10,
            }],
        );
        cast(&mut at_limit, "power-word-stun", &["Foe"]);
        assert!(
            has_cond(&at_limit, "Foe", "stunned"),
            "{edition}: <=150 HP must be stunned"
        );
        // Advance to Foe's turn, then end Foe's turn to trigger end-of-turn CON save.
        next_turn(&mut at_limit);
        let eot_log = next_turn(&mut at_limit);
        assert!(
            !has_cond(&at_limit, "Foe", "stunned"),
            "{edition}: high-CON target should shake off stunned at end of turn: {eot_log:?}"
        );

        // Above threshold (151 HP): 2014 no-op vs 2024 power-word-stun-slowed.
        let mut above = fight(
            edition,
            18,
            &[ActorSpec {
                name: "Titan",
                kind: "monster",
                side: "enemy",
                pos: [4, 2],
                hp: 151,
                con: 10,
                cha: 10,
            }],
        );
        let log = cast(&mut above, "power-word-stun", &["Titan"]);
        assert!(
            !has_cond(&above, "Titan", "stunned"),
            "{edition}: >150 HP not stunned"
        );
        if edition == "2014" {
            assert!(
                !has_cond(&above, "Titan", "power-word-stun-slowed"),
                "2014 has no slowed fallback"
            );
            assert!(
                log.iter().any(|l| l.contains("no effect")),
                "2014 logs no effect: {log:?}"
            );
        } else {
            assert!(
                has_cond(&above, "Titan", "power-word-stun-slowed"),
                "2024 applies power-word-stun-slowed: {log:?}"
            );
            // Titan's turn starts: speed_zero sets speed_left to 0.
            next_turn(&mut above);
            assert_eq!(
                above.combatants[index(&above, "Titan")].speed_left,
                0,
                "2024 slowed target has 0 speed on its turn"
            );
            // Caster's next turn starts: power-word-stun-slowed expires.
            next_turn(&mut above);
            assert!(
                !has_cond(&above, "Titan", "power-word-stun-slowed"),
                "2024 power-word-stun-slowed expires at start of caster's next turn"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// B5a-04: Power Word Kill — <=100 HP instant kill; >100 HP no-op (2014) vs
//         12d12 psychic damage (2024).
// ---------------------------------------------------------------------------

#[test]
fn b5a_04_power_word_kill_threshold_and_edition_fallback() {
    for edition in EDITIONS {
        // At threshold (100 HP): instant kill in both editions.
        let mut at_limit = fight(
            edition,
            18,
            &[ActorSpec {
                name: "Target",
                kind: "monster",
                side: "enemy",
                pos: [4, 2],
                hp: 100,
                con: 10,
                cha: 10,
            }],
        );
        let log = cast(&mut at_limit, "power-word-kill", &["Target"]);
        let target = &at_limit.combatants[index(&at_limit, "Target")];
        assert_eq!(
            target.hp, 0,
            "{edition}: <=100 HP killed instantly: {log:?}"
        );
        assert!(target.is_dead(), "{edition}: target marked dead");

        // Also verify Effect::Kill kills a PC outright (3 death save failures, no dying state).
        let mut pc_limit = fight(
            edition,
            18,
            &[ActorSpec {
                name: "Hero",
                kind: "pc",
                side: "enemy",
                pos: [4, 2],
                hp: 100,
                con: 10,
                cha: 10,
            }],
        );
        cast(&mut pc_limit, "power-word-kill", &["Hero"]);
        let hero = &pc_limit.combatants[index(&pc_limit, "Hero")];
        assert_eq!(hero.hp, 0, "{edition}: PC <=100 HP dropped to 0");
        assert!(
            hero.is_dead(),
            "{edition}: PC killed outright by Power Word Kill"
        );
        assert!(!hero.is_dying(), "{edition}: PC skips dying state");

        // Above threshold (200 HP): 2014 no-op vs 2024 12d12 psychic.
        let mut above = fight(
            edition,
            18,
            &[ActorSpec {
                name: "Boss",
                kind: "monster",
                side: "enemy",
                pos: [4, 2],
                hp: 200,
                con: 10,
                cha: 10,
            }],
        );
        let log = cast(&mut above, "power-word-kill", &["Boss"]);
        let boss = &above.combatants[index(&above, "Boss")];
        if edition == "2014" {
            assert_eq!(boss.hp, 200, "2014 >100 HP takes no damage: {log:?}");
            assert!(log.iter().any(|l| l.contains("no effect")));
        } else {
            assert!(
                boss.hp < 200,
                "2024 >100 HP takes 12d12 psychic damage: {log:?}"
            );
            assert!(
                log.iter()
                    .any(|l| l.contains("12d12(") && l.contains("psychic")),
                "2024 logs 12d12 psychic: {log:?}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// B5a-05: Divine Word — all 5 HP thresholds on failed CHA save + bonus action
// ---------------------------------------------------------------------------

#[test]
fn b5a_05_divine_word_hp_thresholds() {
    for edition in EDITIONS {
        let mut state = fight(
            edition,
            30, // guaranteed failed CHA save against CHA 2 (-4)
            &[
                ActorSpec {
                    name: "T20",
                    kind: "monster",
                    side: "enemy",
                    pos: [3, 2],
                    hp: 20,
                    con: 10,
                    cha: 2,
                },
                ActorSpec {
                    name: "T30",
                    kind: "monster",
                    side: "enemy",
                    pos: [4, 2],
                    hp: 30,
                    con: 10,
                    cha: 2,
                },
                ActorSpec {
                    name: "T40",
                    kind: "monster",
                    side: "enemy",
                    pos: [5, 2],
                    hp: 40,
                    con: 10,
                    cha: 2,
                },
                ActorSpec {
                    name: "T50",
                    kind: "monster",
                    side: "enemy",
                    pos: [3, 3],
                    hp: 50,
                    con: 10,
                    cha: 2,
                },
                ActorSpec {
                    name: "T51",
                    kind: "monster",
                    side: "enemy",
                    pos: [4, 3],
                    hp: 51,
                    con: 10,
                    cha: 2,
                },
            ],
        );
        let log = cast(
            &mut state,
            "divine-word",
            &["T20", "T30", "T40", "T50", "T51"],
        );
        let caster = &state.combatants[index(&state, "Caster")];
        assert!(
            caster.bonus_action_used,
            "{edition}: Divine Word is a bonus action"
        );
        assert!(!caster.action_used, "{edition}: action remains unused");

        let t20 = &state.combatants[index(&state, "T20")];
        assert_eq!(t20.hp, 0, "{edition}: <=20 HP killed: {log:?}");
        assert!(t20.is_dead());

        assert_eq!(state.combatants[index(&state, "T30")].hp, 30);
        assert!(has_cond(&state, "T30", "blinded"));
        assert!(has_cond(&state, "T30", "deafened"));
        assert!(has_cond(&state, "T30", "stunned"));

        assert!(has_cond(&state, "T40", "blinded"));
        assert!(has_cond(&state, "T40", "deafened"));
        assert!(!has_cond(&state, "T40", "stunned"));

        assert!(!has_cond(&state, "T50", "blinded"));
        assert!(has_cond(&state, "T50", "deafened"));
        assert!(!has_cond(&state, "T50", "stunned"));

        assert!(!has_cond(&state, "T51", "blinded"));
        assert!(!has_cond(&state, "T51", "deafened"));
        assert!(!has_cond(&state, "T51", "stunned"));
    }
}

// ---------------------------------------------------------------------------
// B5a-06: Regenerate — immediate 4d8+15 heal + start-of-turn +1 HP including
//         waking a dying 0-HP PC before death saves.
// ---------------------------------------------------------------------------

#[test]
fn b5a_06_regenerate_immediate_heal_and_start_of_turn_recovery() {
    for edition in EDITIONS {
        let mut state = fight(
            edition,
            18,
            &[ActorSpec {
                name: "Ally",
                kind: "pc",
                side: "party",
                pos: [3, 2],
                hp: 100,
                con: 14,
                cha: 10,
            }],
        );
        let ally_idx = index(&state, "Ally");
        state.combatants[ally_idx].hp = 10;

        // In combat, Regenerate's 1-minute casting time is enforced (long-cast guard).
        let mut rng = seeded_rng(19);
        let mut reject_log = Vec::new();
        let err = engine::use_ability(
            &mut state,
            "Caster",
            "regenerate",
            &UseOptions {
                targets: vec!["Ally".into()],
                ..UseOptions::default()
            },
            &mut rng,
            &mut reject_log,
        )
        .expect_err("1-minute spell must be blocked inside a combat round");
        assert!(
            err.to_string()
                .contains("cannot be completed within a combat round"),
            "{edition}: unexpected error: {err}"
        );

        // Clone Regenerate's exact effects into an action-speed wrapper to verify
        // the 4d8+15 heal + regenerating condition end-to-end.
        let mut instant_regen = state.content.abilities.get("regenerate").unwrap().clone();
        instant_regen.id = "regenerate-resolved".into();
        instant_regen.spell = None;
        std::sync::Arc::make_mut(&mut state.content)
            .abilities
            .insert("regenerate-resolved".into(), instant_regen, source());
        let caster_idx = index(&state, "Caster");
        std::sync::Arc::make_mut(&mut state.combatants[caster_idx].creature)
            .actions
            .get_or_insert_with(Vec::new)
            .push(from_value(json!({"ref": "regenerate-resolved"})));

        let log = cast(&mut state, "regenerate-resolved", &["Ally"]);
        let hp_after_cast = state.combatants[ally_idx].hp;
        assert!(
            (29..=57).contains(&hp_after_cast),
            "{edition}: 10 + (4d8+15) must be in 29..=57, got {hp_after_cast}: {log:?}"
        );
        assert!(
            has_cond(&state, "Ally", "regenerating"),
            "{edition}: regenerating condition must be applied"
        );

        // Start of Ally's turn heals +1 HP.
        let turn_log = next_turn(&mut state);
        assert_eq!(
            state.combatants[ally_idx].hp,
            hp_after_cast + 1,
            "{edition}: regenerating heals 1 HP at start of turn: {turn_log:?}"
        );

        // Drop Ally to 0 HP (dying); advance around to Ally's next turn.
        // Regenerate wakes Ally at 1 HP BEFORE death saves run.
        let mut rng = seeded_rng(41);
        let mut dmg_log = Vec::new();
        engine::damage(
            &mut state,
            "Ally",
            "100",
            None,
            false,
            &mut rng,
            &mut dmg_log,
        )
        .expect("drop Ally to 0");
        assert_eq!(state.combatants[ally_idx].hp, 0);
        assert!(state.combatants[ally_idx].is_dying());

        next_turn(&mut state); // Caster's turn
        let wake_log = next_turn(&mut state); // Ally's turn starts
        assert_eq!(
            state.combatants[ally_idx].hp, 1,
            "{edition}: regenerating wakes 0-HP ally at 1 HP: {wake_log:?}"
        );
        assert!(
            !has_cond(&state, "Ally", "unconscious"),
            "{edition}: waking from 0 HP clears unconscious"
        );
        let ally = &state.combatants[ally_idx];
        assert_eq!(
            ally.death_saves.successes + ally.death_saves.failures,
            0,
            "{edition}: no death save rolled after start-of-turn heal: {wake_log:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// B5a-07: Legacy save compatibility & content check validation
// ---------------------------------------------------------------------------

#[test]
fn b5a_07_legacy_save_compat_and_content_check_validation() {
    let state = fight(
        "2024",
        18,
        &[ActorSpec {
            name: "Probe",
            kind: "monster",
            side: "enemy",
            pos: [3, 2],
            hp: 30,
            con: 10,
            cha: 10,
        }],
    );
    let serialized = serde_json::to_value(&state).expect("serialize state");
    let combatant_obj = serialized["combatants"][0]
        .as_object()
        .expect("combatant object");
    assert!(
        !combatant_obj.contains_key("max_hp_reduction"),
        "default 0 max_hp_reduction must be omitted from JSON"
    );
    let restored: EncounterState =
        serde_json::from_value(serialized).expect("deserialize legacy-compatible state");
    assert_eq!(restored.combatants[0].max_hp_reduction, 0);

    // Negative content check: min_hp < 0 and unknown condition in ConditionDef.triggers.
    let mut reg = load("2024");
    let bad_ability: Ability = from_value(json!({
        "id": "bad-harm",
        "name": "Bad Harm",
        "activation": "action",
        "target": {"type": "creature", "side": "enemy", "count": 1},
        "effects": [
            {"damage": {"dice": "2d6", "type": "necrotic", "min_hp": -1}}
        ]
    }));
    reg.abilities
        .insert("bad-harm".into(), bad_ability, source());

    let bad_cond: ConditionDef = from_value(json!({
        "id": "bad-trigger-cond",
        "name": "Bad Trigger",
        "triggers": [
            {
                "on": "start_of_turn",
                "effects": [
                    {"apply_condition": {"condition": "nonexistent-condition", "to": "self"}}
                ]
            }
        ]
    }));
    reg.conditions
        .insert("bad-trigger-cond".into(), bad_cond, source());

    let report = check(&reg);
    let errors: Vec<_> = report.errors().collect();
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("min_hp") && e.message.contains("must not be negative")),
        "expected negative min_hp error: {errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("nonexistent-condition")),
        "expected unknown condition in ConditionDef.triggers error: {errors:?}"
    );
}
