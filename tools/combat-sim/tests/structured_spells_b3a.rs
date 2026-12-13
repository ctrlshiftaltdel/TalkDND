//! B3a structured spells: Cone of Cold, Greater Invisibility, Protection from
//! Energy and Hold Monster (`docs/SPELLCASTING.md` §12.1, §12.4, §12.6,
//! Issue #493).
//!
//! The content is the real `LetsPlay/Rules/combat` layer; the grid scene,
//! caster, allies and probes are synthetic so every cell and side is known.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::content::schema::{
    Ability, AbilityName, CastingUnit, Creature, Effect, Encounter, SaveEndsAt, Scene, SpellSchool,
    TargetSide, TargetType,
};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, UseOptions};
use combat_sim::service::{self, CastRequest, Context};
use combat_sim::space::{AreaShape, CellPos, Footprint, Position, SpatialPose};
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

const EDITIONS: [&str; 2] = ["2014", "2024"];
const B3A_SPELLS: [&str; 4] = [
    "cone-of-cold",
    "greater-invisibility",
    "protection-from-energy",
    "hold-monster",
];
const ENERGY_CONDITIONS: [&str; 5] = [
    "energy-protection-acid",
    "energy-protection-cold",
    "energy-protection-fire",
    "energy-protection-lightning",
    "energy-protection-thunder",
];

const CASTER: &str = "Caster";
const ALLY: &str = "Ally";
const FOE_IN: &str = "Foe In";
const FOE_OUT: &str = "Foe Out";
const FOE_FAR: &str = "Foe Far";

fn source() -> ContentSource {
    ContentSource::new("synthetic-b3a", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic B3a content should deserialize")
}

fn manifest(ruleset: &str) -> &'static str {
    match ruleset {
        "2014" => RULES_2014,
        "2024" => RULES_2024,
        other => panic!("unknown ruleset `{other}`"),
    }
}

fn pack_path(ruleset: &str) -> &'static str {
    match ruleset {
        "2014" => PACK_2014,
        "2024" => PACK_2024,
        other => panic!("unknown ruleset `{other}`"),
    }
}

fn load(ruleset: &str) -> ContentRegistry {
    ContentSources {
        campaign: Some(manifest(ruleset).into()),
        ..ContentSources::default()
    }
    .load()
    .unwrap_or_else(|error| panic!("{ruleset}: real ruleset should load: {error}"))
}

fn ability<'a>(registry: &'a ContentRegistry, id: &str) -> &'a Ability {
    registry
        .abilities
        .get(id)
        .unwrap_or_else(|| panic!("missing handwritten spell `{id}`"))
}

fn pack_manual(ruleset: &str, id: &str) -> String {
    let path = pack_path(ruleset);
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let pack: serde_json::Value = serde_json::from_str(&text).expect("pack json");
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

/// Cells used by every scenario: the cone faces east from the caster, the
/// ally stands in melee reach, `FOE_IN` is in the cone on the same row and
/// `FOE_OUT` is the same distance away but outside it.
fn members() -> Vec<Value> {
    vec![
        json!({"creature": "b3a-caster", "name": CASTER, "pos": [1, 1]}),
        json!({"creature": "b3a-ally", "name": ALLY, "pos": [2, 1]}),
        json!({"creature": "b3a-foe", "name": FOE_IN, "pos": [4, 1]}),
        json!({"creature": "b3a-foe", "name": FOE_OUT, "pos": [1, 4]}),
        json!({"creature": "b3a-foe", "name": FOE_FAR, "pos": [7, 1]}),
    ]
}

/// Real ruleset plus a known 40x40 grid scene and synthetic actors.
fn state(ruleset: &str) -> EncounterState {
    let mut registry = load(ruleset);

    let scene: Scene = from_value(json!({
        "id": "b3a-grid",
        "name": "B3a Grid",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec![".".repeat(40); 40]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    let caster: Creature = from_value(json!({
        "id": "b3a-caster",
        "name": "Caster",
        "kind": "pc",
        "side": "party",
        "level": 9,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 4,
        "abilities": {"str": 10, "dex": 12, "con": 14, "int": 16, "wis": 12, "cha": 10},
        "spellcasting": {"ability": "int", "attack": 7, "dc": 15},
        "resources": {
            "spell-slot-3": {"max": 2, "recharge": "long"},
            "spell-slot-4": {"max": 2, "recharge": "long"},
            "spell-slot-5": {"max": 2, "recharge": "long"},
            "spell-slot-6": {"max": 2, "recharge": "long"}
        },
        "actions": [
            {"ref": "cone-of-cold"},
            {"ref": "greater-invisibility"},
            {"ref": "protection-from-energy"},
            {"ref": "hold-monster"}
        ],
        "features": [{"ref": "cunning-action"}]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let ally: Creature = from_value(json!({
        "id": "b3a-ally",
        "name": "Ally",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 15,
        "hp": 100,
        "speed": {"walk": 30},
        "init_bonus": 1,
        "prof": 3,
        "abilities": {"str": 12, "dex": 12, "con": 12, "int": 10, "wis": 10, "cha": 10}
    }));
    registry.creatures.insert(ally.id.clone(), ally, source());

    let foe: Creature = from_value(json!({
        "id": "b3a-foe",
        "name": "Foe",
        "kind": "monster",
        "side": "enemy",
        "ac": 12,
        "hp": 100,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "prof": 2,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 8, "wis": 8, "cha": 8}
    }));
    registry.creatures.insert(foe.id.clone(), foe, source());

    let encounter: Encounter = from_value(json!({
        "id": "b3a-fight",
        "name": "B3a Fight",
        "scene": "b3a-grid",
        "party_zone": "floor",
        "members": members()
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b3a-fight".into(),
            party: Vec::new(),
            party_zone: Some("floor".into()),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("B3a encounter builds");
    state.initiative = (0..state.combatants.len()).collect();
    state.round = 1;
    state.turn = 0;
    for combatant in &mut state.combatants {
        combatant.pose = match combatant.position() {
            Position::Cell { x, y } => Some(SpatialPose {
                cell: CellPos { x, y, z: 0 },
                footprint: Footprint::ONE,
                facing: None,
            }),
            Position::Zone { .. } => None,
        };
    }
    state
}

fn cast_with_seed(
    state: &mut EncounterState,
    ability: &str,
    targets: &[&str],
    option: Option<usize>,
    slot: Option<i32>,
    seed: u64,
) -> anyhow::Result<Vec<String>> {
    reset_turn(state);
    let mut rng = seeded_rng(seed);
    let mut log = Vec::new();
    engine::use_ability(
        state,
        CASTER,
        ability,
        &UseOptions {
            targets: targets.iter().map(|name| name.to_string()).collect(),
            option,
            slot_level: slot,
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )?;
    Ok(log)
}

fn reset_turn(state: &mut EncounterState) {
    let caster = index(state, CASTER);
    state.combatants[caster].action_used = false;
    state.combatants[caster].bonus_action_used = false;
    state.combatants[caster].speed_left = 30;
}

fn damage(state: &mut EncounterState, name: &str, expression: &str, kind: Option<&str>, seed: u64) {
    let mut rng = seeded_rng(seed);
    let mut log = Vec::new();
    engine::damage(state, name, expression, kind, false, &mut rng, &mut log)
        .unwrap_or_else(|error| panic!("damage {name}: {error}"));
}

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn hp(state: &EncounterState, name: &str) -> i32 {
    state.combatants[index(state, name)].hp
}

fn slots(state: &EncounterState, resource: &str) -> i32 {
    state.combatants[index(state, CASTER)]
        .resource(resource)
        .map(|resource| resource.current)
        .unwrap_or(0)
}

fn has_condition(state: &EncounterState, name: &str, condition: &str) -> bool {
    state.combatants[index(state, name)].has_condition(&state.content, condition)
}

fn line_with<'a>(log: &'a [String], needle: &str) -> Option<&'a String> {
    log.iter().find(|line| line.contains(needle))
}

// ---------------------------------------------------------------------------
// P1: a top-level Choice rejection happens before anything is spent.
// ---------------------------------------------------------------------------

#[test]
fn choice_rejection_spends_nothing() {
    let mut state = state("2024");
    let caster = index(&state, CASTER);
    let error = cast_with_seed(&mut state, "cunning-action", &[], None, None, 7)
        .expect_err("multi-branch choice needs --option");
    let message = format!("{error:#}");
    assert!(message.contains("--option"), "{message}");
    assert!(
        !state.combatants[caster].bonus_action_used,
        "a rejected choice must not spend the bonus action"
    );
}

// ---------------------------------------------------------------------------
// Data layer
// ---------------------------------------------------------------------------

#[test]
fn b3a_data_matches_the_packs() {
    for ruleset in EDITIONS {
        let registry = load(ruleset);
        for id in B3A_SPELLS {
            let ability = ability(&registry, id);
            assert!(ability.todo.is_empty(), "{ruleset} `{id}`: todo");
            assert_eq!(
                ability.manual.as_deref(),
                Some(pack_manual(ruleset, id).as_str()),
                "{ruleset} `{id}`: manual must be the pack text verbatim"
            );
            assert!(
                ability.spell.is_some(),
                "{ruleset} `{id}`: handwritten layer needs spell metadata"
            );
        }

        // cone-of-cold: self-origin 60-ft cone, CON save half, 8d8 cold.
        let cone = ability(&registry, "cone-of-cold");
        assert_eq!(cone.range, Some(0), "{ruleset} cone: range");
        assert_eq!(
            cone.target.as_ref().unwrap().target_type,
            TargetType::SelfTarget
        );
        let area = cone.area.as_ref().expect("cone area");
        assert_eq!(area.shape, Some(AreaShape::Cone), "{ruleset} cone: shape");
        assert_eq!(area.radius, 60, "{ruleset} cone: radius");
        assert!(!cone.concentration, "{ruleset} cone: not concentration");
        assert!(cone.duration.is_none(), "{ruleset} cone: instantaneous");
        match &cone.effects[0] {
            Effect::Save(save) => {
                assert_eq!(save.ability, AbilityName::Con, "{ruleset} cone: save");
                assert!(save.half, "{ruleset} cone: half on success");
                match &save.on_fail[0] {
                    Effect::Damage(damage) => {
                        assert_eq!(damage.dice.as_text(), "8d8", "{ruleset} cone: dice");
                        assert_eq!(damage.damage_type.0, "cold", "{ruleset} cone: type");
                    }
                    other => panic!("{ruleset} cone: on_fail {other:?}"),
                }
            }
            other => panic!("{ruleset} cone: effect {other:?}"),
        }
        let spell = cone.spell.as_ref().unwrap();
        assert_eq!(spell.level, 5, "{ruleset} cone: level");
        assert_eq!(spell.school, Some(SpellSchool::Evocation));
        assert_eq!(spell.casting_time.unit, CastingUnit::Action);
        assert!(spell.components.verbal && spell.components.somatic);
        assert_eq!(
            spell.components.material.as_ref().map(|m| m.text.as_str()),
            Some(match ruleset {
                "2014" => "A small crystal or glass cone.",
                _ => "a small crystal or glass cone",
            })
        );
        assert_eq!(
            spell.classes,
            match ruleset {
                "2014" => vec!["sorcerer", "wizard"],
                _ => vec!["druid", "sorcerer", "wizard"],
            }
        );
        assert_eq!(spell.range_text.as_deref(), Some("Self"));
        assert_eq!(spell.duration_text.as_deref(), Some("Instantaneous"));
        let upcast = spell.upcast.as_ref().expect("cone upcast");
        for (level, dice) in [(6, "9d8"), (7, "10d8"), (8, "11d8"), (9, "12d8")] {
            assert_eq!(
                upcast.dice_by_level.get(&level).map(String::as_str),
                Some(dice),
                "{ruleset} cone: slot {level}"
            );
        }

        // greater-invisibility: touched ally, concentration, 1 minute.
        let gi = ability(&registry, "greater-invisibility");
        assert_eq!(gi.range, Some(5), "{ruleset} GI: range");
        let target = gi.target.as_ref().expect("GI target");
        assert_eq!(target.target_type, TargetType::Creature);
        assert_eq!(target.side, Some(TargetSide::Ally));
        assert_eq!(target.count, Some(1));
        assert!(gi.concentration, "{ruleset} GI: concentration");
        assert_eq!(
            gi.duration.as_ref().and_then(|duration| duration.minutes),
            Some(1)
        );
        match &gi.effects[0] {
            Effect::ApplyCondition(apply) => {
                assert_eq!(apply.condition, "invisible", "{ruleset} GI: condition");
                assert_eq!(
                    apply
                        .duration
                        .as_ref()
                        .and_then(|duration| duration.minutes),
                    Some(1)
                );
            }
            other => panic!("{ruleset} GI: effect {other:?}"),
        }
        let spell = gi.spell.as_ref().unwrap();
        assert_eq!(spell.level, 4, "{ruleset} GI: level");
        assert_eq!(spell.school, Some(SpellSchool::Illusion));
        assert!(spell.components.material.is_none());
        assert_eq!(spell.range_text.as_deref(), Some("Touch"));
        assert_eq!(
            spell.duration_text.as_deref(),
            Some(match ruleset {
                "2014" => "Up to 1 minute",
                _ => "up to 1 minute",
            })
        );
        assert!(spell.upcast.is_none(), "{ruleset} GI: no upcast");

        // protection-from-energy: five fixed options, 1 hour, no upcast.
        let pfe = ability(&registry, "protection-from-energy");
        assert_eq!(pfe.range, Some(5), "{ruleset} PFE: range");
        assert!(pfe.concentration, "{ruleset} PFE: concentration");
        assert_eq!(
            pfe.duration.as_ref().and_then(|duration| duration.minutes),
            Some(60)
        );
        match &pfe.effects[0] {
            Effect::Choice(options) => {
                assert_eq!(options.len(), 5, "{ruleset} PFE: five options");
                for (option, condition) in options.iter().zip(ENERGY_CONDITIONS) {
                    match (&option[0], &option[1]) {
                        (Effect::Note(note), Effect::ApplyCondition(apply)) => {
                            assert_eq!(apply.condition, condition, "{ruleset} PFE: option");
                            assert!(!note.is_empty(), "{ruleset} PFE: listing note");
                            assert_eq!(
                                apply
                                    .duration
                                    .as_ref()
                                    .and_then(|duration| duration.minutes),
                                Some(60)
                            );
                        }
                        other => panic!("{ruleset} PFE: branch {other:?}"),
                    }
                }
            }
            other => panic!("{ruleset} PFE: effect {other:?}"),
        }
        let spell = pfe.spell.as_ref().unwrap();
        assert_eq!(spell.level, 3, "{ruleset} PFE: level");
        assert_eq!(spell.school, Some(SpellSchool::Abjuration));
        assert!(spell.components.material.is_none());
        assert_eq!(
            spell.classes,
            vec!["cleric", "druid", "ranger", "sorcerer", "wizard"]
        );

        // hold-monster: single enemy (upcast +1/slot), WIS save, paralyzed
        // until the end of each of its turns; 2014 enforces 30-ft target spread.
        let hold = ability(&registry, "hold-monster");
        assert_eq!(hold.range, Some(90), "{ruleset} hold: range");
        let target = hold.target.as_ref().expect("hold target");
        assert_eq!(target.target_type, TargetType::Creature);
        assert_eq!(target.side, Some(TargetSide::Enemy));
        assert_eq!(target.count, Some(1));
        assert!(target.unique_targets, "{ruleset} hold: unique_targets");
        assert_eq!(
            target.max_target_spread_ft,
            if ruleset == "2014" { Some(30) } else { None },
            "{ruleset} hold: max_target_spread_ft"
        );
        assert!(hold.concentration, "{ruleset} hold: concentration");
        assert_eq!(
            hold.duration.as_ref().and_then(|duration| duration.minutes),
            Some(1)
        );
        match &hold.effects[0] {
            Effect::Save(save) => {
                assert_eq!(save.ability, AbilityName::Wis, "{ruleset} hold: save");
                assert_eq!(save.dc.as_text(), "{spell_dc}");
                match &save.on_fail[0] {
                    Effect::ApplyCondition(apply) => {
                        assert_eq!(apply.condition, "paralyzed");
                        assert_eq!(
                            apply
                                .duration
                                .as_ref()
                                .and_then(|duration| duration.minutes),
                            Some(1)
                        );
                        let ends = apply.save_ends.as_ref().expect("hold save_ends");
                        assert_eq!(ends.ability, AbilityName::Wis);
                        assert_eq!(ends.dc.as_text(), "{spell_dc}");
                        assert_eq!(ends.at, SaveEndsAt::EndOfTurn);
                    }
                    other => panic!("{ruleset} hold: on_fail {other:?}"),
                }
            }
            other => panic!("{ruleset} hold: effect {other:?}"),
        }
        let spell = hold.spell.as_ref().unwrap();
        assert_eq!(spell.level, 5, "{ruleset} hold: level");
        assert_eq!(spell.school, Some(SpellSchool::Enchantment));
        let hold_upcast = spell.upcast.as_ref().expect("hold-monster upcast");
        assert!(hold_upcast.dice_unchanged, "{ruleset} hold: dice_unchanged");
        assert_eq!(
            hold_upcast.extra_targets_per_level,
            Some(1),
            "{ruleset} hold: extra_targets_per_level"
        );
        assert_eq!(
            spell.components.material.as_ref().map(|m| m.text.as_str()),
            Some(match ruleset {
                "2014" => "A small piece of iron.",
                _ => "a straight piece of iron",
            })
        );
        if ruleset == "2014" {
            let notes = hold.notes.as_deref().unwrap_or_default();
            assert!(notes.contains("undead"), "2014 hold notes: {notes}");
        } else {
            assert!(hold.notes.is_none(), "2024 hold has no notes");
        }
    }
}

// ---------------------------------------------------------------------------
// cone-of-cold
// ---------------------------------------------------------------------------

fn cone_damage_line(log: &[String]) -> Option<&String> {
    log.iter()
        .find(|line| line.contains(&format!("{FOE_IN} takes ")))
}

#[test]
fn cone_of_cold_hits_only_the_cone() {
    for ruleset in EDITIONS {
        let mut fail_seed = None;
        let mut pass_seed = None;
        for seed in 0..128 {
            let mut state = state(ruleset);
            let log = cast_with_seed(&mut state, "cone-of-cold", &[FOE_IN], None, None, seed)
                .expect("cone resolves");
            if log
                .iter()
                .any(|line| line.contains("Foe In CON save") && line.ends_with("FAIL"))
            {
                fail_seed.get_or_insert(seed);
                assert_eq!(
                    hp(&state, FOE_OUT),
                    100,
                    "{ruleset}: outside cone untouched"
                );
                assert_eq!(hp(&state, CASTER), 60, "{ruleset}: caster untouched");
                assert!(hp(&state, FOE_IN) < 100, "{ruleset}: inside takes damage");
                let hits = line_with(&log, "cone 60 ft facing east hits").expect("hits line");
                assert!(hits.contains(FOE_IN), "{ruleset}: {hits}");
                assert!(!hits.contains(FOE_OUT), "{ruleset}: {hits}");
            }
            if log
                .iter()
                .any(|line| line.contains("Foe In CON save") && line.ends_with("PASS"))
            {
                pass_seed.get_or_insert(seed);
                let line = cone_damage_line(&log).expect("passing save damage line");
                assert!(line.contains("x0.5"), "{ruleset}: half marker: {line}");
                let damage: i32 = line
                    .split(" takes ")
                    .nth(1)
                    .and_then(|rest| rest.split(' ').next())
                    .expect("damage amount")
                    .parse()
                    .expect("damage number");
                let total: i32 = line
                    .split('=')
                    .nth(1)
                    .and_then(|rest| rest.split(' ').next())
                    .expect("dice total")
                    .parse()
                    .expect("total number");
                assert_eq!(damage, total / 2, "{ruleset}: halved damage: {line}");
            }
            if fail_seed.is_some() && pass_seed.is_some() {
                break;
            }
        }
        assert!(fail_seed.is_some(), "{ruleset}: found a failed cone save");
        assert!(pass_seed.is_some(), "{ruleset}: found a passed cone save");
    }
}

#[test]
fn cone_of_cold_upcasts_to_nine_dice() {
    for ruleset in EDITIONS {
        let mut state = state(ruleset);
        let log = cast_with_seed(&mut state, "cone-of-cold", &[FOE_IN], None, Some(6), 5)
            .expect("slot-6 cone resolves");
        assert!(
            log.iter().any(|line| line.contains("9d8(")),
            "{ruleset}: upcast dice: {log:?}"
        );
        assert_eq!(slots(&state, "spell-slot-6"), 1, "{ruleset}: slot spent");
        assert!(hp(&state, FOE_IN) < 100, "{ruleset}: target damaged");
    }
}

// ---------------------------------------------------------------------------
// greater-invisibility
// ---------------------------------------------------------------------------

#[test]
fn greater_invisibility_ends_on_a_broken_concentration() {
    for ruleset in EDITIONS {
        let mut broken = false;
        for seed in 0..64 {
            let mut state = state(ruleset);
            cast_with_seed(
                &mut state,
                "greater-invisibility",
                &[ALLY],
                None,
                None,
                seed,
            )
            .expect("greater invisibility resolves");
            assert!(has_condition(&state, ALLY, "invisible"), "{ruleset}");
            damage(&mut state, CASTER, "50", None, seed);
            if !has_condition(&state, ALLY, "invisible") {
                broken = true;
                assert_eq!(slots(&state, "spell-slot-4"), 1, "{ruleset}");
                break;
            }
        }
        assert!(broken, "{ruleset}: some seed breaks concentration");
    }
}

#[test]
fn greater_invisibility_expires_after_a_minute() {
    for ruleset in EDITIONS {
        let mut state = state(ruleset);
        cast_with_seed(&mut state, "greater-invisibility", &[ALLY], None, None, 7)
            .expect("greater invisibility resolves");
        assert!(
            has_condition(&state, ALLY, "invisible"),
            "{ruleset}: invisible right after the cast"
        );
        let mut rng = seeded_rng(3);
        let mut log = Vec::new();
        let mut turns = 0;
        while has_condition(&state, ALLY, "invisible") && turns < 80 {
            engine::next_turn(&mut state, &mut rng, &mut log).expect("next turn");
            turns += 1;
        }
        assert!(
            !has_condition(&state, ALLY, "invisible"),
            "{ruleset}: invisibility expired within {turns} turns"
        );
        assert!(turns > 5, "{ruleset}: one minute is not one round");
    }
}

// ---------------------------------------------------------------------------
// protection-from-energy
// ---------------------------------------------------------------------------

#[test]
fn protection_from_energy_applies_each_option() {
    for ruleset in EDITIONS {
        for (position, expected) in ENERGY_CONDITIONS.iter().enumerate() {
            let option = position + 1;
            let mut state = state(ruleset);
            let log = cast_with_seed(
                &mut state,
                "protection-from-energy",
                &[ALLY],
                Some(option),
                None,
                7,
            )
            .unwrap_or_else(|error| panic!("{ruleset}: option {option}: {error}"));
            assert!(
                log.iter()
                    .any(|line| line.contains("Caster uses Protection")),
                "{ruleset}: option {option} cast: {log:?}"
            );
            assert_eq!(
                slots(&state, "spell-slot-3"),
                1,
                "{ruleset}: option {option} slot"
            );
            for condition in ENERGY_CONDITIONS {
                assert_eq!(
                    has_condition(&state, ALLY, condition),
                    condition == *expected,
                    "{ruleset}: option {option} -> {expected}"
                );
            }
        }
    }
}

#[test]
fn protection_from_energy_resists_only_the_chosen_type() {
    for ruleset in EDITIONS {
        let mut state = state(ruleset);
        cast_with_seed(
            &mut state,
            "protection-from-energy",
            &[ALLY],
            Some(3), // fire
            None,
            7,
        )
        .expect("protection from energy resolves");
        let before = hp(&state, ALLY);
        damage(&mut state, ALLY, "10", Some("fire"), 1);
        assert_eq!(hp(&state, ALLY), before - 5, "{ruleset}: fire halved");
        damage(&mut state, ALLY, "10", Some("cold"), 2);
        assert_eq!(hp(&state, ALLY), before - 15, "{ruleset}: cold full");
    }
}

#[test]
fn protection_from_energy_rejects_bad_options_without_side_effects() {
    for ruleset in EDITIONS {
        for option in [None, Some(0), Some(6)] {
            let mut state = state(ruleset);
            let caster = index(&state, CASTER);
            let ally_conditions = state.combatants[index(&state, ALLY)].conditions.len();
            let error = cast_with_seed(
                &mut state,
                "protection-from-energy",
                &[ALLY],
                option,
                None,
                7,
            )
            .expect_err("bad option is rejected");
            let message = format!("{error:#}");
            assert!(
                message.contains("--option"),
                "{ruleset}: option {option:?}: {message}"
            );
            assert!(
                !state.combatants[caster].action_used,
                "{ruleset}: option {option:?} did not spend the action"
            );
            assert!(
                !state.combatants[caster].bonus_action_used,
                "{ruleset}: option {option:?} did not spend a bonus action"
            );
            for resource in ["spell-slot-3", "spell-slot-4", "spell-slot-5"] {
                assert_eq!(
                    slots(&state, resource),
                    2,
                    "{ruleset}: {resource} untouched"
                );
            }
            assert_eq!(
                state.combatants[index(&state, ALLY)].conditions.len(),
                ally_conditions,
                "{ruleset}: option {option:?} applied nothing"
            );
            assert_eq!(hp(&state, ALLY), 100, "{ruleset}: ally untouched");
        }
    }
}

#[test]
fn protection_from_energy_ends_on_a_broken_concentration() {
    for ruleset in EDITIONS {
        let mut broken = false;
        for seed in 0..64 {
            let mut state = state(ruleset);
            cast_with_seed(
                &mut state,
                "protection-from-energy",
                &[ALLY],
                Some(3),
                None,
                seed,
            )
            .expect("protection from energy resolves");
            assert!(has_condition(&state, ALLY, "energy-protection-fire"));
            damage(&mut state, CASTER, "50", None, seed);
            if !has_condition(&state, ALLY, "energy-protection-fire") {
                broken = true;
                break;
            }
        }
        assert!(broken, "{ruleset}: some seed breaks concentration");
    }
}

// ---------------------------------------------------------------------------
// hold-monster
// ---------------------------------------------------------------------------

/// Casts hold-monster on `FOE_FAR`, then runs the initiative order until the
/// target has taken its turn and made the end-of-turn save. Returns whether
/// the repeat save passed and whether paralysis is still active afterwards.
fn hold_repeat_save(ruleset: &str, cast_seed: u64, turn_seed: u64) -> Option<(bool, bool)> {
    let mut state = state(ruleset);
    cast_with_seed(
        &mut state,
        "hold-monster",
        &[FOE_FAR],
        None,
        None,
        cast_seed,
    )
    .ok()?;
    if !has_condition(&state, FOE_FAR, "paralyzed") {
        return None; // the initial save passed
    }
    // Caster -> Ally -> Foe In -> Foe Out -> Foe Far starts its turn, then the
    // next `next_turn` ends that turn and triggers the repeated save.
    let mut rng = seeded_rng(turn_seed);
    let mut log = Vec::new();
    for _ in 0..4 {
        engine::next_turn(&mut state, &mut rng, &mut log).expect("next turn");
    }
    assert!(
        has_condition(&state, FOE_FAR, "paralyzed"),
        "{ruleset}: still paralyzed during its turn"
    );
    engine::next_turn(&mut state, &mut rng, &mut log).expect("end of foe turn");
    let line = line_with(&log, "Foe Far save to end paralyzed")
        .unwrap_or_else(|| panic!("{ruleset}: repeated save missing: {log:?}"));
    let passed = line.ends_with("PASS");
    Some((passed, has_condition(&state, FOE_FAR, "paralyzed")))
}

#[test]
fn hold_monster_resaves_at_the_end_of_its_turn() {
    for ruleset in EDITIONS {
        for want_save in [false, true] {
            let mut found = false;
            for seed in 0..512 {
                let Some((passed, still_paralyzed)) = hold_repeat_save(ruleset, seed, seed + 1000)
                else {
                    continue;
                };
                assert_eq!(
                    passed, !still_paralyzed,
                    "{ruleset}: seed {seed}: a passed save ends paralysis"
                );
                if passed == want_save {
                    found = true;
                    break;
                }
            }
            assert!(
                found,
                "{ruleset}: found a repeat save that {}",
                if want_save { "passes" } else { "fails" }
            );
        }
    }
}

// ---------------------------------------------------------------------------
// hold-monster upcast gate (P1 does not cover this path)
// ---------------------------------------------------------------------------

static NEXT_SCRATCH: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let n = NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("combat-sim-b3a-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn service_context(ruleset: &str, label: &str) -> (Scratch, PathBuf, Context) {
    let scratch = Scratch::new(label);
    let state = state(ruleset);
    let path = scratch.dir.join("b3a.state.json");
    state.save(&path).expect("save B3a state");
    let ctx = Context {
        sources: ContentSources {
            campaign: Some(manifest(ruleset).into()),
            ..ContentSources::default()
        },
        state: Some(path.clone()),
        save: Some(scratch.dir.clone()),
        seed: Some(7),
        player: false,
    };
    (scratch, path, ctx)
}

fn cast_request(
    ability: &str,
    targets: &[&str],
    slot: Option<i32>,
    confirm_manual: Option<bool>,
) -> CastRequest {
    CastRequest {
        who: CASTER.to_string(),
        ability: ability.to_string(),
        targets: targets.iter().map(|target| target.to_string()).collect(),
        option: None,
        slot,
        material: None,
        ignore_components: false,
        confirm_manual,
        adv: false,
        dis: false,
        no_reactions: false,
        nonlethal: false,
        force: false,
        exempt: Vec::new(),
        unanchored: false,
        ring: false,
        side: None,
        facing: None,
        no_legendary_resist: false,
        use_legendary_resist: false,
        sustain: false,
    }
}

fn load_state(path: &Path) -> EncounterState {
    EncounterState::load(path).expect("load B3a state")
}

#[test]
fn unmodelled_upcast_needs_manual_confirmation() {
    for ruleset in EDITIONS {
        let (scratch, path, ctx) = service_context(ruleset, "upcast-denied");
        let error = service::cast(
            &ctx,
            cast_request("greater-invisibility", &[ALLY], Some(5), Some(false)),
        )
        .expect_err("unconfirmed unmodelled upcast is rejected");
        assert!(
            format!("{error}").contains("needs manual settlement"),
            "{ruleset}: {error}"
        );
        let state = load_state(&path);
        assert_eq!(
            slots(&state, "spell-slot-5"),
            2,
            "{ruleset}: slot untouched"
        );
        assert!(
            !state.combatants[index(&state, CASTER)].action_used,
            "{ruleset}: action untouched"
        );
        assert!(!has_condition(&state, ALLY, "invisible"), "{ruleset}");
        drop(scratch);

        let (scratch, path, ctx) = service_context(ruleset, "upcast-confirmed");
        let response = service::cast(
            &ctx,
            cast_request("greater-invisibility", &[ALLY], Some(5), Some(true)),
        )
        .expect("confirmed unmodelled upcast resolves");
        assert!(
            response
                .lines
                .iter()
                .any(|line| line.contains("UPCAST NOT MODELED")),
            "{ruleset}: {response:?}"
        );
        assert!(
            response
                .lines
                .iter()
                .any(|line| line.contains("MANUAL CONFIRMED")),
            "{ruleset}: {response:?}"
        );
        let state = load_state(&path);
        assert_eq!(slots(&state, "spell-slot-5"), 1, "{ruleset}: slot spent");
        drop(scratch);
    }
}

#[test]
fn hold_monster_upcast_targets_extra_creatures_and_respects_edition_spread() {
    for ruleset in EDITIONS {
        // FOE_IN at [4,1] and FOE_FAR at [7,1] are 15 ft apart (<= 30 ft).
        let (scratch, path, ctx) = service_context(ruleset, "hold-upcast-near");
        service::cast(
            &ctx,
            cast_request("hold-monster", &[FOE_IN, FOE_FAR], Some(6), Some(false)),
        )
        .expect("slot-6 hold-monster resolves 2 targets within 30 ft without manual gate");
        let loaded = load_state(&path);
        assert_eq!(slots(&loaded, "spell-slot-6"), 1, "{ruleset}: slot spent");
        drop(scratch);

        // Slot 6 allows at most 2 targets (1 base + 1 upcast).
        let (scratch, _path, ctx) = service_context(ruleset, "hold-upcast-too-many");
        let err = service::cast(
            &ctx,
            cast_request(
                "hold-monster",
                &[FOE_IN, FOE_OUT, FOE_FAR],
                Some(6),
                Some(false),
            ),
        )
        .expect_err("slot-6 hold-monster rejects 3 targets");
        assert!(
            format!("{err}").contains("at most 2 creature"),
            "{ruleset}: {err}"
        );
        drop(scratch);

        // Move FOE_FAR to [12, 1]: 40 ft from FOE_IN [4, 1], still 55 ft from CASTER [1, 1] (<= 90 ft).
        let scratch = Scratch::new("hold-upcast-spread");
        let mut s = state(ruleset);
        let far_idx = index(&s, FOE_FAR);
        s.combatants[far_idx].set_cell(12, 1, "floor");
        s.combatants[far_idx].pose = Some(SpatialPose {
            cell: CellPos { x: 12, y: 1, z: 0 },
            footprint: Footprint::ONE,
            facing: None,
        });
        s.rebuild_caches();
        let path = scratch.dir.join("b3a-spread.state.json");
        s.save(&path).expect("save spread state");
        let ctx = Context {
            sources: ContentSources {
                campaign: Some(manifest(ruleset).into()),
                ..ContentSources::default()
            },
            state: Some(path),
            save: Some(scratch.dir.clone()),
            seed: Some(7),
            player: false,
        };
        let res = service::cast(
            &ctx,
            cast_request("hold-monster", &[FOE_IN, FOE_FAR], Some(6), Some(false)),
        );
        if ruleset == "2014" {
            let err = res.expect_err("2014 hold-monster rejects targets >30 ft apart");
            assert!(format!("{err}").contains("too far apart"), "2014: {err}");
        } else {
            res.expect("2024 hold-monster allows targets >30 ft apart within 90-ft range");
        }
        drop(scratch);
    }
}
