//! B3b-1 structured spells: Fear, Hypnotic Pattern, Blight, Slow, Mass Cure
//! Wounds, Flame Strike and Stoneskin (`docs/SPELLCASTING.md` §12.1, §12.4,
//! §12.6, Issue #493).
//!
//! Content is loaded from the real `LetsPlay/Rules/combat` layers; the grid
//! scene and actors are synthetic so every cell, HP and condition is known.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::content::schema::{
    Ability, AbilityName, ConditionFlag, Creature, DamageType, Effect, Encounter, EndsOn,
    ModifierApplies, ModifierEffect, SaveEndsAt, Scene, SpellSchool, TargetSide, TargetType,
};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::{seeded_rng, RollMode};
use combat_sim::engine::{self, MoveTarget, UseOptions};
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
const B3B1_SPELLS: [&str; 7] = [
    "fear",
    "hypnotic-pattern",
    "blight",
    "slow",
    "mass-cure-wounds",
    "flame-strike",
    "stoneskin",
];

const CASTER: &str = "Caster";
const ALLY_1: &str = "Ally 1";
const ALLY_2: &str = "Ally 2";
const ALLY_3: &str = "Ally 3";
const ALLY_4: &str = "Ally 4";
const ALLY_5: &str = "Ally 5";
const ALLY_6: &str = "Ally 6";
const ALLY_7: &str = "Ally 7";
const ALLIES: [&str; 6] = [ALLY_1, ALLY_2, ALLY_3, ALLY_4, ALLY_5, ALLY_6];

const FOE_1: &str = "Foe 1";
const FOE_2: &str = "Foe 2";
const FOE_3: &str = "Foe 3";
const FOE_4: &str = "Foe 4";
const FOE_5: &str = "Foe 5";
const FOE_6: &str = "Foe 6";
const FOE_7: &str = "Foe 7";
const FOES_SIX: [&str; 6] = [FOE_1, FOE_2, FOE_3, FOE_4, FOE_5, FOE_6];
const FOE_OUT: &str = "Foe Out";

fn source() -> ContentSource {
    ContentSource::new("synthetic-b3b1", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic B3b-1 content should deserialize")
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

fn members() -> Vec<Value> {
    vec![
        json!({"creature": "b3b1-caster", "name": CASTER, "pos": [1, 1]}),
        json!({"creature": "b3b1-ally", "name": ALLY_1, "pos": [2, 1]}),
        json!({"creature": "b3b1-ally", "name": ALLY_2, "pos": [2, 2]}),
        json!({"creature": "b3b1-ally", "name": ALLY_3, "pos": [3, 2]}),
        json!({"creature": "b3b1-ally", "name": ALLY_4, "pos": [3, 3]}),
        json!({"creature": "b3b1-ally", "name": ALLY_5, "pos": [4, 2]}),
        json!({"creature": "b3b1-ally", "name": ALLY_6, "pos": [4, 3]}),
        json!({"creature": "b3b1-ally", "name": ALLY_7, "pos": [5, 3]}),
        json!({"creature": "b3b1-foe", "name": FOE_1, "pos": [4, 1]}),
        json!({"creature": "b3b1-foe", "name": FOE_2, "pos": [8, 8]}),
        json!({"creature": "b3b1-foe", "name": FOE_3, "pos": [9, 8]}),
        json!({"creature": "b3b1-foe", "name": FOE_4, "pos": [8, 9]}),
        json!({"creature": "b3b1-foe", "name": FOE_5, "pos": [9, 9]}),
        json!({"creature": "b3b1-foe", "name": FOE_6, "pos": [10, 8]}),
        json!({"creature": "b3b1-foe", "name": FOE_7, "pos": [10, 9]}),
        json!({"creature": "b3b1-foe", "name": FOE_OUT, "pos": [1, 5]}),
    ]
}

fn state(ruleset: &str) -> EncounterState {
    let mut registry = load(ruleset);

    let scene: Scene = from_value(json!({
        "id": "b3b1-grid",
        "name": "B3b-1 Grid",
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
        "id": "b3b1-caster",
        "name": "Caster",
        "kind": "pc",
        "side": "party",
        "level": 9,
        "ac": 14,
        "hp": 80,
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
            {"ref": "fear"},
            {"ref": "hypnotic-pattern"},
            {"ref": "blight"},
            {"ref": "slow"},
            {"ref": "mass-cure-wounds"},
            {"ref": "flame-strike"},
            {"ref": "stoneskin"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let ally: Creature = from_value(json!({
        "id": "b3b1-ally",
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
        "id": "b3b1-foe",
        "name": "Foe",
        "kind": "monster",
        "side": "enemy",
        "ac": 14,
        "hp": 120,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "prof": 2,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 8, "wis": 8, "cha": 8}
    }));
    registry.creatures.insert(foe.id.clone(), foe, source());

    let encounter: Encounter = from_value(json!({
        "id": "b3b1-fight",
        "name": "B3b-1 Fight",
        "scene": "b3b1-grid",
        "party_zone": "floor",
        "members": members()
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b3b1-fight".into(),
            party: Vec::new(),
            party_zone: Some("floor".into()),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("B3b-1 encounter builds");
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

fn reset_turn(state: &mut EncounterState) {
    let caster = index(state, CASTER);
    state.combatants[caster].action_used = false;
    state.combatants[caster].bonus_action_used = false;
    state.combatants[caster].speed_left = 30;
}

fn cast_with_options(
    state: &mut EncounterState,
    ability: &str,
    targets: &[&str],
    slot: Option<i32>,
    material: Option<&str>,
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
            slot_level: slot,
            material: material.map(str::to_string),
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )?;
    Ok(log)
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

fn set_hp(state: &mut EncounterState, name: &str, value: i32) {
    let i = index(state, name);
    state.combatants[i].hp = value;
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
// Data layer: all 7 B3b-1 spells + 3 shared conditions across both editions.
// ---------------------------------------------------------------------------

#[test]
fn b3b1_data_matches_the_specs_and_packs() {
    for ruleset in EDITIONS {
        let registry = load(ruleset);

        // Shared conditions in common/conditions.yaml.
        let stupor = registry
            .conditions
            .get("hypnotic-pattern-stupor")
            .expect("hypnotic-pattern-stupor");
        assert_eq!(stupor.implies, vec!["charmed", "incapacitated"]);
        assert!(stupor.flags.contains(&ConditionFlag::SpeedZero));

        let slow_cond = registry.conditions.get("slow-spell").expect("slow-spell");
        assert!(slow_cond.flags.contains(&ConditionFlag::SpeedHalved));
        assert!(slow_cond.flags.contains(&ConditionFlag::NoReactions));
        assert!(slow_cond.modifiers.iter().any(|m| {
            m.applies == ModifierApplies::Ac
                && matches!(m.effect, ModifierEffect::Bonus)
                && m.value.as_ref().is_some_and(|v| v.as_text() == "-2")
        }));
        assert!(slow_cond.modifiers.iter().any(|m| {
            m.applies == ModifierApplies::Save
                && matches!(m.effect, ModifierEffect::Bonus)
                && m.value.as_ref().is_some_and(|v| v.as_text() == "-2")
                && m.filter
                    .as_ref()
                    .is_some_and(|f| f.ability.as_deref() == Some(&[AbilityName::Dex][..]))
        }));

        let stoneskin_cond = registry.conditions.get("stoneskin").expect("stoneskin");
        assert!(stoneskin_cond.modifiers.iter().any(|m| {
            m.applies == ModifierApplies::DamageTaken
                && matches!(m.effect, ModifierEffect::Resistance)
                && m.filter.as_ref().is_some_and(|f| {
                    f.damage_type.as_ref().is_some_and(|d| {
                        d.iter().map(DamageType::as_str).collect::<Vec<_>>()
                            == ["bludgeoning", "piercing", "slashing"]
                    })
                })
        }));

        for id in B3B1_SPELLS {
            let entry = ability(&registry, id);
            assert!(
                entry.todo.is_empty(),
                "{ruleset} `{id}`: todo must be empty"
            );
            assert_eq!(
                entry.manual.as_deref(),
                Some(pack_manual(ruleset, id).as_str()),
                "{ruleset} `{id}`: manual must be pack text verbatim"
            );
            assert!(
                entry.spell.is_some(),
                "{ruleset} `{id}`: handwritten layer needs spell metadata"
            );
        }

        // fear: self + cone 30, WIS save -> frightened with save_ends at end_of_turn.
        let fear = ability(&registry, "fear");
        assert_eq!(fear.range, Some(0));
        assert_eq!(
            fear.target.as_ref().unwrap().target_type,
            TargetType::SelfTarget
        );
        let area = fear.area.as_ref().expect("fear area");
        assert_eq!(area.shape, Some(AreaShape::Cone));
        assert_eq!(area.radius, 30);
        assert!(fear.concentration);
        assert_eq!(fear.duration.as_ref().and_then(|d| d.minutes), Some(1));
        match &fear.effects[0] {
            Effect::Save(save) => {
                assert_eq!(save.ability, AbilityName::Wis);
                match &save.on_fail[0] {
                    Effect::ApplyCondition(apply) => {
                        assert_eq!(apply.condition, "frightened");
                        let ends = apply.save_ends.as_ref().expect("fear save_ends");
                        assert_eq!(ends.ability, AbilityName::Wis);
                        assert_eq!(ends.at, SaveEndsAt::EndOfTurn);
                    }
                    other => panic!("{ruleset} fear: {other:?}"),
                }
            }
            other => panic!("{ruleset} fear: {other:?}"),
        }
        assert!(fear.notes.as_deref().unwrap_or_default().contains("Dash"));

        // hypnotic-pattern: zone + cube 30, WIS save -> hypnotic-pattern-stupor with damage_taken end.
        let hp_spell = ability(&registry, "hypnotic-pattern");
        assert_eq!(hp_spell.range, Some(120));
        assert_eq!(
            hp_spell.target.as_ref().unwrap().target_type,
            TargetType::Zone
        );
        let area = hp_spell.area.as_ref().expect("hypnotic-pattern area");
        assert_eq!(area.shape, Some(AreaShape::Cube));
        assert_eq!(area.radius, 30);
        assert!(hp_spell.concentration);
        match &hp_spell.effects[0] {
            Effect::Save(save) => {
                assert_eq!(save.ability, AbilityName::Wis);
                match &save.on_fail[0] {
                    Effect::ApplyCondition(apply) => {
                        assert_eq!(apply.condition, "hypnotic-pattern-stupor");
                        assert!(apply.ends_on.contains(&EndsOn::DamageTaken));
                    }
                    other => panic!("{ruleset} hypnotic-pattern: {other:?}"),
                }
            }
            other => panic!("{ruleset} hypnotic-pattern: {other:?}"),
        }
        assert!(hp_spell.notes.is_some());

        // blight: enemy 1, 30 ft, CON save half, 8d8 necrotic, upcast 5..9 -> 9d8..13d8.
        let blight = ability(&registry, "blight");
        assert_eq!(blight.range, Some(30));
        let target = blight.target.as_ref().unwrap();
        assert_eq!(target.target_type, TargetType::Creature);
        assert_eq!(target.side, Some(TargetSide::Enemy));
        assert_eq!(target.count, Some(1));
        assert!(!blight.concentration);
        match &blight.effects[0] {
            Effect::Save(save) => {
                assert_eq!(save.ability, AbilityName::Con);
                assert!(save.half);
                match &save.on_fail[0] {
                    Effect::Damage(d) => {
                        assert_eq!(d.dice.as_text(), "8d8");
                        assert_eq!(d.damage_type.0, "necrotic");
                    }
                    other => panic!("{ruleset} blight: {other:?}"),
                }
            }
            other => panic!("{ruleset} blight: {other:?}"),
        }
        let upcast = blight.spell.as_ref().unwrap().upcast.as_ref().unwrap();
        for (slot, dice) in [
            (5, "9d8"),
            (6, "10d8"),
            (7, "11d8"),
            (8, "12d8"),
            (9, "13d8"),
        ] {
            assert_eq!(
                upcast.dice_by_level.get(&slot).map(String::as_str),
                Some(dice)
            );
        }
        let blight_notes = blight.notes.as_deref().unwrap_or_default();
        if ruleset == "2014" {
            assert!(blight_notes.contains("undead"));
            assert!(blight_notes.contains("disadvantage"));
        } else {
            assert!(blight_notes.contains("automatically fails"));
        }

        // slow: enemy count 6, 120 ft, WIS save -> slow-spell with save_ends end_of_turn.
        let slow = ability(&registry, "slow");
        assert_eq!(slow.range, Some(120));
        let target = slow.target.as_ref().unwrap();
        assert_eq!(target.target_type, TargetType::Creature);
        assert_eq!(target.side, Some(TargetSide::Enemy));
        assert_eq!(target.count, Some(6));
        assert!(slow.concentration);
        match &slow.effects[0] {
            Effect::Save(save) => {
                assert_eq!(save.ability, AbilityName::Wis);
                match &save.on_fail[0] {
                    Effect::ApplyCondition(apply) => {
                        assert_eq!(apply.condition, "slow-spell");
                        let ends = apply.save_ends.as_ref().expect("slow save_ends");
                        assert_eq!(ends.ability, AbilityName::Wis);
                        assert_eq!(ends.at, SaveEndsAt::EndOfTurn);
                    }
                    other => panic!("{ruleset} slow: {other:?}"),
                }
            }
            other => panic!("{ruleset} slow: {other:?}"),
        }
        let slow_notes = slow.notes.as_deref().unwrap_or_default();
        if ruleset == "2014" {
            assert!(slow_notes.contains("d20 11+"));
        } else {
            assert!(slow_notes.contains("25%"));
        }

        // mass-cure-wounds: ally count 6, 60 ft, heal 3d8 / 5d8 + {spell_mod}.
        let mcw = ability(&registry, "mass-cure-wounds");
        assert_eq!(mcw.range, Some(60));
        let target = mcw.target.as_ref().unwrap();
        assert_eq!(target.target_type, TargetType::Creature);
        assert_eq!(target.side, Some(TargetSide::Ally));
        assert_eq!(target.count, Some(6));
        match &mcw.effects[0] {
            Effect::Heal(h) => {
                assert_eq!(
                    h.dice.as_ref().expect("mass-cure-wounds dice").as_text(),
                    if ruleset == "2014" {
                        "3d8+{spell_mod}"
                    } else {
                        "5d8+{spell_mod}"
                    }
                );
            }
            other => panic!("{ruleset} mass-cure-wounds: {other:?}"),
        }
        let mcw_meta = mcw.spell.as_ref().unwrap();
        assert_eq!(
            mcw_meta.school,
            Some(if ruleset == "2014" {
                SpellSchool::Evocation
            } else {
                SpellSchool::Abjuration
            })
        );
        let upcast = mcw_meta.upcast.as_ref().unwrap();
        let expected_mcw: &[(u8, &str)] = if ruleset == "2014" {
            &[
                (6, "4d8+{spell_mod}"),
                (7, "5d8+{spell_mod}"),
                (8, "6d8+{spell_mod}"),
                (9, "7d8+{spell_mod}"),
            ]
        } else {
            &[
                (6, "6d8+{spell_mod}"),
                (7, "7d8+{spell_mod}"),
                (8, "8d8+{spell_mod}"),
                (9, "9d8+{spell_mod}"),
            ]
        };
        for &(slot, dice) in expected_mcw {
            assert_eq!(
                upcast.dice_by_level.get(&slot).map(String::as_str),
                Some(dice)
            );
        }
        let mcw_notes = mcw.notes.as_deref().unwrap_or_default();
        assert!(mcw_notes.contains("30-foot"));
        if ruleset == "2014" {
            assert!(mcw_notes.contains("undead"));
        }

        // flame-strike: zone + cylinder 10/40, 60 ft, DEX half, 2 Damage segments, NO upcast.
        let fs = ability(&registry, "flame-strike");
        assert_eq!(fs.range, Some(60));
        assert_eq!(fs.target.as_ref().unwrap().target_type, TargetType::Zone);
        let area = fs.area.as_ref().unwrap();
        assert_eq!(area.shape, Some(AreaShape::Cylinder));
        assert_eq!(area.radius, 10);
        assert_eq!(area.width_ft, Some(40));
        match &fs.effects[0] {
            Effect::Save(save) => {
                assert_eq!(save.ability, AbilityName::Dex);
                assert!(save.half);
                assert_eq!(save.on_fail.len(), 2);
                let expected_dice = if ruleset == "2014" { "4d6" } else { "5d6" };
                match (&save.on_fail[0], &save.on_fail[1]) {
                    (Effect::Damage(fire), Effect::Damage(radiant)) => {
                        assert_eq!(fire.dice.as_text(), expected_dice);
                        assert_eq!(fire.damage_type.0, "fire");
                        assert_eq!(radiant.dice.as_text(), expected_dice);
                        assert_eq!(radiant.damage_type.0, "radiant");
                    }
                    other => panic!("{ruleset} flame-strike: {other:?}"),
                }
            }
            other => panic!("{ruleset} flame-strike: {other:?}"),
        }
        assert!(fs.spell.as_ref().unwrap().upcast.is_none());
        assert!(fs.notes.is_some());

        // stoneskin: ally 1, touch, concentration 60 min, cost_gp 100 consumed, transmutation.
        let ss = ability(&registry, "stoneskin");
        assert_eq!(ss.range, Some(5));
        let target = ss.target.as_ref().unwrap();
        assert_eq!(target.target_type, TargetType::Creature);
        assert_eq!(target.side, Some(TargetSide::Ally));
        assert_eq!(target.count, Some(1));
        assert!(ss.concentration);
        assert_eq!(ss.duration.as_ref().and_then(|d| d.minutes), Some(60));
        let ss_meta = ss.spell.as_ref().unwrap();
        assert_eq!(ss_meta.school, Some(SpellSchool::Transmutation));
        let mat = ss_meta.components.material.as_ref().unwrap();
        assert_eq!(mat.cost_gp, Some(100));
        assert!(mat.consumed);
        if ruleset == "2014" {
            assert!(ss
                .notes
                .as_deref()
                .unwrap_or_default()
                .contains("nonmagical"));
        } else {
            assert!(ss.notes.is_none());
        }
    }
}

// ---------------------------------------------------------------------------
// Behavioral contract tests across both editions
// ---------------------------------------------------------------------------

#[test]
fn fear_hits_cone_and_resaves_at_end_of_turn() {
    for ruleset in EDITIONS {
        for want_pass in [false, true] {
            let mut found = false;
            for seed in 0..512 {
                let mut state = state(ruleset);
                let log = match cast_with_options(&mut state, "fear", &[FOE_1], None, None, seed) {
                    Ok(log) => log,
                    Err(_) => continue,
                };
                assert!(
                    !has_condition(&state, FOE_OUT, "frightened"),
                    "{ruleset}: outside cone untouched"
                );
                assert!(
                    !has_condition(&state, CASTER, "frightened"),
                    "{ruleset}: caster untouched"
                );
                if !has_condition(&state, FOE_1, "frightened") {
                    continue;
                }
                let hits = line_with(&log, "cone 30 ft facing east hits").expect("hits line");
                assert!(hits.contains(FOE_1), "{ruleset}: {hits}");
                assert!(!hits.contains(FOE_OUT), "{ruleset}: {hits}");

                // Advance turns until Foe 1 ends its turn and makes the repeat save.
                let mut rng = seeded_rng(seed + 1000);
                let mut turn_log = Vec::new();
                let foe_idx = index(&state, FOE_1);
                while state.turn != foe_idx {
                    engine::next_turn(&mut state, &mut rng, &mut turn_log).expect("next turn");
                }
                engine::next_turn(&mut state, &mut rng, &mut turn_log).expect("end of foe turn");
                let line = line_with(&turn_log, "Foe 1 save to end frightened")
                    .unwrap_or_else(|| panic!("{ruleset}: repeat save missing: {turn_log:?}"));
                let passed = line.ends_with("PASS");
                assert_eq!(
                    passed,
                    !has_condition(&state, FOE_1, "frightened"),
                    "{ruleset}: passed save ends frightened"
                );
                if passed == want_pass {
                    found = true;
                    break;
                }
            }
            assert!(found, "{ruleset}: found repeat save pass={want_pass}");
        }
    }
}

#[test]
fn hypnotic_pattern_applies_stupor_and_ends_on_damage() {
    for ruleset in EDITIONS {
        let mut applied = false;
        for seed in 0..128 {
            let mut state = state(ruleset);
            cast_with_options(&mut state, "hypnotic-pattern", &[FOE_2], None, None, seed)
                .expect("hypnotic-pattern resolves");
            if has_condition(&state, FOE_2, "hypnotic-pattern-stupor") {
                applied = true;
                assert!(has_condition(&state, FOE_2, "charmed"), "{ruleset}");
                assert!(has_condition(&state, FOE_2, "incapacitated"), "{ruleset}");
                engine::move_to(
                    &mut state,
                    FOE_2,
                    &MoveTarget::Cell(8, 7),
                    false,
                    &mut seeded_rng(1),
                    &mut Vec::new(),
                )
                .expect_err("stupor prevents movement");
                damage(&mut state, FOE_2, "1", Some("bludgeoning"), 1);
                assert!(
                    !has_condition(&state, FOE_2, "hypnotic-pattern-stupor"),
                    "{ruleset}: any damage ends stupor"
                );
                assert!(!has_condition(&state, FOE_2, "charmed"), "{ruleset}");
                break;
            }
        }
        assert!(applied, "{ruleset}: found failed WIS save for stupor");
    }
}

#[test]
fn blight_deals_half_on_pass_and_upcasts_to_9d8() {
    for ruleset in EDITIONS {
        let mut saw_pass = false;
        let mut saw_fail = false;
        for seed in 0..128 {
            let mut state = state(ruleset);
            let log = cast_with_options(&mut state, "blight", &[FOE_1], None, None, seed)
                .expect("blight resolves");
            if log
                .iter()
                .any(|l| l.contains("Foe 1 CON save") && l.ends_with("PASS"))
            {
                saw_pass = true;
                let line = line_with(&log, "Foe 1 takes ").expect("damage line");
                assert!(line.contains("x0.5"), "{ruleset}: half marker: {line}");
            }
            if log
                .iter()
                .any(|l| l.contains("Foe 1 CON save") && l.ends_with("FAIL"))
            {
                saw_fail = true;
                let line = line_with(&log, "Foe 1 takes ").expect("damage line");
                assert!(line.contains("8d8("), "{ruleset}: 8d8 dice: {line}");
                assert!(hp(&state, FOE_1) < 120, "{ruleset}: full damage applied");
            }
            if saw_pass && saw_fail {
                break;
            }
        }
        assert!(saw_pass && saw_fail, "{ruleset}: saw both pass and fail");

        let mut state = state(ruleset);
        let log = cast_with_options(&mut state, "blight", &[FOE_1], Some(5), None, 7)
            .expect("slot-5 blight resolves");
        assert!(
            log.iter().any(|l| l.contains("9d8(")),
            "{ruleset}: upcast 9d8: {log:?}"
        );
        assert_eq!(slots(&state, "spell-slot-5"), 1, "{ruleset}: slot 5 spent");
    }
}

#[test]
fn slow_caps_at_six_targets_and_applies_penalties() {
    for ruleset in EDITIONS {
        // Negative: 7 targets exceeds count=6 without spending slot or action.
        let mut state_over = state(ruleset);
        let seven = [FOE_1, FOE_2, FOE_3, FOE_4, FOE_5, FOE_6, FOE_7];
        let err = cast_with_options(&mut state_over, "slow", &seven, None, None, 1)
            .expect_err("7 targets must be rejected");
        assert!(
            format!("{err:#}").contains("at most 6"),
            "{ruleset}: {err:#}"
        );
        assert_eq!(
            slots(&state_over, "spell-slot-3"),
            2,
            "{ruleset}: slot untouched"
        );
        assert!(
            !state_over.combatants[index(&state_over, CASTER)].action_used,
            "{ruleset}: action untouched"
        );

        // Positive: 6 targets; any slowed target has halved speed, -2 AC, -2 DEX save, no reactions.
        let mut verified = false;
        for seed in 0..64 {
            let mut state = state(ruleset);
            let foe1_idx = index(&state, FOE_1);
            let base_ac = engine::armor_class(&state, foe1_idx);
            cast_with_options(&mut state, "slow", &FOES_SIX, None, None, seed)
                .expect("slow 6 targets resolves");
            if has_condition(&state, FOE_1, "slow-spell") {
                verified = true;
                assert_eq!(
                    engine::armor_class(&state, foe1_idx),
                    base_ac - 2,
                    "{ruleset}: -2 AC"
                );
                // Verify -2 DEX save penalty appears in a DEX save log.
                let mut rng = seeded_rng(1);
                let mut save_log = Vec::new();
                engine::save(
                    &mut state,
                    FOE_1,
                    "dex",
                    12,
                    RollMode::Normal,
                    &mut rng,
                    &mut save_log,
                )
                .expect("dex save");
                // Advance to Foe 1's turn to verify halved speed (30 -> 15).
                let mut turn_log = Vec::new();
                while state.turn != foe1_idx {
                    engine::next_turn(&mut state, &mut rng, &mut turn_log).expect("next turn");
                }
                if has_condition(&state, FOE_1, "slow-spell") {
                    assert_eq!(
                        state.combatants[foe1_idx].speed_left, 15,
                        "{ruleset}: halved speed on Foe 1's turn"
                    );
                }
                assert!(
                    save_log.iter().any(|l| l.contains("-2[slow-spell]")),
                    "{ruleset}: -2 DEX save: {save_log:?}"
                );
                break;
            }
        }
        assert!(verified, "{ruleset}: verified slow-spell penalties");
    }
}

#[test]
fn mass_cure_wounds_heals_up_to_six_allies_and_upcasts() {
    for ruleset in EDITIONS {
        // Negative: 7 allies rejected cleanly.
        let mut state_over = state(ruleset);
        let seven = [ALLY_1, ALLY_2, ALLY_3, ALLY_4, ALLY_5, ALLY_6, ALLY_7];
        let err = cast_with_options(&mut state_over, "mass-cure-wounds", &seven, None, None, 1)
            .expect_err("7 allies must be rejected");
        assert!(
            format!("{err:#}").contains("at most 6"),
            "{ruleset}: {err:#}"
        );
        assert_eq!(slots(&state_over, "spell-slot-5"), 2, "{ruleset}");

        // Positive: base cast heals all 6 allies with edition-appropriate dice.
        let mut state = state(ruleset);
        for ally in ALLIES {
            set_hp(&mut state, ally, 50);
        }
        let log = cast_with_options(&mut state, "mass-cure-wounds", &ALLIES, None, None, 7)
            .expect("mass-cure-wounds resolves");
        let expected_base = if ruleset == "2014" { "3d8" } else { "5d8" };
        assert!(
            log.iter().any(|l| l.contains(expected_base)),
            "{ruleset}: base heal dice {expected_base}: {log:?}"
        );
        for ally in ALLIES {
            assert!(hp(&state, ally) > 50, "{ruleset}: {ally} healed");
        }

        // Upcast slot 6 on a fresh turn: 4d8 (2014) / 6d8 (2024).
        let mut state_up = self::state(ruleset);
        for ally in ALLIES {
            set_hp(&mut state_up, ally, 50);
        }
        let log = cast_with_options(&mut state_up, "mass-cure-wounds", &ALLIES, Some(6), None, 7)
            .expect("slot-6 mass-cure-wounds resolves");
        let expected_up = if ruleset == "2014" { "4d8" } else { "6d8" };
        assert!(
            log.iter().any(|l| l.contains(expected_up)),
            "{ruleset}: upcast heal dice {expected_up}: {log:?}"
        );
        assert_eq!(
            slots(&state_up, "spell-slot-6"),
            1,
            "{ruleset}: slot 6 spent"
        );
    }
}

// ---------------------------------------------------------------------------
// Service helper for flame-strike upcast gate & stoneskin material check
// ---------------------------------------------------------------------------

static NEXT_SCRATCH: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let n = NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "combat-sim-b3b1-{label}-{}-{n}",
            std::process::id()
        ));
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
    let path = scratch.dir.join("b3b1.state.json");
    state.save(&path).expect("save B3b-1 state");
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
    material: Option<&str>,
    confirm_manual: Option<bool>,
) -> CastRequest {
    CastRequest {
        who: CASTER.to_string(),
        ability: ability.to_string(),
        targets: targets.iter().map(|t| t.to_string()).collect(),
        option: None,
        slot,
        material: material.map(str::to_string),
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
    EncounterState::load(path).expect("load B3b-1 state")
}

#[test]
fn flame_strike_deals_two_damage_types_and_gates_upcast() {
    for ruleset in EDITIONS {
        let mut state = state(ruleset);
        let log = cast_with_options(&mut state, "flame-strike", &[FOE_2], None, None, 7)
            .expect("flame-strike resolves");
        assert!(
            log.iter().any(|l| l.contains(" fire (")),
            "{ruleset}: fire segment: {log:?}"
        );
        assert!(
            log.iter().any(|l| l.contains(" radiant (")),
            "{ruleset}: radiant segment: {log:?}"
        );
        assert!(hp(&state, FOE_2) < 120, "{ruleset}: target damaged");

        // Upcast without --confirm-manual is rejected with zero side effects.
        let (scratch, path, ctx) = service_context(ruleset, "fs-upcast-denied");
        let err = service::cast(
            &ctx,
            cast_request("flame-strike", &[FOE_2], Some(6), None, Some(false)),
        )
        .expect_err("unconfirmed unmodeled upcast rejected");
        assert!(
            format!("{err}").contains("needs manual settlement"),
            "{ruleset}: {err}"
        );
        let saved = load_state(&path);
        assert_eq!(
            slots(&saved, "spell-slot-6"),
            2,
            "{ruleset}: slot untouched"
        );
        assert_eq!(hp(&saved, FOE_2), 120, "{ruleset}: target untouched");
        drop(scratch);

        // Confirmed upcast spends slot 6 and logs UPCAST NOT MODELED + MANUAL CONFIRMED.
        let (scratch, path, ctx) = service_context(ruleset, "fs-upcast-ok");
        let resp = service::cast(
            &ctx,
            cast_request("flame-strike", &[FOE_2], Some(6), None, Some(true)),
        )
        .expect("confirmed upcast resolves");
        assert!(
            resp.lines.iter().any(|l| l.contains("UPCAST NOT MODELED")),
            "{ruleset}: {resp:?}"
        );
        assert!(
            resp.lines.iter().any(|l| l.contains("MANUAL CONFIRMED")),
            "{ruleset}: {resp:?}"
        );
        let saved = load_state(&path);
        assert_eq!(slots(&saved, "spell-slot-6"), 1, "{ruleset}: slot spent");
        drop(scratch);
    }
}

#[test]
fn stoneskin_requires_material_and_resists_only_bps() {
    for ruleset in EDITIONS {
        // Missing material is rejected without spending slot or action.
        let mut state_no_mat = state(ruleset);
        let err = cast_with_options(&mut state_no_mat, "stoneskin", &[ALLY_1], None, None, 7)
            .expect_err("missing consumed 100 gp material rejected");
        assert!(
            format!("{err:#}").contains("--material"),
            "{ruleset}: {err:#}"
        );
        assert_eq!(slots(&state_no_mat, "spell-slot-4"), 2, "{ruleset}");
        assert!(
            !state_no_mat.combatants[index(&state_no_mat, CASTER)].action_used,
            "{ruleset}"
        );
        assert!(
            !has_condition(&state_no_mat, ALLY_1, "stoneskin"),
            "{ruleset}"
        );

        // With material: applies stoneskin, halves B/P/S, leaves fire full.
        let mut state = state(ruleset);
        let log = cast_with_options(
            &mut state,
            "stoneskin",
            &[ALLY_1],
            None,
            Some("diamond dust worth 100 gp"),
            7,
        )
        .expect("stoneskin with material succeeds");
        assert!(
            log.iter().any(|l| l.contains("MATERIAL CONSUMED")),
            "{ruleset}: {log:?}"
        );
        assert!(has_condition(&state, ALLY_1, "stoneskin"), "{ruleset}");
        assert_eq!(slots(&state, "spell-slot-4"), 1, "{ruleset}");

        let before = hp(&state, ALLY_1);
        damage(&mut state, ALLY_1, "10", Some("bludgeoning"), 1);
        assert_eq!(
            hp(&state, ALLY_1),
            before - 5,
            "{ruleset}: bludgeoning halved"
        );
        damage(&mut state, ALLY_1, "10", Some("piercing"), 2);
        assert_eq!(
            hp(&state, ALLY_1),
            before - 10,
            "{ruleset}: piercing halved"
        );
        damage(&mut state, ALLY_1, "10", Some("slashing"), 3);
        assert_eq!(
            hp(&state, ALLY_1),
            before - 15,
            "{ruleset}: slashing halved"
        );
        damage(&mut state, ALLY_1, "10", Some("fire"), 4);
        assert_eq!(hp(&state, ALLY_1), before - 25, "{ruleset}: fire full");
    }
}
