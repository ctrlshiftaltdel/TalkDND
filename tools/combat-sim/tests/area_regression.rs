//! Regression guard for self-origin area spells on the real handwritten data.
//!
//! For every hand-written `target: {type: self}` ability that carries an
//! `area` and resolves real effects (note-only manual areas are excluded), the
//! test builds a synthetic grid fight, puts one non-caster creature inside the
//! shape, and casts it. The area must affect that creature and must never
//! damage the caster.

use combat_sim::content::schema::{Ability, Creature, Effect, Encounter, Scene, TargetType};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::DiceRng;
use combat_sim::engine::{self, UseOptions};
use combat_sim::state::{EncounterState, NewEncounter};
use serde_json::json;

const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);

fn source() -> ContentSource {
    ContentSource::new("synthetic-area-regression", None)
}

#[derive(Debug, Default)]
struct FailRng;

impl DiceRng for FailRng {
    fn roll_die(&mut self, _sides: u32) -> u32 {
        1
    }
}

fn load(manifest: &str) -> ContentRegistry {
    ContentSources {
        campaign: Some(manifest.into()),
        ..ContentSources::default()
    }
    .load()
    .expect("ruleset content should load")
}

/// Hand-written abilities with `target: self`, an `area` and at least one
/// non-note effect.
fn self_area_ids(registry: &ContentRegistry) -> Vec<String> {
    registry
        .abilities
        .iter()
        .filter(|(_, ability)| is_self_area(ability))
        .map(|(id, _)| id.to_string())
        .collect()
}

fn is_self_area(ability: &Ability) -> bool {
    let self_target = ability
        .target
        .as_ref()
        .map(|target| target.target_type)
        .unwrap_or_default()
        == TargetType::SelfTarget;
    self_target
        && ability.area.is_some()
        && !ability.effects.is_empty()
        && !ability
            .effects
            .iter()
            .all(|effect| matches!(effect, Effect::Note(_)))
}

fn grid_state(registry: &ContentRegistry, ability_id: &str) -> EncounterState {
    let mut registry = registry.clone();
    let scene: Scene = serde_json::from_value(json!({
        "id": "guard-grid",
        "name": "Guard Grid",
        "mode": "grid",
        "light": "bright",
        "zones": [{"id": "floor"}],
        "grid": {"cell": 5, "legend": {".": {}}, "rows": ["........", "........", "........"]}
    }))
    .expect("grid scene");
    registry.scenes.insert(scene.id.clone(), scene, source());
    let caster: Creature = serde_json::from_value(json!({
        "id": "guard-caster", "name": "Caster", "kind": "pc", "side": "party",
        "level": 5, "hp": 40, "ac": 14,
        "abilities": {"str": 10, "dex": 12, "con": 14, "int": 16, "wis": 12, "cha": 12},
        "spellcasting": {"ability": "int", "attack": 5, "dc": 13},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"},
            "spell-slot-2": {"max": 3, "recharge": "long"},
            "spell-slot-3": {"max": 2, "recharge": "long"}
        },
        "actions": [{"ref": ability_id}]
    }))
    .expect("caster");
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());
    let foe: Creature = serde_json::from_value(json!({
        "id": "guard-foe", "name": "Foe", "kind": "monster", "side": "enemy",
        "hp": 100, "ac": 12,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
    }))
    .expect("foe");
    registry.creatures.insert(foe.id.clone(), foe, source());
    let encounter: Encounter = serde_json::from_value(json!({
        "id": "guard-fight",
        "name": "Guard Fight",
        "scene": "guard-grid",
        "party_zone": "floor",
        "members": [{"creature": "guard-foe", "zone": "floor"}]
    }))
    .expect("encounter");
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "guard-fight".to_string(),
            party_zone: Some("floor".to_string()),
            party: vec!["guard-caster".to_string()],
            adds: Vec::new(),
        },
    )
    .expect("regression state");
    let caster = state.find_index("Caster").unwrap();
    let foe = state.find_index("Foe").unwrap();
    // Caster at the origin. The foe sits one cell east: inside a 15-ft cone,
    // cube or line aimed east and inside every 5-ft-or-larger sphere/emanation.
    state.combatants[caster].set_cell(1, 1, "floor");
    state.combatants[foe].set_cell(2, 1, "floor");
    state.rebuild_caches();
    state
}

fn assert_self_area_catches_a_creature(manifest: &str, edition: &str) {
    let registry = load(manifest);
    let ids = self_area_ids(&registry);
    assert!(
        !ids.is_empty(),
        "{edition}: the handwritten data must keep at least one self-origin area"
    );
    for id in ids {
        let mut state = grid_state(&registry, &id);
        let caster = state.find_index("Caster").unwrap();
        let foe = state.find_index("Foe").unwrap();
        let caster_hp = state.combatants[caster].hp;
        let foe_hp = state.combatants[foe].hp;
        let foe_conditions = state.combatants[foe].conditions.len();
        let mut logs = Vec::new();
        engine::use_ability(
            &mut state,
            "Caster",
            &id,
            &UseOptions {
                targets: vec!["Foe".to_string()],
                ..Default::default()
            },
            &mut FailRng,
            &mut logs,
        )
        .unwrap_or_else(|error| panic!("{edition} `{id}` should resolve: {error}\n{logs:?}"));
        let foe_affected = state.combatants[foe].hp < foe_hp
            || state.combatants[foe].conditions.len() > foe_conditions;
        assert!(
            foe_affected,
            "{edition} `{id}` must affect the creature in its area\n{logs:?}"
        );
        assert_eq!(
            state.combatants[caster].hp, caster_hp,
            "{edition} `{id}` must not damage the caster\n{logs:?}"
        );
    }
}

#[test]
fn real_self_origin_areas_affect_others_not_the_caster_2014() {
    assert_self_area_catches_a_creature(RULES_2014, "2014");
}

#[test]
fn real_self_origin_areas_affect_others_not_the_caster_2024() {
    assert_self_area_catches_a_creature(RULES_2024, "2024");
}

/// Point-centred spells are `zone` now; the guard also checks that the data
/// conversion survived (a `self` target would centre the area on the caster).
#[test]
fn real_point_centred_areas_target_a_point() {
    let cases: [(&str, &str, &[&str]); 2] = [
        (
            RULES_2014,
            "2014",
            &["fireball", "shatter", "web", "faerie-fire"],
        ),
        (
            RULES_2024,
            "2024",
            &["fireball", "shatter", "web", "faerie-fire", "acid-splash"],
        ),
    ];
    for (manifest, edition, expected) in cases {
        let registry = load(manifest);
        for id in expected {
            let ability = registry
                .abilities
                .get(id)
                .unwrap_or_else(|| panic!("{edition} missing `{id}`"));
            assert_eq!(
                ability.target.as_ref().map(|target| target.target_type),
                Some(TargetType::Zone),
                "{edition} `{id}` must be a point-centred area"
            );
        }
    }
}
