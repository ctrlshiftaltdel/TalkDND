//! Regression guard for hand-written area spells on the real data.
//!
//! For every hand-written ability that carries an `area` and resolves real
//! effects (note-only manual areas are excluded), the test builds a synthetic
//! grid fight and casts it once:
//!
//! * `target: self` aims at a creature five feet away (inside the template);
//! * `target: zone` centres on a creature thirty-five feet away, so the caster sits
//!   outside a 30-ft sphere/cube while staying inside the spell's range.
//!
//! The area must affect the creature and must never damage the caster.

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

/// Every hand-written ability with an `area` and at least one non-note effect,
/// paired with the target type that decides where the area originates.
///
/// Only `<edition>/spells.yaml` counts as the hand-written layer: the SRD base
/// files also carry a few areas (e.g. `mass-cure-wounds` is a heal aimed at
/// creatures), and those are not the data this guard protects.
fn area_abilities(registry: &ContentRegistry) -> Vec<(String, TargetType)> {
    registry
        .abilities
        .iter()
        .filter(|(id, _)| is_handwritten_spell(registry, id))
        .filter(|(_, ability)| has_area_effects(ability))
        .map(|(id, ability)| {
            let target_type = ability
                .target
                .as_ref()
                .map(|target| target.target_type)
                .unwrap_or_default();
            (id.to_string(), target_type)
        })
        .collect()
}

fn is_handwritten_spell(registry: &ContentRegistry, id: &str) -> bool {
    registry
        .abilities
        .source(id)
        .and_then(|source| source.path.file_name())
        .and_then(|name| name.to_str())
        == Some("spells.yaml")
}

fn has_area_effects(ability: &Ability) -> bool {
    ability.area.is_some()
        && !ability.effects.is_empty()
        && !ability
            .effects
            .iter()
            .all(|effect| matches!(effect, Effect::Note(_)))
}

fn grid_state(registry: &ContentRegistry, ability_id: &str, zone_centred: bool) -> EncounterState {
    let radius = registry
        .abilities
        .get(ability_id)
        .and_then(|ability| ability.area.as_ref())
        .map(|area| area.radius)
        .unwrap_or(0);
    let mut registry = registry.clone();
    let scene: Scene = serde_json::from_value(json!({
        "id": "guard-grid",
        "name": "Guard Grid",
        "mode": "grid",
        "light": "bright",
        "zones": [{"id": "floor"}],
        "grid": {"cell": 5, "legend": {".": {}}, "rows": [
            "..............................",
            "..............................",
            ".............................."
        ]}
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
            "spell-slot-3": {"max": 2, "recharge": "long"},
            "spell-slot-4": {"max": 2, "recharge": "long"},
            "spell-slot-5": {"max": 2, "recharge": "long"},
            "spell-slot-6": {"max": 2, "recharge": "long"},
            "spell-slot-7": {"max": 2, "recharge": "long"},
            "spell-slot-8": {"max": 2, "recharge": "long"},
            "spell-slot-9": {"max": 2, "recharge": "long"}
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
            in_lair: false,
        },
    )
    .expect("regression state");
    let caster = state.find_index("Caster").unwrap();
    let foe = state.find_index("Foe").unwrap();
    // Caster at the origin, foe on the same row.
    // Self-origin: one cell east, inside a 15-ft cone/cube/line aimed east and
    // inside every 5-ft-or-larger sphere/emanation.
    // Point-centred: the foe is the centre and sits just beyond the spell's
    // own radius (at least 35 ft), so the caster stays outside even the 60-ft
    // B4a spheres while remaining inside every spell's range.
    let foe_x = if zone_centred {
        (radius.max(30) / 5 + 2).max(8)
    } else {
        2
    };
    state.combatants[caster].set_cell(1, 1, "floor");
    state.combatants[foe].set_cell(foe_x, 1, "floor");
    state.rebuild_caches();
    state
}

fn assert_area_catches_a_creature(manifest: &str, edition: &str) {
    let registry = load(manifest);
    let areas = area_abilities(&registry);
    assert!(
        !areas.is_empty(),
        "{edition}: the handwritten data must keep at least one area spell"
    );
    let self_areas = areas
        .iter()
        .filter(|(_, target)| *target == TargetType::SelfTarget)
        .count();
    let zone_areas = areas
        .iter()
        .filter(|(_, target)| *target == TargetType::Zone)
        .count();
    assert!(
        self_areas > 0,
        "{edition}: the guard must keep covering self-origin areas"
    );
    assert!(
        zone_areas > 0,
        "{edition}: the guard must keep covering point-centred areas"
    );
    for (id, target_type) in areas {
        let zone_centred = match target_type {
            TargetType::SelfTarget => false,
            TargetType::Zone => true,
            other => panic!("{edition} `{id}`: unexpected area target type {other:?}"),
        };
        let mut state = grid_state(&registry, &id, zone_centred);
        let caster = state.find_index("Caster").unwrap();
        let foe = state.find_index("Foe").unwrap();
        let caster_hp = state.combatants[caster].hp;
        let foe_hp = state.combatants[foe].hp;
        let foe_conditions = state.combatants[foe].conditions.len();
        // B4a adds the first costly-material area spell (Circle of Death's
        // 500 gp black pearl powder); declare it so the guard tests settlement.
        let material = registry
            .abilities
            .get(&id)
            .and_then(|ability| ability.spell.as_ref())
            .and_then(|spell| spell.components.material.as_ref())
            .filter(|material| material.cost_gp.is_some() || material.consumed)
            .map(|material| material.text.clone());
        let mut logs = Vec::new();
        engine::use_ability(
            &mut state,
            "Caster",
            &id,
            &UseOptions {
                targets: vec!["Foe".to_string()],
                material,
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
fn real_area_spells_affect_others_not_the_caster_2014() {
    assert_area_catches_a_creature(RULES_2014, "2014");
}

#[test]
fn real_area_spells_affect_others_not_the_caster_2024() {
    assert_area_catches_a_creature(RULES_2024, "2024");
}

/// Point-centred spells are `zone` now; the guard also checks that the data
/// conversion survived (a `self` target would centre the area on the caster).
#[test]
fn real_point_centred_areas_target_a_point() {
    let cases: [(&str, &str, &[&str]); 2] = [
        (
            RULES_2014,
            "2014",
            &[
                "fireball",
                "shatter",
                "web",
                "faerie-fire",
                "moonbeam",
                "spike-growth",
                "wall-of-fire",
                "stinking-cloud",
                "sleet-storm",
                "black-tentacles",
                "cloudkill",
                "insect-plague",
                "ice-storm",
                "guardian-of-faith",
                "plant-growth",
                "wind-wall",
                "wall-of-force",
                "wall-of-stone",
                "circle-of-death",
                "freezing-sphere",
                "fire-storm",
                "sunburst",
                "meteor-swarm",
                "delayed-blast-fireball",
                "call-lightning",
            ],
        ),
        (
            RULES_2024,
            "2024",
            &[
                "fireball",
                "shatter",
                "web",
                "faerie-fire",
                "acid-splash",
                "moonbeam",
                "spike-growth",
                "wall-of-fire",
                "stinking-cloud",
                "sleet-storm",
                "black-tentacles",
                "cloudkill",
                "insect-plague",
                "ice-storm",
                "guardian-of-faith",
                "plant-growth",
                "wind-wall",
                "wall-of-force",
                "wall-of-stone",
                "circle-of-death",
                "freezing-sphere",
                "fire-storm",
                "sunburst",
                "meteor-swarm",
                "delayed-blast-fireball",
                "call-lightning",
            ],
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
