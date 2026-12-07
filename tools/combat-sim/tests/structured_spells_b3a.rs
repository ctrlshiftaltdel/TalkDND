//! B3a structured spells: Cone of Cold, Greater Invisibility, Protection from
//! Energy and Hold Monster (`docs/SPELLCASTING.md` §12.1, §12.4, §12.6,
//! Issue #493).
//!
//! The content is the real `LetsPlay/Rules/combat` layer; the grid scene,
//! caster, allies and probes are synthetic so every cell and side is known.

use combat_sim::content::schema::{Creature, Encounter, Scene};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, UseOptions};
use combat_sim::space::{CellPos, Footprint, Position, SpatialPose};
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

fn load(ruleset: &str) -> ContentRegistry {
    ContentSources {
        campaign: Some(manifest(ruleset).into()),
        ..ContentSources::default()
    }
    .load()
    .unwrap_or_else(|error| panic!("{ruleset}: real ruleset should load: {error}"))
}

const CASTER: &str = "Caster";
const ALLY: &str = "Ally";
const FOE_IN: &str = "Foe In";
const FOE_OUT: &str = "Foe Out";
const FOE_FAR: &str = "Foe Far";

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
            "spell-slot-5": {"max": 2, "recharge": "long"}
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

fn cast(
    state: &mut EncounterState,
    ability: &str,
    targets: &[&str],
    option: Option<usize>,
    slot: Option<i32>,
) -> anyhow::Result<Vec<String>> {
    let caster = state.find_index(CASTER).expect("caster exists");
    state.combatants[caster].action_used = false;
    state.combatants[caster].bonus_action_used = false;
    state.combatants[caster].speed_left = 30;
    let mut rng = seeded_rng(7);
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

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn hp(state: &EncounterState, name: &str) -> i32 {
    state.combatants[index(state, name)].hp
}

fn has_condition(state: &EncounterState, name: &str, condition: &str) -> bool {
    state.combatants[index(state, name)].has_condition(&state.content, condition)
}

/// P1 regression: a top-level `Choice` rejection must happen before the
/// bonus action / slot is spent, so a failed `--option` has zero side effects.
#[test]
fn choice_rejection_spends_nothing() {
    let mut state = state("2024");
    let caster = index(&state, CASTER);
    let error = cast(&mut state, "cunning-action", &[], None, None)
        .expect_err("multi-branch choice needs --option");
    let message = format!("{error:#}");
    assert!(message.contains("--option"), "{message}");
    assert!(
        !state.combatants[caster].bonus_action_used,
        "a rejected choice must not spend the bonus action"
    );
}
