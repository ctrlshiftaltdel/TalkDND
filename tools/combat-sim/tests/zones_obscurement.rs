//! B2a-5: persistent zone obscurement reaches `obscurement_at` and `can_see`,
//! and `content check` accepts the light/heavy tags (`docs/SPELLCASTING.md`
//! §11.4, §11.6 Z-14, §11.8 DEC-B2-12).
//!
//! Synthetic content only.

use combat_sim::content::check::check;
use combat_sim::content::schema::{
    Ability, Creature, Encounter, Obscurement, Rules, Scene, ZoneTag,
};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, AttackOptions, MoveTarget, Visibility};
use combat_sim::space::{AreaShape, Position};
use combat_sim::state::{ActiveZone, EncounterState, NewEncounter, ZoneGeometry, ZoneOrigin};
use serde_json::{json, Value};

fn source() -> ContentSource {
    ContentSource::new("synthetic-zones-obscurement", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic obscurement content should deserialize")
}

fn registry() -> ContentRegistry {
    let mut registry = ContentRegistry {
        ruleset: "5.5e-srd".into(),
        rules: Rules::default(),
        ..ContentRegistry::default()
    };

    let scene: Scene = from_value(json!({
        "id": "obs-grid",
        "name": "Obscurement Grid",
        "mode": "grid",
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec!["...................."; 20]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    for value in [
        json!({
            "id": "watcher", "name": "Watcher", "kind": "pc", "side": "party",
            "ac": 14, "hp": 30, "speed": {"walk": 30}, "init_bonus": 2, "prof": 2,
            "abilities": {"str": 14, "dex": 12, "con": 12, "int": 10, "wis": 12, "cha": 10},
            "attacks": [
                {"id": "sword", "name": "Sword", "kind": "melee", "ability": "str",
                 "to_hit": 4, "damage": [{"dice": "1d8+2", "type": "slashing"}], "reach": 5}
            ]
        }),
        json!({
            "id": "blind-watcher", "name": "Blind Watcher", "kind": "pc", "side": "party",
            "ac": 14, "hp": 30, "speed": {"walk": 30}, "init_bonus": 1, "prof": 2,
            "senses": "Blindsight 60 ft.; Passive Perception 12",
            "abilities": {"str": 12, "dex": 12, "con": 12, "int": 10, "wis": 12, "cha": 10},
            "attacks": [
                {"id": "staff", "name": "Staff", "kind": "melee", "ability": "str",
                 "to_hit": 3, "damage": [{"dice": "1d6+1", "type": "bludgeoning"}], "reach": 5}
            ]
        }),
        json!({
            "id": "runner", "name": "Runner", "kind": "monster", "side": "enemy",
            "ac": 12, "hp": 100, "speed": {"walk": 30}, "init_bonus": 0, "prof": 2,
            "abilities": {"str": 10, "dex": 10, "con": 10, "int": 8, "wis": 8, "cha": 8},
            "attacks": [
                {"id": "claw", "name": "Claw", "kind": "melee", "ability": "str",
                 "to_hit": 3, "damage": [{"dice": "1d6+1", "type": "slashing"}], "reach": 5}
            ]
        }),
    ] {
        let creature: Creature = from_value(value);
        registry
            .creatures
            .insert(creature.id.clone(), creature, source());
    }

    let encounter: Encounter = from_value(json!({
        "id": "obs-fight",
        "name": "Obscurement Fight",
        "scene": "obs-grid",
        "party_zone": "floor",
        "members": [
            {"creature": "watcher", "name": "Watcher", "pos": [2, 5]},
            {"creature": "blind-watcher", "name": "Blind Watcher", "pos": [2, 6]},
            {"creature": "runner", "name": "Runner", "pos": [7, 5]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    registry
}

fn state() -> EncounterState {
    let mut state = EncounterState::from_encounter(
        registry(),
        &NewEncounter {
            encounter: "obs-fight".into(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("synthetic obscurement encounter should build");
    state.initiative = (0..state.combatants.len()).collect();
    state.round = 1;
    state.turn = 0;
    state
}

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn place(state: &mut EncounterState, name: &str, x: i32, y: i32) {
    let at = index(state, name);
    state.combatants[at].set_cell(x, y, "floor");
}

fn push_zone(
    state: &mut EncounterState,
    id: &str,
    ability: &str,
    size_ft: i32,
    origin: Position,
    tags: Vec<ZoneTag>,
) {
    state.zones.push(ActiveZone {
        id: id.into(),
        ability: ability.into(),
        source: None,
        cast_level: None,
        geometry: ZoneGeometry::Area {
            shape: AreaShape::Sphere,
            size_ft,
            width_ft: None,
        },
        origin: ZoneOrigin::Fixed {
            position: origin,
            facing: None,
        },
        follow_caster: false,
        tags,
        dc: None,
        remaining_rounds: None,
        concentration: false,
        fired: Default::default(),
        created_round: 1,
        side: None,
        anchored: true,
        immune: vec![],
        manual: None,
        damage_pool_remaining: None,
        charge_stacks: 0,
    });
}

fn cell(x: i32, y: i32) -> Position {
    Position::cell(x, y)
}

fn view(state: &EncounterState, observer: &str, target: &str) -> engine::CanSee {
    engine::can_see(state, index(state, observer), index(state, target))
}

fn attack_log(state: &mut EncounterState, attacker: &str, target: &str) -> Vec<String> {
    let mut log = Vec::new();
    engine::attack(
        state,
        attacker,
        target,
        "sword",
        &AttackOptions::default(),
        &mut seeded_rng(7),
        &mut log,
    )
    .expect("attack should resolve");
    log
}

#[test]
fn z14_light_zone_obscures_a_target_inside_it() {
    let mut state = state();
    push_zone(
        &mut state,
        "test-light-field",
        "test-light-field",
        10,
        cell(7, 5),
        vec![ZoneTag::LightlyObscured],
    );

    let view = view(&state, "Watcher", "Runner");
    assert_eq!(view.visibility, Visibility::LightlyObscured, "{view:?}");
    assert_eq!(view.obscurement, Obscurement::Light);
    assert!(view.reason.contains("lightly obscured"), "{view:?}");

    let profile = engine::vision_profile(&state, index(&state, "Runner"));
    assert_eq!(profile.obscurement, Obscurement::Light);
    assert_eq!(profile.visibility, Visibility::LightlyObscured);

    let lines = engine::status_lines(&state);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Runner") && line.contains("| lightly obscured")),
        "{lines:?}"
    );
}

#[test]
fn z14_light_zone_does_not_change_attack_resolution() {
    let mut with_zone = state();
    place(&mut with_zone, "Watcher", 6, 5);
    push_zone(
        &mut with_zone,
        "test-light-field",
        "test-light-field",
        5,
        cell(7, 5),
        vec![ZoneTag::LightlyObscured],
    );
    let mut without_zone = state();
    place(&mut without_zone, "Watcher", 6, 5);

    let obscured_log = attack_log(&mut with_zone, "Watcher", "Runner");
    let clear_log = attack_log(&mut without_zone, "Watcher", "Runner");
    assert_eq!(
        obscured_log, clear_log,
        "lightly obscured must not change the dice or the log"
    );
    assert!(
        !obscured_log.iter().any(|line| line.contains("dis:")),
        "{obscured_log:?}"
    );
}

#[test]
fn z14_light_zone_still_allows_opportunity_attacks() {
    let mut state = state();
    place(&mut state, "Watcher", 4, 5);
    place(&mut state, "Runner", 5, 5);
    state.turn = index(&state, "Runner");
    push_zone(
        &mut state,
        "test-light-field",
        "test-light-field",
        5,
        cell(6, 5),
        vec![ZoneTag::LightlyObscured],
    );

    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(8, 5),
        false,
        &mut seeded_rng(3),
        &mut log,
    )
    .expect("runner should move");
    assert!(
        log.iter()
            .any(|line| line.contains("makes an opportunity attack")),
        "{log:?}"
    );
}

#[test]
fn z14_heavy_zone_blocks_opportunity_attacks() {
    let mut state = state();
    place(&mut state, "Watcher", 4, 5);
    place(&mut state, "Runner", 5, 5);
    state.turn = index(&state, "Runner");
    push_zone(
        &mut state,
        "test-heavy-field",
        "test-heavy-field",
        5,
        cell(6, 5),
        vec![ZoneTag::HeavilyObscured],
    );

    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Runner",
        &MoveTarget::Cell(8, 5),
        false,
        &mut seeded_rng(3),
        &mut log,
    )
    .expect("runner should move");
    assert!(
        !log.iter().any(|line| line.contains("opportunity attack")),
        "{log:?}"
    );
}

#[test]
fn z14_heavy_zone_obscures_targets_and_imposes_disadvantage() {
    let mut baseline = state();
    place(&mut baseline, "Watcher", 6, 5);
    let mut state = state();
    place(&mut state, "Watcher", 6, 5);
    push_zone(
        &mut state,
        "test-heavy-field",
        "test-heavy-field",
        5,
        cell(7, 5),
        vec![ZoneTag::HeavilyObscured],
    );

    let view = view(&state, "Watcher", "Runner");
    assert_eq!(view.visibility, Visibility::HeavilyObscured, "{view:?}");
    assert_eq!(view.obscurement, Obscurement::Heavy);

    let log = attack_log(&mut state, "Watcher", "Runner");
    assert!(
        log.iter().any(|line| line.contains("heavy obscurement")),
        "{log:?}"
    );
    assert!(log.iter().any(|line| line.contains("dis:")), "{log:?}");

    let base_log = attack_log(&mut baseline, "Watcher", "Runner");
    assert_ne!(
        log, base_log,
        "fixed seed must roll differently under disadvantage"
    );
}

#[test]
fn z14_heavy_zone_around_the_observer_blocks_outward_vision() {
    let mut state = state();
    push_zone(
        &mut state,
        "test-heavy-field",
        "test-heavy-field",
        5,
        cell(2, 5),
        vec![ZoneTag::HeavilyObscured],
    );

    let view = view(&state, "Watcher", "Runner");
    assert_eq!(view.visibility, Visibility::HeavilyObscured, "{view:?}");
    assert_eq!(view.obscurement, Obscurement::Heavy);
}

#[test]
fn z14_light_zone_around_the_observer_does_not_affect_outward_vision() {
    let mut state = state();
    place(&mut state, "Runner", 13, 5);
    push_zone(
        &mut state,
        "test-light-field",
        "test-light-field",
        5,
        cell(2, 5),
        vec![ZoneTag::LightlyObscured],
    );

    let view = view(&state, "Watcher", "Runner");
    assert_eq!(view.visibility, Visibility::Clear, "{view:?}");
    assert_eq!(view.obscurement, Obscurement::None);
}

#[test]
fn z14_blindsight_keeps_priority_inside_a_heavy_zone() {
    let mut state = state();
    place(&mut state, "Blind Watcher", 6, 5);
    place(&mut state, "Runner", 8, 5);
    push_zone(
        &mut state,
        "test-heavy-field",
        "test-heavy-field",
        10,
        cell(7, 5),
        vec![ZoneTag::HeavilyObscured],
    );

    let view = view(&state, "Blind Watcher", "Runner");
    assert_eq!(view.source, "blindsight 60 ft.", "{view:?}");
    assert_eq!(view.visibility, Visibility::Clear, "{view:?}");
}

#[test]
fn z14_removing_the_zone_or_leaving_it_restores_the_scene_value() {
    let mut state = state();
    push_zone(
        &mut state,
        "test-heavy-field",
        "test-heavy-field",
        5,
        cell(7, 5),
        vec![ZoneTag::HeavilyObscured],
    );
    assert_eq!(
        view(&state, "Watcher", "Runner").visibility,
        Visibility::HeavilyObscured
    );

    let mut log = Vec::new();
    assert!(engine::remove_zone(&mut state, "test-heavy-field", "removed", &mut log).unwrap());
    assert_eq!(
        view(&state, "Watcher", "Runner").visibility,
        Visibility::Clear
    );

    push_zone(
        &mut state,
        "test-heavy-field",
        "test-heavy-field",
        5,
        cell(7, 5),
        vec![ZoneTag::HeavilyObscured],
    );
    place(&mut state, "Runner", 13, 5);
    assert_eq!(
        view(&state, "Watcher", "Runner").visibility,
        Visibility::Clear
    );
}

fn check_tags(tags: &[&str]) -> (usize, String) {
    let mut registry = ContentRegistry {
        ruleset: "5.5e-srd".into(),
        rules: Rules::default(),
        ..ContentRegistry::default()
    };
    let ability: Ability = from_value(json!({
        "id": "test-obscuring-field",
        "name": "Test Obscuring Field",
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": "spell-slot-2", "amount": 1},
        "slot_level": 2,
        "range": 60,
        "target": {"type": "zone"},
        "area": {"shape": "sphere", "radius": 10},
        "concentration": false,
        "duration": {"minutes": 1},
        "effects": [],
        "zone": {
            "area": {"shape": "sphere", "radius": 10},
            "tags": tags
        },
        "spell": {
            "level": 2,
            "school": "conjuration",
            "casting_time": {"amount": 1, "unit": "action"},
            "components": {"verbal": true}
        }
    }));
    registry
        .abilities
        .insert(ability.id.clone(), ability, source());
    let report = check(&registry);
    let errors = report.errors().count();
    let text = report
        .issues
        .iter()
        .map(|issue| format!("{:?}: {}", issue.severity, issue.message))
        .collect::<Vec<_>>()
        .join("\n");
    (errors, text)
}

#[test]
fn z14_content_check_accepts_obscurement_tags_but_rejects_opaque() {
    for tags in [
        &["lightly_obscured"][..],
        &["heavily_obscured"][..],
        &["lightly_obscured", "difficult_terrain"][..],
        &["difficult_terrain"][..],
    ] {
        let (errors, text) = check_tags(tags);
        assert_eq!(errors, 0, "{tags:?}: {text}");
    }

    let (errors, text) = check_tags(&["opaque"]);
    assert!(errors > 0, "{text}");
    assert!(text.contains("opaque"), "{text}");
    assert!(text.contains("wall line-of-sight"), "{text}");
}
