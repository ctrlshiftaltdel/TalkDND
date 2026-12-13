//! B2a-1: Persistent zone schema, state persistence, `PartialEq`, and `content check`.
//!
//! Synthetic content only (`docs/SPELLCASTING.md` §11.2, §11.7).

use std::collections::BTreeMap;

use combat_sim::content::check::check;
use combat_sim::content::schema::{Ability, ConditionDef, Rules};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::space::{AreaShape, Position};
use combat_sim::state::{ActiveZone, EncounterState, ZoneGeometry, ZoneOrigin};
use serde_json::{json, Value};

fn source() -> ContentSource {
    ContentSource::new("synthetic-zones-schema", None)
}

fn minimal_registry() -> ContentRegistry {
    let mut registry = ContentRegistry::default();
    let rules: Rules = serde_json::from_value(json!({})).unwrap();
    registry.rules = rules;
    let snared: ConditionDef = serde_json::from_value(json!({"id": "snared"})).unwrap();
    registry
        .conditions
        .insert(snared.id.clone(), snared, source());
    registry
}

fn valid_zone_ability() -> Value {
    json!({
        "id": "test-aura",
        "name": "Test Aura",
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": "spell-slot-3", "amount": 1},
        "slot_level": 3,
        "range": 0,
        "target": {"type": "self"},
        "area": {"shape": "emanation", "radius": 15},
        "concentration": true,
        "duration": {"minutes": 10},
        "effects": [],
        "zone": {
            "area": {"shape": "emanation", "radius": 15},
            "follow_caster": true,
            "tags": ["difficult_terrain", "speed_halved"],
            "triggers": {
                "on_appear": [{
                    "save": {
                        "ability": "wis",
                        "dc": "{spell_dc}",
                        "half": true,
                        "on_fail": [{"damage": {"dice": "3d8", "type": "radiant"}}]
                    }
                }],
                "on_turn_start": [{
                    "save": {
                        "ability": "wis",
                        "dc": "{spell_dc}",
                        "half": true,
                        "on_fail": [{"damage": {"dice": "3d8", "type": "radiant"}}]
                    }
                }]
            }
        },
        "spell": {
            "level": 3,
            "school": "conjuration",
            "casting_time": {"amount": 1, "unit": "action"},
            "components": {"verbal": true},
            "upcast": {
                "text": "Damage increases.",
                "dice_by_level": {"4": "4d8"}
            }
        }
    })
}

fn check_ability_value(value: Value) -> (usize, String) {
    let mut registry = minimal_registry();
    let ability: Ability = serde_json::from_value(value).expect("valid YAML/JSON shape");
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
fn z17_legacy_state_without_zones_round_trips_byte_identical() {
    let legacy_json = json!({
        "schema_version": 1,
        "combatants": [],
        "initiative": [],
        "turn": 0,
        "round": 0,
        "log": []
    });
    let state: EncounterState = serde_json::from_value(legacy_json).expect("legacy state loads");
    assert!(state.zones.is_empty());

    let serialized = serde_json::to_string(&state).expect("serialize");
    assert!(
        !serialized.contains("\"zones\""),
        "empty zones must not be serialized: {serialized}"
    );
    let round_tripped: EncounterState = serde_json::from_str(&serialized).expect("reload");
    assert_eq!(state, round_tripped);
    assert_eq!(
        serde_json::to_string(&round_tripped).unwrap(),
        serialized,
        "byte-identical round-trip"
    );
}

#[test]
fn populated_zones_round_trip_and_participate_in_partial_eq() {
    let empty_json = json!({
        "schema_version": 1,
        "combatants": [],
        "initiative": [],
        "turn": 0,
        "round": 0,
        "log": []
    });
    let mut a: EncounterState = serde_json::from_value(empty_json).expect("empty state loads");
    let mut b = a.clone();
    assert_eq!(a, b);

    b.zones.push(ActiveZone {
        id: "zone-1".into(),
        ability: "test-aura".into(),
        source: Some("Adept".into()),
        cast_level: Some(3),
        geometry: ZoneGeometry::Area {
            shape: AreaShape::Emanation,
            size_ft: 15,
            width_ft: None,
        },
        origin: ZoneOrigin::Caster {
            name: "Adept".into(),
        },
        follow_caster: true,
        tags: vec![],
        dc: Some(15),
        remaining_rounds: Some(10),
        concentration: true,
        fired: BTreeMap::from([("Goblin".into(), (1, 0))]),
        created_round: 1,
        side: None,
        anchored: false,
        immune: vec!["Ally".into()],
        manual: None,
        damage_pool_remaining: None,
        charge_stacks: 0,
    });
    assert_ne!(a, b, "EncounterState PartialEq must compare zones");

    let json = serde_json::to_string(&b).expect("serialize");
    let reloaded: EncounterState = serde_json::from_str(&json).expect("reload");
    assert_eq!(b, reloaded);
    assert_eq!(reloaded.zones.len(), 1);
    assert_eq!(reloaded.zones[0].id, "zone-1");

    a.zones.push(ActiveZone {
        id: "zone-2".into(),
        ability: "test-wall".into(),
        source: None,
        cast_level: None,
        geometry: ZoneGeometry::Wall {
            length_ft: 60,
            height_ft: 20,
            ring: true,
        },
        origin: ZoneOrigin::Fixed {
            position: Position::Cell { x: 2, y: 3 },
            facing: None,
        },
        follow_caster: false,
        tags: vec![],
        dc: None,
        remaining_rounds: None,
        concentration: false,
        fired: BTreeMap::new(),
        created_round: 0,
        side: None,
        anchored: false,
        immune: vec![],
        manual: Some("Manual burn".into()),
        damage_pool_remaining: None,
        charge_stacks: 0,
    });
    assert_ne!(a, reloaded);
}

#[test]
fn valid_zone_spec_passes_content_check() {
    let (errors, text) = check_ability_value(valid_zone_ability());
    assert_eq!(errors, 0, "{text}");
}

#[test]
fn follow_caster_only_allows_non_directional_shapes() {
    // Positive: sphere + follow_caster is fine.
    let mut sphere_follow = valid_zone_ability();
    sphere_follow["area"] = json!({"shape": "sphere", "radius": 20});
    sphere_follow["zone"]["area"] = json!({"shape": "sphere", "radius": 20});
    sphere_follow["zone"]["follow_caster"] = json!(true);
    let (errors, text) = check_ability_value(sphere_follow);
    assert_eq!(errors, 0, "sphere may follow the caster: {text}");

    // Negative: cone needs a facing that `ZoneOrigin::Caster` does not store.
    let mut cone_follow = valid_zone_ability();
    cone_follow["area"] = json!({"shape": "cone", "radius": 30});
    cone_follow["zone"]["area"] = json!({"shape": "cone", "radius": 30});
    cone_follow["zone"]["follow_caster"] = json!(true);
    let (errors, text) = check_ability_value(cone_follow);
    assert!(
        errors > 0 && text.contains("follow_caster"),
        "follow_caster + cone must be rejected: {text}"
    );
}

#[test]
fn content_check_rejects_invalid_zone_specs() {
    // 1. Emanation without follow_caster.
    let mut no_follow = valid_zone_ability();
    no_follow["zone"]["follow_caster"] = json!(false);
    let (err, text) = check_ability_value(no_follow);
    assert!(err > 0 && text.contains("follow_caster: true"), "{text}");

    // 2. Line without height_ft.
    let mut line_no_h = valid_zone_ability();
    line_no_h["area"] = json!({"shape": "line", "radius": 60, "width_ft": 1});
    line_no_h["zone"]["area"] = json!({"shape": "line", "radius": 60, "width_ft": 1});
    line_no_h["zone"]["follow_caster"] = json!(false);
    let (err, text) = check_ability_value(line_no_h);
    assert!(
        err > 0 && text.contains("requires a positive `height_ft`"),
        "{text}"
    );

    // 3. Line with non-positive height_ft.
    let mut line_zero_h = valid_zone_ability();
    line_zero_h["area"] = json!({"shape": "line", "radius": 60, "width_ft": 1});
    line_zero_h["zone"]["area"] = json!({"shape": "line", "radius": 60, "width_ft": 1});
    line_zero_h["zone"]["follow_caster"] = json!(false);
    line_zero_h["zone"]["height_ft"] = json!(0);
    let (err, text) = check_ability_value(line_zero_h);
    assert!(
        err > 0 && text.contains("height_ft must be positive"),
        "{text}"
    );

    // 4. Non-line with height_ft.
    let mut sphere_h = valid_zone_ability();
    sphere_h["area"] = json!({"shape": "sphere", "radius": 20});
    sphere_h["zone"]["area"] = json!({"shape": "sphere", "radius": 20});
    sphere_h["zone"]["follow_caster"] = json!(false);
    sphere_h["zone"]["height_ft"] = json!(20);
    let (err, text) = check_ability_value(sphere_h);
    assert!(
        err > 0 && text.contains("only valid on `line` shapes"),
        "{text}"
    );

    // 5. ring: true on non-line.
    let mut ring_sphere = valid_zone_ability();
    ring_sphere["area"] = json!({"shape": "sphere", "radius": 20});
    ring_sphere["zone"]["area"] = json!({"shape": "sphere", "radius": 20});
    ring_sphere["zone"]["follow_caster"] = json!(false);
    ring_sphere["zone"]["ring"] = json!(true);
    let (err, text) = check_ability_value(ring_sphere);
    assert!(err > 0 && text.contains("ring: true"), "{text}");

    // 6. side on non-line.
    let mut side_sphere = valid_zone_ability();
    side_sphere["area"] = json!({"shape": "sphere", "radius": 20});
    side_sphere["zone"]["area"] = json!({"shape": "sphere", "radius": 20});
    side_sphere["zone"]["follow_caster"] = json!(false);
    side_sphere["zone"]["side"] = json!("near");
    let (err, text) = check_ability_value(side_sphere);
    assert!(err > 0 && text.contains("`side` is only valid"), "{text}");

    // 7. on_move.per_feet <= 0.
    let mut bad_move_dmg = valid_zone_ability();
    bad_move_dmg["zone"]["triggers"]["on_move"] = json!({"per_feet": 0, "effects": []});
    let (err, text) = check_ability_value(bad_move_dmg);
    assert!(err > 0 && text.contains("on_move.per_feet"), "{text}");

    // 8. move.max_ft <= 0.
    let mut bad_move = valid_zone_ability();
    bad_move["zone"]["move"] = json!({"activation": "action", "max_ft": 0});
    let (err, text) = check_ability_value(bad_move);
    assert!(err > 0 && text.contains("move.max_ft"), "{text}");

    // 9. DEC-B2-12: light and heavy obscurement are accepted; `opaque` still
    // needs wall/line-of-sight geometry and stays rejected.
    for tag in ["lightly_obscured", "heavily_obscured"] {
        let mut obs = valid_zone_ability();
        obs["zone"]["tags"] = json!([tag]);
        let (err, text) = check_ability_value(obs);
        assert_eq!(err, 0, "{tag}: {text}");
    }
    let mut opaque = valid_zone_ability();
    opaque["zone"]["tags"] = json!(["opaque"]);
    let (err, text) = check_ability_value(opaque);
    assert!(
        err > 0 && text.contains("opaque") && text.contains("wall line-of-sight"),
        "{text}"
    );
}

#[test]
fn z41_on_leave_whitelist_and_legacy_round_trip() {
    // Positive: deterministic effects pass.
    let mut allowed = valid_zone_ability();
    allowed["zone"]["triggers"]["on_leave"] = json!([
        {"remove_condition": {"condition": "snared"}},
        {"note": "the web dissolves"}
    ]);
    let (errors, text) = check_ability_value(allowed);
    assert_eq!(errors, 0, "remove_condition and note pass: {text}");

    // Negative: every rolling effect is rejected.
    for effect in [
        json!({"save": {"ability": "dex", "dc": "{spell_dc}"}}),
        json!({"damage": {"dice": "1d6", "type": "fire"}}),
        json!({"check": {"skill": "athletics", "dc": 10}}),
    ] {
        let mut rejected = valid_zone_ability();
        rejected["zone"]["triggers"]["on_leave"] = json!([effect]);
        let (err, text) = check_ability_value(rejected);
        assert!(
            err > 0 && text.contains("on_leave") && text.contains("cannot roll dice"),
            "rolling effect must be rejected: {text}"
        );
    }

    // Legacy content without `on_leave` still loads and round-trips unchanged.
    let legacy = valid_zone_ability();
    assert!(legacy["zone"]["triggers"].get("on_leave").is_none());
    let ability: Ability = serde_json::from_value(legacy).expect("legacy ability loads");
    let serialized = serde_json::to_value(&ability).expect("serialize");
    assert!(
        serialized["zone"]["triggers"].get("on_leave").is_none(),
        "empty on_leave must not be serialized: {serialized}"
    );
    let reloaded: Ability = serde_json::from_value(serialized.clone()).expect("reload");
    assert_eq!(ability, reloaded);
    assert_eq!(serde_json::to_value(&reloaded).unwrap(), serialized);
}

/// Z-48 (DEC-B2-16): `zone.escape` requires exactly one of `skill` / `ability`,
/// a known condition, and only action/bonus activations.
#[test]
fn z48_escape_shape_is_validated() {
    let mut valid = valid_zone_ability();
    valid["zone"]["escape"] = json!({
        "condition": "snared",
        "skill": "athletics",
        "activation": "action"
    });
    let (errors, text) = check_ability_value(valid.clone());
    assert_eq!(errors, 0, "a skill escape passes: {text}");

    let mut ability = valid.clone();
    ability["zone"]["escape"]["ability"] = json!("str");
    let (errors, text) = check_ability_value(ability);
    assert!(
        errors > 0 && text.contains("exactly one of `skill` or `ability`"),
        "skill + ability must be rejected: {text}"
    );

    let mut ability = valid.clone();
    ability["zone"]["escape"]
        .as_object_mut()
        .unwrap()
        .remove("skill");
    let (errors, text) = check_ability_value(ability);
    assert!(
        errors > 0 && text.contains("exactly one of `skill` or `ability`"),
        "neither skill nor ability must be rejected: {text}"
    );

    let mut ability = valid.clone();
    ability["zone"]["escape"]["condition"] = json!("test-unknown-condition");
    let (errors, text) = check_ability_value(ability);
    assert!(
        errors > 0 && text.contains("unknown condition"),
        "an unknown escape condition must be rejected: {text}"
    );

    let mut ability = valid.clone();
    ability["zone"]["escape"]["activation"] = json!("reaction");
    let (errors, text) = check_ability_value(ability);
    assert!(
        errors > 0 && text.contains("must be `action` or `bonus`"),
        "reaction escapes must be rejected: {text}"
    );

    // The block round-trips when present and is omitted when absent.
    let ability: Ability = serde_json::from_value(valid).expect("escape ability loads");
    let serialized = serde_json::to_value(&ability).expect("serialize");
    assert_eq!(
        serialized["zone"]["escape"],
        json!({
            "condition": "snared",
            "skill": "athletics",
            "activation": "action"
        })
    );
    let legacy = valid_zone_ability();
    let ability: Ability = serde_json::from_value(legacy).expect("legacy loads");
    let serialized = serde_json::to_value(&ability).expect("serialize");
    assert!(
        serialized["zone"].get("escape").is_none(),
        "no escape block is serialized when absent: {serialized}"
    );
}

/// Z-52 (DEC-B2-22): `enter_on_moved_into: true` requires a non-empty
/// `on_enter`; the field is additive and omitted when false.
#[test]
fn z52_enter_on_moved_into_shape_is_validated() {
    let mut ability = valid_zone_ability();
    ability["zone"]["enter_on_moved_into"] = json!(true);
    let (errors, text) = check_ability_value(ability);
    assert!(
        errors > 0 && text.contains("enter_on_moved_into") && text.contains("triggers.on_enter"),
        "true with an empty on_enter must be rejected: {text}"
    );

    let mut ability = valid_zone_ability();
    ability["zone"]["enter_on_moved_into"] = json!(true);
    ability["zone"]["triggers"]["on_enter"] = json!([{"note": "enter"}]);
    let (errors, text) = check_ability_value(ability);
    assert_eq!(errors, 0, "true with an on_enter passes: {text}");

    // Absent (legacy) and explicit false both load; false is not serialized.
    let legacy = valid_zone_ability();
    let ability: Ability = serde_json::from_value(legacy.clone()).expect("legacy loads");
    assert!(!ability.zone.as_ref().unwrap().enter_on_moved_into);
    let serialized = serde_json::to_value(&ability).expect("serialize");
    assert!(
        serialized["zone"].get("enter_on_moved_into").is_none(),
        "false must not be serialized: {serialized}"
    );
    let mut explicit_false = legacy;
    explicit_false["zone"]["enter_on_moved_into"] = json!(false);
    let ability: Ability = serde_json::from_value(explicit_false).expect("explicit false loads");
    let serialized = serde_json::to_value(&ability).expect("serialize");
    assert!(
        serialized["zone"].get("enter_on_moved_into").is_none(),
        "false must not be serialized: {serialized}"
    );
}

#[test]
fn zone_area_shape_respects_ruleset_spatial_profile() {
    let ability: Ability = serde_json::from_value(valid_zone_ability()).expect("valid ability");

    let mut reg_2014 = minimal_registry();
    reg_2014.ruleset = "2014".to_string();
    reg_2014
        .abilities
        .insert(ability.id.clone(), ability.clone(), source());
    let report_2014 = check(&reg_2014);
    let text_2014 = report_2014
        .issues
        .iter()
        .map(|issue| format!("{:?}: {}", issue.severity, issue.message))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        report_2014.errors().count() > 0
            && text_2014.contains("not supported by ruleset")
            && text_2014.to_ascii_lowercase().contains("emanation"),
        "2014 ruleset must reject emanation zone shape: {text_2014}"
    );

    let mut reg_2024 = minimal_registry();
    reg_2024.ruleset = "2024".to_string();
    reg_2024
        .abilities
        .insert(ability.id.clone(), ability, source());
    let report_2024 = check(&reg_2024);
    assert_eq!(
        report_2024.errors().count(),
        0,
        "2024 ruleset must accept emanation zone shape: {:?}",
        report_2024.issues
    );
}
